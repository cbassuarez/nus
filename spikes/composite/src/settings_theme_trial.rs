//! Theme inspection lasts for a single scene build. The persisted theme,
//! system slots and browser defaults change only on a deliberate action.
use super::{App, CursorPrefs, Pane, LOOK_PRESETS, SEC_LOOK};
use crate::app::Fonts;
use crate::appearance::{SystemThemes, VisualStyle};
use crate::fonts::Weight;
use crate::surface::{Overrides, Surface};
use crate::theme_edit::ThemeEdit;
use nus_render::{Color, GridRenderer, Mode, Theme};
use std::mem::replace;

/// Preserve the original editable palette (including its source mode and
/// saturation). A saved StockTheme would flatten these into resolved colors.
#[derive(Clone, Debug)]
pub(crate) struct ThemeUndo {
    name: String,
    surface: Surface,
    edit: ThemeEdit,
    mode: Mode,
    visual: VisualStyle,
    cursor: CursorPrefs,
    tab_colours: String,
    follow: bool,
    system: SystemThemes,
}

impl App {
    pub(super) fn snapshot_look(&self) -> ThemeUndo {
        ThemeUndo {
            name: self.preset_name.clone(),
            surface: self.surface.clone(),
            edit: self.theme_edit.clone(),
            mode: self.theme.mode,
            visual: VisualStyle::capture(self),
            cursor: self.cursor.clone(),
            tab_colours: self.tab_colours.clone(),
            follow: self.behavior.follow_os_theme,
            system: self.system_themes.clone(),
        }
    }

    pub(super) fn restore_look(&mut self, undo: ThemeUndo) {
        self.preset_name = undo.name;
        self.surface = undo.surface;
        self.theme_edit = undo.edit;
        self.tab_colours = undo.tab_colours;
        self.system_themes = undo.system;
        self.behavior.follow_os_theme = undo.follow;
        undo.visual.apply(self);
        self.cursor = undo.cursor;
        let source = self.theme_edit.source_ink;
        self.set_mode(undo.mode);
        self.theme_edit.source_ink = source;
        self.refresh_icon();
        self.dirty = true;
        self.save_prefs();
    }
}

pub(crate) struct TrialPaint {
    theme: Theme,
    surface: Surface,
    tab_look: Option<Overrides>,
    // The two terminal palettes alone are several KiB. Keep those off
    // the normal redraw path when no workspace preview is being held.
    workspace: Option<Box<WorkspacePaint>>,
}

struct WorkspacePaint {
    visual: VisualStyle,
    fonts: Option<Fonts>,
    cursor: CursorPrefs,
    art: Option<[Color; 6]>,
    terminals: [Option<(nus_vt::Palette, GridRenderer)>; 2],
}

impl App {
    // Only recolor automatic shell slots. Match the 8-bit values supplied
    // to new_tab, without running the user's Lua rules on every redraw.
    fn trial_shell_look(&self, signal: Color, mode: Mode, uniform: bool) -> Option<Overrides> {
        use crate::theme_edit::{from_rgb, to_rgb};
        let tab = self.tabs.get(self.active)?;
        let slot = tab.shell_slot?;
        if tab.tint.is_some() || tab.picked.is_some() || tab.parent.is_some() {
            return None;
        }
        let quantize = |c| from_rgb(to_rgb(c));
        let current = self.shell_color(Some(slot))?;
        if tab.look.signal != current.signal.map(quantize)
            || tab.look.bg != current.bg.map(quantize)
        {
            return None;
        }
        let family = crate::shell_colors::family(signal, mode == Mode::Ink);
        let color = &family[slot as usize % family.len()];
        Some(Overrides {
            signal: color.signal.map(quantize),
            bg: if uniform {
                None
            } else {
                color.bg.map(quantize)
            },
        })
    }

