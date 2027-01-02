use nus_sync::enrollment::{has_profile, inspect, preview};
use nus_sync::{exchange, new_key, Carrier, Folder};
use std::fs;

#[test]
fn different_key_cannot_publish_into_an_existing_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let carrier = Folder {
        root: tmp.path().join("carrier"),
    };
    let first = tmp.path().join("one");
    let second = tmp.path().join("two");
    for p in [&first, &second] {
        fs::create_dir_all(p).unwrap();
        fs::write(p.join("me.json"), b"{}").unwrap();
    }
    let key = new_key();
    assert!(exchange(&first, "one", &key, false, &[&carrier])
        .errors
        .is_empty());
    let wrong = new_key();
    let report = exchange(&second, "two", &wrong, false, &[&carrier]);
    assert!(!report.errors.is_empty());
    assert!(report.pushed.is_empty() && carrier.manifests(&wrong).is_empty());
    assert_eq!(fs::read_dir(&carrier.root).unwrap().count(), 1);
    assert_eq!(carrier.manifests(&key).len(), 1);
}

#[test]
fn two_macbooks_have_distinct_slots_across_restart_and_rename() {
    use nus_sync::enrollment::device_id;
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    for p in [&a, &b] {
        fs::create_dir_all(p.join("sync")).unwrap();
        fs::write(p.join("sync/device"), "MacBook").unwrap();
    }
    let (one, two) = (device_id(&a).unwrap(), device_id(&b).unwrap());
    assert_ne!(one, two);
    let key = new_key();
    let folder = Folder {
        root: dir.path().join("shared"),
    };
    fs::write(a.join("me.json"), b"{}").unwrap();
    assert!(exchange(&a, &one, &key, false, &[&folder])
        .errors
        .is_empty());
    assert_eq!(exchange(&b, &two, &key, false, &[&folder]).pulled.len(), 1);
    assert_eq!(fs::read(b.join("me.json")).unwrap(), b"{}");
    assert_eq!(folder.manifests(&key).len(), 2);
    fs::write(a.join("sync/device"), "Renamed").unwrap();
    assert_eq!(device_id(&a).unwrap(), one);
    fs::write(a.join("sync/device-id"), b"").unwrap();
    assert!(device_id(&a).is_err());
}

#[test]
fn disconnected_drive_is_not_a_new_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("unmounted");
    assert!(nus_sync::enrollment::inspect(&path, &new_key()).is_err());
    assert!(!path.exists());
}

#[test]
fn files_arriving_before_the_index_cannot_create_a_second_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cloud");
    fs::create_dir(&root).unwrap();
    let carrier = Folder { root: root.clone() };
    let a = tmp.path().join("desktop");
    let b = tmp.path().join("laptop");
    for p in [&a, &b] {
        fs::create_dir(p).unwrap();
        fs::write(p.join("me.json"), "{}").unwrap();
    }
    fs::write(root.join(".DS_Store"), "").unwrap();
    assert!(!has_profile(&root).unwrap());
    let key = new_key();
    let wrong = new_key();
    let empty = preview(&root, &wrong, false, false).unwrap();
    assert_eq!(empty.devices, 0);
    assert!(exchange(&a, "a", &key, false, &[&carrier])
        .errors
        .is_empty());
    let slot = fs::read_dir(&root)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.path().is_dir())
        .unwrap()
        .path();
    let index = slot.join("manifest.enc");
    let held = tmp.path().join("delayed");
    fs::rename(&index, &held).unwrap();
    assert!(has_profile(&root).is_err());
    assert!(inspect(&root, &key).is_err());
    assert!(preview(&root, &wrong, false, false).is_err());
    let result = exchange(&b, "b", &wrong, false, &[&carrier]);
    assert!(!result.errors.is_empty() && result.pushed.is_empty());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    fs::rename(held, &index).unwrap();
    assert!(has_profile(&root).unwrap());
    assert!(preview(&root, &wrong, false, false).is_err());
    assert_eq!(preview(&root, &key, false, false).unwrap().devices, 1);
    assert!(exchange(&b, "b", &key, false, &[&carrier])
        .errors
        .is_empty());
    assert_eq!(inspect(&root, &key).unwrap(), 2);
}

#[test]
fn only_the_interrupted_writer_can_resume_an_unpublished_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let carrier = Folder {
        root: tmp.path().join("cloud"),
    };
    let key = new_key();
    carrier.write(&key, "one", "me.json", b"{}").unwrap();
    let profile = tmp.path().join("profile");
    fs::create_dir(&profile).unwrap();
    fs::write(profile.join("me.json"), "{}").unwrap();
    assert!(carrier.check_key(&key).is_err());
    assert!(carrier.checked_manifests(&key, "two").is_err());
    assert!(carrier.checked_manifests(&new_key(), "one").is_err());
    let slot = fs::read_dir(&carrier.root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let placeholder = slot.join(".manifest.enc.icloud");
    fs::write(&placeholder, "").unwrap();
    assert!(carrier.checked_manifests(&key, "one").is_err());
    fs::remove_file(placeholder).unwrap();
    assert!(exchange(&profile, "one", &key, false, &[&carrier])
        .errors
        .is_empty());
    assert_eq!(inspect(&carrier.root, &key).unwrap(), 1);
}

