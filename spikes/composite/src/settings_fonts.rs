//! Look → Fonts. Search indexes every role. The visible workspace and its
//! picker are just views onto the same settings and adjustment ranges.
use super::*;
use crate::assistants::Field;
use crate::fonts::{Family, Typography, Weight};
use workspace::Hit as W;
use FontAction as A;

#[path = "settings_font_view.rs"]
mod view;

const ROLES: [&str; 5] = ["Interface", "Terminal", "Editor", "Notes", "Web"];
const WEB: [&str; 4] = ["Standard", "Serif", "Sans-serif", "Monospace"];
const GLYPHS: &str =
    "0O oQ  1lI |!  2Z 5S 8B\n{[()]} != == => -> / *\nfi fl ff  æ ø À É ß\n0123456789 — …";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontAction {
    Role(u8),
    Picker(u8, u8),
    Back,
    Pairings,
    Undo,
    Reset(u8),
    Candidate(Family),
    Suggested(usize),
    Default,
    Installed,
    Apply,
    Compare,
    Example,
    Glyphs,
    Custom,
    WebStep(bool, i8),
}

#[derive(Clone, Debug, PartialEq)]
enum Face {
    Bundled(Family),
    Installed(String),
    Browser,
}
impl Face {
    fn name(&self) -> &str {
        match self {
            Self::Bundled(f) => f.name(),
            Self::Installed(s) => s,
            Self::Browser => "Browser default",
        }
    }
}
struct Picker {
    slot: u8,
    candidate: Face,
    compare: bool,
    sample: A,
    available: Vec<String>,
    suggested: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Snapshot {
    ui: (Family, Weight),
    term: (Family, Weight),
    config: Typography,
}
impl Snapshot {
    fn capture(b: &Behavior) -> Self {
        Self {
            ui: (b.ui_font, b.ui_weight),
            term: (b.term_font, b.term_weight),
            config: b.typography.clone(),
        }
    }
    fn restore(self, b: &mut Behavior) {
        (b.ui_font, b.ui_weight) = self.ui;
        (b.term_font, b.term_weight) = self.term;
        b.typography = self.config;
    }
}

pub(super) struct FontStudio {
    role: u8,
    picker: Option<Picker>,
    pairs: bool,
    undo: Vec<Snapshot>,
    pub(super) recorded_drag: bool,
    samples: [String; 5],
    highlight: Option<Hit>,
    previews: [font_proof::ProofFade; 5],
    selection: [Option<Anim>; 5],
    candidate_preview: font_proof::ProofFade,
}
impl Default for FontStudio {
    fn default() -> Self {
        Self {
            role: 1,
            picker: None,
            pairs: false,
            undo: Vec::new(),
            recorded_drag: false,
            samples: Default::default(),
            highlight: None,
            previews: Default::default(),
            selection: Default::default(),
            candidate_preview: Default::default(),
        }
    }
}

// Each control uses the same discrete steps for drag, keyboard, steppers and AccessKit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Size(u8),
    Lines(u8),
    Gap,
    Tracking,
    Measure,
    Web(bool),
}
impl Metric {
    fn for_role(role: u8) -> &'static [Metric] {
        use Metric::*;
        match role {
            0 => &[Size(0)],
            1 => &[Size(1), Lines(1), Gap],
            2 => &[Size(2), Lines(2)],
            3 => &[Size(3), Lines(3), Tracking, Measure],
            _ => &[Web(false), Web(true)],
        }
    }
    fn role(self) -> u8 {
        match self {
            Self::Size(r) | Self::Lines(r) => r,
            Self::Gap => 1,
            Self::Tracking | Self::Measure => 3,
            Self::Web(_) => 4,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Size(0) => "Scale",
            Self::Size(_) => "Size",
            Self::Lines(_) => "Line height",
            Self::Gap => "Column gap",
            Self::Tracking => "Letter spacing",
            Self::Measure => "Line width",
            Self::Web(false) => "Text size",
            Self::Web(true) => "Code size",
        }
    }
    fn count(self) -> i32 {
        match self {
            Self::Size(0) => 7,
            Self::Size(3) => 19,
            Self::Size(_) => 15,
            Self::Lines(3) => 20,
            Self::Lines(_) | Self::Measure => 16,
            Self::Gap | Self::Tracking => 12,
            Self::Web(_) => 23,
        }
    }
    pub(crate) fn step(self) -> f32 {
        1.0 / self.count() as f32
    }
    fn raw(self, c: &Typography) -> f32 {
        match self {
            Self::Size(0) => c.ui_scale * 100.0,
            Self::Size(1) => c.terminal_size,
            Self::Size(2) => c.editor_size,
            Self::Size(_) => c.notes_size,
            Self::Lines(1) => c.terminal_line,
            Self::Lines(2) => c.editor_line,
            Self::Lines(_) => c.notes_line,
            Self::Gap => c.terminal_spacing,
            Self::Tracking => c.notes_spacing,
            Self::Measure => c.notes_measure as f32,
            Self::Web(code) => {
                if code {
                    c.web.fixed_size as f32
                } else {
                    c.web.size as f32
                }
            }
        }
    }
    pub(super) fn value(self, b: &Behavior) -> f32 {
        let v = self.raw(&b.typography);
        let tick = match self {
            Self::Size(0) => (v - 85.0) / 5.0,
            Self::Size(_) | Self::Web(_) => v - 9.0,
            Self::Lines(_) => (v - 1.0) * 20.0,
            Self::Gap | Self::Tracking => v * 4.0,
            Self::Measure => ((v - 32.0) / 8.0).max(0.0),
        };
        (tick * self.step()).clamp(0.0, 1.0)
    }
    fn apply(self, c: &mut Typography, v: f32) {
        let tick = (v.clamp(0.0, 1.0) * self.count() as f32).round();
        match self {
            Self::Size(0) => c.ui_scale = (85.0 + 5.0 * tick) / 100.0,
            Self::Size(1) => c.terminal_size = 9.0 + tick,
            Self::Size(2) => c.editor_size = 9.0 + tick,
            Self::Size(_) => c.notes_size = 9.0 + tick,
            Self::Lines(1) => c.terminal_line = 1.0 + tick / 20.0,
            Self::Lines(2) => c.editor_line = 1.0 + tick / 20.0,
            Self::Lines(_) => c.notes_line = 1.0 + tick / 20.0,
            Self::Gap => c.terminal_spacing = tick / 4.0,
            Self::Tracking => c.notes_spacing = tick / 4.0,
            Self::Measure => c.notes_measure = if tick == 0.0 { 0 } else { 32 + 8 * tick as u16 },
            Self::Web(false) => c.web.size = 9 + tick as u8,
            Self::Web(true) => c.web.fixed_size = 9 + tick as u8,
        }
    }
    fn text(self, c: &Typography) -> String {
        let v = self.raw(c);
        match self {
            Self::Size(0) => format!("{v:.0}%"),
            Self::Size(_) => format!("{v} pt"),
            Self::Lines(_) => format!("{v:.2}×"),
            Self::Gap | Self::Tracking | Self::Web(_) => format!("{v} px"),
            Self::Measure if v == 0.0 => "Pane".into(),
            Self::Measure => format!("{v} ch"),
        }
    }
    pub(super) fn description(self, b: &Behavior) -> String {
        format!(
            "{} {} · {}",
            ROLES[self.role() as usize],
            self.label(),
            self.text(&b.typography)
        )
    }
    fn hit(self, d: i8) -> Hit {
        Hit::Workspace(match self {
            Self::Size(r) => W::TypeSize(r, d),
            Self::Lines(r) => W::TypeLine(r, d),
            Self::Gap => W::Tracking(d),
            Self::Tracking => W::NotesTracking(d),
            Self::Measure => W::NotesMeasure(d),
            Self::Web(code) => return Hit::Font(A::WebStep(code, d)),
        })
    }
}

