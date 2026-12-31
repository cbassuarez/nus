//! One open note, however many places show it. A SESSION holds a note's
//! text, its undo, and its saving; every editor view of that note (a
//! split, another window, the hatch) is a VIEW with its own caret and
//! scroll that follows the session. A capture changes the session once,
//! and every view sees it without its caret moving.
//!
//! Saving is the session's: half a second after typing stops, or every
//! two seconds while it does not, a snapshot goes to the writer thread,
//! which commits it through notes_store.rs. An answer for an older
//! snapshot never marks a newer one saved. "Saved" in the footer means
//! the store said so; nothing here says it sooner.
//!
//! The service lives on the UI thread, above every window's App: all
//! windows are one process and one thread, so this is the one place a
//! note is open. Only the writer thread does disk work.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use ropey::Rope;

use crate::notes_model::{self as model, Document, ModelError, Source};
use crate::notes_store::{canonical, BaseToken, CommitAck, Home, NoteError, NoteKey, Recovered, Scope, SessionIntent, WriteCap};

/// Typing stops this long: save.
pub const IDLE: Duration = Duration::from_millis(500);
/// Typing goes on this long: save anyway.
pub const CHECKPOINT: Duration = Duration::from_secs(2);
/// After a failed save, try again this often on its own.
const RETRY: Duration = Duration::from_secs(5);
const UNDO_DEPTH: usize = 400;
/// Keystrokes this close together are one undo step.
const MERGE: Duration = Duration::from_millis(400);
/// A capture's Undo stays possible this long, even in a note nobody has
/// open (its session is kept for it).
pub const UNDO_WINDOW: Duration = Duration::from_secs(120);

/// A change between two texts, in chars: `start..old_end` became
/// `start..new_end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splice {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl Splice {
    /// Where a position lands after the change. A position at the edit's
    /// start stays before whatever was inserted there.
    pub fn map(&self, pos: usize) -> usize {
        if pos <= self.start {
            pos
        } else if pos >= self.old_end {
            pos - self.old_end + self.new_end
        } else {
            self.new_end
        }
    }
}

/// The one change that turns `a` into `b`: common prefix and suffix off.
pub fn splice(a: &Rope, b: &Rope) -> Option<Splice> {
    let (la, lb) = (a.len_chars(), b.len_chars());
    let prefix = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    if prefix == la && prefix == lb {
        return None;
    }
    let room = la.min(lb) - prefix;
    let suffix = a.chars_at(la).reversed().zip(b.chars_at(lb).reversed()).take(room).take_while(|(x, y)| x == y).count();
    Some(Splice { start: prefix, old_end: la - suffix, new_end: lb - suffix })
}

/// What a note's footer says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Saved,
    Saving,
    /// Kept in memory, not on disk: the reason, and Retry.
    Failed(String),
    Conflict,
    ReadOnly(String),
    Locked,
    /// A crash left this unsaved; it saves like any edit once looked at.
    Recovered,
}

impl Status {
    /// A newer-format note is view-only. It has no edits to save and
    /// must not trap the user in its last tab or window.
    pub fn can_close(&self) -> bool {
        matches!(self, Status::Saved | Status::ReadOnly(_))
    }

    pub fn word(&self) -> String {
        match self {
            Status::Saved => "Saved".into(),
            Status::Saving => "Saving…".into(),
            Status::Failed(_) => "Not saved · Retry".into(),
            Status::Conflict => "Conflict · Review".into(),
            Status::ReadOnly(_) => "Read only".into(),
            Status::Locked => "Personal notes locked".into(),
            Status::Recovered => "Recovered draft · Saving…".into(),
        }
    }
}

/// A view's hold on a session, kept on its editor buffer.
#[derive(Clone, Debug)]
pub struct View {
    pub key: NoteKey,
    /// The session generation this view last matched.
    pub seen: u64,
    /// The text as of `seen`: what a local change is measured against.
    synced: Rope,
    /// The next local change starts a new undo step.
    pub(crate) fresh_step: bool,
    pub title: String,
    pub legacy: bool,
    pub scope: Scope,
    pub home_name: String,
}

/// A capture that landed: where, so Undo can take exactly it back.
#[derive(Clone, Debug)]
struct Mark {
    at: Instant,
    capture_id: String,
    source_id: Option<String>,
    start: usize,
    end: usize,
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub key: NoteKey,
    pub capture_id: String,
    pub title: String,
    pub path: PathBuf,
    /// The same request came twice; nothing was added the second time.
    pub repeated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoCapture {
    Removed,
    /// You wrote in it since; it stays, and you can open it instead.
    Edited,
    Gone,
}

struct Session {
    key: NoteKey,
    home: Home,
    path: PathBuf,
    /// The header as known (body unused); the body is `text`.
    doc: Document,
    text: Rope,
    gen: u64,
    saved_gen: u64,
    base: BaseToken,
    undo: Vec<Rope>,
    redo: Vec<Rope>,
    last_change: Instant,
    dirty_since: Option<Instant>,
    inflight: Option<u64>,
    failed: Option<(String, Instant)>,
    /// The version on disk when it changed under us.
    conflict: Option<Vec<u8>>,
    read_only: Option<String>,
    views: usize,
    marks: Vec<Mark>,
    /// A crash's leftover draft this session took on: retired once saved.
    recovered_op: Option<String>,
    /// A failed live save, separate from a draft recovered on open.
    pending: Option<SessionIntent>,
}

impl Session {
    fn discard_intents(&mut self, cap: &WriteCap) -> Result<(), NoteError> {
        if let Some(pending) = &self.pending {
            self.home.discard_intent(cap, pending)?;
            self.pending = None;
        }
        if let Some(op) = &self.recovered_op {
            self.home.retire(cap, op)?;
            self.recovered_op = None;
        }
        Ok(())
    }

    fn dirty(&self) -> bool {
        self.gen > self.saved_gen
    }

    // A saved, trashed note can still have views. A restore should bring
    // them back to life, but never replace an editor's pending work.
    fn accepts_head(&self) -> bool {
        !self.dirty()
            && self.inflight.is_none()
            && self.failed.is_none()
            && self.conflict.is_none()
            && self.recovered_op.is_none()
            && (self.read_only.is_none() || self.doc.deleted_at().is_some())
    }

    fn replace_head(&mut self, snap: crate::notes_store::Snapshot) {
        if self.base == snap.base {
            return;
        }
        self.base = snap.base;
        self.doc = snap.doc;
        self.text = Rope::from_str(&self.doc.body);
        self.read_only = self.doc.deleted_at().map(|_| "In the trash · restore this note to edit it".into());
        // Undo entries and receipt ranges refer to the previous document
        // and its sources. They cannot safely be replayed on another head.
        self.undo.clear();
        self.redo.clear();
        self.marks.clear();
        self.gen += 1;
        self.saved_gen = self.gen;
        self.dirty_since = None;
    }

    fn status(&self) -> Status {
        if let Some(why) = &self.read_only {
            return Status::ReadOnly(why.clone());
        }
        if self.conflict.is_some() {
            return Status::Conflict;
        }
        if let Some((why, _)) = &self.failed {
            if *why == NoteError::Locked.to_string() {
                return Status::Locked;
            }
            return Status::Failed(why.clone());
        }
        if self.recovered_op.is_some() && self.dirty() {
            return Status::Recovered;
        }
        if self.dirty() || self.inflight.is_some() { Status::Saving } else { Status::Saved }
    }

    fn title(&self) -> String {
        let mut d = self.doc.clone();
        if d.is_legacy() || d.meta.get("title").and_then(|t| t.as_str()).is_none_or(|t| t.trim().is_empty()) {
            d.body = self.text.slice(..self.text.len_chars().min(4096)).to_string();
        }
        d.title()
    }

