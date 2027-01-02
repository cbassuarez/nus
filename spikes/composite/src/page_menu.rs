//! One context-menu renderer for CEF, media and native Reading entries.
//! CEF command ids are returned unchanged; native commands keep their Entry id.
use nus_render::theme::metric as m;
use nus_render::{Rect, Scene, Style, Theme};
use crate::anim::Anim;
use crate::app::{App, Pane};
use crate::browser::{self, Media};
use cef::ImplRunContextMenuCallback;
use std::{sync::atomic::{AtomicU64, Ordering}, time::Instant};
use winit::{event::{ElementState, MouseButton, MouseScrollDelta}, keyboard::{Key, ModifiersState, NamedKey, PhysicalKey}};

#[path = "context_menu_model.rs"]
mod model;

// A new menu gets a different accessibility identity. A delayed action for a
// closed menu must not activate the same row number in the next menu.
static ACCESS_IDS: AtomicU64 = AtomicU64::new(1u64 << 52);
const MAX_ITEMS: usize = 4096;

pub enum Source {
    Page(cef::RunContextMenuCallback),
    Media(Vec<Media>),
    Reading { entry: String, actions: Vec<Option<crate::library::MenuAction>> },
    /// A dropdown from a settings button: each row's value (None types
    /// one instead), and which row is the current one.
    Choose { field: crate::assistants::Field, values: Vec<Option<String>>, current: Option<usize> },
    /// A shell's right click: the block and the link under the pointer,
    /// and what was selected.
    Shell { block: Option<u64>, link: Option<String>, selection: String },
    /// Autofill under a page's field (autofill.rs): the page world it
    /// asked from and its site, and each row's pick, detail and icon. The
    /// page keeps its keys and clicks; the list takes only the arrows,
    /// Enter on a chosen row, and Escape.
    Autofill { context: i64, token: i64, field_height: f32, origin: String, picks: Vec<crate::autofill::Pick>, details: Vec<String>, icons: Vec<(&'static str, &'static str)> },
}

/// The shell menu's rows.
mod shell {
    pub const COPY: i32 = 1;
    pub const PASTE: i32 = 2;
    pub const LINK_BESIDE: i32 = 10;
    pub const LINK_TAB: i32 = 11;
    pub const LINK_COPY: i32 = 12;
    pub const OUTPUT: i32 = 20;
    pub const RUN: i32 = 21;
    pub const SHARE: i32 = 22;
    pub const CLIP: i32 = 23;
    pub const NOTE_SELECTION: i32 = 24;
    pub const FIND: i32 = 30;
    pub const SPLIT: i32 = 31;
}

pub struct PageMenu {
    pub tab: u64,
    pub right: bool,
    pub at: (f32, f32),
    pub items: Vec<model::Item>,
    pub source: Source,
    pub hits: Vec<(Rect, i32)>,
    pub rise: Anim,
    pub selected: Option<i32>,
    panel: Option<Rect>,
    scroll: f32,
    scroll_max: f32,
    keyboard: bool,
    reveal: bool,
    query: String,
    typed: Instant,
    access_base: u64,
}

impl PageMenu {
    fn new(tab: u64, right: bool, at: (f32, f32), mut items: Vec<model::Item>, source: Source) -> Self {
        items.truncate(MAX_ITEMS);
        Self { tab, right, at, selected: model::edge(&items, false), items, source,
            hits: Vec::new(), rise: Anim::at(0.0), panel: None, scroll: 0.0, scroll_max: 0.0,
            keyboard: true, reveal: true, query: String::new(), typed: crate::clock::now(),
            access_base: ACCESS_IDS.fetch_add(MAX_ITEMS as u64 + 1, Ordering::Relaxed) }
    }
    fn cancel(self) {
        if let Source::Page(cb) = self.source { cb.cancel(); }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<i32> {
        self.hits.iter().find(|(rect, _)| rect.contains(x, y)).map(|(_, id)| *id)
    }

    fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll - dy).clamp(0.0, self.scroll_max);
        self.keyboard = false; self.selected = None; self.reveal = false;
        // Hits describe the last frame, not the new scroll offset.
        self.hits.clear();
    }

    // The ordinary menu's keyboard behavior is identical in both windows.
    fn navigate(&mut self, ev: &crate::app::KeyIn, mods: ModifiersState) -> (bool, Option<i32>) {
        self.keyboard = true;
        self.reveal = true;
        let mut pick = None;
        let mut close = false;
        match &ev.logical_key {
            Key::Named(NamedKey::Escape | NamedKey::Tab) => close = true,
            Key::Named(NamedKey::ArrowDown) => self.selected = model::step(&self.items, self.selected, false),
            Key::Named(NamedKey::ArrowUp) => self.selected = model::step(&self.items, self.selected, true),
            Key::Named(NamedKey::Home) => self.selected = model::edge(&self.items, false),
            Key::Named(NamedKey::End) => self.selected = model::edge(&self.items, true),
            Key::Named(NamedKey::Enter | NamedKey::Space) if !ev.repeat => pick = self.selected,
            Key::Character(text) if !mods.control_key() && !mods.super_key() && !mods.alt_key() => {
                let now = crate::clock::now();
                if now.saturating_duration_since(self.typed).as_millis() >= 700 { self.query.clear(); }
                let remaining = 64 - self.query.chars().count().min(64);
                self.query.extend(text.chars().filter(|c| !c.is_control()).take(remaining));
                self.typed = now;
                self.selected = model::prefix(&self.items, self.selected, &self.query);
            },
            _ => {},
        }
        (close, pick)
    }
}