fn families(role: u8) -> &'static [Family] {
    if matches!(role, 1 | 2) {
        &Family::MONO
    } else {
        &Family::ALL
    }
}
fn face_hit(role: u8, f: Family) -> Hit {
    match role {
        0 => Hit::UiFont(f),
        1 => Hit::TermFont(f),
        2 => Hit::Workspace(W::EditorFont(f)),
        _ => Hit::Workspace(W::NotesFont(f)),
    }
}
fn weight_hit(role: u8, w: Weight) -> Hit {
    match role {
        0 => Hit::UiWeight(w),
        1 => Hit::TermWeight(w),
        2 => Hit::Workspace(W::EditorWeight(w)),
        _ => Hit::Workspace(W::NotesWeight(w)),
    }
}
pub(super) fn is_font_action(h: Hit) -> bool {
    matches!(h,Hit::Font(a) if !matches!(a,A::Role(_)|A::Candidate(_)|A::Suggested(_)|A::Default|A::Example|A::Glyphs|A::Custom|A::Compare))
}
impl App {
    fn current_face(&self, r: u8, slot: u8) -> Face {
        let t = &self.behavior.typography;
        if r == 4 {
            let family = &t.web.families[slot as usize];
            return if family.is_empty() {
                Face::Browser
            } else {
                Face::Installed(family.clone())
            };
        }
        match t.system.get(r as usize).filter(|n| !n.is_empty()) {
            Some(name) => Face::Installed(name.clone()),
            None => Face::Bundled(self.role_font(r).0),
        }
    }
    fn preview_face(&mut self, role: u8, slot: u8, face: &Face) -> nus_render::FontId {
        if role == 4 {
            return self.web_preview_face(
                slot,
                match face {
                    Face::Installed(s) => s,
                    _ => "",
                },
            );
        }
        let (f, w) = self.role_font(role);
        match face {
            Face::Installed(s) => self.font_face(f, w, s),
            Face::Bundled(b) => self.font_face(*b, w, ""),
            _ => self.f.ui,
        }
    }
    pub(super) fn web_preview_face(&mut self, slot: u8, family: &str) -> nus_render::FontId {
        // Use corresponding platform faces when a site delegates to Chromium.
        let base = if cfg!(target_os = "linux") {
            [
                "Liberation Serif",
                "Liberation Serif",
                "Liberation Sans",
                "Liberation Mono",
            ]
        } else {
            crate::web_fonts::BASE
        };
        let name = if family.is_empty() {
            base[slot as usize]
        } else {
            family
        };
        self.font_face(
            if slot == 3 {
                Family::Plex
            } else {
                Family::Areal
            },
            Weight::Regular,
            name,
        )
    }
    fn matches_pair(&self, i: u8) -> bool {
        let (ui, code) = workspace::pairing(i);
        [ui, code, code]
            .into_iter()
            .enumerate()
            .all(|(r, f)| self.current_face(r as u8, 0) == Face::Bundled(f))
    }
    pub(super) fn fonts_settings(&self) -> Vec<(String, Control)> {
        // Stable rows for search and selected states, independent of the open panel.
        let mut rows = vec![(
            "FONT PAIRINGS".into(),
            Control::Strip(
                workspace::PAIRINGS
                    .iter()
                    .enumerate()
                    .map(|(i, &(name, _, _))| {
                        (
                            name.into(),
                            Hit::Workspace(W::Pairing(i as u8)),
                            self.matches_pair(i as u8),
                        )
                    })
                    .collect(),
            ),
        )];
        for r in 0..=4 {
            let name = ROLES[r as usize].to_uppercase();
            if r == 4 {
                for (i, field) in WEB.iter().enumerate() {
                    rows.push((
                        format!("WEB {field} FONT").to_uppercase(),
                        Control::Strip(vec![(
                            format!("Browser {}", self.current_face(r, i as u8).name()),
                            Hit::Font(A::Picker(4, i as u8)),
                            false,
                        )]),
                    ));
                }
            } else {
                let selected = self.current_face(r, 0);
                let mut opts = vec![(
                    format!("Compare {}", selected.name()),
                    Hit::Font(A::Picker(r, 0)),
                    false,
                )];
                opts.extend(families(r).iter().map(|&f| {
                    (
                        f.name().into(),
                        face_hit(r, f),
                        selected == Face::Bundled(f),
                    )
                }));
                if r != 3 {
                    opts[0].0.push_str(" installed fonts")
                }
                rows.push((format!("{name} FONT"), Control::Strip(opts)));
                rows.push((
                    format!("{name} WEIGHT"),
                    Control::Strip(
                        Weight::ALL
                            .into_iter()
                            .map(|w| (w.name().into(), weight_hit(r, w), w == self.role_font(r).1))
                            .collect(),
                    ),
                ));
            }
            for &m in Metric::for_role(r) {
                let title = match m {
                    Metric::Size(0) => "Size",
                    Metric::Gap => "Column spacing",
                    Metric::Lines(_) => "Line spacing",
                    Metric::Measure => "Line length",
                    _ => m.label(),
                };
                rows.push((
                    format!("{name} {}", title.to_uppercase()),
                    Control::Slider(
                        Slider::Font(m),
                        m.value(&self.behavior),
                        m.description(&self.behavior),
                    ),
                ));
            }
        }
        rows
    }
    pub(super) fn font_states(&self) -> Vec<(Hit, bool)> {
        let f = &self.studio.fonts;
        let mut v: Vec<_> = (0..=4)
            .map(|r| (Hit::Font(A::Role(r)), r == f.role))
            .collect();
        if let Some(p) = &f.picker {
            v.push((Hit::Font(A::Compare), p.compare));
            for a in [A::Example, A::Glyphs, A::Custom] {
                v.push((Hit::Font(a), p.sample == a))
            }
            for &family in families(f.role) {
                v.push((
                    Hit::Font(A::Candidate(family)),
                    p.candidate == Face::Bundled(family),
                ))
            }
            v.push((Hit::Font(A::Default), p.candidate == Face::Browser));
            for (i, name) in p.suggested.iter().enumerate() {
                v.push((Hit::Font(A::Suggested(i)), p.candidate.name() == name))
            }
        }
        v
    }
    pub(super) fn font_action_label(&self, a: A) -> String {
        let f = &self.studio.fonts;
        let name = ROLES[f.role as usize];
        match a {
            A::Role(r) => format!("Edit {} font", ROLES[r as usize]),
            A::Picker(r, i) => format!(
                "Choose {} font, {}",
                if r == 4 {
                    WEB[i as usize]
                } else {
                    ROLES[r as usize]
                },
                self.current_face(r, i).name()
            ),
            A::Candidate(b) => format!("Preview {}", b.name()),
            A::Suggested(i) => f
                .picker
                .as_ref()
                .and_then(|p| p.suggested.get(i))
                .cloned()
                .unwrap_or_default(),
            A::Default => "Browser default".into(),
            A::Installed => "Search installed fonts".into(),
            A::Compare => "Compare with current font".into(),
            A::Apply => format!(
                "Use {} for {name}",
                f.picker.as_ref().map_or("font", |p| p.candidate.name())
            ),
            A::Back => "Back to fonts workspace".into(),
            A::Pairings => "Font pairings".into(),
            A::Undo => "Undo font change".into(),
            A::Reset(r) => format!("Reset {} fonts", ROLES[r as usize]),
            A::Example => "Example".into(),
            A::Glyphs => "Glyphs".into(),
            A::Custom => "Edit sample text".into(),
            A::WebStep(code, d) => format!(
                "{} web {}",
                if d < 0 { "Decrease" } else { "Increase" },
                Metric::Web(code).label()
            ),
        }
    }

