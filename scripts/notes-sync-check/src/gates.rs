//! See docs/NOTES_DEVICE_GATE.md. Only hashes pass between processes.
//! Each role gets a fresh, process-local vault and an empty profile.
use crate::{
    notes_history as history,
    notes_model::{self as model, sha256, Document},
    notes_session,
    notes_store::{Home, WriteCap},
};
use nus_sync::{notes::Store, Carrier, Folder, Git};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const BASE: &str = "Synthetic field log\n";
const DESK: &str = "Synthetic field log\nDesk α\n";
const LAPTOP: &str = "Synthetic field log\nLaptop β\n";

fn seed(id: &str) -> Document {
    let mut doc = Document::new(id, "Disposable gate", true, 1_700_000_000);
    doc.body = BASE.into();
    doc
}

fn key(id: &str, generation: u8) -> [u8; 32] {
    Sha256::digest(format!("nus disposable {id} {generation}")).into()
}

fn send(step: &str, hash: &str) {
    println!("\nGATE {step} {hash}");
    io::stdout().flush().unwrap();
}

fn receive(step: &str) -> String {
    println!("Paste the GATE {step} line from the other device.");
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    let hash = line
        .trim()
        .strip_prefix(&format!("GATE {step} "))
        .expect("wrong gate step");
    assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    hash.to_owned()
}

// The short name is reserved for a dedicated GitHub fixture and its local
// bare-repo equivalent. Other hosts must use the complete random run ID.
fn fixture_url(url: &str, run: &str) -> bool {
    let short = format!("nus-notes-gate-{}.git", &run[..8]);
    let long = format!("nus-gate-{run}.git");
    if Path::new(url).is_absolute() {
        return Path::new(url)
            .file_name()
            .is_some_and(|n| n == long.as_str() || n == short.as_str());
    }
    let github = format!("cbassuarez/{short}");
    if url == format!("git@github.com:{github}") {
        return true;
    }
    let Ok(remote) = url::Url::parse(url) else {
        return false;
    };
    matches!(
        (remote.scheme(), remote.username()),
        ("https", "") | ("ssh", "git")
    ) && remote.password().is_none()
        && remote.query().is_none()
        && remote.fragment().is_none()
        && (remote.path().ends_with(&format!("/{long}"))
            || (remote.host_str() == Some("github.com")
                && remote.port().is_none()
                && remote.path() == format!("/{github}")))
}

// Each fresh run has its own key and repository. Joining an unrelated
// encrypted profile must fail even for an otherwise valid synthetic fixture.
fn preflight(git: &Git) {
    let refs = Command::new("git")
        .args(["ls-remote", "--refs", &git.remote])
        .output()
        .unwrap();
    assert!(refs.status.success(), "cannot reach the disposable repo");
    assert!(
        refs.stdout.is_empty(),
        "start a new run in an empty disposable repository"
    );
}

fn transport(dir: &Path, run: &str, initial: bool) -> (PathBuf, Box<dyn Carrier>) {
    let name = format!("nus-gate-{run}");
    match (
        env::var("NUS_GATE_GIT").ok(),
        env::var_os("NUS_GATE_FOLDER"),
    ) {
        (Some(url), None) => {
            assert!(fixture_url(&url, run), "expected a disposable gate URL");
            let root = dir.join("clone");
            let git = Git::new(&url, &root);
            if initial {
                preflight(&git);
            }
            (root, Box::new(git))
        }
        (None, Some(parent)) => {
            let root = PathBuf::from(parent).canonicalize().unwrap().join(name);
            if initial {
                fs::create_dir(&root).expect("need a new, disposable folder");
            }
            assert!(root.symlink_metadata().unwrap().is_dir());
            (root.clone(), Box::new(Folder { root }))
        }
        _ => panic!("choose exactly one of NUS_GATE_GIT or NUS_GATE_FOLDER"),
    }
}

fn edit(home: &Home, id: &str, body: &str) -> String {
    let mut snap = home.open(&home.head_path(id, "")).unwrap();
    assert_eq!(snap.doc.body, BASE);
    snap.doc.body = body.into();
    home.commit(&WriteCap::test(), &snap.path, &snap.base, snap.doc)
        .unwrap()
        .0
        .sha256
}

