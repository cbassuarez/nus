//! The prompt: nus's home, a terminal with no PTY behind it.
//!
//! One line, centred, a caret and nothing else. Type a URL and Enter: the
//! pane becomes that page. Type a command: the pane becomes a shell running
//! it. Enter on nothing: a shell. As you type, rows come up beneath the
//! line — the palette's rows, so tabs, recent pages and shells, layouts,
//! history, held shells and settings are all one keystroke away; ↑/↓ pick
//! one and Enter takes it. At the foot, the routes as marks rather than a
//! sentence — a shell, a page, an assistant, the rows — with the one Enter
//! would take lit; the pointer names them and a click puts their prefix on
//! the line (PROMPT · LAYOUT · ROUTE KEYS turns them off).
//! STARTUP · THEN · THE PROMPT puts it up first;
//! `home` in the palette brings it back. HOME · THE PLATE puts the line
//! under the icon, with the first places as stops on its band (plate.rs).
//! Drawn from the tokens, like every other surface: paper, ink, one signal.

use std::time::Instant;
use std::sync::atomic::{AtomicU64, Ordering};

use nus_render::text::Style;
use nus_render::{Rect, Scene};

use crate::app::{fade, App, PaletteMode, PaletteRow, Pane};
use crate::settings::HomeLook;
use nus_render::theme::metric as m;

pub struct HomePane {
    /// Stable across movement/resizing; separate Home panes own separate art caches.
    pub art_id: u64,
    /// Independent motion state for each native Space Home; never a global camera.
    pub space_motion: crate::space::Motion,
    pub space_drawn: Option<u64>,
    pub space_draft: String,
    pub space_hits: Vec<(Rect, crate::space::Action)>,
    pub space_focus: Option<usize>,
    /// Hold artwork text polarity while a draft is being composed.
    pub reading_backdrop: Option<(String, crate::art::Backdrop)>,
    pub library: bool,
    pub library_ui: crate::library::Ui,
    pub reading: Option<crate::library::Reading>,
    pub library_scroll: f32,
    pub library_reach: f32,
    pub rect: Rect,
    pub input: String,
    pub sel: usize,
    pub row_start: usize,
    pub hits: Vec<(Rect, usize)>,
    pub since: Instant,
    /// The splash drew the plate's band already; it is not drawn in again.
    pub handed: bool,
    /// Clicks on the pane's paper since the last frame, for the art.
    pub taps: Vec<(f32, f32)>,
    /// The plate's stops (plate.rs), gathered when the pane first draws
    /// and again now and then — holders are asked over a socket.
    pub places: Option<(Instant, Vec<PaletteRow>)>,
    /// The route keys at the foot, where they were drawn.
    pub keys: Vec<(Rect, Key)>,
    /// The rows as last drawn, for the line they were drawn for. Gathered
    /// before the frame takes the tabs (rows name other tabs), and what a
    /// click or Enter picks from, so the row taken is the row seen.
    pub shown: Option<(String, crate::prompt::Rows)>,
    /// The line's caret and selection (field.rs).
    pub cur: crate::field::Cursor,
    /// The line as last drawn, for the pointer: where it sits, the first
    /// character shown, and the x of each character edge from there.
    pub line: Option<LineGeom>,
    /// A press on the line that is still down: drag selects.
    pub dragging: bool,
    /// The last press on the line and how many came quickly before it,
    /// for double (word) and triple (line) clicks.
    pub clicked: Option<(Instant, u8)>,
}

#[derive(Clone, Debug)]
pub struct LineGeom {
    pub rect: Rect,
    pub start: usize,
    pub edges: Vec<f32>,
}

impl LineGeom {
    /// The character edge nearest `x`.
    fn index(&self, x: f32) -> usize {
        let k = self.edges.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|(k, _)| k).unwrap_or(0);
        self.start + k
    }
}

/// A route the prompt can take, as one mark at the foot of the page.
/// Each is a prefix you could have typed; the one Enter would take is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `>` — a command in a new shell. Enter on an empty line, too.
    Shell,
    /// `?` — a page, or a search when it is not an address.
    Page,
    /// `@` — a prompt for an assistant.
    Ask,
    /// A folder or a file the line names: it opens as a project.
    Path,
    /// `↓` — the rows beneath the line.
    Rows,
}

impl Key {
    /// The mark, and what it is called when the pointer rests on it.
    fn look(self) -> ((&'static str, &'static str), &'static str) {
        use nus_render::text::icons as i;
        match self {
            Key::Shell => (i::TERMINAL, "a shell · type > before a command"),
            Key::Page => (i::GLOBE, "a page · type ? to search the web"),
            Key::Ask => (i::ASSISTANT, "ask · type @claude, @codex or @ollama"),
            Key::Path => (i::FOLDER, "a project · the line names a folder"),
            Key::Rows => (i::CARET_DOWN, "the rows · ↓ picks one, Enter takes it"),
        }
    }

    /// What clicking it puts on the line.
    fn prefix(self) -> Option<&'static str> {
        match self {
            Key::Shell => Some("> "),
            Key::Page => Some("? "),
            Key::Ask => Some("@"),
            Key::Path | Key::Rows => None,
        }
    }
}

/// The nus button, held down: home is up, and the button remembers where
/// it was pressed from. Pressing it again (or back) before anything is
/// taken from home returns there; taking anything closes the loop.
#[derive(Clone, Copy, Debug)]
pub struct Latch {
    /// The tab it was pressed from, and which of its panes had focus.
    pub from: u64,
    pub from_right: bool,
    /// The home tab it brought up.
    pub home: u64,
    /// Whether that home tab was made for this press (and so goes again).
    pub made: bool,
}

impl HomePane {
    pub fn new() -> HomePane {
        static NEXT_ART_ID: AtomicU64 = AtomicU64::new(1);
        HomePane { art_id: NEXT_ART_ID.fetch_add(1, Ordering::Relaxed), reading_backdrop: None, space_motion: Default::default(), space_drawn: None, space_draft: String::new(), space_hits: Vec::new(), space_focus: None, library_ui: Default::default(), library: false, reading: None, library_scroll: 0.0, library_reach: 0.0, rect: Rect::new(0.0, 0.0, 1.0, 1.0), input: String::new(), sel: 0, row_start: 0, hits: Vec::new(), since: crate::clock::now(), handed: false, taps: Vec::new(), places: None, keys: Vec::new(), shown: None, cur: Default::default(), line: None, dragging: false, clicked: None }
    }
}


