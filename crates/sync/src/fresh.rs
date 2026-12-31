//! A joining device has two writes per new file. Overlap them across
//! independent paths, keeping one plaintext per worker. The coordinator
//! alone changes manifests, after local installation and carrier writes.
use super::{pull, Carrier, Publication, Remote, Report, KEY_LEN};
use std::path::Path;

pub(super) const MIN_FILES: usize = 32;
const LANES: usize = 4;
pub(super) struct Job {
    pub rel: String,
    pub remote: Remote,
    // Keep the same first reported error as a serial exchange.
    pub prior_errors: Vec<String>,
}

// Names from two distinct manifest entries can alias one local file.
// Preserve serial ordering in that case and for names needing Unicode
// normalization. No assumptions about the destination volume's case rules.
pub(super) fn distinct<'a>(paths: impl Iterator<Item = &'a String>) -> bool {
    let mut names = std::collections::HashSet::new();
    paths
        .filter(|path| {
            path.starts_with("themes/")
                || path.starts_with("layouts/")
                || path.starts_with("surfaces/")
                || path.starts_with("library/")
        })
        .all(|path| {
            path.is_ascii() && names.insert(path.trim_end_matches(['.', ' ']).to_ascii_lowercase())
        })
}

pub(super) fn eligible(rel: &str, remote: &Remote, targets: &[Publication<'_>]) -> bool {
    // Only direct, ordinary files whose verified bytes travel unchanged.
    // Keep private data, preference merges, large objects and any existing
    // carrier records on the single-writer path.
    let Some((dir, name)) = rel.split_once('/') else {
        return false;
    };
    (matches!(dir, "themes" | "layouts" | "surfaces")
        || (dir == "library" && name.ends_with(".json")))
        && remote.entry.size <= 1024 * 1024
        && !targets.iter().any(|t| t.manifest.files.contains_key(rel))
}

pub(super) fn receive(
    profile: &Path,
    device: &str,
    key: &[u8; KEY_LEN],
    io: &[&(dyn Carrier + Sync)],
    jobs: &[Job],
    targets: &mut [Publication<'_>],
    report: &mut Report,
) {
    let run = |chunk: &[Job]| {
        let mut rep = Report::default();
        let mut written = Vec::new();
        for (
            index,
            Job {
                rel,
                remote,
                prior_errors,
            },
        ) in chunk.iter().enumerate()
        {
            rep.errors.extend_from_slice(prior_errors);
            let source = io[remote.source];
            let Some(bytes) = remote.fetch(source, key, rel, &mut rep) else {
                continue;
            };
            let bytes = match pull(profile, device, rel, None, remote, bytes, &mut rep) {
                Ok((_, bytes)) => bytes,
                Err(e) => {
                    rep.errors.push(format!("{rel}: {e}"));
                    continue;
                }
            };
            let before = written.len();
            for (slot, carrier) in io.iter().enumerate() {
                match carrier.write(key, device, rel, &bytes) {
                    Ok(()) => written.push((slot, index)),
                    Err(e) => rep.errors.push(format!("{}: {rel}: {e}", carrier.name())),
                }
            }
            if written.len() > before {
                rep.pushed.push(rel.clone());
            }
        }
        (rep, written)
    };

    // Always use the calling thread for one chunk. If a worker cannot
    // start, process its chunk here too. Fold results in input order.
    let trailing = std::mem::take(&mut report.errors);
    std::thread::scope(|scope| {
        let size = if jobs.len() < MIN_FILES {
            jobs.len()
        } else {
            jobs.len().div_ceil(LANES)
        };
        let mut parts = Vec::new();
        for (i, chunk) in jobs.chunks(size).enumerate() {
            let handle = if i == 0 {
                None
            } else {
                std::thread::Builder::new()
                    .name("sync-receive".into())
                    .spawn_scoped(scope, move || run(chunk))
                    .ok()
            };
            parts.push((chunk, handle));
        }
        for (chunk, handle) in parts {
            let (rep, written) = match handle {
                None => run(chunk),
                Some(handle) => handle
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e)),
            };
            report.errors.extend(rep.errors);
            report.pulled.extend(rep.pulled);
            report.pushed.extend(rep.pushed);
            for (slot, index) in written {
                let Job { rel, remote, .. } = &chunk[index];
                let target = &mut targets[slot];
                target
                    .manifest
                    .files
                    .insert(rel.clone(), remote.entry.clone());
                target.changed = true;
            }
        }
    });
    report.errors.extend(trailing);
    report.pulled.sort_unstable();
    report.pushed.sort_unstable();
}
