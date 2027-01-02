//! The live panes and Look use the same terminal grid, cursor policy and travel.
//! The preview owns just one VT line. It never spawns or writes to a shell.
use crate::{
    anim::Anim,
    app::{fade, App, Pane},
    settings::{CursorColor, CursorMotion, CursorShapePref},
    theme_edit::{from_rgb, to_rgb},
};
use nus_render::{Color, CursorLook, FontId, GridRenderer, Rect, Scene};
use nus_vt::{grid::Display, palette, CursorShape, Modes, Term};
use std::time::Instant;

pub(crate) struct Travel {
    mode: CursorMotion,
    origin: (f32, f32),
    cell: (f32, f32),
    cur_x: Anim,
    cur_y: Anim,
    trail: Vec<(f32, f32, Instant)>,
    smear: crate::smear::Smear,
}

fn core(cell: Rect, shape: CursorShape, weight: f32) -> Rect {
    let weight = weight.max(1.0).min(cell.w.min(cell.h));
    match shape {
        CursorShape::Beam => Rect::new(cell.x, cell.y, weight, cell.h),
        CursorShape::Underline => Rect::new(cell.x, cell.bottom() - weight, cell.w, weight),
        _ => cell,
    }
}

impl App {
    pub(crate) fn terminal_cursor_look(
        &self,
        term: &Term,
        focused: bool,
        visible: bool,
        tab_signal: Option<Color>,
        scale: f32,
        since: Instant,
    ) -> CursorLook {
        let shape = match self.cursor.shape {
            CursorShapePref::Shell if term.at_prompt() && self.behavior.shell_integration => {
                Some(CursorShape::Block)
            }
            CursorShapePref::Shell => None,
            CursorShapePref::Block => Some(CursorShape::Block),
            CursorShapePref::Beam => Some(CursorShape::Beam),
            CursorShapePref::Underline => Some(CursorShape::Underline),
        };
        let color = match self.cursor.color {
            CursorColor::Theme if term.palette.override_of(palette::CURSOR).is_some() => None,
            CursorColor::Theme => Some(self.theme.caret),
            CursorColor::Signal => Some(self.surface.signal),
            CursorColor::Tab => tab_signal.or(Some(self.surface.signal)),
        };
        let live = visible
            && focused
            && shape.unwrap_or(term.cursor_style().shape) != CursorShape::Hidden
            && term.modes().contains(Modes::SHOW_CURSOR)
            && term.grid().display_offset == 0;
        let opacity = if live {
            self.caret_sample(since).opacity
        } else {
            1.0
        };
        CursorLook {
            shape,
            color,
            weight: (scale * self.cursor.weight).round(),
            visible,
            hollow_unfocused: self.cursor.hollow_unfocused,
            opacity,
            glow: if live { self.cursor.glow } else { 0.0 },
            hdr_gain: if live { self.cursor.hdr_gain } else { 1.0 },
            // Shell readline/TUI replacement is not reliably observable. Never
            // guess it from the program's shape or VT insert-character mode.
            replacement: false,
            offset: (0.0, 0.0),
        }
    }