impl App {
    /// The existing Newsreader n, with a small vector fedora. Inherits the page ink.
    fn draw_private_mark(&mut self, scene: &mut Scene, r: Rect, ink: nus_render::Color, paper: nus_render::Color) {
        let at = |x:f32,y:f32| [r.x+x*r.w, r.y+(y+0.07)*r.h];
        self.fonts.draw(scene, Style { font:self.f.wordmark,px:r.h*0.94,color:ink,tracking:0.0 },r.x+r.w*0.20,r.bottom()-r.h*0.08,"n");
        // Pinched crown, ribbon and upturned brim; no raster asset or new logo font.
        scene.poly(&[at(0.22,0.30),at(0.28,0.11),at(0.35,0.06),at(0.47,0.11),at(0.61,0.07),at(0.70,0.12),at(0.78,0.29)],ink);
        scene.poly(&[at(0.24,0.26),at(0.76,0.25),at(0.78,0.32),at(0.22,0.33)],paper);
        scene.poly(&[at(0.04,0.32),at(0.24,0.31),at(0.78,0.29),at(0.96,0.25),at(0.91,0.36),at(0.66,0.41),at(0.28,0.41),at(0.04,0.37)],ink);
    }

    /// The rows under the line: the palette's, for what is typed; a short
    /// list of places to go when nothing is — under the plate, the stops.
    fn home_rows(&self, input: &str) -> crate::prompt::Rows {
        self.prompt_rows_shared(input)
    }

    fn news_count(&self, _input: &str) -> usize { 0 }

    /// Gather the home rows of the tab in front while `self.tabs` is still
    /// whole: the frame takes the tabs to draw them, and rows like
    /// `Resume · …` are made from the others — without them the rows
    /// drawn and the rows a click picks from would differ by those.
    pub(crate) fn gather_home_rows(&mut self) {
        let _timing = crate::perf::scope("home_rows");
        let Some(tab) = self.tabs.get(self.active) else { return };
        let rows = [Some(&tab.left), tab.right.as_ref()].map(|pane| match pane {
            Some(Pane::Home(h)) if !h.library => Some(self.home_rows(&h.input)),
            _ => None,
        });
        let tab = &mut self.tabs[self.active];
        for (pane, rows) in std::iter::once(&mut tab.left).chain(tab.right.as_mut()).zip(rows) {
            if let (Pane::Home(h), Some(rows)) = (pane, rows) {
                match &mut h.shown {
                    Some((input, shown)) if *input == h.input => *shown = rows,
                    shown => *shown = Some((h.input.clone(), rows)),
                }
            }
        }
    }

    /// Folders this window could be: the other windows', the last
    /// sessions' shells', the journal's — and the line itself when it
    /// names a folder.
    pub(crate) fn workspace_rows(&self, input: &str) -> Vec<PaletteRow> {
        let q = input.trim();
        let mut out: Vec<PaletteRow> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let typed = q.to_string();
        if !q.is_empty() && std::path::Path::new(&typed).is_dir() {
            seen.insert(typed.to_lowercase());
            out.push(PaletteRow { num: "→".into(), text: format!("{} · this window's folder", typed), action: crate::app::Action::OpenFolder(typed.clone()) });
        }
        let mut folders: Vec<String> = Vec::new();
        if let Some(w) = &self.workspace {
            folders.push(w.to_string_lossy().to_string());
        }
        if let Some(sess) = &self.last_session {
            if let Some(f) = &sess.folder {
                folders.push(f.clone());
            }
            for t in &sess.tabs {
                for st in std::iter::once(&t.shell).chain(std::iter::once(&t.shell_right)).flatten() {
                    if let Some(c) = &st.cwd {
                        folders.push(c.clone());
                    }
                }
            }
            for o in &sess.others {
                if let Some(f) = &o.folder {
                    folders.push(f.clone());
                }
            }
        }
        folders.extend(crate::journal::folders().into_iter().map(|(c, _)| c));
        let ql = q.to_lowercase();
        for f in folders.into_iter().filter(|f| !f.is_empty() && std::path::Path::new(f).is_dir()) {
            let key = f.to_lowercase();
            if !ql.is_empty() && !key.contains(&ql) {
                continue;
            }
            if seen.insert(key) {
                let tail = crate::plate::tail(&f);
                out.push(PaletteRow { num: "▸".into(), text: format!("{tail} · {f}"), action: crate::app::Action::OpenFolder(f.clone()) });
            }
            if out.len() >= 8 {
                break;
            }
        }
        out
    }

