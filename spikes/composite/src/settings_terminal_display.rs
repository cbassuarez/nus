//! In-memory output and program color samples. No shell, event injection or theme changes.
use super::*;
use crate::anim::Motion;
use crate::scrolling::{Easing, Trip};
use crate::theme_edit::{from_rgb, to_rgb};
use nus_render::policy::{contrast, ensure_contrast, luminance};
use nus_render::theme::hex;

const LENGTHS: [u32; 3] = [50, 86, 230];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Length(u32),
    Toggle,
    Up,
    Down,
    Page,
    Request,
    Apply,
    Advance,
}

impl Action {
    pub fn label(self) -> String {
        match self {
            Self::Length(n) => return format!("Preview {n} output lines"),
            Self::Toggle => "Fold or expand the sample command",
            Self::Up => "Scroll the sample up one wheel tick",
            Self::Down => "Scroll the sample down one wheel tick",
            Self::Page => "Scroll the sample up one page",
            Self::Request => "Send or clear sample shell colors",
            Self::Apply => "Apply colors to the sample window",
            Self::Advance => "Advance the sample job",
        }
        .into()
    }

    fn hit(self) -> Hit {
        Hit::Terminal(super::Action::Display(self))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct State {
    length: u32,
    manual: Option<bool>,
    visible: u32,
    offset: f32,
    cell_height: f32,
    trip: Option<Trip>,
    requested: bool,
    applied: bool,
    progress: u8,
}

impl Default for State {
    fn default() -> Self {
        Self {
            length: 86,
            manual: None,
            visible: 7,
            offset: 0.,
            cell_height: 1.,
            trip: None,
            requested: false,
            applied: false,
            progress: 64,
        }
    }
}

impl State {
    pub(super) fn states(&self, out: &mut Vec<(Hit, bool)>) {
        out.extend(LENGTHS.map(|n| (Action::Length(n).hit(), n == self.length)));
        out.push((Action::Request.hit(), self.requested));
    }

    fn folded(&self, b: &Behavior) -> bool {
        b.shell_integration
            && self
                .manual
                .unwrap_or(b.fold_over > 0 && self.length > b.fold_over)
    }

    fn whole_window(&self, mode: ShellColours) -> bool {
        self.requested
            && (mode == ShellColours::Always || mode == ShellColours::Chip && self.applied)
    }

    fn reset_block(&mut self) {
        self.manual = None;
        self.offset = 0.;
        self.trip = None;
    }

    fn position(&self, easing: Easing) -> f32 {
        self.trip.map_or(self.offset, |trip| trip.at(easing))
    }

    // Match scroll_shell: accumulate detents against the destination while
    // starting each new trip from the current visual position.
    fn scroll(&mut self, delta: f32, easing: Easing, motion: &Motion) -> bool {
        let from = self.position(easing);
        let to = (self.offset + delta).clamp(0., self.length.saturating_sub(self.visible) as f32);
        if to == self.offset || !to.is_finite() {
            return false;
        }
        self.offset = to;
        let dur = motion.dur((70. + (to - from).abs() * 7.).clamp(90., 320.));
        self.trip = (from != to && dur > 0. && easing != Easing::Instant).then(|| Trip {
            from,
            to,
            start: crate::clock::now(),
            dur,
        });
        true
    }

    fn act(&mut self, a: Action, b: &Behavior, motion: &Motion) {
        match a {
            Action::Length(n) if LENGTHS.contains(&n) => {
                self.length = n;
                self.reset_block();
            }
            Action::Length(_) => {}
            Action::Toggle => {
                self.manual = Some(!self.folded(b));
                self.trip = None;
            }
            Action::Up | Action::Down | Action::Page => {
                if !self.folded(b) {
                    let tick = b.wheel_lines as f32;
                    let delta = match a {
                        Action::Page => self.visible as f32,
                        Action::Up => tick,
                        _ => -tick,
                    };
                    self.scroll(delta, b.scroll_easing, motion);
                }
            }
            Action::Request => {
                self.requested = !self.requested;
                self.applied = false;
            }
            Action::Apply => self.applied = self.requested && b.shell_colours == ShellColours::Chip,
            Action::Advance => {
                self.progress = if self.progress >= 100 {
                    12
                } else {
                    (self.progress + 18).min(100)
                }
            }
        }
    }
}

impl App {
    pub(super) fn display_trial_action(&mut self, a: Action) {
        self.terminal_workspace
            .display
            .act(a, &self.behavior, &self.motion);
        self.dirty = true;
    }

    pub(super) fn display_wheel(&mut self, delta: winit::event::MouseScrollDelta) -> bool {
        use winit::event::MouseScrollDelta;
        let d = &mut self.terminal_workspace.display;
        if d.folded(&self.behavior) {
            return false;
        }
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * self.behavior.wheel_lines as f32,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / d.cell_height,
        };
        let moved = d.scroll(lines, self.behavior.scroll_easing, &self.motion);
        self.dirty |= moved;
        moved
    }

    pub(super) fn display_changed(&mut self, hit: Hit) {
        let d = &mut self.terminal_workspace.display;
        match hit {
            Hit::ShellInt(_) | Hit::FoldOver(_) => d.reset_block(),
            Hit::ScrollEasing(_) | Hit::WheelLines(_) => {
                d.reset_block();
                d.manual = Some(false);
                let (lines, easing) = match hit {
                    Hit::WheelLines(n) => (n, self.behavior.scroll_easing),
                    Hit::ScrollEasing(curve) => (d.visible, curve),
                    _ => unreachable!(),
                };
                d.scroll(lines as f32, easing, &self.motion);
            }
            Hit::ShellColours(_) => {
                d.requested = true;
                d.applied = false;
            }
            _ => {}
        }
    }

    pub(super) fn draw_display_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        if self.terminal_workspace.group == Group::Output {
            self.output_trial(scene, area)
        } else {
            self.color_trial(scene, area)
        }
    }

