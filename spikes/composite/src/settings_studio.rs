//! Persistent navigation and direct manipulation for Look. Rows, actions,
//! saved values and search still come from the settings catalogue.
use super::*;
use nus_render::Instance;

#[derive(Default)]
pub(crate) struct Studio {
    pub viewport: f32,
    underline: Option<Indicator>,
}

struct Indicator {
    x: Anim,
    width: Anim,
    row: f32,
    viewport: f32,
}

pub(super) struct Sample {
    pub name: String,
    pub paper: Color,
    pub ink: Color,
    pub accent: Color,
    pub palette: [Color; 6],
    pub hit: Hit,
    pub selected: bool,
}

pub(super) fn palette(t: &nus_render::Theme) -> [Color; 6] {
    [1, 3, 2, 6, 4, 5].map(|i| crate::theme_edit::from_rgb(t.ansi[i]))
}

const TOOLS: [(&str, &str); LOOK_TABS.len()] = [
    icons::STACK,
    icons::APP_WINDOW,
    icons::PALETTE,
    icons::TEXT_AA,
    icons::CURSOR,
    icons::IMAGE,
    icons::PLAY,
];

fn grid(width: f32, column: f32, gap: f32) -> (usize, f32) {
    let columns = (((width + gap) / (column + gap)).floor() as usize).max(1);
    (
        columns,
        ((width - gap * (columns - 1) as f32) / columns as f32)
            .floor()
            .max(1.0),
    )
}

impl App {
    pub(super) fn studio_hover(&mut self, scene: &Scene, rect: Rect, key: u64) -> f32 {
        let hot = rect.contains(self.mouse.0, self.mouse.1)
            && scene
                .clip()
                .is_none_or(|clip| clip.contains(self.mouse.0, self.mouse.1));
        let duration = self.motion.dur(135.0);
        let item = self.hovers.entry(key).or_insert_with(|| Hover {
            alpha: Anim::at(0.0),
            pulse: Anim::at(1.0),
            hot: false,
            since: crate::clock::now(),
        });
        item.hot = hot;
        let end = if hot { 1.0 } else { 0.0 };
        if duration == 0.0 {
            item.alpha = Anim::at(end);
        } else {
            item.alpha.go(end, duration);
        }
        self.dirty |= item.alpha.active();
        item.alpha.value()
    }

    /// Motion follows the selection. Interactive bounds remain stationary.
    fn studio_rule(&mut self, scene: &mut Scene, rect: Rect, width: f32) {
        let bar = &mut self.studio.underline;
        if self.motion.reduced()
            || bar
                .as_ref()
                .is_none_or(|b| b.row != rect.y || b.viewport != width)
        {
            *bar = Some(Indicator {
                x: Anim::at_on(rect.x, crate::anim::Curve::Glide),
                width: Anim::at(rect.w),
                row: rect.y,
                viewport: width,
            });
        }
        let b = bar.as_mut().unwrap();
        let duration = self.motion.travel(165.0);
        b.x.go(rect.x, duration);
        b.width.go(rect.w, duration);
        self.dirty |= b.x.active() || b.width.active();
        let (x, w) = (b.x.value(), b.width.value());
        let accent = self.studio_accent();
        scene.hline(
            x.round(),
            rect.bottom() - self.px(3.0),
            w.round(),
            self.px(3.0),
            accent,
        );
    }

    fn studio_accent(&self) -> Color {
        if crate::theme_edit::contrast(self.surface.signal, self.theme.paper) >= 4.5 {
            self.surface.signal
        } else {
            self.theme.ink
        }
    }

