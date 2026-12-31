//! Mixed fresh receives through real encrypted folder carriers. The wrapper
//! only observes coordination and injects failures at the carrier boundary.
use nus_sync::{carrier_path, exchange, new_key, Carrier, Folder, Manifest, Report, KEY_LEN};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread::{self, ThreadId},
    time::{Duration, UNIX_EPOCH},
};

const CLOCK: u64 = 1_720_000_000;
const SOURCE: &str = "source";
const JOINER: &str = "joiner";

struct Observed {
    folder: Folder,
    coordinator: ThreadId,
    worker_read: AtomicBool,
    create_on_read: Option<(String, PathBuf)>,
    #[cfg(unix)]
    symlink_on_read: Vec<(String, PathBuf)>,
    failed_slot: Option<String>,
    move_library_before_flush: Option<PathBuf>,
    writes: Mutex<Vec<String>>,
}

impl Observed {
    fn new(root: PathBuf) -> Self {
        Self {
            folder: Folder { root },
            coordinator: thread::current().id(),
            worker_read: AtomicBool::new(false),
            create_on_read: None,
            #[cfg(unix)]
            symlink_on_read: vec![],
            failed_slot: None,
            move_library_before_flush: None,
            writes: Mutex::new(vec![]),
        }
    }

    fn manifest(&self, key: &[u8; KEY_LEN], device: &str) -> Manifest {
        self.manifests(key)
            .into_iter()
            .find(|m| m.device == device)
            .unwrap()
    }

    fn take_writes(&self) -> Vec<String> {
        let mut paths = std::mem::take(&mut *self.writes.lock().unwrap());
        paths.sort();
        paths
    }
}

impl Carrier for Observed {
    fn concurrent_io(&self) -> Option<&(dyn Carrier + Sync)> {
        self.move_library_before_flush.is_none().then_some(self)
    }

    fn name(&self) -> String {
        self.folder.name()
    }

    fn manifests(&self, key: &[u8; KEY_LEN]) -> Vec<Manifest> {
        assert_eq!(thread::current().id(), self.coordinator);
        self.folder.manifests(key)
    }

    fn read(&self, key: &[u8; KEY_LEN], device: &str, rel: &str) -> Option<Vec<u8>> {
        if thread::current().id() != self.coordinator {
            self.worker_read.store(true, Ordering::Relaxed);
        }
        let bytes = self.folder.read(key, device, rel)?;
        #[cfg(unix)]
        if let Some((_, path)) = self.symlink_on_read.iter().find(|(slot, _)| slot == rel) {
            // The coordinator has already observed an absent destination.
            // A dangling link still passes try_exists(), forcing the final
            // no-clobber publish to catch the race after staging.
            std::os::unix::fs::symlink("absent", path).unwrap();
            assert!(!path.try_exists().unwrap());
        }
        if let Some((slot, path)) = &self.create_on_read {
            if slot == rel {
                let mut file = fs::File::create_new(path).unwrap();
                file.write_all(b"created here").unwrap();
                file.set_modified(UNIX_EPOCH + Duration::from_secs(CLOCK + 500))
                    .unwrap();
            }
        }
        Some(bytes)
    }

    fn write(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        rel: &str,
        plain: &[u8],
    ) -> anyhow::Result<()> {
        self.writes.lock().unwrap().push(rel.to_owned());
        if let Some(dest) = &self.move_library_before_flush {
            if rel == "themes/039.theme" {
                fs::rename(dest.join("library"), dest.join("saved-library"))?;
            }
        }
        anyhow::ensure!(
            self.failed_slot.as_deref() != Some(rel),
            "injected write failure"
        );
        self.folder.write(key, device, rel, plain)
    }

    fn write_manifest(&self, key: &[u8; KEY_LEN], m: &Manifest) -> anyhow::Result<()> {
        assert_eq!(thread::current().id(), self.coordinator);
        self.folder.write_manifest(key, m)
    }
}

struct Join {
    root: tempfile::TempDir,
    source: PathBuf,
    dest: PathBuf,
    carrier: Observed,
    key: [u8; KEY_LEN],
    paths: Vec<String>,
}

