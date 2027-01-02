//! Look → Frame. The material under inspection never enters the profile.
//! Color edits use the same token selection, slider and swatch hits as Colors.
use super::*;

impl App {
    pub(crate) fn display_material(&self) -> Material {
        let saved = self.surface.material;
        if self.look_tab != LOOK_SURFACE
            || !self.settings_pane().is_some_and(|p| p.section == SEC_LOOK)
            || self.tooltip_blocked()
        {
            return saved;
        }
        if let Some((_, Hit::Material(m))) = self.settings_focus.and_then(|i| self.settings_hits.get(i)) {
            return *m;
        }
        let (x, y) = self.mouse;
        if self.sidebar_visible() && self.sidebar_rect().contains(x, y) {
            return saved;
        }
        self.settings_hits
            .iter()
            .find_map(|(r, hit)| match hit {
                Hit::Material(m) if r.contains(x, y) => Some(*m),
                _ => None,
            })
            .unwrap_or(saved)
    }

    /// An ANSI or background selection carried over from Colors must never
    /// redirect a frame edit. Resolve implicit stops just like the renderer.
    pub(super) fn frame_token(&self) -> TokSel {
        let colors = self.frame_colors(self.surface.material);
        match self.tok_sel {
            TokSel::Stop(i) if i < colors.len() && colors.len() > 1 => self.tok_sel,
            _ if colors.len() > 1 => TokSel::Stop(0),
            _ => TokSel::Signal,
        }
    }

    pub(super) fn stop_tiles(&self, token: TokSel, pair: bool) -> Vec<TokenTile> {
        let ramp = self.surface.ramp(self.theme.ink);
        let mut stops: Vec<_> = ramp
            .iter()
            .take(if pair { 2 } else { 4 })
            .enumerate()
            .map(|(i, &c)| {
                let t = TokSel::Stop(i);
                (
                    format!("STOP {}", i + 1),
                    Some(c),
                    surface::hex(c),
                    Hit::TokSel(t),
                    token == t,
                )
            })
            .collect();
        if !pair && ramp.len() < 4 {
            stops.push(("ADD".into(), None, "Color stop".into(), Hit::StopAdd, false));
        }
        if !pair && ramp.len() > 2 {
            stops.push(("REMOVE".into(), None, "Last stop".into(), Hit::StopRemove, false));
        }
        stops
    }

    pub(super) fn frame_swatches(&self, current: Color) -> Vec<TokenTile> {
        let mut seen = std::collections::HashSet::new();
        surface::family(self.surface.signal)
            .into_iter()
            .chain(SWATCHES.iter().map(|&(_, c)| c))
            .filter(|&c| seen.insert(surface::hex(c)))
            .map(|c| (String::new(), Some(c), surface::hex(c), Hit::TokSet(c), c == current))
            .collect()
    }

    pub(super) fn color_sliders(&self, name: &str, color: Color) -> Vec<(String, Control)> {
        let (h, s, l) = surface::to_hsl(color);
        vec![
            (
                format!("{} HUE", name.caps()),
                Control::Slider(Slider::Hue, h, format!("{}°", (h * 360.0).round())),
            ),
            (
                "SATURATION".into(),
                Control::Slider(Slider::Sat, s, format!("{}%", (s * 100.0).round())),
            ),
            (
                "LIGHTNESS".into(),
                Control::Slider(
                    Slider::Light,
                    l,
                    format!("{}% · {}", (l * 100.0).round(), surface::hex(color)),
                ),
            ),
        ]
    }

