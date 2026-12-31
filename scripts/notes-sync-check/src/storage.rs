//! Space regression check and opt-in measurements of encrypted history.
//! Run with cargo test --lib storage::storage_cost -- --ignored --exact --nocapture --test-threads=1.
//! The workload, capture IDs and sampling order are fixed. Vault keys,
//! encryption nonces, device IDs and the writer's clock stay real.

use crate::{
    fixtures::{Device, Pair},
    notes_capture::{draft, Origin},
    notes_history as history,
    notes_model::{sha256, Document},
    notes_session as session,
    notes_store::WriteCap,
};
use std::{fmt::Write, fs, path::Path, time::Instant};

const EPOCH: u64 = 1_700_000_000;
const ID: &str = "e0cf491dcfed405b9b73abf743b0d001";

#[derive(Default, Debug, PartialEq)]
struct Footprint {
    files: u64,
    bytes: u64,
    #[cfg(unix)]
    allocated: u64,
}

impl Footprint {
    // st_blocks counts file data in 512-byte units, independent of the
    // volume block size. Directory nodes and metadata are excluded.
    fn add(&mut self, dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let info = entry.metadata().unwrap();
            if info.is_dir() {
                self.add(&entry.path());
            } else {
                assert!(info.is_file());
                self.files += 1;
                self.bytes += info.len();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    self.allocated += info.blocks() * 512;
                }
            }
        }
    }

    fn measure(label: &str, path: &Path) -> Self {
        let mut result = Self::default();
        result.add(path);
        assert!(result.files > 0);
        eprintln!("  {label}: {result:?}");
        result
    }
}

fn timed<T>(run: impl FnOnce() -> T) -> (T, u128) {
    let start = Instant::now();
    let result = run();
    (result, start.elapsed().as_micros())
}

fn report(label: &str, mut times: Vec<u128>) {
    times.sort_unstable();
    let n = times.len();
    let percentile = |p: usize| times[(n * p).div_ceil(100) - 1];
    eprintln!(
        "  {label} n={n} p50_us={} p95_us={}",
        percentile(50usize),
        percentile(95)
    );
}

fn next(seed: &mut u64) -> usize {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 32) as usize
}

// Vary names, measurements, times and order. Each paragraph resembles a
// field log, with Unicode, lists and Markdown headings. No external data.
fn journal(kib: usize, edition: usize) -> String {
    let mut seed = 700 + edition as u64;
    let mut text = format!("# Estuary log — survey {edition}\n\n");
    let sites = [
        "Willow Bend",
        "Kingfisher Spit",
        "Osprey Point",
        "Café Pier",
        "Old Sluice",
        "Mill Reach",
        "Elk Island",
    ];
    let skies = [
        "overcast",
        "mist clearing",
        "steady rain",
        "clear",
        "broken cloud",
        "onshore breeze",
    ];
    while text.len() < kib * 1024 {
        let n = next(&mut seed);
        let site = sites[n % sites.len()];
        let sky = skies[next(&mut seed) % skies.len()];
        writeln!(text, "## {site} · {:02}:{:02}\n\n{sky}, {}.{} °C. Salinity {}.{} ‰ at {} cm.\n- [ ] Check sensor {:04} against the log for transect {}.\n", n % 24, (n / 24) % 60, n % 17 + 4, n % 10, n % 31, next(&mut seed)%10, next(&mut seed)%200, next(&mut seed)%10000, next(&mut seed)%97).unwrap();
    }
    text
}

