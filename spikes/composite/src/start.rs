//! Start is the recent-items picker on an empty browser-first prompt.
//! The optional launch Atlas is a separate surface in orrery_ui.rs.
//! This module also stores sessions and recent items.

use nus_render::text::icons;
use nus_render::theme::metric as m;
use nus_render::{Rect, Scene, Style, Theme};
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key as WKey, NamedKey};

use crate::anim::{base, Anim};
use crate::app::{App, Pane};

// ── Session and recent ───────────────────────────────────────────────────

/// One tab as saved: enough to bring it back.
#[derive(Clone, Debug, PartialEq)]
pub enum Saved {
    Shell { profile: String },
    Page { url: String, title: String },
    File { path: String },
    Ports,
    Downloads,
    Layout { path: String },
}

/// What a shell was doing when the session was saved: where, what was
/// running (and since when), and its screen as text (inline; a few KB).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShellState {
    pub cwd: Option<String>,
    pub running: Option<(String, u64)>,
    pub snapshot: Option<String>,
    /// The holder's id when the shell was held.
    pub held: Option<String>,
    /// The pane's NUS_PANE: a held shell keeps the one it was born with.
    pub pane: Option<String>,
}

fn shell_state_to_json(s: &ShellState) -> serde_json::Value {
    serde_json::json!({ "cwd": s.cwd, "cmd": s.running.as_ref().map(|r| r.0.clone()), "since": s.running.as_ref().map(|r| r.1), "snapshot": s.snapshot, "held": s.held, "pane": s.pane })
}

fn shell_state_from_json(v: &serde_json::Value) -> Option<ShellState> {
    if !v.is_object() {
        return None;
    }
    let st = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
    let running = match (st("cmd"), v.get("since").and_then(|x| x.as_u64())) {
        (Some(c), Some(at)) if !c.trim().is_empty() => Some((c, at)),
        _ => None,
    };
    Some(ShellState { cwd: st("cwd"), running, snapshot: st("snapshot"), held: st("held"), pane: st("pane") })
}

#[derive(Clone, Debug, Default)]
pub struct SavedTab {
    pub left: Option<Saved>,
    pub right: Option<Saved>,
    /// The shell's state, for a shell on either side.
    pub shell: Option<ShellState>,
    pub shell_right: Option<ShellState>,
    pub pinned: bool,
    /// Index of the parent tab in the session, for stacks.
    pub parent: Option<usize>,
    pub name: Option<String>,
    pub emoji: Option<String>,
    /// A colour the user chose, as #rrggbb.
    pub colour: Option<String>,
    /// …or one of the theme's shell family, by slot (tab menu).
    pub picked: Option<u8>,
    /// The page's container (pages only).
    pub container: Option<String>,
    /// Lives in the hatch.
    pub hatch: bool,
    /// The right pane's width, once dragged.
    pub split: Option<f32>,
    /// A shell stack's place in the signal's family (shell_colors.rs).
    pub shell_slot: Option<u8>,
    /// Not a tab: the window's anchor (anchor.rs), its pane in `left` and
    /// its width in `split`. Older builds restore it as a plain tab.
    pub anchor: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    /// Tiled tabs by index, in tiling order (empty = none).
    pub tiles: Vec<usize>,
    /// The tiling's shape over those indexes, rules where they were left.
    /// None (an older session): the template for `tiles`.
    pub tile_shape: Option<crate::tiles::Node<usize>>,
    /// The window's container.
    pub container: String,
    /// The other windows open at the time, each with its own tabs; they
    /// come back as windows when this one restores.
    pub others: Vec<Session>,
    /// The folder the window was bound to, if any.
    pub folder: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub item: Saved,
    pub when: u64,
    /// How many times it was visited (pages) or opened (shells).
    pub visits: u32,
}

fn profile_dir() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn saved_to_json(s: &Saved) -> serde_json::Value {
    match s {
        Saved::Shell { profile } => serde_json::json!({ "kind": "shell", "profile": profile }),
        Saved::Page { url, title } => serde_json::json!({ "kind": "page", "url": url, "title": title }),
        Saved::File { path } => serde_json::json!({ "kind": "file", "path": path }),
        Saved::Ports => serde_json::json!({ "kind": "ports" }),
            Saved::Downloads => serde_json::json!({ "kind": "downloads" }),
        Saved::Layout { path } => serde_json::json!({ "kind": "layout", "path": path }),
    }
}

fn saved_from_json(v: &serde_json::Value) -> Option<Saved> {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    match v.get("kind").and_then(|k| k.as_str())? {
        "shell" => Some(Saved::Shell { profile: s("profile") }),
        "page" => Some(Saved::Page { url: s("url"), title: s("title") }),
        "file" => Some(Saved::File { path: s("path") }),
        "ports" => Some(Saved::Ports),
            "downloads" => Some(Saved::Downloads),
        "layout" => Some(Saved::Layout { path: s("path") }),
        _ => None,
    }
}

impl SavedTab {
    pub fn to_value(&self) -> serde_json::Value {
        let t = self;
        serde_json::json!({
                    "left": t.left.as_ref().map(saved_to_json),
                    "right": t.right.as_ref().map(saved_to_json),
                    "shell": t.shell.as_ref().map(shell_state_to_json),
                    "shell_right": t.shell_right.as_ref().map(shell_state_to_json),
                    "pinned": t.pinned,
                    "parent": t.parent,
                    "name": t.name,
                    "emoji": t.emoji,
                    "colour": t.colour,
                    "picked": t.picked,
                    "container": t.container,
                    "split": t.split,
                    "shell_slot": t.shell_slot,
                    "hatch": t.hatch,
                    "anchor": t.anchor,
                })
    }
}

