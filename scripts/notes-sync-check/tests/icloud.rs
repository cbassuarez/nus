//! Explicit, synthetic-only iCloud Drive delivery check. See ICLOUD.md.
//! A proof of transport requires observing the independent client as well.
use nus_sync::{enrollment, exchange, Carrier, Folder};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const KEY: [u8; 32] = *b"nus-fixture-not-a-secret-0000000";
const INPUT: &str = "themes/icloud.theme";
const REPLY: &str = "themes/reply.theme";

fn slot(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b,b'0'..=b'9' | b'a'..=b'f'))
}

fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

fn root(stage: &str, run: &str, local: Option<PathBuf>) -> PathBuf {
    assert!(slot(run), "Expected 16 lowercase hexadecimal digits");
    let name = format!("nus-sync-check-{run}");
    if let Some(path) = local {
        assert!(matches!(stage, "receive" | "verify" | "verify-copy"));
        assert!(path.is_absolute() && path.ends_with(&name));
        assert_eq!(
            path.canonicalize().unwrap(),
            path,
            "Use a canonical test root"
        );
        return path;
    }
    assert!(
        cfg!(target_os = "macos"),
        "Direct iCloud Drive requires macOS"
    );
    let drive = PathBuf::from(env::var_os("HOME").unwrap())
        .join("Library/Mobile Documents/com~apple~CloudDocs");
    assert!(
        drive.is_absolute() && drive.is_dir() && !drive.is_symlink(),
        "iCloud Drive unavailable"
    );
    drive.join(name)
}

struct Peer {
    tmp: tempfile::TempDir,
    profile: PathBuf,
    device: String,
}

impl Peer {
    fn fresh() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        nus_vault::install_test_key(&profile).unwrap();
        let device = enrollment::device_id(&profile).unwrap();
        // Avoid collecting the machine's real name in the manifest.
        fs::write(profile.join("sync/device"), "iCloud test").unwrap();
        Self {
            tmp,
            profile,
            device,
        }
    }

    fn send(&self, path: &Path) {
        let folder = Folder {
            root: path.to_owned(),
        };
        fs::create_dir(path).expect("Refusing to overwrite an existing carrier");
        let report = exchange(&self.profile, &self.device, &KEY, false, &[&folder]);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.pulled.is_empty());
    }

    // A normal exchange publishes a manifest for the new device. Perform
    // that exchange on a byte-for-byte local copy, so verification adds
    // nothing to iCloud and Outbound remains an immutable comparison.
    fn receive(&self, path: &Path, reply: bool) -> (String, String) {
        let local = self.tmp.path().join("inbox");
        let hash = snapshot(path, &local, reply);
        let folder = Folder { root: local };
        assert_eq!(enrollment::inspect(&folder.root, &KEY).unwrap(), 1);
        let m = folder.manifests(&KEY).pop().unwrap();
        assert_ne!(m.device, self.device);
        assert_eq!(m.label, "iCloud test");
        assert!(m.removed.is_empty());
        assert_eq!(m.files.len(), if reply { 2 } else { 1 });
        assert!(m.files.contains_key(INPUT));
        assert_eq!(m.files.contains_key(REPLY), reply);
        nus_sync::prefer_incoming(&self.profile, &KEY).unwrap();
        let report = exchange(&self.profile, &self.device, &KEY, false, &[&folder]);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.pulled.len(), m.files.len());
        for rel in m.files.keys() {
            assert!(report.pulled.contains(&(rel.clone(), m.device.clone())));
        }
        (hash, m.device)
    }

    fn check(&self, rel: &str, expected: &str) {
        assert_eq!(
            digest(&fs::read(self.profile.join(rel)).unwrap()),
            digest(expected.as_bytes())
        );
    }
}

