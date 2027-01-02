//! A pinned, interactive terminal and the controls that affect it.
//! The preview's position, motion and focus are local to the inspector.
use super::*;
use crate::cursor_terminal::{Preview, LAST_COLUMN};
use std::time::Instant;

pub(crate) struct CursorStudio {
    pub(super) terminal: Preview,
    pub(super) inactive: bool,
    pub(crate) column: usize,
    pub(crate) bounds: Option<Rect>,
    since: Option<Instant>,
    replay: bool,
}

impl Default for CursorStudio {
    fn default() -> Self {
        Self {
            terminal: Preview::default(),
            inactive: false,
            column: 4,
            bounds: None,
            since: None,
            replay: false,
        }
    }
}

impl Slider {
    // Normalized increments must reach the next stored value on every press.
    pub(crate) fn cursor_step(self) -> Option<f32> {
        Some(match self {
            Self::CurWeight => 0.1,
            Self::CurHdrGain => 0.025,
            Self::BlinkPeriod => 0.005,
            Self::Smear | Self::CurGlow => 0.01,
            _ => return None,
        })
    }
}

impl CursorShapePref {
    pub(super) fn caption(self) -> &'static str {
        match self {
            Self::Shell => "Auto",
            Self::Block => "Block",
            Self::Beam => "Bar",
            Self::Underline => "Underline",
        }
    }
}

impl Blink {
    pub(super) fn caption(self) -> &'static str {
        match self {
            Self::Never => "Never",
            Self::AfterIdle => "After typing",
            Self::Always => "Always",
        }
    }
}

impl CursorColor {
    pub(super) fn caption(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Signal => "Accent",
            Self::Tab => "Tab color",
        }
    }
}

fn alternate_column(column: usize) -> usize {
    if column <= LAST_COLUMN / 2 {
        14
    } else {
        4
    }
}

impl App {
    pub(super) fn set_cursor_focus(&mut self, active: bool) {
        let sample = &mut self.studio.cursor;
        sample.inactive = !active;
        sample.since = Some(crate::clock::now());
        sample.replay = false;
        self.dirty = true;
    }

    pub(super) fn show_cursor_change(&mut self, movement: bool) {
        self.set_cursor_focus(true);
        self.studio.cursor.replay = movement && !self.motion.reduced();
    }

    pub(super) fn move_cursor_sample(&mut self, column: usize) {
        self.set_cursor_focus(true);
        self.studio.cursor.column = column.min(LAST_COLUMN);
        self.settings_focus = self
            .settings_hits
            .iter()
            .position(|(_, h)| *h == Hit::CursorSample);
    }

    pub(super) fn cursor_sample_key(&mut self, key: &winit::keyboard::Key) -> bool {
        use winit::keyboard::{Key, NamedKey::*};
        let column = self.studio.cursor.column;
        self.move_cursor_sample(match key {
            Key::Named(ArrowLeft) => column.saturating_sub(1),
            Key::Named(ArrowRight) => column + 1,
            Key::Named(Home) => 0,
            Key::Named(End) => LAST_COLUMN,
            Key::Named(Enter | Space) => alternate_column(column),
            _ => return false,
        });
        true
    }

