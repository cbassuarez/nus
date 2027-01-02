//! Fixed example + independently scrolling inspector. The example uses
//! the active terminal face, with its own grid and strictly local hit targets.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct TrialColors {
    pub bg: Color,
    pub fg: Color,
    pub dim: Color,
    pub green: Color,
    pub cyan: Color,
    pub yellow: Color,
    pub red: Color,
}
impl App {
    pub(in crate::settings) fn terminal_header(
        &mut self,
        scene: &mut Scene,
        p: &mut SettingsPane,
        content: Rect,
    ) -> Rect {
        self.terminal_search(p);
        self.terminal_workspace.screen = None;
        let group = self.terminal_workspace.group;
        let ink = self.theme.ink;
        let width = (content.w - self.px(if content.w < self.px(650.) { 24. } else { 52. }))
            .clamp(1., self.px(1210.));
        let start = content.x + ((content.w - width) * 0.5).floor();
        let side = width >= self.px(735.);
        let mut y = content.y;
        scene.layer(Some(content));
        if content.h > self.px(if side { 430. } else { 605. }) {
            let h = self.px(if content.h < self.px(565.) { 46. } else { 59. });
            let area = Rect::new(start, y, width, h);
            self.start_word(scene, area, self.start_title(32.), "terminal", 0.);
            if width > self.px(500.) {
                self.start_word(
                    scene,
                    area,
                    self.start_dim(),
                    "Examples use sample data. Settings save automatically.",
                    1.,
                );
            }
            y += h
        }
        let two = width < self.px(505.);
        let rh = self.px(if two {
            29.
        } else if content.h < self.px(540.) {
            34.
        } else {
            42.
        });
        let rows = if two { 2 } else { 1 };
        let cols = Group::ALL.len() / rows;
        // Give long labels enough width even with a monospaced interface font.
        let full = width >= self.px(820.);
        let weights = if full {
            [0.12, 0.12, 0.13, 0.205, 0.215, 0.21]
        } else {
            [1. / cols as f32; 6]
        };
        let mut x = start;
        for (i, g) in Group::ALL.into_iter().enumerate() {
            if i > 0 && i % cols == 0 {
                y += rh;
                x = start;
            }
            let r = Rect::new(x, y, width * weights[i], rh);
            let title = if full { g.title() } else { g.short() };
            self.start_button(
                scene,
                r,
                title,
                Hit::Terminal(Action::Group(g)),
                false,
                (full || r.w >= self.px(112.)).then(|| g.icon()),
            );
            if group == g {
                scene.rect(r, fade(ink, 0.075));
                scene.hline(
                    x,
                    r.bottom() - self.px(2.),
                    r.w,
                    self.px(2.),
                    self.studio_accent(),
                );
            }
            x = r.right();
        }
        y += rh;
        let rule = self.px(1.);
        scene.hline(start, y, width, rule, fade(ink, 0.24));
        y += rule;
        let h = (content.bottom() - y).max(1.);
        let (left, right) = if side {
            let gap = self.px(40.);
            let panel = (width * 0.405).max(self.px(337.)).min(self.px(475.));
            let edge = start + width - panel;
            scene.vline(edge - gap * 0.5, y, h, rule, fade(ink, 0.18));
            (
                Rect::new(start, y, width - panel - gap, h),
                Rect::new(edge, y, panel, h),
            )
        } else {
            let preview = (h * 0.51)
                .clamp(self.px(220.), self.px(362.))
                .min((h - self.px(106.)).max(0.));
            scene.hline(start, y + preview, width, rule, fade(ink, 0.23));
            (
                Rect::new(start, y, width, preview),
                Rect::new(
                    start,
                    y + preview + rule,
                    width,
                    (h - preview - rule).max(1.),
                ),
            )
        };
        if left.h >= self.px(142.) && left.w >= self.px(180.) {
            scene.layer(Some(left));
            let begin = self.settings_hits.len();
            let mut area = left;
            if left.h >= self.px(285.) {
                let hh = self.px(if left.h >= self.px(470.) { 61. } else { 40. });
                let r = Rect::new(left.x, left.y, left.w, hh);
                let style = self.start_title(if left.h >= self.px(470.) { 27. } else { 22. });
                self.start_word(scene, r, style, group.scene(), 0.);
                if group == Group::Typing && r.w > self.px(290.) {
                    let b = Rect::new(
                        r.right() - self.px(117.),
                        r.y + (hh - self.px(29.)) * 0.5,
                        self.px(117.),
                        self.px(29.),
                    );
                    self.start_button(
                        scene,
                        b,
                        "Try example",
                        Hit::Terminal(Action::Prompt(prompt::Action::Try)),
                        false,
                        Some(icons::PLAY),
                    );
                }
                area.y += hh;
                area.h -= hh;
            }
            let status = match group {
                Group::Typing => self.draw_prompt_trial(scene, area),
                Group::Shells => self.draw_shell_trial(scene, area),
                Group::Access => self.draw_access_trial(scene, area),
                Group::History => self.draw_history_trial(scene, area),
                Group::Colors | Group::Output => self.draw_display_trial(scene, area),
            };
            self.terminal_workspace.status = format!("{} example. {}", group.title(), status);
            for (rect, _) in &mut self.settings_hits[begin..] {
                *rect = rect.intersect(&left);
            }
        } else {
            self.terminal_workspace.prompt.blur();
            self.terminal_workspace.status.clear();
        }
        scene.layer(None);
        right
    }