    pub(crate) fn begin_theme_trial(&mut self) -> Option<TrialPaint> {
        let candidate = self.studio.gallery.trial.as_ref()?;
        if self.look_tab != LOOK_PRESETS || self.settings_pane()?.section != SEC_LOOK {
            return None;
        }

        self.studio.gallery.committed =
            Some((self.theme.mode, super::studio::palette(&self.theme)));
        let resolved = candidate.resolved();
        let tab_look = self
            .trial_shell_look(candidate.surface.signal, resolved.mode, candidate.authored)
            .map(|look| replace(&mut self.tabs[self.active].look, look));
        let theme = replace(&mut self.theme, resolved);
        let surface = replace(&mut self.surface, candidate.surface.clone());
        // Keep Settings type metrics and the pane's existing rect stable.
        // The held workspace also shows the candidate's actual lettering.
        let workspace = if self.settings_preview.is_some() {
            let visual = candidate.visual.clone();
            let mut paint = WorkspacePaint {
                visual: VisualStyle::capture(self),
                fonts: None,
                cursor: self.cursor.clone(),
                art: replace(&mut self.theme_edit.art, candidate.art),
                terminals: [None, None],
            };
            self.cursor.color = candidate.cursor;
            if let Some(style) = visual {
                style.apply_behavior_visuals(&mut self.behavior);
                style.apply_cursor(&mut self.cursor);
                self.motion.register = style.motion;
                self.header.masthead = style.masthead;
                let fonts = self.trial_faces(&style);
                paint.fonts = Some(replace(&mut self.f, fonts));
            }
            self.trial_terminals(&mut paint);
            Some(Box::new(paint))
        } else {
            None
        };
        Some(TrialPaint {
            theme,
            surface,
            tab_look,
            workspace,
        })
    }

    pub(crate) fn end_theme_trial(&mut self, trial: Option<TrialPaint>) {
        let Some(trial) = trial else { return };
        self.studio.gallery.committed = None;
        self.theme = trial.theme;
        self.surface = trial.surface;
        if let Some(look) = trial.tab_look {
            self.tabs[self.active].look = look;
        }
        let Some(paint) = trial.workspace else { return };
        self.cursor = paint.cursor;
        self.theme_edit.art = paint.art;
        if let Some(fonts) = paint.fonts {
            self.f = fonts;
            paint.visual.apply_behavior_visuals(&mut self.behavior);
            self.motion.register = paint.visual.motion;
            self.header.masthead = paint.visual.masthead;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            for (pane, old) in std::iter::once(&mut tab.left)
                .chain(&mut tab.right)
                .zip(paint.terminals)
            {
                if let (Pane::Term(t), Some((palette, grid))) = (pane, old) {
                    t.term.palette = palette;
                    t.grid = grid;
                }
            }
        }
    }

    // Use the same font cache as apply_fonts, without changing pane sizes,
    // triggering a layout or broadcasting web preferences to other windows.
    fn trial_faces(&mut self, v: &VisualStyle) -> Fonts {
        let t = &v.typography;
        Fonts {
            ui: self.font_face(v.ui, v.ui_weight, &t.system[0]),
            strong: self.font_face(v.ui, Weight::Bold, &t.system[0]),
            term: self.font_face(v.terminal, v.terminal_weight, &t.system[1]),
            editor: self.font_face(t.editor_family, t.editor_weight, &t.system[2]),
            notes: self.font_face(t.notes_family, t.notes_weight, ""),
            notes_bold: self.font_face(t.notes_family, Weight::Bold, ""),
            wordmark: self.f.wordmark,
            serif: self.f.serif,
        }
    }

    // Swap only the active split's drawing caches. The VT buffers and PTY
    // dimensions are untouched, even if the trial uses a different cell size.
    fn trial_terminals(&mut self, paint: &mut WorkspacePaint) {
        let px = self.terminal_px();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let typography = &self.behavior.typography;
        for (pane, saved) in std::iter::once(&mut tab.left)
            .chain(&mut tab.right)
            .zip(&mut paint.terminals)
        {
            let Pane::Term(t) = pane else { continue };
            let zoom = t.zoom as f32 / 100.0;
            let mut grid = GridRenderer::new(&self.fonts, self.f.term, px * zoom);
            grid.set_spacing(
                &self.fonts,
                typography.terminal_line,
                typography.terminal_spacing * self.scale * zoom,
            );
            *saved = Some((t.term.palette.clone(), replace(&mut t.grid, grid)));
            self.theme.apply(&mut t.term.palette);
            if let Some(bg) = tab.look.bg {
                t.term
                    .palette
                    .set_base(nus_vt::palette::BG, crate::theme_edit::to_rgb(bg));
            }
        }
    }
}