// Only copy the exact, bounded NUS fixture shape, never links or nested
// trees from a downloaded archive. Finder may add .DS_Store while browsing.
fn entries(path: &Path) -> Vec<fs::DirEntry> {
    assert!(
        path.symlink_metadata().unwrap().is_dir(),
        "Carrier must be a real directory"
    );
    let mut list: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(Result::unwrap)
        .filter(|e| e.file_name() != ".DS_Store")
        .take(4)
        .collect();
    list.sort_by_key(|e| e.file_name());
    list
}

fn snapshot(src: &Path, dst: &Path, reply: bool) -> String {
    let dirs = entries(src);
    assert_eq!(dirs.len(), 1, "Expected exactly one device");
    let device = dirs[0].file_name().into_string().unwrap();
    assert!(slot(&device));
    let files = entries(&dirs[0].path());
    assert_eq!(
        files.len(),
        if reply { 3 } else { 2 },
        "Wait for all encrypted files to download"
    );
    let dest = dst.join(&device);
    fs::create_dir(dst).unwrap();
    fs::create_dir(&dest).unwrap();
    let mut hash = Sha256::new();
    hash.update(&device);
    for file in files {
        let name = file.file_name().into_string().unwrap();
        assert!(name == "manifest.enc" || name.strip_suffix(".enc").is_some_and(slot));
        let meta = file.path().symlink_metadata().unwrap();
        assert!(meta.is_file() && meta.len() <= 65536);
        let bytes = fs::read(file.path()).unwrap();
        hash.update(&name);
        hash.update(Sha256::digest(&bytes));
        fs::write(dest.join(name), bytes).unwrap();
    }
    format!("{:x}", hash.finalize())
}

fn run_stage(path: &Path, stage: &str, run: &str) {
    let outbound = path.join("Outbound");
    let reply = path.join("Reply");
    let sender = Peer::fresh();
    let challenge = |id: &str| format!("NUS synthetic iCloud edit {run} {id}");
    let response = |hash: &str, id: &str| format!("NUS synthetic iCloud reply {run} {hash} {id}");
    if stage == "seed" {
        fs::create_dir(path).expect("Use a fresh run ID. Existing folders are never reused");
        fs::create_dir(sender.profile.join("themes")).unwrap();
        fs::write(sender.profile.join(INPUT), challenge(&sender.device)).unwrap();
        sender.send(&outbound);
    }
    assert!(path.symlink_metadata().unwrap().is_dir());
    let receiver = Peer::fresh();
    let (out_hash, original) = receiver.receive(&outbound, false);
    let input = challenge(&original);
    receiver.check(INPUT, &input);
    eprintln!(
        "NUS {stage} {run} outbound_sha256={out_hash} input_sha256={}",
        digest(input.as_bytes())
    );
    if stage == "seed" {
        assert_eq!(original, sender.device);
        eprintln!("SEEDED locally. Confirm iCloud delivery separately.");
        return;
    }
    if stage == "verify-copy" {
        let (copy_hash, source) = sender.receive(&path.join("Returned"), false);
        assert_eq!(copy_hash, out_hash);
        assert_eq!(source, original);
        sender.check(INPUT, &input);
        eprintln!("PASS returned copy matches original. This checks transport only.");
        return;
    }
    if stage == "receive" {
        fs::write(
            receiver.profile.join(REPLY),
            response(&out_hash, &receiver.device),
        )
        .unwrap();
        receiver.send(&reply);
    }
    let (reply_hash, responder) = sender.receive(&reply, true);
    assert_ne!(responder, original);
    if stage == "receive" {
        assert_eq!(responder, receiver.device);
    }
    let text = response(&out_hash, &responder);
    sender.check(INPUT, &input);
    sender.check(REPLY, &text);
    if stage == "verify" {
        replay_late_manifest(&reply, &input, &text);
    }
    eprintln!(
        "PASS {stage} {run} reply_tree_sha256={reply_hash} reply_sha256={}",
        digest(text.as_bytes())
    );
}

