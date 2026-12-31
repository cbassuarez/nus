//! A committed personal note is an immutable Markdown object. The SHA of
//! the exact bytes is its identity. The editor's ordinary parent is the
//! preceding local head. A resolution also names the other acknowledged tips.
use crate::{
    notes_model::{self as model, sha256, Document},
    notes_session as session,
    notes_store::{Home, NoteError, NoteKey, Scope, WriteCap, MAX_NOTE},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[path = "notes_history/exchange.rs"]
mod exchange;
pub use exchange::{enabled, rotate, set_enabled, sync};

type Result<T> = std::result::Result<T, String>;
type Hashes = BTreeSet<String>;
trait Message<T> {
    fn msg(self) -> Result<T>;
}
impl<T, E: std::fmt::Display> Message<T> for std::result::Result<T, E> {
    fn msg(self) -> Result<T> {
        self.map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug)]
pub struct Version {
    pub hash: String,
    pub revision: u64,
    pub title: String,
    pub summary: String,
    pub updated: u64,
    pub deleted: bool,
    pub boundary: bool,
}

pub struct History {
    pub current: String,
    pub forks: Vec<String>,
    pub versions: Vec<Version>,
}

// A boundary is the earliest available child of a missing pre-upgrade
// predecessor. It never permits a missing tip or a missing merge parent.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Refs {
    tips: Hashes,
    boundaries: Hashes,
}

impl Refs {
    fn include(&mut self, other: &Refs) {
        self.tips.extend(other.tips.iter().cloned());
        self.boundaries.extend(other.boundaries.iter().cloned());
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u32,
    homes: Hashes,
    notes: BTreeMap<String, Refs>,
}

// A crash after storing this record and before moving a head is safe. Every
// advertised tip is already available locally and the old head is still
// included in the next ancestry comparison.
#[derive(Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Local {
    catalog: Catalog,
    foreign: Hashes,
    pending: Hashes,
}

fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_id(id: &str) -> Result<()> {
    if !model::valid_id(id) {
        return Err("Invalid Notes identity".into());
    }
    Ok(())
}

impl Catalog {
    fn check(&self) -> Result<()> {
        if !matches!(self.version, 1 | 2)
            || self.homes.is_empty()
            || self.homes.len() > 4096
            || self.homes.iter().any(|id| !model::valid_id(id))
            || self.notes.len() > 100_000
        {
            return Err("Unknown or invalid Notes catalog. Update nus before syncing.".into());
        }
        for (id, refs) in &self.notes {
            valid_id(id)?;
            if refs.tips.is_empty()
                || refs.tips.len() > 1024
                || refs.boundaries.len() > 1024
                || refs
                    .tips
                    .iter()
                    .chain(&refs.boundaries)
                    .any(|h| !valid_hash(h))
            {
                return Err("Invalid Notes history references".into());
            }
        }
        Ok(())
    }
}

fn profile(home: &Home) -> Result<&Path> {
    if home.scope != Scope::Personal {
        return Err("History sync is for personal notes".into());
    }
    home.root
        .parent()
        .ok_or_else(|| "Missing personal profile".into())
}