    pub(super) fn studio_header(&mut self, scene: &mut Scene, area: Rect) -> f32 {
        let t = self.theme.clone();
        let label = self.label_strong();
        let compact = area.h < self.px(450.0) || area.w < self.px(510.0);
        let title_h = self.px(if compact { 38.0 } else { 60.0 });
        let baseline = area.y + title_h * 0.5;
        let title = Style {
            font: self.f.wordmark,
            px: self.px(if compact { 25.0 } else { 35.0 }),
            tracking: 0.0,
            color: t.ink,
        };
        self.fonts
            .draw(scene, title, area.x, baseline + title.px * 0.32, "look");
        let side = self.px(if compact { 12.0 } else { 17.0 });
        let sw = side * 6.0;
        let space = area.w - self.fonts.measure(title, "look") - self.px(32.0);
        let show = space > sw + self.px(92.0);
        let text = self.fit(
            label,
            &self.preset_name,
            (space - if show { sw + self.px(14.0) } else { 0.0 }).max(1.0),
        );
        self.fonts.draw(
            scene,
            label,
            area.right()
                - self.fonts.measure(label, &text)
                - if show { sw + self.px(14.0) } else { 0.0 },
            baseline + label.px * 0.34,
            &text,
        );
        if show {
            for (i, col) in palette(&t).into_iter().enumerate() {
                scene.rect(
                    Rect::new(
                        area.right() - sw + i as f32 * side,
                        baseline - side * 0.5,
                        side,
                        side,
                    ),
                    col,
                );
            }
        }
        let mut y = area.y + title_h;
        let names: Vec<_> = LOOK_TABS
            .iter()
            .map(|n| self.fonts.measure(label, n).ceil())
            .collect();
        let sum = names.iter().sum::<f32>();
        let count = names.len() as f32;
        let with_icons = area.w >= sum + count * self.px(40.0);
        let icon = if with_icons { self.px(23.0) } else { 0.0 };
        let rows = if area.w >= sum + count * self.px(14.0) {
            1
        } else {
            2
        };
        let row_h = self.px(if compact { 32.0 } else { 41.0 });
        let mut active = None;
        for line in 0..rows {
            let start = if line == 0 { 0 } else { 4 };
            let end = if line + 1 == rows { names.len() } else { 4 };
            let weights: f32 = names[start..end]
                .iter()
                .map(|w| w + icon + self.px(16.0))
                .sum();
            let mut x = area.x;
            scene.hline(
                area.x,
                y + row_h - self.px(1.0),
                area.w,
                self.px(1.0),
                surface::mix(t.paper, t.ink, 0.20),
            );
            for i in start..end {
                let w = if i + 1 == end {
                    area.right() - x
                } else {
                    (area.w * (names[i] + icon + self.px(16.0)) / weights).floor()
                };
                let hit = Rect::new(x, y, w, row_h);
                let on = self.look_tab == i;
                let hot = self.studio_hover(scene, hit, hover_key("studio-tool", i));
                if hot > 0.0 || on {
                    scene.rect(hit, fade(t.ink, 0.055 * hot + if on { 0.06 } else { 0.0 }));
                }
                let style = if on {
                    Style {
                        color: self.studio_accent(),
                        ..label
                    }
                } else {
                    self.label()
                };
                let text = self.fit(style, LOOK_TABS[i], (w - icon - self.px(6.0)).max(1.0));
                let left = x + (w - self.fonts.measure(style, &text) - icon) * 0.5;
                if with_icons {
                    self.fonts.draw_icon(
                        scene,
                        TOOLS[i],
                        self.px(16.0),
                        left,
                        y + (row_h - self.px(16.0)) * 0.5 - self.px(2.0) * hot,
                        style.color,
                    );
                }
                self.fonts.draw(
                    scene,
                    style,
                    left + icon,
                    y + row_h * 0.5 + style.px * 0.32,
                    &text,
                );
                if on {
                    active = Some(hit);
                }
                let clipped = hit.intersect(&area);
                if clipped.w > 0.0 && clipped.h > 0.0 {
                    self.settings_hits.push((clipped, Hit::LookTab(i)));
                }
                x += w;
            }
            y += row_h;
        }
        if let Some(hit) = active {
            self.studio_rule(scene, hit, area.w);
        }
        y
    }

    pub(super) fn studio_samples_grid(&self, w: f32) -> (usize, f32) {
        grid(w, self.px(173.0), self.px(16.0))
    }

