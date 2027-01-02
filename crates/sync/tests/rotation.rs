use nus_sync::{exchange, new_key, rotate_with_save, Carrier, Folder};
use std::{fs, path::PathBuf};

fn init() -> (tempfile::TempDir, PathBuf, Folder) {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    fs::create_dir(&profile).unwrap();
    fs::write(profile.join("me.json"), b"saved").unwrap();
    let folder = Folder {
        root: dir.path().join("folder"),
    };
    (dir, profile, folder)
}

#[test]
fn key_save_sees_both_verified_copies_on_every_target() {
    let (dir, profile, a) = init();
    let b = Folder {
        root: dir.path().join("b"),
    };
    let (old, new) = (new_key(), new_key());
    let roots = [
        (a.root.clone(), &a as &dyn Carrier),
        (b.root.clone(), &b as &dyn Carrier),
    ];
    let (r, changed) = rotate_with_save(&profile, "desk", &old, &new, false, &roots, || {
        for (_, c) in &roots {
            for k in [&old, &new] {
                assert_eq!(c.manifests(k).len(), 1);
                assert_eq!(c.read(k, "desk", "me.json").unwrap(), b"saved");
            }
        }
        Ok(())
    });
    assert!(changed && r.errors.is_empty(), "{r:?}");
    for (_, c) in &roots {
        assert!(c.manifests(&old).is_empty());
        assert_eq!(c.read(&new, "desk", "me.json").unwrap(), b"saved");
    }
}

#[test]
fn peer_published_during_save_is_kept() {
    let (dir, profile, a) = init();
    let (old, new) = (new_key(), new_key());
    let peer = dir.path().join("other");
    fs::create_dir(&peer).unwrap();
    fs::write(peer.join("ports.json"), b"first").unwrap();
    assert!(exchange(&peer, "peer", &old, false, &[&a])
        .errors
        .is_empty());
    let (r, changed) = rotate_with_save(
        &profile,
        "desk",
        &old,
        &new,
        false,
        &[(a.root.clone(), &a)],
        || {
            fs::write(peer.join("ports.json"), b"second").unwrap();
            assert!(exchange(&peer, "peer", &old, false, &[&a])
                .errors
                .is_empty());
            Ok(())
        },
    );
    assert!(changed && !r.errors.is_empty(), "{r:?}");
    assert_eq!(a.read(&old, "peer", "ports.json").unwrap(), b"second");
    assert_eq!(a.read(&new, "desk", "ports.json").unwrap(), b"first");
    fs::write(profile.join("me.json"), b"after").unwrap();
    assert!(exchange(&profile, "desk", &new, false, &[&a])
        .errors
        .is_empty());
    assert_eq!(a.read(&new, "desk", "me.json").unwrap(), b"after");
    assert_eq!(a.read(&old, "peer", "ports.json").unwrap(), b"second");
}

#[test]
fn corrupt_delivery_never_advances_the_key() {
    let (_d, p, f) = init();
    let (old, new) = (new_key(), new_key());
    assert!(exchange(&p, "desk", &old, false, &[&f]).errors.is_empty());
    let file = f.root.join(nus_sync::carrier_path(&old, "desk", "me.json"));
    let bytes = fs::read(&file).unwrap();
    fs::write(&file, b"pending download").unwrap();
    let (r, changed) = rotate_with_save(
        &p,
        "desk",
        &old,
        &new,
        false,
        &[(f.root.clone(), &f)],
        || panic!("broken copy reached key save"),
    );
    assert!(!changed && !r.errors.is_empty());
    assert!(f.manifests(&new).is_empty());
    assert_eq!(f.manifests(&old).len(), 1);
    fs::write(file, bytes).unwrap();
    let (r, changed) = rotate_with_save(
        &p,
        "desk",
        &old,
        &new,
        false,
        &[(f.root.clone(), &f)],
        || Ok(()),
    );
    assert!(changed && r.errors.is_empty(), "{r:?}");
}

#[test]
fn interrupted_after_save_finishes_on_next_exchange_without_the_old_key() {
    let (_d, p, f) = init();
    let (old, new) = (new_key(), new_key());
    let roots = [(f.root.clone(), &f as &dyn Carrier)];
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rotate_with_save(&p, "desk", &old, &new, false, &roots, || {
            assert_eq!(f.read(&new, "desk", "me.json").unwrap(), b"saved");
            panic!("simulated stop immediately after key persistence");
        })
    }));
    assert!(result.is_err());
    assert_eq!(f.manifests(&old).len(), 1);
    let r = exchange(&p, "desk", &new, false, &[&f]);
    assert!(r.errors.is_empty(), "{r:?}");
    assert!(f.manifests(&old).is_empty());
    assert_eq!(f.read(&new, "desk", "me.json").unwrap(), b"saved");
}

#[test]
fn unconfirmed_save_keeps_both_generations_until_the_new_key_is_active() {
    let (_d, p, f) = init();
    nus_vault::install_test_key(&p).unwrap();
    let (old, new) = (new_key(), new_key());
    let path = p.join("sync/key");
    let persist = |k| nus_vault::write_at(&p, &path, nus_sync::encode_key(k).as_bytes()).unwrap();
    persist(&old);
    let (r, changed) = rotate_with_save(
        &p,
        "desk",
        &old,
        &new,
        false,
        &[(f.root.clone(), &f)],
        || {
            persist(&new);
            Err("directory flush failed".into())
        },
    );
    assert!(!changed && !r.errors.is_empty());
    for k in [&old, &new] {
        assert_eq!(f.read(k, "desk", "me.json").unwrap(), b"saved");
        assert_eq!(f.manifests(k).len(), 1);
    }
    assert!(exchange(&p, "desk", &new, false, &[&f]).errors.is_empty());
    assert!(f.manifests(&old).is_empty());
}

