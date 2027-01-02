//! Only catalog tips and their authenticated ancestors can leave the device.
//! No path from the carrier is used as a filename in the local profile.
use super::*;
use nus_sync::{notes::Store, Carrier, Report, KEY_LEN};
use std::{collections::HashSet, path::PathBuf};

type Key = [u8; KEY_LEN];
type Root<'a> = (PathBuf, &'a dyn Carrier);
type Snapshot = Vec<(String, Vec<u8>)>;
// Keep the catalog discoverable by older builds. They reject this
// version before attempting a whole-document read or key rotation.
const CATALOG_VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    version: u32,
    replica: String,
    // During a rotation either durable key must still see this decision.
    keys: Hashes,
}

fn durable(profile: &Path, path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value).msg()?;
    nus_vault::write_at(profile, path, &bytes).msg()?;
    if nus_vault::read_at(profile, path).msg()? != bytes {
        return Err("Notes state readback failed".into());
    }
    #[cfg(unix)]
    std::fs::File::open(path.parent().unwrap())
        .and_then(|d| d.sync_all())
        .msg()?;
    Ok(())
}

impl Enrollment {
    fn load(profile: &Path) -> Result<Option<Self>> {
        match nus_vault::read_at(profile, &profile.join("sync/notes-v1.json")) {
            Ok(bytes) => {
                let e: Self = serde_json::from_slice(&bytes).msg()?;
                if e.version != 1
                    || !model::valid_id(&e.replica)
                    || e.keys.len() > 2
                    || e.keys.iter().any(|h| !valid_hash(h))
                {
                    return Err("Invalid local Notes sync preference".into());
                }
                Ok(Some(e))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, profile: &Path) -> Result<()> {
        durable(profile, &profile.join("sync/notes-v1.json"), self)
    }

    fn active(profile: &Path, key: &Key) -> Result<Option<Self>> {
        Ok(Self::load(profile)?.filter(|e| e.keys.contains(&sha256(key))))
    }
}

pub fn enabled(profile: &Path, key: &Key) -> bool {
    Enrollment::active(profile, key).is_ok_and(|e| e.is_some())
}

pub fn set_enabled(profile: &Path, key: &Key, on: bool) -> Result<()> {
    WriteCap::grant().msg()?;
    let mut e = Enrollment::load(profile)?.unwrap_or(Enrollment {
        version: 1,
        replica: model::new_id().msg()?,
        keys: Hashes::new(),
    });
    e.keys.clear();
    if on {
        e.keys.insert(sha256(key));
    }
    e.save(profile)
}

fn snapshot(stores: &[Store<'_>]) -> Result<Vec<Snapshot>> {
    stores.iter().map(|s| s.catalogs().msg()).collect()
}

fn combine(snapshots: &[Snapshot]) -> Result<Catalog> {
    let mut union = Catalog {
        version: CATALOG_VERSION,
        ..Default::default()
    };
    for (_, bytes) in snapshots.iter().flatten() {
        let cat: Catalog = serde_json::from_slice(bytes).msg()?;
        cat.check()?;
        union.homes.extend(cat.homes);
        for (id, refs) in cat.notes {
            union.notes.entry(id).or_default().include(&refs);
        }
    }
    Ok(union)
}

fn fetch(stores: &[Store<'_>], id: &str, hash: &str) -> Result<Option<Vec<u8>>> {
    for store in stores {
        if let Some(raw) = store.read_with_peers(id, hash, stores).msg()? {
            return Ok(Some(raw));
        }
    }
    Ok(None)
}

// Only canonical filenames are considered. Read errors abort publication
// instead of silently deleting a previously advertised history.
fn ids(home: &Home) -> Result<Hashes> {
    let mut ids = Hashes::new();
    for entry in std::fs::read_dir(&home.root).msg()? {
        let entry = entry.msg()?;
        if let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".md"))
            .filter(|id| model::valid_id(id))
        {
            if !entry.file_type().msg()?.is_file() {
                return Err("Unexpected personal note path".into());
            }
            ids.insert(id.to_owned());
        }
    }
    Ok(ids)
}

fn stage(home: &Home, id: &str, hash: &str, raw: &[u8]) -> Result<()> {
    let _lock = home.lock().msg()?;
    home.archive_version(id, hash, raw).msg()
}

// Consult only committed objects. A missing local dictionary can be
// restored from an authenticated peer. Corruption is never overwritten.
fn cached(
    home: &Home,
    stores: &[Store<'_>],
    id: &str,
    hash: &str,
    legacy: &mut Hashes,
) -> Result<Option<Vec<u8>>> {
    use nus_sync::notes::packing;
    let Some(record) = home.packed_record(id, hash).msg()? else {
        return Ok(None);
    };
    if packing::legacy(&record) {
        legacy.insert(hash.to_owned());
    }
    if let Some(base) = packing::basis(&record).msg()? {
        if !home
            .root
            .join(".state/committed-v1")
            .join(id)
            .join(&base)
            .try_exists()
            .msg()?
        {
            let raw = fetch(stores, id, &base)?
                .ok_or("Missing saved Notes base. Sync another device and retry.")?;
            validate(id, &base, &raw)?;
            home.recover_basis(id, &base, &raw).msg()?;
        }
    }
    home.unpack(id, hash, &record).map(Some).msg()
}

// Primary parents have a strictly smaller revision number. Each destination
// can therefore pack against its own verified base without a delta chain.
fn ordered(graph: &Graph) -> Vec<(&String, &Edge)> {
    let mut nodes: Vec<_> = graph.nodes.iter().collect();
    nodes.sort_unstable_by_key(|(_, edge)| edge.version.revision);
    nodes
}

struct Plan {
    id: String,
    expected: Option<String>,
    next: String,
}

// Prefer the visible head on this device. If it has been superseded, use
// one of its descendants. A blank receiver picks a stable live tip and
// retains *all* alternatives. Time and revision number cannot resolve a fork.
fn plan(graph: &Graph, id: String, current: Option<String>) -> Plan {
    let next = graph
        .refs
        .tips
        .iter()
        .min_by_key(|h| {
            if current.as_ref() == Some(*h) {
                return (0, false);
            }
            let descendant = current
                .as_ref()
                .is_none_or(|c| graph.reachable([(*h).clone()]).contains(c));
            (
                if descendant { 1 } else { 2 },
                graph.nodes[*h].version.deleted,
            )
        })
        .unwrap()
        .clone();
    Plan {
        id,
        expected: current,
        next,
    }
}

// A sealed reachability receipt is only an optimization for unchanged,
// complete single-tip histories on previously verified carriers. On any
// changed head, fork, boundary, missing slot or rotation, revalidate the
// graph. The receipt is disposable and can never authorize an install.
#[derive(Serialize, Deserialize)]
struct Receipt {
    tip: String,
    members: Hashes,
}

fn receipt_path(home: &Home, id: &str) -> PathBuf {
    home.root
        .join(".state/committed-v1")
        .join(id)
        .join("verified.json")
}

fn quiet(home: &Home, stores: &[Store<'_>], id: &str, hash: &str, remote: &Refs) -> bool {
    let Ok(bytes) = home.read_file(&receipt_path(home, id)) else {
        return false;
    };
    let Ok(receipt) = serde_json::from_slice::<Receipt>(&bytes) else {
        return false;
    };
    if receipt.tip != hash
        || !receipt.members.contains(hash)
        || !remote.tips.is_subset(&receipt.members)
    {
        return false;
    }
    let dir = home.root.join(".state/committed-v1").join(id);
    receipt.members.iter().all(|h| {
        valid_hash(h)
            && dir.join(h).symlink_metadata().is_ok_and(|m| m.is_file())
            && stores.iter().all(|s| s.has(id, h).unwrap_or(false))
    })
}

// Archive and verify one note at a time. No home lock crosses a carrier
// read, write, Git operation or wait for a UI action.
fn prepare(
    home: &Home,
    stores: &[Store<'_>],
    previous: &Local,
    incoming: Catalog,
    verified: bool,
    report: &mut Report,
) -> Result<(Local, Vec<Plan>)> {
    let mut local = Local {
        catalog: Catalog {
            version: CATALOG_VERSION,
            homes: previous.catalog.homes.clone(),
            notes: Default::default(),
        },
        pending: Default::default(),
        foreign: previous.foreign.clone(),
    };
    local.catalog.homes.extend(incoming.homes);
    let mut all = ids(home)?;
    all.extend(previous.catalog.notes.keys().cloned());
    all.extend(incoming.notes.keys().cloned());
    let mut plans = Vec::new();
    for id in all {
        let mut legacy = Hashes::new();
        let raw = head(home, &id)?;
        let current = raw.as_deref().map(sha256);
        let prior = previous.catalog.notes.get(&id);
        let mut refs = prior.cloned().unwrap_or_default();
        if let (Some(hash), Some(bytes)) = (&current, &raw) {
            validate(&id, hash, bytes)?;
            if verified
                && refs.boundaries.is_empty()
                && refs.tips.len() == 1
                && refs.tips.contains(hash)
                && incoming
                    .notes
                    .get(&id)
                    .is_some_and(|remote| quiet(home, stores, &id, hash, remote))
            {
                local.catalog.notes.insert(id.clone(), refs);
                plans.push(Plan {
                    id,
                    expected: current.clone(),
                    next: hash.clone(),
                });
                continue;
            }
            refs.tips.insert(hash.clone());
            if !home
                .root
                .join(".state/committed-v1")
                .join(&id)
                .join(hash)
                .try_exists()
                .msg()?
            {
                stage(home, &id, hash, bytes)?;
            }
            // Establish an honest starting boundary for pre-upgrade notes.
            // Never grant this exception to a remote graph or later saves.
            if prior.is_none() {
                refs = Graph::walk(&id, &refs, true, |h| {
                    if let Some(bytes) = cached(home, stores, &id, h, &mut legacy)? {
                        return Ok(Some(bytes));
                    }
                    let found = match archived(home, &id, h)? {
                        Some(bytes) => Some(bytes),
                        None => fetch(stores, &id, h)?,
                    };
                    if let Some(bytes) = &found {
                        if !home
                            .root
                            .join(".state/committed-v1")
                            .join(&id)
                            .join(h)
                            .try_exists()
                            .msg()?
                        {
                            validate(&id, h, bytes)?;
                            stage(home, &id, h, bytes)?;
                        }
                    }
                    Ok(found)
                })?
                .refs;
            }
        }
        let ours = refs.tips.clone();
        if let Some(remote) = incoming.notes.get(&id) {
            refs.include(remote);
        }
        let graph = Graph::walk(&id, &refs, false, |hash| {
            if let Some(bytes) = cached(home, stores, &id, hash, &mut legacy)? {
                return Ok(Some(bytes));
            }
            // A carrier may reference any hash. A locally discarded draft
            // cannot be promoted by a peer guessing its hash. Use only
            // verified local chain checkpoints or actual carrier objects.
            fetch(stores, &id, hash)
        })?;
        let our_nodes = graph.reachable(ours);
        let local_hints: BTreeSet<_> = our_nodes
            .iter()
            .flat_map(|h| graph.nodes[h].hints.iter().cloned())
            .collect();
        let mut sent = false;
        for (hash, node) in ordered(&graph) {
            if !our_nodes.contains(hash) {
                local.foreign.extend(
                    node.hints
                        .difference(&local_hints)
                        .map(|(id, _)| id.clone()),
                );
            }
            let cached = home.root.join(".state/committed-v1").join(&id).join(hash);
            let bytes = if cached.try_exists().msg()? {
                let raw = home.archived(&id, hash).msg()?;
                if legacy.contains(hash) {
                    stage(home, &id, hash, &raw)?;
                }
                raw
            } else {
                let raw =
                    fetch(stores, &id, hash)?.ok_or("Saved version disappeared during sync")?;
                validate(&id, hash, &raw)?;
                home.stage_fetched(&id, hash, &raw).msg()?;
                raw
            };
            for s in stores {
                sent |= s
                    .write_version(
                        &id,
                        hash,
                        &bytes,
                        node.version.revision,
                        node.parents.first().map(String::as_str),
                    )
                    .msg()?;
            }
        }
        // A retry can find every record already on disk after a failed
        // directory flush. Finish even in that case, before any receipt,
        // catalog, local branch reference or visible head can advance.
        home.finish_fetched(&id).msg()?;
        if graph.refs.tips.len() == 1 && graph.refs.boundaries.is_empty() {
            let receipt = Receipt {
                tip: graph.refs.tips.first().unwrap().clone(),
                members: graph.nodes.keys().cloned().collect(),
            };
            let _ = durable(profile(home)?, &receipt_path(home, &id), &receipt);
        }
        if sent {
            report.pushed.push(format!("notes/{id}.md"));
        }
        if current
            .as_ref()
            .is_some_and(|c| !graph.refs.tips.contains(c))
        {
            local.pending.insert(id.clone());
        }
        plans.push(plan(&graph, id.clone(), current));
        local.catalog.notes.insert(id, graph.refs);
    }
    local.catalog.check()?;
    Ok((local, plans))
}

fn exchange(
    profile: &Path,
    key: &Key,
    roots: &[Root<'_>],
    busy: &HashSet<String>,
    report: &mut Report,
    install: bool,
) -> Result<()> {
    let Some(active) = Enrollment::active(profile, key)? else {
        return Ok(());
    };
    if roots.is_empty() {
        return Ok(());
    }
    let cap = WriteCap::grant().msg()?;
    let home = Home::personal(profile, Some(&cap)).msg()?;
    let stores: Vec<_> = roots.iter().map(|(p, _)| Store::new(p, key)).collect();
    let snapshots = snapshot(&stores)?;
    let incoming = combine(&snapshots)?;
    let previous = Local::load(&home)?;
    let prior = serde_json::to_vec(&previous.catalog).msg()?;
    let verified = install
        && previous.catalog.version == CATALOG_VERSION
        && snapshots.iter().all(|rows| {
            rows.iter()
                .any(|(id, b)| id == &active.replica && *b == prior)
        });
    let (state, plans) = prepare(&home, &stores, &previous, incoming, verified, report)?;
    if !state.catalog.notes.is_empty() {
        if snapshot(&stores)? != snapshots {
            return Err("Another device published while receiving. Retry sync.".into());
        }
        let catalog = serde_json::to_vec(&state.catalog).msg()?;
        for s in &stores {
            s.write_catalog(&active.replica, &catalog).msg()?;
        }
        for (_, carrier) in roots {
            carrier.after().msg()?;
        }
    }
    if state != previous {
        let _guard = home.lock().msg()?;
        let saved = durable(profile, &home.root.join(".state/history-v1.json"), &state);
        if let Ok(mut cache) = LOOKUPS.lock() {
            *cache = None;
        }
        saved?;
    } else if !state.catalog.notes.is_empty() {
        // The preceding exchange could have stopped after its rename.
        #[cfg(unix)]
        std::fs::File::open(home.root.join(".state"))
            .and_then(|d| d.sync_all())
            .msg()?;
    }
    if !install {
        return Ok(());
    }
    for Plan { id, expected, next } in plans {
        let changed = expected.as_ref() != Some(&next);
        if changed && busy.contains(&id) {
            report.errors.push(
                "Finish saving the open note, then sync again. Both versions are retained.".into(),
            );
            continue;
        }
        let raw = home.archived(&id, &next).msg()?;
        match home.install_synced(&cap, &id, expected.as_deref(), &raw) {
            Err(e) => {
                if changed && head(&home, &id)?.as_ref() == Some(&raw) {
                    report
                        .pulled
                        .push((format!("notes/{id}.md"), "Notes history".into()));
                }
                report.errors.push(format!("Notes deferred · {e}"));
            }
            Ok(()) if changed => report
                .pulled
                .push((format!("notes/{id}.md"), "Notes history".into())),
            Ok(()) => (),
        }
    }
    Ok(())
}

pub fn sync(
    profile: &Path,
    device: &str,
    key: &Key,
    session: bool,
    roots: &[Root<'_>],
    busy: &HashSet<String>,
) -> Report {
    let carriers: Vec<_> = roots.iter().map(|(_, c)| *c).collect();
    // Before a legacy Notes-only destination can carry profile files, prove
    // that the enrolled key opens its entire history, without local repairs.
    let verify = |store: &Store<'_>| -> Result<()> {
        if Enrollment::active(profile, key)?.is_none() {
            return Err("This destination contains Notes history. Enable Notes sync first.".into());
        }
        let catalog = combine(&[store.catalogs().msg()?])?;
        if catalog.notes.is_empty() {
            return Err("Waiting for a saved Notes catalog.".into());
        }
        for (id, refs) in &catalog.notes {
            Graph::walk(id, refs, false, |hash| store.read(id, hash).msg())?;
        }
        Ok(())
    };
    let mut rep =
        nus_sync::exchange_with_notes(profile, device, key, session, &carriers, Some(&verify));
    if rep.errors.is_empty() {
        if let Err(e) = exchange(profile, key, roots, busy, &mut rep, true) {
            rep.errors.push(format!("Notes sync · {e}"));
        }
    }
    rep
}

// Copy the union of authenticated old-key catalogs to EACH target. Even
// a device that opted out must preserve other devices' backups on rotation.
// No import into a nonparticipating profile is required.
fn rekey(old: &[Store<'_>], new: &[Store<'_>], snapshots: &[Snapshot]) -> Result<()> {
    let mut catalog = combine(snapshots)?;
    if catalog.homes.is_empty() {
        return Ok(());
    }
    for (id, refs) in &mut catalog.notes {
        let graph = Graph::walk(id, refs, false, |hash| fetch(old, id, hash))?;
        for (hash, node) in ordered(&graph) {
            let bytes = fetch(old, id, hash)?.ok_or("Saved version disappeared during rotation")?;
            validate(id, hash, &bytes)?;
            for target in new {
                target
                    .write_version(
                        id,
                        hash,
                        &bytes,
                        node.version.revision,
                        node.parents.first().map(String::as_str),
                    )
                    .msg()?;
                if target.read(id, hash).msg()?.as_deref() != Some(bytes.as_slice()) {
                    return Err("Could not verify rotated note".into());
                }
            }
        }
        *refs = graph.refs;
    }
    catalog.check()?;
    let bytes = serde_json::to_vec(&catalog).msg()?;
    // Reserve a distinct catalog so the next sync on the rotating device
    // cannot replace the only reference to any retained offline branch.
    let replica = model::new_id().msg()?;
    for target in new {
        target.write_catalog(&replica, &bytes).msg()?;
        if !target
            .catalogs()
            .msg()?
            .iter()
            .any(|(id, b)| id == &replica && b == &bytes)
        {
            return Err("Could not verify rotated Notes catalog".into());
        }
    }
    Ok(())
}

pub fn rotate(
    profile: &Path,
    device: &str,
    old: &Key,
    new: &Key,
    session: bool,
    roots: &[Root<'_>],
    save: impl FnOnce() -> Result<()>,
) -> (Report, bool) {
    if roots.is_empty() || old == new {
        return (
            Report {
                errors: vec!["Rotation needs a carrier and a new key".into()],
                ..Default::default()
            },
            false,
        );
    }
    let old_stores: Vec<_> = roots.iter().map(|(p, _)| Store::new(p, old)).collect();
    let new_stores: Vec<_> = roots.iter().map(|(p, _)| Store::new(p, new)).collect();
    let mut original = Vec::new();
    let mut enrollment = None;
    let mut staged = Vec::new();
    let (mut rep, state) =
        nus_sync::rotate_checked(profile, device, old, new, session, roots, || {
            // The profile exchange has completed all pulls. Include local
            // unsynced commits and forks when this device is enrolled.
            exchange(
                profile,
                old,
                roots,
                &HashSet::new(),
                &mut Report::default(),
                false,
            )?;
            original = snapshot(&old_stores)?;
            if snapshot(&new_stores)?.iter().any(|s| !s.is_empty()) {
                return Err("Choose an unused key for Notes rotation.".into());
            }
            rekey(&old_stores, &new_stores, &original)?;
            staged = snapshot(&new_stores)?;
            for (_, carrier) in roots {
                carrier.after().msg()?;
            }
            if snapshot(&old_stores)? != original {
                return Err("Notes changed during rotation. Retry with the old key.".into());
            }
            enrollment = Enrollment::active(profile, old)?;
            if let Some(e) = &mut enrollment {
                e.keys = Hashes::from([sha256(old), sha256(new)]);
                e.save(profile)?;
            }
            save()
        });
    let changed = state == nus_sync::KeyState::Replacement;
    // If persistence is ambiguous, either generation may be current on
    // restart. Retain both keys in the enrollment and both verified copies.
    if let Some(mut e) = enrollment.filter(|_| state != nus_sync::KeyState::Unconfirmed) {
        e.keys = Hashes::from([sha256(if changed { new } else { old })]);
        if let Err(err) = e.save(profile) {
            rep.errors.push(format!("Notes enrollment · {err}"));
        }
    }
    if state == nus_sync::KeyState::Original {
        for ((store, pending), (_, carrier)) in new_stores.iter().zip(staged).zip(roots) {
            if pending.is_empty() {
                continue;
            }
            let undo = || -> Result<()> {
                if store.catalogs().msg()? != pending {
                    return Err("Staged Notes changed. Copies retained for recovery.".into());
                }
                store.retire().msg()?;
                carrier.after().msg()
            };
            if let Err(e) = undo() {
                rep.errors.push(format!("Notes rotation rollback · {e}"));
            }
        }
    }
    if changed {
        for ((store, before), (_, carrier)) in old_stores.iter().zip(original).zip(roots) {
            let retire = || -> Result<()> {
                if store.catalogs().msg()? != before {
                    return Err(
                        "A device published during rotation. Old Notes retained for recovery."
                            .into(),
                    );
                }
                store.retire().msg()?;
                carrier.after().msg()
            };
            if let Err(e) = retire() {
                rep.errors.push(format!("Notes rotation cleanup · {e}"));
            }
        }
    }
    (rep, changed)
}