/// When the last session was saved (unix seconds), for what counts as news.
pub fn last_saved() -> Option<u64> {
    let text = crate::protected_state::read_text(&profile_dir().join("session.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("saved").and_then(|s| s.as_u64())
}

impl Session {
    pub fn load() -> Option<Session> {
        let text = crate::protected_state::read_text(&profile_dir().join("session.json")).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        Session::from_value(&v)
    }

    /// One window's session from its JSON (the file's root, or one of `windows`).
    pub fn from_value(v: &serde_json::Value) -> Option<Session> {
        let tabs = v
            .get("tabs")?
            .as_array()?
            .iter()
            .map(|t| SavedTab {
                left: t.get("left").and_then(saved_from_json),
                right: t.get("right").and_then(saved_from_json),
                shell: t.get("shell").and_then(shell_state_from_json),
                shell_right: t.get("shell_right").and_then(shell_state_from_json),
                pinned: t.get("pinned").and_then(|p| p.as_bool()).unwrap_or(false),
                parent: t.get("parent").and_then(|p| p.as_u64()).map(|p| p as usize),
                name: t.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()),
                emoji: t.get("emoji").and_then(|v| v.as_str()).map(|s| s.to_string()),
                colour: t.get("colour").and_then(|v| v.as_str()).map(|s| s.to_string()),
                picked: t.get("picked").and_then(|v| v.as_u64()).and_then(|v| u8::try_from(v).ok()).filter(|&v| (v as usize) < crate::shell_colors::SLOTS),
                container: t.get("container").and_then(|v| v.as_str()).map(|s| s.to_string()),
                split: t.get("split").and_then(|v| v.as_f64()).map(|v| v as f32),
                shell_slot: t.get("shell_slot").and_then(|v| v.as_u64()).and_then(|v| u8::try_from(v).ok()).filter(|&v| (v as usize) < crate::shell_colors::SLOTS),
                hatch: t.get("hatch").and_then(|v| v.as_bool()).unwrap_or(false),
                anchor: t.get("anchor").and_then(|v| v.as_bool()).unwrap_or(false),
            })
            .collect();
        let tiles = v.get("tiles").and_then(|t| t.as_array()).map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()).unwrap_or_default();
        let container = v.get("container").and_then(|c| c.as_str()).unwrap_or(crate::containers::PERSONAL).to_string();
        let others = v.get("windows").and_then(|w| w.as_array()).map(|a| a.iter().filter_map(Session::from_value).collect()).unwrap_or_default();
        let folder = v.get("folder").and_then(|f| f.as_str()).map(|s| s.to_string());
        let tile_shape = v.get("tile_shape").and_then(|s| serde_json::from_value(s.clone()).ok());
        Some(Session { tabs, active: v.get("active").and_then(|a| a.as_u64()).unwrap_or(0) as usize, tiles, tile_shape, container, others, folder })
    }

    pub fn save(&self) {
        if crate::private::enabled() { return; }

        let mut v = self.to_value();
        v["saved"] = serde_json::json!(now());
        let _ = std::fs::create_dir_all(profile_dir());
        let _ = crate::protected_state::write_json(&profile_dir().join("session.json"), &v);
    }

    /// This window's session as JSON, the other windows under `windows`.
    pub fn to_value(&self) -> serde_json::Value {
        let tabs: Vec<serde_json::Value> = self.tabs.iter().map(SavedTab::to_value).collect();
        serde_json::json!({ "tabs": tabs, "active": self.active, "tiles": self.tiles, "tile_shape": self.tile_shape, "container": self.container, "folder": self.folder, "windows": self.others.iter().map(Session::to_value).collect::<Vec<_>>() })
    }

    pub fn summary(&self) -> String {
        let shells = self.tabs.iter().filter(|t| matches!(t.left, Some(Saved::Shell { .. }))).count();
        let pages = self.tabs.iter().filter(|t| matches!(t.left, Some(Saved::Page { .. }))).count()
            + self.tabs.iter().filter(|t| matches!(t.right, Some(Saved::Page { .. }))).count();
        let mut parts = Vec::new();
        if shells > 0 {
            parts.push(format!("{shells} shell{}", if shells == 1 { "" } else { "s" }));
        }
        if pages > 0 {
            parts.push(format!("{pages} page{}", if pages == 1 { "" } else { "s" }));
        }
        parts.join(" · ")
    }
}

pub fn load_recent() -> Vec<Recent> {
    let Ok(text) = crate::protected_state::read_text(&profile_dir().join("recent.json")) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| Some(Recent { item: saved_from_json(r)?, when: r.get("when").and_then(|w| w.as_u64()).unwrap_or(0), visits: r.get("visits").and_then(|v| v.as_u64()).unwrap_or(1) as u32 }))
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_recent(list: &[Recent]) {
    let v: Vec<serde_json::Value> = list
        .iter()
        .map(|r| {
            let mut j = saved_to_json(&r.item);
            j["when"] = serde_json::json!(r.when);
            j["visits"] = serde_json::json!(r.visits);
            j
        })
        .collect();
    let _ = std::fs::create_dir_all(profile_dir());
    let _ = crate::protected_state::write_json(&profile_dir().join("recent.json"), &v);
}

// ── The modal ────────────────────────────────────────────────────────────

pub struct Start {
    pub input: String,
    pub sel: usize,
    cur: crate::field::Cursor,
    rise: Anim,
    // Snapshot the choices once. A newly visited page or a held shell
    // exiting between paint and Enter must not change the chosen action.
    choices: Vec<(StartRow, String, String)>,
    matches: Vec<usize>,
    pub(crate) panel: Option<Rect>,
    close: Option<Rect>,
    pub(crate) field: Option<(Rect, f32)>,
    pub(crate) rows: Vec<(Rect, usize)>,
    pages: Vec<(Rect, usize)>,
}

#[derive(Clone, Debug)]
enum StartRow {
    Restore,
    Recent(Saved),
    Held(nus_pty::hold::Info),
}