    /// Change the text as one step (or merged into the last one), keeping
    /// marks where their text went.
    fn set_text(&mut self, text: Rope, merge: bool) {
        let Some(sp) = splice(&self.text, &text) else { return };
        let now = Instant::now();
        if !(merge && now.duration_since(self.last_change) < MERGE && !self.undo.is_empty()) {
            self.undo.push(self.text.clone());
            if self.undo.len() > UNDO_DEPTH {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.replace(text, sp, now);
    }

    fn replace(&mut self, text: Rope, sp: Splice, now: Instant) {
        for m in &mut self.marks {
            m.start = sp.map(m.start);
            m.end = if m.end <= sp.start { m.end } else { sp.map(m.end) };
        }
        self.text = text;
        self.bump(now);
    }

    fn bump(&mut self, now: Instant) {
        self.gen += 1;
        self.last_change = now;
        self.dirty_since.get_or_insert(now);
    }

    /// Nothing holds this session open: no view, nothing unsaved, no
    /// capture recent enough to undo.
    fn idle(&self) -> bool {
        self.views == 0 && !self.dirty() && self.inflight.is_none() && self.conflict.is_none() && self.failed.is_none()
            && self.marks.iter().all(|m| m.at.elapsed() > UNDO_WINDOW)
    }

    fn document(&self) -> Document {
        let mut d = self.doc.clone();
        d.body = self.text.to_string();
        d
    }
}

struct Job {
    key: NoteKey,
    gen: u64,
    home: Home,
    path: PathBuf,
    base: BaseToken,
    doc: Document,
    cap: WriteCap,
    pending: Option<SessionIntent>,
}

struct Done {
    key: NoteKey,
    gen: u64,
    pending: Option<SessionIntent>,
    result: Result<(CommitAck, Document), NoteError>,
}

struct Worker {
    tx: Sender<Job>,
    rx: Receiver<Done>,
}

impl Worker {
    fn start() -> Worker {
        let (tx, jobs) = std::sync::mpsc::channel::<Job>();
        let (done, rx) = std::sync::mpsc::channel::<Done>();
        std::thread::Builder::new()
            .name("nus-notes-writer".into())
            .spawn(move || {
                for mut job in jobs {
                    let result = job.home.commit_session(&job.cap, &job.path, &job.base, job.doc, &mut job.pending);
                    if done.send(Done { key: job.key, gen: job.gen, pending: job.pending, result }).is_err() {
                        break;
                    }
                }
            })
            .expect("the notes writer thread starts");
        Worker { tx, rx }
    }
}

/// A committed save, for the search index to catch up on.
#[derive(Clone, Debug)]
pub struct Committed {
    pub home: Home,
    pub path: PathBuf,
}

struct Service {
    sessions: HashMap<NoteKey, Session>,
    worker: Option<Worker>,
    profile: PathBuf,
    committed: Vec<Committed>,
    /// Homes whose leftover intents were looked at this run.
    recovered_homes: std::collections::HashSet<String>,
    drafts: Vec<Recovered>,
}

impl Service {
    fn new() -> Service {
        Service {
            sessions: HashMap::new(),
            worker: None,
            profile: crate::notes::profile_dir().parent().map(Path::to_path_buf).unwrap_or_default(),
            committed: Vec::new(),
            recovered_homes: Default::default(),
            drafts: Vec::new(),
        }
    }

    fn worker(&mut self) -> &Worker {
        self.worker.get_or_insert_with(Worker::start)
    }
}

thread_local! {
    static SERVICE: RefCell<Service> = RefCell::new(Service::new());
}

fn with<R>(f: impl FnOnce(&mut Service) -> R) -> R {
    SERVICE.with(|s| f(&mut s.borrow_mut()))
}

/// Point the service at another profile (the tests' own).
#[cfg(test)]
pub fn set_profile(profile: &Path) {
    with(|s| s.profile = profile.to_path_buf());
}

pub fn profile() -> PathBuf {
    with(|s| s.profile.clone())
}

pub fn personal_root() -> PathBuf {
    profile().join("notes")
}

// --- homes -------------------------------------------------------------

/// Projects whose notes are part of "All notes": kept sealed in the
/// profile, because where your projects are is yours.
fn registry_path() -> PathBuf {
    profile().join("notes-projects.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    pub home_id: String,
    pub project: PathBuf,
}

pub fn registered() -> Vec<Registered> {
    let Ok(bytes) = nus_vault::read_at(&profile(), &registry_path()) else { return Vec::new() };
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    v.get("projects").and_then(|p| p.as_array()).into_iter().flatten().filter_map(|p| {
        Some(Registered { home_id: p.get("home_id")?.as_str()?.to_string(), project: PathBuf::from(p.get("root")?.as_str()?) })
    }).collect()
}

fn save_registry(list: &[Registered]) {
    let v = serde_json::json!({"schema": 1, "projects": list.iter().map(|r| serde_json::json!({"home_id": r.home_id, "root": r.project.to_string_lossy()})).collect::<Vec<_>>()});
    if let Err(e) = nus_vault::write_at(&profile(), &registry_path(), v.to_string().as_bytes()) {
        tracing::warn!("notes: the project list could not be saved: {e}");
    }
}

/// A project's home, made when needed and registered: a project copied
/// from one still in place takes a new identity; a moved one keeps its
/// own and the registry follows it.
pub fn project_home(project: &Path, cap: &WriteCap) -> Result<Home, NoteError> {
    let mut home = Home::ensure_folder(project, cap)?;
    let root = home.project.clone().unwrap_or_default();
    let mut list = registered();
    if let Some(other) = list.iter().find(|r| r.home_id == home.id && r.project != root) {
        let still_there = Home::folder(&other.project).is_some_and(|h| h.id == home.id);
        if still_there {
            home.fork_identity(cap)?;
        } else {
            list.retain(|r| r.home_id != home.id);
        }
    }
    if !list.iter().any(|r| r.home_id == home.id && r.project == root) {
        list.retain(|r| r.project != root);
        list.push(Registered { home_id: home.id.clone(), project: root });
        save_registry(&list);
    }
    Ok(home)
}

pub fn personal_home(cap: Option<&WriteCap>) -> Result<Home, NoteError> {
    Home::personal(&profile(), cap)
}

/// Every tab and window shares this service. Include autosaves, captures
/// without a view and crash drafts that have not yet been opened.
pub fn history_ready(key: &NoteKey) -> bool {
    with(|s| {
        s.sessions.get(key).is_none_or(Session::accepts_head)
            && !s.drafts.iter().any(|r| matches!(r,
                Recovered::Draft { key: k, .. } | Recovered::Diverged { key: k, .. } if k == key))
    })
}

/// Snapshot the personal notes the sync worker must leave alone. The
/// service itself stays on the UI thread.
pub fn history_busy() -> std::collections::HashSet<String> {
    let root = canonical(&personal_root());
    with(|s| {
        let mut blocked: std::collections::HashSet<_> = s.sessions.values()
            .filter(|x| x.home.scope == Scope::Personal && !x.accepts_head())
            .map(|x| x.key.note_id.clone())
            .collect();
        for r in &s.drafts {
            if let Recovered::Draft { key, head, .. } | Recovered::Diverged { key, head, .. } = r {
                if head.parent().is_some_and(|p| canonical(p) == root) {
                    blocked.insert(key.note_id.clone());
                }
            }
        }
        blocked
    })
}

/// A sync may be the first time the profile has any personal notes.
/// Give this device its own home identity and index the changed heads
/// immediately, including same-size edits made in the same second.
pub fn refresh_synced(paths: Vec<PathBuf>) -> Result<(), NoteError> {
    if paths.is_empty() {
        return Ok(());
    }
    let root = personal_root();
    #[cfg(windows)]
    let paths = paths.iter().map(|p| personal_path(&root, p)).collect::<Result<Vec<_>, _>>()?;
    if paths.iter().any(|p| !p.is_absolute() || p.parent() != Some(root.as_path())
        || !p.extension().is_some_and(|e| e == "md")) {
        return Err(NoteError::Escape);
    }
    let home = personal_home(Some(&WriteCap::grant()?))?;
    // Reopen only heads with live views. A dirty session keeps its original
    // base token so a later save detects the changed disk version.
    let open = with(|s| s.sessions.values()
        .filter(|x| x.home.id == home.id && x.accepts_head())
        .map(|x| (x.path.clone(), x.key.clone()))
        .collect::<HashMap<_, _>>());
    let mut result = Ok(());
    if !open.is_empty() {
        #[cfg(windows)]
        let root = &home.root;
        #[cfg(not(windows))]
        let root = canonical(&home.root);
        for path in &paths {
            let Some(key) = path.file_name().and_then(|name| open.get(&root.join(name))) else { continue };
            match home.open(path) {
                Ok(snap) if snap.key == *key => with(|s| {
                    if let Some(x) = s.sessions.get_mut(key) {
                        x.replace_head(snap);
                    }
                }),
                Ok(_) => result = Err(NoteError::Model(ModelError::BadHeader("the synced note has a different identity".into()))),
                Err(e) => result = Err(e),
            }
        }
    }
    crate::notes_index::refresh(paths.into_iter().map(|path| Committed { home: home.clone(), path }).collect());
    result
}

/// Every home "All notes" covers that can be opened now: Personal (when
/// unlocked) and each registered project that is still there.
pub fn homes() -> (Vec<Home>, Vec<(String, NoteError)>) {
    let mut ok = Vec::new();
    let mut missing = Vec::new();
    match personal_home(None) {
        Ok(h) => ok.push(h),
        Err(NoteError::NotFound) => {}
        Err(e) => missing.push(("Personal".to_string(), e)),
    }
    for r in registered() {
        match Home::folder(&r.project) {
            Some(h) if h.id == r.home_id => ok.push(h),
            _ => missing.push((r.project.display().to_string(), NoteError::NotFound)),
        }
    }
    (ok, missing)
}

/// The home a note's file is in.
pub fn home_of(path: &Path, cap: &WriteCap) -> Result<Home, NoteError> {
    let parent = path.parent().ok_or(NoteError::Escape)?;
    let personal = personal_root();
    let personal = personal.canonicalize().unwrap_or(personal);
    if parent == personal || parent.canonicalize().is_ok_and(|p| p == personal) {
        return personal_home(Some(cap));
    }
    let notes = parent.file_name().ok_or(NoteError::Escape)?;
    let dot = parent.parent().and_then(Path::file_name).ok_or(NoteError::Escape)?;
    if notes != "notes" || dot != ".nus" {
        return Err(NoteError::Escape);
    }
    let project = parent.parent().and_then(Path::parent).ok_or(NoteError::Escape)?;
    project_home(project, cap)
}

// --- sessions ----------------------------------------------------------

/// Open a note for a new view: the session if it is open already (from
/// anywhere), else from disk. Returns the view and the text to show.
pub fn attach(path: &Path) -> Result<(View, Rope), NoteError> {
    let cap = WriteCap::grant()?;
    let home = home_of(path, &cap)?;
    let key = open_session(&home, path, &cap)?;
    with(|s| {
        let session = s.sessions.get_mut(&key).ok_or(NoteError::NotFound)?;
        session.views += 1;
        let view = View {
            key: key.clone(),
            seen: session.gen,
            synced: session.text.clone(),
            fresh_step: true,
            title: session.title(),
            legacy: session.doc.is_legacy(),
            scope: home.scope,
            home_name: home.name(),
        };
        Ok((view, session.text.clone()))
    })
}

/// Make sure a session for `path` is open (no view needed: a capture into
/// a note nobody is looking at still goes through here).
fn open_session(home: &Home, path: &Path, cap: &WriteCap) -> Result<NoteKey, NoteError> {
    #[cfg(windows)]
    let path = if home.scope == Scope::Personal {
        personal_path(&home.root, path)?
    } else {
        canonical(path)
    };
    #[cfg(not(windows))]
    let path = canonical(path);
    if let Some(key) = with(|s| s.sessions.values().find(|x| x.path == path).map(|x| x.key.clone())) {
        return Ok(key);
    }
    // Look once per home and run for what a crash left behind.
    let first = with(|s| s.recovered_homes.insert(home.id.clone()));
    if first {
        match home.recover(cap) {
            Ok(found) => with(|s| s.drafts.extend(found.into_iter().filter(|r| !matches!(r, Recovered::Finished { .. })))),
            Err(e) => tracing::warn!("notes: recovery check failed: {e}"),
        }
    }
    let (doc, base, key, read_only) = match home.open(&path) {
        Ok(snap) => (snap.doc, snap.base, snap.key, None),
        Err(NoteError::Model(ModelError::Newer(v))) => {
            // Shown as it is, never saved over.
            let bytes = home.read_file(&path)?;
            let key = NoteKey { home_id: home.id.clone(), note_id: crate::notes_store::legacy_id(&home.id, &path) };
            let base = BaseToken { key: key.clone(), sha256: Some(model::sha256(&bytes)), revision: 0 };
            let doc = Document::plain(&String::from_utf8_lossy(&bytes));
            (doc, base, key, Some(ModelError::Newer(v).to_string()))
        }
        Err(e) => return Err(e),
    };
    if let Some(other) = with(|s| s.sessions.get(&key).map(|x| x.path.clone())) {
        // The path lookup above already handled a second view. A copied
        // head must never redirect a capture or edit into the open one.
        return Err(NoteError::Duplicate(vec![other, path]));
    }
    let text = Rope::from_str(&doc.body);
    let now = Instant::now();
    let mut session = Session {
        key: key.clone(),
        home: home.clone(),
        path,
        doc,
        text,
        gen: 0,
        saved_gen: 0,
        base,
        undo: Vec::new(),
        redo: Vec::new(),
        last_change: now,
        dirty_since: None,
        inflight: None,
        failed: None,
        conflict: None,
        read_only,
        views: 0,
        marks: Vec::new(),
        recovered_op: None,
        pending: None,
    };
    // A draft belongs to this exact head, not a copy sharing its id.
    let draft = with(|s| {
        if session.read_only.is_some() {
            return None;
        }
        let at = s.drafts.iter().position(|r| matches!(r,
            Recovered::Draft { key: k, head, .. } | Recovered::Diverged { key: k, head, .. }
                if *k == key && *head == session.path))?;
        Some(s.drafts.remove(at))
    });
    // Recovery is scanned once per home. A different note might have
    // been opened first, and this one edited externally since the scan.
    let pending = match draft {
        Some(Recovered::Draft { op, proposed, previous_sha256, .. }) => {
            Some((op, proposed, previous_sha256 != session.base.sha256))
        }
        Some(Recovered::Diverged { op, proposed, .. }) => Some((op, proposed, true)),
        _ => None,
    };
    if let Some((op, proposed, diverged)) = pending {
        let mut doc = match Document::parse(proposed.as_bytes()) {
            Ok(doc) => doc,
            Err(e) => {
                // A damaged recovery record must not block access to a
                // readable head. Leave the record untouched on disk.
                tracing::warn!("notes: unreadable draft kept: {e}");
                with(|s| s.sessions.insert(key.clone(), session));
                return Ok(key);
            }
        };
        if diverged {
            session.conflict = Some(home.read_file(&session.path)?);
        } else {
            // The proposed document was already stamped once. The writer
            // will advance the revision from the actual head at commit.
            doc.adopt_stamp(&session.doc);
        }
        session.set_text(Rope::from_str(&doc.body), false);
        session.doc = doc;
        if !session.dirty() {
            // A renamed, tagged or filed note may have unchanged text.
            session.bump(Instant::now());
        }
        session.recovered_op = Some(op);
    }
    if session.doc.deleted_at().is_some() && session.recovered_op.is_none() {
        session.read_only = Some("In the trash · restore this note to edit it".into());
    }
    with(|s| s.sessions.insert(key.clone(), session));
    Ok(key)
}

/// Use the vault's exact profile spelling for both a regular Windows
/// path and its verbatim equivalent. Only the parent prefix can vary.
/// The file itself still goes through the store's containment check.
#[cfg(windows)]
fn personal_path(root: &Path, path: &Path) -> Result<PathBuf, NoteError> {
    use crate::notes_store::windows_path;
    let parent = path.parent().ok_or(NoteError::Escape)?;
    if !path.is_absolute() || (parent != root && windows_path(parent) != windows_path(root)) {
        return Err(NoteError::Escape);
    }
    Ok(root.join(path.file_name().ok_or(NoteError::Escape)?))
}

/// Tick the checklist item on a line of a note, open or not, as one undo
/// step: only while the line still says what was shown (`expect`), so a
/// stale list never ticks the wrong line. True when it was ticked.
pub fn toggle_task(path: &Path, line: usize, expect: &str) -> Result<bool, NoteError> {
    let (mut view, text) = attach(path)?;
    if matches!(status(&view.key), Some(Status::ReadOnly(_))) {
        detach(&view);
        return Err(NoteError::ReadOnly);
    }
    let ticked = (line < text.len_lines()).then(|| {
        let now: String = text.line(line).chars().collect();
        let now = now.trim_end_matches(['\r', '\n']);
        if now != expect {
            return false;
        }
        let Some((col, c)) = crate::notes_format::toggle_box(now) else { return false };
        let at = text.line_to_char(line) + col;
        let mut next = text.clone();
        next.remove(at..at + 1);
        next.insert_char(at, c);
        push(&mut view, &next, false);
        true
    }).unwrap_or(false);
    detach(&view);
    Ok(ticked)
}

/// A view goes away. The session stays while it has unsaved text: it
/// keeps saving on its own, and closing never discards it.
pub fn detach(view: &View) {
    with(|s| {
        if let Some(x) = s.sessions.get_mut(&view.key) {
            x.views = x.views.saturating_sub(1);
            if x.idle() {
                s.sessions.remove(&view.key);
            }
        }
    });
}

/// A view's text changed: the session takes it. When the session moved on
/// since this view last looked (a capture landed), the view's change is
/// applied on top of it and the merged text comes back for the view.
pub fn push(view: &mut View, text: &Rope, merge: bool) -> Option<(Rope, Splice)> {
    let merge = merge && !std::mem::take(&mut view.fresh_step);
    with(|s| {
        let x = s.sessions.get_mut(&view.key)?;
        if x.read_only.is_some() {
            // Put the view back: nothing is saved over a note we cannot write.
            let sp = splice(text, &x.text)?;
            view.synced = x.text.clone();
            view.seen = x.gen;
            return Some((x.text.clone(), sp));
        }
        let back = if view.seen == x.gen {
            x.set_text(text.clone(), merge);
            None
        } else {
            // Rebase: the view's own change, moved past the session's.
            let local = splice(&view.synced, text)?;
            let remote = splice(&view.synced, &x.text);
            let (a, b) = match remote {
                Some(r) => (r.map(local.start), if local.old_end <= r.start { local.old_end } else { r.map(local.old_end) }),
                None => (local.start, local.old_end),
            };
            let mut merged = x.text.clone();
            let b = b.max(a).min(merged.len_chars());
            merged.remove(a..b);
            merged.insert(a, &text.slice(local.start..local.new_end).to_string());
            x.set_text(merged.clone(), false);
            let sp = splice(text, &merged)?;
            Some((merged, sp))
        };
        view.seen = x.gen;
        view.synced = x.text.clone();
        view.title = x.title();
        back
    })
}

/// What changed in the session since this view looked: the new text and
/// the change, to move the caret and scroll by.
pub fn pull(view: &mut View) -> Option<(Rope, Splice)> {
    with(|s| {
        let x = s.sessions.get(&view.key)?;
        view.title = x.title();
        if x.gen == view.seen {
            return None;
        }
        view.seen = x.gen;
        let sp = splice(&view.synced, &x.text);
        view.synced = x.text.clone();
        view.fresh_step = true;
        // Header-only changes also invalidate title, tags and source rails.
        Some((x.text.clone(), sp.unwrap_or(Splice { start: 0, old_end: 0, new_end: 0 })))
    })
}

/// Undo in any view undoes the note's last step, for every view.
pub fn undo(view: &View) -> bool {
    with(|s| {
        let Some(x) = s.sessions.get_mut(&view.key) else { return false };
        let Some(prev) = x.undo.pop() else { return false };
        if x.read_only.is_some() {
            return false;
        }
        let now = Instant::now();
        x.redo.push(x.text.clone());
        let sp = splice(&x.text, &prev).unwrap_or(Splice { start: 0, old_end: 0, new_end: 0 });
        x.replace(prev, sp, now);
        true
    })
}

pub fn redo(view: &View) -> bool {
    with(|s| {
        let Some(x) = s.sessions.get_mut(&view.key) else { return false };
        if x.read_only.is_some() { return false; }
        let Some(next) = x.redo.pop() else { return false };
        let now = Instant::now();
        x.undo.push(x.text.clone());
        let sp = splice(&x.text, &next).unwrap_or(Splice { start: 0, old_end: 0, new_end: 0 });
        x.replace(next, sp, now);
        true
    })
}

pub fn status(key: &NoteKey) -> Option<Status> {
    with(|s| s.sessions.get(key).map(Session::status))
}

pub fn dirty(key: &NoteKey) -> bool {
    with(|s| s.sessions.get(key).is_some_and(Session::dirty))
}

/// The note's file and its home's name, for the footer and Details.
pub fn where_is(key: &NoteKey) -> Option<(PathBuf, String, Scope)> {
    with(|s| s.sessions.get(key).map(|x| (x.path.clone(), x.home.name(), x.home.scope)))
}

/// The session's header and body as they stand (unsaved changes too).
pub fn document(key: &NoteKey) -> Option<Document> {
    with(|s| s.sessions.get(key).map(Session::document))
}

/// Notes open in some view, in any window: key, file, title, home and how
/// many views hold it. For the note picker's "open elsewhere".
pub fn open() -> Vec<(NoteKey, PathBuf, String, String, usize)> {
    with(|s| {
        let mut v: Vec<_> = s.sessions.values().filter(|x| x.views > 0)
            .map(|x| (x.key.clone(), x.path.clone(), x.title(), x.home.name(), x.views, x.last_change)).collect();
        v.sort_by(|a, b| b.5.cmp(&a.5));
        v.into_iter().map(|(k, p, t, h, n, _)| (k, p, t, h, n)).collect()
    })
}

/// Sessions with text not yet saved, for Close and Quit to ask about.
pub fn unsaved() -> Vec<(NoteKey, String, Status)> {
    with(|s| s.sessions.values().filter(|x| x.dirty() || x.conflict.is_some()).map(|x| (x.key.clone(), x.title(), x.status())).collect())
}

/// Does this session have views besides `view`?
pub fn others(view: &View) -> bool {
    with(|s| s.sessions.get(&view.key).is_some_and(|x| x.views > 1))
}

/// Set a note's title (the header's, not the file's name).
pub fn set_title(key: &NoteKey, title: &str) -> Result<(), NoteError> {
    with(|s| {
        let x = s.sessions.get_mut(key).ok_or(NoteError::NotFound)?;
        if x.read_only.is_some() { return Err(NoteError::ReadOnly); }
        if x.doc.is_legacy() {
            return Err(NoteError::Legacy);
        }
        x.doc.set_title(title);
        x.bump(Instant::now());
        Ok(())
    })
}

pub fn set_tags(key: &NoteKey, tags: &[String]) -> Result<(), NoteError> {
    with(|s| {
        let x = s.sessions.get_mut(key).ok_or(NoteError::NotFound)?;
        if x.read_only.is_some() { return Err(NoteError::ReadOnly); }
        if x.doc.is_legacy() {
            return Err(NoteError::Legacy);
        }
        x.doc.set_tags(tags);
        x.bump(Instant::now());
        Ok(())
    })
}

/// Keep as Note: a quick capture leaves the inbox; it moves nowhere.
pub fn set_filed(key: &NoteKey, filed: bool) -> Result<(), NoteError> {
    with(|s| {
        let x = s.sessions.get_mut(key).ok_or(NoteError::NotFound)?;
        if x.read_only.is_some() { return Err(NoteError::ReadOnly); }
        if x.doc.is_legacy() {
            return Err(NoteError::Legacy);
        }
        x.doc.set_filed(filed);
        x.bump(Instant::now());
        Ok(())
    })
}

/// Send what is due to the writer and take its answers. Cheap; call every
/// loop. Returns true when a footer should change.
pub fn tend() -> bool {
    let now = Instant::now();
    let cap = WriteCap::grant().ok();
    with(|s| {
        let mut changed = drain(s, None, Duration::ZERO);
        // Sessions kept only for a capture's Undo go once that has passed.
        s.sessions.retain(|_, x| !x.idle());
        let Some(cap) = cap else { return changed };
        let due: Vec<NoteKey> = s.sessions.values().filter(|x| due(x, now)).map(|x| x.key.clone()).collect();
        for key in due {
            let Some(x) = s.sessions.get_mut(&key) else { continue };
            let job = Job { key: key.clone(), gen: x.gen, home: x.home.clone(), path: x.path.clone(), base: x.base.clone(), doc: x.document(), cap: cap.clone(), pending: x.pending.clone() };
            x.inflight = Some(x.gen);
            changed = true;
            if s.worker().tx.send(job).is_err() {
                s.worker = None;
                if let Some(x) = s.sessions.get_mut(&key) {
                    x.inflight = None;
                    x.failed = Some(("the notes writer stopped".into(), now));
                }
            }
        }
        changed
    })
}

fn due(x: &Session, now: Instant) -> bool {
    x.dirty()
        && x.inflight.is_none()
        && x.conflict.is_none()
        && x.read_only.is_none()
        && x.failed.as_ref().is_none_or(|(_, at)| now.duration_since(*at) >= RETRY)
        && (now.duration_since(x.last_change) >= IDLE || x.dirty_since.is_some_and(|d| now.duration_since(d) >= CHECKPOINT))
}

/// Take the writer's answers; wait up to `wait` for one about `key`.
fn drain(s: &mut Service, key: Option<&NoteKey>, wait: Duration) -> bool {
    let mut changed = false;
    let deadline = Instant::now() + wait;
    loop {
        let waiting = key.is_some_and(|k| s.sessions.get(k).is_some_and(|x| x.inflight.is_some()));
        let Some(w) = &s.worker else { return changed };
        let done = if waiting {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return changed;
            }
            match w.rx.recv_timeout(left) {
                Ok(d) => d,
                Err(_) => return changed,
            }
        } else {
            match w.rx.try_recv() {
                Ok(d) => d,
                Err(_) => return changed,
            }
        };
        changed = true;
        if let Some(x) = s.sessions.get_mut(&done.key) {
            x.pending = done.pending;
        }
        settle(s, done.key, done.gen, done.result);
    }
}

fn settle(s: &mut Service, key: NoteKey, gen: u64, result: Result<(CommitAck, Document), NoteError>) {
    let Some(x) = s.sessions.get_mut(&key) else { return };
    x.inflight = None;
    match result {
        Ok((ack, saved)) => {
            x.pending = None;
            x.base = BaseToken { key: key.clone(), sha256: Some(ack.sha256.clone()), revision: ack.revision };
            x.doc.adopt_stamp(&saved);
            x.saved_gen = x.saved_gen.max(gen);
            x.failed = None;
            if !x.dirty() {
                x.dirty_since = None;
            }
            if let Some(op) = x.recovered_op.take() {
                if let Ok(cap) = WriteCap::grant() {
                    let _ = x.home.retire(&cap, &op);
                }
            }
            s.committed.push(Committed { home: x.home.clone(), path: ack.path });
            if x.idle() {
                s.sessions.remove(&key);
            }
        }
        Err(NoteError::Conflict { theirs, .. }) => x.conflict = Some(theirs),
        Err(e) => x.failed = Some((e.to_string(), Instant::now())),
    }
}

/// Save now and say how it went (Cmd+S, closing the last view, quitting).
/// Waits for a save already under way rather than racing it.
pub fn flush(key: &NoteKey) -> Status {
    let cap = match WriteCap::grant() {
        Ok(c) => c,
        Err(e) => return Status::Failed(e.to_string()),
    };
    with(|s| {
        drain(s, Some(key), Duration::from_secs(10));
        let Some(x) = s.sessions.get_mut(key) else { return Status::Saved };
        if x.inflight.is_some() {
            return Status::Saving;
        }
        if x.dirty() && x.conflict.is_none() && x.read_only.is_none() {
            let gen = x.gen;
            let result = x.home.commit_session(&cap, &x.path, &x.base, x.document(), &mut x.pending);
            settle(s, key.clone(), gen, result);
        }
        s.sessions.get(key).map_or(Status::Saved, Session::status)
    })
}

/// Save everything unsaved; what could not be saved is returned.
pub fn flush_all() -> Vec<(NoteKey, String, Status)> {
    let keys: Vec<NoteKey> = with(|s| s.sessions.keys().cloned().collect());
    for k in &keys {
        flush(k);
    }
    unsaved()
}

/// Saves that landed since last asked (the index reads these).
pub fn take_committed() -> Vec<Committed> {
    with(|s| std::mem::take(&mut s.committed))
}

// --- conflicts ---------------------------------------------------------

/// Keep your version: theirs is kept as a checkpoint first, then yours is
/// saved over it.
pub fn keep_mine(key: &NoteKey) -> Result<(), NoteError> {
    let cap = WriteCap::grant()?;
    with(|s| {
        let x = s.sessions.get_mut(key).ok_or(NoteError::NotFound)?;
        let theirs = x.conflict.clone().ok_or(NoteError::NotFound)?;
        x.home.keep_version(&cap, &key.note_id, &theirs)?;
        let rev = Document::parse(&theirs).map(|d| d.revision()).unwrap_or(0);
        x.base = BaseToken { key: key.clone(), sha256: (!theirs.is_empty()).then(|| model::sha256(&theirs)), revision: rev };
        if let Ok(d) = Document::parse(&theirs) {
            x.doc.adopt_stamp(&d);
        }
        x.conflict = None;
        x.bump(Instant::now());
        Ok(())
    })
}

/// Take their version: yours is kept as a checkpoint, then the note shows
/// theirs (one undo step brings yours back).
pub fn take_theirs(key: &NoteKey) -> Result<(), NoteError> {
    let cap = WriteCap::grant()?;
    with(|s| {
        let x = s.sessions.get_mut(key).ok_or(NoteError::NotFound)?;
        let theirs = x.conflict.clone().ok_or(NoteError::NotFound)?;
        let current = x.home.read_file(&x.path)?;
        if current != theirs {
            x.conflict = Some(current.clone());
            return Err(NoteError::Conflict { theirs: current });
        }
        let d = Document::parse(&theirs)?;
        let mine = x.document().to_bytes();
        x.home.keep_version(&cap, &key.note_id, &mine)?;
        x.discard_intents(&cap)?;
        x.base = BaseToken { key: key.clone(), sha256: Some(model::sha256(&theirs)), revision: d.revision() };
        x.read_only = d.deleted_at().map(|_| "In the trash · restore this note to edit it".into());
        x.doc = d.clone();
        x.set_text(Rope::from_str(&d.body), false);
        x.saved_gen = x.gen;
        x.dirty_since = None;
        x.conflict = None;
        x.failed = None;
        Ok(())
    })
}

/// Their version's text, to look at before choosing.
pub fn theirs(key: &NoteKey) -> Option<String> {
    with(|s| s.sessions.get(key)?.conflict.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()))
}

/// Let go of unsaved changes, on purpose: the note goes back to what is
/// on disk. The unsaved text is kept as a checkpoint when the disk takes
/// it, and stays one undo step away while the note is open.
pub fn discard(key: &NoteKey) -> Result<(), NoteError> {
    let cap = WriteCap::grant()?;
    with(|s| {
        drain(s, Some(key), Duration::from_secs(10));
        let x = s.sessions.get_mut(key).ok_or(NoteError::NotFound)?;
        if x.inflight.is_some() {
            return Err(NoteError::Busy);
        }
        let snap = x.home.open(&x.path)?;
        let mine = x.document().to_bytes();
        if let Err(e) = x.home.keep_version(&cap, &key.note_id, &mine) {
            if x.recovered_op.is_some() || x.pending.is_some() {
                return Err(e);
            }
            tracing::warn!("notes: discarded text could not be kept as a checkpoint: {e}");
        }
        x.discard_intents(&cap)?;
        x.base = snap.base;
        x.read_only = snap.doc.deleted_at().map(|_| "In the trash · restore this note to edit it".into());
        x.doc = snap.doc.clone();
        x.set_text(Rope::from_str(&snap.doc.body), false);
        x.saved_gen = x.gen;
        x.dirty_since = None;
        x.conflict = None;
        x.failed = None;
        x.marks.clear();
        if x.views == 0 {
            s.sessions.remove(key);
        }
        Ok(())
    })
}

/// A new note in `home` holding what this one holds now (unsaved text
/// included): Save Copy, when the note itself cannot be saved.
pub fn copy_to(key: &NoteKey, home: &Home) -> Result<PathBuf, NoteError> {
    let cap = WriteCap::grant()?;
    let (mut doc, title) = with(|s| s.sessions.get(key).map(|x| (x.document(), x.title()))).ok_or(NoteError::NotFound)?;
    let mut fresh = Document::new(&model::new_id()?, &format!("{title} (copy)"), true, crate::notes::now());
    if !doc.is_legacy() {
        for src in doc.sources() {
            fresh.push_source(src);
        }
        fresh.set_tags(&doc.tags());
    }
    fresh.body = std::mem::take(&mut doc.body);
    let snap = home.create(&cap, fresh)?;
    with(|s| s.committed.push(Committed { home: home.clone(), path: snap.path.clone() }));
    Ok(snap.path)
}

/// How many views a session has open.
pub fn views(key: &NoteKey) -> usize {
    with(|s| s.sessions.get(key).map_or(0, |x| x.views))
}

// --- captures ----------------------------------------------------------

/// A capture to add: Markdown to append, the source it quotes (when there
/// is one), and a request id so the same capture twice lands once.
#[derive(Clone, Debug)]
pub struct Capture {
    pub request_id: String,
    pub markdown: String,
    pub source: Option<Source>,
}

/// Add a capture to the note at `path`, open or not. The session is the
/// only writer: an open, unsaved note gets it in its buffer; nothing is
/// appended to a file behind anyone's back.
pub fn capture(path: &Path, c: Capture) -> Result<Receipt, NoteError> {
    let cap = WriteCap::grant()?;
    let home = home_of(path, &cap)?;
    let key = open_session(&home, path, &cap)?;
    with(|s| {
        let x = s.sessions.get_mut(&key).ok_or(NoteError::NotFound)?;
        if let Some(why) = &x.read_only {
            return Err(NoteError::Io(std::io::Error::other(why.clone())));
        }
        let receipt = |x: &Session, repeated| Receipt { key: key.clone(), capture_id: c.request_id.clone(), title: x.title(), path: x.path.clone(), repeated };
        if x.marks.iter().any(|m| m.capture_id == c.request_id) {
            return Ok(receipt(x, true));
        }
        let end = x.text.len_chars();
        let sep = match (end, end.checked_sub(1).map(|i| x.text.char(i)), end.checked_sub(2).map(|i| x.text.char(i))) {
            (0, _, _) => "",
            (_, Some('\n'), Some('\n')) => "",
            (_, Some('\n'), _) => "\n",
            _ => "\n\n",
        };
        let mut md = c.markdown.trim_start_matches('\n').to_string();
        // A legacy note has no source records: no markers pointing at none.
        if x.doc.is_legacy() {
            md = md.lines().filter(|l| !(l.starts_with("<!-- nus:source ") && l.ends_with(" -->"))).collect::<Vec<_>>().join("\n");
        }
        if !md.ends_with('\n') {
            md.push('\n');
        }
        let inserted = format!("{sep}{md}");
        let source_id = c.source.as_ref().map(|s| s.id().to_string());
        if let Some(src) = c.source.filter(|_| !x.doc.is_legacy()) {
            // A capture also stores the excerpt in its header. Refuse an
            // unsavable record before changing the note or issuing a receipt.
            let mut proposed = x.doc.clone();
            proposed.push_source(src);
            proposed.stamp_commit(x.base.sha256.as_deref(), crate::notes::now());
            proposed.check_bounds()?;
            proposed.adopt_stamp(&x.doc);
            x.doc = proposed;
        }
        let mut text = x.text.clone();
        text.insert(end, &inserted);
        x.set_text(text, false);
        x.marks.push(Mark { at: Instant::now(), capture_id: c.request_id.clone(), source_id, start: end, end: end + inserted.chars().count(), text: inserted });
        Ok(receipt(x, false))
    })
}

/// Undo one capture: only while its text is exactly as it landed.
pub fn undo_capture(key: &NoteKey, request_id: &str) -> UndoCapture {
    with(|s| {
        let Some(x) = s.sessions.get_mut(key) else { return UndoCapture::Gone };
        let Some(at) = x.marks.iter().position(|m| m.capture_id == request_id) else { return UndoCapture::Gone };
        let m = x.marks[at].clone();
        let intact = m.end <= x.text.len_chars() && x.text.slice(m.start..m.end).to_string() == m.text;
        if !intact {
            return UndoCapture::Edited;
        }
        let mut text = x.text.clone();
        text.remove(m.start..m.end);
        x.set_text(text, false);
        if let Some(id) = &m.source_id {
            x.doc.remove_source(id);
        }
        x.marks.remove(at);
        UndoCapture::Removed
    })
}

/// A new note, saved at once (it exists before anything is typed in it).
pub fn create(home: &Home, title: &str, filed: bool) -> Result<PathBuf, NoteError> {
    let cap = WriteCap::grant()?;
    let doc = Document::new(&model::new_id()?, title, filed, crate::notes::now());
    let snap = home.create(&cap, doc)?;
    with(|s| s.committed.push(Committed { home: home.clone(), path: snap.path.clone() }));
    Ok(snap.path)
}

/// Unsaved drafts a crash left in homes looked at so far.
pub fn drafts() -> Vec<(NoteKey, PathBuf)> {
    with(|s| s.drafts.iter().filter_map(|r| match r {
        Recovered::Draft { key, head, .. } | Recovered::Diverged { key, head, .. } => Some((key.clone(), head.clone())),
        _ => None,
    }).collect())
}

/// Batch migration must skip every window's sessions, including unsaved
/// captures without a view, and pending recovery records.
pub fn held_paths() -> std::collections::HashSet<PathBuf> {
    let mut paths: std::collections::HashSet<_> = drafts().into_iter().map(|(_, p)| p).collect();
    with(|s| paths.extend(s.sessions.values().map(|x| x.path.clone())));
    paths
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) struct Fixture {
        pub dir: tempfile::TempDir,
        pub project: PathBuf,
    }

