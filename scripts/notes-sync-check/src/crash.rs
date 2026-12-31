//! Kill the real writer during a save and just after acknowledgement. A second process
//! must reopen the sealed files with no inherited session or open handles.
//! This exercises process death. It cannot simulate loss of power.

use crate::{
    notes_history,
    notes_model::{sha256, Document},
    notes_session::{self as session, Status},
    notes_store::{faults, Home, NoteError, Recovered, WriteCap},
};
use std::{
    env, fs,
    io::{self, Read},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const ID: &str = "9a1ca3e7f5fc4af39c959e7738928d64";
const CASE: &str = "NUS_TEST_NOTE_CRASH";
const TEST: &str = "crash::writer_death_and_fresh_process_recovery";
const EDIT: &str = "Revised in the field · 第三版\n";

fn original() -> Document {
    let mut doc = Document::new(ID, "Estuary", true, 1_700_000_000);
    // Enough variation for the second packed version to use the first as
    // a dictionary, as it would for a small edit to a longer note.
    for n in 0..512 {
        doc.body
            .push_str(&format!("Station {n}: depth {} mm\n", n * 17));
    }
    doc
}

fn pause_in_writer() -> ! {
    fs::write("paused", []).unwrap();
    // The parent keeps this pipe open until it kills us. If it dies first,
    // EOF ends the child too, without continuing the commit.
    let _ = io::stdin().read_exact(&mut [0]);
    panic!("parent disappeared before terminating writer")
}

fn writer(home: &Home, point: &str, second: &str) {
    let path = home.head_path(ID, "");
    let mut snap = home.open(&path).unwrap();
    assert_eq!(snap.base.sha256.as_deref(), Some(second));
    snap.doc.body.push_str(EDIT);
    let step = match point {
        "before-archive" => {
            faults::Step::Write(home.root.join(".state/committed-v1").join(ID).join(second))
        }
        "after-archive" => faults::Step::AfterArchive,
        "after-intent" => faults::Step::AfterIntent,
        "after-head" => faults::Step::AfterHead,
        "after-ack" => {
            // Return the real response to the parent outside the vault.
            // Publish the pause marker only after the hash is complete.
            let (ack, _) = home
                .commit(&WriteCap::test(), &path, &snap.base, snap.doc)
                .unwrap();
            assert_eq!(ack.revision, 3);
            fs::write("acknowledged", ack.sha256).unwrap();
            pause_in_writer()
        }
        _ => panic!("unknown crash point"),
    };
    faults::interrupt_at(step, pause_in_writer);
    home.commit(&WriteCap::test(), &path, &snap.base, snap.doc)
        .unwrap();
    panic!("writer returned instead of stopping at {point}");
}

fn verify(home: &Home, point: &str, second: &str, acknowledged: &str) {
    let cap = WriteCap::test();
    let path = home.head_path(ID, "");
    if point == "after-ack" {
        // Check before any recovery can retire a finished intent.
        assert!(fs::read_dir(home.root.join(".state/recovery"))
            .unwrap()
            .next()
            .is_none());
    }
    let first = original().to_bytes();
    let first_hash = sha256(&first);
    let record = home.packed_record(ID, &first_hash).unwrap().unwrap();
    assert_eq!(home.unpack(ID, &first_hash, &record).unwrap(), first);
    let packed = home.packed_record(ID, second).unwrap();
    if point == "before-archive" {
        assert!(packed.is_none());
    } else {
        let record = packed.unwrap();
        assert_eq!(
            nus_sync::notes::packing::basis(&record).unwrap().as_deref(),
            Some(first_hash.as_str())
        );
        assert_eq!(sha256(&home.archived(ID, second).unwrap()), second);
    }
    let current = home.open(&path).unwrap();
    let committed = matches!(point, "after-head" | "after-ack");
    let draft = point == "after-intent";
    assert_eq!(current.doc.body.ends_with(EDIT), committed);
    if !committed {
        assert_eq!(current.base.sha256.as_deref(), Some(second));
    }
    let history = notes_history::history(home, ID).unwrap();
    if point == "after-ack" {
        assert_eq!(current.base.sha256.as_deref(), Some(acknowledged));
        assert_eq!(history.current, acknowledged);
    }
    assert_eq!(history.versions.len(), if committed { 3 } else { 2 });
    assert!(history.forks.is_empty() && history.versions.iter().all(|v| !v.boundary));
    assert_eq!(home.pending_recovery(ID).unwrap(), draft);
    let records = home.recover(&cap).unwrap();
    for dir in [home.root.clone(), home.root.join(".state/recovery")] {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            assert!(!entry
                .file_name()
                .to_string_lossy()
                .starts_with(".nus-prepared-"));
        }
    }
    match (point, records.as_slice()) {
        ("before-archive" | "after-archive" | "after-ack", []) => {}
        ("after-head", [Recovered::Finished { key }]) => assert_eq!(key, &current.key),
        (
            "after-intent",
            [Recovered::Draft {
                key,
                previous_sha256,
                proposed,
                ..
            }],
        ) => {
            assert_eq!(key, &current.key);
            assert_eq!(previous_sha256.as_deref(), Some(second));
            assert_eq!(
                Document::parse(proposed.as_bytes()).unwrap().body,
                current.doc.body.clone() + EDIT
            );
            assert!(matches!(
                home.archived(ID, &sha256(proposed.as_bytes())),
                Err(NoteError::NotFound)
            ));
            assert_eq!(home.recover(&cap).unwrap(), records);
        }
        _ => panic!("unexpected recovery result at {point}"),
    }

    // Reopen through the same session path as the editor. A draft must
    // survive inspection, then save once. An installed head must not replay.
    let (view, text) = session::attach(&path).unwrap();
    assert_eq!(text.to_string().ends_with(EDIT), committed || draft);
    assert_eq!(
        session::status(&view.key),
        Some(if draft {
            Status::Recovered
        } else {
            Status::Saved
        })
    );
    assert_eq!(session::flush(&view.key), Status::Saved);
    session::detach(&view);
    assert!(home.recover(&cap).unwrap().is_empty());
    let saved = home.open(&path).unwrap();
    if !draft {
        assert_eq!(saved.base, current.base);
    }
    if draft || committed {
        assert_eq!(saved.doc.revision(), 3);
        assert_eq!(saved.doc.meta["nus"]["previous_sha256"], second);
        assert_eq!(saved.doc.body.matches(EDIT).count(), 1);
        assert_eq!(notes_history::history(home, ID).unwrap().versions.len(), 3);
    }
}