fn put(path: &Path, bytes: &[u8], seconds: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::File::create(path).unwrap();
    file.write_all(bytes).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

fn no_temps(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        assert!(
            !entry.file_name().to_string_lossy().starts_with(".sync-"),
            "left behind {:?}",
            entry.path()
        );
        if entry.file_type().unwrap().is_dir() {
            no_temps(&entry.path());
        }
    }
}

impl Join {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("a");
        let dest = root.path().join("b");
        let carrier = Observed::new(root.path().join("carrier"));
        let key = new_key();
        let mut paths = Vec::new();
        for i in 0..40 {
            let record = format!("library/{i:032x}.json");
            let theme = format!("themes/{i:03}.theme");
            put(&source.join(&record), format!(r#"{{"id":"{i:032x}","title":"Item {i}","source":"https://example.test/{i}","saved":{CLOCK}}}"#).as_bytes(), CLOCK + i);
            put(
                &source.join(&theme),
                format!("background = #{i:06x}").as_bytes(),
                CLOCK + 100 + i,
            );
            paths.extend([record, theme]);
        }
        paths.sort();
        let initial = exchange(&source, SOURCE, &key, false, &[&carrier.folder]);
        assert!(initial.errors.is_empty(), "{initial:?}");
        assert_eq!(initial.pushed, paths);
        Self {
            root,
            source,
            dest,
            carrier,
            key,
            paths,
        }
    }

    fn receive(&self) -> Report {
        exchange(&self.dest, JOINER, &self.key, false, &[&self.carrier])
    }

    fn blob(&self, device: &str, rel: &str) -> PathBuf {
        self.carrier
            .folder
            .root
            .join(carrier_path(&self.key, device, rel))
    }

    fn verify(&self, report: &Report, skipped: &[&String]) {
        assert!(
            self.carrier.worker_read.load(Ordering::Relaxed),
            "did not exercise concurrent receive"
        );
        let expected: Vec<_> = self
            .paths
            .iter()
            .filter(|p| !skipped.contains(p))
            .cloned()
            .collect();
        assert_eq!(
            report.pulled,
            expected
                .iter()
                .map(|p| (p.clone(), SOURCE.to_owned()))
                .collect::<Vec<_>>()
        );
        let files = self.carrier.manifest(&self.key, JOINER).files;
        let source = self.carrier.manifest(&self.key, SOURCE).files;
        for rel in expected {
            let path = self.dest.join(&rel);
            let bytes = fs::read(self.source.join(&rel)).unwrap();
            assert_eq!(fs::read(&path).unwrap(), bytes, "{rel}");
            assert_eq!(
                fs::metadata(path).unwrap().modified().unwrap(),
                UNIX_EPOCH + Duration::from_secs(source[&rel].written),
                "{rel}"
            );
            assert_eq!(files[&rel], source[&rel]);
            assert_eq!(
                self.carrier.folder.read(&self.key, JOINER, &rel).unwrap(),
                bytes
            );
            // A joining device independently seals every one of its own slots.
            assert_ne!(
                fs::read(self.blob(SOURCE, &rel)).unwrap(),
                fs::read(self.blob(JOINER, &rel)).unwrap()
            );
        }
        no_temps(self.root.path());
    }
}

#[test]
fn missing_truncated_and_wrong_same_length_blobs_retry_without_false_publication() {
    let f = Join::new();
    let bad = [&f.paths[1], &f.paths[23], &f.paths[61]];
    fs::remove_file(f.blob(SOURCE, bad[0])).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(f.blob(SOURCE, bad[1]))
        .unwrap()
        .set_len(8)
        .unwrap();
    // Validly sealed for the correct slot, but the old manifest still names
    // the original bytes. Length and authenticated decryption alone cannot tell.
    let mut other = fs::read(f.source.join(bad[2])).unwrap();
    other[0] ^= 1;
    f.carrier
        .folder
        .write(&f.key, SOURCE, bad[2], &other)
        .unwrap();

    let report = f.receive();
    assert_eq!(report.errors.len(), bad.len(), "{report:?}");
    assert!(report.kept.is_empty());
    f.verify(&report, &bad);
    let files = f.carrier.manifest(&f.key, JOINER).files;
    assert_eq!(files.len(), f.paths.len() - bad.len());
    for rel in bad {
        assert!(report.errors.iter().any(|e| e.contains(rel)));
        assert!(!f.dest.join(rel).exists());
        assert!(!files.contains_key(rel));
        assert!(!report.pushed.contains(rel));
        assert!(!f.blob(JOINER, rel).exists());
        f.carrier
            .folder
            .write(&f.key, SOURCE, rel, &fs::read(f.source.join(rel)).unwrap())
            .unwrap();
    }
    let retry = f.receive();
    assert!(retry.errors.is_empty(), "{retry:?}");
    assert_eq!(retry.pushed, bad.map(String::clone));
    assert_eq!(
        retry.pulled,
        bad.map(|rel| (rel.clone(), SOURCE.to_owned()))
    );
    assert_eq!(
        f.carrier.manifest(&f.key, JOINER).files,
        f.carrier.manifest(&f.key, SOURCE).files
    );
    assert_eq!(f.receive(), Report::default());
    no_temps(f.root.path());
}

#[test]
fn local_create_during_read_and_existing_edits_are_respected_in_a_mixed_join() {
    let mut f = Join::new();
    let same = &f.paths[2];
    let older = &f.paths[8];
    let newer = &f.paths[42];
    let race = &f.paths[71];
    put(
        &f.dest.join(same),
        &fs::read(f.source.join(same)).unwrap(),
        CLOCK - 1,
    );
    put(&f.dest.join(older), b"old local", CLOCK - 2);
    put(&f.dest.join(newer), b"newer local", CLOCK + 500);
    f.carrier.create_on_read = Some((race.clone(), f.dest.join(race)));

    let report = f.receive();
    assert_eq!(report.errors.len(), 1, "{report:?}");
    assert!(report.errors[0].contains(race));
    assert_eq!(report.kept, std::slice::from_ref(older));
    assert_eq!(
        fs::read(f.dest.join(format!("{older}.{JOINER}.lost"))).unwrap(),
        b"old local"
    );
    assert_eq!(fs::read(f.dest.join(newer)).unwrap(), b"newer local");
    assert_eq!(fs::read(f.dest.join(race)).unwrap(), b"created here");
    assert_eq!(
        fs::metadata(f.dest.join(same)).unwrap().modified().unwrap(),
        UNIX_EPOCH + Duration::from_secs(CLOCK - 1)
    );
    assert_eq!(
        report.pushed,
        f.paths
            .iter()
            .filter(|p| *p != race)
            .cloned()
            .collect::<Vec<_>>()
    );
    assert!(!f.carrier.manifest(&f.key, JOINER).files.contains_key(race));
    f.verify(&report, &[same, newer, race]);
    let retry = f.receive();
    assert!(retry.errors.is_empty(), "{retry:?}");
    assert!(retry.pulled.is_empty());
    assert_eq!(retry.pushed, std::slice::from_ref(race));
    assert_eq!(
        f.carrier.folder.read(&f.key, JOINER, race).unwrap(),
        b"created here"
    );
    assert_eq!(f.receive(), Report::default());
    no_temps(f.root.path());
}

#[test]
fn only_the_carrier_with_a_failed_write_retries_that_slot() {
    let f = Join::new();
    let mut second = Observed::new(f.root.path().join("second"));
    let failed = &f.paths[45];
    second.failed_slot = Some(failed.clone());
    let run = |other: &Observed| exchange(&f.dest, JOINER, &f.key, false, &[&f.carrier, other]);
    let report = run(&second);
    assert_eq!(report.errors.len(), 1, "{report:?}");
    assert!(report.errors[0].contains(failed));
    assert_eq!(report.pushed, f.paths);
    f.verify(&report, &[]);
    assert_eq!(f.carrier.take_writes(), f.paths);
    assert_eq!(second.take_writes(), f.paths);
    let partial = second.manifest(&f.key, JOINER).files;
    assert_eq!(partial.len(), f.paths.len() - 1);
    assert!(!partial.contains_key(failed));

    second.failed_slot = None;
    let retry = run(&second);
    assert!(retry.errors.is_empty(), "{retry:?}");
    assert!(retry.pulled.is_empty());
    assert_eq!(retry.pushed, std::slice::from_ref(failed));
    assert!(f.carrier.take_writes().is_empty());
    assert_eq!(second.take_writes(), std::slice::from_ref(failed));
    assert_eq!(
        second.manifest(&f.key, JOINER).files,
        f.carrier.manifest(&f.key, JOINER).files
    );
    assert_eq!(run(&second), Report::default());
    no_temps(f.root.path());
}

#[cfg(unix)]
#[test]
fn a_dangling_destination_cannot_be_replaced_and_the_staged_file_is_removed() {
    let mut f = Join::new();
    let blocked = [&f.paths[3], &f.paths[63]];
    for rel in blocked {
        f.carrier
            .symlink_on_read
            .push((rel.clone(), f.dest.join(rel)));
    }
    let report = f.receive();
    assert_eq!(report.errors.len(), blocked.len(), "{report:?}");
    f.verify(&report, &blocked);
    for rel in blocked {
        assert!(report.errors.iter().any(|e| e.contains(rel)));
        assert_eq!(
            fs::read_link(f.dest.join(rel)).unwrap(),
            Path::new("absent")
        );
        assert!(!report.pushed.contains(rel));
        assert!(!f.carrier.manifest(&f.key, JOINER).files.contains_key(rel));
    }
}

#[cfg(unix)]
#[test]
fn retry_of_a_failed_library_barrier_must_flush_before_publication() {
    let mut f = Join::new();
    // Move the directory before the final barrier, after all payload writes.
    // The second exchange finds all files already installed on the receiver.
    f.carrier.move_library_before_flush = Some(f.dest.clone());
    for expected in [80, 0] {
        let report = f.receive();
        assert_eq!(report.pulled.len(), expected);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("Reading library flush"));
        assert!(!f
            .carrier
            .manifests(&f.key)
            .iter()
            .any(|m| m.device == JOINER));
        fs::rename(f.dest.join("saved-library"), f.dest.join("library")).unwrap();
    }
    f.carrier.move_library_before_flush = None;
    let retry = f.receive();
    assert!(retry.pulled.is_empty() && retry.errors.is_empty());
    assert_eq!(f.carrier.manifest(&f.key, JOINER).files.len(), 80);
}

