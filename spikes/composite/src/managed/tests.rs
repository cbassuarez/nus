use super::{Phase, Task};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=nus-test",
            "-c",
            "user.email=nus-test@example.invalid",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    String::from_utf8(output.stdout).unwrap()
}

fn project() -> TempDir {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    git(path, &["init", "-q"]);
    fs::create_dir(path.join("src")).unwrap();
    fs::write(path.join("src/price"), "8\n").unwrap();
    fs::write(path.join("draft"), "unmodified\n").unwrap();
    git(path, &["add", "."]);
    git(path, &["commit", "-qm", "base"]);
    root
}

fn start(root: &TempDir, edit: &str, check: &str) -> Task {
    Task::start(
        root.path().join("src").to_str().unwrap().into(),
        "fix pickup".into(),
        edit.into(),
        false,
        check.into(),
    )
}

fn wait(t: &mut Task, want: Phase) {
    let start = Instant::now();
    loop {
        t.poll();
        if t.phase == want {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20) && t.phase != Phase::Failed,
            "expected {want:?} got {:?}, {}, {}",
            t.phase,
            t.message,
            t.log
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn copy_review_apply_and_undo_preserve_unrelated_dirty_state() {
    let root = project();
    let path = root.path();
    fs::write(path.join("draft"), "staged\n").unwrap();
    git(path, &["add", "draft"]);
    fs::write(path.join("draft"), "unsaved\n").unwrap();
    fs::write(path.join("untracked"), "personal\n").unwrap();
    let status = git(path, &["status", "--porcelain"]);
    let mut task = start(
        &root,
        r#"set -e
           test "$(cat)" = "fix pickup"
           test -n "$PORT" && test "$PORT" = "$NUS_TEST_PORT"
           test "$(cat ../draft)" = unmodified
           test ! -e ../untracked
           echo 0 > price
           git add price
           echo 'pickup=0' > 'pickup test'
           echo 'ready to check'"#,
        "test \"$(cat price)\" = 0 && cat 'pickup test'",
    );
    wait(&mut task, Phase::Ready);
    let checkout = task.copy.clone().unwrap();
    assert!(checkout.is_dir());
    assert!(task.log.contains("ready to check"));
    assert!(task.log.contains("pickup=0"));
    assert!(task.diff.contains("pickup test"));
    assert!(task
        .affected_paths()
        .contains(&path.canonicalize().unwrap().join("src/price")));
    assert!(task
        .affected_paths()
        .contains(&path.canonicalize().unwrap().join("src/pickup test")));
    assert!(task.diff.contains("+0"));
    assert_eq!(git(path, &["status", "--porcelain"]), status);
    assert_eq!(fs::read_to_string(path.join("src/price")).unwrap(), "8\n");
    task.apply();
    wait(&mut task, Phase::Applied);
    assert!(!checkout.exists());
    assert_eq!(fs::read_to_string(path.join("src/price")).unwrap(), "0\n");
    assert_eq!(
        fs::read_to_string(path.join("src/pickup test")).unwrap(),
        "pickup=0\n"
    );
    assert_eq!(fs::read_to_string(path.join("draft")).unwrap(), "unsaved\n");
    assert_eq!(git(path, &["show", ":draft"]), "staged\n");
    task.undo();
    wait(&mut task, Phase::Undone);
    assert_eq!(git(path, &["status", "--porcelain"]), status);
    assert_eq!(fs::read_to_string(path.join("src/price")).unwrap(), "8\n");
}

#[test]
fn changed_copy_failed_check_and_failed_stdin_cannot_apply() {
    for (command, check) in [
        ("echo 0 > price", "exit 5"),
        ("echo 0 > price", "echo 7 > price"),
        ("echo 0 > price && exit 4", "true"),
        ("echo 0 > price", ""),
    ] {
        let root = project();
        let mut task = start(&root, command, check);
        wait(&mut task, Phase::Failed);
        task.apply();
        assert_eq!(task.phase, Phase::Failed);
        assert_eq!(
            fs::read_to_string(root.path().join("src/price")).unwrap(),
            "8\n"
        );
        task.discard();
    }
}

#[test]
fn refuses_stale_targets_on_apply_or_undo() {
    for side in ["copy", "original", "undo"] {
        let root = project();
        let mut task = start(&root, "echo 0 > price", "true");
        wait(&mut task, Phase::Ready);
        let original = root.path().join("src/price");
        if side == "undo" {
            task.apply();
            wait(&mut task, Phase::Applied);
        }
        let target = if side == "copy" {
            task.copy.as_ref().unwrap().join("price")
        } else {
            original.clone()
        };
        fs::write(&target, "newer\n").unwrap();
        if side == "undo" {
            task.undo();
        } else {
            task.apply();
        }
        wait(&mut task, Phase::Failed);
        assert_eq!(fs::read_to_string(target).unwrap(), "newer\n");
        if side == "copy" {
            assert_eq!(fs::read_to_string(original).unwrap(), "8\n");
        }
        task.discard();
    }
}

#[test]
fn stop_wins_over_a_queued_ready_while_copy_cleanup_is_pending() {
    use super::{mpsc, Action, Event};
    let (tx, events) = mpsc::channel();
    let (actions, rx) = mpsc::channel();
    let mut task = Task {
        phase: Phase::Checking,
        message: String::new(),
        log: String::new(),
        diff: String::new(),
        affected: Vec::new(),
        copy: Some("temporary-copy".into()),
        port: None,
        cwd: String::new(),
        check: String::new(),
        stop: Default::default(),
        events,
        actions,
        thread: None,
    };
    tx.send(Event::Phase(Phase::Ready, "Passed".into())).unwrap();
    task.stop();
    assert!(matches!(rx.try_recv(), Ok(Action::Discard)));
    task.poll();
    assert_eq!(task.phase, Phase::Checking);
    assert!(task.message.starts_with("Stopping"));
    task.apply();
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    tx.send(Event::Phase(Phase::Stopped, "Stopped".into())).unwrap();
    assert!(task.poll());
    assert_eq!(task.phase, Phase::Stopped);
    assert!(task.copy.is_none());
}

#[test]
fn actively_stops_long_command_and_its_children() {
    let root = project();
    let mut task = start(&root, "echo started > price && sleep 300", "true");
    wait(&mut task, Phase::Running);
    let copy = task.copy.clone().unwrap();
    for _ in 0..150 {
        if fs::read_to_string(copy.join("price"))
            .unwrap()
            .contains("started")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(copy.join("price")).unwrap(), "started\n");
    let start = Instant::now();
    task.stop();
    wait(&mut task, Phase::Stopped);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!copy.exists());
    assert_eq!(
        fs::read_to_string(root.path().join("src/price")).unwrap(),
        "8\n"
    );
}

#[test]
fn acp_stdio_takes_a_turn_and_never_grants_permissions() {
    let checkout = project();
    // A fresh ACP peer for each connection. Exercise live bidirectional
    // newline JSON-RPC rather than deserializing isolated messages.
    let peer = r#"
    set -e
    IFS= read -r v; echo "$v"|grep -q initialize
    echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentCapabilities":{}}}'
    IFS= read -r v; echo "$v"|grep -q session/new
    echo '{"jsonrpc":"2.0","id":1,"result":{"sessionId":"ours"}}'
    IFS= read -r v; echo "$v"|grep -q 'fix pickup'
    echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"ours","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"fixed!"}}}}'
    if test -n "$REQUEST"; then
        echo '{"jsonrpc":"2.0","id":3,"method":"session/request_permission","params":{"sessionId":"ours"}}'
        IFS= read -r v; echo "$v" | grep -q cancelled
    fi
    echo 0 > price
    echo '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}'
    "#;
    for deny in [true, false] {
        let cmd = format!("REQUEST={}\n{}", if deny { "yes" } else { "" }, peer);
        let mut task = Task::start(
            checkout.path().join("src").to_str().unwrap().into(),
            "fix pickup".into(),
            cmd,
            true,
            "test \"$(cat price)\" = 0".into(),
        );
        if deny {
            wait(&mut task, Phase::Failed);
            assert!(task.message.contains("permission"), "{}", task.message);
        } else {
            wait(&mut task, Phase::Ready);
            assert!(task.log.contains("fixed!"));
        }
        task.discard();
    }
}

#[test]
fn refuses_another_branch_even_at_the_same_commit() {
    let root = project();
    let mut task = start(&root, "echo 0 > price", "true");
    wait(&mut task, Phase::Ready);
    git(root.path(), &["checkout", "-qb", "other-branch"]);
    task.apply();
    wait(&mut task, Phase::Failed);
    assert_eq!(
        fs::read_to_string(root.path().join("src/price")).unwrap(),
        "8\n"
    );
    task.discard();
}

#[test]
fn explicit_discard_drops_checkout_without_writing_original() {
    let root = project();
    let mut task = start(&root, "echo 0 > price", "true");
    wait(&mut task, Phase::Ready);
    let checkout = task.copy.clone().unwrap();
    task.discard();
    for _ in 0..200 {
        if !checkout.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!checkout.exists());
    assert_eq!(task.phase, Phase::Discarded);
    assert_eq!(
        fs::read_to_string(root.path().join("src/price")).unwrap(),
        "8\n"
    );
}

#[test]
fn acp_pins_only_advertised_and_confirmed_models() {
    let root = project();
    let agent = r#"
     set -e
     IFS= read -r line; echo "$line" | grep -q initialize
     echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"options":{}}}}}'
     IFS= read -r line; echo "$line" | grep -q session/options
     echo '{"jsonrpc":"2.0","id":1,"result":{"configOptions":[{"category":"model","type":"select","id":"engine","currentValue":"old","options":[{"value":"new"}]}]}}'
     IFS= read -r line; echo "$line" | grep -q session/new
     echo "$line" | grep -q '"configId":"engine"'
     echo "$line" | grep -q '"value":"new"'
     echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"ours","configOptions":[{"category":"model","type":"select","id":"engine","currentValue":"REPORTED"}]}}'
     IFS= read -r line
     echo "$line" | grep -q session/prompt
     echo 0 > price
     echo '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}'
    "#;
    for (model, reported, ok) in [
        ("new", "new", true),
        ("new", "old", false),
        ("missing", "new", false),
    ] {
        let mut task = Task::start_with_model(
            root.path().join("src").to_str().unwrap().into(),
            "fix pickup".into(),
            agent.replace("REPORTED", reported),
            true,
            "test \"$(cat price)\" = 0".into(),
            model.into(),
        );
        if ok {
            wait(&mut task, Phase::Ready);
            assert!(task.log.contains("Model  new"));
        } else {
            wait(&mut task, Phase::Failed);
            assert!(task.message.contains("No prompt sent"), "{}", task.message);
            assert_eq!(
                fs::read_to_string(task.copy.as_ref().unwrap().join("price")).unwrap(),
                "8\n"
            );
        }
        task.discard();
    }
}