    pub(super) fn frame_settings(&self) -> Vec<(String, Control)> {
        use Control::{Caption, Choice, Info, Tokens};
        let s = &self.surface;
        let plain = s.material == Material::Plain;
        let slider = |kind, text| Control::Slider(kind, self.slider_value(kind), text);
        let styles = if plain {
            vec![
                ("TOP BAND".into(), Hit::Shell(Shell::Band), s.shell == Shell::Band),
                ("SOLID".into(), Hit::Shell(Shell::Stroke), s.shell == Shell::Stroke),
                (
                    "GRADIENT".into(),
                    Hit::Shell(Shell::Gradient),
                    s.shell == Shell::Gradient,
                ),
                ("AURORA".into(), Hit::Shell(Shell::Aurora), s.shell == Shell::Aurora),
            ]
        } else {
            vec![
                ("TOP BAND".into(), Hit::Shell(Shell::Band), s.shell == Shell::Band),
                ("OUTLINE".into(), Hit::Shell(Shell::Stroke), s.shell != Shell::Band),
            ]
        };
        let mut rows = vec![
            (
                "FRAME MATERIAL".into(),
                Choice(
                    Material::ALL
                        .iter()
                        .map(|&m| (m.name().caps(), Hit::Material(m), m == s.material))
                        .collect(),
                ),
            ),
            ("FRAME STYLE".into(), Choice(styles)),
            (
                if s.material == Material::Dither {
                    "CORE WIDTH"
                } else {
                    "FRAME WIDTH"
                }
                .into(),
                slider(Slider::ShellWidth, format!("{} px", s.shell_width)),
            ),
            (
                "CORNER RADIUS".into(),
                slider(Slider::Radius, format!("{} px", s.shell_radius)),
            ),
        ];
        if s.material == Material::Dither {
            rows.extend([
                (
                    "DITHER PATTERN".into(),
                    Choice(
                        DitherPattern::ALL
                            .iter()
                            .map(|&p| (p.name().caps(), Hit::DitherPattern(p), s.dither_pattern == p))
                            .collect(),
                    ),
                ),
                (
                    "PIXEL SIZE".into(),
                    slider(Slider::DitherSize, format!("{} px", s.dither_size)),
                ),
                (
                    "CORE COVERAGE".into(),
                    slider(Slider::DitherDensity, format!("{:.0}%", s.dither_density * 100.0)),
                ),
                (
                    "FADE TO DESKTOP".into(),
                    slider(Slider::DitherSpread, format!("{} px", s.dither_spread)),
                ),
            ]);
        }
        if s.material == Material::Glass {
            rows.push((
                "GLASS FLUTING".into(),
                slider(Slider::GlassFluting, format!("{:.0}%", s.glass_fluting * 100.0)),
            ));
        }
        let token = self.frame_token();
        let current = self.token_color(token);
        let (name, tiles) = match token {
            TokSel::Stop(i) => (
                format!("stop {}", i + 1),
                self.stop_tiles(token, s.material.uses_pair()),
            ),
            _ => (
                "accent".into(),
                vec![(
                    "ACCENT".into(),
                    Some(current),
                    surface::hex(current),
                    Hit::TokSel(TokSel::Signal),
                    true,
                )],
            ),
        };
        rows.push(("FRAME COLORS".into(), Tokens(tiles, true)));
        rows.extend(self.color_sliders(&name, current));
        rows.push(("SUGGESTED COLORS".into(), Tokens(self.frame_swatches(current), false)));
        if plain && matches!(s.shell, Shell::Gradient | Shell::Aurora) {
            rows.push(("GRADIENT ANGLE".into(), slider(Slider::Angle, format!("{}°", s.angle))));
            if s.shell == Shell::Aurora {
                rows.extend([
                    (
                        "AURORA DRIFT".into(),
                        slider(Slider::Drift, format!("{} turns/s", s.drift)),
                    ),
                    (
                        "AURORA PULSE".into(),
                        slider(Slider::Breath, format!("{:.0}%", s.breath * 100.0)),
                    ),
                ]);
            }
        }
        if !plain {
            rows.push(("ACTIVITY".into(), Caption));
            rows.push((
                "REACTION".into(),
                Choice(
                    Reaction::ALL
                        .iter()
                        .map(|&r| (r.name().caps(), Hit::Reaction(r), r == s.reaction))
                        .collect(),
                ),
            ));
            if s.reaction != Reaction::Still {
                rows.push((
                    "RESPOND TO".into(),
                    Choice(
                        ActivitySource::ALL
                            .iter()
                            .map(|&source| {
                                let enabled = s.react_to.enabled(source);
                                (source.name().caps(), Hit::ReactTo(source, !enabled), enabled)
                            })
                            .collect(),
                    ),
                ));
            }
        }
        if self.motion.reduced() && ((!plain && s.reaction != Reaction::Still) || (plain && s.shell == Shell::Aurora)) {
            rows.push(("".into(), Info("Reduce Motion keeps the frame still.".into())));
        }
        rows.extend([
            ("WINDOW".into(), Caption),
            (
                "OPACITY".into(),
                slider(Slider::Opacity, format!("{:.0}%", s.opacity * 100.0)),
            ),
            (
                "APPLY OPACITY TO".into(),
                Choice(vec![
                    (
                        "PANES".into(),
                        Hit::OpacityOn(OpacityOn::Panes),
                        s.opacity_on == OpacityOn::Panes,
                    ),
                    (
                        "PANES & TOOLBARS".into(),
                        Hit::OpacityOn(OpacityOn::Chrome),
                        s.opacity_on == OpacityOn::Chrome,
                    ),
                    (
                        "WHOLE WINDOW".into(),
                        Hit::OpacityOn(OpacityOn::Window),
                        s.opacity_on == OpacityOn::Window,
                    ),
                ]),
            ),
        ]);
        if !self.target.translucent() {
            rows.push(("".into(), Info("This display draws windows solid.".into())));
        }
        rows
    }
}

