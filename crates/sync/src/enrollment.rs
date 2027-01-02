//! Enrollment is local to one profile. Names are labels and may collide or change.
use crate::{device_dir, enc_name, merge, newer, open, travels, Entry, Manifest, KEY_LEN};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

/// Never silently replace a damaged enrollment or reuse an old name as an ID.
pub fn device_id(profile: &Path) -> Result<String> {
    let dir = profile.join("sync");
    let file = dir.join("device-id");
    let read = || -> Result<String> {
        let text = fs::read_to_string(&file)?;
        ensure!(
            text.strip_prefix("nus-id-")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())),
            "Invalid local device ID. Existing sync data was left in place."
        );
        Ok(text)
    };
    if file.try_exists()? {
        return read();
    }
    fs::create_dir_all(&dir)?;
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Could not create a device ID"))?;
    let id = format!("nus-id-{:032x}", u128::from_be_bytes(bytes));
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    tmp.write_all(id.as_bytes())?;
    tmp.as_file().sync_all()?;
    match tmp.persist_noclobber(&file) {
        Ok(_) => {
            #[cfg(unix)]
            fs::File::open(dir)?.sync_all()?;
        }
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.error.into()),
    }
    read()
}

/// Setting up a shared folder is different from retrying this device's interrupted
/// publication. Files are written before the index and may arrive in either order.
const WAIT: &str =
    "Some profile files are still unavailable. Finish downloading the folder, then try again.";
const SEALED_OVERHEAD: usize = crate::MAGIC.len() + crate::NONCE_LEN + 16;