    /// Launch and the new-tab command share the same destination. Only launch
    /// replaces the temporary shell; opening a tab preserves existing work.
    pub(crate) fn open_start_page(&mut self, launch: bool) {
        use crate::settings::Then;
        if launch && crate::compatibility::recovery_launch() {
            self.show_start_pane(Pane::Home(HomePane::new()), true);
            self.notice(nus_render::text::icons::HISTORY, "Profile Restored", "newer work was kept separately · running processes were not rewound · open saved sessions deliberately");
            return;
        }
        // ON QUIT, KEEP · TABS AND WINDOWS: the first window comes back as
        // it was left, and the start page still happens on top of it, as
        // a new tab would (a saved session as the start page is this).
        if launch && self.restores_at_launch() {
            self.restore_session_pub();
            self.drop_birth = self.tabs.len() > 1;
            self.drop_birth_shell();
            if self.behavior.then != Then::Restore {
                self.open_start_page(false);
            }
            return;
        }
        match self.behavior.then {
            Then::Palette => {
                if !launch { self.end_page_presentation(); }
                self.open_palette(PaletteMode::Go);
                return;
            }
            Then::Restore if launch => {
                self.restore_session_pub();
                self.drop_birth = self.tabs.len() > 1;
                self.drop_birth_shell();
                return;
            },
            Then::Shell if launch => return,
            Then::Shell => return self.new_tab(self.behavior.default_profile),
            Then::Layout => {
                let layouts = crate::layout_file::saved();
                let pick = layouts.iter().find(|(name, _)| *name == self.behavior.then_layout)
                    .or_else(|| if self.behavior.then_layout.is_empty() { layouts.first() } else { None });
                if let Some((_, path)) = pick {
                    let before = self.tabs.len();
                    self.open_layout(path);
                    if self.tabs.len() > before {
                        if launch {
                            self.anchor_release(0);
                            self.tabs.remove(0);
                            self.tab_removed(0);
                            self.active = self.active.saturating_sub(1);
                            self.layout();
                        }
                        return;
                    }
                }
                self.notice_problem("Could Not Open Startup Layout", "choose a saved layout in Start/New Tab");
            }
            Then::HomePage | Then::LastPage => {
                let url = if self.behavior.then == Then::HomePage {
                    // A saved home page that is not an address (`home`, from
                    // an old unchecked `home …`) falls back to the prompt
                    // instead of a broken tab, and says how to fix it.
                    let url = crate::links::home_address(&self.behavior.home_url);
                    if url.is_none() {
                        self.notice_problem("Home Page Is Not An Address", format!("“{}” · type new tab home, or home example.com", self.behavior.home_url));
                    }
                    url
                } else {
                    self.recent.iter().find_map(|r| match &r.item {
                        crate::start::Saved::Page { url, .. } => Some(url.clone()),
                        _ => None,
                    })
                };
                if let Some(url) = url.filter(|u| !u.trim().is_empty()) {
                    if let Some(web) = self.new_web_pane(&url) {
                        self.show_start_pane(Pane::Web(web), launch);
                        return;
                    }
                }
            }
            Then::Prompt | Then::Restore => {}
        }
        // A player can share a split with Home. Reusing that Home would
        // leave the video focused. Preserve the player and any Home draft.
        let watching = !launch && (self.is_page_fullscreen() || [false, true].into_iter().any(|right| {
            self.pane_video(self.active, right).is_some_and(|v| !v.paused && !v.ended)
                || self.web_pane_ref(self.active, right).is_some_and(|w| {
                    w.tab.shared.borrow().native.as_ref().is_some_and(|n| n.fullscreen())
                })
        }));
        if !launch && !watching {
            self.palette = None;
            self.open_home();
            if let Some(t) = self.tabs.get_mut(self.active).filter(|t| matches!(t.left, Pane::Home(_)) && t.right.is_none()) {
                t.closes_on_back = true;
            }
            return;
        }
        self.show_start_pane(Pane::Home(HomePane::new()), launch);
    }

    /// The first window of a launch, with a kept session to bring back.
    pub(crate) fn restores_at_launch(&self) -> bool {
        self.ordinal == 0
            && self.behavior.remember
            && !crate::private::enabled()
            && !crate::compatibility::recovery_launch()
            && self.last_session.as_ref().is_some_and(|s| !s.tabs.is_empty())
    }

    fn show_start_pane(&mut self, pane: Pane, launch: bool) {
        self.palette = None;
        if launch {
            self.replace_birth(pane);
        } else {
            // A new tab: back on its first page closes it (swipe.rs).
            let mut tab = self.make_tab(pane, None);
            tab.closes_on_back = true;
            let at = self.add_tab(tab);
            self.activate(at);
            self.layout();
            self.dirty = true;
        }
    }

    pub(crate) fn reusable_home(&self) -> Option<usize> {
        self.tabs.iter().position(|t| !t.hatch && t.peek.is_none() && t.right.is_none()
            && t.held_right.is_none() && matches!(&t.left, Pane::Home(h) if !h.library))
    }

    /// A tab whose pane is the prompt, in front.
    pub(crate) fn open_home(&mut self) {
        if let Some(i) = self.reusable_home() {
            self.activate(i);
            return;
        }
        let tab = self.make_tab(Pane::Home(HomePane::new()), None);
        let at = self.add_tab(tab);
        self.activate(at);
        self.layout();
        self.dirty = true;
    }