    pub(super) fn studio_sample(&mut self, scene: &mut Scene, rect: Rect, s: Sample) {
        let key = hover_key(&format!("look-sample:{:?}", s.hit), 0);
        let hot = self.studio_hover(scene, rect, key);
        let ink = self.theme.ink;
        let shift = if self.motion.reduced() {
            0.0
        } else {
            (self.px(3.0) * hot).round()
        };
        let tile = Rect::new(rect.x, rect.y - shift, rect.w, rect.h);
        let sw = self.px(1.0);
        let selected = s.selected;
        let border = if selected { self.px(2.0) } else { sw };
        if selected || hot > 0.0 {
            let off = if selected { self.px(4.0) } else { self.px(1.0) } + shift;
            scene.rect(
                Rect::new(tile.x + off, tile.y + off, tile.w, tile.h),
                fade(ink, if selected { 1.0 } else { 0.5 * hot }),
            );
        }
        scene.rect(tile, s.paper);
        let pad = self.px(13.0);
        let chip = self.px(16.0);
        let x = tile.x + pad;
        let top = tile.y + pad;
        // The accent sits beside the theme's own ink and paper. The strip
        // below uses the actual resolved terminal palette.
        for (i, c) in [s.accent, s.ink].into_iter().enumerate() {
            let d = chip + i as f32 * hot * self.px(3.0);
            let pos = Rect::new(
                x + i as f32 * (chip + self.px(4.0)),
                top - (d - chip) * 0.5,
                d,
                d,
            );
            scene.push(Instance::rounded(pos, d * 0.5, c));
            if crate::theme_edit::contrast(c, s.paper) < 1.5 {
                scene.push(Instance::stroke(pos, d * 0.5, sw, s.ink, None, 0.0));
            }
        }
        let mark = self.px(20.0);
        let check = Rect::new(tile.right() - pad - mark, top - self.px(1.0), mark, mark);
        if selected {
            scene.rect(check, s.ink);
            self.fonts
                .draw_icon(scene, icons::CHECK, mark, check.x, check.y, s.paper);
        } else if hot > 0.0 {
            let icon = if matches!(s.hit, Hit::FooterTheme(_)) {
                icons::PLUS
            } else {
                icons::FORWARD
            };
            self.fonts.draw_icon(
                scene,
                icon,
                mark,
                check.x - (1.0 - hot) * self.px(5.0),
                check.y,
                fade(s.ink, hot),
            );
        }
        let mut name = Style {
            font: self.f.serif,
            px: self.px(26.0),
            color: s.ink,
            tracking: 0.0,
        };
        let space = tile.w - pad * 2.0;
        let width = self.fonts.measure(name, &s.name);
        if width > space {
            name.px = (name.px * space / width).max(self.px(16.0));
        }
        let text = self.fit(name, &s.name, space);
        self.fonts
            .draw(scene, name, x, tile.bottom() - self.px(36.0), &text);
        let band = self.px(16.0) + shift;
        for (i, color) in s.palette.into_iter().enumerate() {
            let edge = |n: usize| tile.x + (tile.w * n as f32 / 6.0).round();
            scene.rect(
                Rect::new(edge(i), tile.bottom() - band, edge(i + 1) - edge(i), band),
                color,
            );
        }
        scene.outline(
            tile,
            border,
            if selected {
                ink
            } else {
                surface::mix(self.theme.paper, ink, 0.48 + 0.52 * hot)
            },
        );
        self.settings_hits.push((rect, s.hit));
    }

    /// Reuse the row model and selection semantics, with one continuous
    /// control for the four destinations of the gallery.
    pub(super) fn studio_targets_height(&self, w: f32, items: &[(String, Hit, bool)]) -> f32 {
        let label = self.label_strong();
        let min = items
            .iter()
            .map(|(text, _, _)| self.fonts.measure(label, text))
            .fold(0.0, f32::max)
            + self.px(24.0);
        self.px(if w >= min * 4.0 { 44.0 } else { 84.0 })
    }