fn recent_text(item: &Saved) -> (String, String) {
    match item {
        Saved::Shell { profile } => (profile.clone(), "Shell".into()),
        Saved::Ports => ("Ports".into(), "Local servers".into()),
        Saved::Downloads => ("Downloads".into(), "Files".into()),
        Saved::File { path } | Saved::Layout { path } => {
            let file = std::path::Path::new(path);
            let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(path);
            if matches!(item, Saved::Layout { .. }) {
                (name.trim_end_matches(".nus.luau").to_string(), "Layout".into())
            } else {
                let dir = file.parent().and_then(|p| p.file_name()).and_then(|d| d.to_str()).unwrap_or("File");
                (name.to_string(), dir.to_string())
            }
        }
        Saved::Page { url, title } => {
            let parsed = url::Url::parse(url).ok();
            let host = parsed.as_ref().and_then(|u| u.host_str()).unwrap_or("").trim_start_matches("www.");
            let name = if title.trim().is_empty() {
                if host.is_empty() { "Untitled page" } else { host }
            } else { title.trim() };
            let detail = if host.is_empty() || name == host { "Page" } else { host };
            (name.to_string(), detail.to_string())
        }
    }
}

impl Start {
    fn new(choices: Vec<(StartRow, String, String)>) -> Self {
        Self {
            input: String::new(), sel: 0, cur: Default::default(), rise: Anim::at(0.0),
            matches: (0..choices.len()).collect(), choices,
            panel: None, close: None, field: None, rows: Vec::new(), pages: Vec::new(),
        }
    }

    fn filter(&mut self) {
        let q = self.input.trim().to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        self.matches = self.choices.iter().enumerate().filter_map(|(i, (action, name, detail))| {
            let extra = match action {
                StartRow::Recent(Saved::Page { url, .. }) => url.as_str(),
                StartRow::Recent(Saved::File { path } | Saved::Layout { path }) => path.as_str(),
                StartRow::Held(_) => "held shell",
                _ => "",
            };
            (hit(name) || hit(detail) || hit(extra)).then_some(i)
        }).collect();
        self.sel = 0;
        self.rows.clear();
        self.pages.clear();
    }

    fn step(&mut self, down: bool, wrap: bool) {
        let end = self.matches.len().saturating_sub(1);
        self.sel = match (down, wrap) {
            (true, true) if self.sel == end => 0,
            (false, true) if self.sel == 0 => end,
            (true, _) => (self.sel + 1).min(end),
            (false, _) => self.sel.saturating_sub(1),
        };
    }

    fn selected(&self) -> Option<&StartRow> {
        self.matches.get(self.sel).map(|&i| &self.choices[i].0)
    }
}

impl App {
    pub fn open_start(&mut self) {
        if crate::private::enabled() { return; }
        self.palette = None;
        let mut choices = Vec::new();
        if let Some(session) = &self.last_session {
            let count = session.tabs.iter().filter(|t| !t.anchor && !t.hatch && t.left.is_some()).count();
            if count > 0 && !self.atlas_used && !self.restores_at_launch() {
                let detail = format!("{count} tab{}", if count == 1 { "" } else { "s" });
                choices.push((StartRow::Restore, "Restore last session".into(), detail));
            }
        }
        for info in self.held_loose() {
            let title = format!("{} · still running", info.program);
            let detail = info.cwd.clone().unwrap_or_else(|| "Held shell".into());
            choices.push((StartRow::Held(info), title, detail));
        }
        let mut seen = std::collections::HashSet::new();
        for r in &self.recent {
            let key = match &r.item {
                Saved::Shell { profile } => profile.as_str(),
                Saved::Page { url, .. } => url.as_str(),
                Saved::File { path } | Saved::Layout { path } => path.as_str(),
                _ => "",
            };
            if !seen.insert((std::mem::discriminant(&r.item), key)) { continue; }
            let (title, detail) = recent_text(&r.item);
            choices.push((StartRow::Recent(r.item.clone()), title, detail));
        }
        let mut state = Start::new(choices);
        state.rise.replay(0.0, 1.0, self.motion.dur(base::PALETTE));
        self.start = Some(state);
        self.dirty = true;
    }

    fn start_commit(&mut self) {
        let Some(row) = self.start.as_ref().and_then(Start::selected).cloned() else { return };
        self.start = None;
        match row {
            StartRow::Restore => {
                self.atlas_used = true;
                self.restore_session();
            }
            StartRow::Recent(Saved::Page { url, .. }) => self.open_url(&url, true),
            StartRow::Recent(Saved::File { path }) => self.open_file(std::path::Path::new(&path), false),
            StartRow::Recent(Saved::Ports) => self.expand_board(),
            StartRow::Recent(Saved::Downloads) => self.open_downloads(),
            StartRow::Recent(Saved::Layout { path }) => self.open_layout(std::path::Path::new(&path)),
            StartRow::Recent(Saved::Shell { profile }) => {
                let idx = self.profiles.iter().position(|p| p.name == profile).unwrap_or(self.behavior.default_profile);
                self.new_tab(idx);
            }
            StartRow::Held(info) => self.attach_held(info),
        }
        self.dirty = true;
    }

    /// A saved shell, back: attached to its holder when that is still
    /// running (the ring replays, nothing was cut); else a fresh shell in
    /// its folder with the snapshot laid down and the cut-off chip.
    pub(crate) fn restore_shell(&mut self, idx: usize, s: &ShellState) -> Option<crate::app::TermPane> {
        if let Some(id) = &s.held {
            let dir = crate::app::App::hold_dir();
            if let Some(info) = nus_pty::hold::Info::read(&dir, id) {
                if info.alive(&dir) {
                    if let Ok(mut t) = self.new_term_pane_attached(false, info) {
                        if let Some(p) = &s.pane {
                            t.pane_uid = p.clone();
                        }
                        return Some(t);
                    }
                }
            }
        }
        let mut t = self.new_term_pane_at(false, idx, s.cwd.clone()).ok()?;
        self.restore_shell_state(&mut t, s);
        Some(t)
    }