fn child(profile: &Path, role: &str, point: &str, second: &str, acknowledged: &str) -> Child {
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["--exact", TEST, "--test-threads=1", "--nocapture"])
        .current_dir(profile.parent().unwrap())
        .env(CASE, format!("{role}/{point}/{second}/{acknowledged}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    nus_vault::key_for_child(profile)
        .unwrap()
        .write_to(child.stdin.as_mut().unwrap())
        .unwrap();
    child
}

#[test]
fn writer_death_and_fresh_process_recovery() {
    if let Ok(case) = env::var(CASE) {
        let mut fields = case.split('/');
        let (role, point, second) = (
            fields.next().unwrap(),
            fields.next().unwrap(),
            fields.next().unwrap(),
        );
        let root = env::current_dir().unwrap();
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("nus-crash-"));
        let profile = root.join("profile");
        nus_vault::receive_child_key(&profile, io::stdin().lock()).unwrap();
        session::set_profile(&profile);
        let home = Home::personal(&profile, None).unwrap();
        match role {
            "write" => writer(&home, point, second),
            "verify" => verify(&home, point, second, fields.next().unwrap()),
            _ => panic!("unknown child role"),
        }
        return;
    }

    for point in [
        "before-archive",
        "after-archive",
        "after-intent",
        "after-head",
        "after-ack",
    ] {
        let dir = tempfile::Builder::new()
            .prefix("nus-crash-")
            .tempdir()
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("profile");
        nus_vault::install_test_key(&profile).unwrap();
        let cap = WriteCap::test();
        let home = Home::personal(&profile, Some(&cap)).unwrap();
        let mut snap = home.create(&cap, original()).unwrap();
        snap.doc.body.push_str("Second observation\n");
        let (second, _) = home.commit(&cap, &snap.path, &snap.base, snap.doc).unwrap();
        let mut proc = child(&profile, "write", point, &second.sha256, "");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !root.join("paused").exists() {
            if let Some(status) = proc.try_wait().unwrap() {
                panic!("{point}: writer exited early with {status}");
            }
            if Instant::now() >= deadline {
                let _ = proc.kill();
                let _ = proc.wait();
                panic!("timed out waiting for {point}");
            }
            thread::sleep(Duration::from_millis(5));
        }
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .open(home.root.join(".state/.writer.lock"))
            .unwrap();
        let acknowledged = if point == "after-ack" {
            let hash = fs::read_to_string(root.join("acknowledged")).unwrap();
            assert_eq!(hash.len(), 64);
            assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
            assert_ne!(hash, second.sha256);
            lock.try_lock().expect("commit returned with lock held");
            lock.unlock().unwrap();
            hash
        } else {
            assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
            String::new()
        };
        proc.kill().unwrap();
        let status = proc.wait().unwrap();
        assert!(!status.success());
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::process::ExitStatusExt::signal(&status),
            Some(9)
        );
        lock.try_lock()
            .expect("writer lock held after process death");
        drop(lock);
        let status = child(&profile, "verify", point, &second.sha256, &acknowledged)
            .wait()
            .unwrap();
        assert!(
            status.success(),
            "{point}: fresh recovery process failed with {status}"
        );
        assert!(!profile.join(".vault-id").exists() && !profile.join(".vault-lock").exists());
        nus_vault::remove_test_key(&profile).unwrap();
        if point == "after-ack" {
            eprintln!("{point} · writer killed after acknowledgement · verified {acknowledged}");
        } else {
            eprintln!("{point} · writer killed while locked · fresh process recovery verified");
        }
    }
}
