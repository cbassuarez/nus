//! File-specific policies on top of the v1 encrypted manifest.
use super::{entry, newer, travels, Entry, Manifest, Publication, Remote, Report, KEY_LEN};
use anyhow::{ensure, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

pub(super) fn personal_enabled(profile: &Path) -> io::Result<bool> {
    // Missing settings/field is the pre-consent format. A damaged settings
    // file must not silently enable transfers.
    let file = profile.join("settings.json");
    match file.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e),
        Ok(meta) if !meta.is_file() => return Err(io::Error::other("Expected a settings file")),
        Ok(_) => {}
    }
    let value: Value = serde_json::from_slice(&fs::read(file)?)?;
    if !value.is_object()
        || value
            .get("behavior")
            .is_some_and(|v| !v.is_null() && !v.is_object())
    {
        return Err(io::Error::other("Invalid local settings"));
    }
    match value.pointer("/behavior/sync_personal") {
        Some(Value::Bool(allowed)) => Ok(*allowed),
        None => Ok(true),
        _ => Err(io::Error::other("Invalid personal sync preference")),
    }
}

pub(super) fn personal(rel: &str) -> bool {
    matches!(
        rel,
        "memory.md" | "sites.json" | "rules.luau" | "ports.json" | "blocklist.txt"
    ) || super::note_path(rel)
        || super::library_path(rel)
}

pub(super) fn asset(rel: &str) -> bool {
    matches!(
        rel.split_once('/'),
        Some(("themes" | "surfaces" | "layouts", _))
    ) && travels(rel, false)
}

pub(super) struct Retired<'a> {
    profile: &'a Path,
    key: &'a [u8; KEY_LEN],
    // The mark describes the exact revision removed, not when it went
    // missing on the local clock. A subsequent edit advances that revision.
    marks: BTreeMap<String, (Entry, String)>,
}

impl<'a> Retired<'a> {
    pub(super) fn new(profile: &'a Path, key: &'a [u8; KEY_LEN]) -> Self {
        Self {
            profile,
            key,
            marks: BTreeMap::new(),
        }
    }
    pub(super) fn observe(&mut self, manifest: &Manifest) {
        for (rel, e) in &manifest.removed {
            if asset(rel) && self.marks.get(rel).is_none_or(|(old, _)| newer(e, old)) {
                self.marks
                    .insert(rel.clone(), (e.clone(), manifest.device.clone()));
            }
        }
    }

