//! Personal reading in the EXISTING Home-based library and native reader.
//! Existing serialized Entry/Article files remain readable. No second library.
#[path = "library_store.rs"]
pub(crate) mod store;
#[path = "library_access.rs"]
mod access;
#[path = "library_menu.rs"]
mod menu;
#[path = "library_form.rs"]
mod form;
pub(crate) use menu::MenuAction;

const DEFAULT_READING_SOURCE: &str = "https://cbassuarez.com/nus.dev/";
use std::{collections::BTreeMap, path::{Path, PathBuf}, time::Instant};
use nus_render::{Rect, Scene, text::Style};
use crate::{app::{App, Pane}, home::HomePane, reader::{Article, Reader, Block}};
pub use store::Entry;
use store::{Position, Store, MAX_TEXT};
use crate::reader::interaction::{Hit as TextHit, Picture};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Add, Field(u8), SaveDraft, CancelDraft,
    Search, Filter(u8), Row(String), Back, More, Original, Finished, Archive,
    Refresh, Remove, ConfirmRemove, CancelRemove, Undo, Find, Copy,
    Smaller, Larger, Link(String), Code(usize),
    /// The detail column beside the list (wide panes only).
    Detail(Detail),
}
/// What the item in the detail column can be asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail { Reading, Pin, Copy, Keyword, Folder(String), Note(PathBuf), Open, Original, Forget }
/// Lenses past the four reading ones: items with a keyword, with a saved
/// copy, and one per collection from COLLECTIONS on.
pub const KEYWORDS: u8 = 4;
pub const COPIES: u8 = 5;
pub const PINNED: u8 = 6;
pub const COLLECTIONS: u8 = 16;
#[derive(Default)]
pub struct Ui {
    pub draft: Option<form::Draft>,
    pub hits: Vec<(Rect, Hit)>,
    pub focus: Option<Hit>,
    pub filter: u8,
    pub confirm: bool,
    pub remove_target: Option<(String, u64)>,
    pub selected: Option<String>,
    pub reveal: bool,
    pub size: f32,
    /// Wide enough for the detail column: a click selects before it opens.
    pub wide: bool,
    /// The notes citing the selected item, as of a notes generation.
    pub cited: Option<(String, u64, Vec<crate::notes_index::Hit>)>,
}
pub struct Library {
    pub entries: BTreeMap<String, Entry>,
    loaded: bool,
    defaults_ready: bool,
    defaults_retry: Option<Instant>,
    defaults_error: Option<String>,
    pending: Vec<Pending>,
    dirty: BTreeMap<String, (Instant, Position)>,
    store: Store,
    last_scan: Instant,
    serial: u64,
    /// Counts every change to `entries`: views derived from them redo
    /// their work only when it moves (keep_side.rs).
    gen: u64,
    scan: Option<(u64, std::sync::mpsc::Receiver<ScanResult>)>,
    /// A saved sidebar can contain thousands of links that have not yet
    /// reached the individual library records. Outlives the import dialog.
    pub(crate) filing: Option<crate::work::Task<std::io::Result<Vec<Entry>>>>,
    pub status: String,
    undo: Option<(String, u64)>,
    pub(crate) access_ids: BTreeMap<String, u64>,
    pub(crate) access_map: BTreeMap<u64, Hit>,
}
type ScanResult = std::io::Result<(BTreeMap<String, Entry>, Vec<String>)>;
struct Pending {
    tab: u64, right: bool, request: i32, entry: String, ticket: String,
    source: String, container: Option<String>, since: Instant,
    shared: std::rc::Weak<std::cell::RefCell<crate::browser::Shared>>,
    verified: Option<(Article, f64, String)>,
}
pub struct Reading {
    pub id: String,
    pub reader: Reader,
    resume: Option<Position>,
    version: String,
    available: bool,
    pub note: String,
}
impl Default for Library {
    fn default() -> Self {
        Self { entries: BTreeMap::new(), loaded: false, defaults_ready: false,
            defaults_retry: None, defaults_error: None, pending: vec![], dirty: BTreeMap::new(),
            store: Store::new(PathBuf::from("profile/library")), last_scan: crate::clock::now(), serial: 0, gen: 0, scan: None,
            filing: None, status: String::new(), undo: None, access_ids: BTreeMap::new(), access_map: BTreeMap::new() }
    }
}
impl Library {
    /// A scan already in flight can contain the state before a pull. Drop
    /// its receiver and defer sidebar derivation until the fresh scan lands.
    pub(crate) fn reload_after_pull(&mut self) {
        self.scan = None;
        self.loaded = false;
        self.reload();
    }

    /// The scan worker owns no App, browser or renderer, and never writes.
    pub fn reload(&mut self) {
        if crate::private::enabled() || self.scan.is_some() { return; }
        if !self.defaults_ready && self.defaults_retry.is_none_or(|at| crate::clock::since(at).as_secs() >= 2) {
            match self.store.seed_links_once(1, &[(DEFAULT_READING_SOURCE, "nus.dev")], crate::journal::now()) {
                Ok(entries) => {
                    self.defaults_ready = true;
                    self.defaults_retry = None;
                    if self.defaults_error.as_ref().is_some_and(|e| *e == self.status) { self.status.clear(); }
                    self.defaults_error = None;
                    for e in entries { self.remember(e); }
                },
                Err(e) => {
                    let message = format!("Could not initialize the starting link: {e}. Your saved items are unchanged.");
                    self.status = message.clone(); self.defaults_error = Some(message);
                    self.defaults_retry = Some(crate::clock::now());
                },
            }
        }
        let store=self.store.clone();let (tx,rx)=std::sync::mpsc::sync_channel(1);
        match std::thread::Builder::new().name("nus-library-scan".into()).spawn(move || {let _=tx.send(store.list());}) {
            Ok(_)=>{self.scan=Some((self.serial,rx));if !self.loaded && self.status.is_empty(){self.status="Loading reading list…".into();}},
            Err(e)=>self.status=format!("Could not start the library scan: {e}"),
        }
        self.last_scan=crate::clock::now();
    }
    fn scan_ready(&mut self)->bool {
        let Some((serial,rx))=&self.scan else{return false;};
        let serial=*serial;
        let result=match rx.try_recv(){
            Ok(value)=>value,
            Err(std::sync::mpsc::TryRecvError::Empty)=>return false,
            Err(_)=>Err(std::io::Error::other("Library scan stopped unexpectedly")),
        };
        self.scan=None;self.last_scan=crate::clock::now();
        // A save/refresh/state mutation happened after this scan started. Do
        // not publish its older view over acknowledged writes; retry later.
        if serial!=self.serial{return false;}
        match result {
            Ok((mut entries,errors))=>{
                for (key,(_,pos)) in &self.dirty {
                    if let Some(e)=entries.get_mut(key).filter(|e|!e.deleted){
                        e.progress=pos.fraction;e.anchor=pos.quote.clone();e.position=Some(pos.clone());
                    }
                }
                let changed=!self.loaded||entries!=self.entries||!errors.is_empty();
                if changed{self.gen=self.gen.wrapping_add(1);}
                self.entries=entries;self.loaded=true;
                if !errors.is_empty(){self.status=format!("{} unreadable record(s); original files left untouched. {}",errors.len(),errors[0]);}
                else if self.status=="Loading reading list…"{self.status.clear();}
                changed
            },
            Err(e)=>{self.status=format!("Could not read the library; previous view retained: {e}");true},
        }
    }
    pub(crate) fn ensure(&mut self) { if !self.loaded || !self.defaults_ready { self.reload(); } }
    pub(crate) fn store(&self) -> &Store { &self.store }
    /// The live item for a source in a container, found by its tidied address.
    pub(crate) fn kept(&self, source: &str, container: &Option<String>) -> Option<&Entry> {
        let canon = crate::keep::canon(source);
        self.entries.values().find(|e| !e.deleted && &e.container == container && (e.source == source || crate::keep::canon(&e.source) == canon))
    }
    pub(crate) fn remember(&mut self, e: Entry) { self.serial=self.serial.wrapping_add(1);self.gen=self.gen.wrapping_add(1);self.entries.insert(e.id.clone(), e); }
    pub(crate) fn generation(&self) -> u64 { self.gen }
    pub(crate) fn is_loaded(&self) -> bool { self.loaded }
    pub(crate) fn flush(&mut self, force: bool) {
        if crate::private::enabled() { return; }
        let dirty = std::mem::take(&mut self.dirty);
        for (key, (since, p)) in dirty {
            if !force && crate::clock::since(since).as_secs_f32() < 0.75 { self.dirty.insert(key, (since, p)); continue; }
            match self.store.progress(&key, &p) {
                Ok(e) => self.remember(e),
                Err(e) => {
                    self.status = format!("Reading position was not saved: {e}");
                    // A removed or refreshed record must not be resurrected by
                    // a reader still showing an older copy. I/O failures retry.
                    let stale = self.store.read(&key).ok().is_some_and(|e| e.deleted || e.snapshot.as_ref().is_some_and(|h| h != &p.snapshot));
                    if !stale { self.dirty.insert(key, (crate::clock::now(), p)); }
                },
            }
        }
    }
}
impl Drop for Library { fn drop(&mut self) { self.flush(true); } }
pub(crate) fn container(name: &str) -> Option<String> { (name != crate::containers::PERSONAL).then(|| name.to_string()) }
fn reading_action_available(source: &str, available: bool, hit: &Hit) -> bool {
    let web=url::Url::parse(source).is_ok_and(|u|matches!(u.scheme(),"http"|"https") && u.username().is_empty() && u.password().is_none());
    match hit {
        Hit::Original=>web || source.starts_with("file:"),
        Hit::Refresh=>web,
        Hit::Find|Hit::Copy|Hit::Smaller|Hit::Larger=>available,
        _=>true,
    }
}
fn capture_failure_message(reason: &str) -> &'static str {
    if reason.contains("changed") || reason.contains("closed") || reason.contains("reloaded") {
        "The page changed before it could be saved. Keep the original open and try again."
    } else if reason.contains("in time") {
        "The page took too long to respond. Let it finish loading, then try again."
    } else if reason.contains("no readable article") {
        "This page could not be saved as an article. You can still open the saved link."
    } else if reason.contains("budget") || reason.contains("limit") || reason.contains("Too many") {
        "This page is too large to save for offline reading. You can still open the saved link."
    } else {
        "An offline copy could not be saved. Open the original and try again."
    }
}
fn hex_png(hex: &str) -> Result<(u32, u32, Vec<u8>), String> {
    if hex.len() > 131072 || hex.len() % 2 != 0 { return Err("Image exceeds the saved-image budget".into()); }
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| hex.get(i..i+2).and_then(|s| u8::from_str_radix(s, 16).ok()).ok_or("Invalid image encoding".to_string())).collect::<Result<_,_>>()?;
    if bytes.len() < 33 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" { return Err("Invalid PNG".into()); }
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if w == 0 || h == 0 || w > 2048 || h > 2048 || u64::from(w) * u64::from(h) > 1_048_576 { return Err("Image dimensions exceed the saved-image budget".into()); }
    Ok((w, h, bytes))
}