    pub(super) fn draw_cursor_sample(&mut self, scene: &mut Scene, r: Rect) -> f32 {
        let tight = r.h < self.px(320.0);
        let height = self.cursor_terminal_height() + self.px(if tight { 12.0 } else { 34.0 });
        let line = self.px(30.0).max(self.label().px * 1.9);
        let head = if tight {
            line + self.px(6.0)
        } else {
            line + self.px(22.0)
        };
        if r.h < height + head + self.px(76.0) || r.w < self.px(64.0) {
            self.studio.cursor.bounds = None;
            return r.y;
        }
        let mut sample = std::mem::take(&mut self.studio.cursor);
        let since = sample.since.get_or_insert_with(crate::clock::now);
        if sample.replay {
            // Establish the new motion at rest once, then make a single move.
            let elapsed = crate::clock::since(*since).as_millis() as u64;
            if elapsed >= 140 {
                sample.column = alternate_column(sample.column);
                *since = crate::clock::now();
                sample.replay = false;
            } else {
                self.want_beat(140 - elapsed);
            }
        }
        let label = self.label_strong();
        let toggle = (self.fonts.measure(label, "Inactive") * 2.0 + self.px(52.0)).min(r.w);
        let bar = Rect::new(r.right() - toggle, r.y + (head - line) * 0.5, toggle, line);
        let title = "Terminal";
        let title_w = self.fonts.measure(label, title);
        if bar.x - r.x > title_w + self.px(12.0) {
            let baseline = bar.y + line * 0.5 + label.px * 0.35;
            self.fonts.draw(scene, label, r.x, baseline, title);
            let help = Style {
                color: fade(label.color, 0.72),
                tracking: 0.0,
                ..self.label()
            };
            let x = r.x + title_w + self.px(16.0);
            for msg in ["Click to move or use ← →", "Click to move"] {
                if x + self.fonts.measure(help, msg) + self.px(8.0) <= bar.x {
                    self.fonts.draw(scene, help, x, baseline, msg);
                    break;
                }
            }
        }
        self.cursor_segments(
            scene,
            bar,
            0,
            &[
                ("Active".into(), Hit::CursorFocus(true), !sample.inactive),
                ("Inactive".into(), Hit::CursorFocus(false), sample.inactive),
            ],
            2,
        );
        let outer = Rect::new(r.x, r.y + head, r.w, height);
        let inset = self.px(16.0).min(r.w * 0.06);
        let inner = Rect::new(r.x + inset, outer.y, r.w - 2.0 * inset, height);
        let paper = self
            .tabs
            .get(self.active)
            .and_then(|t| t.look.bg)
            .unwrap_or_else(|| self.paper());
        scene.rect(outer, paper);
        sample.bounds = Some(self.draw_cursor_terminal(
            scene,
            inner,
            &mut sample.terminal,
            !sample.inactive,
            sample.column,
            *since,
        ));
        scene.outline(outer, self.px(1.0), fade(label.color, 0.35));
        self.settings_hits.push((outer, Hit::CursorSample));
        self.studio.cursor = sample;
        outer.bottom()
    }

    /// One catalogue feeds search, accessibility, and painting. A dependent
    /// slider stays indexed even when its parent currently makes it irrelevant.
    pub(super) fn cursor_settings(&self) -> Vec<(String, Control)> {
        let c = &self.cursor;
        let slider = |kind, text| Control::Slider(kind, self.slider_value(kind), text);
        use Control::Choice;
        vec![
            (
                "Shape".into(),
                Choice(
                    [
                        CursorShapePref::Shell,
                        CursorShapePref::Block,
                        CursorShapePref::Beam,
                        CursorShapePref::Underline,
                    ]
                    .map(|s| (s.caption().into(), Hit::CurShape(s), c.shape == s))
                    .into(),
                ),
            ),
            (
                "Thickness".into(),
                slider(Slider::CurWeight, format!("{} px", c.weight)),
            ),
            (
                "Color".into(),
                Choice(
                    [CursorColor::Theme, CursorColor::Signal, CursorColor::Tab]
                        .map(|s| (s.caption().into(), Hit::CurColor(s), c.color == s))
                        .into(),
                ),
            ),
            (
                "Glow".into(),
                slider(Slider::CurGlow, format!("{:.0}%", c.glow * 100.0)),
            ),
            (
                "HDR brightness".into(),
                slider(Slider::CurHdrGain, format!("{:.2}×", c.hdr_gain)),
            ),
            (
                "Movement".into(),
                Choice(
                    [
                        CursorMotion::Jump,
                        CursorMotion::Glide,
                        CursorMotion::Comet,
                        CursorMotion::Smear,
                    ]
                    .map(|m| (format!("{m:?}"), Hit::CurMotion(m), c.motion == m))
                    .into(),
                ),
            ),
            (
                "Smear trail length".into(),
                slider(Slider::Smear, format!("{:.0}%", c.smear * 100.0)),
            ),
            (
                "Blink".into(),
                Choice(
                    [Blink::Never, Blink::AfterIdle, Blink::Always]
                        .map(|b| (b.caption().into(), Hit::CurBlink(b), c.blink == b))
                        .into(),
                ),
            ),
            (
                "Blink cycle".into(),
                slider(Slider::BlinkPeriod, format!("{} ms", c.period)),
            ),
            (
                "When inactive".into(),
                Choice(vec![
                    ("Hollow".into(), Hit::CurHollow(true), c.hollow_unfocused),
                    ("Hidden".into(), Hit::CurHollow(false), !c.hollow_unfocused),
                ]),
            ),
            (
                "Pointer while typing".into(),
                Choice(vec![
                    ("Hide".into(), Hit::CurHide(true), c.hide_while_typing),
                    (
                        "Keep visible".into(),
                        Hit::CurHide(false),
                        !c.hide_while_typing,
                    ),
                ]),
            ),
        ]
    }

