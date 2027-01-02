//! The same specimens appear in the workspace and in both columns of Compare.
//! Only the preview face changes. No preview mutates a pane or its preferences.
use super::*;
use nus_render::{FontId, FontSystem, GridRenderer, Instance};
use std::time::Instant;
use unicode_width::UnicodeWidthChar;

/// Use the note editor's word breaks, including long tokens and explicit
/// blank lines. Tracked samples must keep their original case.
fn lines(fonts: &FontSystem, style: Style, text: &str, width: f32, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if out.len() >= limit {
            break;
        }
        let chars: Vec<char> = line.chars().collect();
        let widths: Vec<f32> = fonts
            .stops(style, line)
            .windows(2)
            .map(|p| p[1] - p[0])
            .collect();
        for (a, b) in crate::note_layout::wrap(&chars, &widths, width, 0.0) {
            if out.len() >= limit {
                break;
            }
            out.push(chars[a..b].iter().collect());
        }
    }
    out
}

/// Render from the start of a typed sample, even if it fills the terminal.
/// Only the built-in specimen can supply terminal control sequences.
fn terminal_text(text: &str, cols: usize, rows: usize) -> String {
    let mut output = String::new();
    let (mut row, mut col) = (0, 0);
    for c in text.chars() {
        if c.is_control() && c != '\n' {
            continue;
        }
        let width = c.width().unwrap_or(0);
        if c == '\n' || col + width > cols {
            row += 1;
            if row >= rows {
                break;
            }
            output.push_str("\r\n");
            col = 0;
        }
        if c != '\n' {
            output.push(c);
            col += width;
        }
    }
    output
}

fn terminal_example(cols: usize, rows: usize) -> String {
    if cols < 4 {
        return "$".into();
    }
    let prompt = if cols >= 18 {
        "\x1b[34m~/nus\x1b[0m \x1b[33m$\x1b[0m "
    } else {
        "$ "
    };
    let command = if cols >= 12 { "cargo test" } else { "ls" };
    let mut output = format!("{prompt}{command}");
    if rows >= 4 && cols >= 16 {
        let count = (rows - 3).min(3);
        output.push_str(&format!(
            "\r\n\x1b[90mrunning {count} test{}\x1b[0m",
            if count == 1 { "" } else { "s" }
        ));
        for name in ["io::open", "ui::font", "ui::scale"].iter().take(count) {
            let prefix = if cols >= 21 { "test " } else { "" };
            output.push_str(&format!("\r\n{prefix}{name:9} ... \x1b[32mok\x1b[0m"));
        }
    } else if rows >= 3 {
        output.push_str(if cols >= 12 {
            "\r\n\x1b[32m3 passed\x1b[0m"
        } else {
            "\r\nsrc"
        });
    }
    if rows >= 2 {
        output.push_str("\r\n");
        output.push_str(prompt);
    }
    output
}

// A proof contains only atlas glyphs and solid quads. Keep its two most recent
// draw lists in local pixels. Moving the window or scrolling never starts a fade.
// The atlas can be recycled, so coordinates from an earlier generation are invalid.
#[derive(Default)]
pub(super) struct ProofFade {
    bounds: Option<(u64, f32, f32)>,
    current: Vec<Instance>,
    outgoing: Vec<Instance>,
    started: Option<Instant>,
}

fn same_ink(a: &Instance, b: &Instance) -> bool {
    a.kind == b.kind
        && a.pos == b.pos
        && a.size == b.size
        && a.color == b.color
        && a.uv == b.uv
        && a.color2 == b.color2
        && a.phase == b.phase
        && a.extra == b.extra
}

