//! Check actual remote heads and read back through a second checkout.
use nus_sync::{exchange, new_key, Carrier, Git};
use std::{fs, path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn repos() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["a.git", "b.git"] {
        git(tmp.path(), &["init", "--bare", "--quiet", name]);
    }
    tmp
}

#[test]
fn retry_after_another_profile_claimed_an_empty_repository() {
    let tmp = repos();
    let bare = tmp.path().join("a.git");
    let first = Git::new(bare.to_str().unwrap(), &tmp.path().join("first"));
    let pending = Git::new(bare.to_str().unwrap(), &tmp.path().join("pending"));
    let (a, b) = (new_key(), new_key());
    first.before().unwrap();
    pending.before().unwrap();
    for (carrier, key, device) in [(&first, &a, "first"), (&pending, &b, "pending")] {
        carrier.check_key(key).unwrap();
        carrier
            .write_manifest(
                key,
                &nus_sync::Manifest {
                    device: device.into(),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    first.after().unwrap();
    let head = git(&bare, &["rev-parse", "HEAD"]);
    assert!(pending.after().is_err());
    let profile = tmp.path().join("other");
    fs::create_dir(&profile).unwrap();
    fs::write(profile.join("me.json"), "{}").unwrap();
    let report = exchange(&profile, "pending", &b, false, &[&pending]);
    assert!(!report.errors.is_empty(), "{report:?}");
    assert_eq!(git(&bare, &["rev-parse", "HEAD"]), head);
    assert_eq!(pending.manifests(&b).len(), 1, "preserve unsent changes");
}

#[test]
fn rechecking_an_empty_repository_after_the_first_publication() {
    let tmp = repos();
    let bare = tmp.path().join("a.git");
    let at = |name| Git::new(bare.to_str().unwrap(), &tmp.path().join(name));
    let (first, fresh, interrupted) = (at("first"), at("fresh"), at("interrupted"));
    let (a, b) = (new_key(), new_key());
    for c in [&first, &fresh, &interrupted] {
        c.before().unwrap();
        assert!(!nus_sync::enrollment::has_profile(&c.work).unwrap());
    }
    interrupted.write(&b, "b", "me.json", b"{}").unwrap();
    first
        .write_manifest(
            &a,
            &nus_sync::Manifest {
                device: "a".into(),
                ..Default::default()
            },
        )
        .unwrap();
    first.after().unwrap();
    // The clean second checkout sees the existing profile instead of
    // persisting its original empty-destination review.
    fresh.before().unwrap();
    assert!(nus_sync::enrollment::has_profile(&fresh.work).unwrap());
    assert_eq!(nus_sync::enrollment::inspect(&fresh.work, &a).unwrap(), 1);
    assert!(fresh.check_key(&b).is_err());
    assert!(interrupted.before().is_err());
    assert_eq!(interrupted.read(&b, "b", "me.json").unwrap(), b"{}");
}

#[test]
fn switching_destination_isolates_checkouts_and_retries_the_original_pending_push() {
    let tmp = repos();
    let root = tmp.path();
    let key = new_key();
    let (a, b, work, profile, second) = (
        root.join("a.git"),
        root.join("b.git"),
        root.join("git"),
        root.join("profile"),
        root.join("second"),
    );
    fs::create_dir(&profile).unwrap();
    fs::create_dir(&second).unwrap();
    let path = profile.join("rules.luau");
    let sync = |repo: &Path| {
        let target = Git::new(repo.to_str().unwrap(), &work);
        exchange(&profile, "desk", &key, false, &[&target])
    };
    let head = |repo: &Path| git(repo, &["rev-parse", "HEAD"]);
    fs::write(&path, "first").unwrap();
    assert!(sync(&a).errors.is_empty());
    let original = head(&a);
    fs::write(&path, "second").unwrap();
    assert!(sync(&b).errors.is_empty());
    assert_eq!(head(&a), original, "the previous repository advanced");
    assert_eq!(git(&b, &["rev-list", "--count", "HEAD"]), "1");
    let receiver = Git::new(b.to_str().unwrap(), &root.join("elsewhere"));
    let received = exchange(&second, "laptop", &key, false, &[&receiver]);
    assert!(received.errors.is_empty(), "{received:?}");
    assert_eq!(
        fs::read_to_string(second.join("rules.luau")).unwrap(),
        "second"
    );
    let b_head = head(&b);

    // A checkout may have a separate push URL. Never upload to it.
    git(
        &work,
        &["remote", "set-url", "--push", "origin", b.to_str().unwrap()],
    );
    fs::write(&path, "third").unwrap();
    assert!(!sync(&a).errors.is_empty());
    assert_eq!(head(&a), original);
    assert_eq!(head(&b), b_head);
    let pending = head(&work);
    assert_ne!(pending, original);
    fs::write(&path, "fourth").unwrap();
    assert!(sync(&b).errors.is_empty());
    assert_eq!(head(&work), pending);
    assert_eq!(head(&a), original);
    assert_eq!(git(&b, &["rev-list", "--count", "HEAD"]), "3");
    git(&work, &["config", "--unset-all", "remote.origin.pushurl"]);
    assert!(sync(&a).errors.is_empty());
    git(&a, &["merge-base", "--is-ancestor", &pending, "HEAD"]);
}

#[test]
fn changed_origin_after_selection_fails_before_pull_or_push() {
    let tmp = repos();
    let root = tmp.path();
    let target = Git::new(root.join("a.git").to_str().unwrap(), &root.join("work"));
    target.before().unwrap();
    git(
        &target.work,
        &[
            "remote",
            "set-url",
            "origin",
            root.join("b.git").to_str().unwrap(),
        ],
    );
    assert!(target.before().is_err());
    fs::write(target.work.join("edit"), "pending").unwrap();
    assert!(target.after().is_err());
    assert!(git(&root.join("b.git"), &["branch", "--list"]).is_empty());
}

#[test]
fn credentials_in_a_remote_are_rejected_without_echoing_them() {
    let tmp = tempfile::tempdir().unwrap();
    let remote = Git::new(
        "https://sample:private-value@example.invalid/user/profile.git",
        tmp.path(),
    );
    assert!(!remote.name().contains("private-value"));
    assert!(!remote
        .before()
        .unwrap_err()
        .to_string()
        .contains("private-value"));
    assert!(!tmp.path().join(".git").exists());
}

#[test]
fn first_use_rejects_the_wrong_key_or_a_repository_already_in_use() {
    let root = repos();
    let (a, b) = (root.path().join("a.git"), root.path().join("b.git"));
    let profile = root.path().join("profile");
    fs::create_dir(&profile).unwrap();
    fs::write(profile.join("rules.luau"), "personal settings").unwrap();
    let selected = Git::new(a.to_str().unwrap(), &root.path().join("w"));
    assert!(exchange(&profile, "one", &new_key(), false, &[&selected])
        .errors
        .is_empty());
    let before = git(&a, &["rev-parse", "HEAD"]);
    let joining = Git::new(a.to_str().unwrap(), &root.path().join("join"));
    assert!(!exchange(&profile, "two", &new_key(), false, &[&joining])
        .errors
        .is_empty());
    assert_eq!(git(&a, &["rev-parse", "HEAD"]), before);

    git(root.path(), &["clone", "--quiet", "b.git", "existing"]);
    let existing = root.path().join("existing");
    fs::write(existing.join("README.md"), "some other project").unwrap();
    git(&existing, &["add", "README.md"]);
    git(
        &existing,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "initial",
        ],
    );
    git(&existing, &["push", "-q", "origin", "HEAD"]);
    let other = Git::new(b.to_str().unwrap(), &root.path().join("w"));
    assert!(!exchange(&profile, "one", &new_key(), false, &[&other])
        .errors
        .is_empty());
    assert_eq!(git(&b, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn when_a_second_device_publishes_during_exchange_retry_keeps_both() {
    let root = repos();
    let bare = root.path().join("a.git");
    let key = new_key();
    let first = Git::new(bare.to_str().unwrap(), &root.path().join("first"));
    let second = Git::new(bare.to_str().unwrap(), &root.path().join("second"));
    let a = root.path().join("a");
    fs::create_dir(&a).unwrap();
    fs::write(a.join("rules.luau"), "a").unwrap();
    assert!(exchange(&a, "a", &key, false, &[&first]).errors.is_empty());
    second.before().unwrap();
    // Existing Git configuration must not prevent a headless retry or
    // accidentally attach the device owner's identity to the rebased commit.
    git(&second.work, &["config", "commit.gpgsign", "true"]);
    git(&second.work, &["config", "user.name", "Local user"]);
    git(
        &second.work,
        &["config", "user.email", "user@example.invalid"],
    );
    // Simulate a concurrent commit between the second device's pull and push.
    fs::write(a.join("rules.luau"), "a2").unwrap();
    assert!(exchange(&a, "a", &key, false, &[&first]).errors.is_empty());
    second.write(&key, "b", "rules.luau", b"b").unwrap();
    assert!(second.after().is_err());
    second.before().unwrap();
    second.after().unwrap();
    assert_eq!(
        git(&bare, &["log", "-1", "--format=%ae %ce"]),
        "nus@localhost nus@localhost"
    );
    first.before().unwrap();
    assert_eq!(first.read(&key, "a", "rules.luau").unwrap(), b"a2");
    assert_eq!(first.read(&key, "b", "rules.luau").unwrap(), b"b");
}

#[test]
fn changed_local_branch_does_not_redirect_a_publication() {
    let tmp = repos();
    let bare = tmp.path().join("a.git");
    let carrier = Git::new(bare.to_str().unwrap(), &tmp.path().join("local"));
    let key = new_key();
    let profile = tmp.path().join("profile");
    fs::create_dir(&profile).unwrap();
    fs::write(profile.join("me.json"), "{}").unwrap();
    assert!(exchange(&profile, "a", &key, false, &[&carrier])
        .errors
        .is_empty());
    let initial = git(&bare, &["rev-parse", "HEAD"]);
    git(&carrier.work, &["checkout", "-qb", "another-branch"]);
    fs::write(profile.join("me.json"), r#"{"name":"fixture"}"#).unwrap();
    let result = exchange(&profile, "a", &key, false, &[&carrier]);
    assert!(!result.errors.is_empty(), "{result:?}");
    assert_eq!(git(&bare, &["rev-parse", "HEAD"]), initial);
    assert!(git(&bare, &["branch", "--list", "another-branch"]).is_empty());
}

#[test]
fn history_and_notes_follow_the_selected_repository() {
    let tmp = repos();
    let key = new_key();
    let root = tmp.path();
    let profile = root.join("profile");
    fs::create_dir(&profile).unwrap();
    let file = "themes/example";
    fs::create_dir(profile.join("themes")).unwrap();
    let work = root.join("checkout");
    let name = "12345678123456781234567812345678";
    let run = |which: &str, value: &[u8]| {
        let c = Git::new(root.join(which).to_str().unwrap(), &work);
        fs::write(profile.join(file), value).unwrap();
        let report = exchange(&profile, "desk", &key, false, &[&c]);
        assert!(report.errors.is_empty(), "{report:?}");
        nus_sync::notes::Store::new(&c.work, &key)
            .write_catalog(name, value)
            .unwrap();
        c.after().unwrap();
        c.work
    };
    let original = run("a.git", b"original");
    let other = run("b.git", b"other");
    assert_ne!(original, other);
    for (which, expected, path) in [
        ("a.git", &b"original"[..], original),
        ("b.git", &b"other"[..], other),
    ] {
        let c = Git::new(root.join(which).to_str().unwrap(), &work);
        assert_eq!(c.work, path);
        c.before().unwrap();
        let versions = nus_sync::history(&c.work, &key, file).unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(
            nus_sync::version_at(&c.work, &key, file, &versions[0]).unwrap(),
            expected
        );
        let catalog = nus_sync::notes::Store::new(&c.work, &key)
            .catalogs()
            .unwrap();
        assert_eq!(catalog, [(name.to_owned(), expected.to_vec())]);
    }
}