    fn cursor_segments(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        index: usize,
        items: &[(String, Hit, bool)],
        cols: usize,
    ) {
        let ink = self.theme.ink;
        let accent = self.studio_accent();
        let edge = self.px(1.0);
        for (i, (title, hit, selected)) in items.iter().enumerate() {
            let col = i % cols;
            let n = cols.min(items.len() - i / cols * cols);
            let left = r.x + (r.w * col as f32 / n as f32).round();
            let right = r.x + (r.w * (col + 1) as f32 / n as f32).round();
            let rect = Rect::new(
                left,
                r.y + (i / cols) as f32 * (r.h + edge * 3.0),
                right - left,
                r.h,
            );
            let hot = self.studio_hover(scene, rect, hover_key("cursor-options", index * 8 + i));
            let fg = if *selected {
                scene.rect(rect, accent);
                self.on_fill(accent)
            } else {
                scene.rect(rect, fade(ink, 0.035 + hot * 0.075));
                scene.outline(rect, edge, fade(ink, 0.20 + hot * 0.25));
                ink
            };
            let style = Style {
                color: fg,
                tracking: 0.0,
                ..self.label_strong()
            };
            let text = self.fit(style, title, (rect.w - self.px(6.0)).max(1.0));
            let text_w = self.fonts.measure(style, &text);
            let dot = match hit {
                Hit::CurColor(CursorColor::Theme) => Some(self.preview_theme_cursor()),
                Hit::CurColor(CursorColor::Signal) => Some(self.surface.signal),
                Hit::CurColor(CursorColor::Tab) => Some(
                    self.tabs
                        .get(self.active)
                        .and_then(|t| t.look.signal)
                        .unwrap_or(self.surface.signal),
                ),
                _ => None,
            };
            let mut x = rect.x + (rect.w - text_w) * 0.5;
            if let Some(color) = dot.filter(|_| rect.w - text_w >= self.px(32.0)) {
                let d = self.px(10.0);
                let spot = Rect::new(x - self.px(9.0), rect.y + (rect.h - d) * 0.5, d, d);
                scene.rect(spot, color);
                scene.outline(spot, edge, fade(fg, 0.6));
                x += self.px(9.0);
            }
            self.fonts.draw(
                scene,
                style,
                x,
                rect.y + rect.h * 0.5 + style.px * 0.34,
                &text,
            );
            self.settings_hits.push((rect, *hit));
        }
    }

    fn cursor_row_visible(&self, control: &Control) -> bool {
        match control {
            Control::Slider(Slider::CurWeight, ..) => matches!(
                self.cursor.shape,
                CursorShapePref::Beam | CursorShapePref::Underline
            ),
            Control::Slider(Slider::Smear, ..) => self.cursor.motion == CursorMotion::Smear,
            Control::Slider(Slider::BlinkPeriod, ..) => self.cursor.blink != Blink::Never,
            _ => true,
        }
    }