    /// Cursor movement affects the grid core, including text reversed under it.
    /// Use the same display list for placement and motion across folded rows.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_terminal_grid(
        &mut self,
        scene: &mut Scene,
        grid: &mut GridRenderer,
        term: &Term,
        origin: (f32, f32),
        focused: bool,
        mut look: CursorLook,
        view: &[Display],
        travel: &mut Option<Travel>,
    ) -> CursorLook {
        let shape = look.shape.unwrap_or(term.cursor_style().shape);
        let mode = self.cursor.motion;
        if focused
            && look.visible
            && shape != CursorShape::Hidden
            && mode != CursorMotion::Jump
            && term.grid().display_offset == 0
            && term.modes().contains(Modes::SHOW_CURSOR)
            && !self.motion.reduced()
        {
            let cur = *term.cursor();
            let line = term.grid().abs_row(cur.row);
            if let Some(row) = view
                .iter()
                .position(|d| matches!(d, Display::Line(i) if *i==line))
            {
                let cell = grid.cell_size();
                let target = (cur.col as f32, row as f32);
                // Screen-space smear corners must never travel from a previous
                // layout, a different cursor effect or the window origin.
                if travel
                    .as_ref()
                    .is_some_and(|p| p.origin != origin || p.cell != cell || p.mode != mode)
                {
                    *travel = None;
                }
                let snap = travel.is_none();
                let p = travel.get_or_insert_with(|| Travel {
                    mode,
                    origin,
                    cell,
                    cur_x: Anim::at(target.0),
                    cur_y: Anim::at(target.1),
                    trail: Vec::new(),
                    smear: Default::default(),
                });
                let color = look
                    .color
                    .unwrap_or_else(|| from_rgb(term.palette.get(palette::CURSOR)));
                look.offset = self.draw_moving_cursor(
                    scene,
                    p,
                    look,
                    shape,
                    fade(color, look.opacity),
                    target,
                    snap,
                );
            } else {
                *travel = None;
            }
        } else {
            *travel = None;
        }
        grid.draw_view(scene, &mut self.fonts, term, origin, focused, look, view);
        look
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_moving_cursor(
        &mut self,
        scene: &mut Scene,
        p: &mut Travel,
        look: CursorLook,
        shape: CursorShape,
        color: Color,
        (tx, ty): (f32, f32),
        snap: bool,
    ) -> (f32, f32) {
        let (cw, ch) = p.cell;
        let dur = self.motion.dur(60.0);
        if (p.cur_x.target() - tx).abs() > 0.01 || (p.cur_y.target() - ty).abs() > 0.01 {
            p.cur_x.go(tx, dur);
            p.cur_y.go(ty, dur);
            if self.cursor.motion == CursorMotion::Comet {
                p.trail
                    .push((p.cur_x.value(), p.cur_y.value(), crate::clock::now()));
                if p.trail.len() > 6 {
                    p.trail.remove(0);
                }
            }
        }
        let (x, y) = (p.cur_x.value(), p.cur_y.value());
        let gliding = p.cur_x.active() || p.cur_y.active();
        let rect_at = |cx: f32, cy: f32| {
            core(
                Rect::new(p.origin.0 + cx * cw, p.origin.1 + cy * ch, cw, ch),
                shape,
                look.weight,
            )
        };
        // Comet: the trail fades over 240ms.
        if self.cursor.motion == CursorMotion::Comet {
            p.trail
                .retain(|(_, _, t)| crate::clock::since(t).as_millis() < 240);
            for (cx, cy, t) in &p.trail {
                let a = 1.0 - crate::clock::since(t).as_millis() as f32 / 240.0;
                scene.rect(rect_at(*cx, *cy), fade(color, 0.35 * a));
            }
            if !p.trail.is_empty() {
                self.dirty = true;
            }
        }
        if self.cursor.motion == CursorMotion::Smear {
            // Neovide's cursor: four springs, a quad. The trail slider is
            // its trail_size; the lengths follow the motion register.
            let (sh, pct) = match shape {
                CursorShape::Beam => (
                    crate::smear::Shape::Vertical,
                    (look.weight / cw).clamp(0.05, 1.0),
                ),
                CursorShape::Underline => (
                    crate::smear::Shape::Horizontal,
                    (look.weight / ch).clamp(0.05, 1.0),
                ),
                _ => (crate::smear::Shape::Block, 1.0),
            };
            p.smear
                .set_destination((p.origin.0 + tx * cw, p.origin.1 + ty * ch));
            let s = crate::smear::Settings {
                animation_length: self.motion.dur(150.0).max(0.001),
                short_animation_length: self.motion.dur(40.0).max(0.001),
                trail_size: self.cursor.smear.clamp(0.0, 1.0),
            };
            let animating = p.smear.animate(&s, sh, pct, (cw, ch), snap);
            if animating {
                p.smear.draw(scene, fade(color, 0.22));
                self.dirty = true;
            }
        }
        if gliding {
            self.dirty = true;
        }
        ((x - tx) * cw, (y - ty) * ch)
    }
}

pub(crate) const SAMPLE: &str = "git status --short";
pub(crate) const LAST_COLUMN: usize = SAMPLE.len();
const PROMPT: usize = 2;
const COLUMNS: usize = PROMPT + LAST_COLUMN + 1;

