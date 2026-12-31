//! Deep controls for assistants, typography and the shared prompt, in nus's native settings.
use super::*;
use crate::connections::{Connection as RouteEntry, Directory, Editor as ConnectionEditor, Kind as ConnectionKind, Part};
use crate::{
    assistants::{self, Field},
    fonts::{Family, Weight},
    prompt::{Preset, Route, SearchEngine, Source},
};
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    AssistantTab(usize),
    AddConnection(ConnectionKind, bool),
    EditConnection(u64),
    UseConnection(u64),
    AutoAsk,
    SaveConnection(bool),
    DeleteConnection,
    CancelConnection,
    CheckEndpoint(bool),
    TerminalDefault(u8),
    Tools(u8),
    /// Connect (true) or disconnect an assistant's hooks: the Ledger's feed.
    Hooks(u8, bool),
    Check,
    Default(u8),
    Draft(u8),
    Setup(u8, u8),
    Edit(Field),
    Memory,
    Template(u8),
    Session(u64),
    BackToAsk,
    Work,
    PromptPreset(Preset),
    Source(Source, u8),
    Move(Source, i8),
    Count(Source, i8),
    Limit(bool, i8),
    Route(Route),
    Engine(SearchEngine),
    EditSearchUrl,
    Layout(u8),
    Pin,
    Unpin(usize),
    SavedLibrary,
    SavedOption(u8),
    SavedEdit(usize, bool),
    SavedUse(usize, bool),
    SavedMove(usize, i8),
    SavedCopy(usize),
    SavedRun(bool),
    Home,
    Pairing(u8),
    EditorFont(Family),
    EditorWeight(Weight),
    TypeSize(u8, i8),
    TypeLine(u8, i8),
    Tracking(i8),
    ResetType,
    NotesFont(Family),
    NotesWeight(Weight),
    NotesTracking(i8),
    NotesMeasure(i8),
}
pub(crate) fn terminal_hit(pane: &str) -> Hit {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    pane.hash(&mut h);
    Hit::Session(h.finish())
}

fn hit(h: Hit) -> super::Hit {
    super::Hit::Workspace(h)
}
fn strip(items: Vec<(&str, Hit, bool)>) -> Control {
    Control::Strip(
        items
            .into_iter()
            .map(|(n, h, on)| (n.into(), hit(h), on))
            .collect(),
    )
}
fn info(s: impl Into<String>) -> (String, Control) {
    (String::new(), Control::Info(s.into()))
}
fn buttons(items: Vec<(&str, Hit)>) -> Control {
    strip(items.into_iter().map(|(n, h)| (n, h, false)).collect())
}
pub fn label(h: Hit) -> String {
    match h {
        Hit::Tools(i) => format!(
            "Review {} connection to nus tools",
            assistants::NAMES[i as usize]
        ),
        Hit::Hooks(i, on) => format!("{} {} status hooks", if on { "Connect" } else { "Disconnect" }, assistants::NAMES[i as usize]),
        Hit::AssistantTab(i) => format!(
            "Assistants · {}",
            ["Connections", "Work", "Context", "Advanced"][i]
        ),
        Hit::AddConnection(kind, acp) => format!("Add {} connection", if acp { "ACP".to_string() } else { format!("{kind:?}") }),
        Hit::EditConnection(_) => "Edit connection".into(),
        Hit::UseConnection(_) => "Select connection".into(),
        Hit::AutoAsk => "Use automatic Ask selection".into(),
        Hit::SaveConnection(false) => "Save connection".into(),
        Hit::SaveConnection(true) => "Confirm removal".into(),
        Hit::DeleteConnection => "Remove connection".into(),
        Hit::CancelConnection => "Cancel changes".into(),
        Hit::CheckEndpoint(true) => "Send small test prompt".into(),
        Hit::CheckEndpoint(false) => "List models".into(),
        Hit::TerminalDefault(i) => format!("Use {} for terminal sessions", assistants::NAMES[i as usize]),
        Hit::Check => "Check built-in assistant connections".into(),
        Hit::Default(i) => format!("Use {} for Ask", assistants::NAMES[i as usize]),
        Hit::Draft(i) => format!("Start {} session", assistants::NAMES[i as usize]),
        Hit::Setup(i, k) => format!(
            "{} {}",
            assistants::NAMES[i as usize],
            match k {
                0 => "installation guide",
                1 => "sign in or start service",
                _ => "diagnose in terminal",
            }
        ),
        Hit::Edit(field) => format!("Edit {field:?}"),
        Hit::Memory => "Edit assistant memory".into(),
        Hit::Template(i) => format!(
            "Draft {}",
            ["a task", "a plan", "a code review"][i as usize]
        ),
        Hit::Session(_) => "Resume terminal".into(),
        Hit::BackToAsk => "Back to Ask".into(),
        Hit::Work => "Open work in Hatch".into(),
        Hit::PromptPreset(p) => format!("Prompt preset · {}", p.name()),
        Hit::Source(s, k) => format!(
            "{} · {}",
            s.name(),
            if k == 0 {
                "show on home"
            } else {
                "include in search"
            }
        ),
        Hit::Move(s, k) => format!("Move {} {}", s.name(), if k < 0 { "up" } else { "down" }),
        Hit::Count(s, k) => format!(
            "{} {} suggestions",
            s.name(),
            if k < 0 { "fewer" } else { "more" }
        ),
        Hit::Limit(home, k) => format!(
            "{} {} results",
            if home { "Home" } else { "Search" },
            if k < 0 { "fewer" } else { "more" }
        ),
        Hit::Route(r) => format!("Enter routes to {}", r.name()),
        Hit::Engine(e) => format!("Search with {}", e.name()),
        Hit::EditSearchUrl => "Edit the custom search engine".into(),
        Hit::Layout(k) => [
            "Wide prompt",
            "Compact suggestions",
            "Prompt near top",
            "Show route keys at the foot of Home",
        ][k as usize]
            .into(),
        Hit::Pin => "Add a saved prompt shortcut".into(),
        Hit::Unpin(i) => format!("Remove saved shortcut {}", i + 1),
        Hit::SavedLibrary => "Manage saved commands".into(),
        Hit::SavedOption(k) => ["Show saved command previews", "Show collection entry", "Run saved shell commands on activation"][k as usize].into(),
        Hit::SavedEdit(i, name) => format!("{} saved command {}", if name {"Rename"} else {"Edit"}, i+1),
        Hit::SavedUse(i, run) => format!("{} saved command {}", if run {"Run"} else {"Open or insert"}, i+1),
        Hit::SavedMove(i, d) => format!("Move saved command {} {}", i+1, if d<0 {"up"} else {"down"}),
        Hit::SavedCopy(i) => format!("Copy saved command {}",i+1),
        Hit::SavedRun(run) => if run {"Run saved shell commands on activation"}else{"Insert saved shell commands for review"}.into(),
        Hit::Home => "Open Home prompt".into(),
        Hit::Pairing(i) => format!(
            "Font pairing · {}",
            PAIRINGS[i as usize].0
        ),
        Hit::EditorFont(f) => format!("Editor font · {}", f.name()),
        Hit::EditorWeight(w) => format!("Editor weight · {}", w.name()),
        Hit::TypeSize(r, k) => format!(
            "{} text {}",
            ["Interface", "Terminal", "Editor", "Notes"][r as usize],
            if k < 0 { "smaller" } else { "larger" }
        ),
        Hit::TypeLine(r, k) => format!(
            "{} lines {}",
            match r { 1 => "Terminal", 3 => "Notes", _ => "Editor" },
            if k < 0 { "tighter" } else { "looser" }
        ),
        Hit::Tracking(k) => format!(
            "Terminal columns {}",
            if k < 0 { "tighter" } else { "wider" }
        ),
        Hit::ResetType => "Reset typography".into(),
        Hit::NotesFont(f) => format!("Notes font · {}", f.name()),
        Hit::NotesWeight(w) => format!("Notes weight · {}", w.name()),
        Hit::NotesTracking(k) => format!("Notes letters {}", if k < 0 { "tighter" } else { "wider" }),
        Hit::NotesMeasure(k) => format!("Notes lines {}", if k < 0 { "shorter" } else { "longer" }),
    }
}
// Keep the samples and the command that applies a pairing on one source of truth.
const PAIRINGS: [(&str, Family, Family); 4] = [
    ("Classic", Family::Plex, Family::Plex),
    ("Clear", Family::Areal, Family::JetBrains),
    ("Areal", Family::ArealSemiMono, Family::ArealMono),
    ("Expressive", Family::Areal, Family::Victor),
];

