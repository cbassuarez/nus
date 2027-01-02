//! The profile on more than one device, with no account and nothing
//! readable in flight or at rest anywhere but your machines.
//!
//! **The key.** 32 random bytes, made once (`nus sync key`), shown as a
//! word you copy to the next device (`nus sync join <key>`). It never
//! leaves your devices; nothing derives it from a password. Every file
//! is sealed with XChaCha20-Poly1305 under that key, the file's own path
//! as associated data so a blob can't be moved to another slot; names on
//! the carrier are hashes of the key and the label, so nothing readable
//! is there at all. See docs/SYNC.md.
//!
//! **The carriers.** A folder — one your OS or Syncthing already moves
//! (iCloud Drive, OneDrive, Dropbox, a USB stick) — and/or a git remote.
//! Each carrier holds, per device, an encrypted manifest and the sealed
//! files. Both can be on.
//!
//! **The merge.** Settings merge against each device's last verified
//! publication. Ordinary files use a deterministic writer clock. Conflicting
//! copies remain beside the winner as `<file>.<device>.lost`. Deleting a
//! theme, surface or layout retires its published revision across devices.
//! Library exchange shares the local writer's OS lock.
//!
//! **What syncs.** Profile identity, appearance and portable settings.
//! The personal-content and open-tabs choices are local to each device.
//! No cookies, caches, downloads or shell replay.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use nus_compat::profile::mercury::Receipt;
use serde::{Deserialize, Serialize};

pub mod backup;
mod fresh;
mod legacy_notes;
mod merge;
pub use merge::{cancel_preference, prefer_incoming};
pub mod enrollment;
pub mod notes;
pub mod pair;

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const MAGIC: &[u8; 4] = b"NUS1";

/// The files that travel, relative to the profile. `session.json` only
/// when asked.
pub const ALWAYS: &[&str] = &[
    "settings.json",
    "me.json",
    "mercury.json",
    "rules.luau",
    "folders.json",
    "ports.json",
    "memory.md",
    "sites.json",
    "containers.json",
    "blocklist.txt",
    "avatar.png",
];
pub const DIRS: &[&str] = &["layouts", "themes", "surfaces", "library", "notes"];
pub const SESSION: &str = "session.json";
/// Files that only grow — an assistant's memory, written from wherever
/// it worked — merge as the union of their lines instead of one side
/// losing: theirs in their order, then whatever of ours they lacked.
pub const UNION: &[&str] = &["memory.md"];

fn private_local(rel: &str) -> bool {
    matches!(rel, "session.json" | "memory.md") || note_path(rel)
}

/// Only legacy profile notes use the file manifest. Canonical personal
/// notes (`notes/<32 hex id>.md`) travel with their verified ancestors
/// through the separate Notes catalogs, outside whole-file replacement.
fn note_path(rel: &str) -> bool {
    rel.strip_prefix("notes/")
        .or_else(|| rel.strip_prefix("notes\\"))
        .is_some_and(|n| {
            let stem = n.strip_suffix(".md");
            let canonical = stem.is_some_and(|s| {
                s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            });
            stem.is_some() && !canonical && !n.contains(['/', '\\'])
        })
}
fn read_local(profile: &Path, rel: &str) -> std::io::Result<Vec<u8>> {
    if private_local(rel) {
        nus_vault::read_at(profile, &profile.join(rel))
    } else {
        std::fs::read(profile.join(rel))
    }
}

fn library_path(rel: &str) -> bool {
    rel == "library" || rel.starts_with("library/") || rel.starts_with("library\\")
}

fn library_payload(rel: &str) -> bool {
    let (name, length) = if let Some(name) = rel
        .strip_prefix("library/objects/")
        .and_then(|s| s.strip_suffix(".article"))
    {
        (name, 64)
    } else if let Some(name) = rel.strip_prefix("library/").and_then(|s| {
        s.strip_suffix(".json")
            .or_else(|| s.strip_suffix(".article"))
    }) {
        (name, 32)
    } else {
        return false;
    };
    name.len() == length && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn lock_library(profile: &Path) -> std::io::Result<std::fs::File> {
    let root = profile.join("library");
    std::fs::create_dir_all(&root)?;
    let path = root.join(".writer.lock");
    for part in [&root, &path] {
        if std::fs::symlink_metadata(part).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::Error::other(
                "Library paths must not traverse symbolic links",
            ));
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    // A process forked elsewhere in the app keeps a copy of this descriptor,
    // and so the lock, until its exec: wait that moment out (the library
    // store does the same) rather than fail a sync on it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(e) => return Err(std::io::Error::other(e.to_string())),
        }
    }
    // Keep the inode: unlinking a lock permits two independent writers.
    Ok(file)
}

enum Flush {
    Rename,
    Fresh,
    // Only fresh files which can be fetched again. Parent sync at batch end.
    Batch,
    Durable,
}

// Stage replacements beside their destination.
fn replace_file(
    path: &Path,
    bytes: &[u8],
    written: Option<SystemTime>,
    flush: Flush,
) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing destination directory"))?;
    let mut file = tempfile::Builder::new()
        .prefix(".sync-")
        .tempfile_in(parent)?;
    file.write_all(bytes)?;
    if let Some(time) = written {
        file.as_file().set_modified(time)?;
    }
    match flush {
        Flush::Batch => nus_compat::flush_batch_file(file.as_file())?,
        Flush::Durable => file.as_file().sync_all()?,
        Flush::Rename | Flush::Fresh => {}
    }
    // A local create can race even the final instruction before rename.
    if matches!(flush, Flush::Fresh | Flush::Batch) {
        file.persist_noclobber(path).map_err(|e| e.error)?;
    } else {
        file.persist(path).map_err(|e| e.error)?;
    }
    #[cfg(unix)]
    if matches!(flush, Flush::Durable) {
        std::fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

/// The union of two line-files: `theirs` in order, then the lines of
/// `ours` they don't have, in ours' order. Blank lines are kept as they
/// come in theirs and dropped from the tail, so a merge never doubles
/// the spacing.
pub fn union_lines(theirs: &str, ours: &str) -> String {
    let mut out: Vec<&str> = theirs.lines().collect();
    let have: std::collections::HashSet<&str> =
        theirs.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut added = false;
    for l in ours.lines() {
        if l.trim().is_empty() || have.contains(l) {
            continue;
        }
        out.push(l);
        added = true;
    }
    let mut s = out.join("\n");
    if theirs.ends_with('\n') || (added && !s.is_empty()) {
        s.push('\n');
    }
    s
}

// --- the key ---

/// A new key from the OS's randomness.
pub fn new_key() -> [u8; KEY_LEN] {
    let mut k = [0u8; KEY_LEN];
    getrandom::getrandom(&mut k).expect("randomness");
    k
}

/// The key as the word you copy: base32, lower case, no padding, in
/// groups of four. `nus5-…`.
pub fn encode_key(k: &[u8; KEY_LEN]) -> String {
    let s = base32_encode(k);
    let groups: Vec<String> = s
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).to_string())
        .collect();
    format!("nus5-{}", groups.join("-"))
}

pub fn decode_key(word: &str) -> Option<[u8; KEY_LEN]> {
    let w = word.trim().to_ascii_lowercase();
    let w = w.strip_prefix("nus5-")?;
    let s: String = w.chars().filter(|c| *c != '-').collect();
    let bytes = base32_decode(&s)?;
    if bytes.len() != KEY_LEN {
        return None;
    }
    let mut k = [0u8; KEY_LEN];
    k.copy_from_slice(&bytes);
    Some(k)
}

