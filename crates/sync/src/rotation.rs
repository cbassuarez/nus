//! Rotation runs only after an ordinary exchange with the current key. The
//! authenticated, consent-filtered outgoing manifest is the snapshot. Never
//! rebuild it by enumerating the profile after retiring the previous copies.
use super::{
    device_dir, entry, merge, open, replace_file, seal, slot, travels, Carrier, Flush, Manifest,
    Report, KEY_LEN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

type Key = [u8; KEY_LEN];
type Root<'a> = (PathBuf, &'a dyn Carrier);

/// Old slot names and digests are sufficient for cleanup after restart. The
/// local receipt is sealed with the replacement key and never stores the old key.
#[derive(Serialize, Deserialize)]
struct Receipt {
    previous: BTreeMap<String, String>,
    known: BTreeSet<String>,
    staged: Manifest,
}

fn receipt(profile: &Path, key: &Key, device: &str, root: &Path) -> PathBuf {
    let stamp = slot(key, &format!("rotate:{device}:{root:?}"));
    profile.join("sync").join(format!("retire-{stamp}"))
}

fn read_verified(c: &dyn Carrier, key: &Key, m: &Manifest, rel: &str) -> Result<Vec<u8>> {
    let data = c
        .read(key, &m.device, rel)
        .with_context(|| format!("{rel} unavailable during rotation"))?;
    let expected = &m.files[rel];
    ensure!(
        entry(&data, expected.written) == *expected,
        "{rel} changed during rotation"
    );
    Ok(data)
}

fn verify(c: &dyn Carrier, key: &Key, m: &Manifest) -> Result<()> {
    ensure!(
        c.manifests(key).contains(m),
        "Rotated manifest did not verify"
    );
    for rel in m.files.keys() {
        read_verified(c, key, m, rel)?;
    }
    Ok(())
}

fn hex(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// An upload can change a blob before the peer replaces its manifest.
/// Include every ciphertext in the slot, even the currently unreferenced ones.
fn digest(dir: &Path) -> Result<String> {
    ensure!(dir.symlink_metadata()?.is_dir(), "Expected a device folder");
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Invalid device file"))?;
        ensure!(
            entry.file_type()?.is_file()
                && (name == "manifest.enc" || name.strip_suffix(".enc").is_some_and(hex)),
            "Unexpected file in device folder. Previous data was retained."
        );
        let mut h = blake3::Hasher::new();
        std::io::copy(&mut fs::File::open(entry.path())?, &mut h)?;
        files.insert(name, h.finalize());
    }
    let mut h = blake3::Hasher::new();
    for (name, hash) in files {
        h.update(name.as_bytes());
        h.update(hash.as_bytes());
    }
    Ok(h.finalize().to_hex().to_string())
}

fn snapshot(c: &dyn Carrier, key: &Key) -> Vec<Manifest> {
    let mut devices = c.manifests(key);
    devices.sort_by(|a, b| a.device.cmp(&b.device));
    devices
}

fn peers(c: &dyn Carrier, key: &Key, device: &str) -> Vec<Manifest> {
    let mut devices = snapshot(c, key);
    devices.retain(|m| m.device != device);
    devices
}

// Include the roster in the receipt. A new device can publish an
// independent slot between staging and key save without touching any
// existing peer, including while the original device is restarting.
fn slots(root: &Path) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for item in fs::read_dir(root)? {
        let item = item?;
        let name = item.file_name().to_string_lossy().into_owned();
        if hex(&name)
            && item.file_type()?.is_dir()
            && item.path().join("manifest.enc").try_exists()?
        {
            names.insert(name);
        }
    }
    Ok(names)
}