/// Little owns its callback and matching releases even while a menu is
/// open in the main window. Its page does not have a main-window tab id.
#[derive(Default)]
pub struct LittleMenu {
    menu: Option<PageMenu>,
    buttons: std::collections::HashSet<MouseButton>,
    keys: std::collections::HashSet<PhysicalKey>,
}

impl Drop for LittleMenu {
    fn drop(&mut self) { self.close(); }
}

impl LittleMenu {
    pub(crate) fn is_open(&self) -> bool { self.menu.is_some() }

    pub(crate) fn close(&mut self) {
        if let Some(menu) = self.menu.take() { menu.cancel(); }
        self.buttons.clear();
        self.keys.clear();
    }

    fn finish(&mut self, pick: Option<i32>) {
        let Some(menu) = self.menu.take() else { return };
        if let Source::Page(cb) = menu.source {
            if let Some(id) = pick.filter(|id| model::enabled(&menu.items, *id)) {
                cb.cont(id, cef::EventFlags::default());
            } else {
                cb.cancel();
            }
        }
    }

    pub(crate) fn mouse(&mut self, button: MouseButton, state: ElementState, (x, y): (f32, f32)) -> bool {
        if state == ElementState::Released { return self.buttons.remove(&button) || self.is_open(); }
        let Some(menu) = &self.menu else { return false };
        self.buttons.insert(button);
        let pick = if button == MouseButton::Left { menu.hit_at(x, y) } else { None };
        self.finish(pick);
        true
    }

    pub(crate) fn motion(&mut self, (x, y): (f32, f32)) -> bool {
        let Some(menu) = &mut self.menu else { return false };
        menu.selected = menu.hit_at(x, y);
        menu.keyboard = false;
        true
    }

    pub(crate) fn wheel(&mut self, delta: MouseScrollDelta, (x, y): (f32, f32), scale: f32) -> bool {
        let Some(menu) = &mut self.menu else { return false };
        if menu.panel.is_some_and(|r| r.contains(x, y)) {
            let dy = match delta {
                MouseScrollDelta::LineDelta(_, y) => y * (30.0 * scale).round(),
                MouseScrollDelta::PixelDelta(p) => p.y as f32,
            };
            if dy.is_finite() { menu.scroll_by(dy); }
        } else {
            self.finish(None);
        }
        true
    }

    pub(crate) fn key(&mut self, ev: &crate::app::KeyIn, mods: ModifiersState) -> bool {
        if ev.state == ElementState::Released { return self.keys.remove(&ev.physical_key) || self.is_open(); }
        let Some(menu) = &mut self.menu else { return ev.repeat && self.keys.contains(&ev.physical_key) };
        self.keys.insert(ev.physical_key);
        let (close, pick) = menu.navigate(ev, mods);
        if close || pick.is_some() { self.finish(pick); }
        true
    }
}

impl App {
    fn show_context_menu(&mut self, mut menu: PageMenu) {
        // Page and autofill callbacks can arrive after Settings took focus.
        if self.palette.is_some() || self.start.is_some() || self.me_card.open
            || (self.settings_view.is_some() && !matches!(menu.source, Source::Choose { .. }))
            || self.timeline.is_some() || self.splash.is_some() || self.board.open {
            menu.cancel();
            return;
        }
        self.close_menus();
        self.close_page_menu();
        self.dismiss_tip();
        self.press = None;
        self.drag_armed = None;
        // A context menu ends native selection gestures, never leaves a
        // hidden reader drag waiting for a release consumed by the menu.
        for tab in &mut self.tabs {
            for pane in std::iter::once(&mut tab.left).chain(tab.right.as_mut()) {
                if let Pane::Home(h) = pane {
                    if let Some(reading) = &mut h.reading { reading.reader.saved.dragging = false; }
                }
            }
        }
        menu.rise.replay(0.0, 1.0, self.motion.dur(120.0));
        self.page_menu = Some(menu);
        self.dirty = true;
    }

    pub(crate) fn open_reading_menu(&mut self, entry: String, at: (f32, f32),
        rows: Vec<(Option<crate::library::MenuAction>, String, bool)>) {
        if crate::private::enabled() { return; }
        let Some(tab) = self.tabs.get(self.active) else { return; };
        let (id, right) = (tab.id, tab.focus_right && tab.right.is_some());
        let actions = rows.iter().map(|(action, _, _)| *action).collect();
        let items = rows.into_iter().enumerate().map(|(i, (action, label, enabled))|
            (i as i32, label, enabled && action.is_some())).collect();
        self.show_context_menu(PageMenu::new(id, right, at, items, Source::Reading { entry, actions }));
    }