/// The key as 24 words to write down: BIP39's English list, whose last word
/// carries a checksum, so a slip of the pen is caught rather than taken.
pub fn paper_key(k: &[u8; KEY_LEN]) -> String {
    bip39::Mnemonic::from_entropy(k)
        .expect("32 bytes is a 24-word mnemonic")
        .to_string()
}

/// A key from its 24 words.
pub fn from_paper(words: &str) -> Option<[u8; KEY_LEN]> {
    let words = words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let m = bip39::Mnemonic::parse_in_normalized(bip39::Language::English, &words).ok()?;
    m.to_entropy().try_into().ok()
}

/// `n` words naming `bytes` (a fingerprint people can read out to each
/// other): BIP39's English list, eleven bits of a blake3 hash each.
pub fn words(bytes: &[u8], n: usize) -> String {
    let list = bip39::Language::English.word_list();
    let h = blake3::hash(bytes);
    let h = h.as_bytes();
    (0..n)
        .map(|i| {
            let bit = i * 11;
            let v = (u32::from(h[bit / 8]) << 16
                | u32::from(h[bit / 8 + 1]) << 8
                | u32::from(h[bit / 8 + 2]))
                >> (13 - bit % 8)
                & 0x7ff;
            list[v as usize]
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// A key from either way of writing it: the `nus5-` word, or 24 words.
pub fn decode_any(text: &str) -> Option<[u8; KEY_LEN]> {
    decode_key(text).or_else(|| from_paper(text))
}

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buf: u64 = 0;
    let mut bits = 0;
    for &b in data {
        buf = (buf << 8) | b as u64;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buf >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf: u64 = 0;
    let mut bits = 0;
    for c in s.bytes() {
        let v = ALPHABET.iter().position(|&a| a == c)? as u64;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

// --- sealing ---

/// Seal `plain` for `path` (the associated data): magic · nonce · box.
pub fn seal(key: &[u8; KEY_LEN], path: &str, plain: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce).expect("randomness");
    let boxed = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: path.as_bytes(),
            },
        )
        .expect("seal");
    let mut out = Vec::with_capacity(4 + NONCE_LEN + boxed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&boxed);
    out
}

/// Open a sealed blob for `path`; None when the key or the path is wrong.
pub fn open(key: &[u8; KEY_LEN], path: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 4 + NONCE_LEN || &sealed[..4] != MAGIC {
        return None;
    }
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = XNonce::from_slice(&sealed[4..4 + NONCE_LEN]);
    cipher
        .decrypt(
            nonce,
            Payload {
                msg: &sealed[4 + NONCE_LEN..],
                aad: path.as_bytes(),
            },
        )
        .ok()
}

// --- the manifest ---

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// blake3 of the plaintext, hex.
    pub hash: String,
    /// The writer's clock when it last changed, seconds since the epoch.
    pub written: u64,
    pub size: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub device: String,
    /// Human-readable alias. Older devices used their name for the ID.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Last retired revisions of user-managed themes, surfaces and layouts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, Entry>,
    /// When this manifest was written.
    pub at: u64,
    pub files: BTreeMap<String, Entry>,
    /// The nus that wrote it (`nus sync devices`); empty from older builds.
    #[serde(default)]
    pub nus: String,
}

impl Manifest {
    pub fn display_name(&self) -> &str {
        if self.label.is_empty() {
            &self.device
        } else {
            &self.label
        }
    }
}

fn device_label(profile: &Path, device: &str) -> String {
    if !device.starts_with("nus-id-") {
        return device.to_owned();
    }
    std::fs::read_to_string(profile.join("sync/device"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(device_name)
}

static BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The app's version, written into this device's manifests.
pub fn set_build(version: &str) {
    let _ = BUILD.set(version.to_string());
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// Both directions use the same payload policy. In particular an older
// peer can advertise backups or a session the receiver did not opt into.
fn travels(rel: &str, session: bool) -> bool {
    if ALWAYS.contains(&rel) || (session && rel == SESSION) || library_payload(rel) {
        return true;
    }
    let Some((dir, name)) = rel.split_once('/') else {
        return false;
    };
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name.ends_with(".lost")
        && !name.starts_with(".sync-")
        && !(name.starts_with('.') && name.ends_with(".tmp"))
        && (matches!(dir, "layouts" | "surfaces" | "themes") || note_path(rel))
}

/// The files to sync under `profile`, relative paths, sorted.
pub fn files_to_sync(profile: &Path, session: bool) -> Vec<String> {
    let Ok(personal) = merge::personal_enabled(profile) else {
        return Vec::new();
    };
    let mut paths = local_paths(profile, session, personal);
    paths.retain(|rel| personal || !merge::personal(rel));
    paths
}

fn local_paths(profile: &Path, session: bool, library: bool) -> Vec<String> {
    let mut v: Vec<String> = ALWAYS
        .iter()
        .copied()
        .chain(session.then_some(SESSION))
        .filter(|f| {
            profile
                .join(f)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
        })
        .map(str::to_owned)
        .collect();
    for &dir in DIRS.iter().chain(["library/objects"].iter()) {
        if !library && library_path(dir) {
            continue;
        }
        let path = profile.join(dir);
        if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if let Ok(rd) = std::fs::read_dir(path) {
            for e in rd.flatten() {
                let Ok(name) = e.file_name().into_string() else {
                    continue;
                };
                let rel = format!("{dir}/{name}");
                if travels(&rel, session) && e.file_type().is_ok_and(|t| t.is_file()) {
                    v.push(rel);
                }
            }
        }
    }
    v.sort_unstable();
    v
}

fn entry(bytes: &[u8], written: u64) -> Entry {
    Entry {
        hash: blake3::hash(bytes).to_hex().to_string(),
        written,
        size: bytes.len() as u64,
    }
}

// A peer's folder path, carrier and session opt-in belong to that
// machine. Strip these fields on the wire, then restore this profile's
// choices on receipt. Older manifests still contain the full settings.
const DEVICE_PREFS: &[&str] = &[
    // Device permissions and local integrations cannot be granted by a peer.
    "ask_ctx",
    "download_dir",
    "download_ask",
    "download_done",
    "hands",
    "hands_hosts",
    "hands_confirm_submit",
    "osc52",
    "phone",
    "place",
    "ports_hidden",
    "ports_kill_confirm",
    "ports_probe",
    "ports_tunnel",
    "start_on_launch",
    "ssh_integration",
    "forge_git",
    "sync_snapshots",
    "sync_personal",
    "sync_folder",
    "sync_git",
    "sync_session",
    "sync_every_min",
    "sync_at_quit",
];

fn settings_for(bytes: Vec<u8>, local: Option<&[u8]>) -> std::io::Result<Vec<u8>> {
    use serde_json::Value;
    let mut settings: Value = serde_json::from_slice(&bytes)?;
    let previous = local.map(serde_json::from_slice::<Value>).transpose()?;
    if !settings.is_object()
        || settings
            .get("behavior")
            .is_some_and(|b| !b.is_null() && !b.is_object())
    {
        return Err(std::io::Error::other("Invalid synchronized settings"));
    }
    for &field in DEVICE_PREFS {
        let value = previous
            .as_ref()
            .and_then(|old| old.get("behavior")?.get(field));
        if let Some(v) = value {
            settings["behavior"][field] = v.clone();
        } else if let Some(b) = settings.get_mut("behavior").and_then(Value::as_object_mut) {
            b.remove(field);
        }
    }
    merge::local_paths_and_permissions(&mut settings, previous.as_ref())?;
    // Make the shared bytes stable whether this device has sync fields or not.
    if settings.get("behavior").is_some_and(Value::is_object) {
        Ok(serde_json::to_vec_pretty(&settings)?)
    } else {
        Ok(bytes)
    }
}

/// Apply a historic or conflict copy without replacing this device's sync choices.
pub fn restore_settings(profile: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dest = profile.join("settings.json");
    let local = match std::fs::read(&dest) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let saved = settings_for(bytes.to_vec(), local.as_deref())?;
    replace_file(&dest, &saved, None, Flush::Durable)
}

// Local crash recovery also contains terminal screens, commands and
// handles to live processes. Only the tab and window layout travels.
fn portable_session(bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    use serde_json::Value;
    fn trim(window: &mut Value) {
        if let Some(tabs) = window.get_mut("tabs").and_then(Value::as_array_mut) {
            for tab in tabs.iter_mut().filter_map(Value::as_object_mut) {
                tab.remove("shell");
                tab.remove("shell_right");
            }
        }
        if let Some(others) = window.get_mut("windows").and_then(Value::as_array_mut) {
            others.iter_mut().for_each(trim);
        }
    }
    let mut window: Value = serde_json::from_slice(&bytes)?;
    if !window.is_object() {
        return Err(std::io::Error::other("Invalid synchronized session"));
    }
    trim(&mut window);
    Ok(serde_json::to_vec(&window)?)
}

fn shared_bytes(rel: &str, bytes: Vec<u8>) -> std::io::Result<Vec<u8>> {
    match rel {
        "settings.json" => settings_for(bytes, None),
        SESSION => portable_session(bytes),
        _ => Ok(bytes),
    }
}

fn payload(profile: &Path, rel: &str) -> std::io::Result<Vec<u8>> {
    shared_bytes(rel, read_local(profile, rel)?)
}

fn snapshot(profile: &Path, rel: &str) -> std::io::Result<(Entry, Vec<u8>)> {
    let meta = profile.join(rel).symlink_metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("Expected a regular profile file"));
    }
    let written = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let bytes = payload(profile, rel)?;
    // A new 0.x installation only records eligibility. Give that observation
    // the lowest logical clock so a real manual claim always wins, even if
    // the new device opened the profile more recently.
    let written = if rel == "mercury.json" {
        if Receipt::decode(&bytes).is_some_and(|r| r.legacy_claimed()) {
            written.max(1)
        } else {
            0
        }
    } else {
        written
    };
    Ok((entry(&bytes, written), bytes))
}

/// This device's manifest of the profile as it is on disk.
pub fn local_manifest(profile: &Path, device: &str, session: bool) -> Manifest {
    let files = files_to_sync(profile, session)
        .into_iter()
        .filter_map(|rel| snapshot(profile, &rel).ok().map(|(e, _)| (rel, e)))
        .collect();
    Manifest {
        device: device.into(),
        label: device_label(profile, device),
        removed: BTreeMap::new(),
        at: now(),
        files,
        nus: BUILD.get().cloned().unwrap_or_default(),
    }
}

// --- carriers ---

/// Where sealed files live: a folder (one your OS syncs) or a git work
/// tree (pushed and pulled around the exchange).
pub trait Carrier {
    /// Opt in only if distinct blob slots can be read and written concurrently.
    /// Manifest publication and before/after always stay on the coordinator.
    fn concurrent_io(&self) -> Option<&(dyn Carrier + Sync)> {
        None
    }
    fn name(&self) -> String;
    /// Every device's manifest the carrier holds.
    fn manifests(&self, key: &[u8; KEY_LEN]) -> Vec<Manifest>;
    fn read(&self, key: &[u8; KEY_LEN], device: &str, rel: &str) -> Option<Vec<u8>>;
    fn write(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        rel: &str,
        plain: &[u8],
    ) -> anyhow::Result<()>;
    fn write_manifest(&self, key: &[u8; KEY_LEN], m: &Manifest) -> anyhow::Result<()>;
    /// The exact storage location for sealed rotation receipts.
    fn rotation_root(&self) -> Option<&Path> {
        None
    }
    /// Reject a destination which already holds an unrelated encrypted profile.
    fn check_key(&self, _key: &[u8; KEY_LEN]) -> anyhow::Result<()> {
        Ok(())
    }
    /// Read the same device list that passed the destination check. An
    /// interrupted writer can resume its own unpublished slot during exchange.
    fn checked_manifests(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
    ) -> anyhow::Result<Vec<Manifest>> {
        self.checked_manifests_with_notes(key, device, None)
    }
    fn checked_manifests_with_notes(
        &self,
        key: &[u8; KEY_LEN],
        _device: &str,
        _verify: Option<&VerifyNotes<'_>>,
    ) -> anyhow::Result<Vec<Manifest>> {
        self.check_key(key)?;
        Ok(self.manifests(key))
    }
    /// Before reading (a pull) and after writing (a push); the folder does nothing.
    fn before(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn after(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// A folder: `<root>/<device>/<rel>.enc` and `<root>/<device>/manifest.enc`.
pub struct Folder {
    pub root: PathBuf,
}

/// A name on the carrier that says nothing: the key and the label, hashed.
/// A stranger holding the folder sees neither your hostnames nor which
/// files exist, only how many and how big.
fn slot(key: &[u8; KEY_LEN], label: &str) -> String {
    let mut h = blake3::Hasher::new();
    h.update(key);
    h.update(label.as_bytes());
    h.finalize().to_hex()[..16].to_string()
}

fn device_dir(key: &[u8; KEY_LEN], device: &str) -> String {
    slot(key, &format!("device:{device}"))
}

fn enc_name(key: &[u8; KEY_LEN], rel: &str) -> String {
    format!("{}.enc", slot(key, &format!("file:{rel}")))
}

impl Carrier for Folder {
    fn rotation_root(&self) -> Option<&Path> {
        Some(&self.root)
    }
    fn check_key(&self, key: &[u8; KEY_LEN]) -> anyhow::Result<()> {
        if self.root.try_exists()? {
            enrollment::inspect(&self.root, key)?;
        }
        Ok(())
    }
    fn checked_manifests_with_notes(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        verify: Option<&VerifyNotes<'_>>,
    ) -> anyhow::Result<Vec<Manifest>> {
        if self.root.try_exists()? {
            enrollment::checked_manifests(&self.root, key, device, verify)
        } else {
            Ok(Vec::new())
        }
    }
    fn concurrent_io(&self) -> Option<&(dyn Carrier + Sync)> {
        Some(self)
    }
    fn name(&self) -> String {
        format!("folder {}", self.root.display())
    }
    fn manifests(&self, key: &[u8; KEY_LEN]) -> Vec<Manifest> {
        let mut v = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.root) {
            for e in rd.flatten() {
                if !e.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let p = e.path().join("manifest.enc");
                if !p.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Some(m) =
                        enrollment::manifest(key, &e.file_name().to_string_lossy(), &bytes)
                    {
                        v.push(m);
                    }
                }
            }
        }
        v
    }
    fn read(&self, key: &[u8; KEY_LEN], device: &str, rel: &str) -> Option<Vec<u8>> {
        let bytes = std::fs::read(
            self.root
                .join(device_dir(key, device))
                .join(enc_name(key, rel)),
        )
        .ok()?;
        open(key, rel, &bytes)
    }
    fn write(
        &self,
        key: &[u8; KEY_LEN],
        device: &str,
        rel: &str,
        plain: &[u8],
    ) -> anyhow::Result<()> {
        let dir = self.root.join(device_dir(key, device));
        let path = dir.join(enc_name(key, rel));
        let bytes = seal(key, rel, plain);
        // A new blob isn't visible via the manifest until publication.
        // Existing slots must remain intact if their replacement fails.
        let create = || std::fs::File::create_new(&path);
        let mut file = match create() {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(dir)?;
                create()?
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Ok(replace_file(&path, &bytes, None, Flush::Rename)?);
            }
            Err(e) => return Err(e.into()),
        };
        std::io::Write::write_all(&mut file, &bytes)?;
        Ok(())
    }
    fn write_manifest(&self, key: &[u8; KEY_LEN], m: &Manifest) -> anyhow::Result<()> {
        let dir = self.root.join(device_dir(key, &m.device));
        std::fs::create_dir_all(&dir)?;
        replace_file(
            &dir.join("manifest.enc"),
            &seal(key, "manifest", &serde_json::to_vec(m)?),
            None,
            Flush::Rename,
        )?;
        Ok(())
    }
}

mod git;
pub use git::{validate_git_remote, Git};

// --- the exchange ---

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub pushed: Vec<String>,
    pub pulled: Vec<(String, String)>, // (file, from device)
    pub kept: Vec<String>,             // losers kept as .lost
    pub errors: Vec<String>,
}

struct Publication<'a> {
    carrier: &'a dyn Carrier,
    manifest: Manifest,
    changed: bool,
}