impl App {
    fn library_home(&self) -> Option<&HomePane> {
        match self.tabs.get(self.active)?.focused_ref() { Pane::Home(h) if h.library => Some(h), _ => None }
    }
    fn library_home_mut(&mut self) -> Option<&mut HomePane> {
        match self.tabs.get_mut(self.active)?.focused() { Pane::Home(h) if h.library => Some(h), _ => None }
    }
    pub(crate) fn library_over(&self, x: f32, y: f32) -> bool {
        self.tabs.get(self.active).is_some_and(|t| std::iter::once(&t.left).chain(t.right.as_ref()).any(|p| matches!(p, Pane::Home(h) if h.library && h.rect.contains(x,y))))
    }
    fn library_focus_at(&mut self, x: f32, y: f32) -> bool {
        let Some(t) = self.tabs.get_mut(self.active) else { return false; };
        for right in [false, true] {
            let p = if right { t.right.as_ref() } else { Some(&t.left) };
            if matches!(p, Some(Pane::Home(h)) if h.library && h.rect.contains(x,y)) { t.focus_right = right; return true; }
        }
        false
    }
    fn library_message(&mut self, text: impl Into<String>) {
        self.library.status = text.into();
        if self.library_home().is_none() { let text = self.library.status.clone(); self.notice(nus_render::text::icons::BOOK, "Library", text); }
        self.dirty = true;
    }
    pub(crate) fn open_library(&mut self) {
        if crate::private::enabled() { return; }
        self.library.ensure();
        for (i,t) in self.tabs.iter().enumerate() {
            let right = if matches!(&t.left, Pane::Home(h) if h.library) { Some(false) }
                else if matches!(&t.right, Some(Pane::Home(h)) if h.library) { Some(true) } else { None };
            if let Some(right) = right { self.tabs[i].focus_right = right; self.activate(i); return; }
        }
        let mut h = HomePane::new(); h.library = true; h.library_ui.focus = Some(Hit::Search);
        let mut tab = self.make_tab(Pane::Home(h), None); tab.name = Some("Kept".into());
        let at = self.add_tab(tab); self.activate(at); self.layout(); self.dirty = true;
    }
    pub(crate) fn save_reading(&mut self) { self.save_reading_mode(false, None); }
    pub(crate) fn refresh_reading(&mut self) { self.save_reading_mode(true, None); }
    /// A kept item's copy, taken from its page open in front; it stays off
    /// the reading list unless it was on it.
    pub(crate) fn copy_kept(&mut self, id: &str) { self.save_reading_mode(true, Some(id.to_string())); }
    fn save_reading_mode(&mut self, refresh: bool, requested: Option<String>) {
        if crate::private::enabled() { self.library_message("Reading is not saved from an incognito window."); return; }
        self.library.ensure();
        if self.library.pending.len() >= 4 { self.library_message("Four pages are already being saved. Try again after one finishes."); return; }
        // Refresh from a saved copy only uses an already-open matching source.
        // It never opens the network behind the user's back.
        let reading = requested.or_else(|| self.library_home().and_then(|h| h.reading.as_ref()).map(|r| r.id.clone()));
        let saved_entry = if refresh {
            match reading.as_ref().map(|id| self.library.store.read(id)).transpose() {
                Ok(e) if e.as_ref().is_none_or(|e| !e.deleted) => e,
                _ => { self.library_message("This reading item is no longer available. Refresh was not started."); return; },
            }
        } else { None };
        let target = if refresh {
            saved_entry.as_ref().and_then(|e| {
                self.tabs.iter().enumerate().find_map(|(i,t)| [(false,Some(&t.left)),(true,t.right.as_ref())].into_iter().find_map(|(right,p)| match p {
                    Some(Pane::Web(w)) if w.tab.shared.borrow().url == e.source && container(&w.container) == e.container => Some((i,right)), _ => None,
                }))
            })
        } else { None };
        if refresh && reading.is_some() && target.is_none() {
            self.library_message("Open the original first, then refresh from its open page. The saved copy is unchanged."); return;
        }
        let (i, right) = target.unwrap_or_else(|| (self.active, self.tabs.get(self.active).is_some_and(|t| t.focus_right && t.right.is_some())));
        let Some(t) = self.tabs.get(i) else { return; };
        let pane = if right { t.right.as_ref().unwrap_or(&t.left) } else { &t.left };
        let (source, title, context, direct) = match pane {
            Pane::Web(w) => {
                let s = w.tab.shared.borrow();
                if !url::Url::parse(&s.url).ok().is_some_and(|u| matches!(u.scheme(),"http"|"https"|"file") && u.username().is_empty() && u.password().is_none()) {
                    drop(s);
                    self.library_message("Only web pages and local text files can be saved for reading."); return;
                }
                (s.url.clone(), if s.title.is_empty() { s.url.clone() } else { s.title.clone() }, container(&w.container), None)
            },
            Pane::Editor(editor) => {
                let Some(b) = editor.buf() else { return; };
                if b.text.len_bytes() > MAX_TEXT { self.library_message("This file exceeds the 2 MiB reading limit."); return; }
                let title = editor.title(); let text = b.text.to_string();
                let source = b.path.as_ref().map(|p| format!("file:{}",p.display())).unwrap_or_else(|| format!("note:{}",store::id(&text)));
                (source, title.clone(), None, Some(Article { title, blocks: vec![Block::Pre(text)], ..Default::default() }))
            },
            _ => { self.library_message("Open a page or text file, then Save to reading list."); return; },
        };
        let tab_id = t.id;
        // Refresh an existing id without calling Save: an explicit Save may
        // restore a tombstone, whereas Refresh must never resurrect one.
        let saved = if let Some(e) = saved_entry {
            if e.source != source || e.container != context {
                self.library_message("The source changed before refresh. The saved copy is unchanged."); return;
            }
            Ok((e, false))
        } else { self.library.store.save_link(&source, &title, context.clone(), crate::journal::now()) };
        let (e, created) = match saved { Ok(v) => v, Err(e) => { tracing::info!("reading link save failed: {e}"); self.library_message("Could not add this item to your library. Please try again."); return; } };
        // A page kept with ⌘D joins the reading list here, and gets its copy.
        let (e, created) = if !refresh && e.reading == Some(false) {
            match self.library.store.update(&e.id, |e| e.reading = Some(true)) {
                Ok(e) => (e, true),
                Err(e) => { tracing::info!("reading role failed: {e}"); self.library_message("Could not add this item to your reading list. Please try again."); return; },
            }
        } else { (e, created) };
        self.library.remember(e.clone());
        if !created && !refresh { self.library_message("Already in your library."); return; }
        let e = match self.library.store.start_capture(&e.id) { Ok(e) => e, Err(e) => { tracing::info!("reading capture start failed: {e}"); self.library_message("Your link is saved. Keep the original open, then choose Refresh saved copy in the command palette to retry."); return; } };
        let ticket = e.capture.clone().unwrap();
        self.library.remember(e.clone());
        if let Some(article) = direct { self.library_finish(&e.id, &ticket, article, "Text file"); return; }
        let Some(Pane::Web(w)) = self.tabs.get(i).and_then(|t| if right { t.right.as_ref() } else { Some(&t.left) }) else { return; };
        let expr = format!("({})({},({}))", include_str!("../assets/library/capture.js"), serde_json::to_string(&ticket).unwrap(), crate::reader::EXTRACT_JS);
        let request = w.tab.eval_reply(&expr);
        let shared = std::rc::Rc::downgrade(&w.tab.shared);
        self.library.pending.push(Pending { tab: tab_id, right, request, entry: e.id, ticket, source,
            container: context, since: crate::clock::now(), shared, verified: None });
        self.library_message("Link saved. Preparing an offline copy from this page; no additional image requests.");
    }
    fn library_finish(&mut self, key: &str, ticket: &str, article: Article, note: &str) {
        let result = serde_json::to_vec(&article).map_err(std::io::Error::other).and_then(|bytes| self.library.store.commit(key,ticket,&bytes,&article.title,article.words(),note));
        match result {
            Ok(e) => { self.library.remember(e); self.library_message("Saved copy is available offline. Missing images, if any, are identified in the article."); },
            Err(e) => { tracing::info!("reading save failed: {e}"); self.library_message("Could not save the offline copy. Your link and any previous copy are safe. Try again."); },
        }
    }
    fn library_fail(&mut self, p: &Pending, reason: &str) {
        if let Some(shared) = p.shared.upgrade() { shared.borrow_mut().replies.retain(|(id,_)| *id != p.request); }
        tracing::info!("reading capture stopped: {reason}");
        let message=capture_failure_message(reason);
        if let Ok(e) = self.library.store.capture_failed(&p.entry,&p.ticket,message) { self.library.remember(e); }
        self.library_message(format!("{message} Your link and any previous copy are safe."));
    }
    pub(crate) fn poll_library(&mut self) {
        if crate::private::enabled() { return; }
        // Kept items lead the palette and the address field from the start:
        // one load, then the usual rescans while the list is open.
        if !self.library.loaded { self.library.ensure(); }
        self.kept_words.tick(&self.library.store, &self.library.entries);
        self.sync_kept_side();
        self.library.flush(false);
        if self.library.scan_ready() {
            let removed=self.library_home().and_then(|h|h.reading.as_ref()).is_some_and(|r|self.library.entries.get(&r.id).is_none_or(|e|e.deleted));
            if removed{if let Some(h)=self.library_home_mut(){h.reading=None;h.library_ui.confirm=false;}}
            self.dirty=true;
        }
        if self.library_home().is_some() && crate::clock::since(self.library.last_scan).as_secs()>=2 {
            self.library.reload();
        }
        for mut p in std::mem::take(&mut self.library.pending) {
            let source = self.tabs.iter().find(|t|t.id == p.tab).and_then(|t| if p.right {t.right.as_ref()} else {Some(&t.left)}).and_then(|pane|match pane {
                Pane::Web(w) if w.tab.shared.borrow().url == p.source && container(&w.container) == p.container
                    && p.shared.upgrade().is_some_and(|s| std::rc::Rc::ptr_eq(&s,&w.tab.shared)) => Some(&w.tab), _ => None,
            });
            let Some(source) = source else { self.library_fail(&p,"source page changed, moved, or closed"); continue; };
            let Some(reply) = source.take_reply(p.request) else {
                if crate::clock::since(p.since).as_secs() >= 10 { self.library_fail(&p,"page did not return a bounded article in time"); }
                else { self.library.pending.push(p); }
                continue;
            };
            let parsed = reply.pointer("/result/value").and_then(|v|v.as_str()).filter(|s|s.len() <= MAX_TEXT).and_then(|s|serde_json::from_str::<serde_json::Value>(s).ok());
            let Some(v) = parsed else { self.library_fail(&p,"page returned no readable article or exceeded the inspection limit"); continue; };
            if v["url"].as_str() != Some(p.source.as_str()) { self.library_fail(&p,"document address changed"); continue; }
            if let Some((article, epoch, note)) = p.verified.take() {
                if v["epoch"].as_f64() != Some(epoch) { self.library_fail(&p,"document was reloaded during capture"); continue; }
                self.library_finish(&p.entry,&p.ticket,article,&note);
                continue;
            }
            if v["token"].as_str() != Some(p.ticket.as_str()) || v["schema"].as_u64() != Some(1) { self.library_fail(&p,"capture identity did not match"); continue; }
            let Some(epoch) = v["epoch"].as_f64().filter(|n|n.is_finite()) else { self.library_fail(&p,"missing document identity"); continue; };
            let article = capture_article(&v);
            let (article,note) = match article { Ok(v) => v, Err(e) => { self.library_fail(&p,&e); continue; } };
            // A second read confirms a same-URL reload did not race extraction.
            p.request = source.eval_reply("JSON.stringify({url:location.href,epoch:performance.timeOrigin})");
            p.verified = Some((article,epoch,note));
            self.library.pending.push(p);
        }
    }
    pub(crate) fn library_rows(&self, input: &str) -> Vec<Entry> {
        let filter = self.library_home().map(|h|h.library_ui.filter).unwrap_or(0);
        self.library_rows_for(input,filter)
    }
    fn library_rows_for(&self,input:&str,filter:u8)->Vec<Entry> {
        let q = input.trim().to_lowercase();
        // Keep the old explicit `archive` search as a compatibility alias.
        let archived = q == "archive" || q.starts_with("archive ");
        let q = if archived {q.strip_prefix("archive").unwrap().trim()} else {q.as_str()};
        let words: Vec<_> = q.split_whitespace().collect();
        let collections = self.library_collections();
        // What the saved copies said (keep_index.rs), beside titles and addresses.
        let said = self.kept_words.search(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        let mut rows: Vec<_> = self.library.entries.values().filter(|e| !e.deleted && match if archived {3} else {filter} {
            // Kept but not for reading: only ALL (and the kept lenses) list it.
            0 => e.reading != Some(false) && !e.archived && !e.finished, 1 => true, 2 => e.reading != Some(false) && !e.archived && e.finished,
            KEYWORDS => !e.keyword.is_empty(), COPIES => e.snapshot.is_some(), PINNED => e.pin.is_some(),
            n if n >= COLLECTIONS => collections.get((n - COLLECTIONS) as usize).is_some_and(|c| e.collections.contains(c)),
            _ => e.archived,
        }).filter(|e| { let text = format!("{} {} {} {}",e.title,e.source,e.keyword,e.extra.get("user_notes").and_then(|v|v.as_str()).unwrap_or("")).to_lowercase(); words.iter().all(|w|text.contains(w)) || said.contains(&e.id) }).cloned().collect();
        rows.sort_by(|a,b| {
            let ongoing = |e:&Entry| filter == 0 && e.progress > 0.0 && !e.finished;
            ongoing(b).cmp(&ongoing(a)).then_with(||b.saved.cmp(&a.saved)).then_with(||a.id.cmp(&b.id))
        });
        rows
    }
    /// Every collection a live item sits in, by name.
    pub(crate) fn library_collections(&self) -> Vec<String> {
        let mut names: Vec<String> = self.library.entries.values().filter(|e| !e.deleted).flat_map(|e| e.collections.iter().cloned()).collect();
        names.sort_by_key(|n| n.to_lowercase()); names.dedup();
        names.truncate((u8::MAX - COLLECTIONS) as usize);
        names
    }
    /// A lens's name in the row of controls.
    fn library_lens_name(&self, filter: u8) -> String {
        match filter {
            0 => "To read".into(), 1 => "All".into(), 2 => "Finished".into(), 3 => "Archived".into(),
            KEYWORDS => "Keywords".into(), COPIES => "Copies".into(), PINNED => "Pinned".into(),
            n => self.library_collections().get(n.saturating_sub(COLLECTIONS) as usize).cloned().unwrap_or_default(),
        }
    }
    /// A reading item's saved copy as it is now (its hash), while the item
    /// is in the list: notes check a citation against it.
    pub(crate) fn reading_snapshot(&mut self, key: &str) -> Option<Option<String>> {
        self.library.ensure();
        self.library.store.read(key).ok().filter(|e| !e.deleted).map(|e| e.snapshot)
    }
    pub(crate) fn read_saved(&mut self,key:&str) {
        self.read_saved_mode(key, true);
    }
    fn read_saved_mode(&mut self, key: &str, allow_link: bool) {
        if crate::private::enabled() { return; }
        self.library.flush(true);
        self.library.ensure();
        let e = match self.library.store.read(key) { Ok(e) if !e.deleted => e, _ => { self.library_message("This reading item is no longer available."); return; } };
        let loaded = self.library.store.article(&e).and_then(|(bytes,hash)| serde_json::from_slice::<Article>(&bytes).map(|a|(a,hash)).map_err(std::io::Error::other));
        let (article,version,available,note) = match loaded {
            Err(ref err) if allow_link && store::link_only_fallback(&e, err.kind())
                && reading_action_available(&e.source, false, &Hit::Original) => {
                    self.library.remember(e.clone());
                    self.open_reading_source(&e);
                    return;
                },
            Ok((a,h)) => (a,h,true,if e.note.is_empty(){"Saved copy · available offline".into()}else{format!("Saved copy · {}",e.note)}),
            Err(err) => (Article{title:e.title.clone(),..Default::default()},String::new(),false,{tracing::info!("reading copy unavailable: {err}");if e.source.starts_with("note:"){"Saved text is unavailable.".into()}else{"Saved text is unavailable. Open the original from Reading options.".into()}}),
        };
        let mut article=article;article.title=e.title.clone();
        if !e.source.starts_with("note:"){if let Some(notes)=e.extra.get("user_notes").and_then(|v|v.as_str()).filter(|s|!s.is_empty()){article.blocks.insert(0,Block::Quote(notes.into()));}}
        let mut reader = Reader::new(article); reader.saved.offline = true;
        let image_note = self.library_pictures(&mut reader);
        let resume = e.position.clone().or_else(|| (!e.anchor.is_empty() || e.progress > 0.0).then(||Position{quote:e.anchor.clone(),fraction:e.progress,..Default::default()}));
        self.library.remember(e.clone()); self.open_library();
        if let Some(h) = self.library_home_mut() {
            h.reading = Some(Reading{id:e.id,reader,resume,version,available,note:format!("{note}{image_note}")});
            h.library_ui.confirm = false; h.library_ui.remove_target = None;
            h.library_ui.focus = Some(Hit::Back);
        }
        self.dirty = true;
    }
    fn library_pictures(&mut self, reader:&mut Reader)->String {
        let mut missing=0; let mut pixels=0u64;
        for b in &reader.article.blocks {
            let Block::Image(_,src)=b else {continue;};
            if reader.saved.pictures.contains_key(src){continue;}
            let Some(hex)=src.strip_prefix("nus-png:") else {missing+=1;continue;};
            let result=(|| -> Result<Picture,String> {
                let (w,h,bytes)=hex_png(hex)?;
                if pixels+u64::from(w)*u64::from(h)>2_097_152{return Err("Image budget".into());}
                let mut decoder=png::Decoder::new(std::io::Cursor::new(bytes));
                decoder.set_limits(png::Limits{bytes:8*1024*1024});
                decoder.set_transformations(png::Transformations::EXPAND|png::Transformations::STRIP_16);
                let mut png=decoder.read_info().map_err(|e|e.to_string())?;
                let mut data=vec![0u8;png.output_buffer_size()];
                let info=png.next_frame(&mut data).map_err(|e|e.to_string())?;
                if info.width!=w||info.height!=h{return Err("Image dimensions changed".into());}
                let data=&data[..info.buffer_size()]; let mut bgra=Vec::with_capacity(w as usize*h as usize*4);
                match info.color_type {
                    png::ColorType::Rgba=>for p in data.chunks_exact(4){bgra.extend_from_slice(&[p[2],p[1],p[0],p[3]]);},
                    png::ColorType::Rgb=>for p in data.chunks_exact(3){bgra.extend_from_slice(&[p[2],p[1],p[0],255]);},
                    png::ColorType::Grayscale=>for &p in data{bgra.extend_from_slice(&[p,p,p,255]);},
                    png::ColorType::GrayscaleAlpha=>for p in data.chunks_exact(2){bgra.extend_from_slice(&[p[0],p[0],p[0],p[1]]);},
                    _=>return Err("Unsupported PNG".into()),
                }
                if bgra.len()!=w as usize*h as usize*4{return Err("Invalid image length".into());}
                let texture=self.device.create_texture(&wgpu::TextureDescriptor{label:Some("saved library image"),size:wgpu::Extent3d{width:w,height:h,depth_or_array_layers:1},mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format:wgpu::TextureFormat::Bgra8Unorm,usage:wgpu::TextureUsages::TEXTURE_BINDING|wgpu::TextureUsages::COPY_DST,view_formats:&[]});
                self.gpu.queue.write_texture(wgpu::TexelCopyTextureInfo{texture:&texture,mip_level:0,origin:wgpu::Origin3d::ZERO,aspect:wgpu::TextureAspect::All},&bgra,wgpu::TexelCopyBufferLayout{offset:0,bytes_per_row:Some(w*4),rows_per_image:Some(h)},wgpu::Extent3d{width:w,height:h,depth_or_array_layers:1});
                pixels+=u64::from(w)*u64::from(h);
                Ok(Picture{width:w,height:h,texture:(self.bind_texture)(&texture)})
            })();
            match result{Ok(p)=>{reader.saved.pictures.insert(src.clone(),p);},Err(_)=>missing+=1}
        }
        if missing>0{format!(" · {missing} image(s) unavailable offline")}else{String::new()}
    }
    /// A kept item's own place: its page in its container, or its file.
    pub(crate) fn open_kept_entry(&mut self,e:&Entry) { self.open_reading_source(e); }
    fn open_reading_source(&mut self,e:&Entry) {
        if let Ok(url)=url::Url::parse(&e.source) {
            if matches!(url.scheme(),"http"|"https") && url.username().is_empty() && url.password().is_none() {
                let name=e.container.as_deref().unwrap_or(crate::containers::PERSONAL);
                if !self.containers.iter().any(|c|c.name==name) {self.library_message("The source browser container is unavailable. No other sign-in context was substituted.");return;}
                if let Some(w)=self.new_web_pane_in(url.as_str(),name){let tab=self.make_tab(Pane::Web(w),None);let at = self.add_tab(tab);self.activate(at);self.layout();}
                return;
            }
            if url.scheme()=="file" && e.source.starts_with("file://") {if let Ok(path)=url.to_file_path(){self.open_file(&path,false);return;}}
        }
        if let Some(path)=e.source.strip_prefix("file:"){self.open_file(Path::new(path),false);}
        else{self.library_message("The original is not a permitted web page or local file.");}
    }
    pub(crate) fn library_commit(&mut self) {
        let Some(h)=self.library_home() else{return;};
        let rows=self.library_rows_for(&h.input,h.library_ui.filter);
        let key=h.library_ui.selected.clone().filter(|id|rows.iter().any(|e|&e.id==id)).or_else(||rows.get(h.sel.saturating_sub(1)).map(|e|e.id.clone()));
        if let Some(key)=key{self.read_saved(&key);}
    }
    fn library_copy(&mut self,text:String) {
        if text.is_empty(){self.library_message("Select text first, or use a code block’s Copy button.");return;}
        match arboard::Clipboard::new().and_then(|mut cb|cb.set_text(text)) {Ok(())=>self.library_message("Copied."),Err(e)=>self.library_message(format!("Could not copy: {e}"))}
    }
    pub(crate) fn library_action(&mut self,hit:Hit) {
        if crate::private::enabled() { return; }
        if self.library_form_action(&hit){return;}
        if hit != Hit::ConfirmRemove { self.library.flush(true); }
        let id=self.library_home().and_then(|h|h.reading.as_ref()).map(|r|r.id.clone());
        let e=id.as_ref().and_then(|id|self.library.store.read(id).ok()).filter(|e| !e.deleted);
        if matches!(hit,Hit::Original|Hit::Refresh|Hit::Find|Hit::Copy|Hit::Smaller|Hit::Larger) {
            if let Some(reading)=self.library_home().and_then(|h|h.reading.as_ref()) {
                if !reading_action_available(e.as_ref().map(|e|e.source.as_str()).unwrap_or(""),reading.available,&hit){return;}
            }
        }
        match hit {
            Hit::Add|Hit::Field(_)|Hit::SaveDraft|Hit::CancelDraft=>{},
            Hit::Row(id)=>self.read_saved(&id),
            Hit::Search=>{if let Some(h)=self.library_home_mut(){h.library_ui.focus=Some(Hit::Search);}},
            Hit::Filter(filter)=>{if let Some(h)=self.library_home_mut(){h.library_ui.filter=filter;h.library_ui.selected=None;h.library_scroll=0.0;h.sel=0;h.library_ui.focus=Some(Hit::Filter(filter));}},
            Hit::Back=>{if let Some(h)=self.library_home_mut(){h.reading=None;h.library_ui.confirm=false;h.library_ui.remove_target=None;h.library_ui.focus=Some(Hit::Search);}},
            Hit::More=>if let Some(id)=id {
                let at=self.library_context_anchor(&id);
                self.library_context_menu(&id,at);
            },
            Hit::Original=>if let Some(e)=e{self.open_reading_source(&e);},
            Hit::Refresh=>self.refresh_reading(),
            Hit::Finished|Hit::Archive=>if let Some(e)=e{
                let result=self.library.store.state(&e.id,if hit==Hit::Finished{Some(!e.finished)}else{None},if hit==Hit::Archive{Some(!e.archived)}else{None});
                match result{Ok(e)=>{self.library.remember(e);self.library_message("Reading state saved.");},Err(e)=>self.library_message(format!("State was not saved: {e}"))}
            },
            Hit::Remove=>if let Some(e)=e {if let Some(h)=self.library_home_mut(){
                h.library_ui.remove_target=Some((e.id,e.revision));
                h.library_ui.confirm=true;h.library_ui.focus=Some(Hit::CancelRemove);
                if let Some(r)=h.reading.as_mut(){r.reader.saved.find=None;r.reader.saved.found=None;}
            }},
            Hit::CancelRemove=>{if let Some(h)=self.library_home_mut(){h.library_ui.confirm=false;h.library_ui.remove_target=None;h.library_ui.focus=Some(Hit::Remove);}},
            Hit::ConfirmRemove=>{
                let target=self.library_home().filter(|h|h.library_ui.confirm)
                    .and_then(|h|h.library_ui.remove_target.clone());
                if let Some((id,revision))=target {self.library_remove_revision(&id,revision);}
            },
            Hit::Undo=>if let Some((id,rev))=self.library.undo.clone(){match self.library.store.undo_remove(&id,rev){Ok(e)=>{self.library.remember(e);self.library.undo=None;self.library_message("Restored to the reading list.");},Err(e)=>self.library_message(format!("Undo failed: {e}"))}},
            Hit::Find=>if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){r.reader.saved.find.get_or_insert_with(String::new);h.library_ui.focus=Some(Hit::Find);}},
            Hit::Copy=>{let text=self.library_home().and_then(|h|h.reading.as_ref()).map(|r|r.reader.reading_selected_text()).unwrap_or_default();self.library_copy(text);},
            Hit::Smaller|Hit::Larger=>if let Some(h)=self.library_home_mut(){h.library_ui.size=((if h.library_ui.size==0.0{1.0}else{h.library_ui.size})+if hit==Hit::Larger{0.1}else{-0.1}).clamp(0.8,1.8);},
            Hit::Code(index)=>{let text=self.library_home().and_then(|h|h.reading.as_ref()).and_then(|r|r.reader.saved.code.get(&index)).cloned().unwrap_or_default();self.library_copy(text);},
            Hit::Link(url)=>if let Some(mut e)=e{e.source=url;self.open_reading_source(&e);},
            Hit::Detail(d)=>self.library_detail(d),
        }
        self.dirty=true;
    }
}