    pub(super) fn studio_targets(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        items: Vec<(String, Hit, bool)>,
    ) {
        let row_count = if r.h > self.px(50.0) { 2 } else { 1 };
        let cols = items.len() / row_count;
        let ink = self.theme.ink;
        for (n, (text, hit, on)) in items.into_iter().enumerate() {
            let edge = |i: usize| r.x + (i as f32 * r.w / cols as f32).round();
            let pos = n % cols;
            let cell = Rect::new(
                edge(pos),
                r.y + self.px(40.0) * (n / cols) as f32,
                edge(pos + 1) - edge(pos),
                self.px(36.0),
            );
            let hot = self.studio_hover(scene, cell, hover_key("studio-target", n));
            let fg = if on { self.on_fill(ink) } else { ink };
            scene.rect(
                cell,
                if on {
                    ink
                } else {
                    surface::mix(self.theme.paper, ink, 0.06 + 0.07 * hot)
                },
            );
            if pos > 0 && !on {
                scene.vline(
                    cell.x,
                    cell.y + self.px(8.0),
                    cell.h - self.px(16.0),
                    self.px(1.0),
                    fade(ink, 0.2),
                );
            }
            let style = Style {
                color: fg,
                ..self.label_strong()
            };
            let space = self.fonts.measure(style, &text);
            let icon = if space + self.px(40.0) <= cell.w {
                self.px(23.0)
            } else {
                0.0
            };
            let txt = self.fit(style, &text, (cell.w - icon - self.px(8.0)).max(1.0));
            let x = cell.x + (cell.w - self.fonts.measure(style, &txt) - icon) * 0.5;
            if icon > 0.0 {
                let sym = match hit {
                    Hit::ThemeTarget(ThemeTarget::Light) => icons::SUN,
                    Hit::ThemeTarget(ThemeTarget::Dark) => icons::MOON,
                    Hit::ThemeTarget(ThemeTarget::Footer) => icons::PIN,
                    _ => icons::BRUSH,
                };
                self.fonts
                    .draw_icon(scene, sym, self.px(16.0), x, cell.y + self.px(10.0), fg);
            }
            self.fonts.draw(
                scene,
                style,
                x + icon,
                cell.y + cell.h * 0.5 + style.px * 0.35,
                &txt,
            );
            self.settings_hits.push((cell, hit));
        }
    }

    /// Use the same material shader and frame stops as the active window.
    /// These controls are samples of individual choices. The hold action
    /// still shows the complete live workspace.
    fn studio_grid(&self, items: &[(String, Hit, bool)], w: f32) -> (usize, f32, f32) {
        let gap = self.px(10.0);
        let min = items
            .iter()
            .map(|(text, _, _)| self.fonts.measure(self.label(), text))
            .fold(self.px(95.0), f32::max)
            + self.px(30.0);
        let n = if w >= 4.0 * min + gap * 3.0 {
            4
        } else if w >= min * 2.0 + gap {
            2
        } else {
            1
        };
        (
            n,
            ((w - gap * (n - 1) as f32) / n as f32).floor(),
            self.px(85.0),
        )
    }
    pub(super) fn studio_options_height(&self, items: &[(String, Hit, bool)], w: f32) -> f32 {
        let (n, _, row) = self.studio_grid(items, w);
        row * items.len().div_ceil(n) as f32 + self.px(6.0)
    }
    pub(super) fn studio_options(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        items: Vec<(String, Hit, bool)>,
    ) {
        let (cols, width, row) = self.studio_grid(&items, r.w);
        let ink = self.theme.ink;
        let accent = self.studio_accent();
        let gap = self.px(10.0);
        for (i, (name, hit, selected)) in items.into_iter().enumerate() {
            let tile = Rect::new(
                r.x + (i % cols) as f32 * (width + gap),
                r.y + (i / cols) as f32 * row,
                width,
                row - gap,
            );
            if scene
                .clip()
                .is_some_and(|clip| clip.intersect(&tile).h <= 0.0)
            {
                continue;
            }
            let hot = self.studio_hover(
                scene,
                tile,
                hover_key("studio-option", i + 16 * self.look_tab),
            );
            scene.rect(tile, fade(ink, 0.025 + hot * 0.045));
            scene.outline(
                tile,
                self.px(if selected { 2.0 } else { 1.0 }),
                if selected {
                    accent
                } else {
                    fade(ink, 0.24 + hot * 0.40)
                },
            );
            let w = (width * 0.54).clamp(self.px(42.0), self.px(94.0));
            let sample = Rect::new(
                tile.x + ((width - w) * 0.5).round(),
                tile.y + self.px(11.0),
                w,
                self.px(33.0),
            );
            match hit {
                Hit::Material(material) => {
                    let radius = self.px(6.0);
                    let stroke = self.px(6.0);
                    if material == Material::Plain {
                        scene.push(Instance::stroke(
                            sample,
                            radius,
                            stroke,
                            self.surface.signal,
                            None,
                            0.0,
                        ));
                    } else {
                        let mut look = self.carapace_look(stroke, radius);
                        look.material = material.render_id();
                        look.band = false;
                        look.phase = if self.motion.reduced() {
                            0.0
                        } else {
                            hot * 0.70
                        };
                        look.energy = if self.motion.reduced() { 0.0 } else { hot };
                        look.progress = None;
                        look.attention = false;
                        scene.push(Instance::carapace(sample, look));
                    }
                }
                Hit::CurShape(shape) => {
                    let font = Style {
                        font: self.f.term,
                        px: self.px(19.0),
                        tracking: 0.0,
                        color: ink,
                    };
                    let caret_w = self.fonts.measure(font, "0");
                    let mut x = sample.x + (w - self.fonts.measure(font, ">_") - caret_w) * 0.5;
                    let y = sample.y + self.px(23.0);
                    self.fonts.draw(scene, font, x, y, ">");
                    x += self.fonts.measure(font, "> ") + (self.px(6.0) * hot).round();
                    match shape {
                        CursorShapePref::Shell => {
                            self.fonts.draw_icon(
                                scene,
                                icons::TERMINAL,
                                self.px(19.0),
                                x,
                                sample.y + self.px(7.0),
                                accent,
                            );
                        }
                        CursorShapePref::Block => scene.rect(
                            Rect::new(x, y - self.px(16.0), caret_w, self.px(20.0)),
                            accent,
                        ),
                        CursorShapePref::Beam => {
                            scene.vline(x, y - self.px(16.0), self.px(20.0), self.px(2.0), accent)
                        }
                        CursorShapePref::Underline => {
                            scene.hline(x, y + self.px(2.0), caret_w, self.px(3.0), accent)
                        }
                    }
                }
                _ => unreachable!(),
            }
            let pad = self.px(12.0);
            let label = if selected {
                self.label_strong()
            } else {
                self.label()
            };
            let text = self.fit(label, &name, width - 2.0 * pad);
            self.fonts.draw(
                scene,
                label,
                tile.x + (width - self.fonts.measure(label, &text)) * 0.5,
                tile.bottom() - self.px(12.0),
                &text,
            );
            if selected {
                self.fonts.draw_icon(
                    scene,
                    icons::CHECK,
                    self.px(14.0),
                    tile.right() - self.px(20.0),
                    tile.y + self.px(6.0),
                    accent,
                );
            }
            self.settings_hits.push((tile, hit));
        }
    }