impl Local {
    fn load(home: &Home) -> Result<Self> {
        profile(home)?;
        match home.read_file(&home.root.join(".state/history-v1.json")) {
            Err(NoteError::NotFound) => Ok(Self {
                catalog: Catalog {
                    version: 1,
                    homes: Hashes::from([home.id.clone()]),
                    notes: Default::default(),
                },
                foreign: Default::default(),
                pending: Default::default(),
            }),
            Ok(bytes) => {
                let state: Self = serde_json::from_slice(&bytes).msg()?;
                state.catalog.check()?;
                if !state.catalog.homes.contains(&home.id) {
                    return Err("History belongs to another Notes home".into());
                }
                Ok(state)
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

// Alias and source lookups also run while composing palette rows. Keep
// only those small sets in memory, invalidated by the sole state writer.
struct Lookups {
    home: String,
    root: std::path::PathBuf,
    foreign: Hashes,
    homes: Hashes,
}
static LOOKUPS: std::sync::Mutex<Option<Lookups>> = std::sync::Mutex::new(None);

fn lookup(home: &Home, find: impl FnOnce(&Lookups) -> bool) -> Option<bool> {
    let mut slot = LOOKUPS.lock().ok()?;
    if slot
        .as_ref()
        .is_none_or(|s| s.home != home.id || s.root != home.root)
    {
        let state = Local::load(home).ok()?;
        *slot = Some(Lookups {
            home: home.id.clone(),
            root: home.root.clone(),
            foreign: state.foreign,
            homes: state.catalog.homes,
        });
    }
    slot.as_ref().map(find)
}

pub fn foreign_source(home: &Home, id: &str) -> bool {
    home.scope == Scope::Personal && lookup(home, |s| s.foreign.contains(id)).unwrap_or(true)
}

/// A qualified link to a peer's personal home resolves in this personal
/// home. Keep the bytes in the original document untouched.
pub fn map_home(id: &str) -> String {
    session::personal_home(None)
        .ok()
        .map_or_else(|| id.to_owned(), |h| alias(&h, id))
}

pub fn alias(home: &Home, id: &str) -> String {
    if home.scope == Scope::Personal
        && id != home.id
        && lookup(home, |s| s.homes.contains(id)).unwrap_or(false)
    {
        home.id.clone()
    } else {
        id.to_owned()
    }
}

struct Edge {
    version: Version,
    parents: Vec<String>,
    hints: BTreeSet<(String, String)>,
}

fn validate(id: &str, hash: &str, bytes: &[u8]) -> Result<Document> {
    if bytes.len() > MAX_NOTE || sha256(bytes) != hash {
        return Err("Note does not match its revision hash".into());
    }
    let doc = Document::parse(bytes).msg()?;
    if doc.schema() != Some(model::SCHEMA)
        || doc.id() != Some(id)
        || doc.revision() == 0
        || doc.revision() >= i64::MAX as u64
    {
        return Err("Note identity, format or revision mismatch".into());
    }
    let h = &doc.meta["nus"];
    if h.get("history_version")
        .is_some_and(|v| v.as_u64() != Some(1))
    {
        return Err("Unknown note history format. Update nus before syncing.".into());
    }
    match (doc.revision(), h.get("previous_sha256")) {
        (1, None) => (),
        (n, Some(value)) if n > 1 && value.as_str().is_some_and(valid_hash) => (),
        _ => return Err("Invalid Notes parent reference".into()),
    }
    let sources = doc.sources();
    if h.get("deleted_at").is_some() && doc.deleted_at().is_none()
        || !h["assets"].as_array().is_some_and(Vec::is_empty)
        || h["sources"].as_array().map(Vec::len) != Some(sources.len())
        || sources.iter().any(|s| {
            !model::valid_id(s.id())
                || (s.captured().is_some() || s.0.contains_key("captured_sha256"))
                    && s.verified() != Some(true)
        })
    {
        return Err("Invalid deletion, unsupported attachment or damaged source evidence".into());
    }
    Ok(doc)
}

fn edge(hash: String, doc: &Document) -> Result<Edge> {
    let h = &doc.meta["nus"];
    let mut parents: Vec<_> = h["previous_sha256"]
        .as_str()
        .map(String::from)
        .into_iter()
        .collect();
    if let Some(merge) = h.get("merged_sha256") {
        let other: Vec<String> = serde_json::from_value(merge.clone()).msg()?;
        if parents.is_empty()
            || other.is_empty()
            || other.len() > 1024
            || other.iter().any(|p| !valid_hash(p) || p == &parents[0])
            || other.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("Invalid Notes resolution parents".into());
        }
        parents.extend(other);
    }
    let hints = doc
        .sources()
        .iter()
        .filter_map(|s| {
            s.get("device_path_hint")
                .map(|p| (s.id().to_owned(), sha256(p.as_bytes())))
        })
        .collect();
    let title: String = doc.title().chars().take(160).collect();
    let summary = doc
        .body
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && *l != title && !l.starts_with("<!--"))
        .map(|s| s.chars().take(80).collect())
        .unwrap_or_else(|| title.clone());
    Ok(Edge {
        version: Version {
            hash,
            revision: doc.revision(),
            title,
            summary,
            updated: doc.updated().unwrap_or(0),
            deleted: doc.deleted_at().is_some(),
            boundary: false,
        },
        parents,
        hints,
    })
}

struct Graph {
    nodes: BTreeMap<String, Edge>,
    refs: Refs,
}

impl Graph {
    // Iterative traversal supports long histories and shares ancestors of
    // forks. Only a local, previously untracked history may create a boundary.
    fn walk(
        id: &str,
        refs: &Refs,
        bootstrap: bool,
        mut load: impl FnMut(&str) -> Result<Option<Vec<u8>>>,
    ) -> Result<Self> {
        valid_id(id)?;
        let mut nodes: BTreeMap<String, Edge> = BTreeMap::new();
        let mut pending: Vec<_> = refs
            .tips
            .iter()
            .map(|h| (h.clone(), None::<String>))
            .collect();
        let mut missing = Hashes::new();
        while let Some((hash, child)) = pending.pop() {
            if !valid_hash(&hash) {
                return Err("Invalid Notes object name".into());
            }
            if nodes.contains_key(&hash) {
                continue;
            }
            if nodes.len() >= 1_000_000 {
                return Err("History exceeds this version's traversal limit".into());
            }
            let Some(raw) = load(&hash)? else {
                if let Some(child) = child.filter(|c| bootstrap || refs.boundaries.contains(c)) {
                    missing.insert(child);
                    continue;
                }
                return Err(
                    "Missing saved revision. Retry when the other device finishes syncing.".into(),
                );
            };
            let doc = validate(id, &hash, &raw)?;
            let node = edge(hash.clone(), &doc)?;
            let legacy =
                doc.meta["nus"].get("history_version").is_none() && node.parents.len() == 1;
            for (i, parent) in node.parents.iter().enumerate() {
                pending.push((parent.clone(), (legacy && i == 0).then(|| hash.clone())));
            }
            nodes.insert(hash, node);
        }
        let mut tips = refs.tips.clone();
        for (hash, node) in &nodes {
            for (i, p) in node.parents.iter().enumerate() {
                tips.remove(p);
                if i == 0
                    && !missing.contains(hash)
                    && nodes[p].version.revision.checked_add(1) != Some(node.version.revision)
                {
                    return Err("Nonconsecutive Notes history".into());
                }
            }
        }
        for hash in &missing {
            nodes.get_mut(hash).unwrap().version.boundary = true;
        }
        if tips.is_empty() {
            return Err("Invalid empty Notes history".into());
        }
        Ok(Self {
            nodes,
            refs: Refs {
                tips,
                boundaries: missing,
            },
        })
    }

    fn reachable(&self, hashes: impl IntoIterator<Item = String>) -> Hashes {
        let mut todo: Vec<_> = hashes.into_iter().collect();
        let mut seen = Hashes::new();
        while let Some(hash) = todo.pop() {
            if let Some(node) = self.nodes.get(&hash) {
                if seen.insert(hash) {
                    todo.extend(node.parents.iter().cloned());
                }
            }
        }
        seen
    }
}

fn archived(home: &Home, id: &str, hash: &str) -> Result<Option<Vec<u8>>> {
    match home.archived(id, hash) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(NoteError::NotFound) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn head(home: &Home, id: &str) -> Result<Option<Vec<u8>>> {
    valid_id(id)?;
    profile(home)?;
    match home.read_file(&home.head_path(id, "")) {
        Ok(v) => Ok(Some(v)),
        Err(NoteError::NotFound) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn read(home: &Home, id: &str, hash: &str) -> Result<Document> {
    if let Some(raw) = head(home, id)?.filter(|b| sha256(b) == hash) {
        return validate(id, hash, &raw);
    }
    if !valid_hash(hash) {
        return Err("Invalid Notes revision".into());
    }
    validate(id, hash, &home.archived(id, hash).msg()?)
}

fn inspect(home: &Home, id: &str, state: &Local) -> Result<History> {
    let raw = head(home, id)?.ok_or_else(|| "Note unavailable".to_string())?;
    let current = sha256(&raw);
    let prior = state.catalog.notes.get(id);
    let mut refs = prior.cloned().unwrap_or_default();
    refs.tips.insert(current.clone());
    let graph = Graph::walk(id, &refs, prior.is_none(), |hash| {
        if hash == current {
            Ok(Some(raw.clone()))
        } else {
            archived(home, id, hash)
        }
    })?;
    let forks = graph
        .refs
        .tips
        .iter()
        .filter(|h| *h != &current && !graph.reachable([(*h).clone()]).contains(&current))
        .cloned()
        .collect();
    let mut versions: Vec<_> = graph.nodes.into_values().map(|e| e.version).collect();
    versions.sort_by_key(|v| std::cmp::Reverse((v.hash == current, v.updated, v.revision)));
    Ok(History {
        current,
        forks,
        versions,
    })
}

pub fn history(home: &Home, id: &str) -> Result<History> {
    inspect(home, id, &Local::load(home)?)
}

pub fn conflicts(home: &Home) -> Result<Vec<String>> {
    let state = Local::load(home)?;
    let mut ids = vec![];
    for (id, r) in &state.catalog.notes {
        if r.tips.len() == 1 && !state.pending.contains(id) {
            continue;
        }
        let Some(bytes) = head(home, id)? else {
            continue;
        };
        if r.tips.len() == 1 && r.tips.contains(&sha256(&bytes)) {
            continue;
        }
        if !inspect(home, id, &state)?.forks.is_empty() {
            ids.push(id.clone());
        }
    }
    Ok(ids)
}

/// A choice is a new commit. Its primary parent is the current saved
/// version and its other parents are exactly the branches reviewed.
pub fn choose(
    home: &Home,
    id: &str,
    expected: &str,
    selected: &str,
    resolve: &[String],
) -> Result<()> {
    let cap = WriteCap::grant().msg()?;
    let key = NoteKey {
        home_id: home.id.clone(),
        note_id: id.into(),
    };
    let history = history(home, id)?;
    if history.current != expected
        || !history.versions.iter().any(|v| v.hash == selected)
        || !resolve.iter().all(|h| history.forks.contains(h))
        || (!resolve.is_empty() && selected != expected && !resolve.iter().any(|h| h == selected))
    {
        return Err("History changed. Reopen the note and review the latest versions.".into());
    }
    let mut doc = read(home, id, selected)?;
    let snap = home.open(&home.head_path(id, "")).msg()?;
    if snap.base.sha256.as_deref() != Some(expected)
        || !session::history_ready(&key)
        || home.pending_recovery(id).msg()?
    {
        return Err("Finish saving or recovering this note before changing its history.".into());
    }
    doc.adopt_stamp(&snap.doc);
    if resolve.is_empty() {
        doc.set_deleted(None);
    }
    home.commit_choice(
        &cap,
        &snap.path,
        &snap.base,
        doc,
        &resolve.iter().cloned().collect(),
    )
    .msg()
}