impl App {
    pub(crate) fn library_zoom_key(&mut self,ev:&crate::app::KeyIn)->bool {
        if !self.library_home().is_some_and(|h| h.reading.as_ref().is_some_and(|r|r.available)) {return false;}
        self.library_key(ev)
    }
    pub(crate) fn library_key(&mut self,ev:&crate::app::KeyIn)->bool {
        use winit::keyboard::{Key,NamedKey};
        if ev.state!=winit::event::ElementState::Pressed || self.library_home().is_none(){return false;}
        if self.library_form_key(ev){return true;}
        let modifiers=self.mods;
        let command=if cfg!(target_os="macos"){modifiers.super_key()}else{modifiers.control_key()};
        let character=match &ev.logical_key{Key::Character(s)=>s.to_lowercase(),_=>String::new()};
        let reading=self.library_home().is_some_and(|h|h.reading.is_some());
        // Confirmation owns unmodified input. Its initial focus is Cancel,
        // so repeated Enter cannot turn an accidental double-press into removal.
        if self.library_home().is_some_and(|h|h.library_ui.confirm) {
            if command||modifiers.control_key()||modifiers.super_key()||modifiers.alt_key(){return false;}
            match &ev.logical_key {
                Key::Named(NamedKey::Escape)=>self.library_action(Hit::CancelRemove),
                Key::Named(NamedKey::Tab)=>{if let Some(h)=self.library_home_mut(){h.library_ui.focus=Some(if h.library_ui.focus==Some(Hit::ConfirmRemove){Hit::CancelRemove}else{Hit::ConfirmRemove});}},
                Key::Named(NamedKey::Enter)=>{let hit=self.library_home().and_then(|h|h.library_ui.focus.clone());self.library_action(if hit==Some(Hit::ConfirmRemove){Hit::ConfirmRemove}else{Hit::CancelRemove});},
                _=>{},
            }
            self.dirty=true;return true;
        }
        // Do not steal app/window/browser chords except the reader's own.
        if command && !modifiers.alt_key() {
            if character=="f" {self.library_action(if reading{Hit::Find}else{Hit::Search});return true;}
            if reading && matches!(character.as_str(),"+"|"="|"-"|"0") {
                if character=="0" {if let Some(h)=self.library_home_mut(){h.library_ui.size=1.0;}self.dirty=true;}
                else {self.library_action(if character=="-"{Hit::Smaller}else{Hit::Larger});}
                return true;
            }
        }
        let find_focused=self.library_home().is_some_and(|h|h.reading.is_some() && h.library_ui.focus==Some(Hit::Find));
        if find_focused {
            if matches!(&ev.logical_key,Key::Named(NamedKey::Escape)) {
                if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){r.reader.saved.find=None;r.reader.saved.found=None;}h.library_ui.focus=Some(Hit::Back);}
                self.dirty=true;return true;
            }
            if matches!(&ev.logical_key,Key::Named(NamedKey::Enter)) {
                if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){r.reader.reading_find(!modifiers.shift_key());}}
                self.library_record_position();self.dirty=true;return true;
            }
            if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){
                let q=r.reader.saved.find.get_or_insert_with(String::new);
                let took=crate::field::edit(q,ev,modifiers,2000);
                if took.taken(){if took.changed(){r.reader.saved.found=None;r.reader.reading_find(true);}self.dirty=true;return true;}
            }}
        }
        if reading && command && !modifiers.alt_key() {
            if character=="c"{self.library_action(Hit::Copy);return true;}
            if character=="a"{if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){r.reader.reading_select_all();}}self.dirty=true;return true;}
        }
        if !reading && command && !modifiers.alt_key() && matches!(character.as_str(),"a"|"c"|"v"|"x") {
            if let Some(h)=self.library_home_mut(){let took=crate::field::edit(&mut h.input,ev,modifiers,2000);if took.taken(){if took.changed(){h.library_ui.selected=None;h.sel=0;h.library_scroll=0.0;}h.library_ui.focus=Some(Hit::Search);self.dirty=true;return true;}}
        }
        if command||modifiers.control_key()||modifiers.super_key()||modifiers.alt_key(){return false;}
        if matches!(&ev.logical_key,Key::Named(NamedKey::Tab)) {
            if let Some(h)=self.library_home_mut(){
                let controls:Vec<_>=h.library_ui.hits.iter().map(|(_,hit)|hit.clone()).collect();
                if !controls.is_empty(){let at=h.library_ui.focus.as_ref().and_then(|f|controls.iter().position(|v|v==f));
                    let next=if modifiers.shift_key(){at.unwrap_or(0).checked_sub(1).unwrap_or(controls.len()-1)}else{at.map(|i|(i+1)%controls.len()).unwrap_or(0)};
                    h.library_ui.focus=Some(controls[next].clone());
                }
            }
            self.dirty=true;return true;
        }
        if matches!(&ev.logical_key,Key::Named(NamedKey::Enter)) {
            let hit=self.library_home().and_then(|h|h.library_ui.focus.clone());
            match hit{Some(Hit::Search)|None if !reading=>self.library_commit(),Some(Hit::Search)|None=>{},Some(hit)=>self.library_action(hit)}
            return true;
        }
        if self.library_home().is_some_and(|h|h.library_ui.confirm) {
            if matches!(&ev.logical_key,Key::Named(NamedKey::Escape)){self.library_action(Hit::CancelRemove);}
            return true;
        }
        if reading {
            let page=self.library_home().and_then(|h|h.reading.as_ref()).and_then(|r|r.reader.saved.viewport).map(|r|r.h*0.8).unwrap_or(200.0);
            match &ev.logical_key {
                Key::Named(NamedKey::Escape)=>self.library_action(Hit::Back),
                Key::Named(NamedKey::ArrowDown)=>self.library_scroll(-48.0*self.scale),
                Key::Named(NamedKey::ArrowUp)=>self.library_scroll(48.0*self.scale),
                Key::Named(NamedKey::Space)=>self.library_scroll(if modifiers.shift_key(){page}else{-page}),
                Key::Named(NamedKey::PageDown)=>self.library_scroll(-page),
                Key::Named(NamedKey::PageUp)=>self.library_scroll(page),
                Key::Named(NamedKey::Home)=>self.library_scroll(f32::MAX),
                Key::Named(NamedKey::End)=>self.library_scroll(-f32::MAX),
                Key::Named(NamedKey::ArrowLeft|NamedKey::ArrowRight)=>{
                    let right=matches!(&ev.logical_key,Key::Named(NamedKey::ArrowRight));
                    let scale=self.scale;
                    if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){
                        if modifiers.shift_key(){r.reader.reading_move_caret(right,true);}else{
                            r.reader.saved.horizontal=(r.reader.saved.horizontal+if right{48.0*scale}else{-48.0*scale}).clamp(0.0,r.reader.saved.horizontal_max);
                        }
                    }}
                    self.dirty=true;
                },
                _=>{},
            }
            return true;
        }
        if matches!(&ev.logical_key,Key::Named(NamedKey::ArrowDown|NamedKey::ArrowUp)) {
            let (query,filter,selected)=self.library_home().map(|h|(h.input.clone(),h.library_ui.filter,h.library_ui.selected.clone())).unwrap();
            let rows=self.library_rows_for(&query,filter);
            let down=matches!(&ev.logical_key,Key::Named(NamedKey::ArrowDown));
            let at=selected.as_ref().and_then(|id|rows.iter().position(|e|&e.id==id));
            let next=if down{at.map(|i|(i+1).min(rows.len().saturating_sub(1))).unwrap_or(0)}else{at.unwrap_or(0).saturating_sub(1)};
            if let Some(e)=rows.get(next){if let Some(h)=self.library_home_mut(){h.library_ui.selected=Some(e.id.clone());h.library_ui.focus=Some(Hit::Row(e.id.clone()));h.library_ui.reveal=true;h.sel=next+1;}}
            self.dirty=true;return true;
        }
        if matches!(&ev.logical_key,Key::Named(NamedKey::Escape)) {
            if let Some(h)=self.library_home_mut(){h.input.clear();h.sel=0;h.library_ui.selected=None;h.library_scroll=0.0;h.library_ui.focus=Some(Hit::Search);}
            self.dirty=true;return true;
        }
        if let Some(h)=self.library_home_mut(){
            let took=crate::field::edit(&mut h.input,ev,modifiers,2000);
            if took.taken(){if took.changed(){h.sel=0;h.library_ui.selected=None;h.library_scroll=0.0;}h.library_ui.focus=Some(Hit::Search);self.dirty=true;return true;}
        }
        false
    }
    fn library_record_position(&mut self) {
        let position=self.library_home().and_then(|h|h.reading.as_ref()).filter(|r|r.available).and_then(|r|r.reader.reading_position(&r.version).map(|p|(r.id.clone(),p)));
        if let Some((id,p))=position {
            if let Some(e)=self.library.entries.get_mut(&id){e.progress=p.fraction;e.anchor=p.quote.clone();e.position=Some(p.clone());}
            self.library.dirty.insert(id,(crate::clock::now(),p));
        }
    }
    pub(crate) fn library_scroll(&mut self,dy:f32) {
        if !dy.is_finite(){return;}
        if let Some(h)=self.library_home_mut(){
            if let Some(r)=h.reading.as_mut(){let height=r.reader.saved.viewport.map(|p|p.h).unwrap_or(h.rect.h);let max=(r.reader.height-height).max(0.0);r.reader.scroll=(r.reader.scroll-dy).clamp(0.0,max);}
            else{h.library_scroll=(h.library_scroll-dy).clamp(0.0,h.library_reach);h.library_ui.reveal=false;}
        }
        self.library_record_position();self.dirty=true;
    }
    pub(crate) fn library_wheel(&mut self,x:f32,y:f32,dx:f32,dy:f32)->bool {
        if !self.library_focus_at(x,y){return false;}
        if self.mods.shift_key()||dx.abs()>dy.abs(){
            let delta=if self.mods.shift_key() && dx.abs()<1.0{dy}else{dx};
            if delta.is_finite(){if let Some(h)=self.library_home_mut(){if let Some(r)=h.reading.as_mut(){r.reader.saved.horizontal=(r.reader.saved.horizontal-delta).clamp(0.0,r.reader.saved.horizontal_max);}}}
            self.dirty=true;
        }else{self.library_scroll(dy);}
        true
    }
    pub(crate) fn library_click(&mut self,x:f32,y:f32)->bool {
        if !self.library_focus_at(x,y){return false;}
        let hit=self.library_home().and_then(|h|h.library_ui.hits.iter().find(|(r,_)|r.contains(x,y))).map(|(_,h)|h.clone());
        if let Some(hit)=hit {
            // With the detail column beside the list, a click selects; a
            // second click on the selected row (or OPEN) opens it.
            let select_only=matches!(&hit,Hit::Row(id) if self.library_home().is_some_and(|h|h.library_ui.wide && h.reading.is_none() && h.library_ui.selected.as_ref()!=Some(id)));
            if let Some(h)=self.library_home_mut(){h.library_ui.focus=Some(hit.clone());if let Hit::Row(id)=&hit{h.library_ui.selected=Some(id.clone());}}
            if select_only{self.dirty=true;return true;}
            self.library_action(hit);return true;
        }
        if self.library_home().is_some_and(|h|h.library_ui.confirm){return true;}
        let fonts=&self.fonts;
        if let Some(t)=self.tabs.get_mut(self.active){if let Pane::Home(h)=t.focused(){if let Some(r)=h.reading.as_mut(){
            if r.reader.saved.viewport.is_some_and(|r|r.contains(x,y)) {
                if let Some(point)=r.reader.reading_point(fonts,x,y){r.reader.saved.selection=Some((point,point));r.reader.saved.dragging=true;h.library_ui.focus=None;}
            }
        }}}
        self.dirty=true;true
    }
    pub(crate) fn library_mouse(&mut self,button:winit::event::MouseButton,state:winit::event::ElementState,x:f32,y:f32)->bool {
        if button==winit::event::MouseButton::Right && state==winit::event::ElementState::Pressed {
            return self.library_context_at(x,y);
        }
        if button!=winit::event::MouseButton::Left{return false;}
        if state==winit::event::ElementState::Pressed{return self.library_click(x,y);}
        let mut dragged=false;
        for t in &mut self.tabs{for p in std::iter::once(&mut t.left).chain(t.right.as_mut()){
            if let Pane::Home(h)=p{if let Some(r)=h.reading.as_mut(){dragged|=r.reader.saved.dragging;r.reader.saved.dragging=false;}}
        }}
        dragged
    }
    pub(crate) fn library_pointer(&mut self,x:f32,y:f32)->bool {
        let fonts=&self.fonts;
        let Some(t)=self.tabs.get_mut(self.active) else{return false;};
        let Pane::Home(h)=t.focused() else{return false;};
        let Some(r)=h.reading.as_mut() else{return false;};
        if !r.reader.saved.dragging{return false;}
        if let Some(point)=r.reader.reading_point(fonts,x,y){let start=r.reader.saved.selection.map(|(a,_)|a).unwrap_or(point);r.reader.saved.selection=Some((start,point));}
        self.dirty=true;true
    }
    pub(crate) fn library_label(&self,hit:&Hit)->String {
        let e=self.library_home().and_then(|h|h.reading.as_ref()).and_then(|r|self.library.entries.get(&r.id));
        match hit {
            Hit::Add=>"Add item".into(),Hit::Field(0)=>"Title".into(),Hit::Field(1)=>"Link or file path".into(),Hit::Field(_)=>"Text / personal notes".into(),Hit::SaveDraft=>"Save".into(),Hit::CancelDraft=>"Cancel".into(),
            Hit::Search=>"Search titles, addresses, keywords and saved copies".into(),Hit::Filter(f)=>self.library_lens_name(*f),
            Hit::Detail(d)=>match d{Detail::Reading=>"To read".into(),Detail::Pin=>"Pin to the sidebar".into(),Detail::Copy=>"Keep a copy".into(),Detail::Keyword=>"Keyword".into(),Detail::Folder(n)=>format!("In folder {n}"),Detail::Note(p)=>format!("Open note {}",p.file_stem().map(|s|s.to_string_lossy().to_string()).unwrap_or_default()),Detail::Open=>"Open".into(),Detail::Original=>"Open original".into(),Detail::Forget=>"Forget".into()},
            Hit::Row(id)=>self.library.entries.get(id).map(|e|format!("Open saved {}",e.title)).unwrap_or_else(||"Open saved article".into()),
            Hit::Back=>"Library".into(),Hit::More=>"Reading options".into(),Hit::Original=>"Open original".into(),Hit::Finished=>if e.is_some_and(|e|e.finished){"Mark unfinished"}else{"Mark finished"}.into(),
            Hit::Archive=>if e.is_some_and(|e|e.archived){"Unarchive"}else{"Archive"}.into(),Hit::Refresh=>"Refresh saved copy".into(),Hit::Remove=>"Remove…".into(),Hit::ConfirmRemove=>"Confirm removal".into(),Hit::CancelRemove=>"Keep article".into(),Hit::Undo=>"Undo removal".into(),Hit::Find=>"Find in article".into(),Hit::Copy=>"Copy selection".into(),Hit::Smaller=>"A−".into(),Hit::Larger=>"A+".into(),Hit::Link(u)=>format!("Open link: {u}"),Hit::Code(_)=>"Copy code or table".into(),
        }
    }
    pub(crate) fn reading_actions(&self)->Vec<(String,Hit)> {
        let Some(reading)=self.library_home().and_then(|h|h.reading.as_ref()) else{return vec![];};
        let source=self.library.entries.get(&reading.id).map(|e|e.source.as_str()).unwrap_or("");
        [Hit::Original,Hit::Finished,Hit::Archive,Hit::Find,Hit::Copy,Hit::Smaller,Hit::Larger,Hit::Refresh,Hit::Remove].into_iter()
            .filter(|hit|reading_action_available(source,reading.available,hit))
            .map(|hit|(self.library_label(&hit),hit)).collect()
    }
    fn library_controls(&mut self,scene:&mut Scene,h:&mut HomePane,controls:&[(Hit,String)],top:f32)->f32 {
        self.library_controls_in(scene,h,controls,top,None)
    }
    /// Controls in a row that wraps, between `span`'s edges when given.
    fn library_controls_in(&mut self,scene:&mut Scene,h:&mut HomePane,controls:&[(Hit,String)],top:f32,span:Option<(f32,f32)>)->f32 {
        let r=h.rect;let scale=self.scale;let px=|v:f32|v*scale;let gap=px(8.0);let width=px(760.0).min((r.w-px(40.0)).max(1.0));let left=if h.reading.is_some(){r.x+px(16.0)}else{r.x+(r.w-width)/2.0};let right=if h.reading.is_some(){r.right()-px(16.0)}else{left+width};
        let (left,right)=span.unwrap_or((left,right));let mut x=left;let mut y=top;
        let label=self.label();let ink=self.theme.ink;let dim=self.theme.dim;
        for (hit,text) in controls {
            let width=(self.fonts.measure(label,text)+px(20.0)).min((right-left).max(1.0));
            if x>left && x+width>right{y+=px(44.0);x=left;}
            let cell=Rect::new(x,y,width,px(40.0));
            let focused=h.library_ui.focus.as_ref()==Some(hit);let selected=matches!(hit,Hit::Filter(f) if *f==h.library_ui.filter);
            if cell.contains(self.mouse.0,self.mouse.1){scene.rect(cell,self.theme.tint);}
            if selected{scene.hline(cell.x+px(8.0),cell.bottom()-px(3.0),(cell.w-px(16.0)).max(0.0),px(2.0),self.surface.signal);}
            if focused{scene.outline(cell,px(1.5),self.surface.signal);}
            let primary=matches!(hit,Hit::Add|Hit::SaveDraft);
            if primary{scene.outline(cell,px(1.0),self.surface.signal);}
            let text=self.fit(label,text,(width-px(12.0)).max(1.0));
            self.fonts.draw(scene,Style{color:if primary{self.surface.signal}else if selected||focused{ink}else{dim},..label},x+px(8.0),y+px(26.0),&text);
            let clipped=cell.intersect(&r);if clipped.w>0.0&&clipped.h>0.0{h.library_ui.hits.push((clipped,hit.clone()));}
            x+=width+gap;
        }
        y+px(48.0)
    }
    pub(crate) fn draw_library(&mut self,scene:&mut Scene,h:&mut HomePane) {
        let outer=scene.clip();let r=h.rect;let scale=self.scale;let px=|v:f32|v*scale;
        let ink=self.theme.ink;let dim=self.theme.dim;let paper=self.paper();let label=self.label();
        scene.layer(Some(r));self.pane_ground(scene,r,paper);h.hits.clear();h.keys.clear();h.library_ui.hits.clear();
        if h.library_ui.draft.is_some(){self.draw_library_form(scene,h);scene.layer(outer);return;}
        if h.library_ui.size==0.0{h.library_ui.size=1.0;}
        let current=h.reading.as_ref().and_then(|rd|self.library.entries.get(&rd.id)).cloned();
        let mut y=r.y+px(12.0);
        if h.reading.is_some() {
            let controls=if h.library_ui.confirm {
                vec![(Hit::CancelRemove,"Keep article".into()),(Hit::ConfirmRemove,"Remove".into())]
            } else {
                let mut controls=vec![(Hit::Back,"← Library".into())];
                if h.reading.as_ref().is_some_and(|reading|reading.available){controls.push((Hit::Find,"Find".into()));}
                controls.push((Hit::More,"•••".into()));controls
            };
            y=self.library_controls(scene,h,&controls,y);
            let reading=h.reading.as_mut().unwrap();
            let newer=reading.available && current.as_ref().is_some_and(|e|e.snapshot.as_ref().is_some_and(|hash|hash!=&reading.version));
            // A compact source line belongs to the article; implementation details
            // and every secondary action do not belong above its first paragraph.
            let note=if h.library_ui.confirm {"Remove this article from your library? You can undo this.".to_string()}
                else if newer {"A newer copy is ready. Reopen this article to read it.".into()}
                else if !reading.available {reading.note.clone()}
                else {String::new()};
            if !note.is_empty(){for line in crate::reader::wrap(&self.fonts,label,&note,(r.w-px(40.0)).max(1.0)){self.fonts.draw(scene,Style{color:dim,..label},r.x+px(20.0),y+px(14.0),&line);y+=px(19.0);}}
            if let Some(q)=reading.reader.saved.find.as_ref(){
                let search=Rect::new(r.x+px(16.0),y,(r.w-px(32.0)).max(1.0),px(40.0));
                scene.outline(search,px(1.0),self.surface.signal);
                let text=self.fit(label,format!("Find: {q}  · Enter next / Shift+Enter previous"),(search.w-px(16.0)).max(1.0));
                self.fonts.draw(scene,label,search.x+px(8.0),search.y+px(26.0),&text);
                if h.library_ui.focus==Some(Hit::Find) {
                    let width=self.fonts.measure(label,&format!("Find: {q}")).min(search.w-px(18.0));
                    self.draw_line_caret(scene,search.x+px(8.0)+width,search.y+px(26.0),label.px,1.0,self.last_key);
                }
                h.library_ui.hits.push((search.intersect(&r),Hit::Find));y+=px(48.0);
            }
            let body_top=(y+px(6.0)).min(r.bottom());
            let body=Rect::new(r.x,body_top,r.w,(r.bottom()-body_top-px(32.0)).max(0.0));
            if reading.available && body.h>0.0 {
                let f=self.reader_fonts();let rs=scale*h.library_ui.size;
                let width=crate::reader::column_width(body.w,rs);
                let font_key=[f.serif,f.serif_italic,f.mono,f.mono_strong];
                let reflow=reading.reader.laid_for!=(width,rs)||reading.reader.saved.font_key!=Some(font_key);
                let anchor=reading.resume.take().or_else(||if reflow{reading.reader.reading_position(&reading.version)}else{None});
                reading.reader.layout(&self.fonts,&f,width,rs,ink);
                reading.reader.saved.viewport=Some(body);reading.reader.saved.scale=rs;
                if let Some(p)=anchor{if !reading.reader.restore_reading_position(&p,&reading.version){reading.note="Saved copy · reading position restored approximately".into();}}
                let ground=self.pane_paper_of(paper);
                reading.reader.draw(scene,&mut self.fonts,&f,body,rs,ink,dim,ground,self.surface.signal);
                if h.library_ui.focus.is_none() && !h.library_ui.confirm && reading.reader.saved.find.is_none() {
                    if let Some((_, end))=reading.reader.saved.selection.filter(|(a,b)|a!=b) {
                        if let Some((_,rect,style))=reading.reader.saved.drawn.iter().find(|(line,_,_)|*line==end.line) {
                            if let Some(prefix)=reading.reader.lines.get(end.line).and_then(|line|line.text.get(..end.byte)) {
                                let x=rect.x+self.fonts.measure(*style,prefix);
                                let baseline=rect.y+style.px*1.05;
                                scene.layer(Some(body));
                                self.draw_selection_edge(scene,x,baseline,style.px,1.0,self.last_key);
                            }
                        }
                    }
                }
                scene.layer(Some(r));
                if !h.library_ui.confirm{for (rect,hit) in &reading.reader.saved.hits{h.library_ui.hits.push((*rect,match hit{TextHit::Link(u)=>Hit::Link(u.clone()),TextHit::Code(i)=>Hit::Code(*i)}));}}
            }else{
                let title=self.fit(self.ui_strong(),&reading.reader.article.title,(body.w-px(40.0)).max(1.0));
                self.fonts.draw(scene,self.ui_strong(),body.x+px(20.0),body.y+px(34.0),&title);
            }
            let max=(reading.reader.height-body.h).max(1.0);
            let progress=(reading.reader.scroll/max).clamp(0.0,1.0);
            scene.hline(r.x,body.y-px(2.0),r.w*progress,px(2.0),self.surface.signal);
            let source=current.as_ref().map(|e|url::Url::parse(&e.source).ok().and_then(|u|u.host_str().map(str::to_owned)).unwrap_or_else(||"Saved text".into())).unwrap_or_default();
            let status=if !self.library.status.is_empty(){self.library.status.clone()}else if reading.note.contains("unavailable offline"){reading.note.clone()}else if reading.available{format!("{} · {} min left · available offline",source,((reading.reader.article.words() as f32*(1.0-progress))/220.0).ceil() as usize)}else{source};
            let footer=self.fit(label,&status,(r.w-px(40.0)).max(1.0));
            self.fonts.draw(scene,Style{color:dim,..label},r.x+px(20.0),r.bottom()-px(12.0),&footer);
            h.library_ui.hits.retain(|(r,_)|r.w>0.0&&r.h>0.0);
            scene.layer(outer);return;
        }
        // Wide enough: the list, and beside it the item in hand.
        let wide=r.w>=px(1080.0);
        h.library_ui.wide=wide;
        let detail_w=if wide{px(340.0)}else{0.0};
        let gap=if wide{px(36.0)}else{0.0};
        let width=if wide{px(700.0).min(r.w-px(40.0)-detail_w-gap).max(1.0)}else{px(760.0).min((r.w-px(40.0)).max(1.0))};
        let x=r.x+(r.w-width-gap-detail_w)/2.0;
        let top=y;
        let wm=Style{font:self.f.wordmark,px:px(36.0),color:ink,tracking:0.0};
        let title=self.fit(wm,"Kept",width);
        self.fonts.draw(scene,wm,x,y+px(40.0),&title);y+=px(66.0);
        let key=if cfg!(target_os="macos"){"⌘D"}else{"Ctrl+D"};
        for line in crate::reader::wrap(&self.fonts,label,&format!("Everything you kept. To read is one view of it; {key} on a page adds to it."),width){self.fonts.draw(scene,Style{color:dim,..label},x,y,&line);y+=px(20.0);}
        let mut controls=vec![(Hit::Add,"+ Add item".to_string())];
        let mut lenses=vec![0u8,1,2,3,PINNED,KEYWORDS,COPIES];
        lenses.extend((0..self.library_collections().len()).map(|i|COLLECTIONS+i as u8));
        for f in lenses {
            let n=self.library_rows_for("",f).len();
            // The kept lenses show once there is something in them.
            if n==0 && f>=KEYWORDS && h.library_ui.filter!=f {continue;}
            controls.push((Hit::Filter(f),format!("{} {n}",self.library_lens_name(f))));
        }
        y=self.library_controls_in(scene,h,&controls,y+px(8.0),Some((x,x+width)));
        let search=Rect::new(x,y,width,px(44.0));
        scene.hline(search.x,search.bottom()-px(3.0),search.w,px(1.0),if h.library_ui.focus==Some(Hit::Search){self.surface.signal}else{dim});
        let text=self.fit(label,if h.input.is_empty(){"Search titles, addresses, keywords and what pages said"}else{&h.input},(width-px(20.0)).max(1.0));
        self.fonts.draw(scene,Style{color:if h.input.is_empty(){dim}else{ink},..label},x+px(10.0),y+px(28.0),&text);
        if h.library_ui.focus==Some(Hit::Search) {
            let width=if h.input.is_empty(){0.0}else{self.fonts.measure(label,&text)};
            self.draw_line_caret(scene,x+px(10.0)+width,y+px(28.0),label.px,1.0,self.last_key);
        }
        h.library_ui.hits.push((search.intersect(&r),Hit::Search));y+=px(56.0);
        if self.library.undo.is_some(){y=self.library_controls_in(scene,h,&[(Hit::Undo,"Undo removal".into())],y,Some((x,x+width)));}
        if !self.library.status.is_empty(){let message=self.fit(label,&self.library.status,width);self.fonts.draw(scene,Style{color:dim,..label},x,y+px(14.0),&message);y+=px(28.0);}
        let rows=self.library_rows_for(&h.input,h.library_ui.filter);
        if h.library_ui.selected.as_ref().is_some_and(|id| !rows.iter().any(|e| &e.id==id)) {
            let next=h.sel.saturating_sub(1).min(rows.len().saturating_sub(1));
            h.library_ui.selected=rows.get(next).map(|e|e.id.clone());
            h.library_ui.focus=Some(h.library_ui.selected.clone().map(Hit::Row).unwrap_or(Hit::Search));
            h.sel=if rows.is_empty(){0}else{next+1};
        }
        // Beside the list, an item is always in hand when there is one.
        if wide && h.library_ui.selected.is_none() { h.library_ui.selected=rows.first().map(|e|e.id.clone()); }
        let words:Vec<String>=h.input.to_lowercase().split_whitespace().map(str::to_string).collect();
        let said=self.kept_words.search(&words);
        let area=Rect::new(x,y,width,(r.bottom()-y-px(16.0)).max(1.0));let row_h=px(82.0);
        h.library_reach=(rows.len() as f32*row_h-area.h).max(0.0);
        if h.library_ui.reveal{if let Some(i)=h.library_ui.selected.as_ref().and_then(|key|rows.iter().position(|e|&e.id==key)){
            let top=i as f32*row_h;h.library_scroll=h.library_scroll.min(top).max((top+row_h-area.h).max(0.0));
        }h.library_ui.reveal=false;}
        h.library_scroll=h.library_scroll.clamp(0.0,h.library_reach);
        scene.layer(Some(area.intersect(&r)));
        if rows.is_empty(){let message=if !self.library.loaded{"Reading the saved library…"}else if self.library.entries.values().all(|e|e.deleted){"Add a link or note above, or press Ctrl+D on a page to keep it here."}else{"No matching items in this view."};for (i,line) in crate::reader::wrap(&self.fonts,label,message,width).iter().enumerate(){self.fonts.draw(scene,label,x,y+px(28.0)+i as f32*px(22.0),line);}}
        for (i,e) in rows.iter().enumerate(){
            let row=Rect::new(x,y+i as f32*row_h-h.library_scroll,width,row_h);
            if row.bottom()<area.y||row.y>area.bottom(){continue;}
            let selected=h.library_ui.selected.as_ref()==Some(&e.id);
            if selected||row.contains(self.mouse.0,self.mouse.1){scene.rect(row,self.theme.tint);}
            if selected && wide {scene.vline(row.x,row.y+px(8.0),row.h-px(16.0),px(2.0),self.surface.signal);}
            let title=self.fit(self.ui_strong(),&e.title,(width-px(20.0)).max(1.0));
            self.fonts.draw(scene,self.ui_strong(),x+px(10.0),row.y+px(27.0),&title);
            let state=if e.reading==Some(false){if e.snapshot.is_some(){"Kept · copy saved".into()}else{"Kept".into()}}
                else if e.words==0 && e.snapshot.is_none(){"Link only".into()}else{format!("~{} min · {} · saved text",e.words.div_ceil(220),if e.finished{"finished"}else if e.progress>0.0{"continue reading"}else{"unread"})};
            let source=url::Url::parse(&e.source).ok().and_then(|u|u.host_str().map(str::to_owned)).unwrap_or_else(||if e.source.starts_with("file:"){Path::new(e.source.trim_start_matches("file:")).file_name().unwrap_or_default().to_string_lossy().to_string()}else{"Note".into()});
            let mut text=format!("{state} · {source}");
            if !e.keyword.is_empty(){text.push_str(&format!(" · {}",e.keyword));}
            for c in e.collections.iter().take(2){text.push_str(&format!(" · {c}"));}
            let plain=format!("{} {} {}",e.title,e.source,e.keyword).to_lowercase();
            if !words.is_empty() && said.contains(&e.id) && !words.iter().all(|w|plain.contains(w.as_str())){text.push_str(" · found in the saved copy");}
            let text=self.fit(label,text,(width-px(20.0)).max(1.0));
            self.fonts.draw(scene,Style{color:dim,..label},x+px(10.0),row.y+px(53.0),&text);
            scene.hline(x,row.bottom()-px(1.0),width,px(1.0),self.theme.tint);
            let clipped=row.intersect(&area).intersect(&r);
            if clipped.w>0.0&&clipped.h>0.0{h.hits.push((clipped,i));h.library_ui.hits.push((clipped,Hit::Row(e.id.clone())));}
        }
        scene.layer(Some(r));
        if wide {
            let dx=x+width+gap;
            self.draw_library_detail(scene,h,Rect::new(dx,top+px(12.0),detail_w,(r.bottom()-top-px(28.0)).max(1.0)));
        }
        scene.layer(outer);
    }

    /// The item in hand, beside the list: what it is, where it sits, what
    /// it is for, and the notes that cite it.
    fn draw_library_detail(&mut self,scene:&mut Scene,h:&mut HomePane,rect:Rect) {
        let scale=self.scale;let px=|v:f32|v*scale;
        let ink=self.theme.ink;let dim=self.theme.dim;let label=self.label();let ui=self.ui();
        scene.vline(rect.x-px(18.0),rect.y,rect.h,px(1.0),self.theme.tint);
        let Some(e)=h.library_ui.selected.as_ref().and_then(|id|self.library.entries.get(id)).cloned() else {
            for (i,line) in crate::reader::wrap(&self.fonts,label,"Select an item to see where it sits, what it is for, and the notes that cite it.",rect.w).iter().enumerate(){self.fonts.draw(scene,Style{color:dim,..label},rect.x,rect.y+px(20.0)+i as f32*px(20.0),line);}
            return;
        };
        let mut y=rect.y;
        self.draw_ribbon(scene,rect.x,y+px(6.0),px(16.0),self.surface.signal);
        let head=Style{font:self.f.wordmark,px:px(22.0),color:ink,tracking:0.0};
        for line in crate::reader::wrap(&self.fonts,head,if e.title.is_empty(){&e.source}else{&e.title},rect.w-px(20.0)).into_iter().take(3){self.fonts.draw(scene,head,rect.x+px(18.0),y+px(20.0),&line);y+=px(28.0);}
        y+=px(10.0);
        let small=Style{color:dim,..label};
        let days=crate::journal::now().saturating_sub(e.saved)/86_400;
        let saved=match days{0=>"today".to_string(),1=>"yesterday".into(),n=>format!("{n} days ago")};
        let copy=if e.snapshot.is_some(){format!("reader copy · {} words",e.words)}else if e.capture.is_some(){"being saved…".into()}else{"none · the page itself".into()};
        let mut kv=vec![("ADDRESS",e.source.clone()),("KEPT",saved),("COPY",copy)];
        if let Some(c)=&e.container{kv.insert(1,("CONTAINER",c.clone()));}
        if !e.keyword.is_empty(){kv.push(("KEYWORD",e.keyword.clone()));}
        for (k,v) in kv {
            self.fonts.draw(scene,small,rect.x,y+px(14.0),k);
            let v=self.fit(ui,v,rect.w-px(96.0));
            self.fonts.draw(scene,Style{color:ink,..ui},rect.x+px(92.0),y+px(14.0),&v);
            y+=px(22.0);
        }
        y+=px(8.0);scene.hline(rect.x,y,rect.w,px(1.0),self.theme.tint);y+=px(12.0);
        let focus=h.library_ui.focus.clone();
        let chips=|app:&mut App,scene:&mut Scene,h:&mut HomePane,y:&mut f32,key:&str,items:Vec<(String,bool,Detail)>| {
            app.fonts.draw(scene,small,rect.x,*y+px(15.0),key);
            let mut cx=rect.x+px(36.0);
            for (text,on,d) in items {
                let cw=app.fonts.measure(label,&text)+px(16.0);
                if cx+cw>rect.right(){cx=rect.x+px(36.0);*y+=px(26.0);}
                let r=Rect::new(cx,*y+px(2.0),cw,px(20.0));
                if on{scene.rect(r,ink);}else{scene.outline(r,px(1.0),ink);}
                if focus.as_ref()==Some(&Hit::Detail(d.clone())){scene.outline(Rect::new(r.x-px(3.0),r.y-px(3.0),r.w+px(6.0),r.h+px(6.0)),px(2.0),ink);}
                app.fonts.draw(scene,Style{color:if on{app.on_fill(ink)}else{ink},..label},r.x+px(8.0),r.y+px(14.0),&text);
                h.library_ui.hits.push((r,Hit::Detail(d)));
                cx+=cw+px(6.0);
            }
            *y+=px(32.0);
        };
        // The sidebar's plain folders, and any collection the item sits in.
        let mut names:Vec<String>=self.folders.iter().filter(|f|f.kind==crate::folders::Kind::Plain).map(|f|f.name.clone()).collect();
        for c in &e.collections{if !names.contains(c){names.push(c.clone());}}
        let folders:Vec<(String,bool,Detail)>=names.into_iter().map(|n|(n.to_uppercase(),e.collections.contains(&n),Detail::Folder(n))).collect();
        if folders.is_empty(){self.fonts.draw(scene,small,rect.x,y+px(15.0),"IN");self.fonts.draw(scene,small,rect.x+px(36.0),y+px(15.0),"no folders yet");y+=px(32.0);}
        else{chips(self,scene,h,&mut y,"IN",folders);}
        let copy=if e.snapshot.is_some(){"COPY KEPT"}else{"KEEP A COPY"};
        let keyword=if e.keyword.is_empty(){"KEYWORD".to_string()}else{format!("KEYWORD · {}",e.keyword)};
        chips(self,scene,h,&mut y,"AS",vec![("TO READ".into(),e.reading!=Some(false),Detail::Reading),("PIN".into(),e.pin.is_some(),Detail::Pin),(copy.into(),e.snapshot.is_some(),Detail::Copy),(keyword,!e.keyword.is_empty(),Detail::Keyword)]);
        scene.hline(rect.x,y,rect.w,px(1.0),self.theme.tint);y+=px(12.0);
        // The notes that cite it, as of the notes index's last change.
        let generation=crate::notes_index::generation();
        let fresh=h.library_ui.cited.as_ref().is_some_and(|(id,g,_)|*id==e.id && *g==generation);
        if !fresh{h.library_ui.cited=Some((e.id.clone(),generation,crate::notes_index::about(&[crate::notes_index::lookup_url(&e.source)])));}
        let cited=h.library_ui.cited.as_ref().map(|(_,_,c)|c.clone()).unwrap_or_default();
        let head=match cited.len(){0=>"NO NOTE CITES IT".to_string(),1=>"CITED IN 1 NOTE".into(),n=>format!("CITED IN {n} NOTES")};
        self.fonts.draw(scene,Style{color:ink,..self.label_strong()},rect.x,y+px(14.0),&head);y+=px(24.0);
        for c in cited.iter().take(4) {
            let r=Rect::new(rect.x,y,rect.w,px(26.0));
            if r.contains(self.mouse.0,self.mouse.1)||focus.as_ref()==Some(&Hit::Detail(Detail::Note(c.path.clone()))){scene.rect(r,self.theme.tint);}
            let t=self.fit(ui,format!("{} · {}",c.title,c.home_name),rect.w-px(12.0));
            self.fonts.draw(scene,Style{color:ink,..ui},rect.x+px(6.0),y+px(18.0),&t);
            h.library_ui.hits.push((r,Hit::Detail(Detail::Note(c.path.clone()))));
            y+=px(28.0);
        }
        y+=px(10.0);
        let mut bx=rect.x;
        let web=url::Url::parse(&e.source).ok().is_some_and(|u|matches!(u.scheme(),"http"|"https"));
        let mut buttons=vec![("OPEN",Detail::Open)];
        if web{buttons.push(("ORIGINAL",Detail::Original));}
        buttons.push(("FORGET",Detail::Forget));
        for (i,(text,d)) in buttons.into_iter().enumerate() {
            let bw=self.fonts.measure(label,text)+px(18.0);
            let r=Rect::new(bx,y,bw,px(24.0));
            if i==0{scene.rect(r,ink);}else{scene.outline(r,px(1.0),ink);}
            if focus.as_ref()==Some(&Hit::Detail(d.clone())){scene.outline(Rect::new(r.x-px(3.0),r.y-px(3.0),r.w+px(6.0),r.h+px(6.0)),px(2.0),ink);}
            self.fonts.draw(scene,Style{color:if i==0{self.on_fill(ink)}else{ink},..label},r.x+px(9.0),r.y+px(16.0),text);
            h.library_ui.hits.push((r,Hit::Detail(d)));
            bx+=bw+px(8.0);
        }
    }

    /// The detail column's controls.
    fn library_detail(&mut self, d: Detail) {
        use crate::keep_ui::SlipHit;
        let Some(id)=self.library_home().and_then(|h|h.library_ui.selected.clone()) else { return };
        let Some(e)=self.library.entries.get(&id).cloned() else { return };
        match d {
            Detail::Reading=>self.keep_role(&id,SlipHit::Reading),
            Detail::Pin=>self.toggle_kept_pin(&id),
            Detail::Copy=>self.keep_role(&id,SlipHit::Copy),
            Detail::Keyword=>self.ask_keyword(id),
            Detail::Folder(name)=>self.keep_role(&id,SlipHit::Folder(name)),
            Detail::Note(path)=>self.run(crate::app::Action::Note(crate::notes_ui::NoteAct::Open(path))),
            Detail::Open=>self.read_saved(&id),
            Detail::Original=>self.open_reading_source(&e),
            Detail::Forget=>{
                self.library_remove_revision(&e.id,e.revision);
                for name in e.collections { self.keep_folder_item(&e.source,"",&name,false); }
                self.library_message("Forgotten. Undo puts it back.");
            }
        }
    }
}

