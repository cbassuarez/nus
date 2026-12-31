//! Real local carrier, disposable profiles. No network or system keychain.
use nus_sync::{exchange, new_key, Carrier, Folder, Manifest, KEY_LEN};
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, UNIX_EPOCH};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nus-round-{}", blake3::hash(&new_key())));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn folder(&self) -> Folder {
        Folder {
            root: self.0.join("carrier"),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "timing probe: cargo test --release -p nus-sync --test exchange -- --ignored --nocapture"]
fn profile_exchange() {
    for (count, bytes) in [(32, 1024), (1000, 8192)] {
        let mut samples = std::collections::BTreeMap::<&str, Vec<Duration>>::new();
        for _ in 0..7 {
            let fixture = Fixture::new();
            let folder = fixture.folder();
            let a = fixture.0.join("a");
            let b = fixture.0.join("b");
            fs::create_dir_all(a.join("themes")).unwrap();
            let key = new_key();
            let mut data = vec![b'x'; bytes];
            for i in 0..count {
                data[..4].copy_from_slice(&(i as u32).to_le_bytes());
                fs::write(a.join(format!("themes/{i}.theme")), &data).unwrap();
            }
            let mut run = |phase, path: &std::path::Path, name| {
                let start = Instant::now();
                let report = exchange(path, name, &key, false, &[&folder]);
                samples.entry(phase).or_default().push(start.elapsed());
                assert!(report.errors.is_empty(), "{:?}", report.errors);
                (report.pulled.len(), report.pushed.len())
            };
            assert_eq!(run("initial", &a, "a"), (0, count));
            assert_eq!(run("join", &b, "b"), (count, count));
            assert_eq!(run("repeat", &b, "b"), (0, 0));
            let changed = b.join("themes/0.theme");
            fs::write(&changed, b"changed").unwrap();
            fs::File::options()
                .write(true)
                .open(changed)
                .unwrap()
                .set_modified(std::time::SystemTime::now() + Duration::from_secs(5))
                .unwrap();
            assert_eq!(run("edit", &b, "b"), (0, 1));
            assert_eq!(run("receive", &a, "a"), (1, 1));
            assert_eq!(fs::read(a.join("themes/0.theme")).unwrap(), b"changed");
            for i in 1..count {
                let rel = format!("themes/{i}.theme");
                assert_eq!(
                    fs::read(a.join(&rel)).unwrap(),
                    fs::read(b.join(&rel)).unwrap()
                );
            }
        }
        for (phase, mut values) in samples {
            values.sort();
            println!(
                "{count} × {bytes} {phase} median {:?} range {:?}–{:?}",
                values[3], values[0], values[6]
            );
        }
    }
}

struct Instrumented {
    inner: Folder,
    lists: Cell<usize>,
    publications: Cell<usize>,
    reads: Cell<usize>,
    fail: Cell<bool>,
}
impl Instrumented {
    fn new(inner: Folder) -> Self {
        Self {
            inner,
            lists: Cell::new(0),
            publications: Cell::new(0),
            reads: Cell::new(0),
            fail: Cell::new(false),
        }
    }
}
impl Carrier for Instrumented {
    fn name(&self) -> String {
        self.inner.name()
    }
    fn manifests(&self, key: &[u8; KEY_LEN]) -> Vec<Manifest> {
        self.lists.set(self.lists.get() + 1);
        self.inner.manifests(key)
    }
    fn read(&self, key: &[u8; KEY_LEN], device: &str, rel: &str) -> Option<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        self.inner.read(key, device, rel)
    }
    fn write(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        rel: &str,
        plain: &[u8],
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.fail.get() || rel != "rules.luau",
            "simulated write failure"
        );
        self.inner.write(key, device, rel, plain)
    }
    fn write_manifest(&self, key: &[u8; KEY_LEN], m: &Manifest) -> anyhow::Result<()> {
        self.publications.set(self.publications.get() + 1);
        self.inner.write_manifest(key, m)
    }
}