#[test]
fn mixed_join_reports_failures_in_profile_order() {
    let f = Join::new();
    let first = &f.paths[0];
    let last = &f.paths[79];
    fs::remove_file(f.blob(SOURCE, first)).unwrap();
    // This destination must fail during the coordinator's serial pass.
    fs::create_dir_all(f.dest.join(last)).unwrap();
    let report = f.receive();
    assert_eq!(report.errors.len(), 2, "{report:?}");
    assert!(report.errors[0].contains(first));
    assert!(report.errors[1].contains(last));
    assert!(f.carrier.worker_read.load(Ordering::Relaxed));
}

#[test]
fn case_aliases_keep_serial_order_across_filesystems() {
    let f = Join::new();
    let mut manifest = f.carrier.manifest(&f.key, SOURCE);
    let rel = "themes/039.theme";
    let alias = "themes/039.THEME";
    manifest
        .files
        .insert(alias.into(), manifest.files[rel].clone());
    f.carrier
        .write(
            &f.key,
            SOURCE,
            alias,
            &fs::read(f.source.join(rel)).unwrap(),
        )
        .unwrap();
    f.carrier.write_manifest(&f.key, &manifest).unwrap();
    let report = f.receive();
    assert!(report.errors.is_empty(), "{report:?}");
    assert!(!f.carrier.worker_read.load(Ordering::Relaxed));
    assert_eq!(
        fs::read(f.dest.join(rel)).unwrap(),
        fs::read(f.source.join(rel)).unwrap()
    );
}