struct Remote {
    source: usize,
    device: String,
    entry: Entry,
    settings_base: Option<Vec<u8>>,
}

impl Remote {
    fn fetch(
        &self,
        source: &dyn Carrier,
        key: &[u8; KEY_LEN],
        rel: &str,
        rep: &mut Report,
    ) -> Option<Vec<u8>> {
        let bytes = source.read(key, &self.device, rel);
        if bytes.is_none() {
            rep.errors.push(format!(
                "{}: {rel}: file unavailable; retry after delivery",
                source.name()
            ));
        }
        bytes
    }
}

fn newer(a: &Entry, b: &Entry) -> bool {
    // The v1 clock has second precision. Resolve simultaneous, independent
    // writes identically on every device, regardless of directory order.
    (a.written, &a.hash) > (b.written, &b.hash)
}

/// Preserve a conflict before changing the original. Vault records are
/// bound to their relative path, so a byte copy of one cannot be reopened
/// as a .lost file. Seal the plaintext at its new path instead.
pub fn keep_conflict(profile: &Path, rel: &str, device: &str) -> std::io::Result<()> {
    let lost = conflict_path(profile, rel, device)?;
    if private_local(rel) {
        nus_vault::write_at(profile, &lost, &read_local(profile, rel)?)
    } else {
        std::fs::copy(profile.join(rel), lost).map(|_| ())
    }
}

