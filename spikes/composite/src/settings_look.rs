//! The gallery always previews. System assignments, pins and the committed
//! appearance are independent of the candidate being inspected.
use super::*;
use crate::themes::StockTheme;
use nus_render::Mode;

#[derive(Default)]
pub(crate) struct Gallery {
    pub(crate) trial: Option<StockTheme>,
    // Only set while a candidate is being painted, so the Look header can
    // continue to identify the committed appearance and palette.
    pub(super) committed: Option<(Mode, [Color; 6])>,
    pub(crate) expanded: bool,
    pub(crate) slot: Option<bool>,
    pub(super) footer_start: usize,
    pub(super) footer_next: usize,
    pub(super) undo: Option<Box<trial::ThemeUndo>>,
    return_scroll: f32,
}

impl Gallery {
    pub(crate) fn clear_trial(&mut self) {
        self.trial = None;
        self.undo = None;
    }
}

impl Hit {
    // These actions either affect the view only or persist their own complete
    // change. A trial must never push a preferences revision to another window.
    pub(crate) fn saves_setting(self) -> bool {
        !matches!(
            self,
            Self::Appearance
                | Self::ThemeSlot(_)
                | Self::Preset(_)
                | Self::ThemeShortcut(_)
                | Self::MoreShortcuts
                | Self::CancelTheme
                | Self::UseTheme
                | Self::UndoTheme
                | Self::Theme(_)
                | Self::SystemTheme(..)
                | Self::ThemeVariant(_)
                | Self::Start(_)
                | Self::Terminal(_)
                | Self::Play(_)
                | Self::CursorSample
                | Self::CursorFocus(_)
                | Self::FramePixels(_)
        )
    }
}

// Header controls stay in the catalogue for search, keyboard and AccessKit.
// The settings column renders them once, above the scrolling content.
pub(super) fn header_control(control: &Control) -> Option<Hit> {
    match control {
        Control::Choice(v) => v
            .first()
            .map(|item| item.1)
            .filter(|hit| matches!(hit, Hit::Theme(_) | Hit::ThemeSlot(_))),
        _ => None,
    }
}

pub(super) fn slot_themes(dark: bool) -> impl Iterator<Item = (usize, StockTheme)> {
    crate::themes::all()
        .into_iter()
        .enumerate()
        .filter_map(move |(i, mut t)| {
            if t.port {
                t.prefers_ink = dark;
            }
            ((t.resolved().mode == Mode::Ink) == dark).then_some((i, t))
        })
}

impl App {
    pub(super) fn appearance_mode(&self) -> Option<bool> {
        let mode = self
            .studio
            .gallery
            .committed
            .map_or(self.theme.mode, |c| c.0);
        (!self.behavior.follow_os_theme).then_some(mode == Mode::Ink)
    }

    pub(super) fn appearance_states(&self, states: &mut Vec<(Hit, bool)>) {
        if self.look_tab != LOOK_PRESETS {
            states.extend(
                [Some(false), Some(true), None]
                    .map(|m| (Hit::Theme(m), m == self.appearance_mode())),
            );
        }
        if let Some(dark) = self.studio.gallery.slot {
            let selected = self.system_themes.choice(dark).name;
            states.extend(
                slot_themes(dark).map(|(i, t)| (Hit::SystemTheme(dark, i), t.name == selected)),
            );
        }
        if let Some(t) = self.studio.gallery.trial.as_ref().filter(|t| t.port) {
            states.extend([false, true].map(|ink| (Hit::ThemeVariant(ink), t.prefers_ink == ink)));
        }
    }

    fn edit_theme_slot(&mut self, slot: Option<bool>) {
        if self.studio.gallery.slot == slot {
            return;
        }
        self.glide_stop(crate::scrolling::Glider::Settings(0));
        if self.studio.gallery.slot.is_none() {
            self.studio.gallery.return_scroll = self.settings_pane().map_or(0.0, |s| s.scroll);
        }
        self.studio.gallery.slot = slot;
        let scroll = if slot.is_some() {
            0.0
        } else {
            self.studio.gallery.return_scroll
        };
        if let Some(p) = self.settings_pane_mut() {
            p.scroll = scroll;
        }
        self.settings_focus = None;
    }

    pub(crate) fn open_appearance_row(&mut self, row: usize) -> bool {
        let Some(hit) = self
            .rows_for(SEC_LOOK)
            .get(row)
            .and_then(|(_, c)| header_control(c))
        else {
            return false;
        };
        self.studio.gallery.expanded = true;
        if let Hit::ThemeSlot(dark) = hit {
            self.edit_theme_slot(Some(dark));
        }
        true
    }

    pub(crate) fn dismiss_appearance(&mut self) -> bool {
        if self.studio.gallery.slot.is_some() {
            self.edit_theme_slot(None);
        } else if self.studio.gallery.expanded {
            self.studio.gallery.expanded = false;
        } else if self.studio.gallery.trial.take().is_none() {
            return false;
        }
        self.dirty = true;
        true
    }

