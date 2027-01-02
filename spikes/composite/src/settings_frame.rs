//! Look → Frame. The material under inspection never enters the profile.
//! Color edits use the same token selection, slider and swatch hits as Colors.
use super::*;

pub(super) fn light_label(light: f32) -> String {
    let offset = (light * 100.0).round() as i32;
    match offset {
        0 => "Center".into(),
        n if n < 0 => format!("{}% left", -n),
        n => format!("{n}% right"),
    }
}

fn options<T: Copy + PartialEq>(
    values: &[T], selected: T, hit: fn(T) -> Hit, label: fn(T) -> &'static str,
) -> Control {
    Control::Choice(
        values.iter().map(|&v| (label(v).caps(), hit(v), selected == v)).collect(),
    )
}

impl Hit {
    /// The sample is a second drag target for an existing control. Always
    /// edit the applied material, never the one temporarily under the pointer.
    pub(crate) fn frame_slider(self, surface: &surface::Surface) -> Option<Slider> {
        match self {
            Self::Slider(kind, ..) => Some(kind),
            Self::FrameInspect(..) => match surface.material {
                Material::Dither => Some(Slider::DitherDensity),
                Material::Enamel | Material::Glass | Material::Mercury | Material::Clasp => Some(Slider::FrameLight),
                Material::Plain | Material::OpenCorners => None,
            },
            _ => None,
        }
    }
}

impl Slider {
    /// Keyboard and assistive controls must both cross exactly one detent.
    pub(crate) fn frame_step(self) -> Option<f32> {
        use Slider::*;
        Some(match self {
            ShellWidth | DitherSize => 1.0 / 11.0,
            DitherDensity => 1.0 / 95.0,
            DitherSpread => 1.0 / 48.0,
            GlassSpacing => 1.0 / 32.0,
            GlassGrooves => 1.0 / 4.0,
            ClaspLength => 1.0 / 40.0,
            MercurySpeed => 1.0 / 35.0,
            FrameLight => 1.0 / 200.0,
            Radius | Angle => 1.0 / 24.0,
            Drift => 1.0 / 50.0,
            Breath => 1.0 / 20.0,
            GlassFluting | MercuryRipple | GoldTrim => 0.01,
            _ => return None,
        })
    }
}

impl App {
    fn show_flow_speed(&self) -> bool {
        self.surface.mercury_flow != MercuryFlow::Paused && self.surface.mercury_ripple > 0.0 && !self.motion.reduced()
    }

    pub(crate) fn display_material(&self) -> Material {
        if self.look_tab == LOOK_SURFACE && self.settings_pane().is_some_and(|p| p.section == SEC_LOOK) {
            self.inspected_material()
        } else {
            self.surface.material
        }
    }