fn is_slot(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

// An online-only directory can appear empty before the provider enumerates it.
// Open regular cloud files normally so the provider can fetch them on demand.
fn offline_dir(meta: &fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x40000000;
        meta.st_flags() & SF_DATALESS != 0
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
        meta.file_attributes() & FILE_ATTRIBUTE_OFFLINE != 0
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

fn indexes(
    root: &Path,
    retry: Option<&str>,
    notes: Option<(&crate::notes::Store<'_>, &crate::VerifyNotes<'_>)>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut slots = BTreeMap::new();
    let mut archive = None;
    let mut unrelated = false;
    for entry in fs::read_dir(root)
        .context("Sync folder unavailable. Reconnect the drive or choose an existing folder.")?
    {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let kind = entry.file_type()?;
        if (name == ".git" && kind.is_dir()) || (name == ".DS_Store" && kind.is_file()) {
            continue;
        }
        if name.ends_with(".icloud") {
            anyhow::bail!(WAIT);
        }
        if !is_slot(&name) {
            if kind.is_dir() && notes.is_some_and(|(store, _)| store.namespace == entry.path()) {
                archive = notes;
            } else {
                unrelated = true;
            }
            continue;
        }
        ensure!(kind.is_dir(), WAIT);
        let dir = entry.path();
        let file = dir.join("manifest.enc");
        match file.symlink_metadata() {
            Ok(meta) => ensure!(meta.is_file(), WAIT),
            Err(e) if e.kind() == ErrorKind::NotFound && retry == Some(&name) => {
                // Only our own key AND device can resume a first upload. A
                // placeholder for a published index must never be overwritten.
                ensure!(
                    !offline_dir(&entry.metadata()?)
                        && !dir.join(".manifest.enc.icloud").try_exists()?,
                    WAIT
                );
                continue;
            }
            Err(e) => return Err(e).context(WAIT),
        }
        let bytes = fs::read(file).context(WAIT)?;
        ensure!(
            bytes.starts_with(crate::MAGIC) && bytes.len() > SEALED_OVERHEAD,
            WAIT
        );
        slots.insert(name.into_owned(), bytes);
    }
    if slots.is_empty() {
        ensure!(!offline_dir(&root.metadata()?), WAIT);
        ensure!(
            !unrelated,
            "Select an empty destination or the folder containing your NUS profile."
        );
        // A legacy Notes-only carrier has no profile slot. Its name alone
        // proves nothing. Require an enrolled caller and a full graph check.
        if let Some((store, verify)) = archive {
            verify(store).map_err(anyhow::Error::msg)?;
        }
    }
    Ok(slots)
}

/// Check before spending an invitation. No key or local enrollment is needed.
pub fn has_profile(root: &Path) -> Result<bool> {
    Ok(!indexes(root, None, None)?.is_empty())
}

pub(super) fn manifest(key: &[u8; KEY_LEN], name: &str, bytes: &[u8]) -> Option<Manifest> {
    let decoded: Manifest = serde_json::from_slice(&open(key, "manifest", bytes)?).ok()?;
    (device_dir(key, &decoded.device) == name).then_some(decoded)
}

fn matching(slots: &BTreeMap<String, Vec<u8>>, key: &[u8; KEY_LEN]) -> Result<Vec<Manifest>> {
    let found: Vec<_> = slots
        .iter()
        .filter_map(|(name, bytes)| manifest(key, name, bytes))
        .collect();
    ensure!(slots.is_empty() || !found.is_empty(), "Cannot open this profile. Check the destination and recovery words, or pair with its original device.");
    Ok(found)
}

/// Multiple generations may coexist during migration. At least one published
/// device must authenticate whenever a profile already exists.
pub fn inspect(root: &Path, key: &[u8; KEY_LEN]) -> Result<usize> {
    Ok(matching(&indexes(root, None, None)?, key)?.len())
}

pub(super) fn checked_manifests(
    root: &Path,
    key: &[u8; KEY_LEN],
    device: &str,
    verify: Option<&crate::VerifyNotes<'_>>,
) -> Result<Vec<Manifest>> {
    let own = device_dir(key, device);
    let store = crate::notes::Store::new(root, key);
    matching(
        &indexes(root, Some(&own), verify.map(|v| (&store, v)))?,
        key,
    )
}

/// A read-only review of one destination. Recompute and compare this value
/// before persisting a key or destination. Refresh a Git checkout first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub devices: usize,
    pub labels: Vec<String>,
    /// Only populated from an authenticated, current identity. Never persisted by review.
    pub profile_name: Option<String>,
    pub profile_emoji: Option<String>,
    pub unmatched: usize,
    pub included: usize,
    pub excluded: usize,
    pub fingerprint: [u8; 32],
}

pub fn preview(root: &Path, key: &[u8; KEY_LEN], personal: bool, session: bool) -> Result<Preview> {
    let slots = indexes(root, None, None)?;
    let manifests = matching(&slots, key)?;
    let mut stamp = blake3::Hasher::new();
    // Different category selections may yield the same count.
    stamp.update(&[u8::from(personal), u8::from(session)]);
    // Include every generation, even if a device was added under another key.
    // Fixed-width slot and digest pairs are independent of enumeration order.
    for (slot, bytes) in &slots {
        stamp.update(slot.as_bytes());
        stamp.update(blake3::hash(bytes).as_bytes());
    }
    let mut labels = Vec::new();
    let mut files: BTreeMap<&str, (&Entry, &str)> = BTreeMap::new();
    let mut retired: BTreeMap<&str, &Entry> = BTreeMap::new();
    for m in &manifests {
        labels.push(m.display_name().to_owned());
        for (path, entry) in &m.files {
            if files
                .get(path.as_str())
                .is_none_or(|(old, _)| newer(entry, old))
            {
                files.insert(path, (entry, &m.device));
            }
        }
        for (path, entry) in &m.removed {
            if merge::asset(path)
                && retired
                    .get(path.as_str())
                    .is_none_or(|old| newer(entry, old))
            {
                retired.insert(path, entry);
            }
        }
    }
    labels.sort();
    let mut profile_name = None;
    let mut profile_emoji = None;
    let mut included = 0;
    let mut excluded = 0;
    for (path, (entry, device)) in files {
        if retired.get(path).is_some_and(|mark| !newer(entry, mark)) {
            continue;
        }
        if !travels(path, session) || (!personal && merge::personal(path)) {
            excluded += 1;
            continue;
        }
        // Only inspect the selected payloads. The worker still authenticates
        // the contents and checks the digest before applying a single file.
        let file = root.join(device_dir(key, device)).join(enc_name(key, path));
        let meta = file.symlink_metadata().context(WAIT)?;
        ensure!(
            meta.is_file() && meta.len().checked_sub(SEALED_OVERHEAD as u64) == Some(entry.size),
            WAIT
        );
        if path == "me.json" && entry.size <= 64 * 1024 {
            // Display the same identity the first transfer would accept. A
            // delivery can still be incomplete even when file sizes agree.
            let bytes = open(key, path, &fs::read(&file).context(WAIT)?).context(WAIT)?;
            ensure!(crate::entry(&bytes, entry.written) == *entry, WAIT);
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                let label = |v: &serde_json::Value, limit| {
                    let text: String = v
                        .as_str()?
                        .trim()
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(limit)
                        .collect();
                    (!text.is_empty()).then_some(text)
                };
                profile_name = label(&value["name"], 48);
                profile_emoji = label(&value["face"]["Emoji"], 12);
            }
        }
        included += 1;
    }
    Ok(Preview {
        devices: manifests.len(),
        labels,
        profile_name,
        profile_emoji,
        unmatched: slots.len() - manifests.len(),
        included,
        excluded,
        fingerprint: *stamp.finalize().as_bytes(),
    })
}