impl App {
    pub(super) fn frame_card(
        &mut self,
        scene: &mut Scene,
        tile: Rect,
        m: Material,
        name: &str,
        selected: bool,
        hot: f32,
    ) {
        let ink = self.theme.ink;
        let accent = self.studio_accent();
        let sample = tile.inset(self.px(6.0));
        let radius = self.px(self.surface.shell_radius.min(16.0));
        // Keep the screen pitch intact and reserve space for the fade
        // before the centered name and swatches, even at maximum width.
        let (width, spread) = if m == Material::Dither {
            let core = self.px((self.surface.shell_width + 1.0).min(8.0));
            let available = (sample.h * 0.5 - self.px(16.0) - core).max(0.0);
            (core, self.dither_fade_px(m).min(available.floor()))
        } else {
            (self.px((self.surface.shell_width + 4.0).min(10.0)), 0.0)
        };
        if selected || hot > 0.0 {
            scene.outline(
                tile,
                self.px(if selected { 2.0 } else { 1.0 }),
                if selected { accent } else { fade(ink, hot * 0.7) },
            );
        }
        scene.push(nus_render::Instance::rounded(
            sample,
            radius,
            surface::mix(self.theme.paper, ink, 0.035 + hot * 0.04),
        ));
        self.draw_frame(scene, sample, m, width, radius, spread);
        let label = if selected { self.label_strong() } else { self.label() };
        let gutter = width + self.px(4.0);
        let text = self.fit(label, name, sample.w - 2.0 * gutter);
        let mid = sample.x + sample.w * 0.5;
        let baseline = sample.y + sample.h * 0.5 - self.px(2.0);
        self.fonts.draw(
            scene,
            label,
            (mid - self.fonts.measure(label, &text) * 0.5).round(),
            baseline,
            &text,
        );
        let pigments = self.frame_colors(m);
        let chip = self.px(13.0);
        let start = mid - pigments.len() as f32 * chip * 0.5;
        for (i, c) in pigments.into_iter().enumerate() {
            let r = Rect::new(
                (start + chip * i as f32).round(),
                baseline + self.px(7.0),
                chip,
                self.px(8.0),
            );
            scene.rect(r, c);
            if crate::theme_edit::contrast(c, self.theme.paper) < 1.5 {
                scene.outline(r, self.px(1.0), fade(ink, 0.4));
            }
        }
        if selected {
            let size = self.px(17.0);
            scene.rect(Rect::new(tile.right() - size, tile.y, size, size), accent);
            self.fonts.draw_icon(
                scene,
                icons::CHECK,
                size,
                tile.right() - size,
                tile.y,
                self.on_fill(accent),
            );
        }
    }
}

impl App {
    /// Keep a catalogue entry per slider (including search targets and
    /// keyboard hits), but place related values together when there's room.
    pub(super) fn frame_slider_cell(&self, kind: Slider, x: f32, w: f32) -> (f32, f32, bool) {
        use Slider::*;
        let (column, count) = match kind {
            ShellWidth if self.surface.material == Material::Glass => (0, 3),
            Radius if self.surface.material == Material::Glass => (1, 3),
            GlassFluting => (2, 3),
            ShellWidth => (0, 2),
            Radius => (1, 2),
            DitherSize => (0, 3),
            DitherDensity => (1, 3),
            DitherSpread => (2, 3),
            Hue => (0, 3),
            Sat => (1, 3),
            Light => (2, 3),
            Angle if self.surface.shell == Shell::Aurora => (0, 3),
            Drift => (1, 3),
            Breath => (2, 3),
            _ => (0, 1),
        };
        let gap = self.px(28.0);
        let cell = ((w + gap) / count as f32).floor() - gap;
        if cell < self.px(215.0) * self.behavior.typography.ui_scale || count == 1 {
            return (x, w, true);
        }
        (x + column as f32 * (cell + gap), cell, column + 1 == count)
    }

    pub(super) fn frame_token_grid(&self, w: f32, count: usize) -> (usize, f32, f32) {
        let gap = self.px(8.0);
        let min = self
            .px(124.0)
            .max(self.fonts.measure(self.label(), "LAST STOP") + self.px(60.0));
        let cols = (((w + gap) / (min + gap)).floor() as usize).clamp(1, count.max(1));
        (
            cols,
            ((w + gap) / cols as f32 - gap).floor().min(self.px(186.0)),
            self.px(54.0),
        )
    }