#[test]
fn unchanged_exchange_has_one_listing_and_no_writes_or_downloads() {
    let f = Fixture::new();
    let carrier = Instrumented::new(f.folder());
    let key = new_key();
    fs::write(f.0.join("rules.luau"), b"local").unwrap();
    assert!(exchange(&f.0, "a", &key, false, &[&carrier])
        .errors
        .is_empty());
    let mut m = carrier.inner.manifests(&key).remove(0);
    m.device = "b".into();
    m.files.get_mut("rules.luau").unwrap().written += 120;
    carrier.inner.write_manifest(&key, &m).unwrap();
    carrier.lists.set(0);
    let report = exchange(&f.0, "a", &key, false, &[&carrier]);
    assert_eq!(report, Default::default());
    assert_eq!(
        (
            carrier.lists.get(),
            carrier.publications.get(),
            carrier.reads.get()
        ),
        (1, 1, 0)
    );
}

#[test]
fn each_carrier_retries_only_its_failed_writes() {
    let f = Fixture::new();
    let first = Instrumented::new(f.folder());
    let second = Folder {
        root: f.0.join("other"),
    };
    let key = new_key();
    let run = || exchange(&f.0, "a", &key, false, &[&first, &second]);
    fs::write(f.0.join("rules.luau"), b"one").unwrap();
    assert!(run().errors.is_empty());
    first.fail.set(true);
    fs::write(f.0.join("rules.luau"), b"two").unwrap();
    fs::write(f.0.join("settings.json"), b"{}").unwrap();
    let r = run();
    assert_eq!(r.errors.len(), 1);
    assert_eq!(r.pushed, ["rules.luau", "settings.json"]);
    assert_eq!(first.inner.read(&key, "a", "rules.luau").unwrap(), b"one");
    assert_eq!(second.read(&key, "a", "rules.luau").unwrap(), b"two");
    first.fail.set(false);
    assert_eq!(run().pushed, ["rules.luau"]);
    assert_eq!(first.inner.read(&key, "a", "rules.luau").unwrap(), b"two");
    assert_eq!(run(), Default::default());
}

#[test]
fn a_partial_delivery_does_not_replace_local_contents() {
    let f = Fixture::new();
    let carrier = f.folder();
    let key = new_key();
    let rel = "rules.luau";
    let a = f.0.join("a");
    let b = f.0.join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join(rel), b"one").unwrap();
    fs::write(b.join(rel), b"old").unwrap();
    fs::File::options()
        .write(true)
        .open(b.join(rel))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1))
        .unwrap();
    assert!(exchange(&a, "a", &key, false, &[&carrier])
        .errors
        .is_empty());
    carrier.write(&key, "a", rel, b"two").unwrap();
    let report = exchange(&b, "b", &key, false, &[&carrier]);
    assert!(!report.errors.is_empty());
    assert_eq!(fs::read(b.join(rel)).unwrap(), b"old");
    assert!(report.kept.is_empty());
    carrier.write(&key, "a", rel, b"one").unwrap();
    assert_eq!(exchange(&b, "b", &key, false, &[&carrier]).pulled.len(), 1);
    assert_eq!(fs::read(b.join(rel)).unwrap(), b"one");
}