    pub(super) fn font_before(&self, h: Hit) -> Option<Snapshot> {
        matches!(
            h,
            Hit::Workspace(
                W::Pairing(_)
                    | W::ResetType
                    | W::EditorWeight(_)
                    | W::NotesWeight(_)
                    | W::NotesFont(_)
                    | W::EditorFont(_)
            ) | Hit::UiFont(_)
                | Hit::UiWeight(_)
                | Hit::TermFont(_)
                | Hit::TermWeight(_)
                | Hit::Font(A::Reset(_) | A::Apply)
        )
        .then(|| Snapshot::capture(&self.behavior))
    }
    pub(super) fn remember_fonts(&mut self, before: Snapshot) {
        if before == Snapshot::capture(&self.behavior) {
            return;
        }
        let history = &mut self.studio.fonts.undo;
        if history.len() >= 32 {
            history.remove(0);
        }
        history.push(before);
    }
    pub(super) fn set_font_metric(&mut self, m: Metric, v: f32) {
        let before = Snapshot::capture(&self.behavior);
        m.apply(&mut self.behavior.typography, v);
        if before.config == self.behavior.typography {
            return;
        }
        let drag = matches!(self.settings_drag, Some(Hit::Slider(Slider::Font(_), ..)));
        if !drag || !self.studio.fonts.recorded_drag {
            self.remember_fonts(before);
        }
        self.studio.fonts.recorded_drag = drag;
        match m {
            Metric::Web(_) => self.apply_web_fonts(),
            _ => self.apply_fonts(),
        }
        self.dirty = true;
    }
    pub(super) fn adjust_font(&mut self, m: Metric, d: i8) {
        self.set_font_metric(m, m.value(&self.behavior) + m.step() * d as f32);
    }
    pub(crate) fn incoming_fonts_differ(&self, next: &Behavior) -> bool {
        Snapshot::capture(&self.behavior) != Snapshot::capture(next)
    }
    /// An undo from a previous theme or a stale window must never replace
    /// the typography just loaded from outside this inspector.
    pub(crate) fn discard_font_history(&mut self) {
        self.studio.fonts.undo.clear();
        self.studio.fonts.previews = Default::default();
        self.studio.fonts.selection = Default::default();
        self.leave_font_picker();
    }
    pub(crate) fn leave_font_picker(&mut self) {
        self.studio.fonts.picker = None;
        self.studio.fonts.pairs = false;
        self.studio.fonts.highlight = None;
    }
    pub(crate) fn dismiss_font_picker(&mut self) -> bool {
        if self.look_tab != LOOK_FONTS
            || (self.studio.fonts.picker.is_none() && !self.studio.fonts.pairs)
        {
            return false;
        }
        self.leave_font_picker();
        self.font_top();
        self.dirty = true;
        true
    }
    fn font_top(&mut self) {
        self.glide_stop(crate::scrolling::Glider::Settings(0));
        self.settings_focus = None;
        if let Some(p) = self.settings_pane_mut() {
            p.scroll = 0.0;
        }
    }
    fn start_picker(&mut self, r: u8, slot: u8) {
        let mut available = Vec::new();
        let mut suggested = Vec::new();
        if r != 3 {
            let fixed = matches!(r, 1 | 2) || r == 4 && slot == 3;
            let options = if r == 4 {
                self.fonts.installed_families()
            } else {
                self.load_own_fonts();
                self.fonts.system_families()
            };
            available = options
                .into_iter()
                .filter(|(name, mono)| (!fixed || *mono) && !name.starts_with(['.', '@']))
                .map(|(name, _)| name)
                .collect();
            if r == 4 {
                let shortlist: &[&str] = match slot {
                    3 => &[
                        "Menlo",
                        "Monaco",
                        "Courier New",
                        "SF Mono",
                        "Consolas",
                        "Cascadia Mono",
                        "DejaVu Sans Mono",
                        "Liberation Mono",
                    ],
                    2 => &[
                        "Helvetica Neue",
                        "Arial",
                        "Avenir",
                        "Verdana",
                        "Trebuchet MS",
                        "Segoe UI",
                        "DejaVu Sans",
                        "Liberation Sans",
                    ],
                    _ => &[
                        "Georgia",
                        "Palatino",
                        "Times New Roman",
                        "Baskerville",
                        "Iowan Old Style",
                        "Cambria",
                        "DejaVu Serif",
                        "Liberation Serif",
                    ],
                };
                suggested = shortlist
                    .iter()
                    .filter(|name| available.iter().any(|a| a == **name))
                    .take(5)
                    .map(|name| name.to_string())
                    .collect();
            }
        }
        let candidate = self.current_face(r, slot);
        self.studio.fonts.role = r;
        self.studio.fonts.pairs = false;
        self.studio.fonts.candidate_preview = Default::default();
        self.studio.fonts.picker = Some(Picker {
            slot,
            candidate,
            compare: false,
            sample: A::Example,
            available,
            suggested,
        });
    }
    pub(crate) fn font_search_rows(&self, role: u8, input: &str) -> Vec<crate::app::PaletteRow> {
        use crate::app::{Action, PaletteRow};
        let Some(p) = self
            .studio
            .fonts
            .picker
            .as_ref()
            .filter(|_| role == self.studio.fonts.role)
        else {
            return Vec::new();
        };
        let needle = input.trim().to_lowercase();
        let mut choices: Vec<_> = p
            .available
            .iter()
            .filter(|name| name.to_lowercase().contains(&needle))
            .collect();
        choices.sort_by_key(|s| {
            let s = s.to_lowercase();
            (s != needle, !s.starts_with(&needle))
        });
        if choices.is_empty() {
            return vec![PaletteRow {
                num: "?".into(),
                text: "No matching font. Try a different family.".into(),
                action: Action::Noop,
            }];
        }
        choices
            .into_iter()
            .take(10)
            .map(|name| PaletteRow {
                num: "Aa".into(),
                text: format!("Preview {name}"),
                action: Action::Preference(Field::Font(role), name.clone()),
            })
            .collect()
    }
    pub(crate) fn stage_installed(&mut self, r: u8, value: &str) {
        if self.studio.fonts.role == r {
            if let Some(p) = &mut self.studio.fonts.picker {
                if p.available.iter().any(|s| s == value) {
                    p.candidate = Face::Installed(value.to_string());
                }
            }
        }
        self.font_top();
        self.dirty = true;
    }
    pub(crate) fn font_sample_text(&self) -> String {
        self.studio.fonts.samples[self.studio.fonts.role as usize].clone()
    }
    pub(crate) fn edit_font_sample(&mut self, s: &str) {
        let f = &mut self.studio.fonts;
        if let Some(p) = &mut f.picker {
            f.samples[f.role as usize] = s.chars().take(500).collect();
            p.sample = if s.is_empty() { A::Example } else { A::Custom };
        }
        self.font_top();
        self.dirty = true;
    }
    fn apply_candidate(&mut self) {
        let Some(p) = self.studio.fonts.picker.take() else {
            return;
        };
        let r = self.studio.fonts.role;
        if self.current_face(r, p.slot) == p.candidate {
            return;
        }
        if r == 4 {
            self.behavior.typography.web.families[p.slot as usize] = match p.candidate {
                Face::Installed(s) => s,
                _ => String::new(),
            };
            self.apply_web_fonts();
        } else {
            match p.candidate {
                Face::Bundled(f) => {
                    let b = &mut self.behavior;
                    if let Some(system) = b.typography.system.get_mut(r as usize) {
                        system.clear()
                    }
                    match r {
                        0 => b.ui_font = f,
                        1 => b.term_font = f,
                        2 => b.typography.editor_family = f,
                        _ => b.typography.notes_family = f,
                    }
                    self.apply_fonts();
                }
                Face::Installed(name) => {
                    self.set_system_font(r, &name);
                }
                Face::Browser => {}
            }
        }
    }
    fn reset_role(&mut self, r: u8) {
        reset_typography(&mut self.behavior, r);
        if r == 4 {
            self.apply_web_fonts();
        } else {
            self.apply_fonts();
        }
    }
}