fn capture_article(v:&serde_json::Value)->Result<(Article,String),String> {
    let doc=serde_json::to_string(&v["document"]).map_err(|e|e.to_string())?;
    let mut article=Article::parse(&doc).filter(|a|a.words()>0).ok_or("No readable article")?;
    let media=v["media"].as_array().ok_or("Invalid image manifest")?;
    if media.len()>12{return Err("Too many saved images".into());}
    let mut images=BTreeMap::new();let mut bytes=0usize;let mut pixels=0u64;
    for m in media {
        let name=m["id"].as_str().filter(|s|s.len()<=32).ok_or("Invalid image identifier")?;
        let hex=m["png"].as_str().ok_or("Invalid image data")?;
        let(w,h,png)=hex_png(hex)?;bytes+=png.len();pixels+=u64::from(w)*u64::from(h);
        if bytes>196608||pixels>2_097_152||m["width"].as_u64()!=Some(w as u64)||m["height"].as_u64()!=Some(h as u64){return Err("Saved images exceed their budget".into());}
        if images.insert(name.to_string(),format!("nus-png:{hex}")).is_some(){return Err("Duplicate image identifier".into());}
    }
    let mut missing=0;
    for b in &mut article.blocks {
        match b {
            Block::Image(_,src)=>{*src=images.get(src).cloned().unwrap_or_else(||{missing+=1;String::new()});},
            Block::Link(_,u)=>{let parsed=url::Url::parse(u).map_err(|_|"Invalid link")?;if !matches!(parsed.scheme(),"http"|"https")||!parsed.username().is_empty()||parsed.password().is_some(){return Err("Unsafe saved link".into());}},
            _=>{},
        }
    }
    let note=if missing>0{format!("{missing} image(s) unavailable offline. No additional image requests were made.")}else{"Text and eligible loaded images saved without additional requests.".into()};
    // Serialization/size is checked again by Store immediately before commit.
    Ok((article,note))
}