    pub(super) fn include_prior_paths(
        &self,
        targets: &[Publication<'_>],
        paths: &mut BTreeMap<String, Option<Remote>>,
    ) {
        for rel in self.marks.keys().chain(
            targets
                .iter()
                .flat_map(|t| t.manifest.files.keys().filter(|rel| asset(rel))),
        ) {
            if !paths.contains_key(rel) {
                paths.insert(rel.clone(), None);
            }
        }
    }
}

fn previous<'a>(targets: &'a [Publication<'_>], rel: &str) -> Option<&'a Entry> {
    targets
        .iter()
        .filter_map(|t| t.manifest.files.get(rel))
        .max_by_key(|e| (e.written, &e.hash))
}

fn prior_bytes(
    targets: &[Publication<'_>],
    key: &[u8; KEY_LEN],
    rel: &str,
    old: &Entry,
) -> Result<Vec<u8>> {
    targets
        .iter()
        .filter(|t| t.manifest.files.get(rel) == Some(old))
        .filter_map(|t| t.carrier.read(key, &t.manifest.device, rel))
        .find(|bytes| entry(bytes, old.written) == *old)
        .ok_or_else(|| anyhow::anyhow!("previous revision unavailable, retry after delivery"))
}

impl Retired<'_> {
    /// A missing parent (disconnected volume, folder being moved) or failed
    /// enumeration is never evidence of an intentional deletion. Check
    /// before the exchange creates any destination directories.
    pub(super) fn unavailable(
        &self,
        targets: &[Publication<'_>],
        report: &mut Report,
    ) -> BTreeSet<&'static str> {
        let mut blocked = BTreeSet::new();
        for dir in ["themes", "surfaces", "layouts"] {
            let prefix = format!("{dir}/");
            if !targets
                .iter()
                .any(|t| t.manifest.files.keys().any(|rel| rel.starts_with(&prefix)))
            {
                continue;
            }
            let path = self.profile.join(dir);
            if !path.symlink_metadata().is_ok_and(|m| m.is_dir())
                || !fs::read_dir(&path).is_ok_and(|mut entries| entries.all(|e| e.is_ok()))
            {
                blocked.insert(dir);
                report.errors.push(format!(
                    "{dir}: folder unavailable, preserving prior revisions"
                ));
            }
        }
        blocked
    }

    /// Return true when the asset is retired and no blob should transfer.
    pub(super) fn reconcile(
        &self,
        rel: &str,
        local: Option<&mut Entry>,
        remote: &mut Option<Remote>,
        targets: &mut [Publication<'_>],
        report: &mut Report,
    ) -> Result<bool> {
        let device = &targets[0].manifest.device;
        let prior = previous(targets, rel);
        let mut mark = self.marks.get(rel).map(|(e, d)| (e, d));
        if let (None, Some(old)) = (&local, prior) {
            if mark.is_none_or(|(e, _)| newer(old, e)) {
                // Keep a recoverable copy even when this was the only device.
                let data = prior_bytes(targets, self.key, rel, old)?;
                save_copy(self.profile, rel, device, &data)?;
                ensure!(
                    !self.profile.join(rel).try_exists()?,
                    "recreated during sync, retry"
                );
                mark = Some((old, device));
            }
        }
        let Some((removed, source)) = mark else {
            return Ok(false);
        };
        if remote.as_ref().is_some_and(|r| !newer(&r.entry, removed)) {
            *remote = None;
        }
        if let Some(mine) = local {
            // A local create/restore, or an independent edit on an offline
            // device, must survive even when its wall clock runs behind.
            if prior.is_none_or(|old| old.hash != mine.hash) || newer(mine, removed) {
                mine.written = mine.written.max(removed.written.saturating_add(1));
                return Ok(false);
            }
            if remote.is_some() {
                return Ok(false);
            }
            // Move the file into its recoverable .lost slot in one operation.
            // Never remove the live file following a separate copy operation.
            let path = self.profile.join(rel);
            let backup = super::conflict_path(self.profile, rel, device)?;
            ensure!(
                super::snapshot(self.profile, rel)?.0.hash == mine.hash,
                "edited during sync, retry"
            );
            fs::rename(path, backup)?;
            report.kept.push(rel.to_string());
            report.pulled.push((rel.to_string(), source.clone()));
        }
        if remote.is_some() {
            return Ok(false);
        }
        let removed = removed.clone();
        let mut published = false;
        for t in targets {
            if t.manifest.files.remove(rel).is_some()
                || t.manifest.removed.get(rel) != Some(&removed)
            {
                t.manifest.removed.insert(rel.to_string(), removed.clone());
                t.changed = true;
                published = true;
            }
        }
        if published {
            report.pushed.push(rel.to_owned());
        }
        Ok(true)
    }
}

fn save_copy(profile: &Path, rel: &str, device: &str, data: &[u8]) -> Result<()> {
    let backup = super::conflict_path(profile, rel, device)?;
    super::replace_file(&backup, data, None, super::Flush::Fresh)?;
    Ok(())
}

// A carrier may publish a new settings blob before its corresponding manifest.
// Keep one previous revision locally so an interrupted publication can still
// supply the three-way merge base. Never trust it without the matching digest.
const CHECKPOINT: &str = "sync/previous-settings";

fn cached(profile: &Path, key: &[u8; KEY_LEN], old: &Entry) -> Option<Vec<u8>> {
    let sealed = fs::read(profile.join(CHECKPOINT)).ok()?;
    let bytes = super::open(key, CHECKPOINT, &sealed)?;
    (entry(&bytes, old.written) == *old).then_some(bytes)
}

pub(super) fn checkpoint(
    profile: &Path,
    targets: &[Publication<'_>],
    key: &[u8; KEY_LEN],
    outgoing: &Entry,
) -> io::Result<()> {
    let Some(old) = previous(targets, "settings.json") else {
        return Ok(());
    };
    if old.hash == outgoing.hash || cached(profile, key, old).is_some() {
        return Ok(());
    }
    // A legacy interrupted upload can leave no prior bytes. Do not prevent a
    // complete, independent local rewrite that needs no merge base.
    if let Ok(base) = prior_bytes(targets, key, "settings.json", old) {
        fs::create_dir_all(profile.join("sync"))?;
        let sealed = super::seal(key, CHECKPOINT, &base);
        super::replace_file(
            &profile.join(CHECKPOINT),
            &sealed,
            None,
            super::Flush::Durable,
        )?;
    }
    Ok(())
}

/// For two edits based on this device's previous successful publication,
/// consult that exact verified revision only when both sides changed.
pub(super) fn settings_base(
    profile: &Path,
    targets: &[Publication<'_>],
    key: &[u8; KEY_LEN],
    mine: &Entry,
    remote: &Entry,
) -> Result<Option<Vec<u8>>> {
    const REL: &str = "settings.json";
    let Some(old) = previous(targets, REL) else {
        return Ok(None);
    };
    if mine.hash == remote.hash
        || old.hash == mine.hash
        || old.hash == remote.hash
        || !newer(remote, old)
    {
        return Ok(None);
    }
    let bytes = match cached(profile, key, old) {
        Some(bytes) => bytes,
        None => prior_bytes(targets, key, REL, old)?,
    };
    Ok(Some(super::settings_for(bytes, None)?))
}

/// Missing values (a key removed) and JSON null (an explicit value) differ.
/// Collections with positional meaning are indivisible.
fn fields(
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    prefer_remote: bool,
    conflict: &mut bool,
) -> Option<Value> {
    if ours == theirs || theirs == base {
        return ours.cloned();
    }
    if ours == base {
        return theirs.cloned();
    }
    if let (Some(a), Some(b)) = (
        ours.and_then(Value::as_object),
        theirs.and_then(Value::as_object),
    ) {
        if base.is_none_or(Value::is_object) {
            let base = base.and_then(Value::as_object);
            let keys = a.keys().chain(b.keys()).collect::<BTreeSet<_>>();
            let merged = keys
                .into_iter()
                .filter_map(|k| {
                    let value = fields(
                        base.and_then(|v| v.get(k)),
                        a.get(k),
                        b.get(k),
                        prefer_remote,
                        conflict,
                    )?;
                    Some((k.to_owned(), value))
                })
                .collect();
            return Some(Value::Object(merged));
        }
    }
    *conflict = true;
    if prefer_remote {
        theirs.cloned()
    } else {
        ours.cloned()
    }
}

pub(super) fn settings(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    prefer_remote: bool,
) -> Result<(Vec<u8>, bool)> {
    let base: Value = serde_json::from_slice(base)?;
    let ours: Value = serde_json::from_slice(ours)?;
    let theirs: Value = serde_json::from_slice(theirs)?;
    let mut conflict = false;
    let value = fields(
        Some(&base),
        Some(&ours),
        Some(&theirs),
        prefer_remote,
        &mut conflict,
    );
    Ok((serde_json::to_vec_pretty(&value)?, conflict))
}

pub(super) fn keep_remote(profile: &Path, device: &str, bytes: &[u8]) -> Result<()> {
    save_copy(profile, "settings.json", device, bytes)
}

/// Grant a single explicit join permission to prefer the incoming identity
/// and shared settings over the fresh setup wizard's more recent defaults.
/// The marker remains local and is authenticated against the chosen key.
pub fn prefer_incoming(profile: &Path, key: &[u8; KEY_LEN]) -> io::Result<()> {
    fs::create_dir_all(profile.join("sync"))?;
    Join {
        profile,
        key,
        pending: JOIN_FILES.iter().map(|s| s.to_string()).collect(),
    }
    .save()
}

/// Changing or abandoning a pending destination must clear its join policy.
pub fn cancel_preference(profile: &Path) -> io::Result<()> {
    match fs::remove_file(profile.join(JOIN_FILE)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        result => result?,
    }
    #[cfg(unix)]
    fs::File::open(profile.join("sync"))?.sync_all()?;
    Ok(())
}

const JOIN_FILE: &str = "sync/pending-join";
const JOIN_FILES: [&str; 3] = ["settings.json", "me.json", "avatar.png"];

pub(super) struct Join<'a> {
    profile: &'a Path,
    key: &'a [u8; KEY_LEN],
    pending: BTreeSet<String>,
}

impl<'a> Join<'a> {
    pub(super) fn load(profile: &'a Path, key: &'a [u8; KEY_LEN]) -> io::Result<Self> {
        let pending = match fs::read(profile.join(JOIN_FILE)) {
            Ok(bytes) => {
                let plain = super::open(key, JOIN_FILE, &bytes).ok_or_else(|| {
                    io::Error::other("Cannot verify the pending join. Disconnect and join again.")
                })?;
                let files: BTreeSet<String> = serde_json::from_slice(&plain)?;
                if files.is_empty() || files.iter().any(|s| !JOIN_FILES.contains(&s.as_str())) {
                    return Err(io::Error::other(
                        "Invalid join state. Disconnect and join again.",
                    ));
                }
                files
            }
            Err(e) if e.kind() == ErrorKind::NotFound => BTreeSet::new(),
            Err(e) => return Err(e),
        };
        Ok(Self {
            profile,
            key,
            pending,
        })
    }

    fn save(&self) -> io::Result<()> {
        if self.pending.is_empty() {
            return cancel_preference(self.profile);
        }
        let bytes = super::seal(self.key, JOIN_FILE, &serde_json::to_vec(&self.pending)?);
        super::replace_file(
            &self.profile.join(JOIN_FILE),
            &bytes,
            None,
            super::Flush::Durable,
        )
    }

    pub(super) fn active(&self) -> bool {
        !self.pending.is_empty()
    }
    pub(super) fn prefers(&self, rel: &str) -> bool {
        self.pending.contains(rel)
    }

    /// Only a field actually present on a verified remote can override local
    /// setup. Never carry a missing avatar's preference into a future edit.
    pub(super) fn select(&mut self, remote: &BTreeMap<String, Option<Remote>>) -> io::Result<()> {
        let was = self.pending.len();
        self.pending.retain(|s| remote.contains_key(s));
        if self.pending.len() != was {
            self.save()?;
        }
        Ok(())
    }

    /// Retire each successful field independently. A delayed avatar must
    /// never cause a subsequent retry to overwrite a later settings edit.
    pub(super) fn applied(&mut self, rel: &str) -> io::Result<()> {
        if self.pending.remove(rel) {
            self.save()?;
        }
        Ok(())
    }
}

/// Keep portable model choices, effort, typography etc. Separate them from
/// executable paths and image access settings at the individual field level.
/// Apply on both outbound and inbound settings (including older profiles).
pub(super) fn local_paths_and_permissions(
    settings: &mut Value,
    local: Option<&Value>,
) -> io::Result<()> {
    let old = local.and_then(|v| v.get("behavior"));
    if settings.get("behavior").is_none_or(Value::is_null) {
        if let Some(old) = old {
            for section in ["assistants", "viewers"] {
                if let Some(v) = old.get(section) {
                    settings["behavior"][section] = v.clone();
                }
            }
        }
        return Ok(());
    }
    let behavior = &mut settings["behavior"];
    for (section, fields) in [
        ("viewers", &["local_images", "remote_images"][..]),
        ("assistants", &["executable"][..]),
    ] {
        let previous = old.and_then(|v| v.get(section));
        let Some(next) = behavior.get_mut(section) else {
            // Older application versions may have no corresponding section.
            if let Some(value) = previous {
                behavior[section] = value.clone();
            }
            continue;
        };
        let copy_local = |next: &mut Value, prior: Option<&Value>| -> io::Result<()> {
            let obj = next
                .as_object_mut()
                .ok_or_else(|| io::Error::other("Invalid synchronized preferences"))?;
            for &name in fields {
                if let Some(value) = prior.and_then(|v| v.get(name)) {
                    obj.insert(name.to_owned(), value.clone());
                } else {
                    obj.remove(name);
                }
            }
            Ok(())
        };
        if section == "assistants" {
            let prior = previous.and_then(|v| v.get("providers"));
            if let Some(providers) = next.get_mut("providers") {
                let providers = providers
                    .as_array_mut()
                    .ok_or_else(|| io::Error::other("Invalid assistant settings"))?;
                for (i, provider) in providers.iter_mut().enumerate() {
                    copy_local(provider, prior.and_then(|v| v.get(i)))?;
                }
            } else if let Some(list) = prior {
                let section = next
                    .as_object_mut()
                    .ok_or_else(|| io::Error::other("Invalid assistant settings"))?;
                section.insert("providers".into(), list.clone());
            }
        } else {
            copy_local(next, previous)?;
        }
    }
    Ok(())
}