fn prepare(
    root: &Path,
    c: &dyn Carrier,
    old: &Key,
    new: &Key,
    device: &str,
    before: &[Manifest],
) -> Result<Receipt> {
    let mut known = slots(root)?;
    known.insert(device_dir(new, device));
    let devices = snapshot(c, old);
    let staged = devices
        .iter()
        .find(|m| m.device == device)
        .context("Initial sync did not publish this device")?
        .clone();
    ensure!(
        devices.iter().filter(|m| m.device != device).eq(before),
        "A peer published during preparation. Retry rotation."
    );
    let mut previous = BTreeMap::new();
    for m in &devices {
        let name = device_dir(old, &m.device);
        let dir = root.join(&name);
        let stamp = digest(&dir)?;
        ensure!(
            previous.insert(name, stamp).is_none(),
            "Duplicate device slot"
        );
        // Verify every prior published record, including a peer uploading a
        // replacement in place. A partial delivery cannot authorize removal.
        verify(c, old, m)?;
    }
    ensure!(
        !root.join(device_dir(new, device)).try_exists()?,
        "The new generation already exists"
    );
    Ok(Receipt {
        previous,
        known,
        staged,
    })
}

fn stage(c: &dyn Carrier, old: &Key, new: &Key, manifest: &Manifest) -> Result<()> {
    for rel in manifest.files.keys() {
        let bytes = read_verified(c, old, manifest, rel)?;
        c.write(new, &manifest.device, rel, &bytes)?;
    }
    c.write_manifest(new, manifest)?;
    c.after()?;
    verify(c, new, manifest)
}

/// When a peer has newer work, stop trying to retire its generation. A
/// later exchange with the new key may continue, leaving that work intact.
fn peer_changed(path: &Path) -> Result<()> {
    fs::remove_file(path)?;
    anyhow::bail!("A device published during rotation. Old profile retained for recovery.")
}

fn unchanged(root: &Path, record: &Receipt, missing_ok: bool, path: &Path) -> Result<()> {
    if !slots(root)?.is_subset(&record.known) {
        return peer_changed(path);
    }
    for (name, expected) in &record.previous {
        ensure!(hex(name), "Invalid rotation slot");
        let dir = root.join(name);
        if missing_ok && !dir.try_exists()? {
            continue;
        }
        if digest(&dir)? != *expected {
            return peer_changed(path);
        }
    }
    Ok(())
}

/// A failed post-commit push or interrupted cleanup retries with the active
/// key. Never remove a slot that a peer changed after the snapshot.
pub(super) fn resume(profile: &Path, device: &str, key: &Key, c: &dyn Carrier) -> Result<()> {
    if let Some(root) = c.rotation_root() {
        let path = receipt(profile, key, device, root);
        if path.try_exists()? {
            finish(root, c, &path, key, device)?;
        }
    }
    Ok(())
}

fn finish(root: &Path, c: &dyn Carrier, path: &Path, key: &Key, device: &str) -> Result<()> {
    let bytes = open(key, "rotation-receipt", &fs::read(path)?)
        .context("Could not open rotation receipt")?;
    let record: Receipt = serde_json::from_slice(&bytes)?;
    ensure!(
        record.staged.device == device,
        "Unexpected device in rotation receipt"
    );
    verify(c, key, &record.staged)?;
    unchanged(root, &record, true, path)?;
    for (name, expected) in &record.previous {
        let dir = root.join(name);
        // Detach before deleting. A late writer creates a fresh slot at its
        // usual path, which a retry must never confuse with the old copy.
        let detached = root.join(format!(".retiring-{}", slot(key, name)));
        if !detached.try_exists()? {
            if !dir.try_exists()? {
                continue;
            }
            fs::rename(&dir, &detached)?;
        }
        if digest(&detached)? != *expected {
            if !dir.try_exists()? {
                fs::rename(detached, dir)?;
            }
            return peer_changed(path);
        }
        fs::remove_dir_all(detached)?;
    }
    c.after()?;
    fs::remove_file(path)?;
    Ok(())
}