    pub(crate) fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        // macOS may spell the temporary directory /var or /private/var.
        // Match the resolved parent used by open_session and current_dir.
        let profile = dir.path().canonicalize().unwrap().join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        nus_vault::install_test_key(&profile).unwrap();
        set_profile(&profile);
        with(|s| {
            s.sessions.clear();
            s.drafts.clear();
            s.recovered_homes.clear();
        });
        let project = dir.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        Fixture { dir, project }
    }

    fn new_note(f: &Fixture, body: &str) -> PathBuf {
        let home = project_home(&f.project, &WriteCap::test()).unwrap();
        let path = create(&home, "t", true).unwrap();
        let (mut v, _) = attach(&path).unwrap();
        let t = Rope::from_str(body);
        push(&mut v, &t, false);
        assert_eq!(flush(&v.key), Status::Saved);
        detach(&v);
        path
    }

    fn type_into(v: &mut View, text: &mut Rope, at: usize, s: &str) {
        text.insert(at, s);
        if let Some((merged, _)) = push(v, text, true) {
            *text = merged;
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_drive_and_unc_spellings_keep_the_same_vault_parent() {
        use crate::notes_store::windows_path;
        for (ordinary, extended) in [
            (r"C:\profile\notes", r"\\?\C:\profile\notes"),
            (r"\\server\share\profile\notes", r"\\?\UNC\server\share\profile\notes"),
        ] {
            let (ordinary, extended) = (Path::new(ordinary), Path::new(extended));
            assert_eq!(windows_path(extended), ordinary);
            for (root, alias) in [(ordinary, extended), (extended, ordinary)] {
                assert_eq!(personal_path(root, &alias.join("a.md")).unwrap(), root.join("a.md"));
                assert!(matches!(personal_path(root, &alias.join("sub/a.md")), Err(NoteError::Escape)));
            }
        }
        let volume = Path::new(r"\\?\Volume{example}\profile");
        assert_eq!(windows_path(volume), volume);
    }

    #[cfg(windows)]
    #[test]
    fn windows_personal_head_has_one_session_for_both_path_spellings() {
        let _fixture = fixture();
        let cap = WriteCap::test();
        let home = personal_home(Some(&cap)).unwrap();
        let path = create(&home, "Original", true).unwrap();
        let alias = crate::notes_store::windows_path(&path);
        assert_ne!(path, alias);
        let (first, _) = attach(&path).unwrap();
        let (mut second, _) = attach(&alias).unwrap();
        assert_eq!(first.key, second.key);
        assert_eq!(where_is(&second.key).unwrap().0, path);
        let mut snap = home.open(&path).unwrap();
        snap.doc.body = "Another device".into();
        home.commit(&cap, &path, &snap.base, snap.doc).unwrap();
        refresh_synced(vec![alias]).unwrap();
        assert_eq!(pull(&mut second).unwrap().0.to_string(), "Another device");
        set_title(&first.key, "Updated").unwrap();
        assert_eq!(flush(&first.key), Status::Saved);
        assert_eq!(home.open(&path).unwrap().doc.title(), "Updated");
        detach(&first);
        detach(&second);
    }

    #[test]
    fn refreshed_personal_heads_reach_both_views_and_advance_the_save_base() {
        let _fixture = fixture();
        let cap = WriteCap::test();
        let home = personal_home(Some(&cap)).unwrap();
        let path = create(&home, "Old", true).unwrap();
        let (mut a, _) = attach(&path).unwrap();
        let (mut b, _) = attach(&path).unwrap();
        let old = home.open(&path).unwrap();
        let mut next = old.doc;
        next.body = "Version from another device".into();
        next.set_title("Updated");
        home.commit(&cap, &path, &old.base, next).unwrap();
        refresh_synced(vec![path.clone()]).unwrap();
        for v in [&mut a, &mut b] {
            assert_eq!(pull(v).unwrap().0.to_string(), "Version from another device");
            assert_eq!(v.title, "Updated");
            assert_eq!(status(&v.key), Some(Status::Saved));
            assert!(history_ready(&v.key));
        }
        set_tags(&a.key, &["received".into()]).unwrap();
        assert_eq!(flush(&a.key), Status::Saved);
        assert_eq!(home.open(&path).unwrap().doc.tags(), ["received"]);
        home.trash(&cap, &path, &home.open(&path).unwrap().base).unwrap();
        refresh_synced(vec![path.clone()]).unwrap();
        assert!(matches!(status(&b.key), Some(Status::ReadOnly(_))));
        assert!(history_ready(&b.key));
        assert!(set_title(&a.key, "Do not edit trash").is_err());
        home.restore(&cap, &path, &home.open(&path).unwrap().base).unwrap();
        refresh_synced(vec![path.clone()]).unwrap();
        assert_eq!(status(&a.key), Some(Status::Saved));
        assert!(set_title(&a.key, "Live again").is_ok());
        assert_eq!(flush(&a.key), Status::Saved);
        detach(&a);
        detach(&b);
    }

    #[test]
    fn refresh_leaves_an_unsaved_capture_and_its_original_base_intact() {
        let _fixture = fixture();
        let cap = WriteCap::test();
        let home = personal_home(Some(&cap)).unwrap();
        let path = create(&home, "Original", true).unwrap();
        let key = capture(&path, Capture { request_id: "test".into(), markdown: "Mine".into(), source: None }).unwrap().key;
        assert!(!history_ready(&key));
        assert!(history_busy().contains(&key.note_id));
        let head = home.open(&path).unwrap();
        let mut next = head.doc;
        next.body = "Other".into();
        home.commit(&cap, &path, &head.base, next).unwrap();
        refresh_synced(vec![path.clone()]).unwrap();
        assert_eq!(document(&key).unwrap().body, "Mine\n");
        assert_eq!(flush(&key), Status::Conflict);
        assert!(!history_ready(&key));
        assert_eq!(home.open(&path).unwrap().doc.body, "Other");
        take_theirs(&key).unwrap();
        assert!(history_ready(&key));
    }

    #[test]
    fn splices_find_the_one_change() {
        let a = Rope::from_str("hello world");
        assert_eq!(splice(&a, &Rope::from_str("hello brave world")), Some(Splice { start: 6, old_end: 6, new_end: 12 }));
        assert_eq!(splice(&a, &a), None);
        assert_eq!(splice(&Rope::from_str("aaa"), &Rope::from_str("aaaa")), Some(Splice { start: 3, old_end: 3, new_end: 4 }));
        let sp = splice(&a, &Rope::from_str("hello")).unwrap();
        assert_eq!(sp.map(3), 3);
        assert_eq!(sp.map(9), 5);
    }

    #[test]
    fn two_views_share_text_and_keep_their_own_carets() {
        let f = fixture();
        let path = new_note(&f, "one\n");
        let (mut a, ta) = attach(&path).unwrap();
        let (mut b, tb) = attach(&path).unwrap();
        assert_eq!(a.key, b.key);
        let mut ta = ta;
        type_into(&mut a, &mut ta, 0, "zero ");
        let (tb2, sp) = pull(&mut b).unwrap();
        assert_eq!(tb2.to_string(), "zero one\n");
        // B's caret at the end of "one" moves with the text; one at the
        // very start stays at the start.
        assert_eq!(sp.map(3), 8);
        assert_eq!(sp.map(0), 0);
        assert!(pull(&mut b).is_none());
        drop(tb);
        detach(&a);
        detach(&b);
    }

    #[test]
    fn a_capture_lands_once_and_moves_no_caret() {
        let f = fixture();
        let path = new_note(&f, "body\n");
        let (mut a, _) = attach(&path).unwrap();
        let c = Capture { request_id: "r1".into(), markdown: "> quoted\n".into(), source: None };
        let r = capture(&path, c.clone()).unwrap();
        assert!(!r.repeated);
        assert!(capture(&path, c).unwrap().repeated, "the same request twice lands once");
        let (text, sp) = pull(&mut a).unwrap();
        assert_eq!(text.to_string(), "body\n\n> quoted\n");
        // A caret at the old end stays where it was.
        assert_eq!(sp.map(5), 5);
        detach(&a);
    }

    #[test]
    fn an_oversized_capture_never_reports_success_or_changes_the_destination() {
        let f = fixture();
        let path = new_note(&f, "preserved");
        let (v, _) = attach(&path).unwrap();
        let before = document(&v.key).unwrap();
        let excerpt = "x".repeat(model::MAX_META);
        let src = Source::new(model::Kind::Terminal, &"a".repeat(32), "clip", 0)
            .with("excerpt", serde_json::json!(excerpt));
        let c = Capture { request_id: "large".into(), markdown: excerpt, source: Some(src) };
        assert!(matches!(capture(&path, c), Err(NoteError::Model(ModelError::TooLarge("header")))));
        assert_eq!(document(&v.key).unwrap(), before);
        assert_eq!(status(&v.key), Some(Status::Saved));
        detach(&v);
    }

    #[test]
    fn a_view_typing_over_a_capture_it_has_not_seen_keeps_both() {
        let f = fixture();
        let path = new_note(&f, "abc\n");
        let (mut a, t) = attach(&path).unwrap();
        let mut t = t;
        capture(&path, Capture { request_id: "r".into(), markdown: "CAP".into(), source: None }).unwrap();
        // The view has not pulled yet and types at the start.
        type_into(&mut a, &mut t, 0, "X");
        assert_eq!(t.to_string(), "Xabc\n\nCAP\n");
        assert_eq!(document(&a.key).unwrap().body, "Xabc\n\nCAP\n");
        detach(&a);
    }

    #[test]
    fn undo_is_the_notes_and_undo_capture_respects_edits() {
        let f = fixture();
        let path = new_note(&f, "x\n");
        let (mut a, _) = attach(&path).unwrap();
        let r = capture(&path, Capture { request_id: "r".into(), markdown: "cap".into(), source: None }).unwrap();
        let mut t = pull(&mut a).unwrap().0;
        type_into(&mut a, &mut t, 0, "typed ");
        // The capture's range moved with the typing; still intact.
        assert_eq!(undo_capture(&r.key, "r"), UndoCapture::Removed);
        assert_eq!(document(&a.key).unwrap().body, "typed x\n");
        let r2 = capture(&path, Capture { request_id: "r2".into(), markdown: "two".into(), source: None }).unwrap();
        t = pull(&mut a).unwrap().0;
        let end = t.len_chars();
        type_into(&mut a, &mut t, end - 1, "!");
        assert_eq!(undo_capture(&r2.key, "r2"), UndoCapture::Edited);
        // Plain undo steps back through the note, for every view.
        assert!(undo(&a));
        assert_eq!(pull(&mut a).unwrap().0.to_string(), "typed x\n\ntwo\n");
        detach(&a);
    }

    #[test]
    fn saving_waits_for_the_writer_and_a_stale_answer_cannot_clean_newer_text() {
        let f = fixture();
        let path = new_note(&f, "v1\n");
        let (mut a, t) = attach(&path).unwrap();
        let mut t = t;
        type_into(&mut a, &mut t, 0, "A");
        with(|s| s.sessions.get_mut(&a.key).unwrap().last_change -= IDLE);
        assert!(tend());
        assert_eq!(status(&a.key), Some(Status::Saving));
        // More typing while that save is out.
        type_into(&mut a, &mut t, 0, "B");
        std::thread::sleep(Duration::from_millis(200));
        tend();
        assert!(dirty(&a.key), "the older save must not mark the newer text saved");
        assert_eq!(flush(&a.key), Status::Saved);
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("BAv1\n"));
        detach(&a);
    }

    #[test]
    fn an_outside_edit_is_a_conflict_with_both_kept() {
        let f = fixture();
        let path = new_note(&f, "mine\n");
        let (mut a, t) = attach(&path).unwrap();
        let mut t = t;
        let outside = std::fs::read_to_string(&path).unwrap().replace("mine", "theirs");
        std::fs::write(&path, &outside).unwrap();
        type_into(&mut a, &mut t, 0, "my ");
        assert_eq!(flush(&a.key), Status::Conflict);
        assert!(theirs(&a.key).unwrap().contains("theirs"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), outside, "theirs is untouched");
        keep_mine(&a.key).unwrap();
        assert_eq!(flush(&a.key), Status::Saved);
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("my mine\n"));
        // Theirs was kept as a checkpoint.
        let home = Home::folder(&f.project).unwrap();
        let revs = home.revisions(&a.key.note_id);
        assert!(revs.iter().any(|(_, p)| std::fs::read_to_string(p).unwrap().contains("theirs")));
        detach(&a);
    }