fn conflict_path(profile: &Path, rel: &str, device: &str) -> std::io::Result<PathBuf> {
    let device = device.replace(['/', '\\', ':', '.'], "_");
    // A purely numeric suffix is otherwise mistaken for a backup number.
    let device = if device.bytes().all(|c| c.is_ascii_digit()) {
        format!("device-{device}")
    } else {
        device
    };
    let mut lost = profile.join(format!("{rel}.{device}.lost"));
    let mut n = 2;
    while lost.try_exists()? {
        lost = profile.join(format!("{rel}.{device}.{n}.lost"));
        n += 1;
    }
    Ok(lost)
}

fn pull(
    profile: &Path,
    device: &str,
    rel: &str,
    mine: Option<&(Entry, Vec<u8>)>,
    remote: &Remote,
    mut bytes: Vec<u8>,
    report: &mut Report,
) -> anyhow::Result<(Entry, Vec<u8>)> {
    let mut incoming = remote.entry.clone();
    anyhow::ensure!(
        entry(&bytes, incoming.written) == incoming,
        "carrier file does not match its manifest; retry after delivery"
    );
    let dest = profile.join(rel);
    let union = mine.is_some() && UNION.contains(&rel);
    if matches!(rel, "settings.json" | SESSION) {
        bytes = shared_bytes(rel, bytes)?;
        incoming = entry(&bytes, incoming.written);
    }
    let mercury = if rel == "mercury.json" {
        Some(Receipt::decode(&bytes).ok_or_else(|| anyhow::anyhow!("Invalid Mercury receipt"))?)
    } else {
        None
    };
    if let Some((old, ours)) = mine {
        if bytes == *ours {
            return Ok((old.clone(), bytes));
        }
        // The carrier may have been slow. Do not overwrite an edit made
        // while reading it, even if its size and whole-second clock match.
        anyhow::ensure!(
            payload(profile, rel)? == *ours,
            "edited during sync; try again"
        );
        if let Some(receipt) = &mercury {
            // Older peers can republish a generated receipt with a real
            // mtime. Keep the original claim even against one of those.
            if !receipt.legacy_claimed()
                && Receipt::decode(ours).is_some_and(|r| r.legacy_claimed())
            {
                return Ok((
                    entry(ours, incoming.written.saturating_add(1)),
                    ours.clone(),
                ));
            }
        } else if union {
            bytes =
                union_lines(std::str::from_utf8(&bytes)?, std::str::from_utf8(ours)?).into_bytes();
            if bytes != *ours && blake3::hash(&bytes).to_hex().as_str() != incoming.hash {
                incoming = entry(&bytes, now().max(incoming.written.saturating_add(1)));
            } else if bytes == *ours {
                return Ok((old.clone(), bytes));
            }
        } else if let Some(base) = &remote.settings_base {
            let incoming_wins = newer(&incoming, old);
            let (merged, conflict) = merge::settings(base, ours, &bytes, incoming_wins)?;
            if conflict {
                if incoming_wins {
                    keep_conflict(profile, rel, device)?;
                } else {
                    merge::keep_remote(profile, &remote.device, &bytes)?;
                }
                report.kept.push(rel.into());
            }
            bytes = merged;
            incoming = entry(&bytes, old.written.max(incoming.written).saturating_add(1));
        } else {
            keep_conflict(profile, rel, device)?;
            report.kept.push(rel.into());
        }
    } else {
        anyhow::ensure!(!dest.try_exists()?, "created during sync; try again");
    }
    let time = UNIX_EPOCH
        .checked_add(std::time::Duration::from_secs(incoming.written))
        .ok_or_else(|| anyhow::anyhow!("Invalid writer time"))?;
    if private_local(rel) {
        nus_vault::write_at(profile, &dest, &bytes)?;
        std::fs::File::options()
            .write(true)
            .open(&dest)?
            .set_modified(time)?;
    } else {
        let flush = if !library_path(rel) {
            if mine.is_none() {
                Flush::Fresh
            } else {
                Flush::Rename
            }
        } else if mine.is_none() && rel.ends_with(".json") {
            Flush::Batch
        } else {
            Flush::Durable
        };
        if rel == "settings.json" && mine.is_some() {
            let local = read_local(profile, rel)?;
            let saved = settings_for(bytes.clone(), Some(&local))?;
            replace_file(&dest, &saved, Some(time), flush)?;
        } else {
            let generated = mercury.is_some() && incoming.written == 0;
            replace_file(&dest, &bytes, (!generated).then_some(time), flush)?;
        }
    }
    report.pulled.push((rel.into(), remote.device.clone()));
    Ok((incoming, bytes))
}

/// One manifest listing per carrier. Read each local file once and reuse
/// the same bytes for its hash and all uploads. No profile-sized byte cache.
pub fn exchange(
    profile: &Path,
    device: &str,
    key: &[u8; KEY_LEN],
    session: bool,
    carriers: &[&dyn Carrier],
) -> Report {
    exchange_with_notes(profile, device, key, session, carriers, None)
}

/// The Notes layer owns the catalog and revision graph format. Only it can
/// confirm a complete standalone archive before the first profile publication.
pub type VerifyNotes<'a> = dyn Fn(&notes::Store<'_>) -> Result<(), String> + 'a;