#[test]
fn acp_stop_sends_cancel_before_disposing_the_copy() {
    let root = project();
    let witness = tempfile::tempdir().unwrap();
    let peer = r#"
     set -e
     IFS= read -r prompt
     echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentCapabilities":{}}}'
     IFS= read -r prompt
     echo '{"jsonrpc":"2.0","id":1,"result":{"sessionId":"our-session"}}'
     IFS= read -r prompt
     echo running > price
     IFS= read -r signal
     echo "$signal" > 'CANCEL_FILE'
     echo '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"cancelled"}}'
    "#;
    let file = witness.path().join("cancellation");
    let mut task = Task::start(
        root.path().join("src").to_str().unwrap().into(),
        "fix pickup".into(),
        peer.replace(
            "CANCEL_FILE",
            &file.to_string_lossy().replace('\'', "'\\''"),
        ),
        true,
        "false".into(),
    );
    wait(&mut task, Phase::Running);
    let dir = task.copy.clone().unwrap();
    for _ in 0..200 {
        if fs::read_to_string(dir.join("price"))
            .unwrap()
            .contains("running")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    task.stop();
    wait(&mut task, Phase::Stopped);
    let value: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(value["method"], "session/cancel");
    assert_eq!(value["params"]["sessionId"], "our-session");
    assert!(!dir.exists());
}

#[test]
fn quit_stops_active_commands_and_unblocks_pending_review() {
    let root = project();
    let mut ready = start(&root, "echo 0 > price", "true");
    wait(&mut ready, Phase::Ready);
    let mut active = start(&root, "sleep 300", "true");
    wait(&mut active, Phase::Running);
    let paths = [ready.copy.clone().unwrap(), active.copy.clone().unwrap()];
    super::shutdown([&mut ready, &mut active].into_iter());
    wait(&mut active, Phase::Stopped);
    wait(&mut ready, Phase::Stopped);
    assert!(paths.iter().all(|p| !p.exists()));
    assert_eq!(
        fs::read_to_string(root.path().join("src/price")).unwrap(),
        "8\n"
    );
}