fn edit(doc: &mut Document, step: usize, kib: usize, replace: bool) {
    if replace {
        doc.body = journal(kib, step);
    } else if step % 10 == 0 {
        let mut clip = draft(
            Origin::Page {
                url: format!("https://example.org/estuary/tides/{step}"),
                title: format!("Tide table {step}"),
                quote: format!(
                    "A second low tide at {:02}:15. Compare the upstream station after sunrise.",
                    step % 24
                ),
                container: "PERSONAL".into(),
            },
            EPOCH + step as u64,
        )
        .unwrap();
        let id = format!("{step:032x}");
        doc.body
            .push_str(&clip.markdown.replace(clip.source.id(), &id));
        clip.source.0.insert("id".into(), id.into());
        doc.push_source(clip.source);
    } else if step % 7 == 0 {
        doc.set_tags(&["estuary".into(), format!("week-{}", step / 7)]);
    } else if step % 4 == 0 {
        doc.body = doc.body.replacen("[ ]", "[x]", 1);
    } else if step % 3 == 0 {
        let at = (step * 3301) % doc.body.len();
        let p = doc.body.as_bytes()[..at]
            .iter()
            .rposition(|&b| b == b'\n')
            .unwrap_or(0);
        doc.body
            .insert_str(p, &format!("\nCalibration verified at station {step}."));
    } else {
        writeln!(
            doc.body,
            "Day {step} · sampled {} m upstream, repeat after high tide.",
            5 * step
        )
        .unwrap();
    }
}

fn sync(device: &Device, pair: &Pair, quiet: bool) -> u128 {
    device.select();
    let root = &pair.carrier;
    let carrier = nus_sync::Folder { root: root.clone() };
    let (rep, us) = timed(|| {
        history::sync(
            &device.profile,
            &device.home.id,
            &pair.key,
            false,
            &[(root.clone(), &carrier)],
            &session::history_busy(),
        )
    });
    assert!(rep.errors.is_empty(), "{rep:?}");
    if quiet {
        assert!(rep.pushed.is_empty() && rep.pulled.is_empty(), "{rep:?}");
    }
    us
}

fn measure(name: &str, kib: usize, changes: usize, replace: bool) {
    eprintln!("case={name} initial_kib={kib} edits={changes} trash=1 undelete=1");
    let pair = Pair::new();
    let (a, b) = (&pair.a, &pair.b);
    let cap = WriteCap::test();
    let mut doc = Document::new(ID, "Estuary fieldwork", true, EPOCH);
    doc.body = journal(kib, 0);
    let path = a.home.create(&cap, doc).unwrap().path;
    let mut saved = vec![a.home.read_file(&path).unwrap()];
    let (mut opens, mut saves, mut both) = (vec![], vec![], vec![]);
    for step in 1..=changes {
        let (mut snap, open) = timed(|| a.home.open(&path).unwrap());
        edit(&mut snap.doc, step, kib, replace);
        let (_, save) = timed(|| a.home.commit(&cap, &path, &snap.base, snap.doc).unwrap());
        opens.push(open);
        saves.push(save);
        both.push(open + save);
        saved.push(a.home.read_file(&path).unwrap());
    }
    report("open", opens);
    report("save", saves);
    report("open+save (excluding edit generation)", both);
    for trash in [true, false] {
        let snap = a.home.open(&path).unwrap();
        if trash {
            a.home.trash(&cap, &path, &snap.base).unwrap();
        } else {
            a.home.restore(&cap, &path, &snap.base).unwrap();
        }
        saved.push(a.home.read_file(&path).unwrap());
    }
    let hashes: Vec<_> = saved.iter().map(|v| sha256(v)).collect();
    let head = hashes.last().unwrap();
    eprintln!(
        "  versions={} plaintext_head_bytes={} plaintext_all_bytes={}",
        saved.len(),
        saved.last().unwrap().len(),
        saved.iter().map(Vec::len).sum::<usize>()
    );
    let archive = ".state/committed-v1";
    Footprint::measure("sender before upload", &a.home.root.join(archive));
    for device in [a, b] {
        device.select();
        history::set_enabled(&device.profile, &pair.key, true).unwrap();
    }
    let upload = sync(a, &pair, false);
    let cold = sync(b, &pair, false);
    let repeat = sync(b, &pair, true);
    eprintln!("  initial_upload_us={upload} cold_receive_us={cold} repeat_receive_us={repeat}");
    Footprint::measure("sender", &a.home.root.join(archive));
    Footprint::measure("cold receiver", &b.home.root.join(archive));
    Footprint::measure("encrypted folder carrier", &pair.carrier);
    let (versions, list_time) = timed(|| history::history(&b.home, ID).unwrap());
    assert_eq!(versions.current, *head);
    assert_eq!(versions.versions.len(), hashes.len());
    assert!(versions.forks.is_empty());
    assert!(versions
        .versions
        .iter()
        .all(|v| !v.boundary && hashes.contains(&v.hash)));
    let mut seed = 31337;
    let mut order: Vec<_> = (0..saved.len()).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, next(&mut seed) % (i + 1));
    }
    let mut reads = vec![];
    for &i in &order {
        let (d, elapsed) = timed(|| history::read(&b.home, ID, &hashes[i]).unwrap());
        reads.push(elapsed);
        assert_eq!(d.revision(), i as u64 + 1);
        assert_eq!(d.deleted_at().is_some(), i == changes + 1);
        assert!(d.sources().iter().all(|s| s.verified() == Some(true)));
        assert_eq!(sha256(&d.to_bytes()), hashes[i]);
        assert!(d.to_bytes() == saved[i]);
    }
    eprintln!(
        "  cold_hashes_verified={} list_us={list_time}",
        hashes.len()
    );
    report("random read", reads);
    // Time real restores after measuring both storage footprints. Each
    // creates a child on B, keeping all original hashes intact.
    let receiver = b.home.head_path(ID, "");
    let mut expected = head.clone();
    let mut restores = vec![];
    for &i in order.iter().filter(|&&i| i < saved.len() - 1).take(20) {
        let (_, elapsed) =
            timed(|| history::choose(&b.home, ID, &expected, &hashes[i], &[]).unwrap());
        restores.push(elapsed);
        let raw = b.home.read_file(&receiver).unwrap();
        let restored = Document::parse(&raw).unwrap();
        let source = Document::parse(&saved[i]).unwrap();
        assert_eq!(restored.revision(), (saved.len() + restores.len()) as u64);
        assert_eq!(restored.meta["nus"]["previous_sha256"], expected);
        assert_eq!(restored.body, source.body);
        assert_eq!(restored.tags(), source.tags());
        assert_eq!(
            restored.meta["nus"]["sources"],
            source.meta["nus"]["sources"]
        );
        assert!(restored.deleted_at().is_none());
        expected = sha256(&raw);
    }
    report("random restore", restores);
}