    /// The snapshot as dim history above the fresh prompt, and the cut-off
    /// chip when a command was still running at save time.
    pub(crate) fn restore_shell_state(&mut self, t: &mut crate::app::TermPane, s: &ShellState) {
        if let Some(text) = s.snapshot.as_ref() {
            self.lay_snapshot(t, text);
        }
        let mode = self.behavior.cutoff;
        if let (Some((cmd, at)), true) = (&s.running, mode != crate::settings::CutOff::Off) {
            let cwd = s.cwd.clone().unwrap_or_default();
            let (kind, resume, label) = match self.rules.on_cutoff(cmd, &cwd) {
                Some((label, resume)) => (crate::cutoff::Kind::RunAgain, resume, label),
                None => crate::cutoff::resume_for(cmd, &cwd, *at),
            };
            match mode {
                crate::settings::CutOff::RunAgain => t.type_at_prompt = Some(format!("{resume}\r")),
                _ => {
                    let line = t.term.grid().abs_row(t.term.cursor().row);
                    t.cutoff = Some(crate::cutoff::CutOff { cmd: crate::cutoff::oneline(cmd), at: *at, kind, resume, label, line });
                }
            }
        }
    }

    pub(crate) fn restore_session_pub(&mut self) {
        self.restore_session();
    }

    /// Bring the saved tabs back: shells restart on their profile, pages
    /// reload, stacks and pins are kept. Scrollback restore is v1.
    fn restore_session(&mut self) {
        let Some(sess) = self.last_session.clone() else { return };
        if self.containers.iter().any(|c| c.name == sess.container) {
            self.container = sess.container.clone();
            self.register_window();
        }
        // The folder the window was bound to.
        if let Some(f) = sess.folder.as_ref().map(std::path::PathBuf::from).filter(|f| f.is_dir()) {
            self.workspace = Some(f);
            self.auto_name_key = None;
        }
        let mut ids: Vec<Option<u64>> = Vec::new();
        for t in &sess.tabs {
            // Persistent sidebar pages are opened on demand. Shell pins still restore.
            if t.pinned && !matches!(t.left,Some(Saved::Shell{..})|Some(Saved::File{..})) && self.pins.items.iter().any(|p|match (&p.target,&t.left) {
                (crate::pins::Target::Page{url,container},Some(Saved::Page{url:old,..}))=>url==old&&t.container.as_ref().unwrap_or(&sess.container)==container,
                (crate::pins::Target::Ports,Some(Saved::Ports))|(crate::pins::Target::Downloads,Some(Saved::Downloads))=>true,
                _=>false,
            }) {ids.push(None);continue;}
            let container = t.container.clone().filter(|c| self.containers.iter().any(|k| &k.name == c)).unwrap_or_else(|| self.container.clone());
            let left = match &t.left {
                Some(Saved::Shell { profile }) => {
                    let idx = self.profiles.iter().position(|p| &p.name == profile).unwrap_or(self.behavior.default_profile);
                    let state = t.shell.clone().unwrap_or_default();
                    self.restore_shell(idx, &state).map(Pane::Term)
                }
                Some(Saved::Page { url, .. }) => self.restored_web_pane_in(url, &container).map(Pane::Web),
                Some(Saved::File { path }) => {
                    let mut e = crate::editor::EditorPane::new(nus_render::Rect::new(0.0, 0.0, 1.0, 1.0));
                    e.open(std::path::Path::new(path)).ok().map(|_| Pane::Editor(e))
                }
                Some(Saved::Downloads) => Some(Pane::Downloads(Default::default())),
                Some(Saved::Ports) => Some(Pane::Ports(crate::ports::PortsPane { rect: nus_render::Rect::new(0.0, 0.0, 1.0, 1.0) })),
                Some(Saved::Layout { .. }) | None => None,
            };
            let Some(left) = left else {
                ids.push(None);
                continue;
            };
            if t.anchor && self.anchor.is_none() {
                self.anchor = Some(crate::anchor::Anchor { host: None, parked: Some(left), w: t.split });
                ids.push(None);
                continue;
            }
            let right = match &t.right {
                Some(Saved::Page { url, .. }) => {
                    let container = self.container.clone();
                    self.restored_web_pane_in(url, &container).map(Pane::Web)
                }
                Some(Saved::Shell { profile }) => {
                    let idx = self.profiles.iter().position(|p| &p.name == profile).unwrap_or(self.behavior.default_profile);
                    let state = t.shell_right.clone().unwrap_or_default();
                    self.restore_shell(idx, &state).map(Pane::Term)
                }
                Some(Saved::File { path }) => {
                    let mut e = crate::editor::EditorPane::new(nus_render::Rect::new(0.0, 0.0, 1.0, 1.0));
                    e.open(std::path::Path::new(path)).ok().map(|_| Pane::Editor(e))
                }
                Some(Saved::Downloads) => Some(Pane::Downloads(Default::default())),
                Some(Saved::Ports) => Some(Pane::Ports(crate::ports::PortsPane { rect: nus_render::Rect::new(0.0, 0.0, 1.0, 1.0) })),
                Some(Saved::Layout { .. }) | None => None,
            };
            let mut tab = self.make_tab(left, right);
            // The stack's color from last time, under today's theme.
            if t.shell_slot.is_some() && tab.shell_slot.is_some() {
                tab.shell_slot = t.shell_slot;
                tab.look = self.look_with(&tab.left, None, t.shell_slot);
                Self::fit_palette(&self.theme, &mut tab);
            }
            tab.pinned = t.pinned;
            tab.name = t.name.clone();
            tab.emoji = t.emoji.clone();
            tab.split_w = t.split;
            tab.hatch = t.hatch;
            if let Some(c) = t.colour.as_deref().and_then(crate::surface::parse_hex) {
                tab.tint = Some(c);
                tab.look.signal = Some(c);
                tab.look.bg = Some(App::tab_tint(self.theme.mode, c));
            }
            if let Some(slot) = t.picked {
                tab.picked = Some(slot);
                tab.tint = None;
                tab.look = self.shell_color(Some(slot)).unwrap_or(tab.look);
                Self::fit_palette(&self.theme, &mut tab);
            }
            if let Some(p) = t.parent.and_then(|p| ids.get(p).copied().flatten()) {
                tab.parent = Some(p);
            }
            ids.push(Some(tab.id));
            self.tabs.push(tab);
        }
        let n = self.tabs.len();
        if n > 0 {
            let first_new = n - ids.iter().filter(|i| i.is_some()).count();
            let tiled: Vec<u64> = sess.tiles.iter().filter_map(|&k| ids.get(k).copied().flatten()).collect();
            // The saved shape when every tab in it came back; else the template.
            let shaped = sess.tile_shape.as_ref().and_then(|s| s.map(&|k| ids.get(k).copied().flatten())).map(|root| crate::tiles::Tiling { root });
            self.tiling = shaped.filter(|t| t.ids().len() >= 2).or_else(|| crate::tiles::Tiling::of(&tiled));
            self.activate((first_new + sess.active).min(n - 1));
        }
        // The other windows come back too: the host spawns one per session.
        if !sess.others.is_empty() {
            self.spawn_sessions.extend(sess.others.clone());
        }
        self.layout();
    }