#[test]
fn placeholders_and_unrelated_files_are_not_an_empty_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let key = new_key();
    for name in [".0123456789abcdef.icloud", "README.md", "0123456789abcdef"] {
        fs::write(root.join(name), "").unwrap();
        assert!(has_profile(root).is_err());
        assert!(preview(root, &key, false, false).is_err());
        fs::remove_file(root.join(name)).unwrap();
    }
    let slot = root.join("0123456789abcdef");
    fs::create_dir(&slot).unwrap();
    assert!(has_profile(root).is_err());
    fs::write(slot.join(".manifest.enc.icloud"), "").unwrap();
    assert!(has_profile(root).is_err());
}

#[test]
fn review_matches_transfer_policy_and_requires_only_selected_files() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("source");
    nus_vault::install_test_key(&profile).unwrap();
    let carrier = Folder {
        root: tmp.path().join("carrier"),
    };
    let key = new_key();
    fs::create_dir(profile.join("themes")).unwrap();
    fs::write(profile.join("themes/a"), "theme").unwrap();
    fs::write(profile.join("session.json"), r#"{"tabs":[]}"#).unwrap();
    fs::write(profile.join("memory.md"), "fixture").unwrap();
    let sent = exchange(&profile, "a", &key, true, &[&carrier]);
    assert!(sent.errors.is_empty(), "{sent:?}");
    let review = |personal, session| preview(&carrier.root, &key, personal, session);
    for (p, s, count) in [
        (false, false, 1),
        (false, true, 2),
        (true, false, 2),
        (true, true, 3),
    ] {
        let seen = review(p, s).unwrap();
        assert_eq!((seen.included, seen.excluded), (count, 3 - count));
    }
    let first = review(false, false).unwrap();
    let slot = fs::read_dir(&carrier.root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let held = tmp.path().join("held");
    for file in fs::read_dir(&slot).unwrap().map(Result::unwrap) {
        if file.file_name() == "manifest.enc" {
            continue;
        }
        fs::rename(file.path(), &held).unwrap();
        assert!(review(true, true).is_err());
        if carrier.read(&key, "a", "themes/a").is_some() {
            assert_eq!(first, review(false, false).unwrap());
        } else {
            assert!(review(false, false).is_err());
        }
        fs::rename(&held, file.path()).unwrap();
    }
    assert_eq!(review(false, false).unwrap(), first);
}

#[test]
fn review_fingerprint_tracks_changes_with_the_same_file_count_and_other_generations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let folder = Folder {
        root: root.to_owned(),
    };
    let key = new_key();
    let mut index = nus_sync::Manifest {
        device: "first".into(),
        label: "Zed".into(),
        ..Default::default()
    };
    folder.write_manifest(&key, &index).unwrap();
    let first = preview(root, &key, false, false).unwrap();
    assert_eq!(first, preview(root, &key, false, false).unwrap());
    index.at += 1;
    folder.write_manifest(&key, &index).unwrap();
    let second = preview(root, &key, false, false).unwrap();
    assert_ne!(first.fingerprint, second.fingerprint);
    index.device = "second".into();
    index.label = "Ada".into();
    folder.write_manifest(&key, &index).unwrap();
    let both = preview(root, &key, false, false).unwrap();
    assert_eq!(both.labels, ["Ada", "Zed"]);
    let old = new_key();
    folder.write_manifest(&old, &index).unwrap();
    let migrated = preview(root, &key, false, false).unwrap();
    assert_ne!(both.fingerprint, migrated.fingerprint);
    assert_eq!((migrated.devices, migrated.unmatched), (2, 1));
    assert_eq!(inspect(root, &old).unwrap(), 1);
    assert!(inspect(root, &new_key()).is_err());
}

#[test]
fn review_deduplicates_peer_copies_and_honors_retired_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let folder = Folder {
        root: root.to_owned(),
    };
    let key = new_key();
    let entry = nus_sync::Entry {
        written: 10,
        size: 3,
        hash: blake3::hash(b"old").to_hex().to_string(),
    };
    let mut index = nus_sync::Manifest::default();
    for device in ["device-a", "device-b"] {
        index.device = device.into();
        for name in ["themes/live", "themes/retired"] {
            folder.write(&key, device, name, b"old").unwrap();
            index.files.insert(name.into(), entry.clone());
        }
        folder.write_manifest(&key, &index).unwrap();
    }
    assert_eq!(preview(root, &key, false, false).unwrap().included, 2);
    index.files.remove("themes/retired");
    index.removed.insert("themes/retired".into(), entry);
    folder.write_manifest(&key, &index).unwrap();
    let review = preview(root, &key, false, false).unwrap();
    assert_eq!(
        (review.devices, review.included, review.excluded),
        (2, 1, 0)
    );
}

#[test]
fn review_shows_only_a_verified_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("sender");
    fs::create_dir(&profile).unwrap();
    fs::write(
        profile.join("me.json"),
        r#"{"name":"Orion","face":{"Emoji":"🪐"}}"#,
    )
    .unwrap();
    let folder = Folder {
        root: tmp.path().join("carrier"),
    };
    let key = new_key();
    assert!(exchange(&profile, "sender", &key, false, &[&folder])
        .errors
        .is_empty());
    let p = preview(&folder.root, &key, false, false).unwrap();
    assert_eq!(p.profile_name.as_deref(), Some("Orion"));
    assert_eq!(p.profile_emoji.as_deref(), Some("🪐"));
    let file = folder
        .root
        .join(nus_sync::carrier_path(&key, "sender", "me.json"));
    let mut bytes = fs::read(&file).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(file, bytes).unwrap();
    assert!(preview(&folder.root, &key, false, false).is_err());
}