pub(crate) fn pairing(index: u8) -> (Family, Family) {
    let &(_, ui, code) = PAIRINGS.get(index as usize).unwrap_or(&PAIRINGS[0]);
    (ui, code)
}

enum Specimen {
    Pair(u8),
    Face(u8, Family),
    Weight(u8, Weight),
}

fn specimen(hit: super::Hit) -> Option<Specimen> {
    use super::Hit as H;
    Some(match hit {
        H::Workspace(Hit::Pairing(k)) => Specimen::Pair(k),
        H::UiFont(f) => Specimen::Face(0, f),
        H::TermFont(f) => Specimen::Face(1, f),
        H::Workspace(Hit::EditorFont(f)) => Specimen::Face(2, f),
        H::Workspace(Hit::NotesFont(f)) => Specimen::Face(3, f),
        H::UiWeight(w) => Specimen::Weight(0, w),
        H::TermWeight(w) => Specimen::Weight(1, w),
        H::Workspace(Hit::EditorWeight(w)) => Specimen::Weight(2, w),
        H::Workspace(Hit::NotesWeight(w)) => Specimen::Weight(3, w),
        _ => return None,
    })
}

pub(super) fn is_studio_font(hit: super::Hit) -> bool {
    specimen(hit).is_some()
}

impl App {
    fn role_font(&self, role: u8) -> (Family, Weight) {
        let b = &self.behavior;
        let c = &b.typography;
        match role {
            0 => (b.ui_font, b.ui_weight),
            1 => (b.term_font, b.term_weight),
            2 => (c.editor_family, c.editor_weight),
            _ => (c.notes_family, c.notes_weight),
        }
    }

    // Four and six face strips break into even rows. The same geometry drives
    // scrolling, clipping, pointer targets and the specimens themselves.
    fn font_grid(&self, items: &[(String, super::Hit, bool)], w: f32) -> (usize, f32, f32) {
        let (min, height) = match items.first().and_then(|item| specimen(item.1)) {
            Some(Specimen::Pair(_)) => (156.0, 76.0),
            Some(Specimen::Weight(..)) => (111.0, 38.0),
            _ => (170.0, 74.0),
        };
        let gap = self.px(8.0);
        let cols = (1..=items.len())
            .rev()
            .find(|&n| items.len() % n == 0 && n as f32 * (self.px(min) + gap) <= w + gap)
            .unwrap_or(1);
        (cols, self.px(height), gap)
    }

    pub(super) fn studio_fonts_height(&self, items: &[(String, super::Hit, bool)], w: f32) -> f32 {
        let (cols, h, gap) = self.font_grid(items, w);
        items.len().div_ceil(cols) as f32 * (h + gap) + self.px(8.0)
    }

    pub(super) fn draw_studio_fonts(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        items: Vec<(String, super::Hit, bool)>,
    ) {
        let (cols, h, gap) = self.font_grid(&items, r.w);
        let pitch = (r.w + gap) / cols as f32;
        let ink = self.theme.ink;
        let pad = self.px(12.0);
        for (i, (name, hit, on)) in items.into_iter().enumerate() {
            let x = r.x + ((i % cols) as f32 * pitch).round();
            let y = r.y + (i / cols) as f32 * (h + gap);
            let right = r.x + ((i % cols + 1) as f32 * pitch).round() - gap;
            let card = Rect::new(x, y, right - x, h);
            let visible = scene.clip().map_or(card, |clip| card.intersect(&clip));
            if visible.h <= 0.0 || visible.w <= 0.0 {
                continue;
            }
            let Some(kind) = specimen(hit) else {
                continue;
            };
            self.settings_hits.push((card, hit));
            let key = hover_key(&format!("specimen:{hit:?}"), i);
            let hover = self.studio_hover(scene, card, key);
            let color = if on { self.on_fill(ink) } else { ink };
            if on {
                scene.rect(card, ink);
            } else {
                scene.rect(card, fade(ink, 0.025 + 0.06 * hover));
                scene.outline(card, self.px(1.0), fade(ink, 0.27 + 0.55 * hover));
                if hover > 0.0 {
                    scene.hline(
                        x,
                        card.bottom() - self.px(2.0),
                        card.w * hover,
                        self.px(2.0),
                        ink,
                    );
                }
            }

            let style = Style {
                color,
                tracking: 0.0,
                ..self.ui()
            };
            let width = (card.w - 2.0 * pad).max(1.0);
            match kind {
                Specimen::Pair(index) => {
                    let (ui, code) = pairing(index);
                    let title = Style {
                        font: self.font_face(ui, Weight::Regular, ""),
                        px: self.px(22.0),
                        ..style
                    };
                    let sample = Style {
                        font: self.font_face(code, Weight::Regular, ""),
                        px: self.px(15.0),
                        ..style
                    };
                    self.fonts.draw(
                        scene,
                        title,
                        x + pad,
                        y + self.px(31.0),
                        &self.fit(title, name, width),
                    );
                    self.fonts
                        .draw(scene, sample, x + pad, y + self.px(59.0), &self.fit(sample, "fn main() {}", width));
                    if visible.contains(self.mouse.0, self.mouse.1) {
                        self.offer_tip(
                            key,
                            visible,
                            format!(
                                "Interface · {}\nTerminal and editor · {}",
                                ui.name(),
                                code.name()
                            ),
                        );
                    }
                }
                Specimen::Face(role, family) => {
                    let (_, weight) = self.role_font(role);
                    let face = Style {
                        font: self.font_face(family, weight, ""),
                        px: self.px(23.0),
                        ..style
                    };
                    let sample = if self.fonts.measure(face, "Aa 0O 1lI") <= width - self.px(18.0) {
                        "Aa 0O 1lI"
                    } else {
                        "Aa 0O"
                    };
                    self.fonts
                        .draw(scene, face, x + pad, y + self.px(32.0), &self.fit(face, sample, width - self.px(18.0)));
                    if on {
                        let size = self.px(16.0);
                        self.fonts.draw_icon(
                            scene,
                            icons::CHECK,
                            size,
                            card.right() - pad - size,
                            y + self.px(15.0),
                            color,
                        );
                    }
                    let caption = Style {
                        px: self.px(12.0) * self.behavior.typography.ui_scale,
                        ..style
                    };
                    let label = self.fit(caption, name.as_str(), width);
                    self.fonts
                        .draw(scene, caption, x + pad, y + self.px(59.0), &label);
                    if label.as_ref() != name.as_str() {
                        self.offer_tip(key, visible, name);
                    }
                }
                Specimen::Weight(role, weight) => {
                    let (family, _) = self.role_font(role);
                    let system = self
                        .behavior
                        .typography
                        .system
                        .get(role as usize)
                        .cloned()
                        .unwrap_or_default();
                    let font = self.font_face(family, weight, &system);
                    let mut face = Style {
                        font,
                        px: self.px(14.0),
                        ..style
                    };
                    let available = (card.w - self.px(12.0)).max(1.0);
                    let span = self.fonts.measure(face, &name);
                    if span > available {
                        face.px = (face.px * available / span).floor().max(self.px(10.0));
                    }
                    let text = self.fit(face, name, available);
                    let start = x + (card.w - self.fonts.measure(face, &text)) * 0.5;
                    self.fonts
                        .draw(scene, face, start, y + self.px(24.0), &text);
                }
            }
        }
    }
}

