//! Local recovery for a fresh profile. One archive holds individually sealed
//! records and a sealed index, followed by the index length and format tag.
//! The index authenticates order, names, sizes and content. Reading one record
//! at a time keeps memory bounded even for a substantial reading library.
//!
//! Portable exports use a user-held key. Rolling snapshots use a separate
//! random key sealed by the local vault, independent of sync enrollment.

use crate::{legacy_notes, library_payload, lock_library, new_key, now, open, seal, KEY_LEN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

type Key = [u8; KEY_LEN];
const TAG: &[u8; 8] = b"NUSBKP01";
const INDEX: &str = "nus-backup-v1:index";
const MAX_RECORD: u64 = 64 * 1024 * 1024;
const MAX_INDEX: u64 = 16 * 1024 * 1024;
const MAX_FILES: usize = 100_000;
const LOCAL: &str = ".snapshots";
const KEEP: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Unix seconds when this copy was made.
    pub created: u64,
    pub files: usize,
    pub bytes: u64,
    /// Saved personal note heads, excluding historical revisions.
    pub notes: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Record {
    path: String,
    sealed_bytes: u64,
    hash: String,
}

#[derive(Serialize, Deserialize)]
struct Index {
    created: u64,
    records: Vec<Record>,
}

fn hex(name: &str, len: usize) -> bool {
    name.len() == len && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn directory(rel: &str) -> bool {
    matches!(
        rel,
        "themes"
            | "surfaces"
            | "layouts"
            | "library"
            | "library/objects"
            | "notes"
            | "notes/.state"
            | "notes/.state/trash"
            | "notes/.state/imports"
            | "notes/.state/committed-v1"
            | "notes/.state/revisions"
    ) || matches!(rel.split('/').collect::<Vec<_>>().as_slice(),
        ["notes", ".state", "committed-v1" | "revisions", id] if hex(id,32))
}

// Explicit inclusion in BOTH directions. No sessions, permissions, credentials,
// device enrollment, uncommitted Notes drafts or browser databases.
fn included(rel: &str) -> bool {
    match rel.split('/').collect::<Vec<_>>().as_slice() {
        ["settings.json" | "me.json" | "avatar.png" | "mercury.json" | "folders.json"
        | "containers.json" | "blocklist.txt" | "memory.md" | "rules.luau"] => true,
        ["themes", name] => name.ends_with(".theme") || name.ends_with(".json"),
        ["surfaces", name] => name.ends_with(".json"),
        ["layouts", name] => name.ends_with(".nus.luau"),
        ["notes", name] => name.ends_with(".md"),
        ["notes", ".state", "home.json" | "history-v1.json" | "imports.json"] => true,
        ["notes", ".state", "imports", name] => name.ends_with(".md"),
        ["notes", ".state", "trash", name] => {
            name.strip_suffix(".json").is_some_and(|s| hex(s, 32))
        }
        ["notes", ".state", "committed-v1", id, hash] => hex(id, 32) && hex(hash, 64),
        ["notes", ".state", "revisions", id, name] => hex(id, 32) && name.ends_with(".md"),
        _ => library_payload(rel),
    }
}

fn check_name(path: &str) -> Result<()> {
    // Restrict names to portable single components even when restoring on Unix.
    for part in path.split('/') {
        ensure!(
            !part.is_empty()
                && !part.ends_with([' ', '.'])
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !part.chars().any(char::is_control),
            "Unsupported backup filename"
        );
        let stem = part.split('.').next().unwrap().to_ascii_uppercase();
        ensure!(
            !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !stem
                    .strip_prefix("COM")
                    .or_else(|| stem.strip_prefix("LPT"))
                    .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit()),
            "Reserved backup filename"
        );
    }
    Ok(())
}

fn collect(profile: &Path, folder: &str, paths: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(profile.join(folder))? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = if folder.is_empty() {
            name
        } else {
            format!("{folder}/{name}")
        };
        if directory(&path) {
            ensure!(
                entry.file_type()?.is_dir(),
                "Expected a local backup directory"
            );
            collect(profile, &path, paths)?;
        } else if included(&path) {
            ensure!(
                entry.file_type()?.is_file(),
                "Expected a regular backup file"
            );
            check_name(&path)?;
            ensure!(
                paths.len() < MAX_FILES,
                "Profile has too many backup records"
            );
            paths.push(path);
        }
    }
    Ok(())
}