    /// The nus button: down brings home up; down again, before anything
    /// was taken from home, goes back to where it was pressed.
    pub(crate) fn toggle_home_latch(&mut self) {
        self.tend_home_latch();
        if self.home_latch.is_some() {
            self.home_latch_back();
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else { return };
        let (from, from_right) = (tab.id, tab.focus_right);
        let existed = self.tabs.iter().any(|t| matches!(&t.left, Pane::Home(h) if !h.library));
        self.palette = None;
        self.open_home();
        let Some(home) = self.tabs.get(self.active).map(|t| t.id) else { return };
        // Already home: there is nowhere to come back to.
        if home == from {
            return;
        }
        self.home_latch = Some(Latch { from, from_right, home, made: !existed });
        self.play_event("toggle");
        self.dirty = true;
    }

    /// Up again, or back: return to where the nus button was pressed.
    /// False when it was not down (back then means what it always did).
    pub(crate) fn home_latch_back(&mut self) -> bool {
        self.tend_home_latch();
        let Some(latch) = self.home_latch.take() else { return false };
        // A home made for the press, still untouched, goes with it.
        if latch.made && self.tabs.len() > 1 {
            if let Some(k) = self.tabs.iter().position(|t| t.id == latch.home && t.right.is_none() && matches!(&t.left, Pane::Home(h) if !h.library && h.input.is_empty())) {
                let tab = self.tabs.remove(k);
                self.tile_forget(tab.id);
                self.tab_removed(k);
                if self.active >= self.tabs.len() {
                    self.active = self.tabs.len() - 1;
                }
            }
        }
        if let Some(i) = self.tabs.iter().position(|t| t.id == latch.from) {
            if let Some(t) = self.tabs.get_mut(i) {
                t.focus_right = latch.from_right && t.right.is_some();
            }
            self.activate(i);
        }
        self.play_event("toggle");
        self.layout();
        self.dirty = true;
        true
    }

    /// The loop closes once home is left for anything but the way back:
    /// another tab came to the front, or home became what it opened.
    pub(crate) fn tend_home_latch(&mut self) {
        let Some(latch) = self.home_latch else { return };
        let still = self.tabs.get(self.active).is_some_and(|t| t.id == latch.home && matches!(&t.left, Pane::Home(h) if !h.library));
        if !still || !self.tabs.iter().any(|t| t.id == latch.from) {
            self.home_latch = None;
            self.dirty = true;
        }
    }

    /// Enter: the line becomes a page or a shell in this very tab; a
    /// picked row runs and the prompt gives way to what it opened.
    fn home_commit(&mut self) {
        if self.tabs.get(self.active).is_some_and(|t|matches!(&t.left,Pane::Home(h) if h.library)) {self.library_commit();return;}
        let i = self.active;
        let Some(Pane::Home(h)) = self.tabs.get(i).map(|t| t.focused_ref()) else { return };
        let input = h.input.trim().to_string();
        if crate::private::enabled() && input.is_empty() { return; }
        let sel = h.sel;
        let rows = match &h.shown {
            Some((line, rows)) if line.trim() == input => rows.clone(),
            _ => self.home_rows(&input),
        };
        // Acting on anything is having seen the news.
        if self.news.since.is_some() {
            self.dismiss_news();
        }
        // A row only when you moved to one (sel is 1-based; 0 is the line itself).
        let direct = if sel == 0 && !input.is_empty() { rows.first().cloned() } else { None };
        if let Some(row) = sel.checked_sub(1).and_then(|k| rows.get(k)).or(direct.as_ref()) {
            {
                let action = row.action.clone();
                let before = self.tabs.len();
                let separate = self.dispatch_prompt_action(action);
                // The prompt gives way when something else came up.
                if !separate && (self.tabs.len() > before || self.active != i) {
                    if let Some(k) = self.tabs.get(i).filter(|t| matches!(t.left, Pane::Home(_)) && t.right.is_none()).map(|_| i) {
                        self.tabs.remove(k);
                        self.tab_removed(k);
                        if self.active > k {
                            self.active -= 1;
                        } else if self.active >= self.tabs.len() {
                            self.active = self.tabs.len().saturating_sub(1);
                        }
                    }
                }
                self.layout();
                self.dirty = true;
                return;
            }
        }
        if input.starts_with('@') {self.notice(nus_render::text::icons::ASSISTANT,"Choose An Assistant","@claude, @codex or @ollama, then your prompt");return;}
        // Unknown nonempty input never silently falls through to shell execution.
        if !input.is_empty() { return; }
        if self.behavior.lead == crate::settings::Lead::Browser { self.open_start(); return; }
        if let Ok(p) = self.new_term_pane(false, self.behavior.default_profile) {
            if let Some(tab) = self.tabs.get_mut(i) { *tab.focused() = Pane::Term(p); }
        }

        self.play_event("toggle");
        self.layout();
        self.dirty = true;
    }

    pub(crate) fn home_commit_pub(&mut self) {
        self.home_commit();
    }

    /// Keys on the prompt. Returns true when it took the key.
    pub(crate) fn home_key(&mut self, ev: &crate::app::KeyIn) -> bool {
        if self.library_key(ev) {return true;}
        if self.space_key(ev) {return true;}
        if self.sky_key(ev) {return true;}
        use winit::keyboard::{Key as K, NamedKey};
        if ev.state != winit::event::ElementState::Pressed {
            return false;
        }
        let i = self.active;
        let mods = self.mods;
        // Alt+← is back, as on a page: to where the nus button was pressed.
        if mods.alt_key() && !mods.control_key() && matches!(ev.logical_key, K::Named(NamedKey::ArrowLeft)) {
            if self.home_latch_back() {
                return true;
            }
            // A Home opened as a new tab: back closes it (swipe.rs).
            if self.tabs.get(i).is_some_and(|t| self.closes_on_back(t, false)) {
                self.navigate(false, true);
                return true;
            }
        }
        let Some(Pane::Home(h)) = self.tabs.get_mut(i).map(|t| t.focused()) else { return false };
        // The line's own editing: typing, erasing, paste, copy (field.rs).
        h.space_motion.typed(crate::clock::since(self.started).as_secs_f64());
        let took = crate::field::edit_at(&mut h.input, &mut h.cur, ev, mods, 2000);
        if took.changed() {
            h.sel = if h.input.trim().is_empty() {0} else {1};
            h.row_start = 0;
        }
        if took.taken() {
            self.dirty = true;
            return true;
        }
        if matches!(ev.logical_key, K::Named(NamedKey::Enter)) { self.home_commit(); return true; }
        if mods.control_key() || mods.alt_key() || mods.super_key() {
            return false;
        }
        let shift = mods.shift_key();
        match &ev.logical_key {
            K::Named(NamedKey::Enter) => {
                self.home_commit();
                return true;
            }
            // Tab walks the rows like the arrows; Shift+Tab back.
            K::Named(NamedKey::ArrowDown) | K::Named(NamedKey::Tab) if !(shift && matches!(ev.logical_key, K::Named(NamedKey::Tab))) => h.sel = if h.sel == 0 && !h.input.trim().is_empty() {2} else {h.sel+1}, // clamped when drawn
            K::Named(NamedKey::ArrowUp) | K::Named(NamedKey::Tab) => h.sel = h.sel.saturating_sub(1),
            K::Named(NamedKey::Escape) => {
                if h.input.is_empty() {
                    if self.news.since.is_some() {
                        self.dismiss_news();
                        return true;
                    }
                    return self.home_latch_back();
                }
                // A selection goes first; then the line.
                if h.cur.range(&h.input).is_some() {
                    h.cur.anchor = None;
                } else {
                    h.input.clear();
                    h.cur = Default::default();
                    h.sel = 0;
                }
            }
            _ => return false,
        }
        self.dirty = true;
        true
    }

    /// A click on a row.
    pub(crate) fn home_click(&mut self, x: f32, y: f32) -> bool {
        if self.library_click(x,y){return true;}
        if self.space_controls_available() {
            let hit=self.tabs.get(self.active).and_then(|t|match t.focused_ref() {
                Pane::Home(h)=>h.space_hits.iter().find(|(r,_)|r.contains(x,y)).map(|(_,a)|(h.art_id,*a)),_=>None,
            });
            if let Some((id,action))=hit {return self.space_action(id,action);}
        }
        let i = self.active;
        let pad = self.touch_pad();
        let Some(Pane::Home(h)) = self.tabs.get_mut(i).map(|t| t.focused()) else { return false };
        h.space_focus=None;
        // The route keys sit over the paper, so they answer first.
        if let Some(&(_, key)) = h.keys.iter().find(|(r, _)| r.contains(x, y)) {
            match key {
                // The rows: down to the first one, or back to the line.
                Key::Rows => h.sel = if h.sel == 0 { 1 } else { 0 },
                // The line already names a folder; take it.
                Key::Path => {
                    h.sel = 0;
                    self.home_commit();
                    return true;
                }
                k => {
                    if let Some(prefix) = k.prefix() {
                        // Swap the route, keep what was typed after it.
                        let rest = h.input.trim_start().trim_start_matches(['>', '?', '@']).trim_start().to_string();
                        h.input = format!("{prefix}{rest}");
                        h.cur = Default::default();
                        h.sel = 0;
                        h.since = crate::clock::now();
                    }
                }
            }
            self.dirty = true;
            return true;
        }
        // The line itself: the caret goes where you press; again quickly,
        // a word, then the whole line; a drag selects.
        if let Some(g) = h.line.as_ref().filter(|g| g.rect.contains(x, y)) {
            let at = g.index(x);
            let now = crate::clock::now();
            let n = match h.clicked { Some((t, n)) if now.duration_since(t).as_millis() < 450 => n % 3 + 1, _ => 1 };
            h.clicked = Some((now, n));
            match n {
                2 => h.cur.select_word(&h.input, at),
                3 => h.cur.select_all(&h.input),
                _ => h.cur.move_to(&h.input, at, self.mods.shift_key()),
            }
            h.dragging = n == 1;
            h.since = now;
            self.dirty = true;
            return true;
        }
        let Some(&(_, k)) = h.hits.iter().find(|(r, _)| crate::touch::grown(*r, pad).contains(x, y)) else {
            // Paper, not a row: the art may want to know.
            if h.rect.contains(x, y) {
                h.taps.push((x - h.rect.x, y - h.rect.y));
                self.dirty = true;
            }
            return false;
        };
        h.sel = k + 1;
        self.home_commit();
        true
    }

    /// The pointer moved with the line pressed: the selection follows.
    pub(crate) fn home_drag(&mut self, x: f32) {
        let Some(Pane::Home(h)) = self.tabs.get_mut(self.active).map(|t| t.focused()) else { return };
        if !h.dragging {
            return;
        }
        let Some(at) = h.line.as_ref().map(|g| g.index(x)) else { return };
        if at != h.cur.at(&h.input) {
            h.cur.move_to(&h.input, at, true);
            self.dirty = true;
        }
    }

    /// The press on the line let go.
    pub(crate) fn home_release(&mut self) {
        for t in &mut self.tabs {
            if let Pane::Home(h) = &mut t.left {
                h.dragging = false;
            }
        }
    }

    /// The prompt, drawn: the line alone, or under the plate.
    pub(crate) fn draw_home(&mut self, scene: &mut Scene, p: &mut HomePane, focused: bool) {
        let _timing = crate::perf::scope("home_draw");
        p.space_hits.clear();
        p.space_drawn=None;
        if p.library {self.draw_library(scene,p);return;}
        let t = self.theme.clone();
        let r = p.rect;
        let paper = self.paper();
        self.pane_ground(scene, r, paper);
        let plate = self.behavior.home_look == HomeLook::Plate;
        let art = self.behavior.home_look == HomeLook::Art;
        let space_art = art && self.behavior.home_art=="space";
        if !space_art {p.space_focus=None;}
        let (mut y0, up) = if plate { self.draw_plate_icon(scene, p) } else { (r.y + r.h * if self.behavior.prompt.top { 0.18 } else { 0.34 }, 1.0) };
        let px = self.px(20.0);
        let line_w = (r.w * if self.behavior.prompt.wide { 0.84 } else { 0.62 }).max(self.px(320.0)).min((r.w - self.px(56.0)).max(0.0));
        let x0 = r.x + (r.w - line_w) / 2.0;
        // Private copy can move the prompt; finish that geometry before art.
        let private = if crate::private::enabled() {
            let note = Style { font: self.f.ui, px: self.px(12.0), color: t.ink, tracking: 0.0 };
            let lines:Vec<String>=crate::private::NOTE.iter().flat_map(|text|crate::reader::wrap(&self.fonts,note,text,(line_w-self.px(66.0)).max(self.px(160.0)))).collect();
            let note_h=self.px(26.0+lines.len() as f32*18.0);
            let head_y=(y0-note_h-self.px(36.0)).max(r.y+self.px(68.0));
            y0=y0.max(head_y+note_h+self.px(30.0));
            Some((head_y,lines))
        } else {None};
        let _ = self.news_rows();
        let news_n = self.news_count(&p.input);
        let rows = match &p.shown {
            Some((line, rows)) if *line == p.input => rows.clone(),
            _ => self.home_rows(&p.input),
        };
        let sel = if !p.input.trim().is_empty() && !rows.is_empty() {p.sel.max(1).min(rows.len())} else {p.sel.min(rows.len())};
        p.sel = sel;
        let foot_y = r.bottom() - self.px(26.0);
        let row_h = self.px(if self.behavior.prompt.compact {25.0} else {34.0});
        let heights:Vec<f32> = rows.iter().map(|row|if self.saved_detail(row).is_some() && self.behavior.prompt.saved_preview && !self.behavior.prompt.compact {self.px(54.0)} else {row_h}).collect();
        let rows_y=y0+self.px(30.0)+if news_n>0 {self.px(26.0)} else {0.0};
        let (start,visible)=crate::home_contrast::visible_rows(&heights,sel,p.row_start,x0,rows_y,line_w,foot_y-if space_art {self.space_footer_height(r)}else{self.px(8.0)},news_n,self.px(8.0));
        p.row_start=start;
        let prompt=Rect::new(x0,y0-px*1.2,line_w,px*1.2+self.px(14.0));
        let bottom=if plate && p.input.trim().is_empty() {prompt.bottom()} else {visible.last().map_or(prompt.bottom(),|(rr,_)|rr.bottom())};
        let top=private.as_ref().map_or(prompt.y,|(head,_)|head-self.px(44.0));
        let reading=Rect::new(x0-self.px(14.0),top-self.px(5.0),line_w+self.px(28.0),bottom-top+self.px(10.0));
        let footer=if self.behavior.prompt.hints && private.is_none() {Rect::new(r.x+self.px(16.0),foot_y-self.px(18.0),(r.w-self.px(32.0)).max(0.0),self.px(28.0))} else {Rect::new(0.0,0.0,0.0,0.0)};
        let palette = if art {
            self.draw_home_art(scene,p,prompt,reading,footer)
        } else {
            p.reading_backdrop=None;
            let palette=crate::home_contrast::Palette::new(crate::art::Backdrop::Theme,paper,t.ink,t.dim,self.surface.signal);
            if palette.surface!=paper {
                let clip=scene.clip();
                scene.layer(Some(clip.map_or(r,|c|r.intersect(&c))));
                scene.reading_fields(
                    [(reading,self.px(56.0)),(footer,self.px(20.0))],
                    palette.veil,Some(palette.surface),
                );
                scene.layer(clip);
            }
            palette
        };
        let ink=palette.primary;
        // Text/selection stay opaque independently of the artwork veil. A faint
        // veil is not a per-pixel contrast guarantee; do not fade the glyphs
        // with it or add duplicate glyph draws that soften small typography.
        let mono = Style { font: self.f.ui, px, color: fade(ink, up), tracking: 0.0 };
        if let Some((head_y,lines))=private {
            let label=Style {font:self.f.strong,px:self.px(16.0),color:ink,tracking:0.0};
            let note=Style {font:self.f.ui,px:self.px(12.0),color:palette.secondary,tracking:0.0};
            let text_x=x0+self.px(66.0);
            self.draw_private_mark(scene,Rect::new(x0,head_y-self.px(42.0),self.px(52.0),self.px(58.0)),ink,palette.surface);
            self.fonts.draw(scene,label,text_x,head_y,"INCOGNITO");
            for (i,text) in lines.iter().enumerate() {self.fonts.draw(scene,note,text_x,head_y+self.px(26.0)+i as f32*self.px(18.0),text);}
        }
        let route_icon = self.live_key(&p.input).map(|k|k.look().0).unwrap_or(nus_render::text::icons::SEARCH);
        self.fonts.draw_icon(scene,route_icon,self.px(18.0),x0,y0-self.px(15.0),fade(ink,up));
        let caret_w = self.px(32.0);
        // The line scrolls to keep the caret in view.
        let room = line_w - caret_w - px;
        let n = p.input.chars().count();
        let at = p.cur.at(&p.input);
        let mut start = p.line.as_ref().map(|g| g.start).unwrap_or(0).min(at);
        // Each character measured once, summed: the line's widths in one
        // pass, not a measure per edge (the line runs to 2000 characters).
        let mut sum = Vec::with_capacity(n + 1);
        sum.push(0.0f32);
        let mut buf = [0u8; 4];
        for c in p.input.chars() {
            let w = self.fonts.measure(mono, c.encode_utf8(&mut buf));
            sum.push(sum.last().copied().unwrap_or(0.0) + w);
        }
        let width = |a: usize, b: usize| sum[b.min(n)] - sum[a.min(n)];
        while start < at && width(start, at) > room {
            start += 1;
        }
        let tail = &p.input[crate::field::byte_at(&p.input, start)..];
        let shown = self.fit(mono, tail, room);
        let tx = x0 + caret_w;
        let edges: Vec<f32> = (start..=n).map(|k| tx + width(start, k)).take_while(|e| *e <= tx + room + px).collect();
        // Opaque reverse selection has its own contrast-correct text.
        let mut selection_band=None;
        if let Some((a, b)) = p.cur.range(&p.input) {
            let (a, b) = (a.max(start), b.max(start));
            if let (Some(&ea), Some(&eb)) = (edges.get(a - start), edges.get((b - start).min(edges.len().saturating_sub(1)))) {
                let band = Rect::new(ea, y0 - px * 0.82, (eb - ea).max(0.0), px * 1.08);
                scene.rect(band, fade(palette.selection, up));
                selection_band=Some(band);
            }
        }
        if p.input.is_empty() {
            let hint=Style {color:fade(palette.secondary,up),px:self.px(16.0),..mono};
            let text=self.fit(hint,"Search the web or enter a URL",room-self.px(8.0));
            self.fonts.draw(scene,hint,tx+self.px(8.0),y0,&text);
        }
        self.fonts.draw(scene, mono, tx, y0, &shown);
        if let Some(band)=selection_band {
            let clip=scene.clip();scene.layer(Some(clip.map_or(band,|c|band.intersect(&c))));
            self.fonts.draw(scene,Style {color:fade(palette.selected,up),..mono},tx,y0,&shown);
            scene.layer(clip);
        }
        let tw = edges.get(at - start).map(|e| e - tx).unwrap_or(0.0);
        p.line = Some(LineGeom { rect: Rect::new(x0, y0 - px * 1.2, line_w, px * 1.8), start, edges });
        // The active edge follows the shared caret; the range wash stays still.
        if focused && p.space_focus.is_none() {
            let x = x0 + caret_w + tw + self.px(1.0);
            // The same pipe marks insertion or the active selection edge.
            self.draw_home_caret(scene, x, y0, px, up, p.since, palette.caret(self.caret_color(),selection_band.is_some_and(|b|b.contains(x,y0-1.0))),palette.surface);
        }
        scene.hline(x0, y0 + self.px(12.0), line_w, self.px(m::HAIRLINE), fade(palette.secondary, up));
        p.hits.clear();
        let label = self.label();
        let dim = Style { color: fade(palette.secondary, up), ..label };
        if plate && p.input.trim().is_empty() {
            self.draw_stops(scene, p, &rows, sel, up);
        } else {
            let y = y0 + self.px(30.0);
            let (mx, my) = self.mouse;
            if news_n > 0 {
                // The caption: since when, and how it goes.
                let since = self.news.since.filter(|s| crate::journal::now().saturating_sub(*s) < 7 * 86400).map(|s| format!("SINCE {}", crate::journal::when(s).to_uppercase())).unwrap_or_else(|| "SINCE LAST TIME".into());
                let cap = Style { color: fade(palette.accent, up), px: self.px(10.0), tracking: self.px(1.2), ..label };
                self.fonts.draw(scene, cap, x0, y + self.px(18.0), &format!("WHILE YOU WERE AWAY · {since} · ESC DISMISSES"));
            }
            for (rr,k) in visible {
                let row=&rows[k];
                let y=rr.y; let row_h=rr.h;
                if news_n>0 && k==news_n {scene.hline(x0,y-self.px(6.0),line_w,self.px(m::HAIRLINE),fade(palette.secondary,up));}
                let hot = k + 1 == sel || rr.contains(mx, my);
                if self.saved_detail(row).is_some() {
                    self.draw_saved_row_home(scene,rr,row,self.behavior.prompt.saved_preview && !self.behavior.prompt.compact,palette,up);
                    if hot { scene.outline(rr,self.px(1.0),fade(palette.accent,up)); }
                    p.hits.push((rr,k)); continue;
                }
                if k + 1 == sel {
                    scene.rect(Rect::new(x0 - self.px(10.0), y + self.px(6.0), self.px(2.0), row_h - self.px(12.0)), fade(palette.accent, up));
                }
                let base = y + row_h / 2.0 + self.px(4.0);
                let num_w = self.px(28.0);
                self.fonts.draw(scene, dim, x0, base, &row.num);
                let text = self.fit(label, &row.text, line_w - num_w);
                self.fonts.draw(scene, Style { color: fade(if hot {ink} else {palette.secondary},up), ..label }, x0 + num_w, base, &text);
                p.hits.push((rr, k));
            }
        }
        // The routes at the foot: marks, not a sentence. The one Enter
        // would take is lit; LAYOUT · ROUTE KEYS turns them off.
        p.keys.clear();
        if self.behavior.prompt.hints {
            self.draw_home_keys(scene, p, foot_y, up, palette, sel, rows.len());
        }
        if space_art {self.draw_space_controls(scene,p,palette.primary);}
        let _ = dim;
    }

    /// Which way Enter goes, from what is on the line. `None` is an empty
    /// line: nothing is lit, because nothing has been chosen yet.
    fn live_key(&self, input: &str) -> Option<Key> {
        let q = input.trim();
        if q.is_empty() {
            return None;
        }
        if q.starts_with('>') {
            return Some(Key::Shell);
        }
        if q.starts_with('?') {
            return Some(Key::Page);
        }
        if q.starts_with('@') {
            return Some(Key::Ask);
        }
        if std::path::Path::new(q).is_dir() || std::path::Path::new(q).is_file() {
            return Some(Key::Path);
        }
        if crate::prompt::looks_like_url(q) { return Some(Key::Page); }
        Some(match self.behavior.prompt.route {
            crate::prompt::Route::Assistant => Key::Ask,
            crate::prompt::Route::Web => Key::Page,
            crate::prompt::Route::Shell => Key::Shell,
            crate::prompt::Route::Automatic => {
                if crate::prompt::shell_syntax(q) && !crate::prompt::looks_like_url(q) { Key::Shell } else { Key::Page }
            }
        })
    }

    /// The routes, as a centred row of marks at the foot. Dim until one
    /// applies; the live one takes the signal and a rule under it. The
    /// pointer names a mark; a click puts its prefix on the line, so the
    /// row teaches the typing rather than describing it.
    fn draw_home_keys(&mut self, scene: &mut Scene, p: &mut HomePane, foot_y: f32, up: f32, palette: crate::home_contrast::Palette, sel: usize, rows_n: usize) {
        if crate::private::enabled() { p.keys.clear(); return; }
        let r = p.rect;
        let ink=palette.primary;
        let live = if sel > 0 { Some(Key::Rows) } else { self.live_key(&p.input) };
        let mut cells = vec![Key::Page, Key::Shell, Key::Ask];
        // The path mark earns its place only when the line names one.
        if live == Some(Key::Path) {
            cells.push(Key::Path);
        }
        if rows_n > 0 {
            cells.push(Key::Rows);
        }
        let isz = self.px(14.0);
        let gap = self.px(22.0);
        let label=Style {px:self.px(11.0),color:ink,..self.label()};
        let caption=|k:Key| match k {Key::Page=>"Search / URL",Key::Shell=>"Terminal",Key::Ask=>"Assistant",Key::Path=>"Project",Key::Rows=>"Actions"};
        let widths:Vec<f32>=cells.iter().map(|k|isz+self.px(7.0)+self.fonts.measure(label,caption(*k))).collect();
        let n = cells.len() as f32;
        let labels = widths.iter().sum::<f32>()+(n-1.0)*gap <= r.w-self.px(40.0);
        let total = if labels {widths.iter().sum::<f32>()} else {n*isz} + (n - 1.0) * gap;
        if total > r.w - self.px(40.0) {
            return;
        }
        let mut x = r.x + ((r.w - total) / 2.0).round();
        let y = (foot_y - isz).round();
        let (mx, my) = self.mouse;
        let signal = palette.accent;
        let reach_pad = self.px(10.0);
        for (index,cell) in cells.into_iter().enumerate() {
            let (icon, words) = cell.look();
            let cr = Rect::new(x, y, if labels {widths[index]} else {isz}, isz);
            let reach = crate::touch::grown(cr, reach_pad);
            let hot = reach.contains(mx, my);
            let on = live == Some(cell);
            let color = if on { signal } else if hot { ink } else { palette.secondary };
            self.fonts.draw_icon(scene, icon, isz, cr.x, cr.y, fade(color, up));
            if labels { self.fonts.draw(scene,Style {color:fade(color,up),..label},x+isz+self.px(7.0),y+isz-self.px(2.0),caption(cell)); }
            if on {
                // The same rule the rows use for the one that is picked.
                scene.rect(Rect::new(cr.x, cr.y + isz + self.px(5.0), isz, self.px(2.0)), fade(signal, up));
            }
            if hot {
                self.tip_words(reach, words);
                self.dirty = true;
            }
            p.keys.push((reach, cell));
            x += cr.w + gap;
        }
    }

    /// The same native pipe and cadence, with a color resolved for this art.
    fn draw_home_caret(&self, scene:&mut Scene, x:f32, baseline:f32, size:f32, alpha:f32, since:Instant, color:nus_render::Color, background:nus_render::Color) {
        if !self.caret_enabled.get() || (!self.window_focused && !self.painting_hatch) || alpha<=0.0 {return;}
        let weight=self.px(self.cursor.weight.clamp(1.0,6.0)).max(1.0);
        let r=Rect::new(x.round(),(baseline-size*0.8).round(),weight,(size*0.98).round().max(1.0));
        let opacity=self.caret_sample(since).opacity;
        let glow=self.cursor.glow.clamp(0.0,1.0)*if nus_render::policy::luminance(background)>0.5 {0.2} else {1.0};
        if opacity>0.0 {scene.caret(r,fade(color,alpha*opacity),glow,self.cursor.hdr_gain);}
    }

    fn draw_home_art(&mut self, scene: &mut Scene, p: &mut HomePane, prompt: Rect, reading: Rect, footer: Rect) -> crate::home_contrast::Palette {
        let key = self.behavior.home_art.clone();
        if self.art.as_ref().map(|a| a.key != key).unwrap_or(true) {
            self.art = Some(crate::art::Art::open(&key));
        }
        let r = p.rect;
        let t = self.theme.clone();
        let (mx, my) = self.mouse;
        let pointer = if r.contains(mx, my) { Some((mx - r.x, my - r.y)) } else { None };
        // The sky wants the clicks too (to name what was clicked), and keeps its own clock.
        let sky_taps = if key == "sky" { p.taps.clone() } else { Vec::new() };
        if key == "space" {
            self.sky_view.space_taps.extend(p.taps.iter().copied());
        }
        let sky_now = if key == "sky" { Some(self.sky_now_ms()) } else { None };
        let env = crate::art::Env {
            view_id: p.art_id,
            w: r.w,
            h: r.h,
            line: [reading.x-r.x, reading.y-r.y, reading.w, prompt.bottom()-reading.y],
            rows: (reading.bottom()-prompt.bottom()).max(0.0),
            pointer,
            typed: p.input.clone(),
            taps: std::mem::take(&mut p.taps),
            face: if t.mode == nus_render::Mode::Ink { "ink".into() } else { "paper".into() },
            paper: self.paper(),
            ink: t.ink,
            signal: self.surface.signal,
                signals: self.theme_edit.art,
            dim: t.dim,
            tint: t.tint,
            place: self.place(),
            now_ms: sky_now,
            weather: if key == "sky" { crate::weather::sample(self.behavior.sky_weather, self.place()) } else { None },
                pieces: Vec::new(),
            procs: Some(self.procs_shared()),
            scale: self.scale,
        };
        let reduced = self.motion.reduced();
        let (mut cmds, status) = {
            let art = self.art.as_mut().unwrap();
            art.tend();
            // Keep the completed composition visible when animation is disabled;
            // an initial frame can contain only the artwork's entrance delay.
            let cmds = if reduced { art.frame_at(env, 8.0) } else { art.frame(env) };
            (cmds, art.status.clone())
        };
        // The real sky: stars, planets, an eclipse, and what a click on them says.
        let sky_backdrop = if key == "sky" { self.sky_apply(&mut cmds, p.art_id, &sky_taps) } else { None };
        let requested=sky_backdrop.unwrap_or(self.art.as_ref().unwrap().backdrop);
        let hold=!p.input.is_empty() || crate::clock::since(self.last_key)<crate::sky::TYPING_HOLD;
        if p.reading_backdrop.as_ref().is_none_or(|(old,_)|*old!=key) || !hold {p.reading_backdrop=Some((key.clone(),requested));}
        let backdrop=p.reading_backdrop.as_ref().map_or(requested,|(_,b)|*b);
        let seed=backdrop.foreground(t.mode,t.ink,t.paper);
        let palette=crate::home_contrast::Palette::for_art(backdrop,self.paper(),seed,t.dim,self.surface.signal);
        // Preserve native sky's scheduling policy, but let the compositor own
        // reading protection for every background. There is no second sky-only
        // protection ABI to keep in sync with Home's current layout.
        let native_sky=key=="sky" && cmds.len()==1 && matches!(cmds[0],crate::art::Cmd::Atmosphere(..));
        if native_sky {
            for cmd in &mut cmds {if let crate::art::Cmd::Atmosphere(_,params,_,_,_)=cmd {
                params.reading_rect=[0.0;4];
                params.reading_strength=0.0;
            }}
        }
        let native_space=key=="space" && cmds.iter().any(|c|matches!(c,crate::art::Cmd::Space(..)));
        if native_space {
            let now=crate::clock::since(self.started).as_secs_f64();
            let eligible=self.space_controls_available() && self.art_budget()!=crate::power::Budget::Still;
            p.space_motion.environment(now,eligible,self.prompt_composing,reduced);
            if p.space_draft!=p.input {p.space_motion.typed(now);p.space_draft.clone_from(&p.input);}
            let frame=p.space_motion.frame(now);
            for cmd in &mut cmds {if let crate::art::Cmd::Space(_,params,_,_)=cmd {
                params.phase=frame.phase;params.blend=frame.blend;params.time=frame.time;
            }}
            p.space_drawn=Some(self.frames);
        } else {p.space_focus=None;}
        let commands = self.draw_art_cmds(scene, r, cmds);
        self.art.as_mut().unwrap().recycle_commands(commands);
        let clip=scene.clip();scene.layer(Some(clip.map_or(r,|c|r.intersect(&c))));
        // One weighted material: 10% under the prompt/results, 3% under the
        // footer, with no additive seam and no target-dependent opaque paper.
        scene.reading_fields_weighted(
            [(reading,self.px(56.0),1.0),
             (footer,self.px(20.0),crate::home_contrast::ART_FOOTER_WEIGHT)],
            palette.veil,
        );
        scene.layer(clip);
        if let Some(err) = status {
            let dim = Style { color: self.surface.signal, ..self.label() };
            let line = format!("ART · {} · {}", key.to_uppercase(), err);
            self.fonts.draw(scene, dim, r.x + self.px(28.0), r.bottom() - self.px(48.0), &line);
        }
        // Alive: keep drawing — as the power budget allows (power.rs).
        if native_space {
            let now=crate::clock::since(self.started).as_secs_f64();
            if let Some(wake)=p.space_motion.next_wake(now) {
                let cadence=if self.art_budget()==crate::power::Budget::Half {1.0/30.0}else{1.0/60.0};
                let delay=if p.space_motion.transitioning() {(wake-now).max(cadence)}else{(wake-now).max(0.001)};
                let at=crate::clock::now()+std::time::Duration::from_secs_f64(delay);
                self.art_deadline=Some(self.art_deadline.map_or(at,|old|old.min(at)));
            }
        } else if !reduced {
            if native_sky && crate::clock::since(self.last_key) < crate::sky::TYPING_HOLD {
                if self.art_budget() != crate::power::Budget::Still {
                    let at = self.last_key + crate::sky::TYPING_HOLD;
                    self.art_deadline = Some(self.art_deadline.map_or(at, |pending| pending.min(at)));
                }
            } else if native_sky {
                self.request_sky_frame();
            } else {
                self.request_art_frame();
            }
        }
        palette
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_view_identity_belongs_to_home_not_its_rectangle() {
        let mut first = HomePane::new();
        let second = HomePane::new();
        let id = first.art_id;
        first.rect = Rect::new(210.0, 40.0, 720.0, 900.0);
        assert_eq!(first.art_id, id);
        assert_ne!(first.art_id, second.art_id);
        assert_eq!(first.art_id >> 63, 0, "preview cards reserve the upper namespace");
    }

    #[test]
    fn urls_and_commands() {
        assert!(crate::prompt::looks_like_url("https://nus.dev"));
        assert!(crate::prompt::looks_like_url("localhost:8000"));
        assert!(crate::prompt::looks_like_url("docs.rs"));
        assert!(!crate::prompt::looks_like_url("cargo test -p nus-vt"));
        assert!(!crate::prompt::looks_like_url("./scripts/run.sh"));
        assert!(!crate::prompt::looks_like_url("C:\\Users\\seb"));
    }
}