impl App {
    pub(super) fn apply_workspace_setting(&mut self, h: Hit) {
        match h {
            Hit::Tools(i) => self.review_assistant_tools(i),
            Hit::Hooks(i, on) => self.review_assistant_hooks(i, on),
            Hit::AssistantTab(i) => {
                self.assistants.tab = i;
                if let Some(s) = self.settings_pane_mut()
                {
                    s.scroll = 0.0;
                }
            }
            Hit::Check => self.assistants.refresh(self.behavior.assistants.clone()),
            Hit::Default(i) => self.set_ask_destination(assistants::BINS[i as usize].into()),
            Hit::TerminalDefault(i) => self.behavior.assistants.terminal = assistants::BINS[i as usize].into(),
            Hit::AutoAsk => self.set_ask_destination(String::new()),
            Hit::AddConnection(kind, acp) => {
                let entry = RouteEntry { kind, acp, ..Default::default() };
                self.show_connection_editor(Some(ConnectionEditor {entry, ..Default::default()}));
            }
            Hit::EditConnection(token) => {
                match Directory::read().and_then(|dir| dir.find(token).cloned()) {
                    Ok(c) if !c.legacy => self.show_connection_editor(Some(ConnectionEditor {
                        original: Some(c.clone()), entry: c, ..Default::default()
                    })),
                    Ok(_) => {},
                    Err(message) => self.notice_problem("Connection unavailable", message),
                }
            }
            Hit::UseConnection(token) => {
                let result = Directory::read().and_then(|mut dir| {
                    let c = dir.find(token)?;
                    if c.kind == ConnectionKind::Work {
                        dir.select_work(token)?;
                    } else {
                        self.set_ask_destination(c.id());
                    }
                    Ok(())
                });
                if let Err(message) = result { self.notice_problem("Connection unavailable", message); }
            }
            Hit::CheckEndpoint(test) => {
                if let Some(e) = self.assistants.editor.as_mut() { e.probe(test); }
            }
            Hit::SaveConnection(remove) => self.finish_connection_editor(remove),
            Hit::DeleteConnection => {
                if let Some(e) = self.assistants.editor.as_mut() { e.deleting = true; }
                if let Some(s) = self.settings_pane_mut() { s.scroll = 0.0; }
            }
            Hit::CancelConnection => {
                if let Some(e) = self.assistants.editor.as_mut().filter(|e|e.deleting) {
                    e.deleting = false;
                } else { self.show_connection_editor(None); }
            }
            Hit::Draft(i) => self.draft_assistant(i, ""),
            Hit::Setup(i, k) => self.assistant_setup(i, k),
            Hit::Edit(Field::Model(i)) => self.choose_model(i),
            Hit::Edit(f) => self.edit_preference(f),
            Hit::Memory => self.assistant_memory(),
            Hit::Template(k) => {
                let id = self.default_assistant();
                self.draft_assistant(
                    id,
                    [
                        "",
                        "Make a plan for ",
                        "Review the current changes. Explain issues before making edits.",
                    ][k as usize],
                );
            }
            Hit::Session(_) => {
                let target = self.tabs.iter().enumerate()
                    .filter(|(_, tab)| tab.peek.is_none())
                    .find_map(|(i, tab)| std::iter::once((false, &tab.left))
                        .chain(tab.right.as_ref().map(|p| (true, p)))
                        .find_map(|(right, p)| match p {
                            Pane::Term(t) if terminal_hit(&t.pane_uid) == h => Some((i, right)),
                            _ => None,
                        }));
                if let Some((i, right)) = target {
                    if self.tabs[i].hatch {
                        self.close_settings();
                        self.open_hatch_target(crate::hatch_work::Target {
                            window: u64::from(self.window.id()), tab: self.tabs[i].id, right,
                        });
                    } else {
                        self.tabs[i].focus_right = right;
                        self.activate(i);
                    }
                } else {
                    self.notice_problem("Session ended", "The original terminal is no longer available.");
                }
            }
            Hit::BackToAsk => {
                self.close_settings();
                if let Some(ask) = self.ask_term().and_then(|t| t.ask.as_mut()) {
                    ask.focus = true;
                }
            }
            Hit::Work => self.run(crate::app::Action::Hatch),
            Hit::PromptPreset(p) => {
                // Shortcuts and the engine are yours, not the preset's.
                let saved = std::mem::take(&mut self.behavior.prompt.saved);
                let names = std::mem::take(&mut self.behavior.prompt.saved_names);
                let options = (self.behavior.prompt.saved_preview,self.behavior.prompt.saved_library,self.behavior.prompt.saved_run);
                let (engine, search_url) = (self.behavior.prompt.engine, std::mem::take(&mut self.behavior.prompt.search_url));
                self.behavior.prompt = crate::prompt::Config::preset(p);
                self.behavior.prompt.saved = saved;
                self.behavior.prompt.saved_names = names;
                (self.behavior.prompt.saved_preview,self.behavior.prompt.saved_library,self.behavior.prompt.saved_run)=options;
                self.behavior.prompt.engine = engine;
                self.behavior.prompt.search_url = search_url;
            }
            Hit::Source(source, k) => {
                self.behavior.prompt.sources = self.behavior.prompt.ordered();
                if let Some(s) = self
                    .behavior
                    .prompt
                    .sources
                    .iter_mut()
                    .find(|s| s.source == source)
                {
                    if k == 0 {
                        s.home = !s.home;
                    } else {
                        s.search = !s.search;
                    }
                }
            }
            Hit::Move(source, delta) => {
                let v = self.behavior.prompt.ordered();
                self.behavior.prompt.sources = v;
                let v = &mut self.behavior.prompt.sources;
                if let Some(i) = v.iter().position(|s| s.source == source) {
                    let j = (i as isize + delta as isize).clamp(0, v.len() as isize - 1) as usize;
                    v.swap(i, j);
                }
            }
            Hit::Count(source, delta) => {
                self.behavior.prompt.sources = self.behavior.prompt.ordered();
                if let Some(s) = self
                    .behavior
                    .prompt
                    .sources
                    .iter_mut()
                    .find(|s| s.source == source)
                {
                    s.count = (s.count as i16 + delta as i16).clamp(1, 8) as u8;
                }
            }
            Hit::Limit(home, delta) => {
                let n = if home {
                    &mut self.behavior.prompt.home_limit
                } else {
                    &mut self.behavior.prompt.search_limit
                };
                *n = (*n as i16 + delta as i16).clamp(if home { 0 } else { 1 }, 12) as u8;
            }
            Hit::Route(r) => self.behavior.prompt.route = r,
            Hit::Engine(e) => {
                self.behavior.prompt.engine = e;
                // Custom with nothing to fill: ask for the template.
                if e == SearchEngine::Custom && !self.behavior.prompt.search_url.contains("%s") {
                    self.apply_workspace_setting(Hit::EditSearchUrl);
                }
            }
            Hit::EditSearchUrl => {
                self.open_palette(crate::app::PaletteMode::Go);
                if let Some((_, input)) = self.palette.as_mut() {
                    let cur = &self.behavior.prompt.search_url;
                    *input = format!("search {}", if cur.contains("%s") { cur.as_str() } else { "https://example.com/search?q=%s" });
                }
            }
            Hit::Layout(k) => {
                let c = &mut self.behavior.prompt;
                let v = match k {
                    0 => &mut c.wide,
                    1 => &mut c.compact,
                    2 => &mut c.top,
                    _ => &mut c.hints,
                };
                *v = !*v;
            }
            Hit::Pin => self.open_palette(crate::app::PaletteMode::PromptPin),
            Hit::SavedLibrary => self.open_settings_at(super::SEC_SAVED, None),
            Hit::SavedOption(k) => {
                let c=&mut self.behavior.prompt;
                let value=match k {0=>&mut c.saved_preview,1=>&mut c.saved_library,_=>&mut c.saved_run};
                *value=!*value;
            }
            Hit::SavedEdit(i,name) => {
                let c=&self.behavior.prompt;
                if let Some(value)=c.saved.get(i) {
                    let input=if name {c.saved_names.get(value).cloned().unwrap_or_default()}else{value.clone()};
                    let mode=if name {crate::app::PaletteMode::SavedName(i)}else{crate::app::PaletteMode::SavedEdit(i)};
                    self.open_palette(mode); self.palette=Some((mode,input));
                }
            }
            Hit::SavedUse(i,run) => self.saved_use(i,run),
            Hit::SavedCopy(i) => {if let Some(value)=self.behavior.prompt.saved.get(i){if let Ok(mut cb)=arboard::Clipboard::new(){let _=cb.set_text(value.clone());}}},
            Hit::SavedRun(run) => self.behavior.prompt.saved_run=run,
            Hit::SavedMove(i,delta) => {let v=&mut self.behavior.prompt.saved;let j=i as isize+delta as isize;if i<v.len() && j>=0 && (j as usize)<v.len(){v.swap(i,j as usize);}},
            Hit::Unpin(i) => {
                if i < self.behavior.prompt.saved.len() {
                    let value=self.behavior.prompt.saved.remove(i);
                    self.behavior.prompt.saved_names.remove(&value);
                }
            }
            Hit::Home => self.open_home(),
            Hit::Pairing(i) => self.font_pairing(i),
            Hit::EditorFont(f) => {
                self.behavior.typography.editor_family = f;
                self.behavior.typography.system[2].clear();
                self.apply_fonts();
            }
            Hit::EditorWeight(w) => {
                self.behavior.typography.editor_weight = w;
                self.apply_fonts();
            }
            Hit::TypeSize(role, delta) => {
                let c = &mut self.behavior.typography;
                match role {
                    0 => c.ui_scale += (delta as f32) * 0.05,
                    1 => c.terminal_size += delta as f32,
                    3 => c.notes_size += delta as f32,
                    _ => c.editor_size += delta as f32,
                };
                self.apply_fonts();
            }
            Hit::TypeLine(role, delta) => {
                let c = &mut self.behavior.typography;
                match role {
                    1 => c.terminal_line += delta as f32 * 0.05,
                    3 => c.notes_line += delta as f32 * 0.05,
                    _ => c.editor_line += delta as f32 * 0.05,
                }
                self.apply_fonts();
            }
            Hit::NotesFont(f) => {
                self.behavior.typography.notes_family = f;
                self.apply_fonts();
            }
            Hit::NotesWeight(w) => {
                self.behavior.typography.notes_weight = w;
                self.apply_fonts();
            }
            Hit::NotesTracking(delta) => {
                self.behavior.typography.notes_spacing += delta as f32 * 0.25;
                self.apply_fonts();
            }
            Hit::NotesMeasure(delta) => {
                let c = &mut self.behavior.typography;
                // Steps of eight characters; below 40 is as wide as the pane.
                let next = if c.notes_measure == 0 { if delta < 0 { 0 } else { 40 } } else { (c.notes_measure as i32 + delta as i32 * 8).max(0) as u16 };
                c.notes_measure = if next < 40 { 0 } else { next };
                self.apply_fonts();
            }
            Hit::Tracking(delta) => {
                self.behavior.typography.terminal_spacing += delta as f32 * 0.25;
                self.apply_fonts();
            }
            Hit::ResetType => self.font_pairing(0),
        }
    }
    pub(super) fn prompt_settings(&self) -> Vec<(String, Control)> {
        let c = &self.behavior.prompt;
        let mut rows=vec![info("The Home prompt and the command palette show suggestions from these sources. Pick a starting point, then adjust the mix. The preview shows your real suggestions; point at anything about typing to see what appears while you type."),
   ("START FROM A PRESET".into(),strip(Preset::ALL.into_iter().map(|p|(p.name(),Hit::PromptPreset(p),c.matches(p))).collect())),
   ("WHAT'S SUGGESTED".into(),Control::Section),
   ("".into(),Control::Sources(c.ordered().into_iter().map(|s|(s.source,s.home,s.search,s.count)).collect())),
   info("Before typing: what Home lists on an empty line. While typing: what's searched as you type. How many: the most from each source. Empty sources take no space."),
   ("MOST BEFORE TYPING".into(),Control::Stepper(c.home_limit.to_string(),hit(Hit::Limit(true,-1)),hit(Hit::Limit(true,1)))),
   ("MOST WHILE TYPING".into(),Control::Stepper(c.search_limit.to_string(),hit(Hit::Limit(false,-1)),hit(Hit::Limit(false,1)))),
   ("PRESSING ENTER".into(),Control::Section),
   ("WITH NO SUGGESTION PICKED, ENTER".into(),strip(Route::ALL.into_iter().map(|r|(match r { Route::Automatic=>"Opens a URL, else runs it", Route::Shell=>"Runs it in a shell", Route::Web=>"Searches the web", Route::Assistant=>"Asks your assistant" },Hit::Route(r),c.route==r)).collect())),
   info("Prefixes always win: > runs a command, ? searches the web, @claude, @codex or @ollama asks that assistant (you review the prompt before it's sent)."),
   ("SEARCH ENGINE".into(),strip(SearchEngine::ALL.into_iter().map(|e|(e.name(),Hit::Engine(e),c.engine==e)).collect())),
   info(match c.engine {
       SearchEngine::Custom if c.search_url.contains("%s") => format!("Searches go to {} (%s is where your words go).", c.search_url),
       SearchEngine::Custom => "Custom needs an address with %s where the words go, like https://example.com/search?q=%s. Until then, Google answers.".to_string(),
       e => format!("Web searches go to {}.", e.name()),
   }),
   (String::new(),buttons(vec![("Set a custom search address",Hit::EditSearchUrl)])),
   ("HOW IT LOOKS".into(),Control::Section),
   ("LAYOUT".into(),strip(vec![("Full width",Hit::Layout(0),c.wide),("Tighter rows",Hit::Layout(1),c.compact),("Line near the top",Hit::Layout(2),c.top),("Hints at the bottom",Hit::Layout(3),c.hints)])),
   info("Each is on or off. Hints at the bottom shows where Enter will go (shell, web, assistant) and lets you click one to switch."),
   ("SAVED COMMANDS".into(),Control::Section)];
        rows.extend(self.saved_options());
        rows.push(("YOUR COLLECTION".into(), buttons(vec![("Manage saved commands",Hit::SavedLibrary),("Add a command",Hit::Pin)])));
        rows.push((String::new(), buttons(vec![("Open Home", Hit::Home)])));
        rows
    }
    fn saved_options(&self) -> Vec<(String,Control)> {
        let c=&self.behavior.prompt;
        vec![("SHOW IN SUGGESTIONS".into(),strip(vec![("The command under its name",Hit::SavedOption(0),c.saved_preview),("A “Saved commands” entry",Hit::SavedOption(1),c.saved_library)])),
            ("PICKING A SAVED SHELL COMMAND".into(),strip(vec![("Puts it on the line to review",Hit::SavedRun(false),!c.saved_run),("Runs it right away",Hit::SavedRun(true),c.saved_run)])),
            info("Saved items keep their bookmark mark and action label. Insert opens a terminal with the command ready to edit; Run executes it. URLs open normally and assistant prompts still open a review.")]
    }
    pub(super) fn saved_settings(&self) -> Vec<(String,Control)> {
        let c=&self.behavior.prompt;
        let source=c.ordered().into_iter().find(|s|s.source==Source::Saved).unwrap();
        let mut rows=vec![info("Your reusable commands, links and assistant prompts. Name them, keep the command visible, and choose where they appear."),
            ("COLLECTION".into(),buttons(vec![("Add command",Hit::Pin),("Open Home",Hit::Home)])),
            (format!("VISIBILITY · {} SUGGESTIONS",source.count),strip(vec![("Before typing",Hit::Source(Source::Saved,0),source.home),("While searching",Hit::Source(Source::Saved,1),source.search),("Fewer",Hit::Count(Source::Saved,-1),false),("More",Hit::Count(Source::Saved,1),false)]))];
        let mut options=rows.split_off(2);
        options.extend(self.saved_options());
        rows.push((format!("YOUR COMMANDS · {}",c.saved.len()),Control::Caption));
        if c.saved.is_empty(){rows.push(info("Save your first command. Try > cargo test, a project folder, a website, or @codex review the changes. Saving never executes it."));}
        for (i,_) in c.saved.iter().enumerate(){
            rows.push((String::new(),Control::SavedCommand(i)));
        }
        rows.push(("PALETTE OPTIONS".into(),Control::Caption));
        rows.extend(options);
        rows
    }
    fn show_connection_editor(&mut self, editor: Option<ConnectionEditor>) {
        self.assistants.editor = editor;
        self.assistants.tab = 0;
        self.settings_focus = None;
        if let Some(s) = self.settings_pane_mut() { s.scroll = 0.0; }
        self.dirty = true;
    }