    /// draw_settings temporarily owns the pane, so settings_view is empty
    /// while painting the inspector. Consult the freshly laid out hits.
    pub(super) fn inspected_material(&self) -> Material {
        let saved = self.surface.material;
        if self.tooltip_blocked() { return saved; }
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
            ("FRAME COLORS".into(), Tokens(tiles, true)),
            ("SUGGESTED COLORS".into(), Tokens(self.frame_swatches(current), false)),
            ("FRAME STYLE".into(), Choice(styles)),
        ];
        // Place all material choices together, then their dimensions and light.
        let mut sliders = vec![
            (
                if s.material == Material::Dither && s.dither_fade != DitherFade::Even {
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
        match s.material {
            Material::Dither => {
                rows.extend([
                    (
                        "DITHER PATTERN".into(),
                        options(&DitherPattern::ALL, s.dither_pattern, Hit::DitherPattern, DitherPattern::name),
                    ),
                    (
                        "FADE EDGES".into(),
                        options(DitherFade::ALL, s.dither_fade, Hit::DitherFade, DitherFade::name),
                    ),
                ]);
                sliders.extend([
                    ("CELL SIZE".into(), slider(Slider::DitherSize, format!("{} px", s.dither_size))),
                    (
                        "DENSITY".into(),
                        slider(Slider::DitherDensity, format!("{:.0}%", s.dither_density * 100.0)),
                    ),
                ]);
                if s.dither_fade != DitherFade::Even {
                    sliders.push((
                        "FADE SPAN".into(),
                        slider(Slider::DitherSpread, format!("{} px", s.dither_spread)),
                    ));
                }
            }
            Material::Glass => {
                rows.push((
                    "GLASS FINISH".into(),
                    options(GlassFinish::ALL, s.glass_finish, Hit::GlassFinish, GlassFinish::name),
                ));
                rows.push((
                    "GLASS CUT".into(),
                    options(GlassCut::ALL, s.glass_cut, Hit::GlassCut, GlassCut::name),
                ));
                // Keep the depth track fixed at zero. Choosing a cut or face
                // on polished glass switches the relief back on.
                rows.push((
                    "CUT FACE".into(),
                    options(GlassFace::ALL, s.glass_face, Hit::GlassFace, GlassFace::name),
                ));
                let depth = if s.glass_fluting == 0.0 { "Smooth".into() } else { format!("{:.0}%", s.glass_fluting * 100.0) };
                sliders.push(("CUT DEPTH".into(), slider(Slider::GlassFluting, depth)));
                if s.glass_fluting > 0.0 {
                    if s.glass_cut == GlassCut::Channel {
                        sliders.push(("GROOVES".into(), slider(Slider::GlassGrooves, s.glass_grooves.to_string())));
                    } else {
                        sliders.push(("SPACING".into(), slider(Slider::GlassSpacing, format!("{} px", s.glass_spacing))));
                    }
                }
            }
            Material::Enamel => sliders.push((
                "GOLD TRIM".into(),
                slider(Slider::GoldTrim, format!("{:.0}%", s.gold_trim * 100.0)),
            )),
            Material::Mercury => {
                rows.push((
                    "MERCURY FLOW".into(),
                    options(MercuryFlow::ALL, s.mercury_flow, Hit::MercuryFlow, MercuryFlow::name),
                ));
                sliders.push((
                    "RIPPLE".into(),
                    slider(Slider::MercuryRipple, format!("{:.0}%", s.mercury_ripple * 100.0)),
                ));
                if self.show_flow_speed() {
                    sliders.push(("FLOW SPEED".into(), slider(Slider::MercurySpeed, format!("{:.2}×", s.mercury_speed))));
                }
            }
            Material::Clasp => sliders.push((
                "ARM LENGTH".into(),
                slider(Slider::ClaspLength, format!("{} px", s.clasp_length)),
            )),
            Material::Plain | Material::OpenCorners => {}
        }
        rows.extend(sliders);
        if matches!(s.material, Material::Glass | Material::Enamel | Material::Mercury | Material::Clasp) {
            rows.push(("FRAME LIGHT".into(), slider(Slider::FrameLight, light_label(s.frame_light))));
        }
        rows.extend(self.color_sliders(&name, current));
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
        let flow = s.material == Material::Mercury && s.mercury_flow != MercuryFlow::Paused;
        if self.motion.reduced() && (flow || (!plain && s.reaction != Reaction::Still) || (plain && s.shell == Shell::Aurora)) {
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
    /// The preview and the material strip live outside the inspector's
    /// scroll layer. In a small pane both move into the normal row flow.
    pub(super) fn frame_workspace(
        &mut self, scene: &mut Scene, area: Rect, rows: &[(String, Control)],
    ) -> Option<Rect> {
        let options = rows.iter().find_map(|(_, control)| match control {
            Control::Choice(items) if matches!(items.first(), Some((_, Hit::Material(_), _))) => Some(items),
            _ => None,
        })?;
        let strip_h = self.material_strip_height(options, area.w);
        let y = area.y + strip_h + self.px(16.0);
        let gap = self.px(28.0);
        let left = ((area.w - gap) * 0.52).floor();
        let right = area.w - gap - left;
        let available = area.bottom() - y;
        if right < self.px(360.0) || available < self.px(240.0) {
            return None;
        }
        self.material_strip(scene, Rect::new(area.x, area.y, area.w, strip_h), options);
        self.draw_frame_preview(scene, Rect::new(area.x, y, left, available - self.px(16.0)));
        Some(Rect::new(area.x + left + gap, y, right, available))
    }

    pub(super) fn stacked_frame_height(&self, w: f32) -> f32 {
        (w * 0.52).clamp(self.px(170.0), self.px(300.0))
    }

    /// Keep a catalogue entry per slider (including search targets and
    /// keyboard hits), but place related values together when there's room.
    pub(super) fn frame_slider_cell(&self, kind: Slider, x: f32, w: f32) -> (f32, f32, bool) {
        use Slider::*;
        let (column, count) = match kind {
            ShellWidth | GlassFluting | GoldTrim | ClaspLength | MercuryRipple => (0, 2),
            Radius | GlassSpacing | GlassGrooves | MercurySpeed => (1, 2),
            FrameLight if matches!(self.surface.material, Material::Enamel | Material::Clasp)
                || (self.surface.material == Material::Glass && self.surface.glass_fluting == 0.0)
                || (self.surface.material == Material::Mercury && !self.show_flow_speed()) => (1, 2),
            DitherSize if self.surface.dither_fade == DitherFade::Even => (0, 2),
            DitherDensity if self.surface.dither_fade == DitherFade::Even => (1, 2),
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
        let gap = self.px(22.0);
        let cell = ((w + gap) / count as f32).floor() - gap;
        let min = match kind {
            DitherSize | DitherDensity | DitherSpread => 132.0,
            Hue | Sat | Light | Angle | Drift | Breath => 215.0,
            _ => 166.0,
        };
        if cell < self.px(min) * self.behavior.typography.ui_scale || count == 1 {
            return (x, w, true);
        }
        (x + column as f32 * (cell + gap), cell, column + 1 == count)
    }

    pub(super) fn frame_swatches_grid(&self, width: f32, count: usize) -> (usize, f32, f32, f32) {
        let gap = self.px(5.0);
        let n = (((width + gap) / (self.px(23.0) + gap)).floor() as usize).clamp(1, count.max(1));
        (n, ((width + gap) / n as f32 - gap).floor().min(self.px(52.0)), self.px(27.0), gap)
    }

    pub(super) fn draw_frame_swatches(&mut self, scene: &mut Scene, r: Rect, items: Vec<TokenTile>) {
        let (cols, width, height, gap) = self.frame_swatches_grid(r.w, items.len());
        for (i, (_, color, _, hit, on)) in items.into_iter().enumerate() {
            let Some(c) = color else { continue };
            let tile = Rect::new(
                r.x + (i % cols) as f32 * (width + gap),
                r.y + (i / cols) as f32 * (height + gap),
                width, height,
            );
            let hot = self.studio_hover(scene, tile, hover_key("frame-swatch", i));
            scene.rect(tile, c);
            if on || hot > 0.0 {
                scene.outline(tile, self.px(2.0), fade(self.on_fill(c), if on { 1.0 } else { hot }));
                scene.outline(tile, self.px(1.0), self.theme.ink);
            } else if crate::theme_edit::contrast(c, self.theme.paper) < 1.5 {
                scene.outline(tile, self.px(1.0), fade(self.theme.ink, 0.35));
            }
            self.settings_hits.push((tile, hit));
        }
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
    fn frame_choice_leading(&self, hit: Hit, samples: bool) -> f32 {
        self.px(match hit {
            Hit::DitherPattern(_) | Hit::DitherFade(_) | Hit::GlassFinish(_) | Hit::GlassCut(_) | Hit::GlassFace(_) if samples => 36.0,
            Hit::ReactTo(..) => 20.0,
            _ => 0.0,
        })
    }

    fn frame_choice_width(&self, name: &str, hit: Hit, samples: bool) -> f32 {
        self.fonts.measure(self.label(), name).ceil() + self.px(18.0) + self.frame_choice_leading(hit, samples)
    }

    /// Use small material samples only when the whole segmented row fits.
    /// Otherwise keep the labels, then move the heading above the choices.
    pub(super) fn frame_choices_width(&self, items: &[(String, Hit, bool)], samples: bool) -> f32 {
        items.iter().map(|(text, hit, _)| self.frame_choice_width(text, *hit, samples)).sum()
    }

    pub(super) fn frame_choices_height(&self, items: &[(String, Hit, bool)], w: f32) -> f32 {
        let widths: Vec<_> = items.iter().map(|(text, h, _)| self.frame_choice_width(text, *h, false)).collect();
        self.px(46.0) * wrap_count(&widths, 0.0, w) as f32
    }

    /// Crop a band of the actual material shader for each option. A common
    /// pitch and density make the Dither examples legible at every setting.
    fn sample_frame_choice(&self, hit: Hit, h: f32, ink: Color) -> Option<nus_render::CarapaceLook> {
        let s = &self.surface;
        let mut look = match hit {
            Hit::DitherPattern(pattern) => nus_render::CarapaceLook {
                material: Material::Dither.render_id(),
                signal: ink,
                width: h,
                dither_pattern: pattern.render_id(),
                dither_size: self.px(1.0),
                dither_density: 0.5,
                ..Default::default()
            },
            Hit::DitherFade(fade) => {
                let spread = if fade == DitherFade::Even { 0.0 } else { self.px(10.0) };
                nus_render::CarapaceLook {
                    signal: ink,
                    width: h - spread,
                    dither_fade: fade.render_id(),
                    dither_spread: spread,
                    dither_size: self.px(1.0),
                    dither_density: 0.75,
                    ..s.frame_look(Material::Dither, self.theme.ink, self.scale)
                }
            }
            Hit::GlassFinish(_) | Hit::GlassCut(_) | Hit::GlassFace(_) => {
                let mut glass = s.frame_look(Material::Glass, self.theme.ink, self.scale);
                glass.width = h;
                match hit {
                    Hit::GlassFinish(f) => glass.glass_finish = f.render_id(),
                    Hit::GlassCut(c) => glass.glass_cut = c.render_id(),
                    Hit::GlassFace(f) => glass.glass_reverse = f == GlassFace::Reverse,
                    _ => unreachable!(),
                }
                if glass.glass_fluting == 0.0 && !matches!(hit, Hit::GlassFinish(_)) {
                    glass.glass_fluting = 0.8;
                }
                glass
            }
            _ => return None,
        };
        look.band = true;
        look.radius = 0.0;
        Some(look)
    }

    /// Use swatches for screens and checkboxes for independent event sources.
    /// The other choices in this tab are mutually exclusive.
    pub(super) fn draw_frame_choices(&mut self, scene: &mut Scene, r: Rect, items: Vec<(String, Hit, bool)>) {
        let ink = self.theme.ink;
        let samples = self.frame_choices_width(&items, true) <= r.w;
        let total = self.frame_choices_width(&items, samples);
        let spare = ((r.w - total) / items.len().max(1) as f32).max(0.0).floor();
        let mut x = r.x;
        let mut y = r.y + self.px(3.0);
        let last = items.len().saturating_sub(1);
        for (i, (name, hit, on)) in items.into_iter().enumerate() {
            let mut w = (self.frame_choice_width(&name, hit, samples) + spare).min(r.w);
            if x > r.x && x + w > r.right() {
                x = r.x;
                y += self.px(46.0);
            }
            if i == last && total <= r.w { w = r.right() - x; }
            let chip = Rect::new(x, y, w, self.px(34.0));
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
            let label = Style { color: fg, ..self.label() };
            let leading = self.frame_choice_leading(hit, samples);
            let text = self.fit(label, &name, (w - leading - self.px(8.0)).max(1.0));
            let start = (x + (w - self.fonts.measure(label, &text) - leading) * 0.5).round();
            let h = self.px(14.0);
            if let Hit::ReactTo(..) = hit {
                let side = self.px(13.0);
                let check = Rect::new(start, y + self.px(10.0), side, side);
                scene.outline(check, self.px(1.0), fg);
                if on {
                    self.fonts.draw_icon(scene, icons::CHECK, side, check.x, check.y, fg);
                }
            } else if samples {
                if let Some(look) = self.sample_frame_choice(hit, h, fg) {
                    let patch = Rect::new(start, y + self.px(10.0), self.px(28.0), h * 2.0);
                    scene.push(nus_render::Instance::carapace(patch, look));
                }
            }
            self.fonts.draw(scene, label, start + leading, y + self.px(17.0) + label.px * 0.32, &text);
            self.settings_hits.push((chip, hit));
            x += w;
        }
    }
}