pub fn exchange_with_notes(
    profile: &Path,
    device: &str,
    key: &[u8; KEY_LEN],
    session: bool,
    carriers: &[&dyn Carrier],
    verify: Option<&VerifyNotes<'_>>,
) -> Report {
    let mut rep = Report::default();
    let mut targets = Vec::new();
    let mut join = match merge::Join::load(profile, key) {
        Ok(join) => join,
        Err(e) => {
            rep.errors.push(format!("Cannot verify pending join: {e}"));
            return rep;
        }
    };
    let personal = match merge::personal_enabled(profile) {
        Ok(enabled) => enabled,
        Err(e) => {
            rep.errors
                .push(format!("Cannot read sync preferences: {e}"));
            return rep;
        }
    };
    let allowed = |rel: &str| personal || !merge::personal(rel);
    let label = device_label(profile, device);
    let mut retired = merge::Retired::new(profile, key);
    let mut paths: BTreeMap<String, Option<Remote>> = BTreeMap::new();
    let build = BUILD.get().cloned().unwrap_or_default();
    for &carrier in carriers {
        let manifests = match carrier
            .before()
            .and_then(|()| carrier.checked_manifests_with_notes(key, device, verify))
        {
            Ok(manifests) => manifests,
            Err(e) => {
                rep.errors.push(format!("{}: {e}", carrier.name()));
                continue;
            }
        };
        if let Err(e) = rotation::resume(profile, device, key, carrier) {
            rep.errors
                .push(format!("{}: rotation cleanup: {e}", carrier.name()));
            continue;
        }
        if join.active() && !manifests.iter().any(|m| m.device != device) {
            rep.errors.push(format!(
                "{}: no other device found. Wait for the original profile before joining.",
                carrier.name()
            ));
            continue;
        }
        let mut previous = None;
        for m in manifests {
            retired.observe(&m);
            if m.device == device {
                previous = Some(m);
                continue;
            }
            for (rel, entry) in m.files {
                if !travels(&rel, session) || !allowed(&rel) {
                    continue;
                }
                let best = paths.entry(rel).or_default();
                if best.as_ref().is_none_or(|b| newer(&entry, &b.entry)) {
                    *best = Some(Remote {
                        source: targets.len(),
                        device: m.device.clone(),
                        settings_base: None,
                        entry,
                    });
                }
            }
        }
        let changed = previous
            .as_ref()
            .is_none_or(|m| m.nus != build || m.label != label);
        let mut manifest = previous.unwrap_or_default();
        manifest.device = device.into();
        manifest.label = label.clone();
        manifest.nus = build.clone();
        targets.push(Publication {
            carrier,
            manifest,
            changed,
        });
    }
    if targets.is_empty() || (join.active() && !rep.errors.is_empty()) {
        return rep;
    }
    if let Err(e) = join.select(&paths) {
        rep.errors.push(format!("Cannot save pending join: {e}"));
        return rep;
    }

    // Don't make local readers wait for a git fetch, push or carrier listing.
    let guard = match personal.then(|| lock_library(profile)) {
        None => None,
        Some(Ok(lock)) => Some(lock),
        Some(Err(e)) => {
            rep.errors.push(format!("Reading library deferred: {e}"));
            None
        }
    };
    let library = guard.is_some();
    if !library {
        paths.retain(|rel, _| !library_path(rel));
    }
    let mut locals = local_paths(profile, session, library);
    locals.retain(|rel| allowed(rel));
    let local_count = locals.len();
    for rel in locals {
        paths.entry(rel).or_default();
    }
    retired.include_prior_paths(&targets, &mut paths);
    for t in &mut targets {
        let files = &mut t.manifest.files;
        let total = files.len();
        files.retain(|rel, _| {
            paths.contains_key(rel) || (personal && !library && library_payload(rel))
        });
        t.changed |= files.len() != total;
    }
    let io = if paths.len().saturating_sub(local_count) >= fresh::MIN_FILES
        && fresh::distinct(paths.keys())
    {
        targets
            .iter()
            .map(|t| t.carrier.concurrent_io())
            .collect::<Option<Vec<_>>>()
    } else {
        None
    };
    let mut fresh = Vec::new();
    // Prepare a destination directory just once, including for a new
    // device receiving many files. Never write through a linked directory.
    let mut prepared = std::collections::BTreeSet::new();
    let unavailable = retired.unavailable(&targets, &mut rep);
    for (rel, mut remote) in paths {
        if let Some((dir, _)) = rel.rsplit_once('/') {
            if unavailable.contains(dir) {
                continue;
            }
            if !prepared.contains(dir) {
                let parent = profile.join(dir);
                if let Err(e) = std::fs::create_dir_all(&parent).and_then(|_| {
                    if parent.symlink_metadata()?.is_dir() {
                        Ok(())
                    } else {
                        Err(std::io::Error::other("Expected a profile directory"))
                    }
                }) {
                    rep.errors.push(format!("{dir}: {e}"));
                    continue;
                }
                prepared.insert(dir.to_owned());
            }
        }
        // Legacy migration retires the old file under the Notes writer lock.
        let _note_guard = if note_path(&rel) {
            match legacy_notes::begin(profile, &rel) {
                Ok(guard) => Some(guard),
                Err(e) => {
                    rep.errors.push(format!("{rel}: Notes deferred: {e}"));
                    continue;
                }
            }
        } else {
            None
        };
        let mut local = match snapshot(profile, &rel) {
            Ok(pair) => Some(pair),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                rep.errors.push(format!("{rel}: {e}"));
                continue;
            }
        };
        if let Some((mine, _)) = &mut local {
            // An edit and the preceding publication can share a timestamp.
            // Keep a logical writer clock across repeated scans of that file.
            if let Some(old) = targets
                .iter()
                .filter_map(|t| t.manifest.files.get(&rel))
                .filter(|_| rel != "mercury.json" || mine.written != 0)
                .max_by_key(|e| e.written)
            {
                if (rel == "settings.json" || merge::asset(&rel)) && mine.hash == old.hash {
                    // Changing a local carrier or touching the same asset's
                    // mtime must not win against an edit or deletion.
                    mine.written = old.written;
                } else if mine.written <= old.written {
                    mine.written = old.written.saturating_add(u64::from(mine.hash != old.hash));
                }
            }
        }
        if merge::asset(&rel) {
            match retired.reconcile(
                &rel,
                local.as_mut().map(|(e, _)| e),
                &mut remote,
                &mut targets,
                &mut rep,
            ) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => {
                    rep.errors.push(format!("{rel}: {e}"));
                    continue;
                }
            }
        }
        let prefer = join.prefers(&rel);
        if !prefer && rel == "settings.json" {
            if let (Some((mine, _)), Some(r)) = (&local, &mut remote) {
                match merge::settings_base(profile, &targets, key, mine, &r.entry) {
                    Ok(base) => r.settings_base = base,
                    Err(e) => {
                        rep.errors.push(format!("{rel}: {e}"));
                        continue;
                    }
                }
            }
        }
        if let Some(remote) = remote.filter(|r| {
            prefer
                || r.settings_base.is_some()
                || local
                    .as_ref()
                    .is_none_or(|(e, _)| e.hash != r.entry.hash && newer(&r.entry, e))
        }) {
            if !prefer
                && io.is_some()
                && local.is_none()
                && fresh::eligible(&rel, &remote, &targets)
                && !targets
                    .iter()
                    .any(|t| t.manifest.removed.contains_key(&rel))
            {
                fresh.push(fresh::Job {
                    rel,
                    remote,
                    prior_errors: std::mem::take(&mut rep.errors),
                });
                continue;
            }
            let Some(plain) = remote.fetch(targets[remote.source].carrier, key, &rel, &mut rep)
            else {
                continue;
            };
            if local.is_none() && _note_guard.is_some() {
                match legacy_notes::already_imported(profile, &rel, &plain) {
                    Ok(true) => {
                        for t in &mut targets {
                            t.changed |= t.manifest.files.remove(&rel).is_some();
                        }
                        continue;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        rep.errors.push(format!("{rel}: Notes deferred: {e}"));
                        continue;
                    }
                }
            }
            match pull(
                profile,
                device,
                &rel,
                local.as_ref(),
                &remote,
                plain,
                &mut rep,
            ) {
                Ok(pair) => {
                    if let Err(e) = join.applied(&rel) {
                        rep.errors
                            .push(format!("{rel}: could not save join progress: {e}"));
                        return rep;
                    }
                    local = Some(pair);
                }
                Err(e) => {
                    rep.errors.push(format!("{rel}: {e}"));
                    continue;
                }
            }
        }
        let Some((e, bytes)) = local else { continue };
        if rel == "settings.json" {
            if let Err(err) = merge::checkpoint(profile, &targets, key, &e) {
                rep.errors.push(format!("{rel}: {err}"));
                continue;
            }
        }
        let mut pushed = false;
        for t in &mut targets {
            let old = t.manifest.files.get(&rel);
            if old == Some(&e) {
                continue;
            }
            if old.is_none_or(|old| old.hash != e.hash) {
                if let Err(err) = t.carrier.write(key, device, &rel, &bytes) {
                    // Keep the previous entry (or none) so this carrier
                    // retries the failed blob on the next exchange.
                    rep.errors
                        .push(format!("{}: {rel}: {err}", t.carrier.name()));
                    continue;
                }
                pushed = true;
            }
            t.manifest.removed.remove(&rel);
            t.manifest.files.insert(rel.clone(), e.clone());
            t.changed = true;
        }
        if pushed {
            rep.pushed.push(rel);
        }
    }
    if let Some(io) = io.filter(|_| !fresh.is_empty()) {
        fresh::receive(profile, device, key, &io, &fresh, &mut targets, &mut rep);
    }
    // A failed batch barrier leaves the files installed but unadvertised.
    // Retry it before publishing those local files on the next exchange.
    #[cfg(unix)]
    if rep
        .pulled
        .iter()
        .map(|(rel, _)| rel)
        .chain(&rep.pushed)
        .any(|rel| library_path(rel) && rel.ends_with(".json"))
    {
        if let Err(e) = std::fs::File::open(profile.join("library")).and_then(|dir| dir.sync_all())
        {
            rep.errors.push(format!("Reading library flush: {e}"));
            return rep;
        }
    }
    for t in &mut targets {
        if t.changed {
            t.manifest.at = now();
            if let Err(err) = t.carrier.write_manifest(key, &t.manifest) {
                rep.errors
                    .push(format!("{}: manifest: {err}", t.carrier.name()));
            }
        }
    }
    drop(guard);
    for t in targets {
        if let Err(err) = t.carrier.after() {
            rep.errors.push(format!("{}: {err}", t.carrier.name()));
        }
    }
    rep
}
// --- devices, rotation, history ---