    fn finish_connection_editor(&mut self, remove: bool) {
        let Some(editor) = &self.assistants.editor else { return };
        if remove != editor.deleting { return; }
        let was_ask = editor.original.as_ref().is_some_and(|c| c.id() == self.behavior.ask_backend);
        if let Err(detail) = Directory::read().and_then(|mut dir| dir.update(editor, remove)) {
            self.notice_problem("Connection unchanged", detail);
            return;
        }
        if was_ask && !remove { self.behavior.ask_backend = editor.entry.id(); }
        // Reusing a removed name must not implicitly select a new destination.
        if was_ask && remove {
            self.behavior.ask_backend = "unavailable".to_owned();
            self.notice(nus_render::text::icons::ASSISTANT, "Choose an Ask destination", "Sending is paused until you select one.");
        }
        self.show_connection_editor(None);
    }

    fn connection_form(&self, editor: &ConnectionEditor) -> Vec<(String, Control)> {
        let c = &editor.entry;
        let title = if editor.original.is_none() {"Add"} else {"Edit"};
        if editor.deleting {
            return vec![
                info(format!("Remove {} from this device? Running requests keep their original connection.", c.name)),
                (String::new(),buttons(vec![("Remove", Hit::SaveConnection(true)), ("Keep", Hit::CancelConnection)]))
            ];
        }
        let mut rows = vec![(format!("{} · {}", title, c.label()), Control::Caption)];
        let field = |part: Part, value: &str, empty: &str| {
            let shown = if value.is_empty() { empty.to_owned() } else { crate::secrets::scrub(value).text };
            (part.label().to_owned(), buttons(vec![(&shown, Hit::Edit(Field::Connection(part)))]))
        };
        rows.push(field(Part::Name, &c.name, "Choose a name"));
        match c.kind {
            ConnectionKind::Endpoint => {
                rows.push(info("OpenAI-compatible chat completions. Use the base URL including /v1, such as http://127.0.0.1:1234/v1 for a local server."));
                rows.push(field(Part::Base, &c.url, "Enter URL"));
                rows.push(field(Part::Variable, &c.key_env, "Optional · e.g. MY_SERVER_API_KEY"));
                rows.push(field(Part::Model, &c.model, "Enter or choose a model ID"));
                rows.push((String::new(), buttons(vec![("List models", Hit::CheckEndpoint(false)), ("Send test", Hit::CheckEndpoint(true))])));
                rows.push(info("List models contacts the server. Send test asks it to reply OK and may incur a charge. Neither sends workspace data."));
                if !editor.status.is_empty() { rows.push(info(editor.status.clone())); }
            }
            ConnectionKind::Command => {
                rows.push(info("This command runs in your shell. It reads the question from stdin and writes a single answer to stdout."));
                rows.push(field(Part::Command, &c.command, "Enter command"));
            }
            ConnectionKind::Work => {
                rows.push(info(if c.acp {
                    "Start an ACP v1 agent over stdio. The agent owns model settings and login. Permission requests are declined."
                } else {
                    "Run a trusted command in a separate Git worktree. It receives the task on stdin and can edit files in the copy."
                }));
                rows.push(field(Part::Command, &c.command, if c.acp { "Enter ACP server command" } else { "Enter command" }));
                if c.acp {
                    rows.push(field(Part::Model, &c.model, "Optional · use agent default"));
                    rows.push(info("A pinned model requires agent support and confirmation. If unavailable, the task stops before sending your prompt."));
                }
                rows.push(field(Part::Check, &c.check, "Enter project check · required to apply"));
                rows.push(info("The copy starts at HEAD. Your working edits stay here. Commands run with your account’s access. PORT and NUS_TEST_PORT identify a spare test port."));
            }
        }
        rows.push(info("Saved on this device. Keep credentials in your tool’s login or environment."));
        let mut actions = vec![("Save connection", Hit::SaveConnection(false)), ("Cancel", Hit::CancelConnection)];
        if editor.original.is_some() { actions.push(("Remove…", Hit::DeleteConnection)); }
        rows.push((String::new(), buttons(actions)));
        rows
    }