// Leave only a brief, dim overlap when text reflows. A linear crossfade
// would put two equally legible baselines (and cursors) on top of each other.
fn proof_opacity(phase: f32) -> f32 {
    let t = ((phase - 0.36) / 0.64).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl ProofFade {
    fn update(
        &mut self,
        next: &[Instance],
        bounds: (u64, f32, f32),
        now: Instant,
        seconds: f32,
    ) -> f32 {
        let compatible = self.bounds == Some(bounds);
        self.bounds = Some(bounds);
        if !compatible || seconds <= 0.0 {
            self.started = None;
            self.outgoing.clear();
        }
        let elapsed = self
            .started
            .map(|t| now.saturating_duration_since(t).as_secs_f32())
            .unwrap_or(seconds);
        if elapsed >= seconds {
            self.started = None;
            self.outgoing.clear();
        }
        let changed = !compatible
            || self.current.len() != next.len()
            || !self.current.iter().zip(next).all(|(a, b)| same_ink(a, b));
        if changed {
            if compatible && seconds > 0.0 && !self.current.is_empty() {
                // During a scrub keep the fade moving toward the latest setting.
                // A new tick must never restart a nearly invisible preview.
                if self.started.is_none() {
                    std::mem::swap(&mut self.outgoing, &mut self.current);
                    self.started = Some(now);
                } else if self.outgoing.len() == next.len()
                    && self.outgoing.iter().zip(next).all(|(a, b)| same_ink(a, b))
                {
                    // Reversing a choice swaps the two opacities in place.
                    std::mem::swap(&mut self.outgoing, &mut self.current);
                    self.started =
                        now.checked_sub(std::time::Duration::from_secs_f32(seconds - elapsed));
                }
            }
            self.current.clear();
            self.current.extend_from_slice(next);
        }
        let Some(start) = self.started else {
            return 1.0;
        };
        (now.saturating_duration_since(start).as_secs_f32() / seconds).clamp(0.0, 1.0)
    }
    pub(super) fn composite(
        &mut self,
        scene: &mut Scene,
        body: Rect,
        proof: &Scene,
        atlas: u64,
        seconds: f32,
    ) -> bool {
        let amount = self.update(
            proof.instances(),
            (atlas, body.w, body.h),
            crate::clock::now(),
            seconds,
        );
        let clip = scene.clip();
        scene.layer(Some(clip.map_or(body, |c| c.intersect(&body))));
        let mut draw = |mut item: Instance, alpha: f32| {
            if alpha <= 0.0 {
                return;
            }
            item.pos[0] += body.x.round();
            item.pos[1] += body.y.round();
            item.color[3] *= alpha;
            scene.push(item);
        };
        // Preserve the coverage of unchanged glyphs, even during a fade.
        let shared = |i: usize| {
            self.outgoing
                .get(i)
                .zip(self.current.get(i))
                .is_some_and(|(a, b)| same_ink(a, b))
        };
        let old = proof_opacity(1.0 - amount);
        let new = proof_opacity(amount);
        for (i, item) in self.outgoing.iter().enumerate() {
            if !shared(i) {
                draw(*item, old);
            }
        }
        for (i, item) in self.current.iter().enumerate() {
            draw(*item, if shared(i) { 1.0 } else { new });
        }
        scene.layer(clip);
        self.started.is_some()
    }
}

pub(super) struct ProofFace {
    pub body: FontId,
    pub bold: FontId,
    pub peer: Option<FontId>,
}

impl App {
    pub(super) fn draw_font_proof(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        role: u8,
        web_slot: Option<u8>,
        face: ProofFace,
        sample: Option<&str>,
    ) {
        let previous = scene.clip();
        let visible = previous.map_or(r, |clip| clip.intersect(&r));
        if visible.w <= 0.0 || visible.h <= 0.0 {
            return;
        }
        let expanded = sample
            .filter(|s| s.contains('\t'))
            .map(|s| s.replace('\t', "    "));
        let sample = expanded.as_deref().or(sample);
        scene.layer(Some(visible));
        match role {
            0 if sample.is_none() => self.interface_proof(scene, r, face.body),
            1 => self.terminal_proof(scene, r, face, sample),
            4 if web_slot.is_none() && sample.is_none() => self.web_page_proof(scene, r),
            _ => self.text_proof(scene, r, role, web_slot, face, sample),
        }
        scene.layer(previous);
    }

    fn interface_proof(&mut self, scene: &mut Scene, r: Rect, face: FontId) {
        let ui = Style {
            font: face,
            ..self.ui()
        };
        let dim = Style {
            color: self.theme.dim,
            ..ui
        };
        let height = self.px(m::TOP_STRIP).min(r.h);
        let center = r.y + height * 0.5;
        let base = center + ui.px * 0.35;
        let gap = self.px(10.0);
        let mut x = r.x;
        if r.w > self.px(200.0) {
            let logo = Style {
                font: self.f.wordmark,
                px: self.px(m::WORDMARK_PX),
                ..ui
            };
            x += self
                .fonts
                .draw(scene, logo, x, center + self.px(5.0), "nus")
                + gap;
        }
        let fill = self.surface.signal;
        let label = Style {
            font: face,
            color: self.on_fill(fill),
            ..self.label()
        };
        let pad = self.px(4.0);
        let w = self.fonts.measure(label, "01") + pad * 2.0;
        let h = self.px(19.0);
        scene.rect(Rect::new(x, center - h * 0.5, w, h), fill);
        self.fonts
            .draw(scene, label, x + pad, center + label.px * 0.35, "01");
        x += w + gap;
        x += self.fonts.draw(scene, ui, x, base, "Studio") + gap;
        if x + self.fonts.measure(ui, "/  Project files") <= r.right() {
            x += self.fonts.draw(scene, dim, x, base, "/  ");
            self.fonts.draw(scene, ui, x, base, "Project files");
        }

        // A taller picker also shows normal text beside secondary labels.
        let mut y = r.y + height;
        let row = self.px(m::ROW_H).max(ui.px * 1.8);
        if y + row <= r.bottom() {
            scene.hline(r.x, y, r.w, self.px(m::HAIRLINE), self.theme.tint);
        }
        for (icon, name, kind) in [
            (icons::CODE, "main.rs", "Rust"),
            (icons::SETTINGS, "Cargo.toml", "Manifest"),
            (icons::BOOK, "README.md", "Markdown"),
        ] {
            if y + row > r.bottom() {
                break;
            }
            let size = self.px(15.0);
            let base = y + row * 0.5 + ui.px * 0.35;
            self.fonts
                .draw_icon(scene, icon, size, r.x, y + (row - size) * 0.5, ui.color);
            let x = r.x + size + gap;
            let end = x + self.fonts.draw(scene, ui, x, base, name);
            let right = r.right() - self.fonts.measure(dim, kind);
            if end + gap <= right {
                self.fonts.draw(scene, dim, right, base, kind);
            }
            y += row;
        }
    }

    fn terminal_proof(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        face: ProofFace,
        sample: Option<&str>,
    ) {
        let ty = &self.behavior.typography;
        let grid_for = |id| {
            let mut grid = GridRenderer::new(&self.fonts, id, self.terminal_px());
            grid.set_spacing(
                &self.fonts,
                ty.terminal_line,
                ty.terminal_spacing * self.scale,
            );
            grid
        };
        let mut grid = grid_for(face.body);
        grid.policy = self.pane_policy("", &None);
        let (mut cols, mut rows) = grid.grid_size(r);
        // Keep the command, output and prompt identical despite differences in cell size.
        if let Some(peer) = face.peer.filter(|_| sample.is_none()) {
            let (w, h) = grid_for(peer).grid_size(r);
            cols = cols.min(w);
            rows = rows.min(h);
        }
        let mut term = nus_vt::Term::new(cols, rows, 0);
        self.theme.apply(&mut term.palette);
        let text = match sample {
            Some(text) => terminal_text(text, cols, rows),
            None => terminal_example(cols, rows),
        };
        term.advance(text.as_bytes());
        let look = nus_render::CursorLook {
            visible: sample.is_none() && rows > 1,
            shape: Some(match self.cursor.shape {
                CursorShapePref::Underline => nus_vt::CursorShape::Underline,
                CursorShapePref::Beam => nus_vt::CursorShape::Beam,
                _ => nus_vt::CursorShape::Block,
            }),
            weight: self.px(self.cursor.weight),
            color: Some(self.caret_color()),
            ..Default::default()
        };
        grid.draw_with(scene, &mut self.fonts, &term, (r.x, r.y), true, look);
    }

    fn text_proof(
        &mut self,
        scene: &mut Scene,
        mut r: Rect,
        role: u8,
        web_slot: Option<u8>,
        face: ProofFace,
        sample: Option<&str>,
    ) {
        let ty = &self.behavior.typography;
        let pt = self.scale * 96.0 / 72.0;
        let fixed = web_slot == Some(3);
        let (px, leading, tracking) = match role {
            0 => (self.ui().px, 1.35, 0.0),
            2 => (ty.editor_size * pt, ty.editor_line, 0.0),
            3 => (
                ty.notes_size * pt,
                ty.notes_line,
                ty.notes_spacing * self.scale,
            ),
            _ => {
                let size = if fixed {
                    ty.web.fixed_size
                } else {
                    ty.web.size
                };
                (size as f32 * self.scale, 1.35, 0.0)
            }
        };
        let mut body = Style {
            font: face.body,
            px,
            tracking,
            color: self.theme.ink,
        };
        // The editor measures its line multiplier in ems and centers the
        // native ascenders and descenders inside the resulting line.
        let metrics = self.fonts.metrics(face.body, px);
        let line = metrics.line_height.max(px * leading);
        let baseline = metrics.ascent + (line - metrics.ascent - metrics.descent) * 0.5;
        if role == 3 {
            if ty.notes_measure != 0 {
                let average = (self
                    .fonts
                    .measure_as_is(body, "abcdefghijklmnopqrstuvwxyz ")
                    / 27.0)
                    .max(1.0);
                let width = (average * ty.notes_measure as f32).min(r.w);
                r.x += ((r.w - width) * 0.5).round();
                r.w = width;
            }
            body.px = px.round();
        }
        let mut y = r.y;
        let mut code = false;
        let text = match sample {
            Some(text) => text,
            None if role == 2 => {
                self.editor_proof(scene, r, body, line, baseline, face.peer);
                return;
            }
            None if role == 3 => {
                let heading = Style {
                    font: face.bold,
                    px: (px * 1.1).round(),
                    ..body
                };
                if r.h >= line * 3.0 {
                    let title = if face.peer.is_none() && self.fonts.measure_as_is(heading, "Studio notes") <= r.w {
                        "Studio notes"
                    } else {
                        "Notes"
                    };
                    self.fonts.draw_as_is(scene, heading, r.x, y + baseline * 1.1, title);
                    y += line * 1.3;
                }
                code = r.bottom() - y >= line * 3.0;
                if face.peer.is_some() { "Check the log after each run." } else { "Keep the build log open while you test the new layout." }
            }
            None if fixed => "npm run dev\nLocal  http://localhost:3000\nReady in 124 ms",
            None => "By noon the tide had turned. From the footbridge we could see the first boats heading home. A blue skiff slipped past the pier, so close we could read the name on its bow.\n\nAt 12:45 the ferry sounded its horn. Someone on the upper deck waved a yellow scarf.",
        };
        let rows = (((r.bottom() - y) / line).floor() as usize).max(1) - usize::from(code);
        let mut wrapped = lines(&self.fonts, body, text, r.w, rows + 1);
        if role == 3 && face.peer.is_none() && sample.is_none() && wrapped.len() > rows {
            for short in ["Check the log after each run.", "Run the tests."] {
                wrapped = lines(&self.fonts, body, short, r.w, rows + 1);
                if wrapped.len() <= rows {
                    break;
                }
            }
        }
        for row in wrapped.into_iter().take(rows) {
            self.fonts.draw_as_is(scene, body, r.x, y + baseline, &row);
            y += line;
        }
        if code {
            let cmd = Style {
                font: self.f.editor,
                px: (px * 0.82).round(),
                tracking: 0.0,
                ..body
            };
            let pad = self.px(5.0);
            let width = self.fonts.measure(cmd, "cargo test") + pad * 2.0;
            scene.rect(Rect::new(r.x, y, width, line), fade(body.color, 0.07));
            self.fonts
                .draw(scene, cmd, r.x + pad, y + baseline, "cargo test");
        }
    }

    fn editor_proof(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        body: Style,
        line: f32,
        baseline: f32,
        peer: Option<FontId>,
    ) {
        let cw = self.fonts.measure(body, "M").max(1.0);
        let mut needed = cw;
        let mut height = line;
        if let Some(font) = peer {
            needed = needed.max(self.fonts.measure(Style { font, ..body }, "M"));
            height = height.max(self.fonts.metrics(font, body.px).line_height);
        }
        let ansi = |i: usize| crate::theme_edit::from_rgb(self.theme.ansi[i]);
        let (keyword, number, op, string) = (ansi(4), ansi(5), ansi(3), ansi(2));
        let ink = body.color;
        // Leave two columns for the gutter. On large type settings show a
        // complete expression instead of cutting a function in half.
        let output: &[(&str, Color)] = &[
            ("  ", ink),
            ("println!", keyword),
            ("(", ink),
            ("\"{n}\"", string),
            (");", ink),
        ];
        let debug: &[(&str, Color)] = &[("  ", ink), ("dbg!", keyword), ("(n);", ink)];
        let full: &[&[(&str, Color)]] = &[
            &[("fn ", keyword), ("main() {", ink)],
            &[
                ("  let ", keyword),
                ("n ", ink),
                ("= ", op),
                ("0x01", number),
                (";", ink),
            ],
            if r.w >= needed * 20.0 { output } else { debug },
            &[("}", ink)],
        ];
        let compact: &[&[(&str, Color)]] = &[
            &[
                ("let ", keyword),
                ("n", ink),
                ("=", op),
                ("1", number),
                (";", ink),
            ],
            &[("dbg!", keyword), ("(n);", ink)],
        ];
        let code = if r.w >= needed * 17.0 && r.h >= height * 4.0 {
            full
        } else {
            compact
        };
        for (i, tokens) in code.iter().enumerate() {
            let y = r.y + i as f32 * line;
            if i > 0 && y + line > r.bottom() {
                break;
            }
            let base = y + baseline;
            self.fonts.draw(
                scene,
                Style {
                    color: self.theme.dim,
                    ..body
                },
                r.x,
                base,
                &(i + 1).to_string(),
            );
            let mut x = r.x + cw * 2.0;
            for &(token, color) in *tokens {
                self.fonts
                    .draw(scene, Style { color, ..body }, x, base, token);
                x += cw * token.len() as f32;
            }
        }
    }

    fn web_page_proof(&mut self, scene: &mut Scene, r: Rect) {
        let web = &self.behavior.typography.web;
        let names = web.families.clone();
        let px = web.size as f32 * self.scale;
        let fixed = web.fixed_size as f32 * self.scale;
        let ink = self.theme.ink;
        let dim = self.theme.dim;
        let compact = r.h < (px * 3.35 + fixed) * 1.25 + self.px(25.0);
        let gap = self.px(if compact { 2.0 } else { 5.0 });
        // CSS sizes are in pixels. Give each generic family a different job
        // in one small page, even when two resolve to the same system font.
        let mut layout = |slot, size, color| {
            let font = self.web_preview_face(slot, &names[slot as usize]);
            let style = Style {
                font,
                px: size,
                color,
                tracking: 0.0,
            };
            let metrics = self.fonts.metrics(font, size);
            let line = metrics.line_height.max(size * 1.25);
            (
                style,
                line,
                metrics.baseline + (line - metrics.line_height) * 0.5,
            )
        };
        let (sans, sans_h, sans_base) = layout(2, px, dim);
        let (title, title_h, title_base) = layout(1, if compact { px } else { px * 1.35 }, ink);
        let (body, line, base) = layout(0, px, ink);
        let (code, code_h, code_base) = layout(3, fixed, ink);
        let mut y = r.y;
        if compact {
            let base = y + sans_base.max(title_base);
            let (section, heading) = if self.fonts.measure_as_is(sans, "Docs / ")
                + self.fonts.measure_as_is(title, "Preview")
                <= r.w
            {
                ("Docs / ", "Preview")
            } else {
                ("01 / ", "Web")
            };
            let w = self.fonts.draw_as_is(scene, sans, r.x, base, section);
            self.fonts.draw_as_is(scene, title, r.x + w, base, heading);
            y += sans_h.max(title_h) + gap;
        } else {
            self.fonts
                .draw_as_is(scene, sans, r.x, y + sans_base, "Developer guide");
            y += sans_h + gap;
            let heading = if self.fonts.measure_as_is(title, "Local preview") <= r.w {
                "Local preview"
            } else {
                "Preview"
            };
            self.fonts
                .draw_as_is(scene, title, r.x, y + title_base, heading);
            y += title_h + gap;
        }
        // Leave room for the monospace line as the text size increases.
        let rows = ((r.bottom() - y - code_h - gap * 3.0) / line)
            .floor()
            .max(1.0) as usize;
        for text in [
            "Start the server to preview changes in your browser.",
            "Start the server.",
            "Run locally.",
            "Run it.",
        ] {
            let wrapped = lines(&self.fonts, body, text, r.w, rows + 1);
            if wrapped.len() <= rows {
                for row in wrapped {
                    self.fonts.draw_as_is(scene, body, r.x, y + base, &row);
                    y += line;
                }
                break;
            }
        }
        y += gap;
        if y + code_h + gap <= r.bottom() {
            scene.rect(Rect::new(r.x, y, r.w, code_h + gap * 2.0), fade(ink, 0.07));
            let cmd = if self.fonts.measure_as_is(code, "npm run dev") + gap * 2.0 <= r.w {
                "npm run dev"
            } else {
                "npm"
            };
            self.fonts
                .draw_as_is(scene, code, r.x + gap, y + gap + code_base, cmd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_follow_the_latest_edit_and_reverse_without_a_jump() {
        use std::time::Duration;
        let mut fade = ProofFade::default();
        let bounds = (1, 140.0, 50.0);
        assert_eq!(proof_opacity(0.0), 0.0);
        assert_eq!(proof_opacity(1.0), 1.0);
        assert!((0.08..0.18).contains(&proof_opacity(0.5)));
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let glyph = |x| [Instance::rect(Rect::new(x, 1.0, 4.0, 6.0), [1.0; 4])];
        assert_eq!(fade.update(&glyph(1.0), bounds, start, 0.2), 1.0);
        assert_eq!(fade.update(&glyph(2.0), bounds, start, 0.2), 0.0);
        let first = fade.update(&glyph(2.0), bounds, at(50), 0.2);
        assert!(first > 0.0 && first < 0.5);
        let reverse = fade.update(&glyph(1.0), bounds, at(50), 0.2);
        assert!((first + reverse - 1.0).abs() < 0.001);
        assert!(fade.update(&glyph(3.0), bounds, at(70), 0.2) > reverse);
        assert_eq!(fade.update(&glyph(3.0), bounds, at(110), 0.2), 1.0);
        assert!(fade.started.is_none() && fade.outgoing.is_empty());
    }

    #[test]
    fn reduced_motion_resize_and_atlas_reuse_drop_the_previous_proof() {
        let mut fade = ProofFade::default();
        let now = Instant::now();
        let item = |x| [Instance::rect(Rect::new(x, 1.0, 4.0, 6.0), [1.0; 4])];
        let bounds = (1, 140.0, 50.0);
        for (new, seconds) in [
            (bounds, 0.0),
            ((1, 120.0, 50.0), 0.2),
            ((2, 140.0, 50.0), 0.2),
        ] {
            fade.update(&item(1.0), bounds, now, 0.2);
            fade.update(&item(2.0), bounds, now, 0.2);
            assert_eq!(fade.update(&item(3.0), new, now, seconds), 1.0);
            assert!(fade.started.is_none() && fade.outgoing.is_empty());
        }
    }

    #[test]
    fn tracked_text_keeps_case_and_wraps_at_the_actual_advances() {
        let mut fonts = FontSystem::new();
        let font = fonts
            .load_bytes(
                include_bytes!("../../../assets/fonts/IBMPlexMono-Regular.ttf"),
                0,
            )
            .unwrap();
        let style = Style {
            font,
            px: 16.0,
            tracking: 0.0,
            color: [1.0; 4],
        };
        let width = fonts.measure_as_is(style, "aBc") + 0.5;
        assert_eq!(lines(&fonts, style, "aBc", width, 3), ["aBc"]);
        let tracked = Style {
            tracking: 3.0,
            ..style
        };
        assert_eq!(
            lines(&fonts, tracked, "aBc\n\nX", width, 4),
            ["aB", "c", "", "X"]
        );
    }

    #[test]
    fn typed_terminal_samples_preserve_line_breaks_and_stop_before_scrolling() {
        assert_eq!(terminal_text("A界B\nC", 3, 2), "A界\r\nB");
        assert_eq!(terminal_text("X\r\n\nY", 4, 3), "X\r\n\r\nY");
        assert!(!terminal_text("\x1b[31mred", 16, 2).contains('\x1b'));
    }

    #[test]
    fn shell_example_fits_grid_even_at_width_thresholds() {
        for cols in [4, 11, 12, 15, 16, 17, 18, 20, 21, 32] {
            for rows in 1..=7 {
                let mut term = nus_vt::Term::new(cols, rows, 0);
                term.advance(terminal_example(cols, rows).as_bytes());
                let first = term.grid().row(0).text();
                assert!(first.ends_with(if cols >= 12 { "cargo test" } else { "ls" }));
                assert!((0..rows).all(|row| !term.grid().row(row).wrapped));
            }
        }
    }
}