// Verify the four actual archived byte strings on both the device and the
// carrier. Bind their hashes in causal order so a swapped parent also fails.
fn proof(home: &Home, id: &str, store: &Store<'_>, retired: Option<&Store<'_>>) -> String {
    let h = history::history(home, id).unwrap();
    assert!(h.forks.is_empty() && history::conflicts(home).unwrap().is_empty());
    assert_eq!(h.versions.len(), 4);
    assert!(h.versions.iter().all(|v| !v.boundary));
    let archive = home.root.join(".state/committed-v1").join(id);
    let deltas = h
        .versions
        .iter()
        .filter(|v| {
            let record = home.read_file(&archive.join(&v.hash)).unwrap();
            nus_sync::notes::packing::basis(&record).unwrap().is_some()
        })
        .count();
    assert!(deltas > 0);
    println!("Verified 4 revisions including {deltas} single-base deltas");
    let read = |hash: &str, rev, body: &str| {
        let bytes = home.archived(id, hash).unwrap();
        assert_eq!(sha256(&bytes), hash);
        assert_eq!(store.read(id, hash).unwrap().unwrap(), bytes);
        if let Some(old) = retired {
            assert!(old.read(id, hash).unwrap().is_none());
        }
        let doc = Document::parse(&bytes).unwrap();
        assert_eq!(doc.id(), Some(id));
        assert_eq!(doc.revision(), rev);
        assert_eq!(doc.body, body);
        doc.meta["nus"].clone()
    };
    let resolved = read(&h.current, 3, DESK);
    let laptop = resolved["previous_sha256"].as_str().unwrap();
    let others = resolved["merged_sha256"].as_array().unwrap();
    assert_eq!(others.len(), 1);
    let desk = others[0].as_str().unwrap();
    let left = read(desk, 2, DESK);
    let right = read(laptop, 2, LAPTOP);
    let base = left["previous_sha256"].as_str().unwrap();
    assert_eq!(right["previous_sha256"], base);
    read(base, 1, BASE);
    sha256([base, desk, laptop, &h.current].join("\n").as_bytes())
}

#[test]
#[ignore = "interactive disposable device gate, see docs/NOTES_DEVICE_GATE.md"]
fn device() {
    let role = env::var("NUS_GATE_ROLE").unwrap();
    assert!(matches!(role.as_str(), "desk" | "laptop" | "recover"));
    let id = env::var("NUS_GATE_RUN").unwrap();
    assert!(model::valid_id(&id));
    // Deliberately public fixture keys. Neither an app key nor a saved vault
    // is accepted as input. The recovery invocation starts with no Git clone.
    let (old, new) = (key(&id, 1), key(&id, 2));
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    #[cfg(windows)]
    let dir = crate::notes_store::windows_path(&dir);
    let profile = dir.join("profile");
    nus_vault::install_test_key(&profile).unwrap();
    notes_session::set_profile(&profile);
    let home = Home::personal(&profile, Some(&WriteCap::test())).unwrap();
    assert!(home.list().unwrap().is_empty());
    println!("\n{role} process {} home {}", std::process::id(), home.id);
    let (root, carrier) = transport(&dir, &id, role == "desk");
    let roots = [(root.clone(), carrier.as_ref())];
    let before = Store::new(&root, &old);
    let after = Store::new(&root, &new);
    let active = if role == "recover" { &new } else { &old };
    history::set_enabled(&profile, active, true).unwrap();
    let join = || {
        carrier.before().unwrap();
        let expected = seed(&id).to_bytes();
        assert_eq!(
            Store::new(&root, active)
                .read(&id, &sha256(&expected))
                .unwrap(),
            Some(expected),
            "the selected carrier does not have this fixture"
        );
    };
    let sync = || {
        let r = history::sync(&profile, &role, active, false, &roots, &Default::default());
        assert!(r.errors.is_empty(), "{r:?}");
    };
    let current = || sha256(&home.read_file(&home.head_path(&id, "")).unwrap());
    match role.as_str() {
        "desk" => {
            home.create(&WriteCap::test(), seed(&id)).unwrap();
            let base = current();
            sync();
            let desk = edit(&home, &id, DESK);
            send("base", &base);
            let laptop = receive("laptop");
            sync();
            send("desk", &desk);
            let merged = receive("merged");
            sync();
            let digest = proof(&home, &id, &before, None);
            assert_eq!(digest, merged);
            assert_eq!(
                digest,
                sha256([base, desk, laptop, current()].join("\n").as_bytes())
            );
            let (report, rotated) =
                history::rotate(&profile, &role, &old, &new, false, &roots, || Ok(()));
            assert!(rotated && report.errors.is_empty(), "{report:?}");
            assert!(history::enabled(&profile, &new) && !history::enabled(&profile, &old));
            assert!(before.catalogs().unwrap().is_empty());
            assert_eq!(proof(&home, &id, &after, Some(&before)), digest);
            send("rotated", &digest);
        }
        "laptop" => {
            let base = receive("base");
            join();
            sync();
            assert_eq!(current(), base);
            let laptop = edit(&home, &id, LAPTOP);
            send("laptop", &laptop);
            let desk = receive("desk");
            sync();
            let h = history::history(&home, &id).unwrap();
            assert_eq!(h.current, laptop);
            assert_eq!(h.forks, [desk.clone()]);
            assert_eq!(history::conflicts(&home).unwrap(), [id.clone()]);
            history::choose(&home, &id, &laptop, &desk, &h.forks).unwrap();
            sync();
            let digest = proof(&home, &id, &before, None);
            assert_eq!(
                digest,
                sha256([base, desk, laptop, current()].join("\n").as_bytes())
            );
            send("merged", &digest);
        }
        "recover" => {
            let digest = receive("rotated");
            join();
            sync();
            assert!(before.catalogs().unwrap().is_empty());
            assert_eq!(proof(&home, &id, &after, Some(&before)), digest);
            send("recovered", &digest);
        }
        _ => unreachable!(),
    }
    assert!(!profile.join(".vault-id").exists() && !profile.join(".vault-lock").exists());
}