/// Every device the carriers know, the newest manifest of each, newest first.
pub fn devices(key: &[u8; KEY_LEN], carriers: &[&dyn Carrier]) -> Vec<Manifest> {
    let mut by: BTreeMap<String, Manifest> = BTreeMap::new();
    for c in carriers {
        for m in c.manifests(key) {
            if by.get(&m.device).is_none_or(|old| m.at > old.at) {
                by.insert(m.device.clone(), m);
            }
        }
    }
    let mut v: Vec<Manifest> = by.into_values().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.at));
    v
}

/// Where a device's sealed copy of `rel` sits on a carrier, relative to its
/// root: names that say nothing without the key.
pub fn carrier_path(key: &[u8; KEY_LEN], device: &str, rel: &str) -> String {
    format!("{}/{}", device_dir(key, device), enc_name(key, rel))
}

mod rotation;
pub use rotation::{rotate_checked, KeyState};

/// Exchange with the old key, publish and verify each replacement, persist
/// the new key, then retire the unchanged old slots. The flag tells callers
/// whether persistence succeeded, even when a later cleanup failed.
pub fn rotate(
    profile: &Path,
    device: &str,
    old: &[u8; KEY_LEN],
    new: &[u8; KEY_LEN],
    session: bool,
    roots: &[(PathBuf, &dyn Carrier)],
) -> (Report, bool) {
    rotate_with_save(profile, device, old, new, session, roots, || Ok(()))
}

/// Persist the new key after the last successful exchange and before
/// retiring any prior carrier copies. A failed save leaves them usable.
pub fn rotate_with_save(
    profile: &Path,
    device: &str,
    old: &[u8; KEY_LEN],
    new: &[u8; KEY_LEN],
    session: bool,
    roots: &[(PathBuf, &dyn Carrier)],
    save: impl FnOnce() -> Result<(), String>,
) -> (Report, bool) {
    let (report, state) = rotate_checked(profile, device, old, new, session, roots, save);
    (report, state == KeyState::Replacement)
}

/// One past version of a file on the git carrier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub commit: String,
    /// When it was committed, seconds since the epoch.
    pub at: u64,
    pub device: String,
}

/// Every committed version of `rel`, from every device the carrier knows,
/// newest first. The work tree is the git carrier's clone.
pub fn history(work: &Path, key: &[u8; KEY_LEN], rel: &str) -> anyhow::Result<Vec<Version>> {
    let folder = Folder {
        root: work.to_path_buf(),
    };
    let mut v = Vec::new();
    for m in folder.manifests(key) {
        let path = carrier_path(key, &m.device, rel);
        let out = nus_compat::command("git")
            .args(["log", "--format=%H %ct", "--", &path])
            .current_dir(work)
            .output()?;
        if !out.status.success() {
            anyhow::bail!("git log: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some((commit, at)) = line.split_once(' ') {
                v.push(Version {
                    commit: commit.into(),
                    at: at.trim().parse().unwrap_or(0),
                    device: m.device.clone(),
                });
            }
        }
    }
    v.sort_by_key(|a| std::cmp::Reverse(a.at));
    Ok(v)
}

