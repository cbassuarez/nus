//! macOS Keychain or Windows Credential Manager, explicit opt-in only.
//! Run with NUS_NOTES_KEYCHAIN_GATE=temporary
//! cargo test --offline --locked --manifest-path scripts/notes-sync-check/Cargo.toml
//! --lib keychain::native_recovery -- --ignored --exact --nocapture --test-threads=1
//! No injected vault key. The app provisions an independent native item for
//! each empty profile. A child receives only hashes, never a key or a path.
use crate::{
    notes_history as history,
    notes_model::{sha256, Document},
    notes_session,
    notes_store::{Home, NoteError, WriteCap},
    protected_state,
};
use nus_sync::Folder;
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const PREFIX: &str = "nus-notes-keychain-";
const ID: &str = "2b050c314c624cd4b8250ec82276434c";
const OPT_IN: &str = "NUS_NOTES_KEYCHAIN_GATE";

struct NativeItem {
    profile: PathBuf,
    marker: String,
    live: bool,
}

impl NativeItem {
    fn create(root: &Path, role: &str) -> Self {
        let profile = root.join(role).join("profile");
        fs::create_dir_all(&profile).unwrap();
        assert!(fs::read_dir(&profile).unwrap().next().is_none());
        assert_eq!(profile.canonicalize().unwrap(), profile);
        let created = nus_vault::available(&profile);
        let marker = nus_vault::key_identifier(&profile)
            .unwrap()
            .unwrap_or_else(|| {
                panic!(
                    "No native item marker in the fresh profile. Provisioning result {created:?}"
                )
            });
        let item = Self {
            profile,
            marker,
            live: true,
        };
        created.unwrap();
        eprintln!("{role} native credential created in fresh profile");
        item
    }

    // The only deletion path checks the exact public marker seen at creation.
    // erase_key drops the vault cache and leaves the marker for the lock test.
    fn erase(&mut self) -> io::Result<()> {
        if self.live {
            if self.profile.canonicalize()? != self.profile
                || nus_vault::key_identifier(&self.profile)?.as_ref() != Some(&self.marker)
            {
                return Err(io::Error::other(
                    "Unexpected fixture identity, refusing deletion",
                ));
            }
            nus_vault::erase_key(&self.profile)?;
            self.live = false;
        }
        Ok(())
    }

    fn remove_and_check_lock(&mut self) {
        let path = self.profile.join("notes").join(format!("{ID}.md"));
        let sealed = fs::read(&path).unwrap();
        assert!(sealed.starts_with(b"NUSENC01"));
        self.erase().unwrap();
        assert!(matches!(
            Home::personal(&self.profile, None),
            Err(NoteError::Locked)
        ));
        assert!(protected_state::read(&path).is_err());
        assert!(protected_state::write(&path, b"must stay locked").is_err());
        assert_eq!(fs::read(path).unwrap(), sealed);
        eprintln!("Native item removed, reads and writes locked, original ciphertext intact");
    }

    fn check_in_fresh_process(&self, stage: &str, versions: &[String]) {
        let mut child = Command::new(env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "keychain::native_recovery",
                "--nocapture",
            ])
            .current_dir(self.profile.parent().unwrap())
            .env(OPT_IN, "child")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let receipt = (stage, sha256(self.marker.as_bytes()), versions);
        serde_json::to_writer(child.stdin.take().unwrap(), &receipt).unwrap();
        let expected = format!(
            "verified {stage} {} {}",
            child.id(),
            sha256(versions.join("\n").as_bytes())
        );
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success()
                && String::from_utf8_lossy(&result.stdout)
                    .lines()
                    .any(|line| line == expected),
            "failed {stage}"
        );
        eprintln!("{expected} (three exact revisions and parent links)");
    }
}

impl Drop for NativeItem {
    fn drop(&mut self) {
        if let Err(e) = self.erase() {
            eprintln!("Native fixture cleanup failed: {e}");
        }
    }
}

fn save_key(profile: &Path, key: &[u8; 32]) -> Result<(), String> {
    let path = profile.join("sync").join("key");
    protected_state::write(&path, nus_sync::encode_key(key).as_bytes())
        .map_err(|e| e.to_string())?;
    // Match syncui::save_key. Windows flushes the file before replacement
    // and cannot open a directory as a regular File to sync it.
    #[cfg(unix)]
    fs::File::open(path.parent().unwrap())
        .and_then(|d| d.sync_all())
        .map_err(|e| e.to_string())?;
    assert!(fs::read(&path).unwrap().starts_with(b"NUSENC01"));
    assert!(
        nus_sync::decode_key(&protected_state::read_text(&path).unwrap()).as_ref() == Some(key)
    );
    Ok(())
}