// A full compressed copy of this high-entropy body on each save would
// exceed the budget. Compare file lengths so filesystem block sizes and
// directory overhead cannot make this test platform-dependent.
#[test]
fn small_edits_share_the_body_in_both_vaults_and_on_the_carrier() {
    let pair = Pair::new();
    let (a, b) = (&pair.a, &pair.b);
    let cap = WriteCap::test();
    let mut doc = Document::new(ID, "Sample IDs", true, EPOCH);
    let mut seed = 1987;
    for _ in 0..1536 {
        writeln!(doc.body, "{:08x}", next(&mut seed)).unwrap();
    }
    let path = a.home.create(&cap, doc).unwrap().path;
    let mut saved = vec![a.home.read_file(&path).unwrap()];
    for i in 1..=12 {
        let mut snap = a.home.open(&path).unwrap();
        writeln!(snap.doc.body, "Correction {i}").unwrap();
        a.home.commit(&cap, &path, &snap.base, snap.doc).unwrap();
        saved.push(a.home.read_file(&path).unwrap());
    }
    let budget = saved.iter().map(|v| v.len() as u64).sum::<u64>() / 4;
    for device in [a, b] {
        device.select();
        history::set_enabled(&device.profile, &pair.key, true).unwrap();
        sync(device, &pair, false);
        let dir = device.home.root.join(".state/committed-v1");
        assert!(Footprint::measure("archive", &dir).bytes < budget);
        for raw in &saved {
            assert_eq!(device.home.archived(ID, &sha256(raw)).unwrap(), *raw);
        }
    }
    assert!(Footprint::measure("carrier", &pair.carrier).bytes < budget);
}

#[test]
#[ignore = "Opt in to measuring real sealed files, sync and history latency"]
fn storage_cost() {
    measure("medium", 120, 52, false);
    measure("small", 2, 32, false);
    measure("replacement", 120, 20, true);
}