// iCloud.com can deliver both encrypted files before their manifest.
// Replay that order on a private copy. Never move a file in the carrier.
fn replay_late_manifest(reply: &Path, input: &str, response: &str) {
    let peer = Peer::fresh();
    let folder = Folder {
        root: peer.tmp.path().join("delayed"),
    };
    snapshot(reply, &folder.root, true);
    let manifest = entries(&folder.root)[0].path().join("manifest.enc");
    let held = peer.tmp.path().join("held");
    fs::rename(&manifest, &held).unwrap();
    nus_sync::prefer_incoming(&peer.profile, &KEY).unwrap();
    let sync = || exchange(&peer.profile, &peer.device, &KEY, false, &[&folder]);

    let waiting = sync();
    assert!(!waiting.errors.is_empty(), "An incomplete join must wait");
    assert!(waiting.pulled.is_empty() && waiting.pushed.is_empty());
    assert!(!peer.profile.join(INPUT).exists() && !peer.profile.join(REPLY).exists());
    assert!(folder.manifests(&KEY).is_empty());

    fs::rename(&held, &manifest).unwrap();
    let resumed = sync();
    assert!(
        resumed.errors.is_empty() && resumed.kept.is_empty(),
        "{resumed:?}"
    );
    assert_eq!(resumed.pulled.len(), 2);
    peer.check(INPUT, input);
    peer.check(REPLY, response);

    let repeated = sync();
    assert_eq!(repeated, nus_sync::Report::default());
    peer.check(INPUT, input);
    peer.check(REPLY, response);
    eprintln!("PASS local replay: waited for manifest, imported both files, then no changes");
}

#[test]
#[ignore = "Opt-in only. Uses a new synthetic iCloud Drive folder"]
fn icloud() {
    let stage = env::var("NUS_ICLOUD_STAGE").unwrap();
    assert!(matches!(
        stage.as_str(),
        "seed" | "receive" | "verify" | "verify-copy"
    ));
    let run = env::var("NUS_ICLOUD_RUN").unwrap();
    let path = root(
        &stage,
        &run,
        env::var_os("NUS_ICLOUD_TEST_ROOT").map(PathBuf::from),
    );
    run_stage(&path, &stage, &run);
}

#[test]
fn local_only_fixture() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let run = "0123456789abcdef";
    let path = tmp.path().join(format!("nus-sync-check-{run}"));
    run_stage(&path, "seed", run);
    assert!(!path.join("Reply").exists());
    run_stage(&path, "receive", run);
    run_stage(&path, "verify", run);
    snapshot(&path.join("Outbound"), &path.join("Returned"), false);
    run_stage(&path, "verify-copy", run);
    Ok(())
}

#[test]
fn reply_must_match_exact_outbound_snapshot() -> io::Result<()> {
    // Same run name, distinct device identities and independently sealed data.
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let id = "0123456789abcdef";
    let left = a.path().join(id);
    let right = b.path().join(id);
    run_stage(&left, "seed", id);
    run_stage(&right, "seed", id);
    run_stage(&left, "receive", id);
    snapshot(&left.join("Reply"), &right.join("Reply"), true);
    assert!(std::panic::catch_unwind(|| run_stage(&right, "verify", id)).is_err());
    assert!(std::panic::catch_unwind(|| run_stage(&left, "seed", id)).is_err());
    assert!(std::panic::catch_unwind(|| run_stage(&left, "receive", id)).is_err());
    run_stage(&left, "verify", id);
    Ok(())
}

#[test]
fn override_requires_a_scoped_existing_receiver() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let id = "0123456789abcdef";
    let dir = tmp
        .path()
        .canonicalize()?
        .join(format!("nus-sync-check-{id}"));
    fs::create_dir(&dir)?;
    assert_eq!(root("verify", id, Some(dir.clone())), dir);
    assert!(std::panic::catch_unwind(|| root("seed", id, Some(dir.clone()))).is_err());
    assert!(std::panic::catch_unwind(|| root("receive", id, Some(tmp.path().to_owned()))).is_err());
    assert!(std::panic::catch_unwind(|| root("verify", "../other", Some(dir.clone()))).is_err());
    assert_eq!(fs::read_dir(dir)?.count(), 0);
    Ok(())
}