#[test]
fn protected_categories_on_other_profiles_are_not_erased_or_copied_without_consent() {
    let (d, p, f) = init();
    let (old, new) = (new_key(), new_key());
    let peer = d.path().join("peer");
    fs::create_dir(&peer).unwrap();
    fs::write(peer.join("ports.json"), b"private").unwrap();
    assert!(exchange(&peer, "peer", &old, false, &[&f])
        .errors
        .is_empty());
    fs::write(
        p.join("settings.json"),
        br#"{"behavior":{"sync_personal":false}}"#,
    )
    .unwrap();
    let (r, changed) = rotate_with_save(
        &p,
        "desk",
        &old,
        &new,
        false,
        &[(f.root.clone(), &f)],
        || panic!("must not authorize removal"),
    );
    assert!(!changed && !r.errors.is_empty());
    assert!(!p.join("ports.json").exists());
    assert!(f.manifests(&new).is_empty());
    assert_eq!(f.read(&old, "peer", "ports.json").unwrap(), b"private");
}

#[test]
fn failed_save_rolls_back_every_target_then_retries() {
    let (dir, p, f) = init();
    let (old, new) = (new_key(), new_key());
    let mirror = Folder {
        root: dir.path().join("mirror"),
    };
    let roots = [
        (f.root.clone(), &f as &dyn Carrier),
        (mirror.root.clone(), &mirror as &dyn Carrier),
    ];
    let (r, changed) = rotate_with_save(&p, "desk", &old, &new, false, &roots, || {
        Err("save refused".into())
    });
    assert!(!changed && r.errors == ["save refused"], "{r:?}");
    for (_, c) in &roots {
        assert!(c.manifests(&new).is_empty());
        assert_eq!(c.read(&old, "desk", "me.json").unwrap(), b"saved");
    }
    let (r, changed) = rotate_with_save(&p, "desk", &old, &new, false, &roots, || Ok(()));
    assert!(changed && r.errors.is_empty(), "{r:?}");
}

/// A cloud provider accepts the publication, then returns an incomplete
/// replacement blob. Reading the old source alone cannot detect this.
struct Incomplete<'a> {
    target: &'a Folder,
    replacement: [u8; nus_sync::KEY_LEN],
}
impl Carrier for Incomplete<'_> {
    fn name(&self) -> String {
        self.target.name()
    }
    fn manifests(&self, key: &[u8; 32]) -> Vec<nus_sync::Manifest> {
        self.target.manifests(key)
    }
    fn check_key(&self, key: &[u8; 32]) -> anyhow::Result<()> {
        self.target.check_key(key)
    }
    fn read(&self, key: &[u8; 32], device: &str, rel: &str) -> Option<Vec<u8>> {
        if key == &self.replacement {
            None
        } else {
            self.target.read(key, device, rel)
        }
    }
    fn write(&self, key: &[u8; 32], device: &str, rel: &str, plain: &[u8]) -> anyhow::Result<()> {
        self.target.write(key, device, rel, plain)
    }
    fn write_manifest(&self, key: &[u8; 32], manifest: &nus_sync::Manifest) -> anyhow::Result<()> {
        self.target.write_manifest(key, manifest)
    }
}

#[test]
fn incomplete_replacement_on_second_target_cannot_retire_first() {
    let (dir, p, first) = init();
    let (old, new) = (new_key(), new_key());
    let second = Folder {
        root: dir.path().join("second"),
    };
    let interrupted = Incomplete {
        target: &second,
        replacement: new,
    };
    let roots = [
        (first.root.clone(), &first as &dyn Carrier),
        (second.root.clone(), &interrupted as &dyn Carrier),
    ];
    let (rep, changed) = rotate_with_save(&p, "desk", &old, &new, false, &roots, || {
        panic!("must verify replacement before switching")
    });
    assert!(!changed && !rep.errors.is_empty());
    for c in [&first, &second] {
        assert_eq!(c.read(&old, "desk", "me.json").unwrap(), b"saved");
        assert!(c.manifests(&new).is_empty());
    }
}

#[test]
fn device_enrolled_during_save_keeps_the_prior_generation() {
    let (dir, profile, a) = init();
    let (old, new) = (new_key(), new_key());
    let peer = dir.path().join("late");
    fs::create_dir(&peer).unwrap();
    fs::write(peer.join("ports.json"), b"last").unwrap();
    let (r, changed) = rotate_with_save(
        &profile,
        "desk",
        &old,
        &new,
        false,
        &[(a.root.clone(), &a)],
        || {
            assert!(exchange(&peer, "newly-enrolled", &old, false, &[&a])
                .errors
                .is_empty());
            Ok(())
        },
    );
    assert!(changed && !r.errors.is_empty(), "{r:?}");
    assert_eq!(a.manifests(&old).len(), 2);
    assert_eq!(
        a.read(&old, "newly-enrolled", "ports.json").unwrap(),
        b"last"
    );
    assert!(exchange(&profile, "desk", &new, false, &[&a])
        .errors
        .is_empty());
    assert_eq!(a.manifests(&old).len(), 2);
}