/// The plaintext of `rel` as `version` committed it.
pub fn version_at(
    work: &Path,
    key: &[u8; KEY_LEN],
    rel: &str,
    version: &Version,
) -> anyhow::Result<Vec<u8>> {
    let path = carrier_path(key, &version.device, rel);
    let out = nus_compat::command("git")
        .args(["show", &format!("{}:{path}", version.commit)])
        .current_dir(work)
        .output()?;
    if !out.status.success() {
        anyhow::bail!("git show: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    open(key, rel, &out.stdout)
        .ok_or_else(|| anyhow::anyhow!("that version does not open with this key"))
}

/// A device name: the hostname, or what the user set.
pub fn device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            nus_compat::command("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "this-device".into())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paper_key_is_the_same_key() {
        let k = new_key();
        let words = paper_key(&k);
        assert_eq!(words.split_whitespace().count(), 24);
        assert_eq!(from_paper(&words), Some(k));
        assert_eq!(
            from_paper(&format!("  {}  ", words.to_uppercase().replace(' ', "\n "))),
            Some(k)
        );
        assert_eq!(decode_any(&encode_key(&k)), Some(k));
        // A wrong last word fails the checksum. The last word is three bits
        // of the key and eight of checksum: a word that differs in a
        // checksum bit alone is always wrong (an arbitrary one is right
        // about one time in 290, which made this test fail now and then).
        let list = bip39::Language::English.word_list();
        let mut w: Vec<&str> = words.split_whitespace().collect();
        let i = list.iter().position(|x| *x == w[23]).unwrap();
        w[23] = list[i ^ 1];
        assert_eq!(from_paper(&w.join(" ")), None);
    }

    fn profile_with(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("rules.luau"), text).unwrap();
    }

    #[test]
    fn rotation_leaves_the_old_key_nothing() {
        let base = std::env::temp_dir().join(format!("nus-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let carrier = Folder {
            root: base.join("carrier"),
        };
        let (a, b) = (base.join("a"), base.join("b"));
        profile_with(&a, "-- a");
        profile_with(&b, "-- b");
        let (old, new) = (new_key(), new_key());
        assert!(exchange(&a, "a", &old, false, &[&carrier])
            .errors
            .is_empty());
        assert!(exchange(&b, "b", &old, false, &[&carrier])
            .errors
            .is_empty());
        assert_eq!(devices(&old, &[&carrier]).len(), 2);
        let (rep, rotated) = rotate(
            &a,
            "a",
            &old,
            &new,
            false,
            &[(carrier.root.clone(), &carrier as &dyn Carrier)],
        );
        assert!(rep.errors.is_empty(), "{:?}", rep.errors);
        assert!(rotated);
        assert!(devices(&old, &[&carrier]).is_empty());
        let now: Vec<String> = devices(&new, &[&carrier])
            .into_iter()
            .map(|m| m.device)
            .collect();
        assert_eq!(now, ["a"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn history_brings_back_an_older_version() {
        let base = std::env::temp_dir().join(format!("nus-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let remote = base.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        let ok = nus_compat::command("git")
            .args(["init", "--quiet", "--bare"])
            .current_dir(&remote)
            .status();
        if !ok.is_ok_and(|s| s.success()) {
            return; // no git here
        }
        let profile = base.join("profile");
        let key = new_key();
        let git = Git::new(remote.to_str().unwrap(), &base.join("work"));
        profile_with(&profile, "-- first");
        assert!(exchange(&profile, "desk", &key, false, &[&git])
            .errors
            .is_empty());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(profile.join("rules.luau"), "-- second").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(profile.join("rules.luau"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(exchange(&profile, "desk", &key, false, &[&git])
            .errors
            .is_empty());
        let versions = history(&git.work, &key, "rules.luau").unwrap();
        assert_eq!(versions.len(), 2, "{versions:?}");
        assert_eq!(
            version_at(&git.work, &key, "rules.luau", &versions[0]).unwrap(),
            b"-- second"
        );
        assert_eq!(
            version_at(&git.work, &key, "rules.luau", &versions[1]).unwrap(),
            b"-- first"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_memory_file_merges_as_a_union() {
        let theirs = "# memory
- a
- b
";
        let ours = "# memory
- a
- c
";
        assert_eq!(
            union_lines(theirs, ours),
            "# memory
- a
- b
- c
"
        );
        // Nothing of ours missing: theirs, untouched.
        assert_eq!(
            union_lines(
                theirs, "- a
"
            ),
            theirs
        );
        // Blank lines of ours never pile up.
        assert_eq!(
            union_lines(
                "- a
", "

- z

"
            ),
            "- a
- z
"
        );
    }

    #[test]
    fn reading_text_and_position_follow_the_encrypted_carrier() {
        let base = std::env::temp_dir().join(format!(
            "nus-reading-sync-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(a.join("library")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(
            a.join("library/0123456789abcdef0123456789abcdef.json"),
            br#"{"progress":0.0,"title":"A private article"}"#,
        )
        .unwrap();
        std::fs::write(
            a.join("library/0123456789abcdef0123456789abcdef.article"),
            b"Private offline article text",
        )
        .unwrap();
        let carrier = Folder {
            root: base.join("carrier"),
        };
        let key = new_key();
        assert!(exchange(&a, "a", &key, false, &[&carrier])
            .errors
            .is_empty());
        let report = exchange(&b, "b", &key, false, &[&carrier]);
        assert!(report.errors.is_empty());
        assert_eq!(
            std::fs::read(b.join("library/0123456789abcdef0123456789abcdef.article")).unwrap(),
            b"Private offline article text"
        );
        let progress = br#"{"progress":0.65,"title":"A private article"}"#;
        let path = b.join("library/0123456789abcdef0123456789abcdef.json");
        std::fs::write(&path, progress).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() + std::time::Duration::from_secs(3))
            .unwrap();
        assert!(exchange(&b, "b", &key, false, &[&carrier])
            .errors
            .is_empty());
        assert!(exchange(&a, "a", &key, false, &[&carrier])
            .errors
            .is_empty());
        assert_eq!(
            std::fs::read(a.join("library/0123456789abcdef0123456789abcdef.json")).unwrap(),
            progress
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn reading_objects_sync_without_writer_locks_or_temporary_files() {
        let base = std::env::temp_dir().join(format!(
            "nus-reading-objects-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(a.join("library/objects")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let keyname = "0123456789abcdef0123456789abcdef";
        let object = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let metadata = format!("library/{keyname}.json");
        let snapshot = format!("library/objects/{object}.article");
        std::fs::write(
            a.join(&metadata),
            format!(r#"{{"snapshot":"{object}","progress":0.6}}"#),
        )
        .unwrap();
        std::fs::write(a.join(&snapshot), b"Offline article").unwrap();
        for local in [
            "library/.writer.lock",
            "library/.tmp123",
            "library/objects/.tmp456",
            "library/objects/not-a-hash.article",
        ] {
            std::fs::write(a.join(local), b"local only").unwrap();
        }
        assert_eq!(
            files_to_sync(&a, false),
            vec![metadata.clone(), snapshot.clone()]
        );
        let folder = Folder {
            root: base.join("carrier"),
        };
        let key = new_key();
        assert!(exchange(&a, "first", &key, false, &[&folder])
            .errors
            .is_empty());
        assert!(exchange(&b, "second", &key, false, &[&folder])
            .errors
            .is_empty());
        assert_eq!(std::fs::read(b.join(snapshot)).unwrap(), b"Offline article");
        assert_eq!(
            std::fs::read(a.join(&metadata)).unwrap(),
            std::fs::read(b.join(metadata)).unwrap()
        );
        assert!(b.join("library/.writer.lock").exists());
        assert!(!files_to_sync(&b, false)
            .iter()
            .any(|p| p.ends_with(".writer.lock")));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn busy_reading_writer_defers_pull_and_push_without_losing_advertised_files() {
        let base =
            std::env::temp_dir().join(format!("nus-reading-busy-{}-{}", std::process::id(), now()));
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(a.join("library")).unwrap();
        std::fs::create_dir_all(b.join("library")).unwrap();
        let rel = "library/0123456789abcdef0123456789abcdef.json";
        std::fs::write(a.join(rel), b"original").unwrap();
        let folder = Folder {
            root: base.join("carrier"),
        };
        let key = new_key();
        assert!(exchange(&a, "a", &key, false, &[&folder]).errors.is_empty());
        assert!(exchange(&b, "b", &key, false, &[&folder]).errors.is_empty());
        std::fs::write(a.join(rel), b"remote edit").unwrap();
        std::fs::File::options()
            .write(true)
            .open(a.join(rel))
            .unwrap()
            .set_modified(SystemTime::now() + std::time::Duration::from_secs(3))
            .unwrap();
        assert!(exchange(&a, "a", &key, false, &[&folder]).errors.is_empty());
        let guard = lock_library(&b).unwrap();
        std::fs::write(b.join(rel), b"local edit in progress").unwrap();
        std::fs::write(b.join("settings.json"), br#"{"schema":3}"#).unwrap();
        let report = exchange(&b, "b", &key, false, &[&folder]);
        assert_eq!(report.errors.len(), 1);
        assert_eq!(
            std::fs::read(b.join(rel)).unwrap(),
            b"local edit in progress"
        );
        assert!(report.pushed.contains(&"settings.json".to_string()));
        assert_eq!(folder.read(&key, "b", rel).unwrap(), b"original");
        assert!(folder
            .manifests(&key)
            .iter()
            .find(|m| m.device == "b")
            .unwrap()
            .files
            .contains_key(rel));
        drop(guard);
        assert!(exchange(&b, "b", &key, false, &[&folder]).errors.is_empty());
        assert_eq!(std::fs::read(b.join(rel)).unwrap(), b"remote edit");
        assert_eq!(
            std::fs::read(b.join(format!("{rel}.b.lost"))).unwrap(),
            b"local edit in progress"
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn old_manifests_cannot_replace_library_lock_or_temporary_state() {
        let base = std::env::temp_dir().join(format!(
            "nus-reading-old-manifest-{}-{}",
            std::process::id(),
            now()
        ));
        let profile = base.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let folder = Folder {
            root: base.join("carrier"),
        };
        let key = new_key();
        let mut manifest = Manifest {
            device: "old".into(),
            at: now(),
            files: BTreeMap::new(),
            ..Default::default()
        };
        for rel in [
            "library/.writer.lock",
            "library/.tmp123",
            "library/objects/.tmp456",
            "library/0123456789abcdef0123456789abcdef.json.old.lost",
        ] {
            folder
                .write(&key, "old", rel, b"old process state")
                .unwrap();
            manifest.files.insert(
                rel.into(),
                Entry {
                    hash: blake3::hash(b"old process state").to_hex().to_string(),
                    written: now() + 10,
                    size: 17,
                },
            );
        }
        folder.write_manifest(&key, &manifest).unwrap();
        let guard = lock_library(&profile).unwrap();
        drop(guard);
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(profile.join("library/.writer.lock"))
                .unwrap()
                .ino()
        };
        let report = exchange(&profile, "new", &key, false, &[&folder]);
        assert!(report.errors.is_empty());
        assert!(report.pulled.is_empty());
        assert_eq!(
            std::fs::read(profile.join("library/.writer.lock")).unwrap(),
            b""
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                inode,
                std::fs::metadata(profile.join("library/.writer.lock"))
                    .unwrap()
                    .ino()
            );
        }
        assert!(files_to_sync(&profile, false).is_empty());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn key_round_trip() {
        let k = new_key();
        let w = encode_key(&k);
        assert!(w.starts_with("nus5-"));
        assert_eq!(decode_key(&w), Some(k));
        assert_eq!(decode_key(&w.to_uppercase()), Some(k));
        assert_eq!(decode_key("nus5-nope"), None);
    }

    #[test]
    fn seal_is_bound_to_the_path() {
        let k = new_key();
        let s = seal(&k, "settings.json", b"hello");
        assert_eq!(
            open(&k, "settings.json", &s).as_deref(),
            Some(&b"hello"[..])
        );
        assert_eq!(open(&k, "rules.luau", &s), None);
        assert_eq!(open(&new_key(), "settings.json", &s), None);
    }

    #[test]
    fn two_devices_exchange_last_writer_wins() {
        let base = std::env::temp_dir().join(format!("nus-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b, carrier) = (base.join("a"), base.join("b"), base.join("carrier"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        nus_vault::install_test_key(&a).unwrap();
        nus_vault::install_test_key(&b).unwrap();
        let k = new_key();
        let f = Folder {
            root: carrier.clone(),
        };
        // A has prefs; B has nothing.
        std::fs::write(a.join("settings.json"), "{\"a\":1}").unwrap();
        let r = exchange(&a, "alpha", &k, false, &[&f]);
        assert_eq!(r.pushed, vec!["settings.json"]);
        let r = exchange(&b, "beta", &k, false, &[&f]);
        assert_eq!(
            r.pulled,
            vec![("settings.json".to_string(), "alpha".to_string())]
        );
        assert_eq!(
            std::fs::read_to_string(b.join("settings.json")).unwrap(),
            "{\"a\":1}"
        );
        // B edits later: A pulls it and keeps its own as .lost.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(b.join("settings.json"), "{\"b\":2}").unwrap();
        exchange(&b, "beta", &k, false, &[&f]);
        let r = exchange(&a, "alpha", &k, false, &[&f]);
        assert_eq!(r.pulled.len(), 1);
        assert_eq!(
            std::fs::read_to_string(a.join("settings.json")).unwrap(),
            "{\"b\":2}"
        );
        assert_eq!(
            std::fs::read_to_string(a.join("settings.json.alpha.lost")).unwrap(),
            "{\"a\":1}"
        );
        // A second loss keeps its own copy; the first stays as it was.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(b.join("settings.json"), "{\"b\":3}").unwrap();
        exchange(&b, "beta", &k, false, &[&f]);
        exchange(&a, "alpha", &k, false, &[&f]);
        assert_eq!(
            std::fs::read_to_string(a.join("settings.json.alpha.lost")).unwrap(),
            "{\"a\":1}"
        );
        assert_eq!(
            std::fs::read_to_string(a.join("settings.json.alpha.2.lost")).unwrap(),
            "{\"b\":2}"
        );
        // Session only when asked.
        std::fs::write(a.join("session.json"), "{}").unwrap();
        let r = exchange(&a, "alpha", &k, false, &[&f]);
        assert!(!r.pushed.contains(&"session.json".to_string()));
        let r = exchange(&a, "alpha", &k, true, &[&f]);
        assert!(r.pushed.contains(&"session.json".to_string()));
        // The carrier holds only ciphertext, under names that say nothing.
        let dir = carrier.join(device_dir(&k, "alpha"));
        let blob = std::fs::read(dir.join(enc_name(&k, "settings.json"))).unwrap();
        assert!(!blob.windows(5).any(|w| w == b"\"b\":2"));
        assert!(!carrier.join("alpha").exists());
        assert!(!dir.join("settings.json.enc").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn profile_notes_travel_sealed_and_their_lost_copies_stay() {
        assert!(note_path("notes/ideas.md"));
        assert!(!note_path("notes/ideas.md.alpha.lost"));
        assert!(!note_path("notes/sub/ideas.md"));
        assert!(!note_path("notes/ideas.txt"));
        assert!(
            !note_path("notes/2c557afcd3864f9c85f659ea18770ea1.md"),
            "a newer-format note stays local"
        );
        assert!(note_path("notes/2c557afcd3864f9c85f659ea18770ea1-x.md"));
        let base = std::env::temp_dir().join(format!("nus-sync-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b, carrier) = (base.join("a"), base.join("b"), base.join("carrier"));
        std::fs::create_dir_all(a.join("notes")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        nus_vault::install_test_key(&a).unwrap();
        nus_vault::install_test_key(&b).unwrap();
        let k = new_key();
        let f = Folder {
            root: carrier.clone(),
        };
        nus_vault::write_at(&a, &a.join("notes/ideas.md"), b"# ideas\n- reflow").unwrap();
        std::fs::write(a.join("notes/ideas.md.beta.lost"), b"old").unwrap();
        assert_eq!(files_to_sync(&a, false), vec!["notes/ideas.md".to_string()]);
        let r = exchange(&a, "alpha", &k, false, &[&f]);
        assert_eq!(r.pushed, vec!["notes/ideas.md"]);
        exchange(&b, "beta", &k, false, &[&f]);
        // Sealed at rest on the other side too, and readable through its vault.
        let raw = std::fs::read(b.join("notes/ideas.md")).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"reflow"));
        assert_eq!(
            nus_vault::read_at(&b, &b.join("notes/ideas.md")).unwrap(),
            b"# ideas\n- reflow"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