    pub(super) fn studio_slider(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        kind: Slider,
        value: f32,
        text: &str,
    ) {
        let ink = self.theme.ink;
        let label = self.label();
        let pad = self.px(9.0);
        // Numeric labels must never move a drag target as the value changes.
        let reserve = match kind {
            Slider::Hue | Slider::Light | Slider::Sat | Slider::Tint => self
                .fonts
                .measure(label, "100% · #ffffff")
                .max(self.px(138.0)),
            Slider::Motion | Slider::CurWeight | Slider::Opacity if text.contains('·') => self.px(224.0),
            Slider::Drift | Slider::Smear | Slider::CurGlow | Slider::BlinkPeriod | Slider::CurHdrGain => self.px(130.0),
            _ => self.px(106.0),
        };
        let label_w = reserve.min(r.w * 0.54);
        let w = (r.w - label_w - self.px(38.0)).max(self.px(34.0));
        let x = r.x + pad;
        let y = r.y + self.px(16.0);
        let v = value.clamp(0.0, 1.0);
        let cx = x + (v * w).round();
        let color = matches!(kind, Slider::Hue | Slider::Sat | Slider::Light);
        let hit = Rect::new(r.x, y - self.px(14.0), w + pad * 2.0, self.px(28.0));
        let hot = self.studio_hover(
            scene,
            hit,
            hover_key(&format!("studio-slider:{kind:?}"), self.look_tab),
        );
        if color {
            let (h, s, l) = surface::to_hsl(self.tok_color());
            let height = self.px(14.0);
            let track = Rect::new(x, y - height * 0.5, w, height);
            let stops = match kind {
                Slider::Sat => vec![
                    surface::from_hsl(h, 0.0, l, 1.0),
                    surface::from_hsl(h, 1.0, l, 1.0),
                ],
                Slider::Light => [0.0, 0.5, 1.0]
                    .map(|v| surface::from_hsl(h, s, v, 1.0))
                    .to_vec(),
                _ => (0..=6)
                    .map(|i| surface::from_hsl(i as f32 / 6.0, 0.84, 0.54, 1.0))
                    .collect(),
            };
            let parts = stops.len() - 1;
            for (i, colors) in stops.windows(2).enumerate() {
                let edge = |j: usize| x + (w * j as f32 / parts as f32).round();
                scene.push(Instance::rounded_stops(
                    Rect::new(edge(i), track.y, edge(i + 1) - edge(i), height),
                    0.0,
                    colors,
                    0.0,
                    0.0,
                    false,
                ));
            }
            scene.outline(track, self.px(1.0), fade(ink, 0.28));
        } else {
            let h = self.px(4.0);
            scene.rect(
                Rect::new(x, y - h * 0.5, w, h),
                surface::mix(self.theme.paper, ink, 0.18),
            );
            scene.rect(Rect::new(x, y - h * 0.5, cx - x, h), self.studio_accent());
        }
        let size = self.px(15.0) + (self.px(3.0) * hot).round();
        let knob = Rect::new(cx - size * 0.5, y - size * 0.5, size, size);
        scene.push(Instance::rounded(knob, size * 0.5, self.theme.paper));
        scene.push(Instance::stroke(
            knob,
            size * 0.5,
            self.px(2.0),
            ink,
            None,
            0.0,
        ));
        let pos = x + w + self.px(19.0);
        let cap = self.fit(label, text, (r.right() - pos).max(1.0));
        self.fonts
            .draw(scene, label, pos, y + label.px * 0.35, &cap);
        self.settings_hits.push((hit, Hit::Slider(kind, x, w)));
    }

