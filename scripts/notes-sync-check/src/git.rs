//! Exercise the production profile and Notes exchange against one local
//! bare repository and independent working copies for each device.
use crate::{
    fixtures::{Device, Pair},
    notes_history,
    notes_model::{new_id, sha256, Document},
    notes_store::WriteCap,
};
use nus_sync::{Git, Report};
use std::{collections::HashSet, fs, path::Path, process::Command};

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn head(repo: &Path) -> String {
    git(repo, &["rev-parse", "HEAD"])
}

fn exchange(device: &Device, name: &str, key: &[u8; 32], carrier: &Git) -> Report {
    device.select();
    notes_history::sync(
        &device.profile,
        name,
        key,
        false,
        &[(carrier.work.clone(), carrier)],
        &HashSet::new(),
    )
}

fn success(report: Report) {
    assert!(report.errors.is_empty(), "{report:?}");
}

#[test]
fn cold_join_then_retry_a_saved_note_without_another_commit() {
    let pair = Pair::new();
    let (a, b) = (&pair.a, &pair.b);
    git(&pair.carrier, &["init", "--bare", "--quiet", "remote.git"]);
    let remote = pair.carrier.join("remote.git");
    let url = remote.to_str().unwrap();
    let desk = Git::new(url, &pair.carrier.join("desk"));
    let laptop = Git::new(url, &pair.carrier.join("laptop"));
    for device in [a, b] {
        device.select();
        notes_history::set_enabled(&device.profile, &pair.key, true).unwrap();
    }

    a.select();
    fs::write(a.profile.join("rules.luau"), "-- desk rules").unwrap();
    let id = new_id().unwrap();
    let mut doc = Document::new(&id, "Travel notebook", true, 1_700_000_000);
    doc.body.push_str("First entry\n");
    let created = a.home.create(&WriteCap::test(), doc).unwrap();
    let first = a.home.read_file(&created.path).unwrap();
    success(exchange(a, "desk", &pair.key, &desk));
    assert!(!laptop.work.exists());
    success(exchange(b, "laptop", &pair.key, &laptop));
    assert_eq!(
        fs::read(b.profile.join("rules.luau")).unwrap(),
        b"-- desk rules"
    );
    let path = b.home.head_path(&id, "");
    assert_eq!(b.home.read_file(&path).unwrap(), first);

    let mut edit = b.home.open(&path).unwrap();
    edit.doc.body.push_str("Saved on the laptop\n");
    b.home
        .commit(&WriteCap::test(), &path, &edit.base, edit.doc)
        .unwrap();
    let second = b.home.read_file(&path).unwrap();
    assert_ne!(second, first);

    // Fetch still works, but the new commit cannot reach the bare repo.
    let before = head(&remote);
    git(
        &laptop.work,
        &["remote", "set-url", "--push", "origin", "../missing.git"],
    );
    let failed = exchange(b, "laptop", &pair.key, &laptop);
    assert!(!failed.errors.is_empty());
    let pending = head(&laptop.work);
    assert_ne!(pending, before);
    assert_eq!(head(&remote), before);
    assert!(git(&laptop.work, &["status", "--porcelain"]).is_empty());

    git(
        &laptop.work,
        &["remote", "set-url", "--push", "origin", url],
    );
    for _ in 0..2 {
        success(exchange(b, "laptop", &pair.key, &laptop));
        assert_eq!(head(&remote), pending);
        assert_eq!(head(&laptop.work), pending);
    }
    success(exchange(a, "desk", &pair.key, &desk));
    assert_eq!(a.home.read_file(&created.path).unwrap(), second);
    assert_eq!(a.home.archived(&id, &sha256(&first)).unwrap(), first);
    let settled = head(&remote);
    success(exchange(a, "desk", &pair.key, &desk));
    assert_eq!(head(&remote), settled);
    assert_eq!(head(&desk.work), settled);

    // A brand new clone must be sufficient after rotation. It has no
    // access to either original profile, their vaults or their Git caches.
    let next = nus_sync::new_key();
    let (report, rotated) = notes_history::rotate(
        &a.profile,
        "desk",
        &pair.key,
        &next,
        false,
        &[(desk.work.clone(), &desk)],
        || Ok(()),
    );
    success(report);
    assert!(rotated);
    let cold = Pair::new();
    let receiver = Git::new(url, &pair.carrier.join("recovery"));
    cold.a.select();
    notes_history::set_enabled(&cold.a.profile, &next, true).unwrap();
    success(exchange(&cold.a, "recovered", &next, &receiver));
    let restored = cold.a.home.head_path(&id, "");
    assert_eq!(cold.a.home.read_file(&restored).unwrap(), second);
    assert_eq!(cold.a.home.archived(&id, &sha256(&first)).unwrap(), first);
    assert!(nus_sync::notes::Store::new(&receiver.work, &pair.key)
        .catalogs()
        .unwrap()
        .is_empty());
}