    #[test]
    fn closing_the_last_view_keeps_unsaved_text_saving() {
        let f = fixture();
        let path = new_note(&f, "x\n");
        let (mut a, t) = attach(&path).unwrap();
        let mut t = t;
        type_into(&mut a, &mut t, 0, "late ");
        detach(&a);
        assert_eq!(unsaved().len(), 1, "a dirty session outlives its views");
        assert!(flush_all().is_empty());
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("late x\n"));
        assert!(unsaved().is_empty());
    }

    #[test]
    fn a_crash_draft_comes_back_as_unsaved_text() {
        let f = fixture();
        let path = new_note(&f, "saved\n");
        let home = Home::folder(&f.project).unwrap();
        let snap = home.open(&path).unwrap();
        let mut d = snap.doc.clone();
        d.body = "unsaved\n".into();
        crate::notes_store::faults::at(Some(crate::notes_store::faults::Step::AfterIntent));
        let _ = home.commit(&WriteCap::test(), &path, &snap.base, d);
        with(|s| s.recovered_homes.clear());
        let (a, t) = attach(&path).unwrap();
        assert_eq!(t.to_string(), "unsaved\n");
        assert_eq!(status(&a.key), Some(Status::Recovered));
        assert_eq!(flush(&a.key), Status::Saved);
        assert!(home.recover(&WriteCap::test()).unwrap().is_empty(), "the draft's record retires once saved");
        detach(&a);
    }

    fn interrupted_save(home: &Home, path: &Path, edit: impl FnOnce(&mut Document)) {
        let snap = home.open(path).unwrap();
        let mut doc = snap.doc;
        edit(&mut doc);
        crate::notes_store::faults::at(Some(crate::notes_store::faults::Step::AfterIntent));
        assert!(home.commit(&WriteCap::test(), path, &snap.base, doc).is_err());
        with(|s| s.recovered_homes.clear());
    }

    #[test]
    fn retry_replaces_its_own_draft_and_worker_success_retires_it() {
        use crate::notes_store::faults;
        let _fixture = fixture();
        let cap = WriteCap::test();
        let home = personal_home(Some(&cap)).unwrap();
        let path = create(&home, "original", true).unwrap();
        let (view, _) = attach(&path).unwrap();
        let mut first = None;
        for title in ["attempt one", "attempt two"] {
            set_title(&view.key, title).unwrap();
            faults::at(Some(faults::Step::AfterIntent));
            assert!(matches!(flush(&view.key), Status::Failed(_)));
            let records = home.recover(&cap).unwrap();
            let [Recovered::Draft { op, proposed, .. }] = records.as_slice() else {
                panic!("expected one current draft, found {}", records.len());
            };
            assert_eq!(op, first.get_or_insert_with(|| op.clone()));
            assert_eq!(Document::parse(proposed.as_bytes()).unwrap().title(), title);
        }
        set_title(&view.key, "saved by worker").unwrap();
        with(|s| {
            let x = s.sessions.get_mut(&view.key).unwrap();
            x.failed.as_mut().unwrap().1 -= RETRY;
            x.last_change -= IDLE;
        });
        assert!(tend());
        with(|s| drain(s, Some(&view.key), Duration::from_secs(10)));
        assert_eq!(status(&view.key), Some(Status::Saved));
        assert_eq!(home.open(&path).unwrap().doc.title(), "saved by worker");
        assert!(!home.pending_recovery(&view.key.note_id).unwrap());
        assert!(home.recover(&cap).unwrap().is_empty());
        detach(&view);
    }

    #[test]
    fn discard_after_a_failed_save_preserves_unrelated_drafts_and_requires_a_checkpoint() {
        use crate::notes_store::faults;
        let _fixture = fixture();
        let cap = WriteCap::test();
        let home = personal_home(Some(&cap)).unwrap();
        let path = create(&home, "original", true).unwrap();
        let (view, _) = attach(&path).unwrap();
        interrupted_save(&home, &path, |d| d.set_title("independent proposal"));
        let independent = home.recover(&cap).unwrap();
        set_title(&view.key, "my edit").unwrap();
        faults::at(Some(faults::Step::AfterIntent));
        assert!(matches!(flush(&view.key), Status::Failed(_)));
        faults::writes_fail(Some("revisions"));
        let failed = discard(&view.key);
        faults::writes_fail(None);
        assert!(failed.is_err());
        assert_eq!(home.recover(&cap).unwrap().len(), 2);
        discard(&view.key).unwrap();
        assert_eq!(document(&view.key).unwrap().title(), "original");
        assert_eq!(home.recover(&cap).unwrap(), independent);
        detach(&view);
    }

    #[test]
    fn interrupted_header_only_edit_is_saved_once() {
        let f = fixture();
        let path = new_note(&f, "unchanged\n");
        let home = Home::folder(&f.project).unwrap();
        let before = home.open(&path).unwrap();
        interrupted_save(&home, &path, |d| {
            d.set_title("New name");
            d.set_tags(&["project".into()]);
            d.set_filed(false);
        });
        let (v, t) = attach(&path).unwrap();
        assert_eq!(t.to_string(), before.doc.body);
        assert_eq!(v.title, "New name");
        assert_eq!(status(&v.key), Some(Status::Recovered));
        assert_eq!(flush(&v.key), Status::Saved);
        detach(&v);
        let saved = home.open(&path).unwrap().doc;
        assert_eq!(saved.revision(), before.doc.revision() + 1);
        assert_eq!(saved.title(), "New name");
        assert_eq!(saved.tags(), ["project"]);
        assert!(!saved.filed());
        assert!(home.recover(&WriteCap::test()).unwrap().is_empty());
    }

    #[test]
    fn an_edit_between_home_recovery_and_open_is_never_autosaved_over() {
        let f = fixture();
        let path = new_note(&f, "before");
        let first = new_note(&f, "other");
        let home = Home::folder(&f.project).unwrap();
        interrupted_save(&home, &path, |d| d.body = "local draft".into());
        let (v, _) = attach(&first).unwrap();
        assert!(held_paths().contains(&path));
        detach(&v);
        let mut external = home.open(&path).unwrap().doc;
        external.body = "edited since scan".into();
        std::fs::write(&path, external.to_bytes()).unwrap();
        let (v, _) = attach(&path).unwrap();
        assert_eq!(flush(&v.key), Status::Conflict);
        assert_eq!(home.open(&path).unwrap().doc, external);
        external.body = "edited during review".into();
        std::fs::write(&path, external.to_bytes()).unwrap();
        assert!(matches!(take_theirs(&v.key), Err(NoteError::Conflict { .. })));
        assert!(theirs(&v.key).unwrap().ends_with("edited during review"));
        discard(&v.key).unwrap();
        assert_eq!(document(&v.key).unwrap(), external);
        assert!(home.recover(&WriteCap::test()).unwrap().is_empty());
        detach(&v);
    }

    #[test]
    fn resolving_a_recovered_conflict_preserves_both_headers_and_retires_the_draft() {
        for take_disk in [true, false] {
            let f = fixture();
            let path = new_note(&f, "before");
            let home = Home::folder(&f.project).unwrap();
            interrupted_save(&home, &path, |d| {
                d.set_title("local title");
                d.body = "local body".into();
            });
            let mut external = home.open(&path).unwrap().doc;
            external.set_title("outside title");
            external.body = "outside body".into();
            std::fs::write(&path, external.to_bytes()).unwrap();
            let (v, _) = attach(&path).unwrap();
            assert_eq!(status(&v.key), Some(Status::Conflict));
            assert_eq!(v.title, "local title");
            let (chosen, other) = if take_disk {
                take_theirs(&v.key).unwrap();
                ("outside", "local")
            } else {
                keep_mine(&v.key).unwrap();
                ("local", "outside")
            };
            assert_eq!(flush(&v.key), Status::Saved);
            detach(&v);
            let saved = home.open(&path).unwrap().doc;
            assert_eq!(saved.title(), format!("{chosen} title"));
            assert_eq!(saved.body, format!("{chosen} body"));
            assert!(home.revisions(&v.key.note_id).iter().any(|(_, p)| {
                let d = home.open(p).unwrap().doc;
                d.title() == format!("{other} title") && d.body == format!("{other} body")
            }));
            assert!(home.recover(&WriteCap::test()).unwrap().is_empty());
        }
    }

    #[test]
    fn a_duplicate_id_never_redirects_a_capture_into_the_open_file() {
        let f = fixture();
        let path = new_note(&f, "first");
        let (v, _) = attach(&path).unwrap();
        let other = path.with_file_name("duplicate.md");
        std::fs::copy(&path, &other).unwrap();
        let c = Capture { request_id: "abc".into(), markdown: "second".into(), source: None };
        assert!(matches!(capture(&other, c), Err(NoteError::Duplicate(_))));
        assert_eq!(document(&v.key).unwrap().body, "first");
        assert!(!dirty(&v.key));
        detach(&v);
    }

    #[test]
    fn a_newer_note_can_close_but_cannot_be_ticked_or_filed() {
        let f = fixture();
        let path = new_note(&f, "- [ ] task\n");
        let home = Home::folder(&f.project).unwrap();
        let mut newer = home.open(&path).unwrap().doc;
        newer.meta["nus"]["schema"] = serde_json::json!(model::SCHEMA + 1);
        std::fs::write(&path, newer.to_bytes()).unwrap();
        let (v, text) = attach(&path).unwrap();
        let line = text.len_lines() - 2;
        assert!(status(&v.key).unwrap().can_close());
        assert!(matches!(toggle_task(&path, line, "- [ ] task"), Err(NoteError::ReadOnly)));
        assert!(set_filed(&v.key, true).is_err());
        assert!(!dirty(&v.key));
        assert_eq!(views(&v.key), 1);
        detach(&v);
        assert!(status(&v.key).is_none());
        assert_eq!(std::fs::read(&path).unwrap(), newer.to_bytes());
    }

    #[test]
    fn a_copied_project_gets_its_own_home() {
        let f = fixture();
        let a = project_home(&f.project, &WriteCap::test()).unwrap();
        let copy = f.dir.path().join("copy");
        std::fs::create_dir_all(copy.join(".nus/notes/.state")).unwrap();
        std::fs::copy(a.root.join(".state/home.json"), copy.join(".nus/notes/.state/home.json")).unwrap();
        let b = project_home(&copy, &WriteCap::test()).unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(registered().len(), 2);
        // Moving a project keeps its identity.
        let moved = f.dir.path().join("moved");
        std::fs::rename(&copy, &moved).unwrap();
        let c = project_home(&moved, &WriteCap::test()).unwrap();
        assert_eq!(c.id, b.id);
        assert_eq!(registered().iter().filter(|r| r.home_id == b.id).count(), 1);
    }

    #[test]
    fn titles_follow_the_first_line_until_set() {
        let f = fixture();
        let path = new_note(&f, "");
        let (mut a, t) = attach(&path).unwrap();
        let mut t = t;
        type_into(&mut a, &mut t, 0, "# Resize notes\n");
        assert_eq!(a.title, "t");
        set_title(&a.key, "").unwrap();
        pull(&mut a);
        assert_eq!(a.title, "Resize notes");
        detach(&a);
    }
}