    /// A single pass at the actual sidebar duration when speed is changed
    /// or the pointer enters. The specimen is still when reduction is on.
    pub(super) fn studio_motion(&mut self, scene: &mut Scene, r: Rect) {
        let ink = self.theme.ink;
        let duration = self.motion.travel(crate::anim::base::SIDEBAR);
        let hot = r.contains(self.mouse.0, self.mouse.1)
            && scene
                .clip()
                .is_none_or(|clip| clip.contains(self.mouse.0, self.mouse.1));
        let key = hover_key("look-motion-study", 0);
        let row = self.hovers.entry(key).or_insert_with(|| Hover {
            alpha: Anim::at(-1.0),
            pulse: Anim::at(1.0),
            hot: false,
            since: crate::clock::now(),
        });
        if row.alpha.target() != duration || hot && !row.hot {
            row.alpha = Anim::at(duration);
            row.pulse = Anim::at_on(0.0, crate::anim::Curve::Glide);
            row.pulse.go(1.0, duration);
        }
        row.hot = hot;
        self.dirty |= row.pulse.active();
        let progress = row.pulse.value();
        let label = self.label();
        let text = if duration == 0.0 {
            "Motion reduced"
        } else {
            "Hover to replay"
        };
        let caption = self.fit(label, text, r.w * 0.50);
        let left = r.x + self.fonts.measure(label, &caption) + self.px(25.0);
        self.fonts
            .draw(scene, label, r.x, r.y + self.px(26.0), &caption);
        let side = self.px(22.0);
        let y = r.y + self.px(22.0);
        let reach = (r.right() - left - side).max(0.0);
        scene.hline(left, y, reach + side, self.px(1.0), fade(ink, 0.25));
        scene.outline(
            Rect::new(left, y - side * 0.5, side, side),
            self.px(1.0),
            ink,
        );
        scene.rect(
            Rect::new(left + progress * reach, y - side * 0.5, side, side),
            self.studio_accent(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gallery_uses_full_rows_without_clipping() {
        for width in 100..=1600 {
            let (count, w) = grid(width as f32, 173.0, 16.0);
            let remaining = width as f32 - w * count as f32 - 16.0 * (count - 1) as f32;
            assert!(count >= 1 && w >= 1.0 && remaining >= 0.0 && remaining < count as f32);
        }
    }
}