// Drive the same interactive binary over pipes. No carrier from the calling
// environment is used. The third process starts after both editors exit.
fn message(child: &mut Child, step: &str) -> String {
    for line in BufReader::new(child.stdout.as_mut().unwrap()).lines() {
        let line = line.unwrap();
        if line.starts_with("GATE ") {
            assert!(line.starts_with(&format!("GATE {step} ")), "{line}");
            println!("{line}");
            return line;
        }
    }
    panic!("missing {step} handoff, exit {:?}", child.wait().unwrap());
}

#[test]
fn dedicated_remote_names_only() {
    let run = "01a2cb01123456789abcdef012345678";
    let repo = "cbassuarez/nus-notes-gate-01a2cb01.git";
    for prefix in [
        "https://github.com/",
        "ssh://git@github.com/",
        "git@github.com:",
    ] {
        assert!(fixture_url(&format!("{prefix}{repo}"), run));
        assert!(!fixture_url(&format!("{prefix}cbassuarez/nus.git"), run));
    }
    assert!(!fixture_url(&format!("https://example.org/{repo}"), run));
    assert!(!fixture_url(
        &format!("https://github.com/{repo}?extra=1"),
        run
    ));
}

#[test]
fn independent_processes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    #[cfg(windows)]
    let dir = crate::notes_store::windows_path(&dir);
    let first = model::new_id().unwrap();
    let retry = model::new_id().unwrap();
    let repository = |run: &str| dir.join(format!("nus-gate-{run}.git"));
    for (git, run) in [(false, &first), (true, &first), (true, &retry)] {
        let bare = repository(run);
        if git {
            assert!(Command::new("git")
                .args(["init", "--bare", "--quiet"])
                .arg(&bare)
                .status()
                .unwrap()
                .success());
        }
        println!("{} run {run}", if git { "Git" } else { "Folder" });
        let start = |role: &str| {
            let mut cmd = Command::new(env::current_exe().unwrap());
            cmd.args(["--ignored", "--exact", "gates::device", "--nocapture"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .env("NUS_GATE_RUN", run)
                .env("NUS_GATE_ROLE", role)
                .env_remove("NUS_GATE_GIT")
                .env_remove("NUS_GATE_FOLDER");
            if git {
                cmd.env("NUS_GATE_GIT", &bare);
            } else {
                cmd.env("NUS_GATE_FOLDER", &dir);
            }
            cmd.spawn().unwrap()
        };
        let relay = |from: &mut Child, to: &mut Child, step| {
            let line = message(from, step);
            writeln!(to.stdin.as_mut().unwrap(), "{line}").unwrap();
        };
        let mut desk = start("desk");
        let base = message(&mut desk, "base");
        let mut laptop = start("laptop");
        writeln!(laptop.stdin.as_mut().unwrap(), "{base}").unwrap();
        relay(&mut laptop, &mut desk, "laptop");
        relay(&mut desk, &mut laptop, "desk");
        relay(&mut laptop, &mut desk, "merged");
        assert!(laptop.wait().unwrap().success());
        let rotated = message(&mut desk, "rotated");
        assert!(desk.wait().unwrap().success());
        let mut recover = start("recover");
        writeln!(recover.stdin.as_mut().unwrap(), "{rotated}").unwrap();
        let recovered = message(&mut recover, "recovered");
        assert_eq!(recovered, rotated.replace("rotated", "recovered"));
        assert!(recover.wait().unwrap().success());
    }
    for (run, other) in [(&first, &retry), (&retry, &first)] {
        let bare = repository(run);
        let retained = Git::new(bare.to_str().unwrap(), &dir.join(format!("verify-{run}")));
        retained.before().unwrap();
        let head = || {
            let output = Command::new("git")
                .current_dir(&bare)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap();
            assert!(output.status.success());
            output.stdout
        };
        let before = head();
        let sent = dir.join(format!("wrong-key-{run}"));
        fs::create_dir(&sent).unwrap();
        fs::write(sent.join("me.json"), b"{}").unwrap();
        let wrong_key = key(other, 1);
        let rejected = nus_sync::exchange(&sent, "unrelated", &wrong_key, false, &[&retained]);
        assert!(!rejected.errors.is_empty() && rejected.pushed.is_empty());
        assert!(retained.manifests(&wrong_key).is_empty());
        assert_eq!(head(), before);
        let expected = seed(run).to_bytes();
        let rotated = key(run, 2);
        let store = Store::new(&retained.work, &rotated);
        assert!(!store.catalogs().unwrap().is_empty());
        assert_eq!(store.read(run, &sha256(&expected)).unwrap(), Some(expected));
    }
}