    /// A restored window drops the idle shell it was born with, once the
    /// session's tabs are in and that shell has reached its prompt (polled
    /// from tick while `drop_birth` is set).
    pub(crate) fn drop_birth_shell(&mut self) {
        if self.tabs.len() < 2 {
            self.drop_birth = false;
            return;
        }
        if matches!(&self.tabs[0].left, Pane::Home(_)) {
            self.anchor_release(0);
            self.tabs.remove(0);
            self.active = self.active.saturating_sub(1);
            self.tab_removed(0);
            self.drop_birth = false;
            self.layout();
            return;
        }
        if !matches!(&self.tabs[0].left, Pane::Term(t) if t.term.at_prompt()) {
            return;
        }
        self.drop_birth = false;
        let idle = matches!(&self.tabs[0].left, Pane::Term(t) if t.term.at_prompt() && t.pty.foreground_process().is_none()) && self.tabs[0].right.is_none();
        if idle {
            self.anchor_release(0);
            let mut tab = self.tabs.remove(0);
            if let Pane::Term(t) = &mut tab.left {
                if t.pty.held_id().is_some() {
                    t.pty.kill();
                }
            }
            self.active = self.active.saturating_sub(1);
            self.tab_removed(0);
            self.layout();
        }
    }

    fn session_pane(&self, p: &Pane) -> Option<Saved> {
        match p {
            Pane::Term(t) => Some(Saved::Shell { profile: self.profiles.get(t.profile).map(|p| p.name.clone()).unwrap_or_default() }),
            Pane::Web(w) => {
                let s = w.tab.shared.borrow();
                Some(Saved::Page { url: s.url.clone(), title: s.title.clone() })
            }
            Pane::Editor(e) => e.buf().and_then(|b| b.path.as_ref()).map(|p| Saved::File { path: p.display().to_string() }),
            Pane::Ports(_) => Some(Saved::Ports),
            Pane::Downloads(_) => Some(Saved::Downloads),
            _ => None,
        }
    }

    /// Count regular tabs eligible for the next quit snapshot without
    /// copying terminal scrollback or inspecting the previous launch.
    pub(crate) fn session_tab_count(&self) -> usize {
        self.tabs.iter().filter(|t| !t.hatch && t.peek.is_none() && self.session_pane(&t.left).is_some()).count()
    }

    /// This window's tabs as a session, without writing it.
    pub(crate) fn session_snapshot(&self) -> Session {
        let saved = |p: &Pane| self.session_pane(p);
        // A shell's state: cwd, what is running, and its screen as text under
        // profile/session/, so restore can lay it down and offer the cut-off chip.
        let state = |p: &Pane, id: u64, side: &str| match p {
            Pane::Term(t) => {
                let running = match (t.running_since, t.running_at) {
                    (Some(_), Some(at)) => t.term.marks.iter().rev().find(|m| m.kind == nus_vt::MarkKind::CommandStart).map(|b| (t.term.command_text(b), at)).filter(|(c, _)| !c.trim().is_empty()),
                    _ => None,
                };
                // Inline, not a file: a file keyed by tab id is overwritten by
                // the next launch's first save before restore gets to read it.
                let _ = (id, side);
                let text = t.snapshot_text(400);
                let snapshot = (!text.is_empty()).then_some(text);
                Some(ShellState { cwd: t.term.cwd.clone(), running, snapshot, held: t.pty.held_id().map(String::from), pane: Some(t.pane_uid.clone()) })
            }
            _ => None,
        };
        let listed: Vec<&crate::app::Tab> = self.tabs.iter().filter(|t| t.peek.is_none()).collect();
        let index_of = |id: u64| listed.iter().position(|t| t.id == id);
        // The tab holding the anchor saves its own right pane; the anchor
        // goes last, as an entry of its own.
        let host = self.anchor.as_ref().and_then(|a| a.host);
        let mut tabs: Vec<SavedTab> = listed
            .iter()
            .map(|t| {
                let hosting = host == Some(t.id);
                let right = if hosting { t.held_right.as_ref() } else { t.right.as_ref() };
                let split = if hosting { t.held_split_w } else { t.split_w };
                SavedTab { left: saved(&t.left), right: right.and_then(saved), shell: state(&t.left, t.id, "l"), shell_right: right.and_then(|p| state(p, t.id, "r")), pinned: t.pinned, parent: t.parent.and_then(index_of), name: t.name.clone(), emoji: t.emoji.clone(), colour: t.tint.map(crate::surface::hex), picked: t.picked, container: match &t.left { Pane::Web(w) => Some(w.container.clone()), _ => None }, split, hatch: t.hatch, shell_slot: t.shell_slot, anchor: false }
            })
            .filter(|t| t.left.is_some())
            .collect();
        if let Some(a) = self.anchor.as_ref() {
            let lent = a.host.and_then(|h| self.tabs.iter().find(|t| t.id == h)).and_then(|t| t.right.as_ref().map(|p| (p, t.split_w)));
            if let Some((p, w)) = lent.or_else(|| a.parked.as_ref().map(|p| (p, a.w))) {
                let container = match p { Pane::Web(w) => Some(w.container.clone()), _ => None };
                tabs.push(SavedTab { left: saved(p), shell: state(p, 0, "a"), split: w, container, anchor: true, ..Default::default() });
            }
        }
        let tabs: Vec<SavedTab> = tabs.into_iter().filter(|t| t.left.is_some()).collect();
        let tiles = self.tiling.as_ref().map(|t| t.ids().iter().filter_map(|&id| index_of(id)).collect()).unwrap_or_default();
        let tile_shape = self.tiling.as_ref().and_then(|t| t.root.map(&|id| index_of(id)));
        Session { tabs, active: self.active, tiles, tile_shape, container: self.container.clone(), others: self.other_sessions.clone(), folder: self.workspace.as_ref().map(|w| w.to_string_lossy().to_string()) }
    }