fn sample_term() -> Term {
    // A real prompt and a final empty cell for the insertion point. The only
    // bytes sent here are the fixed sample and cursor positioning escapes.
    let mut term = Term::new(COLUMNS, 1, 0);
    term.advance(b"\x1b]133;A\x07\x1b[32m$\x1b[0m \x1b]133;B\x07");
    term.advance(SAMPLE.as_bytes());
    term
}

#[derive(Default)]
pub(crate) struct Preview {
    // Keep the terminal and its cached glyphs out of every other Settings page.
    line: Option<Box<SampleLine>>,
}

struct SampleLine {
    term: Term,
    grid: GridRenderer,
    origin: (f32, f32),
    first: usize,
    travel: Option<Travel>,
}

impl Preview {
    /// The prompt maps to the first editable cell. Clicks beyond the text
    /// map to the empty cell, even when part of the line has scrolled away.
    pub(crate) fn column_at(&self, x: f32) -> usize {
        let Some(line) = &self.line else { return 0 };
        let col = ((x - line.origin.0) / line.grid.cell_size().0).floor() as usize;
        col.saturating_sub(PROMPT).min(LAST_COLUMN)
    }
}

fn first_visible(first: usize, target: usize, count: usize) -> usize {
    let count = count.max(1);
    first.clamp(
        (target + 1).saturating_sub(count),
        target.min(COLUMNS.saturating_sub(count)),
    )
}

impl App {
    fn preview_terminal(&self) -> Option<&crate::app::TermPane> {
        match self.tabs.get(self.active)?.focused_ref() {
            Pane::Term(p) => Some(p),
            _ => None,
        }
    }

    pub(crate) fn preview_theme_cursor(&self) -> Color {
        self.preview_terminal()
            .and_then(|pane| pane.term.palette.override_of(palette::CURSOR))
            .map(from_rgb)
            .unwrap_or(self.theme.caret)
    }

    // Settings applies UI zoom while painting. Terminal type, tracking and
    // cursor weight use the display scale, plus the terminal's own type zoom.
    fn preview_terminal_scale(&self) -> f32 {
        self.scale / (self.ui_zoom.max(1) as f32 / 100.0)
    }

    fn preview_terminal_metrics(&self) -> (FontId, f32, nus_render::Metrics) {
        if let Some(p) = self.preview_terminal() {
            return (p.grid.font, p.grid.px, p.grid.metrics);
        }
        let scale = self.preview_terminal_scale();
        let typography = &self.behavior.typography;
        let mut grid = GridRenderer::new(
            &self.fonts,
            self.f.term,
            typography.terminal_size * scale * 96.0 / 72.0,
        );
        grid.set_spacing(
            &self.fonts,
            typography.terminal_line,
            typography.terminal_spacing * scale,
        );
        (grid.font, grid.px, grid.metrics)
    }

    pub(crate) fn cursor_terminal_height(&self) -> f32 {
        self.preview_terminal_metrics().2.line_height
    }