    fn output_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        const FILES: [&str; 8] = [
            "piano.wav",
            "bells.wav",
            "room.wav",
            "cello.wav",
            "synth.wav",
            "bass.wav",
            "drums.wav",
            "tape.wav",
        ];
        let rows = if area.h >= self.px(400.) {
            10
        } else if area.h >= self.px(300.) {
            7
        } else {
            4
        };
        let body = self.trial_window(scene, area, "render · zsh", rows);
        let c = self.trial_colors();
        let lamps = self.behavior.shell_integration && self.behavior.blocks;
        let folded = self.terminal_workspace.display.folded(&self.behavior);
        let cell = self.trial_cell(body, 0, 0);
        let visible = rows - if rows == 4 { 2 } else { 3 };
        let d = &mut self.terminal_workspace.display;
        d.visible = visible as u32;
        let n = d.length;
        d.offset = d.offset.min(n.saturating_sub(d.visible) as f32);
        d.cell_height = cell.h.max(1.);
        if d.trip.is_some_and(|trip| trip.done()) {
            d.trip = None;
        }
        if d.trip.is_some() {
            self.dirty = true;
        }
        let offset = (d.position(self.behavior.scroll_easing).round() as u32)
            .min(n.saturating_sub(d.visible));
        let first = n - offset - d.visible + 1;
        let last = n - offset;
        if lamps {
            let r = Rect::new(cell.x, cell.y, cell.w * 2., cell.h);
            let size = (cell.h * 0.39).min(cell.w);
            scene.push(nus_render::Instance::rounded(
                Rect::new(
                    r.x + (r.w - size) * 0.5,
                    r.y + (r.h - size) * 0.5,
                    size,
                    size,
                ),
                size * 0.5,
                c.green,
            ));
            self.settings_hits.push((r, Action::Toggle.hit()));
        }
        let col = if lamps { 2 } else { 0 };
        let path = if body.w >= cell.w * 28. {
            "~/studio $ "
        } else {
            "$ "
        };
        self.trial_text(scene, body, 0, col, path, c.cyan);
        let command = if self.behavior.shell_integration && self.behavior.highlight {
            c.green
        } else {
            c.fg
        };
        self.trial_text(scene, body, 0, col + path.len(), "npm", command);
        self.trial_text(scene, body, 0, col + path.len() + 4, "run render", c.fg);