// Device permissions and automation must require fresh decisions on the copy.
// Keep just the profile's visual and interaction preferences.
fn preferences(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut settings: serde_json::Value = serde_json::from_slice(bytes)?;
    let prefs = settings
        .as_object_mut()
        .context("Unreadable profile settings")?;
    prefs.retain(|k, _| {
        matches!(
            k.as_str(),
            "schema"
                | "surface"
                | "sidebar"
                | "motion"
                | "load_bar"
                | "behavior"
                | "sidebar_pinned"
                | "theme"
                | "system_themes"
                | "cursor"
                | "header"
                | "window_name"
                | "tab_colours"
                | "theme_mode"
                | "preset_name"
                | "font_size"
        )
    });
    if let Some(side) = prefs.get_mut("sidebar").and_then(|v| v.as_object_mut()) {
        side.remove("live_github");
        side.remove("live_ports");
    }
    if let Some(value) = prefs.get_mut("behavior").filter(|v| !v.is_null()) {
        let behavior = value
            .as_object_mut()
            .context("Unreadable behavior preferences")?;
        behavior.retain(|k, _| {
            matches!(
                k.as_str(),
                "app_icon"
                    | "link_opens"
                    | "close_asks"
                    | "follow_os_theme"
                    | "start_on_launch"
                    | "startup_sound"
                    | "window_start"
                    | "splash"
                    | "splash_hold"
                    | "atlas"
                    | "lead"
                    | "highlight"
                    | "shell_colours"
                    | "shell_tint"
                    | "grade"
                    | "truecolour"
                    | "tidy_every"
                    | "dedupe"
                    | "selvedge"
                    | "progress_sidebar"
                    | "ledger"
                    | "tab_state"
                    | "progress_taskbar"
                    | "blocks"
                    | "notes_rail_folded"
                    | "notes_numbers"
                    | "fold_over"
                    | "home_look"
                    | "swipe_look"
                    | "swipe_reach"
                    | "opened_by_others"
                    | "new_tab_place"
                    | "new_window"
                    | "typography"
                    | "home_art"
                    | "footer_themes"
                    | "ui_font"
                    | "ui_weight"
                    | "term_font"
                    | "term_weight"
                    | "pip_band"
                    | "pip_policy"
                    | "pip_progress"
                    | "pip_skip_seconds"
                    | "hatch_look"
                    | "hatch_size"
                    | "hatch_dim"
                    | "hatch_autohide"
            )
        });
    }
    Ok(serde_json::to_vec_pretty(&settings)?)
}

fn protected(path: &str) -> bool {
    path == "memory.md" || path.starts_with("notes/")
}

fn read_record(profile: &Path, rel: &str) -> Result<Vec<u8>> {
    let file = profile.join(rel);
    ensure!(
        file.symlink_metadata()?.is_file(),
        "Expected a regular profile record"
    );
    if protected(rel) {
        return Ok(nus_vault::read_at(profile, &file)?);
    }
    let mut data = Vec::new();
    File::open(file)?
        .take(MAX_RECORD + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_RECORD,
        "Profile file exceeds 64 MiB"
    );
    if rel == "settings.json" {
        return preferences(&data);
    }
    Ok(data)
}

fn label(path: &str) -> String {
    format!("nus-backup-v1:file:{path}")
}

fn capture(profile: &Path, out: &mut File, key: &Key, previous: Option<&Path>) -> Result<bool> {
    ensure!(
        profile.symlink_metadata()?.is_dir(),
        "Expected a local profile"
    );
    // Use the same locks as the native app for heads, predecessor records and
    // reading-list objects. Refuse a partial copy while a writer is busy.
    let _library = profile
        .join("library")
        .try_exists()?
        .then(|| lock_library(profile))
        .transpose()?;
    let _notes = profile
        .join("notes")
        .try_exists()?
        .then(|| legacy_notes::begin(profile, "notes/backup.md"))
        .transpose()?;
    let mut paths = Vec::new();
    collect(profile, "", &mut paths)?;
    ensure!(!paths.is_empty(), "No saved profile data to back up yet");
    paths.sort_unstable();
    // Compare source hashes before writing anything. An unchanging library
    // should never need a second library-sized temporary file.
    if let Some(path) = previous {
        if let Ok(mut last) = open_file(path) {
            if let Ok(index) = read_index(&mut last, key) {
                let mut same = paths.iter().eq(index.records.iter().map(|r| &r.path));
                if same {
                    for r in &index.records {
                        if blake3::hash(&read_record(profile, &r.path)?)
                            .to_hex()
                            .as_str()
                            != r.hash
                        {
                            same = false;
                            break;
                        }
                    }
                }
                if same && visit(&mut last, key, &index, None).is_ok() {
                    return Ok(false);
                }
            }
        }
    }
    let mut index = Index {
        created: now(),
        records: Vec::with_capacity(paths.len()),
    };
    for path in paths {
        let plain = read_record(profile, &path)?;
        ensure!(
            plain.len() as u64 <= MAX_RECORD,
            "Profile record exceeds 64 MiB"
        );
        let sealed = seal(key, &label(&path), &plain);
        out.write_all(&sealed)?;
        index.records.push(Record {
            path,
            sealed_bytes: sealed.len() as u64,
            hash: blake3::hash(&plain).to_hex().to_string(),
        });
    }
    let encrypted = seal(key, INDEX, &serde_json::to_vec(&index)?);
    ensure!(
        encrypted.len() as u64 <= MAX_INDEX,
        "Backup index too large"
    );
    out.write_all(&encrypted)?;
    out.write_all(&(encrypted.len() as u64).to_le_bytes())?;
    out.write_all(TAG)?;
    Ok(true)
}