    pub(super) fn assistants_settings(&self) -> Vec<(String, Control)> {
        if self.assistants.tab == 0 {
            if let Some(e) = &self.assistants.editor {
                return self.connection_form(e);
            }
        }
        let mut tabs: Vec<_> = ["Connections","Work","Context","Advanced"].into_iter()
            .enumerate().map(|(i,n)|(n,Hit::AssistantTab(i),self.assistants.tab==i)).collect();
        if self.tabs.get(self.active).is_some_and(|t| matches!(t.focused_ref(), Pane::Term(term) if term.ask.is_some())) {
            tabs.push(("Back to Ask", Hit::BackToAsk, false));
        }
        let mut rows = vec![(String::new(), strip(tabs))];
        match self.assistants.tab {
            0 => {
                let dir = Directory::read();
                let selected = &self.behavior.ask_backend;
                let label = selected.strip_prefix("declared:").or_else(|| selected.strip_prefix("endpoint:"));
                let name = match label {
                    Some(name) if !dir.as_ref().is_ok_and(|d| d.items.iter().any(|c| c.id()==*selected)) => format!("{name} (unavailable)"),
                    Some(name) => name.to_string(),
                    None if selected.is_empty() => "Automatic".into(),
                    None if selected == "unavailable" => "Choose a connection".into(),
                    None => selected.to_string(),
                };
                let work = dir.as_ref().ok().map(|d| d.work.as_str()).filter(|s| !s.is_empty()).unwrap_or("Choose an agent");
                rows.push(info(format!("Ask · {name}    /    Work · {work}    /    Terminal · {}", assistants::NAMES[self.default_assistant() as usize])));
                rows.push(("ADD A CONNECTION".into(), buttons(vec![
                    ("Model endpoint", Hit::AddConnection(ConnectionKind::Endpoint, false)),
                    ("Ask command", Hit::AddConnection(ConnectionKind::Command, false)),
                    ("Work command", Hit::AddConnection(ConnectionKind::Work, false)),
                    ("ACP agent", Hit::AddConnection(ConnectionKind::Work, true)),
                ])));
                rows.push(info("Ask returns one answer. Work runs in a separate copy for review in Hatch. Terminal opens an interactive CLI."));
                match dir {
                    Err(e) => rows.push(info(e)),
                    Ok(directory) => {
                        for c in directory.items {
                            let is_work = c.kind == ConnectionKind::Work;
                            let active = if is_work {directory.work==c.name} else {c.id()==*selected};
                            let title = if c.kind == ConnectionKind::Endpoint {
                                format!("{} · {} · {}", c.name, c.label(), c.model)
                            } else { format!("{} · {}", c.name, c.label()) };
                            let mut actions = vec![(if is_work { "Use for Work" } else { "Use for Ask" },Hit::UseConnection(c.token()),active)];
                            if !c.legacy { actions.push(("Edit", Hit::EditConnection(c.token()), false)); }
                            rows.push((title, strip(actions)));
                        }
                    }
                }
                rows.push((String::new(),strip(vec![("Automatic Ask", Hit::AutoAsk, selected.is_empty())])));
                let id = self.default_assistant() as usize;
                let model = &self.behavior.assistants.providers[id].model;
                if id == 1 || (id == 0 && !model.to_lowercase().contains("haiku")) {
                    rows.push((format!("{} · TERMINAL EFFORT", assistants::NAMES[id].to_uppercase()), Control::Intelligence));
                }
                rows.push((
                    "BUILT-IN TERMINAL TOOLS".into(),
                    buttons(vec![(
                        if self.assistants.pending.is_some() {
                            "Checking…"
                        } else {
                            "Check connections"
                        },
                        Hit::Check,
                    )]),
                ));
                rows.push(info(if self.assistants.pending.is_some(){"Checking installed tools and sign-in…".into()}else{self.assistants.checked_at.map(|at|format!("Checked {} seconds ago. These checks send no prompt.",crate::clock::since(at).as_secs())).unwrap_or("Check connections runs installed tools to verify sign-in and list models. A tool may ask for Keychain access.".into())}));
                for i in 0..3 {
                    let e = &self.assistants.entries[i];
                    let config = &self.behavior.assistants.providers[i];
                    let found = assistants::resolve(assistants::BINS[i], &config.executable);
                    let status = if e.checked {
                        e.status.clone()
                    } else if found.is_some() {
                        "CLI found · connection not checked".into()
                    } else {
                        "CLI not found · install or choose its location".into()
                    };
                    rows.push((assistants::NAMES[i].to_uppercase(), Control::Caption));
                    rows.push(info(format!(
                        "{}{}",
                        status,
                        if e.version.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", e.version)
                        }
                    )));
                    rows.push((
                        format!(
                            "Model · {}",
                            if config.model.is_empty() {
                                match i {
                                    0 => "auto · terminal effort",
                                    1 => "provider default",
                                    _ => "choose a model",
                                }
                            } else {
                                &config.model
                            }
                        ),
                        buttons(if i == 2 {
                            vec![
                                ("Choose model", Hit::Edit(Field::Model(2))),
                                ("Browse models", Hit::Setup(2, 3)),
                            ]
                        } else {
                            vec![("Choose model", Hit::Edit(Field::Model(i as u8)))]
                        }),
                    ));
                    rows.push((
                        String::new(),
                        strip(vec![
                            ("Start session", Hit::Draft(i as u8), false),
                            (
                                "Use for Ask",
                                Hit::Default(i as u8),
                                self.behavior.ask_backend == assistants::BINS[i],
                            ),
                            (
                                "Use for terminal",
                                Hit::TerminalDefault(i as u8),
                                self.default_assistant() as usize == i,
                            ),
                            (
                                if i == 2 { "Start service" } else { "Sign in" },
                                Hit::Setup(i as u8, 1),
                                false,
                            ),
                            ("Install guide", Hit::Setup(i as u8, 0), false),
                        ]),
                    ));
                }
            }
            1 => {
                let agent = crate::connections::work();
                rows.push(info(match agent {
                    Some(c) => format!("{} is ready for Work. Start a task in Ask and review the result in Hatch.", c.name),
                    None => "To run a task in a copy, add a Work command or ACP agent under Connections and choose Use for Work.".into()
                }));
                rows.push((String::new(), buttons(vec![("Connections", Hit::AssistantTab(0)), ("Open Hatch", Hit::Work)])));
                rows.push((
                    "NEW TERMINAL SESSION".into(),
                    buttons(vec![
                        ("New task", Hit::Template(0)),
                        ("Plan a change", Hit::Template(1)),
                        ("Review changes", Hit::Template(2)),
                    ]),
                ));
                rows.push(info(format!("Starting folder: {}. Each launch shows the assistant, command and destination first. Sessions remain real terminals: type, interrupt, resume, or move them to Hatch.",self.assistant_folder())));
                rows.push(("ONGOING SESSIONS".into(), Control::Caption));
                for tab in self.tabs.iter().filter(|t| t.peek.is_none()) {
                    for (right, pane) in std::iter::once((false, &tab.left)).chain(tab.right.as_ref().map(|p| (true, p))) {
                        let Pane::Term(t) = pane else {continue};
                        let side = if tab.right.is_none() { "" } else if right { " · right" } else { " · left" };
                        let title = if t.title.is_empty() { tab.title() } else { t.title.clone() };
                        let label = if tab.hatch { "Open in Hatch" } else { "Resume terminal" };
                        rows.push((format!("{title}{side}"), buttons(vec![(label, terminal_hit(&t.pane_uid))])));
                    }
                }
            }
            2 => {
                rows.push((
                    "ASK PANEL · CONTEXT".into(),
                    Control::Choice(
                        crate::askctx::Ctx::ALL
                            .iter()
                            .filter(|&&c| !matches!(c, crate::askctx::Ctx::Page | crate::askctx::Ctx::Tabs))
                            .map(|&c| {
                                (
                                    c.key().to_uppercase(),
                                    super::Hit::AskCtx(c),
                                    self.behavior.ask_ctx.iter().any(|k| k == c.key()),
                                )
                            })
                            .collect(),
                    ),
                ));
                rows.push(info("These are the defaults for Ask. To share page text or the list of tab titles and URLs, opt in on that question. Terminal sessions use their own project context."));
                rows.push((
                    "BROWSER TOOL PERMISSIONS".into(),
                    Control::Choice(vec![
                        (
                            "Ask first".into(),
                            super::Hit::Hands(HandsMode::Ask),
                            self.behavior.hands == HandsMode::Ask,
                        ),
                        (
                            "Allow".into(),
                            super::Hit::Hands(HandsMode::Always),
                            self.behavior.hands == HandsMode::Always,
                        ),
                        (
                            "Off".into(),
                            super::Hit::Hands(HandsMode::Never),
                            self.behavior.hands == HandsMode::Never,
                        ),
                    ]),
                ));
                rows.push(info("These permissions govern nus browser actions. They do not override Claude or Codex's own file and shell approval settings."));
                rows.push((
                    "SUBMISSIONS".into(),
                    Control::Choice(vec![(
                        "Confirm submit".into(),
                        super::Hit::HandsSubmit(!self.behavior.hands_confirm_submit),
                        self.behavior.hands_confirm_submit,
                    )]),
                ));
                rows.push((
                    "MEMORY".into(),
                    buttons(vec![("Read and edit memory", Hit::Memory)]),
                ));
                let mem = crate::askctx::read_memory();
                rows.push(info(if mem.trim().is_empty(){"No nus memory saved. Memory is attached only when its context chip is enabled.".into()}else{format!("{} saved lines. Edit individual entries in the editor; changes apply to the next question.",mem.lines().filter(|l|!l.trim().is_empty()).count())}));
            }
            _ => {
                rows.push(info("Use full executable paths for nonstandard installations. A selected assistant never silently falls back to another provider."));
                for i in 0..3 {
                    let config = &self.behavior.assistants.providers[i];
                    let path = assistants::resolve(assistants::BINS[i], &config.executable)
                        .map(|p| p.display().to_string())
                        .unwrap_or("Not found".into());
                    rows.push((assistants::NAMES[i].to_uppercase(), Control::Info(path)));
                    rows.push((
                        String::new(),
                        buttons(vec![
                            ("Executable", Hit::Edit(Field::Executable(i as u8))),
                            ("Diagnose in terminal", Hit::Setup(i as u8, 2)),
                        ]),
                    ));
                }
                rows.push(("NUS TOOLS".into(),Control::Info("Connect the nus MCP server using your assistant's MCP settings. It exposes the adjacent browser's page, console and network tools. Shell sessions keep the provider's normal approval workflow.".into())));
                for i in 0..2 {
                    rows.push((
                        format!(
                            "{} · {}",
                            assistants::NAMES[i],
                            if self.assistants.entries[i].tools {
                                "nus tools registered"
                            } else {
                                "nus tools not verified"
                            }
                        ),
                        buttons(vec![("Review tool connection", Hit::Tools(i as u8))]),
                    ));
                }
                rows.push(("STATUS IN THE SIDEBAR".into(),Control::Info("Hooks let Claude and Codex tell nus what they are doing — working, waiting on a permission, done — so the tab says so and you can answer from the sidebar. nus adds its hooks beside your own and takes only those out again; outside nus they do nothing.".into())));
                for i in 0..2u8 {
                    let on = assistants::hooks_connected(i);
                    rows.push((
                        format!("{} · {}", assistants::NAMES[i as usize], if on { "connected" } else { "not connected" }),
                        buttons(vec![if on { ("Disconnect", Hit::Hooks(i, false)) } else { ("Connect", Hit::Hooks(i, true)) }]),
                    ));
                }
                rows.push(("SAVED INSTRUCTIONS".into(),Control::Info("Claude and Codex load their own workspace instruction files. nus skills can add reusable prompts and context to the Ask panel.".into())));
                for s in self.rules.skills() {
                    rows.push(info(format!("{} · {}", s.name, s.prompt)));
                }
                rows.push((
                    String::new(),
                    Control::Buttons(vec![(
                        "Edit nus skills".into(),
                        icons::CODE,
                        super::Hit::OpenRules,
                    )]),
                ));
            }
        }
        rows
    }
    pub(super) fn fonts_settings(&self) -> Vec<(String, Control)> {
        let b = &self.behavior;
        let c = &b.typography;
        let mut rows = vec![
            (
                "FONT PAIRINGS".into(),
                buttons(PAIRINGS.iter().enumerate().map(|(i, &(name, _, _))| {
                    (name, Hit::Pairing(i as u8))
                }).collect()),
            ),
            info("Choosing a pairing replaces your fonts and resets sizes, weights and spacing. To change just one font, choose it below."),
        ];
        for role in 0..3u8 {
            let name = ["INTERFACE", "TERMINAL", "EDITOR"][role as usize];
            let (family, weight) = self.role_font(role);
            rows.push((name.into(), Control::Caption));
            rows.push((
                format!("{name} FONT"),
                Control::Strip(
                    (if role == 0 {
                        Family::ALL.to_vec()
                    } else {
                        Family::MONO.to_vec()
                    })
                    .into_iter()
                    .map(|f| {
                        (
                            f.name().into(),
                            match role {
                                0 => super::Hit::UiFont(f),
                                1 => super::Hit::TermFont(f),
                                _ => hit(Hit::EditorFont(f)),
                            },
                            family == f && c.system[role as usize].is_empty(),
                        )
                    })
                    .collect(),
                ),
            ));
            rows.push((
                format!(
                    "{name} · {}",
                    if c.system[role as usize].is_empty() {
                        "bundled font"
                    } else {
                        &c.system[role as usize]
                    }
                ),
                buttons(vec![(
                    "Choose installed font…",
                    Hit::Edit(Field::Font(role)),
                )]),
            ));
            rows.push((
                format!("{name} WEIGHT"),
                Control::Strip(
                    Weight::ALL
                        .into_iter()
                        .map(|w| {
                            (
                                w.name().into(),
                                match role {
                                    0 => super::Hit::UiWeight(w),
                                    1 => super::Hit::TermWeight(w),
                                    _ => hit(Hit::EditorWeight(w)),
                                },
                                w == weight,
                            )
                        })
                        .collect(),
                ),
            ));
            rows.push((
                if role == 0 {
                    format!("{name} SIZE · {}%", (c.ui_scale * 100.0).round())
                } else {
                    format!(
                        "{name} SIZE · {} PT",
                        if role == 1 {
                            c.terminal_size
                        } else {
                            c.editor_size
                        }
                    )
                },
                buttons(vec![
                    ("−", Hit::TypeSize(role, -1)),
                    ("+", Hit::TypeSize(role, 1)),
                ]),
            ));
            if role > 0 {
                rows.push((
                    format!(
                        "{name} LINE SPACING · {:.2}×",
                        if role == 1 {
                            c.terminal_line
                        } else {
                            c.editor_line
                        }
                    ),
                    buttons(vec![
                        ("−", Hit::TypeLine(role, -1)),
                        ("+", Hit::TypeLine(role, 1)),
                    ]),
                ));
            }
            if role == 1 {
                rows.push((
                    format!("TERMINAL COLUMN SPACING · {:.2} PX", c.terminal_spacing),
                    buttons(vec![("−", Hit::Tracking(-1)), ("+", Hit::Tracking(1))]),
                ));
            }
        }
        // Notes: Blueprint's face unless you choose another; code keeps the
        // editor's.
        rows.push(("NOTES".into(), Control::Caption));
        rows.push((
            "NOTES FONT".into(),
            Control::Strip(Family::ALL.into_iter().map(|f| (f.name().into(), hit(Hit::NotesFont(f)), c.notes_family == f)).collect()),
        ));
        rows.push((
            "NOTES WEIGHT".into(),
            Control::Strip(Weight::ALL.into_iter().map(|w| (w.name().into(), hit(Hit::NotesWeight(w)), w == c.notes_weight)).collect()),
        ));
        rows.push((format!("NOTES SIZE · {} PT", c.notes_size), buttons(vec![("−", Hit::TypeSize(3, -1)), ("+", Hit::TypeSize(3, 1))])));
        rows.push((format!("NOTES LINE SPACING · {:.2}×", c.notes_line), buttons(vec![("−", Hit::TypeLine(3, -1)), ("+", Hit::TypeLine(3, 1))])));
        rows.push((format!("NOTES COLUMN SPACING · {:.2} PX", c.notes_spacing), buttons(vec![("−", Hit::NotesTracking(-1)), ("+", Hit::NotesTracking(1))])));
        rows.push((
            if c.notes_measure == 0 { "NOTES LINE LENGTH · THE PANE'S WIDTH".into() } else { format!("NOTES LINE LENGTH · {} CHARACTERS", c.notes_measure) },
            buttons(vec![("−", Hit::NotesMeasure(-1)), ("+", Hit::NotesMeasure(1))]),
        ));
        rows.push(info("The installed font picker also includes fonts in profile/fonts. Missing characters use system fallback fonts. The nus wordmark uses Newsreader Italic."));
        rows.push(("FONT SAMPLES".into(), Control::FontProof));
        rows.push((
            String::new(),
            buttons(vec![("Reset typography", Hit::ResetType)]),
        ));
        rows
    }
    pub(super) fn draw_type_proof(&mut self, scene: &mut Scene, r: Rect) {
        scene.rect(r, self.theme.paper);
        scene.outline(r, self.px(1.0), self.theme.dim);
        let x = r.x + self.px(16.0);
        let width = r.w - self.px(32.0);
        let mut y = r.y + self.px(26.0);
        let examples = [
            (
                self.f.ui,
                self.ui().px,
                "Interface · nus / Workspace / Settings",
                self.theme.ink,
            ),
            (
                self.f.term,
                self.terminal_px(),
                "$ cargo test   24 passed   0 failed",
                self.surface.signal,
            ),
            (
                self.f.editor,
                self.behavior.typography.editor_size * self.scale * 96.0 / 72.0,
                "fn main() { println!(\"hello, nus\"); }",
                self.theme.ink,
            ),
            (
                self.f.notes,
                self.behavior.typography.notes_size * self.scale * 96.0 / 72.0,
                "Notes · Keep a thought. Bring the source with it.",
                self.theme.ink,
            ),
        ];
        for (font, px, text, color) in examples {
            let st = Style {
                font,
                px,
                color,
                tracking: 0.0,
            };
            let text = self.fit(st, text, width);
            self.fonts.draw(scene, st, x, y, &text);
            // Four roles and the glyph line, inside the proof's 206 px.
            y += self.px(38.0);
        }
        let st = Style {
            font: self.f.term,
            px: self.terminal_px(),
            color: self.theme.dim,
            tracking: 0.0,
        };
        let text = self.fit(st, "0O  1lI  {} [] ()  => !=  ~/nus  → ✓", width);
        self.fonts.draw(scene, st, x, y, &text);
    }
}