    /// Save the current tabs as the session (called when tabs change).
    pub(crate) fn save_session(&self) {
        if crate::private::enabled() { return; }
        if !self.behavior.remember {
            return;
        }
        self.session_snapshot().save();
    }

    /// Remember a page or shell in the recent list (deduped, newest first).
    pub(crate) fn remember(&mut self, item: Saved) {
        if crate::private::enabled() { return; }
        if let Saved::Page { url, .. } = &item {
            if url.is_empty() || url.starts_with("http://127.0.0.1:9229") {
                return;
            }
        }
        let same = |r: &Recent| match (&r.item, &item) {
            (Saved::Page { url: a, .. }, Saved::Page { url: b, .. }) => a == b,
            (Saved::Shell { profile: a }, Saved::Shell { profile: b }) => a == b,
            _ => false,
        };
        let visits = self.recent.iter().find(|r| same(r)).map(|r| r.visits + 1).unwrap_or(1);
        self.recent.retain(|r| !same(r));
        self.recent.insert(0, Recent { item, when: now(), visits });
        // History for the palette: keep plenty; the atlas shows the top anyway.
        self.recent.truncate(2000);
        save_recent(&self.recent);
    }

    pub fn start_key(&mut self, ev: &crate::app::KeyIn) -> bool {
        let Some(s) = self.start.as_mut() else { return false };
        if ev.state != ElementState::Pressed { return true; }
        self.dirty = true;
        let took = crate::field::edit_at(&mut s.input, &mut s.cur, ev, self.mods, 2000);
        if took.changed() { s.filter(); }
        if took.taken() { return true; }
        match &ev.logical_key {
            WKey::Named(NamedKey::Escape) if !ev.repeat => {
                if s.input.is_empty() {
                    self.page_menu_keys.insert(ev.physical_key);
                    self.start = None;
                } else {
                    s.input.clear();
                    s.cur = Default::default();
                    s.filter();
                }
            }
            WKey::Named(NamedKey::Enter) if !ev.repeat && s.selected().is_some() => {
                self.page_menu_keys.insert(ev.physical_key);
                self.start_commit();
            }
            WKey::Named(NamedKey::ArrowDown) => s.step(true, false),
            WKey::Named(NamedKey::ArrowUp) => s.step(false, false),
            WKey::Named(NamedKey::Tab) => s.step(!self.mods.shift_key(), true),
            _ => {}
        }
        true
    }

    pub fn start_mouse(&mut self, button: MouseButton, state: ElementState, x: f32, y: f32) -> bool {
        let Some(s) = self.start.as_ref() else { return false };
        if state != ElementState::Pressed || button != MouseButton::Left { return true; }
        if let Some(&(_, i)) = s.rows.iter().find(|(r, _)| r.contains(x, y)) {
            self.start.as_mut().unwrap().sel = i;
            self.start_commit();
        } else if let Some(&(_, i)) = s.pages.iter().find(|(r, _)| r.contains(x, y)) {
            self.start.as_mut().unwrap().sel = i;
        } else if let Some((_, origin)) = s.field.filter(|(r, _)| r.contains(x, y)) {
            let style = self.ui();
            let prefix = |i| self.fonts.measure_as_is(style, &s.input[..crate::field::byte_at(&s.input, i)]);
            let (mut lo, mut hi) = (0, s.input.chars().count());
            while lo < hi {
                let mid = (lo + hi) / 2;
                if x - origin > (prefix(mid) + prefix(mid + 1)) / 2.0 { lo = mid + 1; } else { hi = mid; }
            }
            let s = self.start.as_mut().unwrap();
            s.cur.move_to(&s.input, lo, self.mods.shift_key());
        } else if s.panel.is_some_and(|r| !r.contains(x, y)) || s.close.is_some_and(|r| r.contains(x, y)) {
            self.start = None;
        }
        self.dirty = true;
        true
    }

    /// Shared Atlas frame: the arrival uses this same card, not another modal.
    pub(crate) fn draw_atlas_frame(&self, scene: &mut Scene, r: Rect, alpha: f32) {
        let ink=crate::app::fade(self.theme.ink,alpha);
        scene.rect(Rect::new(r.x+self.px(8.0),r.y+self.px(8.0),r.w,r.h),ink);
        scene.rect(r,crate::app::fade(self.theme.paper,alpha));
        scene.outline(r,self.px(m::FLOATING),ink);
    }