fn child() {
    let (stage, marker_hash, versions): (String, String, Vec<String>) =
        serde_json::from_reader(io::stdin().take(2048)).unwrap();
    let dir = env::current_dir().unwrap().canonicalize().unwrap();
    let root = dir.parent().unwrap();
    assert_eq!(
        root.parent().unwrap(),
        env::temp_dir().canonicalize().unwrap()
    );
    assert!(root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with(PREFIX));
    let role = match stage.as_str() {
        "rotated" => "source",
        "recover" | "offline" => "restored",
        _ => panic!("invalid fixture stage"),
    };
    assert_eq!(dir, root.join(role));
    let profile = dir.join("profile");
    assert_eq!(profile.canonicalize().unwrap(), profile);
    let marker = nus_vault::key_identifier(&profile).unwrap().unwrap();
    assert!(sha256(marker.as_bytes()) == marker_hash);

    // No cache, IPC key handoff or fallback. Reopen the OS-encrypted sync key.
    notes_session::set_profile(&profile);
    let text = protected_state::read_text(&profile.join("sync").join("key")).unwrap();
    let key = nus_sync::decode_key(&text).unwrap();
    assert!(history::enabled(&profile, &key));
    let home = Home::personal(&profile, Some(&WriteCap::test())).unwrap();
    if stage == "recover" {
        assert!(home.list().unwrap().is_empty());
        let folder = Folder {
            root: root.join("carrier"),
        };
        let r = history::sync(
            &profile,
            role,
            &key,
            false,
            &[(folder.root.clone(), &folder)],
            &Default::default(),
        );
        assert!(r.errors.is_empty(), "{r:?}");
    }
    let hist = history::history(&home, ID).unwrap();
    assert!(hist.forks.is_empty() && hist.versions.iter().all(|v| !v.boundary));
    assert_eq!(hist.versions.len(), 3);
    assert_eq!(versions.len(), 3);
    assert_eq!(&hist.current, versions.last().unwrap());
    for (i, hash) in versions.iter().enumerate() {
        let bytes = home.archived(ID, hash).unwrap();
        assert_eq!(sha256(&bytes), *hash);
        let doc = Document::parse(&bytes).unwrap();
        assert_eq!(doc.revision(), i as u64 + 1);
        assert_eq!(
            doc.meta["nus"]["previous_sha256"].as_str(),
            i.checked_sub(1).map(|j| versions[j].as_str())
        );
    }
    println!(
        "\nverified {stage} {} {}",
        std::process::id(),
        sha256(versions.join("\n").as_bytes())
    );
}

#[test]
#[ignore = "native credentials, requires NUS_NOTES_KEYCHAIN_GATE=temporary"]
fn native_recovery() {
    match env::var(OPT_IN).as_deref() {
        Ok("child") => return child(),
        Ok("temporary") => (),
        _ => panic!("explicit temporary credential fixture opt-in required"),
    }
    let temp = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut source = NativeItem::create(&root, "source");
    let profile = &source.profile;
    notes_session::set_profile(profile);
    let cap = WriteCap::test();
    let home = Home::personal(profile, Some(&cap)).unwrap();
    let (old, new) = (nus_sync::new_key(), nus_sync::new_key());
    save_key(profile, &old).unwrap();
    history::set_enabled(profile, &old, true).unwrap();

    let mut doc = Document::new(ID, "Synthetic Keychain check", true, 1_700_000_000);
    doc.body = "Temporary notebook αβγ\n".repeat(1024);
    let snap = home.create(&cap, doc).unwrap();
    let mut versions = vec![snap.base.sha256.unwrap()];
    for line in ["Second version\n", "Third version\n"] {
        let mut snap = home.open(&snap.path).unwrap();
        snap.doc.body.push_str(line);
        let (ack, _) = home.commit(&cap, &snap.path, &snap.base, snap.doc).unwrap();
        versions.push(ack.sha256);
    }
    let folder = Folder {
        root: root.join("carrier"),
    };
    fs::create_dir(&folder.root).unwrap();
    let roots = [(folder.root.clone(), &folder as &dyn nus_sync::Carrier)];
    let r = history::sync(profile, "source", &old, false, &roots, &Default::default());
    assert!(r.errors.is_empty(), "{r:?}");
    let (r, rotated) = history::rotate(profile, "source", &old, &new, false, &roots, || {
        save_key(profile, &new)
    });
    assert!(rotated && r.errors.is_empty(), "{r:?}");
    source.check_in_fresh_process("rotated", &versions);
    source.remove_and_check_lock();

    // Simulate a retained recovery code on a new device after loss of the
    // original local key. Only the new sync key and the carrier survive.
    let mut restored = NativeItem::create(&root, "restored");
    assert!(source.marker != restored.marker);
    save_key(&restored.profile, &new).unwrap();
    history::set_enabled(&restored.profile, &new, true).unwrap();
    restored.check_in_fresh_process("recover", &versions);
    fs::rename(&folder.root, root.join("detached")).unwrap();
    restored.check_in_fresh_process("offline", &versions);
    restored.remove_and_check_lock();
    eprintln!("PASS native Notes recovery on {}", env::consts::OS);
}