#[cfg(test)]
mod interaction_tests {
    use super::*;

    #[test]
    fn a_pull_supersedes_an_inflight_library_scan_before_sidebar_derivation() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::default();
        library.store = Store::new(dir.path().canonicalize().unwrap());
        library.defaults_ready = true;
        library.loaded = true;
        let (tx, rx) = std::sync::mpsc::channel();
        library.scan = Some((library.serial, rx));
        tx.send(Ok((BTreeMap::new(), vec![]))).unwrap();
        let (incoming, _) = library.store.keep("https://example.test/incoming", "Incoming", None, 1).unwrap();
        library.reload_after_pull();
        assert!(!library.is_loaded());
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !library.scan_ready() {
            assert!(Instant::now() < deadline, "post-pull scan never completed");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(library.is_loaded());
        assert_eq!(library.entries.get(&incoming.id), Some(&incoming));
    }

    #[test]
    fn reading_options_only_offer_supported_source_actions() {
        assert!(!reading_action_available("note:abc",true,&Hit::Original));
        assert!(!reading_action_available("note:abc",true,&Hit::Refresh));
        assert!(reading_action_available("file:/tmp/article.txt",true,&Hit::Original));
        assert!(!reading_action_available("file:/tmp/article.txt",true,&Hit::Refresh));
        assert!(reading_action_available("https://example.test/article",false,&Hit::Refresh));
        for hit in [Hit::Find,Hit::Copy,Hit::Smaller,Hit::Larger] {
            assert!(!reading_action_available("https://example.test/article",false,&hit));
            assert!(reading_action_available("https://example.test/article",true,&hit));
        }
    }

    #[test]
    fn capture_failures_explain_recovery_without_protocol_details() {
        assert!(capture_failure_message("document was reloaded during capture").contains("Keep the original open"));
        assert!(capture_failure_message("page did not return a bounded article in time").contains("finish loading"));
        for detail in ["capture identity did not match","missing document identity","Saved images exceed their budget"] {
            let message=capture_failure_message(detail);
            assert!(!message.contains("identity") && !message.contains("budget") && !message.contains("bounded"));
        }
    }
}