fn read_index(file: &mut File, key: &Key) -> Result<Index> {
    let mut footer = [0; 16];
    let end = file.seek(SeekFrom::End(-16)).context("Incomplete backup")?;
    file.read_exact(&mut footer)?;
    ensure!(&footer[8..] == TAG, "Unrecognized backup format");
    let len = u64::from_le_bytes(footer[..8].try_into().unwrap());
    ensure!(len <= end && len <= MAX_INDEX, "Invalid backup index size");
    file.seek(SeekFrom::Start(end - len))?;
    let mut encrypted = vec![0; len as usize];
    file.read_exact(&mut encrypted)?;
    let bytes =
        open(key, INDEX, &encrypted).context("Check the recovery words and the backup file")?;
    let index: Index = serde_json::from_slice(&bytes)?;
    ensure!(
        !index.records.is_empty() && index.records.len() <= MAX_FILES,
        "Invalid backup record count"
    );
    let mut names = BTreeSet::new();
    let mut total = 0;
    for r in &index.records {
        check_name(&r.path)?;
        ensure!(
            included(&r.path) && names.insert(r.path.to_lowercase()),
            "Unsupported or repeated backup path"
        );
        ensure!(
            r.sealed_bytes <= MAX_RECORD + 64,
            "Invalid backup record size"
        );
        total += r.sealed_bytes;
    }
    ensure!(total == end - len, "Incomplete backup records");
    Ok(index)
}

fn visit(file: &mut File, key: &Key, index: &Index, dest: Option<&Path>) -> Result<Preview> {
    let mut info = Preview {
        created: index.created,
        files: index.records.len(),
        notes: 0,
        bytes: 0,
    };
    file.rewind()?;
    for r in &index.records {
        let mut encrypted = vec![0; r.sealed_bytes as usize];
        file.read_exact(&mut encrypted)?;
        let plain = open(key, &label(&r.path), &encrypted).context("Unreadable backup record")?;
        ensure!(
            plain.len() as u64 <= MAX_RECORD && blake3::hash(&plain).to_hex().as_str() == r.hash,
            "Backup record differs from index"
        );
        if r.path == "settings.json" {
            ensure!(
                preferences(&plain)? == plain,
                "Backup contains unsupported preferences"
            );
        }
        info.bytes += plain.len() as u64;
        if r.path
            .strip_prefix("notes/")
            .is_some_and(|n| !n.contains('/'))
        {
            info.notes += 1;
        }
        if let Some(root) = dest {
            write_copy(root, &r.path, &plain)?;
        }
    }
    Ok(info)
}

fn flush_dir(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(_path)?.sync_all()?;
    Ok(())
}

fn open_file(path: &Path) -> Result<File> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a regular backup file"
    );
    Ok(File::open(path)?)
}

/// Write and verify an encrypted backup without replacing an existing file.
pub fn export(profile: &Path, file: &Path, key: &Key) -> Result<Preview> {
    let parent = file.parent().context("Choose a backup location")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let mut pending = NamedTempFile::new_in(parent)?;
    capture(profile, pending.as_file_mut(), key, None)?;
    publish(pending, file, parent, key)
}

fn publish(mut pending: NamedTempFile, file: &Path, parent: &Path, key: &Key) -> Result<Preview> {
    let input = pending.as_file_mut();
    input.sync_all()?;
    let index = read_index(input, key)?;
    let info = visit(input, key, &index, None)?;
    pending.persist_noclobber(file).map_err(|e| e.error)?;
    flush_dir(parent)?;
    Ok(info)
}

/// Verify the entire backup before reporting the size of a possible restore.
pub fn preview(file: &Path, key: &Key) -> Result<Preview> {
    let mut input = open_file(file)?;
    let index = read_index(&mut input, key)?;
    visit(&mut input, key, &index, None)
}

fn write_copy(dest: &Path, rel: &str, plain: &[u8]) -> Result<()> {
    // Preserve code as inert text outside the app's automatic search paths.
    let path = if rel == "rules.luau" || rel.starts_with("layouts/") {
        dest.join("review").join(format!("{rel}.txt"))
    } else {
        dest.join(rel)
    };
    let parent = path.parent().context("Missing copy directory")?;
    fs::create_dir_all(parent)?;
    if protected(rel) {
        nus_vault::prepare_at(dest, &path, plain)?.publish(None)?;
        ensure!(
            nus_vault::read_at(dest, &path)? == plain,
            "Could not verify recovered note or memory"
        );
    } else {
        let mut pending = NamedTempFile::new_in(parent)?;
        pending.write_all(plain)?;
        pending.as_file().sync_all()?;
        pending.persist_noclobber(&path).map_err(|e| e.error)?;
    }
    flush_dir(parent)
}