    pub(super) fn trial_colors(&self) -> TrialColors {
        use nus_render::policy::ensure_contrast;
        let t = &self.theme;
        let bg = surface::mix(t.paper, t.ink, 0.045);
        let ansi = |i: usize| ensure_contrast(crate::theme_edit::from_rgb(t.ansi[i]), bg, 4.5);
        TrialColors {
            bg,
            fg: t.ink,
            dim: ensure_contrast(surface::mix(bg, t.ink, 0.65), bg, 4.5),
            green: ansi(2),
            cyan: ansi(6),
            yellow: ansi(3),
            red: ansi(1),
        }
    }
    pub(super) fn trial_window(
        &mut self,
        scene: &mut Scene,
        area: Rect,
        title: &str,
        rows: usize,
    ) -> Rect {
        let c = self.trial_colors();
        let compact = area.h < self.px(300.);
        let pad = self.px(if compact {
            9.
        } else if area.w < self.px(405.) {
            13.
        } else {
            21.
        });
        let head = self.px(if compact { 24. } else { 35. });
        let reserve = self.px(if compact {
            90.
        } else if area.h < self.px(400.) {
            109.
        } else {
            152.
        });
        let h = (area.h - reserve)
            .min(self.px(390.))
            .max((area.h * 0.5).min(self.px(184.)));
        let frame = Rect::new(area.x, area.y, area.w, h);
        self.terminal_workspace.screen = Some(frame);
        scene.rect(frame, c.bg);
        scene.rect(
            Rect::new(area.x, area.y, area.w, head),
            surface::mix(c.bg, c.fg, 0.08),
        );
        scene.outline(frame, self.px(1.), fade(c.fg, 0.24));
        let label = Rect::new(area.x + pad, area.y, (area.w - pad * 2.).max(1.), head);
        let size = self.px(14.);
        self.fonts.draw_icon(
            scene,
            icons::TERMINAL,
            size,
            label.x,
            label.y + (head - size) * 0.5,
            c.dim,
        );
        let tag = if compact { "Sample" } else { "Preview only" };
        let tag_w = self.fonts.measure_as_is(self.start_dim(), tag) + self.px(8.);
        let offset = size + self.px(7.);
        self.start_word(
            scene,
            Rect::new(label.x + offset, label.y, label.w - offset - tag_w, head),
            self.start_bold(),
            title,
            0.,
        );
        self.start_word(scene, label, self.start_dim(), tag, 1.);
        let body_w = (frame.w - 2. * pad).max(1.);
        let n = rows.max(1) as f32;
        let max_h = ((frame.h - head - pad * 1.55).max(1.) / n).min(self.px(25.));
        let size = self.behavior.typography.terminal_size.clamp(12., 17.);
        let mut style = Style {
            font: self.f.term,
            px: self.px(size).min(max_h * 0.78),
            color: c.fg,
            tracking: 0.,
        };
        let base = self.fonts.measure_as_is(style, "M").max(1.);
        style.px *= (body_w / (base * 32.)).min(1.);
        let cw = self.fonts.measure_as_is(style, "M").max(1.);
        let ch = max_h.min((style.px * 1.6).ceil());
        self.terminal_workspace.cell = (cw, ch, style.px);
        Rect::new(area.x + pad, area.y + head + pad * 0.78, body_w, ch * n)
    }

    pub(super) fn trial_cell(&self, body: Rect, row: usize, col: usize) -> Rect {
        let (cw, ch, _) = self.terminal_workspace.cell;
        Rect::new(body.x + col as f32 * cw, body.y + row as f32 * ch, cw, ch)
    }

    pub(super) fn trial_text(
        &mut self,
        scene: &mut Scene,
        body: Rect,
        row: usize,
        col: usize,
        text: &str,
        color: Color,
    ) {
        let cell = self.trial_cell(body, row, col);
        if cell.bottom() > body.bottom() + 0.5 {
            return;
        }
        self.start_word(
            scene,
            Rect::new(cell.x, cell.y, body.right() - cell.x, cell.h),
            Style {
                font: self.f.term,
                px: self.terminal_workspace.cell.2,
                tracking: 0.,
                color,
            },
            text,
            0.,
        );
    }

    pub(super) fn trial_buttons(
        &mut self,
        scene: &mut Scene,
        area: Rect,
        _body: Rect,
        actions: &[(&str, Hit, bool)],
        note: &str,
    ) {
        let compact = area.h < self.px(300.);
        let gap = self.px(if compact { 5. } else { 8. });
        let bh = self.px(if compact { 25. } else { 30. });
        let mut x = area.x;
        let mut y = self.terminal_workspace.screen.unwrap().bottom() + gap;
        let style = self.start_bold();
        for &(text, hit, selected) in actions {
            let w = (self.fonts.measure_as_is(style, text)
                + self.px(if compact { 14. } else { 20. }))
            .min(area.w);
            if x + w > area.right() + 0.5 {
                x = area.x;
                y += bh + gap;
            }
            let r = Rect::new(x, y, w, bh);
            scene.outline(r, self.px(1.), fade(self.theme.ink, 0.35));
            self.start_button(scene, r, text, hit, selected, None);
            x += w + gap;
        }
        let dim = self.start_dim();
        y += bh + gap;
        let lh = (dim.px * 1.43).ceil();
        for line in crate::reader::wrap(&self.fonts, dim, note, area.w) {
            if y + lh > area.bottom() + 1. {
                break;
            }
            self.start_word(scene, Rect::new(area.x, y, area.w, lh), dim, &line, 0.);
            y += lh;
        }
    }
}