    pub(super) fn gallery_action(&mut self, hit: Hit) {
        match hit {
            Hit::Appearance => {
                self.leave_font_picker();
                self.edit_theme_slot(None);
                self.studio.gallery.trial = None;
                self.studio.gallery.expanded = !self.studio.gallery.expanded;
            }
            Hit::ThemeSlot(dark) => {
                let next = (self.studio.gallery.slot != Some(dark)).then_some(dark);
                self.edit_theme_slot(next);
            }
            Hit::SystemTheme(dark, i) => {
                let before = self.snapshot_look();
                self.choose_system_theme(dark, i);
                self.edit_theme_slot(None);
                self.studio.gallery.undo = Some(Box::new(before));
            }
            Hit::Theme(mode) => {
                self.edit_theme_slot(None);
                self.studio.gallery.expanded = false;
                self.studio.gallery.trial = None;
                if mode != self.appearance_mode()
                    || mode.is_some_and(|dark| {
                        self.system_themes.choice(dark).name != self.preset_name
                    })
                {
                    let before = self.snapshot_look();
                    let dark = mode
                        .unwrap_or_else(|| self.window.theme() == Some(winit::window::Theme::Dark));
                    self.select_appearance(dark, mode.is_none());
                    self.studio.gallery.undo = Some(Box::new(before));
                }
            }
            Hit::Preset(i) | Hit::ThemeShortcut(i) => {
                if let Some(mut t) = crate::themes::all().into_iter().nth(i) {
                    self.studio.gallery.expanded = false;
                    if t.port && t.name == self.preset_name {
                        t.prefers_ink = self.theme_edit.source_mode(self.theme.mode) == Mode::Ink;
                    }
                    self.studio.gallery.trial = Some(t);
                }
            }
            Hit::MoreShortcuts => {
                self.studio.gallery.footer_start = self.studio.gallery.footer_next
            }
            Hit::ThemeVariant(dark) => {
                if let Some(t) = self.studio.gallery.trial.as_mut().filter(|t| t.port) {
                    t.prefers_ink = dark;
                }
            }
            Hit::CancelTheme => self.studio.gallery.trial = None,
            Hit::UseTheme => {
                if let Some(t) = self.studio.gallery.trial.take() {
                    let before = self.snapshot_look();
                    self.apply_theme(&t);
                    self.studio.gallery.undo = Some(Box::new(before));
                }
            }
            Hit::UndoTheme => {
                if let Some(undo) = self.studio.gallery.undo.take() {
                    self.studio.gallery.trial = None;
                    self.restore_look(*undo);
                }
            }
            _ => unreachable!("not a theme action"),
        }
    }

    pub(super) fn theme_settings(&self) -> Vec<(String, Control)> {
        use Control::*;
        let mode = self.appearance_mode();
        let mut rows = vec![(
            "APPEARANCE".into(),
            Choice(vec![
                ("LIGHT".into(), Hit::Theme(Some(false)), mode == Some(false)),
                ("DARK".into(), Hit::Theme(Some(true)), mode == Some(true)),
                ("SYSTEM".into(), Hit::Theme(None), mode.is_none()),
            ]),
        )];
        for (dark, title) in [(false, "SYSTEM LIGHT THEME"), (true, "SYSTEM DARK THEME")] {
            rows.push((
                title.into(),
                Choice(vec![(
                    self.system_themes.choice(dark).name,
                    Hit::ThemeSlot(dark),
                    self.studio.gallery.slot == Some(dark),
                )]),
            ));
        }
        let pins = self.behavior.footer_themes.as_ref();
        let cards = crate::themes::all()
            .into_iter()
            .enumerate()
            .map(|(index, mut theme)| {
                let selected = theme.name == self.preset_name;
                if theme.port {
                    if let Some(t) = self
                        .studio
                        .gallery
                        .trial
                        .as_ref()
                        .filter(|t| t.name == theme.name)
                    {
                        theme.prefers_ink = t.prefers_ink;
                    } else if selected {
                        theme.prefers_ink =
                            self.theme_edit.source_mode(self.theme.mode) == Mode::Ink;
                    }
                }
                let pinned = pins.map_or(theme.authored, |v| v.contains(&theme.name));
                studio::Sample {
                    theme,
                    index,
                    selected,
                    pinned,
                }
            })
            .collect();
        rows.push(("".into(), Cards(cards)));
        rows.push((
            "PINNED THEMES".into(),
            Buttons(vec![(
                "RESET PINNED THEMES".into(),
                icons::UNDO,
                Hit::FooterDefaults,
            )]),
        ));
        rows.push(("".into(), Info("Pinned themes appear in the Look menu at the bottom of the sidebar. Reset restores the default pins.".into())));
        let imports = crate::theme_edit::imports();
        rows.push((
            "THEME FILES".into(),
            Buttons(vec![
                (
                    "SAVE CURRENT AS A COPY".into(),
                    icons::PLUS,
                    Hit::SavePreset,
                ),
                ("OPEN THEMES FOLDER".into(), icons::FOLDER, Hit::OpenThemes),
            ]),
        ));
        rows.push(("".into(), Info("Add a Ghostty, Windows Terminal, VS Code or Base16 palette to the themes folder to import its colors.".into())));
        if !imports.is_empty() {
            rows.push((
                "IMPORT COLORS".into(),
                Choice(
                    imports
                        .into_iter()
                        .enumerate()
                        .map(|(k, i)| (format!("{} · {}", i.name, i.format), Hit::Import(k), false))
                        .collect(),
                ),
            ));
        }
        rows
    }
}