    /// A shell's right click, at `at`: copy and paste; the link under the
    /// pointer; the block under it (its output, again, as a page, into
    /// the note); find and a page beside. The pane it is over takes focus.
    pub(crate) fn open_shell_menu(&mut self, at: (f32, f32), block: Option<u64>, link: Option<String>, selection: String) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return; };
        let right = matches!(&tab.right, Some(Pane::Term(t)) if t.rect.contains(at.0, at.1));
        tab.focus_right = right;
        let id = tab.id;
        let mut items: Vec<model::Item> = vec![
            (shell::COPY, "COPY".into(), !selection.trim().is_empty()),
            (shell::PASTE, "PASTE".into(), true),
        ];
        if link.is_some() {
            items.push((-1, String::new(), false));
            items.push((shell::LINK_BESIDE, "OPEN LINK BESIDE".into(), true));
            items.push((shell::LINK_TAB, "OPEN LINK IN A NEW TAB".into(), true));
            items.push((shell::LINK_COPY, "COPY LINK ADDRESS".into(), true));
        }
        if block.is_some() {
            items.push((-2, String::new(), false));
            items.push((shell::OUTPUT, "COPY THIS BLOCK'S OUTPUT".into(), true));
            items.push((shell::RUN, "RUN THIS COMMAND AGAIN".into(), true));
            items.push((shell::SHARE, "SHARE THIS BLOCK AS A PAGE".into(), true));
            items.push((shell::CLIP, "ADD THIS BLOCK TO A NOTE…".into(), true));
        }
        if !selection.trim().is_empty() && !crate::private::enabled() {
            items.push((-4, String::new(), false));
            items.push((shell::NOTE_SELECTION, "ADD SELECTION TO A NOTE…".into(), true));
        }
        items.push((-3, String::new(), false));
        items.push((shell::FIND, "FIND".into(), true));
        items.push((shell::SPLIT, "SPLIT · A PAGE BESIDE".into(), true));
        self.show_context_menu(PageMenu::new(id, right, at, items, Source::Shell { block, link, selection }));
    }

    /// A dropdown under a settings button: `rows` are (label, value), a
    /// None value asks for one to be typed.
    pub(crate) fn open_choose_menu(&mut self, field: crate::assistants::Field, at: (f32, f32), rows: Vec<(String, Option<String>, bool)>, current: Option<usize>) {
        let Some(tab) = self.tabs.get(self.active) else { return; };
        let (id, right) = (tab.id, tab.focus_right && tab.right.is_some());
        let items = rows.iter().enumerate().map(|(i, (label, _, on))| (i as i32, label.clone(), *on)).collect();
        let values = rows.into_iter().map(|(_, v, _)| v).collect();
        self.show_context_menu(PageMenu::new(id, right, at, items, Source::Choose { field, values, current }));
    }

    /// The autofill list under a field, or the open one brought up to
    /// date as you type (no rise again).
    pub(crate) fn open_autofill_menu(&mut self, tab: u64, right: bool, at: (f32, f32), field_height: f32, context: i64, token: i64, origin: String, rows: Vec<crate::autofill::Row>) {
        let items: Vec<model::Item> = rows.iter().enumerate().map(|(i, r)| (i as i32, r.label.clone(), true)).collect();
        let details = rows.iter().map(|r| r.detail.clone()).collect();
        let icons = rows.iter().map(|r| r.icon).collect();
        let picks = rows.into_iter().map(|r| r.pick).collect();
        let source = Source::Autofill { context, token, field_height, origin, picks, details, icons };
        if let Some(menu) = self.page_menu.as_mut().filter(|m| m.tab == tab && m.right == right && matches!(m.source, Source::Autofill { .. })) {
            // A filtered list can put another account or an external action at the old index.
            let keep = menu.selected.filter(|s| menu.keyboard && matches!((&menu.source, &source),
                (Source::Autofill { context: a, token: i, picks: old, .. }, Source::Autofill { context: b, token: j, picks: new, .. })
                    if a == b && i == j && old.get(*s as usize).is_some() && old.get(*s as usize) == new.get(*s as usize)));
            menu.access_base = ACCESS_IDS.fetch_add(MAX_ITEMS as u64 + 1, Ordering::Relaxed);
            menu.keyboard = keep.is_some();
            menu.items = items; menu.source = source; menu.at = at;
            menu.selected = keep; menu.hits.clear(); menu.scroll = 0.0;
            self.dirty = true;
            return;
        }
        let mut menu = PageMenu::new(tab, right, at, items, source);
        menu.selected = None;
        menu.keyboard = false;
        self.show_context_menu(menu);
    }

    /// Close the autofill list, when it's the one from this page world
    /// (or any, with None).
    pub(crate) fn close_autofill(&mut self, context: Option<i64>) {
        if self.page_menu.as_ref().is_some_and(|m| matches!(&m.source, Source::Autofill { context: c, .. } if context.is_none_or(|x| x == *c))) {
            self.close_page_menu();
        }
    }

    fn autofill_open(&self) -> bool {
        self.page_menu.as_ref().is_some_and(|m| matches!(m.source, Source::Autofill { .. }))
    }

    pub(crate) fn poll_page_menus(&mut self) {
        let scale = self.scale;
        let active = self.tabs.get(self.active).map(|t| t.id);
        let mut opens = Vec::new();
        let mut edits=Vec::new();
        let mut saves=Vec::new();
        let mut said = Vec::new();
        let mut notes = Vec::new();
        let mut menu: Option<PageMenu> = None;
        for tab in &self.tabs {
            for (right, pane) in [(false, &tab.left)].into_iter().chain(tab.right.as_ref().map(|p| (true, p))) {
                let Pane::Web(w) = pane else { continue; };
                let mut shared = w.tab.shared.borrow_mut();
                opens.extend(shared.opens.drain(..).map(|(url, beside)| (tab.id, w.container.clone(), url, beside)));
                if let Some(path)=shared.edit_source.take(){edits.push(path);}
                if std::mem::take(&mut shared.save_reading){saves.push((tab.id,right));}
                if let Some((url, quote)) = shared.note_capture.take() {
                    notes.push((tab.id, right, url, shared.title.clone(), quote, w.container.clone()));
                }
                if let Some(word) = shared.said.take() { said.push((tab.id, right, word)); }
                if let Some(req) = shared.menu.take() {
                    if Some(tab.id) != active || w.reader.is_some() {
                        req.callback.cancel();
                        continue;
                    }
                    if let Some(old) = menu.take() { old.cancel(); }
                    menu = Some(PageMenu::new(tab.id, right,
                        (w.page.x + req.x * scale, w.page.y + req.y * scale),
                        req.items, Source::Page(req.callback)));
                }
            }
        }
        for path in edits {self.open_file(&path,true);}
        for (id,right) in saves {if let Some(i)=self.tabs.iter().position(|t|t.id==id){self.tabs[i].focus_right=right;self.activate(i);self.save_reading();}}
        for (source, container, url, beside) in opens {
            let how = if beside { crate::settings::Links::Split } else { crate::settings::Links::NewTab };
            self.open_page_link(source, &url, &container, how);
        }
        for (id, right, url, title, quote, container) in notes {
            if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                self.tabs[i].focus_right = right;
                self.activate(i);
                self.capture_page_selection(url, title, quote, container);
            }
        }
        for (id, right, (words, detail)) in said {
            if words == "PIP" {
                // A right click need not focus its pane. Use the page that
                // requested the picture, even if another tab opened since.
                if let Some(tab) = self.tabs.iter().position(|t| t.id == id) {
                    self.request_pip(tab, right);
                }
            } else { self.toast(nus_render::text::icons::COPY, words, detail, None); }
        }
        if let Some(menu) = menu { self.show_context_menu(menu); }
    }

    pub(crate) fn media_menu(&mut self, tab: u64, right: bool, at: (f32, f32)) {
        let Some(w) = self.tabs.iter().find(|t| t.id == tab)
            .and_then(|t| if right { t.right.as_ref() } else { Some(&t.left) })
            .and_then(|p| if let Pane::Web(w) = p { Some(w) } else { None }) else { return; };
        let media = w.tab.shared.borrow().media.clone();
        let saveable: Vec<_> = media.iter().filter(|m| !m.blob).collect();
        if saveable.len() == 1 {
            let src = saveable[0].src.clone();
            w.tab.download(&src);
            self.toast(nus_render::text::icons::DOWNLOAD, "Saving", src, None);
            return;
        }
        let mut items = Vec::new();
        for (i, item) in media.iter().enumerate() {
            let what = if item.kind == "audio" { "AUDIO" } else { "VIDEO" };
            let size = if item.w > 0 { format!(" · {}×{}", item.w, item.h) } else { String::new() };
            let ext = item.src.rsplit('.').next().filter(|e| e.len() <= 4 && !e.contains('/'))
                .map(|e| format!(" · {}", e.to_uppercase())).unwrap_or_default();
            items.push((i as i32, if item.blob { format!("{what}{size} · STREAMS, NOTHING TO SAVE") }
                else { format!("SAVE {what}{size}{ext}") }, !item.blob));
        }
        if !items.is_empty() { self.show_context_menu(PageMenu::new(tab, right, at, items, Source::Media(media))); }
    }

    pub(crate) fn close_page_menu(&mut self) {
        if let Some(menu) = self.page_menu.take() {
            menu.cancel();
            self.dismiss_tip();
            self.dirty = true;
        }
    }

    /// Validate eligibility centrally; keyboard and accessibility cannot bypass
    /// disabled rows. Taking the menu transfers exactly one CEF callback owner.
    fn page_menu_pick(&mut self, id: i32) {
        if !self.context_menu_owner_exists() { self.close_page_menu(); return; }
        if !self.page_menu.as_ref().is_some_and(|m| model::enabled(&m.items, id)) { return; }
        let Some(menu) = self.page_menu.take() else { return; };
        self.dismiss_tip();
        match menu.source {
            Source::Page(cb) => cb.cont(id, cef::EventFlags::default()),
            Source::Media(media) => {
                if let Some(item) = usize::try_from(id).ok().and_then(|i| media.get(i)).filter(|m| !m.blob) {
                    if let Some(Pane::Web(w)) = self.tabs.iter().find(|t| t.id == menu.tab)
                        .and_then(|t| if menu.right { t.right.as_ref() } else { Some(&t.left) }) {
                        w.tab.download(&item.src);
                        self.toast(nus_render::text::icons::DOWNLOAD, "Saving", item.src.clone(), None);
                    }
                }
            },
            Source::Reading { entry, actions } => {
                if let Some(action) = usize::try_from(id).ok().and_then(|i| actions.get(i)).copied().flatten() {
                    self.library_menu_action(&entry, action, menu.at);
                }
            },
            Source::Choose { field, values, .. } => match usize::try_from(id).ok().and_then(|i| values.get(i)) {
                Some(Some(value)) => self.set_preference(field, value),
                Some(None) => self.edit_preference(field),
                None => {}
            },
            Source::Shell { block, link, selection } => {
                let copy = |text: &str| if let Ok(mut cb) = arboard::Clipboard::new() { let _ = cb.set_text(text.to_string()); };
                match id {
                    shell::COPY => copy(&selection),
                    shell::PASTE => self.paste_into_shell(),
                    shell::LINK_BESIDE => if let Some(url) = link { self.open_url(&url, false) },
                    shell::LINK_TAB => if let Some(url) = link { self.open_url(&url, true) },
                    shell::LINK_COPY => if let Some(url) = link { copy(&url) },
                    shell::OUTPUT | shell::RUN | shell::SHARE | shell::CLIP => if let Some(start) = block {
                        let action = match id {
                            shell::OUTPUT => crate::blocks::BlockAction::CopyOutput,
                            shell::RUN => crate::blocks::BlockAction::RunAgain,
                            shell::SHARE => crate::blocks::BlockAction::Share,
                            _ => crate::blocks::BlockAction::Clip,
                        };
                        self.block_action(crate::blocks::BlockTarget { tab: menu.tab, right: menu.right, start }, action);
                    },
                    shell::NOTE_SELECTION => self.note_act(crate::notes_ui::NoteAct::CaptureShellSelection(selection)),
                    shell::FIND => self.run(crate::app::Action::Application(crate::application_menu::Command::Find)),
                    shell::SPLIT => self.run(crate::app::Action::ToggleSplit),
                    _ => {}
                }
            },
            Source::Autofill { context, token, origin, picks, .. } => {
                if let Some(pick) = usize::try_from(id).ok().and_then(|i| picks.get(i)).cloned() {
                    self.autofill_pick(menu.tab, menu.right, context, token, &origin, pick);
                }
            },
        }
        self.dirty = true;
    }

    pub(crate) fn page_menu_click(&mut self, x: f32, y: f32) -> bool {
        let Some(menu) = self.page_menu.as_ref() else { return false; };
        let hit = menu.hit_at(x, y);
        if let Some(id) = hit { self.page_menu_pick(id); }
        else { self.close_page_menu(); }
        true
    }

    /// Swallow the matching release even when the press closed/replaced a menu.
    /// This prevents a menu pick from releasing a background pin/drag/control.
    pub(crate) fn page_menu_mouse(&mut self, button: MouseButton, state: ElementState) -> bool {
        if state == ElementState::Released && self.page_menu_buttons.remove(&button) { return true; }
        if self.page_menu.is_none() { return false; }
        // A click beside the autofill list is the page's: the list goes
        // and the click lands where it was aimed.
        if self.autofill_open() && !self.page_menu.as_ref().and_then(|m| m.panel).is_some_and(|r| r.contains(self.mouse.0, self.mouse.1)) {
            if state == ElementState::Pressed { self.close_page_menu(); }
            return false;
        }
        if state == ElementState::Pressed {
            self.page_menu_buttons.insert(button);
            if button == MouseButton::Left { self.page_menu_click(self.mouse.0, self.mouse.1); }
            else { self.close_page_menu(); }
        }
        true
    }

    pub(crate) fn page_menu_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(menu) = self.page_menu.as_mut() else { return false; };
        let selected = menu.hit_at(x, y);
        let autofill = matches!(menu.source, Source::Autofill { .. });
        let inside = menu.panel.is_some_and(|r| r.contains(x, y));
        // Over the page, the autofill list keeps its keyboard choice and
        // the page keeps its hover.
        if autofill && !inside { return false; }
        if menu.selected != selected || menu.keyboard {
            menu.selected = selected;
            menu.keyboard = false;
            self.dirty = true;
        }
        true
    }

    pub(crate) fn page_menu_wheel(&mut self, delta: MouseScrollDelta) -> bool {
        if self.page_menu.is_none() { return false; }
        let dy = match delta { MouseScrollDelta::LineDelta(_, y) => y * self.px(30.0),
            MouseScrollDelta::PixelDelta(p) => p.y as f32 };
        if !dy.is_finite() { return true; }
        let inside = self.page_menu.as_ref().and_then(|m| m.panel).is_some_and(|r| r.contains(self.mouse.0, self.mouse.1));
        if !inside && self.autofill_open() { self.close_page_menu(); return false; }
        if inside {
            if let Some(menu) = self.page_menu.as_mut() {
                menu.scroll_by(dy);
            }
            self.dirty = true;
        } else { self.close_page_menu(); }
        true
    }

    pub(crate) fn page_menu_key(&mut self, ev: &crate::app::KeyIn) -> bool {
        if ev.state == ElementState::Released && self.page_menu_keys.remove(&ev.physical_key) { return true; }
        let Some(menu) = self.page_menu.as_mut() else {
            // A held Enter/Escape which closed the menu must not autorepeat
            // into the reader, terminal or page before its matching release.
            return ev.repeat && self.page_menu_keys.contains(&ev.physical_key);
        };
        if ev.state != ElementState::Pressed { return !matches!(menu.source, Source::Autofill { .. }); }
        if matches!(menu.source, Source::Autofill { .. }) {
            // The field keeps typing; the list takes only what moves in it.
            let mut close = false;
            let mut pick = None;
            match &ev.logical_key {
                Key::Named(NamedKey::Escape) => close = true,
                Key::Named(NamedKey::ArrowDown) => menu.selected = model::step(&menu.items, menu.selected, false),
                Key::Named(NamedKey::ArrowUp) => menu.selected = model::step(&menu.items, menu.selected, true),
                Key::Named(NamedKey::Enter) if menu.selected.is_some() && menu.keyboard && !ev.repeat => pick = menu.selected,
                Key::Named(NamedKey::Tab) => { self.close_page_menu(); return false; },
                _ => return false,
            }
            menu.keyboard = true;
            menu.reveal = true;
            self.page_menu_keys.insert(ev.physical_key);
            if close { self.close_page_menu(); } else if let Some(id) = pick { self.page_menu_pick(id); }
            self.dirty = true;
            return true;
        }
        self.page_menu_keys.insert(ev.physical_key);
        let (close, pick) = menu.navigate(ev, self.mods);
        if close { self.close_page_menu(); }
        else if let Some(id) = pick { self.page_menu_pick(id); }
        self.dirty = true;
        true
    }

    fn context_menu_owner_exists(&self) -> bool {
        let Some(menu) = &self.page_menu else { return false; };
        self.tabs.get(self.active).filter(|t| t.id == menu.tab
            && (!matches!(menu.source, Source::Autofill { .. }) || (t.focus_right && t.right.is_some()) == menu.right))
            .and_then(|t| if menu.right { t.right.as_ref() } else { Some(&t.left) })
            .is_some_and(|pane| match &menu.source {
                Source::Reading { .. } => matches!(pane, Pane::Home(h) if h.library),
                Source::Choose { .. } => self.settings_view.is_some(),
                Source::Page(_) | Source::Media(_) => matches!(pane, Pane::Web(w) if w.reader.is_none()),
                Source::Shell { .. } => matches!(pane, Pane::Term(_)),
                Source::Autofill { context, origin, .. } => matches!(pane, Pane::Web(w) if w.reader.is_none()
                    && w.container != crate::containers::ASSISTANT && w.tab.shared.borrow().contexts.get(context) == Some(origin)),
            })
    }

    pub(crate) fn draw_page_menu(&mut self, scene: &mut Scene) {
        if self.page_menu.is_none() { return; }
        if !self.context_menu_owner_exists() { self.close_page_menu(); return; }
        let mut menu = self.page_menu.take().unwrap();
        if self.paint_context_menu(scene, &mut menu, self.target.size, self.scale, self.mouse) {
            self.page_menu = Some(menu);
        } else {
            menu.cancel();
            self.dismiss_tip();
            self.dirty = true;
        }
    }

    pub(crate) fn draw_little_menu(&mut self, l: &mut crate::little::Little) {
        let scale = l.window.scale_factor() as f32;
        let request = l.pane.tab.shared.borrow_mut().menu.take();
        if let Some(mut req) = request {
            l.menu.close();
            // Split, PiP, Edit source, Reading and Notes require a real tab.
            req.items.retain(|(id, _, _)| !matches!(*id, browser::CMD_OPEN_LINK_BESIDE | browser::CMD_PIP | 29001..=29003));
            let at = (l.pane.page.x + req.x * scale, l.pane.page.y + req.y * scale);
            let mut menu = PageMenu::new(0, false, at, req.items, Source::Page(req.callback));
            menu.rise.replay(0.0, 1.0, self.motion.dur(120.0));
            l.menu.menu = Some(menu);
        }
        let Some(menu) = &mut l.menu.menu else { return };
        if !l.focused || !self.paint_context_menu(&mut l.scene, menu, l.target.size, scale, self.little_pos) {
            l.menu.close();
        }
    }

    fn paint_context_menu(&mut self, scene: &mut Scene, menu: &mut PageMenu, size: (u32, u32), scale: f32, mouse: (f32, f32)) -> bool {
        let items = menu.items.clone();
        let (at, mut scroll, selected, keyboard, reveal, k) =
            (menu.at, menu.scroll, menu.selected, menu.keyboard, menu.reveal, menu.rise.value());
        let labels: Vec<String> = items.iter().map(|(_, text, _)| text.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        let shortcuts: Vec<String> = items.iter().map(|(id, _, _)| {
            if matches!(menu.source, Source::Shell { .. }) {
                // A terminal's copy and paste: ⌘ on macOS, Ctrl+Shift elsewhere.
                let shift = !cfg!(target_os = "macos");
                return match *id { shell::COPY => crate::app::key("C", shift), shell::PASTE => crate::app::key("V", shift), _ => String::new() };
            }
            if let Source::Autofill { details, .. } = &menu.source {
                return usize::try_from(*id).ok().and_then(|i| details.get(i)).cloned().unwrap_or_default();
            }
            if !matches!(menu.source, Source::Page(_)) { return String::new(); }
            match *id { browser::CMD_COPY_PAGE => crate::app::key("C", true),
                113 => crate::app::key("C", false), 114 => crate::app::key("V", false),
                112 => crate::app::key("X", false), 117 => crate::app::key("A", false),
                110 => crate::app::key("Z", false), 102 => crate::app::key("R", false), _ => String::new() }
        }).collect();
        let icons: Vec<Option<(&'static str, &'static str)>> = items.iter().map(|(id, _, _)| {
            use nus_render::text::icons;
            match &menu.source {
                Source::Media(_) => Some(icons::DOWNLOAD),
                Source::Autofill { icons: own, .. } => usize::try_from(*id).ok().and_then(|i| own.get(i)).copied(),
                Source::Choose { current, .. } => (usize::try_from(*id).ok() == *current).then_some(icons::CHECK),
                Source::Shell { .. } => match *id {
                    shell::COPY | shell::LINK_COPY | shell::OUTPUT => Some(icons::COPY),
                    shell::LINK_BESIDE => Some(icons::SWAP),
                    shell::LINK_TAB => Some(icons::TO_TAB),
                    shell::RUN => Some(icons::RELOAD),
                    shell::SHARE => Some(icons::SHARE),
                    shell::CLIP => Some(icons::PENCIL),
                    shell::FIND => Some(icons::SEARCH),
                    shell::SPLIT => Some(icons::TILES),
                    _ => None,
                },
                Source::Reading { actions, .. } => {
                    use crate::library::MenuAction;
                    match usize::try_from(*id).ok().and_then(|i| actions.get(i)).copied().flatten() {
                        Some(MenuAction::OpenSaved) => Some(icons::BOOK),
                        Some(MenuAction::Original) => Some(icons::TO_TAB),
                        Some(MenuAction::CopySource | MenuAction::CopySelection) => Some(icons::COPY),
                        Some(MenuAction::Refresh) => Some(icons::RELOAD),
                        Some(MenuAction::Find) => Some(icons::SEARCH),
                        _ => None,
                    }
                },
                Source::Page(_) => match *id {
                    browser::CMD_SAVE_MEDIA => Some(icons::DOWNLOAD),
                    browser::CMD_COPY_MEDIA | browser::CMD_COPY_LINK | browser::CMD_COPY_PAGE | 113 => Some(icons::COPY),
                    browser::CMD_OPEN_MEDIA | browser::CMD_OPEN_LINK => Some(icons::TO_TAB),
                    browser::CMD_OPEN_LINK_BESIDE => Some(icons::SWAP),
                    browser::CMD_PIP => Some(icons::PIP),
                    100 => Some(icons::BACK), 101 => Some(icons::FORWARD),
                    102 => Some(icons::RELOAD), 132 => Some(icons::CODE),
                    _ => None,
                },
            }
        }).collect();
        let t = self.theme.clone();
        let px = |v: f32| (v * scale).round();
        let label = Style { px: px(m::LABEL_PX) * self.behavior.typography.ui_scale,
            tracking: px(m::LABEL_PX) * m::LABEL_TRACKING, ..self.label() };
        let row = px(30.0).max(label.px * 1.8);
        let separator = px(9.0);
        let pad = px(12.0);
        let margin = px(8.0);
        let (win_w, win_h) = (size.0 as f32, size.1 as f32);
        if win_w <= margin * 2.0 || win_h <= margin * 2.0 { return false; }
        let icon_size = px(12.0);
        let icon_slot = icon_size + px(6.0);
        let measured = labels.iter().zip(&shortcuts).map(|(text, key)| self.fonts.measure(label, text)
            + if key.is_empty() { 0.0 } else { self.fonts.measure(label, key) + pad }).fold(px(244.0), f32::max);
        let width = (measured.min(px(520.0)) + 2.0 * pad + icon_slot).min(win_w - 2.0 * margin);
        let total = items.iter().map(|(_, text, _)| if text.is_empty() { separator } else { row }).sum::<f32>();
        let height = (total + 2.0).min(win_h - 2.0 * margin);
        let max_scroll = (total - (height - 2.0).max(0.0)).max(0.0);
        scroll = scroll.clamp(0.0, max_scroll);
        if reveal {
            let mut offset = 0.0;
            for (id, text, _) in &items {
                let h = if text.is_empty() { separator } else { row };
                if Some(*id) == selected {
                    scroll = scroll.min(offset).max(offset + h - (height - 2.0)).clamp(0.0, max_scroll);
                    break;
                }
                offset += h;
            }
        }
        let x = if at.0.is_finite() { at.0.round() } else { margin }.clamp(margin, win_w - width - margin);
        let y = if at.1.is_finite() { at.1.round() } else { margin };
        let lift = match &menu.source { Source::Autofill { field_height, .. } => *field_height + px(4.0), _ => 0.0 };
        let y = if y + height > win_h - margin { y - height - lift } else { y }.clamp(margin, win_h - height - margin);
        let panel = Rect::new(x, y, width, height);
        let shown = Rect::new(x, y, width, height * k.clamp(0.0, 1.0));
        let outer = scene.clip();
        scene.layer(Some(shown));
        scene.rect(panel, t.paper);
        let mut hits = Vec::new();
        let mut yy = y + 1.0 - scroll;
        for (i, (id, text, enabled)) in items.iter().enumerate() {
            if text.is_empty() {
                scene.hline(x + pad, yy + separator * 0.5, (width - 2.0 * pad).max(0.0), px(m::HAIRLINE), Theme::with_alpha(t.ink, 0.25));
                yy += separator; continue;
            }
            let cell = Rect::new(x, yy, width, row);
            let clipped = cell.intersect(&shown);
            let hot = *enabled && if keyboard { selected == Some(*id) } else { clipped.w > 0.0 && clipped.h > 0.0 && clipped.contains(mouse.0, mouse.1) };
            if hot { scene.rect(cell, t.tint); }
            let ink = if *enabled { t.ink } else { t.dim };
            let kw = self.fonts.measure(label, &shortcuts[i]);
            let available = (width - 2.0 * pad - icon_slot - if kw > 0.0 { kw + pad } else { 0.0 }).max(0.0);
            if let Some(icon) = icons[i] {
                self.fonts.draw_icon(scene, icon, icon_size, x + pad, yy + (row - icon_size) * 0.5, ink);
            }
            let text = self.fit(label, &labels[i], available);
            self.fonts.draw(scene, Style { color: ink, ..label }, x + pad + icon_slot, yy + (row + label.px) * 0.5 - px(2.0), &text);
            if kw > 0.0 {
                self.fonts.draw(scene, Style { color: t.dim, ..label }, x + width - pad - kw, yy + (row + label.px) * 0.5 - px(2.0), &shortcuts[i]);
            }
            if *enabled && clipped.w > 0.0 && clipped.h > 0.0 { hits.push((clipped, *id)); }
            yy += row;
        }
        if max_scroll > 0.0 {
            let track = (height - 4.0).max(1.0);
            let thumb = (track * (height / (total + 2.0))).max(px(12.0)).min(track);
            scene.rect(Rect::new(x + width - px(4.0), y + 2.0 + (track - thumb) * scroll / max_scroll,
                px(2.0), thumb), t.dim);
        }
        scene.outline(shown, px(m::HAIRLINE), t.ink);
        scene.layer(outer);
        menu.panel = Some(panel); menu.hits = hits; menu.scroll = scroll;
        menu.scroll_max = max_scroll; menu.reveal = false;
        if k < 1.0 { self.dirty = true; }
        true
    }

    pub(crate) fn page_menu_access_tree(&self) -> Option<accesskit::TreeUpdate> {
        use accesskit::{Action, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
        let menu = self.page_menu.as_ref()?;
        let root_id = NodeId(1);
        let menu_id = NodeId(menu.access_base);
        let mut nodes = Vec::new();
        let mut children = Vec::new();
        let mut focus = menu_id;
        for (index, (command, text, enabled)) in menu.items.iter().enumerate() {
            if text.is_empty() { continue; }
            let id = NodeId(menu.access_base + index as u64 + 1);
            let mut node = Node::new(Role::MenuItem);
            node.set_label(text.clone());
            if *enabled { node.add_action(Action::Click); node.add_action(Action::Focus); }
            else { node.set_disabled(); }
            if let Some((r, _)) = menu.hits.iter().find(|(_, key)| key == command) {
                node.set_bounds(accesskit::Rect { x0: r.x as f64, y0: r.y as f64, x1: r.right() as f64, y1: r.bottom() as f64 });
            }
            if menu.selected == Some(*command) { focus = id; }
            nodes.push((id, node)); children.push(id);
        }
        let mut group = Node::new(Role::Menu);
        group.set_label("Context menu"); group.set_children(children); nodes.push((menu_id, group));
        let mut root = Node::new(Role::Window); root.set_label("nus"); root.set_children(vec![menu_id]); nodes.push((root_id, root));
        Some(TreeUpdate { nodes, tree: Some(TreeInfo::new(root_id)), tree_id: TreeId::ROOT, focus })
    }

    pub(crate) fn page_menu_access_action(&mut self, req: accesskit::ActionRequest) {
        if !self.context_menu_owner_exists() { self.close_page_menu(); return; }
        let Some(menu) = self.page_menu.as_ref() else { return; };
        let index = req.target_node.0.checked_sub(menu.access_base + 1).and_then(|n| usize::try_from(n).ok());
        let Some(id) = index.and_then(|i| menu.items.get(i)).filter(|(_, text, on)| *on && !text.is_empty()).map(|(id, _, _)| *id) else { return; };
        match req.action {
            accesskit::Action::Click => self.page_menu_pick(id),
            accesskit::Action::Focus => if let Some(menu) = self.page_menu.as_mut() {
                menu.selected = Some(id); menu.keyboard = true; menu.reveal = true; self.dirty = true;
            },
            _ => {},
        }
    }
}

#[cfg(test)]
mod little_menu_tests {
    use super::*;

    fn opened() -> LittleMenu {
        let mut state = LittleMenu::default();
        // These tests exercise release ownership without needing a CEF client.
        let mut menu = PageMenu::new(0, false, (0.0, 0.0),
            vec![(1, "Back".into(), true), (2, "Forward".into(), true)], Source::Media(Vec::new()));
        menu.panel = Some(Rect::new(0.0, 0.0, 100.0, 30.0));
        menu.hits.push((menu.panel.unwrap(), 1));
        menu.scroll_max = 24.0;
        state.menu = Some(menu);
        state
    }

    #[test]
    fn escape_dismisses_only_the_menu_until_the_key_is_released() {
        let mut state = opened();
        let mut ev = crate::app::KeyIn {
            logical_key: Key::Named(NamedKey::Escape),
            physical_key: PhysicalKey::Code(winit::keyboard::KeyCode::Escape),
            text: None, state: ElementState::Pressed, repeat: false,
        };
        let mods = ModifiersState::empty();
        assert!(state.key(&ev, mods));
        assert!(!state.is_open());
        ev.repeat = true;
        assert!(state.key(&ev, mods));
        ev.state = ElementState::Released;
        ev.repeat = false;
        assert!(state.key(&ev, mods));
        ev.state = ElementState::Pressed;
        assert!(!state.key(&ev, mods));
    }

    #[test]
    fn scroll_invalidates_old_hits_and_outside_click_does_not_reach_the_page() {
        let mut state = opened();
        assert!(state.wheel(MouseScrollDelta::LineDelta(0.0, -1.0), (5.0, 5.0), 2.0));
        assert_eq!(state.menu.as_ref().unwrap().scroll, 24.0);
        assert!(state.menu.as_ref().unwrap().hits.is_empty());
        let outside = (120.0, 150.0);
        assert!(state.mouse(MouseButton::Left, ElementState::Pressed, outside));
        assert!(!state.is_open());
        assert!(state.mouse(MouseButton::Left, ElementState::Released, outside));
        assert!(!state.mouse(MouseButton::Left, ElementState::Pressed, outside));
    }
}