        if folded {
            let r = self.trial_cell(body, 1, 0);
            scene.rect(Rect::new(r.x, r.y, body.w, r.h), fade(c.cyan, 0.12));
            self.trial_text(scene, body, 1, 0, &format!("+  {n} lines hidden"), c.cyan);
            // The inline summary is the same operation as the expand button.
            self.settings_hits
                .push((Rect::new(r.x, r.y, body.w, r.h), Action::Toggle.hit()));
        } else {
            let wide = body.w >= cell.w * 35.;
            for (i, number) in (first..=last).enumerate() {
                self.trial_text(scene, body, i + 1, 0, &format!("{number:03}"), c.dim);
                self.trial_text(scene, body, i + 1, 5, "ok", c.green);
                self.trial_text(
                    scene,
                    body,
                    i + 1,
                    9,
                    FILES[(number - 1) as usize % FILES.len()],
                    c.fg,
                );
                let ms = 308 + 11 * number;
                self.trial_text(
                    scene,
                    body,
                    i + 1,
                    if wide { 25 } else { 20 },
                    &format!("{ms:4} ms"),
                    c.dim,
                );
            }
        }
        if rows > 4 {
            let status = if folded {
                "Finished in 3.6 s".to_owned()
            } else {
                format!("Showing {first}–{last} of {n}")
            };
            self.trial_text(scene, body, rows - 2, 0, &status, c.dim);
        }
        // The sample lengths are independent of the saved folding threshold.
        let line = self.trial_cell(body, rows - 1, 0);
        let width = body.w / 3.;
        for (i, len) in LENGTHS.into_iter().enumerate() {
            let r = Rect::new(body.x + i as f32 * width, line.y, width, line.h);
            let on = len == n;
            if on || r.contains(self.mouse.0, self.mouse.1) {
                scene.rect(r, if on { c.cyan } else { fade(c.cyan, 0.15) });
            }
            let label = if width >= cell.w * 10. {
                format!("{len} lines")
            } else {
                len.to_string()
            };
            self.start_word(
                scene,
                r,
                Style {
                    font: self.f.term,
                    px: (line.h * 0.66).min(self.px(14.)),
                    tracking: 0.,
                    color: if on { c.bg } else { c.fg },
                },
                &label,
                0.5,
            );
            self.settings_hits.push((r, Action::Length(len).hit()));
        }
        let mut actions = Vec::with_capacity(4);
        if folded {
            actions.push(("Expand block", Action::Toggle.hit(), false));
        } else {
            if offset < n - visible as u32 {
                actions.push(("Tick up", Action::Up.hit(), false));
                actions.push(("Page up", Action::Page.hit(), false));
            }
            if offset > 0 {
                actions.push(("Tick down", Action::Down.hit(), false));
            }
            if lamps && (rows > 4 || actions.len() < 3) {
                actions.push(("Fold", Action::Toggle.hit(), false));
            }
        }
        let note = if folded {
            format!("{n} lines collapsed. Expand to scroll.")
        } else {
            format!(
                "{} {} per tick · {}k lines in new shells",
                self.behavior.wheel_lines,
                if self.behavior.wheel_lines == 1 {
                    "line"
                } else {
                    "lines"
                },
                self.behavior.scrollback / 1000
            )
        };
        self.trial_buttons(scene, area, body, &actions, &note);
        if folded {
            note
        } else {
            format!("Lines {first} to {last} of {n}. {note}")
        }
    }

    fn color_trial(&mut self, scene: &mut Scene, area: Rect) -> String {
        let d = self.terminal_workspace.display;
        let mode = self.behavior.shell_colours;
        let whole = d.whole_window(mode);
        let offer = d.requested && mode == ShellColours::Chip && !whole;
        let title = if whole {
            "Colors · sample window"
        } else if d.requested {
            "Colors · pane only"
        } else {
            "Program colors"
        };
        let rows = if area.h >= self.px(360.) {
            8
        } else if area.h >= self.px(300.) {
            6
        } else {
            4
        };
        let body = self.trial_window(scene, area, title, rows);
        let cell = self.trial_cell(body, 0, 0);
        let bg = if d.requested {
            hex(0x392337)
        } else {
            self.theme.paper
        };
        let fg = if d.requested {
            hex(0xffddbe)
        } else {
            self.theme.ink
        };
        let ink = ensure_contrast(fg, bg, 4.5);
        let accent = ensure_contrast(if d.requested { fg } else { self.surface.signal }, bg, 3.);
        let sidebar = if body.w >= cell.w * 42. { 6 } else { 4 };
        let split = self.trial_cell(body, 0, sidebar).x;
        let side_bg = if whole {
            surface::mix(bg, fg, 0.12)
        } else {
            surface::mix(self.theme.paper, self.theme.ink, 0.10)
        };
        scene.rect(body, bg);
        scene.rect(Rect::new(body.x, body.y, split - body.x, body.h), side_bg);
        let side_ink = ensure_contrast(if whole { fg } else { self.theme.ink }, side_bg, 4.5);
        self.trial_text(scene, body, 0, 0, "mix", side_ink);
        let progress = d.progress as f32 / 100.;
        let thickness = self.px(2.);
        scene.hline(
            split,
            body.y,
            (body.right() - split) * progress,
            thickness,
            accent,
        );
        if self.behavior.progress_sidebar {
            scene.hline(
                body.x,
                cell.bottom() - thickness,
                (split - body.x) * progress,
                thickness,
                side_ink,
            );
        }
        if cfg!(windows) && self.behavior.progress_taskbar {
            self.trial_text(scene, body, rows - 1, 0, "nus", side_ink);
            scene.hline(
                body.x,
                body.bottom() - thickness,
                (split - body.x) * progress,
                thickness,
                side_ink,
            );
        }
        let policy = self.pane_policy("", &None);
        let cols = (body.w / cell.w.max(1.)) as usize;
        let left = sidebar + 1;
        let ratio = cols.saturating_sub(7).max(left + 2);
        let right = (left + ratio) / 2;
        let wide = right - left >= 13;
        // Keep a dim foreground in the first two rows even on paper themes.
        // These are program-supplied colors, before the user's terminal policy.
        let queue = if luminance(bg) > 0.18 {
            0xb1bfca
        } else {
            0x435c71
        };
        let samples = [
            (queue, "Render queue", "Queue"),
            (0x8b5978, "12 warnings", "Warn"),
            (0x63cfc5, "Ready", "Ready"),
            (0xd8b28b, "studio/mix", "Mix"),
        ];
        self.trial_text(
            scene,
            body,
            0,
            left,
            if wide { "Original" } else { "Sent" },
            ink,
        );
        self.trial_text(
            scene,
            body,
            0,
            right,
            if wide { "With NUS" } else { "NUS" },
            ink,
        );
        self.trial_text(scene, body, 0, ratio, "Ratio", ink);
        let mut ratios = Vec::new();
        for (i, (rgb, long, short)) in samples.into_iter().take(rows - 2).enumerate() {
            let text = if wide { long } else { short };
            let sent = hex(rgb);
            let placed = policy.place(to_rgb(sent), false, &self.theme.ansi);
            let adjusted = ensure_contrast(from_rgb(placed), bg, policy.min_contrast);
            let number = format!("{:.2}", contrast(adjusted, bg));
            self.trial_text(scene, body, i + 1, left, text, sent);
            self.trial_text(scene, body, i + 1, right, text, adjusted);
            self.trial_text(scene, body, i + 1, ratio, &format!("{number}:1"), ink);
            ratios.push(number);
        }
        if rows == 8 {
            let strip = self.trial_cell(body, 5, left);
            let each = (body.right() - strip.x) / 16.;
            for (i, color) in self.theme.ansi.iter().enumerate() {
                let x = (strip.x + i as f32 * each).round();
                let end = (strip.x + (i + 1) as f32 * each).round();
                scene.rect(
                    Rect::new(x, strip.y + strip.h * 0.25, end - x, strip.h * 0.5),
                    from_rgb(*color),
                );
            }
            self.trial_text(scene, body, 6, left, "$ npm run render", ink);
        }
        self.trial_text(
            scene,
            body,
            rows - 1,
            left,
            &format!("Mixdown  {}%", d.progress),
            ink,
        );
        let mut actions = vec![
            (
                if d.requested {
                    "Clear colors"
                } else {
                    "Send colors"
                },
                Action::Request.hit(),
                d.requested,
            ),
            ("Advance job", Action::Advance.hit(), false),
        ];
        if offer {
            let apply = if area.w < self.px(365.) {
                "Apply"
            } else {
                "Apply to sample"
            };
            actions.push((apply, Action::Apply.hit(), false));
        }
        let note = if whole {
            "The sample window follows the pane colors."
        } else if offer {
            "The pane changed. Try the offer to update the sample window."
        } else if d.requested {
            "The pane changed. The sidebar kept its own colors."
        } else if self.behavior.progress_sidebar {
            "Progress appears on the pane edge and in the sidebar."
        } else {
            "Progress appears only on the pane edge."
        };
        self.trial_buttons(scene, area, body, &actions, note);
        format!(
            "Contrast ratios {}. Job at {}%. {note}",
            ratios.join(", "),
            d.progress
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motion() -> Motion {
        Motion {
            reduce: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn strict_threshold_and_manual_fold_do_not_depend_on_lamps() {
        let mut d = State::default();
        let mut b = Behavior::default();
        b.fold_over = 50;
        b.blocks = false;
        d.act(Action::Length(50), &b, &motion());
        assert!(!d.folded(&b));
        d.act(Action::Length(86), &b, &motion());
        assert!(d.folded(&b));
        d.act(Action::Up, &b, &motion());
        assert_eq!(d.offset, 0.);
        d.act(Action::Toggle, &b, &motion());
        assert!(!d.folded(&b));
        d.act(Action::Length(230), &b, &motion());
        assert!(d.folded(&b));
        b.shell_integration = false;
        assert!(!d.folded(&b));
    }

    #[test]
    fn sample_scroll_clamps_and_keeps_subcell_trackpad_deltas() {
        let mut d = State::default();
        let mut b = Behavior::default();
        b.wheel_lines = 5;
        assert!(!d.scroll(-1., Easing::Cubic, &motion()));
        d.act(Action::Up, &b, &motion());
        assert_eq!(d.offset, 5.);
        assert!(d.trip.is_none());
        d.act(Action::Down, &b, &motion());
        assert_eq!(d.offset, 0.);
        for _ in 0..4 {
            assert!(d.scroll(0.25, Easing::Instant, &motion()));
        }
        assert_eq!(d.offset, 1.);
        d.scroll(1000., Easing::Instant, &motion());
        assert_eq!(d.offset, (d.length - d.visible) as f32);
        assert!(!d.scroll(1., Easing::Instant, &motion()));
    }

    #[test]
    fn ticks_during_a_trip_extend_the_goal_instead_of_losing_distance() {
        let mut d = State::default();
        let motion = Motion {
            reduce: Some(false),
            ..Default::default()
        };
        for _ in 0..3 {
            assert!(d.scroll(3., Easing::Cubic, &motion));
        }
        assert_eq!(d.trip.unwrap().to, 9.);
        assert!(d.scroll(-3., Easing::Instant, &motion));
        assert!(d.trip.is_none());
        assert_eq!(d.offset, 6.);
    }

    #[test]
    fn request_scope_and_progress_stay_inside_sample() {
        let mut d = State::default();
        let b = Behavior::default();
        d.act(Action::Request, &b, &motion());
        assert!(d.requested);
        assert!(d.whole_window(ShellColours::Always));
        assert!(!d.whole_window(ShellColours::Chip));
        d.act(Action::Apply, &b, &motion());
        assert!(d.whole_window(ShellColours::Chip));
        assert!(!d.whole_window(ShellColours::PaneOnly));
        d.act(Action::Request, &b, &motion());
        assert!(!d.whole_window(ShellColours::Always));
        for n in [82, 100, 12] {
            d.act(Action::Advance, &b, &motion());
            assert_eq!(d.progress, n);
        }
        for action in [
            Action::Length(50),
            Action::Toggle,
            Action::Page,
            Action::Up,
            Action::Down,
            Action::Advance,
            Action::Apply,
            Action::Request,
        ] {
            assert!(!action.hit().saves_setting());
        }
    }
}