/// A fresh directory is reserved only after all records have authenticated.
/// Existing profiles, including empty directories, are never replaced.
pub fn restore(file: &Path, destination: &Path, key: &Key) -> Result<Preview> {
    let mut input = open_file(file)?;
    let index = read_index(&mut input, key)?;
    visit(&mut input, key, &index, None)?;
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(destination)
    };
    #[cfg(not(unix))]
    let created = fs::create_dir(destination);
    created.context("Choose a new, unused profile directory")?;
    let marker = destination.join(".restore-incomplete");
    File::create_new(&marker)?.sync_all()?;
    if index.records.iter().any(|r| protected(&r.path)) {
        nus_vault::available(destination)?;
    }
    let info = visit(&mut input, key, &index, Some(destination))?;
    fs::remove_file(marker)?;
    flush_dir(destination)?;
    Ok(info)
}

fn number(file: &Path) -> Option<u64> {
    let name = file
        .file_name()?
        .to_str()?
        .strip_prefix("snapshot-")?
        .strip_suffix(".nusbackup")?;
    (name.len() == 20 && name.bytes().all(|b| b.is_ascii_digit()))
        .then(|| name.parse().ok())
        .flatten()
}

/// The managed local copies, newest first. Listing never unlocks the vault.
pub fn snapshots(profile: &Path) -> Result<Vec<PathBuf>> {
    let root = profile.join(LOCAL);
    let mut files = Vec::new();
    if !root.try_exists()? {
        return Ok(files);
    }
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "Expected a local snapshot directory"
    );
    for e in fs::read_dir(root)? {
        let e = e?;
        if e.file_type()?.is_file() && number(&e.path()).is_some() {
            files.push(e.path());
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files)
}

fn local_key(profile: &Path) -> Result<Key> {
    let key = nus_vault::read_at(profile, &profile.join(LOCAL).join("key"))?;
    key.try_into()
        .map_err(|_| anyhow::anyhow!("Invalid local snapshot key"))
}

/// Keep up to ten changing versions. Empty or damaged predecessors are
/// preserved for inspection, never counted as successful recovery points.
pub fn snapshot(profile: &Path) -> Result<Option<PathBuf>> {
    let root = profile.join(LOCAL);
    ensure!(
        profile.symlink_metadata()?.is_dir(),
        "Expected a profile directory"
    );
    if !root.try_exists()? {
        fs::create_dir(&root)?;
    }
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "Expected a local snapshot directory"
    );
    let lock = root.join(".writer.lock");
    ensure!(!lock.is_symlink(), "Invalid snapshot lock");
    let guard = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock)?;
    guard.try_lock().context("A local backup is in progress")?;
    let previous = snapshots(profile)?;
    let key_path = root.join("key");
    if !key_path.try_exists()? {
        ensure!(previous.is_empty(), "Missing local snapshot key");
        nus_vault::prepare_at(profile, &key_path, &new_key())?.publish(None)?;
        flush_dir(&root)?;
    }
    let key = local_key(profile)?;
    let mut pending = NamedTempFile::new_in(&root)?;
    if !capture(
        profile,
        pending.as_file_mut(),
        &key,
        previous.first().map(PathBuf::as_path),
    )? {
        return Ok(None);
    }
    let mut serial = now();
    if let Some(latest) = previous.first() {
        serial = serial.max(
            number(latest)
                .unwrap()
                .checked_add(1)
                .context("Snapshot sequence exhausted")?,
        );
    }
    let file = root.join(format!("snapshot-{serial:020}.nusbackup"));
    publish(pending, &file, &root, &key)?;
    if previous.len() >= KEEP {
        let mut verified = 1;
        for old in previous {
            if preview(&old, &key).is_ok() {
                verified += 1;
                if verified > KEEP {
                    fs::remove_file(old)?;
                }
            }
        }
    }
    flush_dir(&root)?;
    Ok(Some(file))
}

fn snapshot_key(profile: &Path, file: &Path) -> Result<Key> {
    ensure!(
        file.parent().is_some_and(|p| p == profile.join(LOCAL)) && number(file).is_some(),
        "Expected a local snapshot for this profile"
    );
    local_key(profile)
}

pub fn preview_snapshot(profile: &Path, file: &Path) -> Result<Preview> {
    preview(file, &snapshot_key(profile, file)?)
}

pub fn restore_snapshot(profile: &Path, file: &Path, destination: &Path) -> Result<Preview> {
    restore(file, destination, &snapshot_key(profile, file)?)
}