fn reset_typography(b: &mut Behavior, r: u8) {
    let t = &mut b.typography;
    let default = Typography::default();
    if let Some(sys) = t.system.get_mut(r as usize) {
        sys.clear()
    }
    match r {
        0 => {
            b.ui_font = Family::Plex;
            b.ui_weight = Weight::Regular;
            t.ui_scale = default.ui_scale;
        }
        1 => {
            b.term_font = Family::Plex;
            b.term_weight = Weight::Regular;
            t.terminal_line = default.terminal_line;
            t.terminal_size = default.terminal_size;
            t.terminal_spacing = default.terminal_spacing;
        }
        2 => {
            t.editor_family = default.editor_family;
            t.editor_weight = default.editor_weight;
            t.editor_line = default.editor_line;
            t.editor_size = default.editor_size;
        }
        3 => {
            t.notes_family = default.notes_family;
            t.notes_weight = default.notes_weight;
            t.notes_line = default.notes_line;
            t.notes_size = default.notes_size;
            t.notes_spacing = default.notes_spacing;
            t.notes_measure = default.notes_measure;
        }
        _ => {
            t.web = default.web;
        }
    }
}
impl App {
    pub(super) fn font_action(&mut self, a: A) {
        self.studio.fonts.highlight = None;
        let r = self.studio.fonts.role;
        match a {
            A::Role(role) => {
                self.leave_font_picker();
                self.studio.fonts.role = role;
            }
            A::Pairings => {
                self.studio.fonts.pairs = true;
            }
            A::Picker(role, slot) => self.start_picker(role, slot),
            A::Back => self.leave_font_picker(),
            A::Undo => {
                if let Some(old) = self.studio.fonts.undo.pop() {
                    let web_changed = old.config.web != self.behavior.typography.web;
                    old.restore(&mut self.behavior);
                    self.apply_fonts();
                    if web_changed {
                        self.apply_web_fonts()
                    }
                }
                return;
            }
            A::Reset(role) => {
                self.reset_role(role);
                return;
            }
            A::Apply => self.apply_candidate(),
            A::WebStep(code, d) => {
                self.adjust_font(Metric::Web(code), d);
                return;
            }
            A::Custom => {
                self.edit_preference(Field::FontSample);
                return;
            }
            A::Installed => {
                self.edit_preference(Field::Font(r));
                return;
            }
            other => {
                let Some(slot) = self.studio.fonts.picker.as_ref().map(|p| p.slot) else {
                    return;
                };
                let current = self.current_face(r, slot);
                let Some(p) = &mut self.studio.fonts.picker else {
                    return;
                };
                match other {
                    A::Candidate(f) if r != 4 && families(r).contains(&f) => {
                        p.candidate = Face::Bundled(f)
                    }
                    A::Suggested(i) => {
                        if let Some(name) = p.suggested.get(i) {
                            p.candidate = Face::Installed(name.clone())
                        }
                    }
                    A::Default if r == 4 => p.candidate = Face::Browser,
                    A::Compare => {
                        p.compare = !p.compare;
                        if p.compare && p.candidate == current {
                            let alternative = if r == 4 {
                                p.suggested
                                    .iter()
                                    .cloned()
                                    .map(Face::Installed)
                                    .chain(std::iter::once(Face::Browser))
                                    .find(|face| *face != current)
                            } else {
                                families(r)
                                    .iter()
                                    .copied()
                                    .map(Face::Bundled)
                                    .find(|face| *face != current)
                            };
                            if let Some(face) = alternative {
                                p.candidate = face;
                            }
                        }
                    }
                    A::Example | A::Glyphs => p.sample = other,
                    _ => return,
                }
                // In short windows, bring the staged sample back into view.
                if self.settings_pane().is_none_or(|pane| pane.scroll <= 0.0) {
                    return;
                }
            }
        }
        self.font_top();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slider_roundtrips_every_detent() {
        for role in 0..=4 {
            for &m in Metric::for_role(role) {
                let mut b = Behavior::default();
                let mut last = None;
                for i in 0..=m.count() {
                    let v = i as f32 * m.step();
                    m.apply(&mut b.typography, v);
                    b.typography.normalize();
                    assert!((m.value(&b) - v).abs() < 1e-5, "{m:?} {i}");
                    let display = m.text(&b.typography);
                    assert_ne!(last.as_ref(), Some(&display));
                    last = Some(display);
                }
            }
        }
    }

    #[test]
    fn reset_and_undo_are_scoped_to_fonts() {
        let mut b = Behavior::default();
        b.typography.web.size = 22;
        b.typography.web.families[2] = "Arial".into();
        b.typography.terminal_size = 18.0;
        b.typography.system[1] = "Menlo".into();
        b.typography.notes_measure = 0;
        b.term_weight = Weight::Bold;
        let baseline = Snapshot::capture(&b);
        reset_typography(&mut b, 1);
        assert_eq!(b.term_weight, Weight::Regular);
        assert_eq!(b.typography.terminal_size, 13.0);
        assert_eq!(b.typography.notes_measure, 0);
        assert_eq!(b.typography.web.size, 22);
        reset_typography(&mut b, 4);
        assert_eq!(b.typography.web, Default::default());
        let expected = baseline.config.clone();
        baseline.restore(&mut b);
        assert_eq!(b.typography, expected);
        assert_eq!(b.term_weight, Weight::Bold);
    }

    #[test]
    fn old_profiles_inherit_browser_defaults() {
        let t: Typography =
            serde_json::from_str(r#"{"terminal_size":18,"notes_measure":80}"#).unwrap();
        assert_eq!(t.web, Default::default());
        assert_eq!(t.terminal_size, 18.0);
        assert_eq!(t.notes_measure, 80);
    }
}