/// Called only for a failed preparation or a confirmed rejected save. Stage
/// paths were absent before this operation. Never remove a pre-existing slot.
fn rollback(
    roots: &[Root<'_>],
    records: &[Receipt],
    profile: &Path,
    new: &Key,
    report: &mut Report,
) {
    for ((root, c), record) in roots.iter().zip(records) {
        let result = (|| -> Result<()> {
            let device = &record.staged.device;
            let dir = root.join(device_dir(new, device));
            if dir.try_exists()? {
                ensure!(
                    c.manifests(new).iter().all(|m| m == &record.staged),
                    "New generation changed, kept for recovery"
                );
                fs::remove_dir_all(dir)?;
                c.after()?;
            }
            let path = receipt(profile, new, device, root);
            if path.try_exists()? {
                fs::remove_file(path)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            report
                .errors
                .push(format!("{}: rotation rollback: {e}", c.name()))
        }
    }
}

/// Which key the caller may rely on after a rotation. A failed readback
/// after atomic replacement leaves both generations and enrollments intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyState {
    Original,
    Replacement,
    Unconfirmed,
}

/// Like rotate_with_save, with an explicit unconfirmed state for companion
/// stores (for example, personal Notes) which must follow the same decision.
pub fn rotate_checked(
    profile: &Path,
    device: &str,
    old: &Key,
    new: &Key,
    session: bool,
    roots: &[Root<'_>],
    save: impl FnOnce() -> Result<(), String>,
) -> (Report, KeyState) {
    let mut rep = Report::default();
    let mut records = Vec::new();
    let mut attempted = 0;
    let mut state = KeyState::Original;
    let result = (|| -> Result<()> {
        ensure!(
            !roots.is_empty() && old != new,
            "Rotation needs a destination and a new key"
        );
        let mut unique = BTreeSet::new();
        let mut originals = Vec::new();
        let personal = merge::personal_enabled(profile)?;
        for (root, c) in roots {
            ensure!(
                unique.insert(root) && c.rotation_root().is_none_or(|r| r == root),
                "Invalid or repeated rotation destination"
            );
            c.before()?;
            c.check_key(old)?;
            ensure!(
                c.manifests(new).is_empty(),
                "Choose an unused replacement key"
            );
            // Check the prior manifest before exchange can trim opted-out
            // records from this device's own publication.
            for m in c.manifests(old) {
                for rel in m.files.keys() {
                    ensure!(
                        travels(rel, session) && (personal || !merge::personal(rel)),
                        "Previous copies contain data this device does not sync. Rotate from an enrolled device with the same sharing choices."
                    );
                }
            }
            originals.push(peers(*c, old, device));
        }
        let carriers: Vec<_> = roots.iter().map(|(_, c)| *c).collect();
        rep = super::exchange(profile, device, old, session, &carriers);
        if !rep.errors.is_empty() {
            return Ok(());
        }
        for ((root, c), peers) in roots.iter().zip(&originals) {
            records.push(prepare(root, *c, old, new, device, peers)?);
        }
        fs::create_dir_all(profile.join("sync"))?;
        for ((root, c), record) in roots.iter().zip(&records) {
            attempted += 1;
            stage(*c, old, new, &record.staged)?;
            let data = seal(new, "rotation-receipt", &serde_json::to_vec(record)?);
            replace_file(
                &receipt(profile, new, device, root),
                &data,
                None,
                Flush::Durable,
            )?;
        }
        for ((root, c), record) in roots.iter().zip(&records) {
            c.before()?;
            verify(*c, new, &record.staged)?;
            unchanged(root, record, false, &receipt(profile, new, device, root))?;
        }
        // A vault write can report a failed readback after the replacement
        // already landed. Roll back only when the old value is still known.
        let key_file = profile.join("sync/key");
        let existed = key_file.try_exists()?;
        if let Err(reason) = save() {
            let uncertain = match nus_vault::read_at(profile, &key_file) {
                Ok(bytes) => {
                    std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(|v| super::decode_key(v.trim()))
                        != Some(*old)
                }
                Err(e) => existed || e.kind() != std::io::ErrorKind::NotFound,
            };
            if uncertain {
                state = KeyState::Unconfirmed;
            }
            anyhow::bail!("{reason}");
        }
        state = KeyState::Replacement;
        rep.pushed = records[0].staged.files.keys().cloned().collect();
        for ((root, c), record) in roots.iter().zip(&records) {
            c.before()?;
            verify(*c, new, &record.staged)?;
            unchanged(root, record, false, &receipt(profile, new, device, root))?;
        }
        for (root, c) in roots {
            finish(root, *c, &receipt(profile, new, device, root), new, device)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        rep.errors.push(e.to_string());
        if state == KeyState::Unconfirmed {
            rep.errors
                .push("Key persistence could not be confirmed. Both generations retained.".into());
        } else if state == KeyState::Original {
            rollback(roots, &records[..attempted], profile, new, &mut rep);
        }
    }
    (rep, state)
}