    pub(super) fn draw_frame_tokens(&mut self, scene: &mut Scene, r: Rect, items: Vec<TokenTile>) {
        let (cols, width, stride) = self.frame_token_grid(r.w, items.len());
        let gap = self.px(8.0);
        let ink = self.theme.ink;
        let accent = self.studio_accent();
        for (i, (name, color, caption, hit, on)) in items.into_iter().enumerate() {
            let tile = Rect::new(
                r.x + (i % cols) as f32 * (width + gap),
                r.y + (i / cols) as f32 * stride,
                width,
                stride - gap,
            );
            let hot = self.studio_hover(scene, tile, hover_key("frame-token", i));
            let line = if on {
                accent
            } else {
                surface::mix(self.theme.paper, ink, 0.22 + hot * 0.5)
            };
            scene.outline(tile, self.px(if on { 2.0 } else { 1.0 }), line);
            let swatch = Rect::new(tile.x + gap, tile.y + gap, tile.h - gap * 2.0, tile.h - gap * 2.0);
            if let Some(c) = color {
                scene.rect(swatch, c);
                if crate::theme_edit::contrast(c, self.theme.paper) < 1.5 {
                    scene.outline(swatch, self.px(1.0), line);
                }
            } else {
                let glyph = if hit == Hit::StopAdd { "+" } else { "−" };
                let style = Style {
                    px: self.px(22.0),
                    ..self.label()
                };
                self.fonts.draw(
                    scene,
                    style,
                    swatch.x + (swatch.w - self.fonts.measure(style, glyph)) * 0.5,
                    swatch.y + self.px(22.0),
                    glyph,
                );
            }
            let label = if on { self.label_strong() } else { self.label() };
            let start = swatch.right() + self.px(10.0);
            let available = (tile.right() - start - gap).max(1.0);
            let title = self.fit(label, &name, available);
            let detail = self.fit(label, &caption, available);
            self.fonts.draw(scene, label, start, tile.y + self.px(19.0), &title);
            let sub = Style {
                color: surface::mix(self.theme.paper, ink, 0.75),
                ..self.label()
            };
            self.fonts.draw(scene, sub, start, tile.y + self.px(35.0), &detail);
            self.settings_hits.push((tile, hit));
        }
    }
}

impl App {
    fn frame_choice_leading(&self, hit: Hit) -> f32 {
        self.px(match hit {
            Hit::DitherPattern(_) => 40.0,
            Hit::ReactTo(..) => 20.0,
            _ => 0.0,
        })
    }

    pub(super) fn frame_choice_width(&self, name: &str, hit: Hit) -> f32 {
        self.fonts.measure(self.label(), name).ceil() + self.px(24.0) + self.frame_choice_leading(hit)
    }

    /// Use swatches for screens and checkboxes for independent event sources.
    /// The other choices in this tab are mutually exclusive.
    pub(super) fn draw_frame_choices(&mut self, scene: &mut Scene, r: Rect, items: Vec<(String, Hit, bool)>) {
        let ink = self.theme.ink;
        let gap = self.px(8.0);
        let mut x = r.x;
        let mut y = r.y + self.px(3.0);
        for (name, hit, on) in items {
            let w = self.frame_choice_width(&name, hit).min(r.w);
            if x > r.x && x + w > r.right() {
                x = r.x;
                y += self.px(42.0);
            }
            let chip = Rect::new(x, y, w, self.px(29.0));
            let hot = self.studio_hover(scene, chip, hover_key(&format!("frame:{hit:?}"), 0));
            let fg = if on { self.on_fill(ink) } else { ink };
            let bg = if on {
                ink
            } else {
                surface::mix(self.theme.paper, ink, 0.04 + 0.08 * hot)
            };
            scene.rect(chip, bg);
            if !on {
                scene.outline(chip, self.px(1.0), fade(ink, 0.36 + 0.42 * hot));
            }
            if let Hit::DitherPattern(pattern) = hit {
                // A filled top band makes a rectangular sample of the same
                // screen at a fixed pitch, legible even at extreme settings.
                let h = self.px(14.0);
                let patch = Rect::new(x + gap, y + self.px(7.0), self.px(34.0), h * 2.0);
                scene.push(nus_render::Instance::carapace(
                    patch,
                    nus_render::CarapaceLook {
                        material: Material::Dither.render_id(),
                        band: true,
                        signal: fg,
                        width: h,
                        radius: 0.0,
                        dither_pattern: pattern.render_id(),
                        dither_size: self.px(1.0),
                        dither_density: 0.5,
                        dither_spread: 0.0,
                        ..Default::default()
                    },
                ));
            } else if let Hit::ReactTo(..) = hit {
                let side = self.px(13.0);
                let check = Rect::new(x + gap, y + gap, side, side);
                scene.outline(check, self.px(1.0), fg);
                if on {
                    self.fonts.draw_icon(scene, icons::CHECK, side, check.x, check.y, fg);
                }
            }
            let label = Style {
                color: fg,
                ..self.label()
            };
            let start = x + self.px(12.0) + self.frame_choice_leading(hit);
            let text = self.fit(label, &name, (chip.right() - start - gap).max(1.0));
            self.fonts.draw(scene, label, start, y + self.px(18.0), &text);
            self.settings_hits.push((chip, hit));
            x += w + gap;
        }
    }
}