#[test]
fn opted_out_sessions_and_local_backups_never_cross_in_either_direction() {
    let f = Fixture::new();
    let key = new_key();
    let carrier = f.folder();
    let a = f.0.join("a");
    let b = f.0.join("b");
    fs::create_dir_all(a.join("themes")).unwrap();
    fs::create_dir_all(&b).unwrap();
    nus_vault::install_test_key(&a).unwrap();
    nus_vault::install_test_key(&b).unwrap();
    let session = br#"{"tabs":[{"left":{"kind":"shell"},"shell":{"snapshot":"screen","cmd":"private","held":"live"}}],"windows":[{"tabs":[{"right":{"kind":"shell"},"shell_right":{"pane":"machine","cwd":"local"}}]}]}"#;
    nus_vault::write_at(&a, &a.join("session.json"), session).unwrap();
    fs::write(a.join("themes/dusk.theme.desk.lost"), b"backup").unwrap();
    fs::write(a.join("themes/.dusk.theme.42.tmp"), b"temp").unwrap();
    let report = exchange(&a, "a", &key, true, &[&carrier]);
    assert_eq!(report.pushed, ["session.json"]);
    let report = exchange(&b, "b", &key, false, &[&carrier]);
    assert!(report.pulled.is_empty());
    assert!(!b.join("session.json").exists());
    assert_eq!(exchange(&b, "b", &key, true, &[&carrier]).pulled.len(), 1);
    let shared = nus_vault::read_at(&b, &b.join("session.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&shared).unwrap(),
        serde_json::json!({"tabs":[{"left":{"kind":"shell"}}],"windows":[{"tabs":[{"right":{"kind":"shell"}}]}]})
    );
    assert_eq!(
        nus_vault::read_at(&a, &a.join("session.json")).unwrap(),
        session
    );
    assert_eq!(
        exchange(&a, "a", &key, true, &[&carrier]),
        Default::default()
    );
}

#[test]
#[ignore = "timing probe with real reading-library paths and write barriers"]
fn library_exchange() {
    let mut samples = std::collections::BTreeMap::<&str, Vec<Duration>>::new();
    for _ in 0..5 {
        let f = Fixture::new();
        let key = new_key();
        let folder = f.folder();
        let a = f.0.join("a");
        let b = f.0.join("b");
        fs::create_dir_all(a.join("library")).unwrap();
        for i in 0..256 {
            fs::write(a.join(format!("library/{i:032x}.json")),format!(r#"{{"id":"{i:032x}","source":"https://example.org/{i}","title":"Bookmark {i}","collections":["Imported from Arc"],"saved":1700000000}}"#)).unwrap();
        }
        for (phase, profile, device) in
            [("initial", &a, "a"), ("join", &b, "b"), ("repeat", &b, "b")]
        {
            let start = Instant::now();
            let r = exchange(profile, device, &key, false, &[&folder]);
            samples.entry(phase).or_default().push(start.elapsed());
            assert!(r.errors.is_empty(), "{r:?}");
            assert_eq!(r.pushed.len(), if phase == "repeat" { 0 } else { 256 });
            assert_eq!(r.pulled.len(), if phase == "join" { 256 } else { 0 });
        }
        for i in 0..256 {
            let rel = format!("library/{i:032x}.json");
            assert_eq!(
                fs::read(a.join(&rel)).unwrap(),
                fs::read(b.join(&rel)).unwrap()
            );
        }
    }
    for (phase, mut values) in samples {
        values.sort();
        println!(
            "256 library records {phase} median {:?} range {:?}–{:?}",
            values[2], values[0], values[4]
        );
    }
}

#[test]
fn same_second_edit_converges_and_the_private_backup_opens_in_place() {
    let f = Fixture::new();
    let key = new_key();
    let folder = f.folder();
    let rel = "notes/old.md";
    let a = f.0.join("a");
    let b = f.0.join("b");
    let time = UNIX_EPOCH + Duration::from_secs(1740000000);
    for home in [&a, &b] {
        fs::create_dir_all(home.join("notes")).unwrap();
        nus_vault::install_test_key(home).unwrap();
    }
    for text in ["first private text", "second private text"] {
        nus_vault::write_at(&a, &a.join(rel), text.as_bytes()).unwrap();
        fs::File::options()
            .write(true)
            .open(a.join(rel))
            .unwrap()
            .set_modified(time)
            .unwrap();
        assert_eq!(exchange(&a, "a", &key, false, &[&folder]).pushed, [rel]);
        let r = exchange(&b, "desk.local", &key, false, &[&folder]);
        assert_eq!(r.pulled.len(), 1, "{r:?}");
        assert_eq!(
            nus_vault::read_at(&b, &b.join(rel)).unwrap(),
            text.as_bytes()
        );
    }
    let lost = b.join("notes/old.md.desk_local.lost");
    assert_eq!(
        nus_vault::read_at(&b, &lost).unwrap(),
        b"first private text"
    );
    assert!(!fs::read(lost).unwrap().windows(7).any(|b| b == b"private"));
    assert_eq!(
        exchange(&b, "desk.local", &key, false, &[&folder]),
        Default::default()
    );
    assert_eq!(
        exchange(&a, "a", &key, false, &[&folder]),
        Default::default()
    );
}

#[test]
fn failed_local_save_does_not_retire_the_existing_carrier() {
    let f = Fixture::new();
    let key = new_key();
    let next = new_key();
    let folder = f.folder();
    fs::write(f.0.join("rules.luau"), "rules").unwrap();
    let (r, changed) = nus_sync::rotate_with_save(
        &f.0,
        "a",
        &key,
        &next,
        false,
        &[(folder.root.clone(), &folder)],
        || Err("disk full".into()),
    );
    assert_eq!(r.errors, ["disk full"]);
    assert!(!changed);
    assert_eq!(folder.read(&key, "a", "rules.luau").unwrap(), b"rules");
    assert!(folder.manifests(&next).is_empty());
}

#[test]
fn clean_git_exchange_retries_a_failed_push_without_a_phantom_commit() {
    use std::process::Command;
    let f = Fixture::new();
    let key = new_key();
    let bare = f.0.join("remote.git");
    let work = f.0.join("work");
    let run = |cwd: &std::path::Path, args: &[&str]| {
        let cmd = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(
            cmd.status.success(),
            "{}",
            String::from_utf8_lossy(&cmd.stderr)
        );
        String::from_utf8(cmd.stdout).unwrap().trim().to_string()
    };
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    run(&f.0, &["init", "--quiet", "--bare", "remote.git"]);
    let git = nus_sync::Git::new(bare.to_str().unwrap(), &work);
    let profile = f.0.join("profile");
    fs::create_dir(&profile).unwrap();
    fs::write(profile.join("rules.luau"), "one").unwrap();
    let sync = || exchange(&profile, "desk", &key, false, &[&git]);
    assert!(sync().errors.is_empty());
    run(
        &work,
        &["remote", "set-url", "--push", "origin", "../missing.git"],
    );
    fs::write(profile.join("rules.luau"), "two").unwrap();
    assert!(!sync().errors.is_empty());
    let pending = run(&work, &["rev-parse", "HEAD"]);
    assert_ne!(run(&bare, &["rev-parse", "HEAD"]), pending);
    run(
        &work,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            bare.to_str().unwrap(),
        ],
    );
    assert_eq!(sync(), Default::default());
    assert_eq!(run(&bare, &["rev-parse", "HEAD"]), pending);
    assert_eq!(sync(), Default::default());
    assert_eq!(run(&bare, &["rev-parse", "HEAD"]), pending);
}

#[test]
fn shared_settings_do_not_redirect_a_carrier_or_opt_in_the_receiver() {
    let f = Fixture::new();
    let key = new_key();
    let folder = f.folder();
    let a = f.0.join("a");
    let b = f.0.join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let settings = "settings.json";
    fs::write(
        a.join(settings),
        br#"{"behavior":{"sync_folder":"desk","sync_session":true,"theme":"dark"},"other":123}"#,
    )
    .unwrap();
    fs::write(
        b.join(settings),
        br#"{"behavior":{"sync_folder":"laptop","sync_session":false,"sync_every_min":5}}"#,
    )
    .unwrap();
    fs::File::options()
        .write(true)
        .open(b.join(settings))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1))
        .unwrap();
    assert_eq!(exchange(&a, "a", &key, true, &[&folder]).pushed, [settings]);
    assert_eq!(exchange(&b, "b", &key, false, &[&folder]).pulled.len(), 1);
    let disk: serde_json::Value =
        serde_json::from_slice(&fs::read(b.join(settings)).unwrap()).unwrap();
    assert_eq!(
        disk,
        serde_json::json!({"behavior":{"theme":"dark","sync_folder":"laptop","sync_session":false,"sync_every_min":5},"other":123})
    );
    let published = folder.read(&key, "a", settings).unwrap();
    assert_eq!(published, folder.read(&key, "b", settings).unwrap());
    assert!(!String::from_utf8(published).unwrap().contains("sync_"));
    assert_eq!(
        exchange(&a, "a", &key, true, &[&folder]),
        Default::default()
    );
    assert_eq!(
        exchange(&b, "b", &key, false, &[&folder]),
        Default::default()
    );
}

#[test]
fn history_and_conflict_recovery_preserve_local_transport_choices() {
    let f = Fixture::new();
    let path = f.0.join("settings.json");
    fs::write(
        &path,
        br#"{"behavior":{"sync_git":"mine","sync_session":false}}"#,
    )
    .unwrap();
    nus_sync::restore_settings(
        &f.0,
        br#"{"behavior":{"sync_folder":"elsewhere","sync_session":true,"theme":"light"}}"#,
    )
    .unwrap();
    let disk = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&disk).unwrap(),
        serde_json::json!({"behavior":{"sync_git":"mine","sync_session":false,"theme":"light"}})
    );
    assert!(nus_sync::restore_settings(&f.0, b"invalid").is_err());
    assert_eq!(fs::read(path).unwrap(), disk);
}