    /// Paint a single terminal line, returning only the visible caret core.
    /// The sample borrows appearance from the current tab, never its contents.
    pub(crate) fn draw_cursor_terminal(
        &mut self,
        scene: &mut Scene,
        area: Rect,
        preview: &mut Preview,
        focused: bool,
        column: usize,
        since: Instant,
    ) -> Rect {
        let previous = scene.clip();
        let clip = previous.map_or(area, |outer| area.intersect(&outer));
        if clip.w <= 0.0 || clip.h <= 0.0 {
            return Rect::new(area.x, area.y, 0.0, 0.0);
        }
        let (font, px, metrics) = self.preview_terminal_metrics();
        let line = preview.line.get_or_insert_with(|| {
            Box::new(SampleLine {
                term: sample_term(),
                grid: GridRenderer::new(&self.fonts, font, px),
                origin: (0.0, 0.0),
                first: 0,
                travel: None,
            })
        });
        // As in a real pane, a new font or spacing invalidates the row cache.
        let grid = &mut line.grid;
        if grid.font != font
            || grid.px != px
            || grid.metrics.advance != metrics.advance
            || grid.metrics.line_height != metrics.line_height
            || grid.metrics.baseline != metrics.baseline
        {
            grid.set_font(&self.fonts, font, px);
            grid.metrics = metrics;
        }
        let tab = self.tabs.get(self.active);
        let signal = tab.and_then(|t| t.look.signal);
        let paper = tab.and_then(|t| t.look.bg).unwrap_or_else(|| self.paper());
        if let Some(p) = self.preview_terminal() {
            line.term.palette.clone_from(&p.term.palette);
            grid.policy = self.pane_policy(&p.program, &p.cwd);
        } else {
            line.term.palette.reset_all_overrides();
            self.theme.apply(&mut line.term.palette);
            line.term.palette.set_base(palette::BG, to_rgb(paper));
            grid.policy = self.pane_policy("", &None);
        }

        let (cw, ch) = grid.cell_size();
        let target = PROMPT + column.min(LAST_COLUMN);
        if line.term.cursor().col != target {
            line.term
                .advance(format!("\x1b[1;{}H", target + 1).as_bytes());
        }
        line.term.cell_px = (cw as u16, ch as u16);
        line.first = first_visible(line.first, target, (area.w / cw).floor() as usize);
        line.origin = (
            area.x.round() - line.first as f32 * cw,
            (area.y + (area.h - ch) * 0.5).round(),
        );

        let look = self.terminal_cursor_look(
            &line.term,
            focused,
            self.pane_caret_available(),
            signal,
            self.preview_terminal_scale(),
            since,
        );
        let view = line.term.grid().display_lines(&[]);
        scene.layer(Some(clip));
        scene.rect(area, paper);
        let look = self.draw_terminal_grid(
            scene,
            grid,
            &line.term,
            line.origin,
            focused,
            look,
            &view,
            &mut line.travel,
        );
        scene.layer(previous);

        let cell = Rect::new(
            line.origin.0 + target as f32 * cw + look.offset.0,
            line.origin.1 + look.offset.1,
            cw,
            ch,
        );
        let shape = look.shape.unwrap_or(line.term.cursor_style().shape);
        if !look.visible
            || shape == CursorShape::Hidden
            || look.opacity <= 0.0
            || (!focused && !look.hollow_unfocused)
        {
            Rect::new(cell.x, cell.y, 0.0, 0.0)
        } else if focused {
            core(cell, shape, look.weight).intersect(&clip)
        } else {
            cell.intersect(&clip)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_is_one_prompt_with_space_for_the_caret() {
        let term = sample_term();
        assert!(term.at_prompt());
        assert_eq!(term.cursor().row, 0);
        assert_eq!(term.cursor().col, PROMPT + LAST_COLUMN);
        let cells = &term.grid().row(0).cells;
        assert_eq!(
            cells.iter().map(|c| c.ch).collect::<String>(),
            format!("$ {SAMPLE} ")
        );
        assert_ne!(cells[0].fg, cells[PROMPT].fg);
    }

    #[test]
    fn narrow_view_keeps_the_selected_cell_visible_without_panning_on_each_click() {
        for count in 0..=COLUMNS + 2 {
            for target in PROMPT..COLUMNS {
                for previous in 0..COLUMNS {
                    let first = first_visible(previous, target, count);
                    assert!((first..first + count.max(1)).contains(&target));
                    assert!(first <= COLUMNS.saturating_sub(count.max(1)));
                    if previous <= COLUMNS.saturating_sub(count.max(1))
                        && (previous..previous + count.max(1)).contains(&target)
                    {
                        assert_eq!(first, previous);
                    }
                }
            }
        }
    }

    #[test]
    fn hit_test_uses_cell_width_and_scrolled_origin() {
        let mut fonts = nus_render::FontSystem::new();
        let font = fonts
            .load_bytes(nus_render::text::bundled::PLEX_MONO, 0)
            .unwrap();

        let mut preview = Preview::default();
        assert_eq!(preview.column_at(0.0), 0);
        for first in [0usize, 5] {
            let grid = GridRenderer::new(&fonts, font, 16.0);
            let width = grid.cell_size().0;
            let screen_x = 100.0;
            let origin = screen_x - first as f32 * width;
            preview.line = Some(Box::new(SampleLine {
                term: sample_term(),
                grid,
                origin: (origin, 0.0),
                first,
                travel: None,
            }));
            for col in first..=COLUMNS + 1 {
                let x = screen_x + (col - first) as f32 * width + width * 0.5;
                assert_eq!(
                    preview.column_at(x),
                    col.saturating_sub(PROMPT).min(LAST_COLUMN)
                );
            }
        }
    }
}