    pub(super) fn draw_cursor_settings(
        &mut self,
        scene: &mut Scene,
        p: &mut SettingsPane,
        area: Rect,
    ) -> f32 {
        let two = area.w >= self.px(720.0);
        let gap = self.px(36.0);
        let width = if two {
            ((area.w - gap) * 0.5).floor()
        } else {
            area.w
        };
        let heading = Style {
            font: self.f.strong,
            ..self.ui()
        };
        let value = Style {
            tracking: 0.0,
            color: self.studio_accent(),
            ..self.label_strong()
        };
        let help = Style {
            tracking: 0.0,
            color: fade(self.theme.ink, 0.7),
            ..self.label()
        };
        let section_h = self.px(24.0).max(heading.px * 1.65);
        let line = self.px(34.0).max(value.px * 2.2);
        let mut x = area.x;
        let mut y = area.y;
        let mut bottom = y;
        let mut rows = self.cursor_settings().into_iter().enumerate().peekable();
        while let Some((i, (title, control))) = rows.next() {
            let row = i + 1; // The catalogue starts with the Look tab strip.
            let first = match &control {
                Control::Choice(items) => items.first().map(|(_, hit, _)| *hit),
                _ => None,
            };
            if two && matches!(first, Some(Hit::CurMotion(_))) {
                x += width + gap;
                y = area.y;
            }
            if !self.cursor_row_visible(&control) {
                continue;
            }
            // Search for an unavailable slider reveals the controlling choice.
            let target = (p.section, LOOK_CURSOR, row);
            let next_hidden = rows
                .peek()
                .is_some_and(|(_, (_, next))| !self.cursor_row_visible(next));
            if self.settings_target == Some(target)
                || (next_hidden && self.settings_target == Some((p.section, LOOK_CURSOR, row + 1)))
            {
                p.scroll = (y - area.y).max(0.0);
                self.settings_target = None;
                self.settings_highlight = Some((p.section, LOOK_CURSOR, row, crate::clock::now()));
                self.dirty = true;
            }
            if self.settings_highlight.is_some_and(|(s, t, i, at)| {
                (s, t, i) == target && crate::clock::since(at).as_secs_f32() < 3.0
            }) {
                scene.vline(
                    x - self.px(8.0),
                    y,
                    section_h + line,
                    self.px(3.0),
                    self.studio_accent(),
                );
                self.want_beat(150);
            }
            let base = y + heading.px;
            let note = match &control {
                Control::Slider(_, _, text) => Some((value, text.as_str())),
                _ => match first {
                    Some(Hit::CurShape(_)) if self.cursor.shape == CursorShapePref::Shell => {
                        Some((help, "Auto follows the program"))
                    }
                    Some(Hit::CurBlink(_))
                        if self.motion.reduced() && self.cursor.blink != Blink::Never =>
                    {
                        Some((help, "Steady with Reduce Motion"))
                    }
                    Some(Hit::CurMotion(_)) if self.motion.reduced() => {
                        Some((help, "Reduce Motion is on"))
                    }
                    _ => None,
                },
            };
            let mut room = width;
            if let Some((style, note)) = note {
                let w = self.fonts.measure(style, note);
                if w + self.px(12.0) + self.fonts.measure(heading, &title) <= width
                    || matches!(control, Control::Slider(..))
                {
                    room = (width - w - self.px(8.0)).max(1.0);
                    self.fonts
                        .draw(scene, style, (x + width - w).max(x), base, note);
                }
            }
            let title = self.fit(heading, &title, room);
            self.fonts.draw(scene, heading, x, base, &title);
            y += section_h;
            match control {
                Control::Slider(kind, v, text) => {
                    self.studio_slider(
                        scene,
                        Rect::new(x, y, width, self.px(32.0)),
                        kind,
                        v,
                        &text,
                    );
                    y += self.px(32.0);
                }
                Control::Choice(items) => {
                    let min = items
                        .iter()
                        .map(|(t, _, _)| self.fonts.measure(value, t))
                        .fold(0.0, f32::max)
                        + self.px(16.0);
                    let cols = if width >= min * items.len() as f32 {
                        items.len()
                    } else if items.len() == 4 && width >= min * 2.0 {
                        2
                    } else {
                        1
                    };
                    self.cursor_segments(scene, Rect::new(x, y, width, line), row, &items, cols);
                    let n = items.len().div_ceil(cols);
                    y += line * n as f32 + self.px(3.0) * (n - 1) as f32;
                }
                _ => unreachable!(),
            }
            bottom = bottom.max(y);
            y += self.px(16.0);
        }
        bottom
    }
}