    pub fn draw_start(&mut self, scene: &mut Scene) {
        let Some(mut st) = self.start.take() else { return };
        let (w, h) = (self.target.size.0 as f32, self.target.size.1 as f32);
        let t = self.theme.clone();
        let (ui, strong) = (self.ui(), self.ui_strong());
        let dim = Style { color: t.dim, ..self.label() };
        let pad = self.px(16.0).min(w * 0.05).min(h * 0.05);
        let width = self.px(560.0).min(w - pad * 2.0);
        let gap = self.px(10.0);
        let icon = self.px(16.0);
        let line = self.px(48.0).max(ui.px + gap * 2.0);
        let foot = self.px(36.0).max(dim.px + gap * 2.0);
        let row = self.px(38.0).max(ui.px + gap * 2.0);
        let capacity = (((h - pad * 2.0 - line - foot) / row).floor() as usize).clamp(1, 9);
        let page = st.sel / capacity * capacity;
        let end = (page + capacity).min(st.matches.len());
        let height = |n: usize| line + foot + n.clamp(1, capacity) as f32 * row;
        // Keep the field still while results come and go below it.
        let top = ((h - height(st.choices.len())) * 0.38).max(pad);
        let rise = st.rise.value();
        let bh = height(end - page);
        let y = (top + (1.0 - rise) * gap).min(h - pad - bh).max(pad);
        let r = Rect::new(((w - width) / 2.0).round(), y.round(), width, bh);
        st.panel = Some(r);
        st.rows.clear();
        st.pages.clear();
        scene.layer(None);
        scene.rect(Rect::new(0.0, 0.0, w, h), Theme::with_alpha(t.scrim, t.scrim[3] * rise));
        self.draw_atlas_frame(scene, r, 1.0);

        let close = Rect::new(r.right() - line, r.y, line, line);
        st.close = Some(close);
        let inset = (line - icon) / 2.0;
        self.fonts.draw_icon(scene, icons::SEARCH, icon, r.x + pad, r.y + inset, t.ink);
        self.fonts.draw_icon(scene, icons::CLOSE, icon, close.x + inset, close.y + inset, t.ink);
        let x = r.x + pad + icon + gap;
        let field = Rect::new(x, r.y, (close.x - x).max(1.0), line);
        let base = r.y + line * 0.5 + ui.px * 0.35;
        let prefix = |i| self.fonts.measure_as_is(ui, &st.input[..crate::field::byte_at(&st.input, i)]);
        let caret = prefix(st.cur.at(&st.input));
        let origin = x - (caret + gap - field.w).max(0.0);
        st.field = Some((field, origin));
        scene.layer(Some(field));
        if let Some((a, b)) = st.cur.range(&st.input) {
            scene.rect(Rect::new(origin + prefix(a), r.y + inset * 0.5, prefix(b) - prefix(a), line - inset),
                Theme::with_alpha(self.surface.signal, 0.35));
        }
        if st.input.is_empty() {
            let placeholder = self.fit(ui, "Search recent items", field.w - gap);
            self.fonts.draw(scene, Style { color: t.dim, ..ui }, x + self.px(3.0), base, &placeholder);
        } else {
            self.fonts.draw_as_is(scene, ui, origin, base, &st.input);
        }
        self.draw_line_caret(scene, origin + caret, base, ui.px, 1.0, self.last_key);
        scene.layer(Some(r));
        scene.hline(r.x, r.y + line - self.px(2.0), width, self.px(2.0), t.ink);
        if st.matches.is_empty() {
            let message = if st.choices.is_empty() { "No recent items yet" } else { "No matching items" };
            let shown = self.fit(ui, message, width - pad * 2.0);
            self.fonts.draw(scene, Style { color: t.dim, ..ui }, r.x + pad, base + row, &shown);
        }

        for i in page..end {
            let (action, title, detail) = &st.choices[st.matches[i]];
            let area = Rect::new(r.x, r.y + line + (i - page) as f32 * row, width, row);
            st.rows.push((area, i));
            let on = i == st.sel;
            let fg = if on { t.paper } else { t.ink };
            if on { scene.rect(area, t.ink); }
            else if area.contains(self.mouse.0, self.mouse.1) { scene.rect(area, t.tint); }
            let glyph = match action {
                StartRow::Restore => icons::HISTORY,
                StartRow::Recent(Saved::Page { .. }) => icons::GLOBE,
                StartRow::Recent(Saved::Shell { .. }) | StartRow::Held(_) => icons::TERMINAL,
                StartRow::Recent(Saved::File { .. }) => icons::CODE,
                StartRow::Recent(Saved::Ports) => icons::PORTS,
                StartRow::Recent(Saved::Downloads) => icons::DOWNLOAD,
                StartRow::Recent(Saved::Layout { .. }) => icons::STACK,
            };
            let cy = area.y + row * 0.5;
            self.fonts.draw_icon(scene, glyph, icon, r.x + pad, cy - icon * 0.5, fg);
            let room = (r.right() - pad - x).max(0.0);
            let ds = Style { color: if on { t.paper } else { t.dim }, ..dim };
            let detail = self.fit_as_is(ds, detail, room * 0.4);
            let dw = self.fonts.measure_as_is(ds, &detail);
            let ty = Style { color: fg, ..if matches!(action, StartRow::Restore) { strong } else { ui } };
            let title = self.fit_as_is(ty, title, (room - dw - gap).max(0.0));
            self.fonts.draw_as_is(scene, ty, x, cy + ty.px * 0.35, &title);
            self.fonts.draw_as_is(scene, ds, r.right() - pad - dw, cy + ds.px * 0.35, &detail);
        }

        let fy = r.bottom() - foot;
        scene.hline(r.x, fy, width, self.px(m::HAIRLINE), t.ink);
        let base = fy + foot * 0.5 + dim.px * 0.35;
        let mut right = r.right() - pad;
        if st.matches.len() > capacity {
            for (glyph, dest) in [(icons::FORWARD, (end < st.matches.len()).then_some(end)),
                                  (icons::BACK, page.checked_sub(capacity))] {
                let hit = Rect::new(right - foot, fy, foot, foot);
                if let Some(i) = dest { st.pages.push((hit, i)); }
                let color = if dest.is_some() { t.ink } else { t.dim };
                self.fonts.draw_icon(scene, glyph, icon, hit.x + (foot - icon) * 0.5, fy + (foot - icon) * 0.5, color);
                right -= foot;
            }
            let count = format!("{} / {}", st.sel + 1, st.matches.len());
            right -= self.fonts.measure(dim, &count);
            self.fonts.draw(scene, dim, right, base, &count);
            right -= gap;
        }
        let esc = if st.input.is_empty() { "Esc Close" } else { "Esc Clear" };
        let hint = format!("↑↓ Move    Enter Open    {esc}");
        let room = right - r.x - pad;
        let hint = if !st.matches.is_empty() && self.fonts.measure(dim, &hint) <= room { &hint } else { esc };
        if self.fonts.measure(dim, hint) <= room { self.fonts.draw(scene, dim, r.x + pad, base, hint); }
        scene.layer(None);
        self.dirty |= st.rise.active();
        self.start = Some(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_filter_never_commits_an_unseen_row() {
        let mut picker = Start::new(vec![
            (StartRow::Restore, "Restore last session".into(), "3 tabs".into()),
            (StartRow::Recent(Saved::File { path: "/project-a/report.md".into() }), "report.md".into(), "project-a".into()),
        ]);
        for _ in 0..12 { picker.step(true, false); }
        assert_eq!(picker.sel, 1);
        picker.step(true, true);
        assert_eq!(picker.sel, 0);
        picker.step(false, true);
        assert_eq!(picker.sel, 1);
        picker.input = " PROJECT-A/REPORT ".into();
        picker.filter();
        assert!(matches!(picker.selected(), Some(StartRow::Recent(Saved::File { .. }))));
        picker.input = "missing".into();
        picker.filter();
        picker.step(true, true);
        assert!(picker.selected().is_none());
    }

    #[test]
    fn start_untitled_pages_do_not_repeat_hosts_or_show_url_credentials() {
        let page = Saved::Page { url: "https://user:secret@www.example.com/work".into(), title: String::new() };
        assert_eq!(recent_text(&page), ("example.com".into(), "Page".into()));
    }

    #[test]
    fn session_json_roundtrip() {
        let s = Session {
            tabs: vec![
                SavedTab { left: Some(Saved::Shell { profile: "pwsh".into() }), right: Some(Saved::Page { url: "https://a".into(), title: "A".into() }), shell: Some(ShellState { cwd: Some("/x".into()), running: Some(("claude".into(), 7)), snapshot: Some("hi".into()), held: None, pane: None }), shell_right: None, pinned: true, parent: None, name: Some("deploy notes".into()), emoji: Some("📌".into()), colour: Some("#2e7d32".into()), picked: None, container: Some("WORK".into()), split: None, hatch: false, shell_slot: Some(11), anchor: false },
                SavedTab { left: Some(Saved::Page { url: "https://b".into(), title: "B".into() }), right: None, shell: None, shell_right: None, pinned: false, parent: Some(0), name: None, emoji: None, colour: None, picked: None, container: None, split: None, hatch: false, shell_slot: None, anchor: false },
            ],
            active: 1,
            tiles: vec![0, 1],
            tile_shape: crate::tiles::Node::template(&[0usize, 1]),
            container: "PERSONAL".into(),
            others: vec![Session { tabs: vec![SavedTab { left: Some(Saved::Shell { profile: "pwsh".into() }), right: None, shell: None, shell_right: None, pinned: false, parent: None, name: None, emoji: None, colour: None, picked: None, container: None, split: None, hatch: false, shell_slot: None, anchor: true }], active: 0, tiles: vec![], tile_shape: None, container: "WORK".into(), others: vec![], folder: None }],
            folder: None,
        };
        let dir = std::env::temp_dir().join(format!("nus-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("profile")).unwrap();
        // Serialization does not depend on an interactive OS credential store.
        nus_vault::install_test_key(&dir.join("profile")).unwrap();
        let prev = std::env::current_dir().unwrap();
        std::env::set_current_dir(&dir).unwrap();
        s.save();
        let back = Session::load().unwrap();
        std::env::set_current_dir(prev).unwrap();
        assert_eq!(back.tabs.len(), 2);
        assert_eq!(back.tabs[1].parent, Some(0));
        assert!(back.tabs[0].pinned);
        assert_eq!(back.tabs[0].shell_slot, Some(11));
        assert_eq!(back.tabs[1].shell_slot, None);
        assert_eq!(back.tabs[0].name.as_deref(), Some("deploy notes"));
        assert_eq!(back.tabs[0].emoji.as_deref(), Some("📌"));
        assert_eq!(back.tabs[0].colour.as_deref(), Some("#2e7d32"));
        let sh = back.tabs[0].shell.as_ref().expect("the shell state rides along");
        assert_eq!(sh.cwd.as_deref(), Some("/x"));
        assert_eq!(sh.running, Some(("claude".into(), 7)));
        assert_eq!(sh.snapshot.as_deref(), Some("hi"));
        assert!(back.tabs[1].shell.is_none());
        assert!(back.tabs[1].name.is_none());
        assert_eq!(back.active, 1);
        assert_eq!(back.tiles, vec![0, 1]);
        assert_eq!(back.tile_shape, crate::tiles::Node::template(&[0usize, 1]));
        assert_eq!(back.others.len(), 1);
        assert_eq!(back.others[0].container, "WORK");
        assert_eq!(back.others[0].tabs.len(), 1);
        assert!(back.others[0].tabs[0].anchor && !back.tabs[0].anchor, "the anchor rides along as itself");
        assert_eq!(s.summary(), "1 shell · 2 pages");
    }
}
