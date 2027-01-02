use nus_sync::{backup::*, decode_any, new_key, paper_key};
use std::{fs, path::Path};

fn put(profile: &Path, rel: &str, value: &[u8]) {
    let path = profile.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
}

// Test vault keys are bound to canonical directory names. Reserve the key
// for this disposable destination, then let restore create the directory.
fn fresh_dest(path: &Path) {
    nus_vault::install_test_key(path).unwrap();
    fs::remove_dir(path).unwrap();
}

#[test]
fn portable_recovery_in_another_vault_keeps_saved_notes_and_excludes_machine_state() {
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("original");
    let dest = d.path().join("copy");
    let archive = d.path().join("travel.nusbackup");
    nus_vault::install_test_key(&source).unwrap();
    fresh_dest(&dest);
    let id = "0123456789abcdef0123456789abcdef";
    let version = format!("notes/.state/committed-v1/{id}/{}", "f".repeat(64));
    let head = format!("notes/{id}.md");
    let trash = format!("notes/.state/trash/{id}.json");
    let records = [
        ("memory.md", "private memory"),
        (head.as_str(), "private head"),
        (version.as_str(), "private predecessor"),
        (trash.as_str(), "private trash"),
        ("notes/.state/home.json", "private home"),
        ("notes/.state/history-v1.json", "private index"),
    ];
    for (name, text) in records {
        nus_vault::write_at(&source, &source.join(name), text.as_bytes()).unwrap();
    }
    put(&source,"settings.json",br#"{"theme":"paper","behavior":{"sync_git":"old","sync_folder":"path","sync_session":true,"then_layout":"startup","assistants":{"token":"SECRET"},"phone":true,"ui_font":"Example"}}"#);
    let receipt = br#"{"version":"0.0.4"}"#;
    put(&source, "mercury.json", receipt);
    put(&source, "themes/ink.theme", b"colour test");
    put(&source, "rules.luau", b"not automatic");
    put(&source, "layouts/launch.nus.luau", b"not launched");
    for name in [
        "session.json",
        "notes/.state/recovery/draft.json",
        "sync/key",
        "sync/forge.token",
        "passwords.json",
        "sites.json",
        "ports.json",
        "history",
        "browser/Cookies",
    ] {
        put(&source, name, b"do not transport");
    }
    let key = new_key();
    let info = export(&source, &archive, &key).unwrap();
    assert_eq!(info.notes, 1);
    assert_eq!(info.files, records.len() + 5);
    let raw = fs::read(&archive).unwrap();
    assert!(!raw
        .windows(7)
        .any(|b| b == b"private" || b == b"setting" || b == b"colours"));
    let words = paper_key(&key);
    let recovered = decode_any(&words).unwrap();
    assert_eq!(preview(&archive, &recovered).unwrap(), info);
    assert_eq!(restore(&archive, &dest, &recovered).unwrap(), info);
    assert_eq!(fs::read(dest.join("mercury.json")).unwrap(), receipt);
    for (name, text) in records {
        assert_eq!(
            nus_vault::read_at(&dest, &dest.join(name)).unwrap(),
            text.as_bytes()
        );
        let at_rest = fs::read(dest.join(name)).unwrap();
        assert_ne!(at_rest, text.as_bytes());
        assert_ne!(at_rest, fs::read(source.join(name)).unwrap());
    }
    let prefs: serde_json::Value =
        serde_json::from_slice(&fs::read(dest.join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        prefs,
        serde_json::json!({"theme":"paper","behavior":{"ui_font":"Example"}})
    );
    assert_eq!(
        fs::read(dest.join("themes/ink.theme")).unwrap(),
        b"colour test"
    );
    assert_eq!(
        fs::read(dest.join("review/rules.luau.txt")).unwrap(),
        b"not automatic"
    );
    assert_eq!(
        fs::read(dest.join("review/layouts/launch.nus.luau.txt")).unwrap(),
        b"not launched"
    );
    for name in [
        "sync",
        "notes/.state/recovery",
        "rules.luau",
        "layouts",
        "session.json",
        "passwords.json",
        "sites.json",
        "ports.json",
        "browser",
    ] {
        assert!(!dest.join(name).exists(), "{name}");
    }
    assert!(restore(&archive, &source, &key).is_err());
    assert_eq!(
        fs::read(source.join("sync/key")).unwrap(),
        b"do not transport"
    );
}

#[test]
fn no_replacement_or_partial_restore_on_unreadable_archives() {
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("profile");
    let dest = d.path().join("other");
    let archive = d.path().join("backup");
    let key = new_key();
    put(&source, "themes/hello.theme", b"one");
    export(&source, &archive, &key).unwrap();
    let raw = fs::read(&archive).unwrap();
    put(&source, "themes/hello.theme", b"two");
    assert!(export(&source, &archive, &key).is_err());
    assert_eq!(fs::read(&archive).unwrap(), raw);
    assert!(restore(&archive, &dest, &new_key()).is_err());
    assert!(!dest.exists());
    for bytes in [raw[..raw.len() - 1].to_vec(), {
        let mut damaged = raw.clone();
        damaged[30] ^= 0x08;
        damaged
    }] {
        fs::write(&archive, bytes).unwrap();
        assert!(preview(&archive, &key).is_err());
        assert!(restore(&archive, &dest, &key).is_err());
        assert!(!dest.exists());
    }
    fs::write(&archive, raw).unwrap();
    fs::create_dir(&dest).unwrap();
    assert!(restore(&archive, &dest, &key).is_err());
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
}

#[test]
fn snapshots_deduplicate_keep_ten_verified_versions_and_restore_an_older_copy() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("first");
    let dest = d.path().join("copy");
    nus_vault::install_test_key(&p).unwrap();
    fresh_dest(&dest);
    assert!(snapshots(&p).unwrap().is_empty());
    let mut created = Vec::new();
    for n in 0..12 {
        put(&p, "themes/t.theme", &[n]);
        let file = snapshot(&p).unwrap().unwrap();
        assert!(snapshot(&p).unwrap().is_none());
        assert_eq!(preview_snapshot(&p, &file).unwrap().files, 1);
        created.push(file);
    }
    let newest = snapshots(&p).unwrap();
    assert_eq!(
        newest,
        created.iter().rev().take(10).cloned().collect::<Vec<_>>()
    );
    assert!(!created[0].exists());
    restore_snapshot(&p, &newest[3], &dest).unwrap();
    assert_eq!(fs::read(dest.join("themes/t.theme")).unwrap(), [8]);
    assert_eq!(fs::read(p.join("themes/t.theme")).unwrap(), [11]);
    fs::write(&newest[0], b"incomplete").unwrap();
    assert!(snapshot(&p).unwrap().is_some());
    assert_eq!(fs::read(&newest[0]).unwrap(), b"incomplete");
    assert_eq!(snapshots(&p).unwrap().len(), 11);
    assert!(preview_snapshot(&p, &newest[9]).is_ok());
}

#[cfg(unix)]
#[test]
fn linked_data_and_busy_writers_do_not_publish_partial_copies() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("profile");
    let archive = d.path().join("backup");
    let key = new_key();
    put(&p, "me.json", b"{}");
    put(&p, "notes/.state/.writer.lock", b"");
    let busy = fs::File::open(p.join("notes/.state/.writer.lock")).unwrap();
    busy.lock().unwrap();
    assert!(export(&p, &archive, &key).is_err());
    assert!(!archive.exists());
    drop(busy);
    std::os::unix::fs::symlink(d.path(), p.join("themes")).unwrap();
    assert!(export(&p, &archive, &key).is_err());
    assert!(!archive.exists());
}
