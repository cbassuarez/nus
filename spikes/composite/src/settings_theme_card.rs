//! A small, static Workspace drawn from the candidate's own colors and fonts.
//! No theme installation, live shell, or window activity is needed for a card.
use super::*;
use crate::fonts::Weight;
use crate::surface::Surface;
use crate::themes::StockTheme;
use nus_render::{CarapaceLook, FontId, Instance, Theme};

// The audition's matching empty and filled pins share a silhouette. Give
// them separate atlas keys so toggling a pin requires no new geometry.
const PIN: (&str, &str) = (
    "workspace-theme-pin",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M15 3l6 6-3 1-4 5v4l-9-9h4l5-4zM9 15l-6 6"/></svg>"#,
);
const PINNED: (&str, &str) = (
    "workspace-theme-pinned",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M15 3l6 6-3 1-4 5v4l-9-9h4l5-4zM9 15l-6 6"/></svg>"#,
);

// settings_click takes the first exact match. Give the corner button
// priority without adding a second keyboard stop for the rest of the card.
fn targets(r: Rect, index: usize, scale: f32) -> [(Rect, Hit); 2] {
    let w = (40.0 * scale).round().min(r.w);
    let h = (46.0 * scale).round().min(r.h);
    let pin = Rect::new(r.right() - w, r.bottom() - h, w, h);
    [(pin, Hit::FooterTheme(index)), (r, Hit::Preset(index))]
}

/// Use the same shader paths as the live frame at rest, with thickness
/// bounded to leave room for the contents of the miniature.
fn window_frame(scene: &mut Scene, r: Rect, s: &Surface, theme: &Theme, scale: f32) -> Rect {
    let band = s.shell == Shell::Band;
    let radius = (s.shell_radius.clamp(0.0, 16.0) * scale).round();
    let width = if band {
        4.0
    } else {
        s.shell_width.clamp(2.0, 4.0)
    };
    let width = (width * scale).round().max(1.0);
    let spread = s.spread_px(s.material, scale).min((8.0 * scale).round());
    let extent = width + spread;
    let pane = if band {
        Rect::new(r.x, r.y + extent, r.w, r.h - extent)
    } else {
        r.inset(extent)
    };
    if s.material.has_transmission() {
        scene.push(Instance::rounded(
            pane,
            (radius - extent).max(0.0),
            theme.paper,
        ));
    } else {
        scene.push(Instance::rounded(r, radius, theme.paper));
    }
    if s.material != Material::Plain {
        scene.push(Instance::carapace(
            r,
            CarapaceLook {
                radius,
                width,
                dither_spread: spread,
                ..s.frame_look(s.material, theme.ink, scale)
            },
        ));
    } else if band {
        let clip = scene.clip();
        let top = Rect::new(r.x, r.y, r.w, width);
        scene.layer(Some(clip.map_or(top, |c| c.intersect(&top))));
        scene.push(Instance::rounded(r, radius, s.signal));
        scene.layer(clip);
    } else if s.shell == Shell::Stroke {
        scene.push(Instance::stroke(r, radius, width, s.signal, None, 0.0));
    } else {
        scene.push(Instance::stroke_stops(
            r,
            radius,
            width,
            &s.ramp(theme.ink),
            s.angle,
            0.0,
            s.shell == Shell::Aurora,
        ));
    }
    pane
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn workspace_theme_card(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        index: usize,
        theme: &StockTheme,
        active: bool,
        preview: bool,
        pinned: bool,
    ) {
        let hits = targets(r, index, self.scale);
        let pin = hits[0].0;
        self.settings_hits.extend(hits);
        let clip = scene.clip();
        let outline = r.inset(-self.px(4.0));
        if clip.is_some_and(|c| {
            let visible = c.intersect(&outline);
            visible.w <= 0.0 || visible.h <= 0.0
        }) {
            return;
        }
        if pin.contains(self.mouse.0, self.mouse.1) {
            let anchor = clip.map_or(pin, |c| pin.intersect(&c));
            let tip = if pinned {
                "Unpin from the sidebar’s Look menu"
            } else {
                "Pin to the sidebar’s Look menu"
            };
            self.offer_tip(hover_key("theme-pin-tip", index), anchor, tip.into());
        }
        let selected = preview || (active && self.studio.gallery.trial.is_none());
        let ink = self.theme.ink;
        let pick = if pin.contains(self.mouse.0, self.mouse.1) {
            Rect::new(r.x, r.y, 0.0, 0.0)
        } else {
            r
        };
        let hot = self.studio_hover(scene, pick, hover_key("workspace-theme", index));
        let pin_hot = self.studio_hover(scene, pin, hover_key("workspace-pin", index));
        if selected {
            scene.outline(outline, self.px(2.0), ink);
        }
        if hot > 0.0 {
            scene.rect(r, fade(ink, 0.07 * hot));
        }
        scene.outline(r, self.px(1.0), fade(ink, 0.32 + 0.68 * hot));

        let narrow = r.w < self.px(206.0);
        let pad = self.px(if narrow { 6.0 } else { 8.0 });
        let window = Rect::new(
            r.x + pad,
            r.y + pad,
            r.w - 2.0 * pad,
            r.h - pad - self.px(51.0),
        );
        let resolved = theme.resolved();
        let colors = studio::palette(&resolved);
        let pane = window_frame(scene, window, &theme.surface, &resolved, self.scale);
        if pane.w > 0.0 && pane.h > 0.0 {
            // Palettes without a VisualStyle inherit the current typography,
            // just as they do in App::install_theme.
            let (ui, term, bold) = if let Some(v) = &theme.visual {
                let system = &v.typography.system;
                (
                    self.font_face(v.ui, v.ui_weight, &system[0]),
                    self.font_face(v.terminal, v.terminal_weight, &system[1]),
                    self.font_face(v.terminal, Weight::Bold, &system[1]),
                )
            } else {
                let system = self.behavior.typography.system[1].clone();
                (
                    self.f.ui,
                    self.f.term,
                    self.font_face(self.behavior.term_font, Weight::Bold, &system),
                )
            };
            scene.layer(Some(clip.map_or(pane, |c| c.intersect(&pane))));
            let cap = Rect::new(pane.x, pane.y, pane.w, self.px(30.0));
            self.theme_window_header(scene, cap, ui, &resolved, theme.surface.signal);
            let shell = Rect::new(pane.x, cap.bottom(), pane.w, pane.bottom() - cap.bottom());
            self.theme_shell_example(scene, shell, term, bold, &resolved, colors);
            scene.layer(clip);
        }

        let x = window.x + self.px(3.0);
        let center = r.bottom() - self.px(32.0);
        let mut right = pin.x - self.px(2.0);
        let name = Style {
            font: self.f.strong,
            px: self.px(13.0),
            color: ink,
            tracking: 0.0,
        };
        if active || preview {
            let status = Style {
                font: self.f.ui,
                px: self.scale * 10.5,
                ..name
            };
            let label = if preview { "Preview" } else { "In use" };
            let label_w = self.fonts.measure(status, label);
            let check = self.px(14.0);
            if preview
                || self.fonts.measure(name, &theme.name) + label_w + check + self.px(12.0)
                    <= right - x
            {
                right -= label_w;
                self.fonts
                    .draw(scene, status, right, center + status.px * 0.35, label);
                right -= self.px(4.0);
            }
            if !preview {
                right -= check;
                self.fonts
                    .draw_icon(scene, icons::CHECK, check, right, center - check * 0.5, ink);
            }
            right -= self.px(6.0);
        }
        let title = self.fit_as_is(name, theme.name.as_str(), (right - x).max(0.0));
        self.fonts
            .draw_as_is(scene, name, x, center + name.px * 0.35, &title);
        let strip = self
            .px(if narrow { 60.0 } else { 84.0 })
            .min((pin.x - x).max(0.0));
        for (i, color) in colors.into_iter().enumerate() {
            let edge = |n: usize| x + (strip * n as f32 / 6.0).round();
            scene.rect(
                Rect::new(
                    edge(i),
                    r.bottom() - self.px(17.0),
                    edge(i + 1) - edge(i),
                    self.px(6.0),
                ),
                color,
            );
        }
        if pin_hot > 0.0 {
            scene.rect(pin.inset(self.px(4.0)), fade(ink, pin_hot * 0.12));
        }
        let size = self.px(17.0);
        let icon = if pinned { PINNED } else { PIN };
        let color = if pinned {
            ink
        } else {
            fade(ink, 0.73 + 0.27 * pin_hot)
        };
        self.fonts.draw_icon(
            scene,
            icon,
            size,
            pin.x + (pin.w - size) * 0.5,
            pin.y + (pin.h - size) * 0.5,
            color,
        );
    }

    fn theme_window_header(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        ui: FontId,
        t: &Theme,
        signal: Color,
    ) {
        let narrow = r.w < self.px(190.0);
        let pad = self.px(if narrow { 7.0 } else { 10.0 });
        let gap = self.px(if narrow { 5.0 } else { 7.0 });
        let mid = r.y + r.h * 0.5;
        let hair = self.px(1.0);
        scene.hline(
            r.x,
            r.bottom() - hair,
            r.w,
            hair,
            surface::mix(t.paper, t.ink, 0.31),
        );
        let mark = Style {
            font: self.f.wordmark,
            px: self.px(18.0),
            color: t.ink,
            tracking: 0.0,
        };
        let mut x = r.x + pad;
        x += self.fonts.draw(scene, mark, x, mid + self.px(5.5), "nus") + gap;
        let icon = self.px(13.0);
        let mut end = r.right() - pad - icon;
        let split = Rect::new(
            end + self.px(1.5),
            mid - self.px(4.0),
            self.px(10.0),
            self.px(8.0),
        );
        scene.outline(split, hair, t.ink);
        scene.vline(
            split.x + (split.w - hair) * 0.5,
            split.y,
            split.h,
            hair,
            t.ink,
        );
        if r.w >= self.px(150.0) {
            end -= icon + gap;
            self.fonts
                .draw_icon(scene, icons::SEARCH, icon, end, mid - icon * 0.5, t.ink);
        }
        if r.w >= self.px(140.0) {
            let badge = Style {
                font: self.f.strong,
                px: self.px(9.0),
                color: nus_render::oklch::on(signal, t.paper, t.ink, 4.5),
                tracking: 0.0,
            };
            let w = self.fonts.measure(badge, "01") + self.px(8.0);
            let h = self.px(15.0);
            scene.rect(Rect::new(x, mid - h * 0.5, w, h), signal);
            self.fonts
                .draw(scene, badge, x + self.px(4.0), mid + badge.px * 0.35, "01");
            x += w + gap;
        }
        let style = Style {
            font: ui,
            px: self.px(11.0),
            ..mark
        };
        let text = self.fit(style, "Studio", (end - gap - x).max(0.0));
        self.fonts
            .draw(scene, style, x, mid + style.px * 0.35, &text);
    }

    fn theme_shell_example(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        font: FontId,
        bold: FontId,
        t: &Theme,
        colors: [Color; 6],
    ) {
        let narrow = r.w < self.px(190.0);
        let pad = self.px(if narrow { 7.0 } else { 12.0 });
        let gap = self.px(if narrow { 3.0 } else { 7.0 });
        let px = self.px(if narrow { 11.0 } else { 12.0 });
        let line = (px * 1.45 + self.px(3.0)).min(r.h / 3.0);
        let ink = Style {
            font,
            px,
            color: t.ink,
            tracking: 0.0,
        };
        let path = Style {
            font: bold,
            color: colors[4],
            ..ink
        };
        let prompt = Style {
            color: colors[1],
            ..ink
        };
        let pass = Style {
            color: colors[2],
            ..ink
        };
        let time = Style {
            px: self.px(11.0),
            color: surface::mix(t.ink, t.paper, 0.28),
            ..ink
        };
        let x = r.x + pad;
        let mid = r.y + r.h * 0.5;
        let base = mid + px * 0.35;
        let end = r.right() - pad;
        let prefix =
            self.fonts.measure(path, "~/nus") + self.fonts.measure(prompt, "$") + gap * 2.0;
        let dir = if x + prefix + self.fonts.measure(ink, "cargo test") <= end {
            "~/nus"
        } else {
            "~"
        };
        let mut pos = x + self.fonts.draw(scene, path, x, base - line, dir) + gap;
        pos += self.fonts.draw(scene, prompt, pos, base - line, "$") + gap;
        self.fonts.draw(scene, ink, pos, base - line, "cargo test");
        let check = self.px(14.0);
        self.fonts
            .draw_icon(scene, icons::CHECK, check, x, mid - check * 0.5, pass.color);
        let text_x = x + check + self.px(5.0);
        let time_x =
            text_x + self.fonts.draw(scene, pass, text_x, base, "12 passed") + self.px(10.0);
        if time_x + self.fonts.measure(time, "0.4s") <= end {
            self.fonts
                .draw(scene, time, time_x, mid + time.px * 0.35, "0.4s");
        }
        let caret_x = x + self.fonts.draw(scene, prompt, x, base + line, "$") + gap;
        scene.rect(
            Rect::new(
                caret_x.round(),
                (mid + line - px * 0.53).round(),
                (px * 0.57).round(),
                (px * 1.06).round(),
            ),
            t.ink,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_wins_the_corner_and_the_rest_selects_the_theme() {
        for scale in [1.0, 1.5, 2.0] {
            for (w, h) in [(184.0, 176.0), (340.0, 190.0)] {
                let r = Rect::new(12.0, 20.0, w * scale, h * scale);
                let hits = targets(r, 7, scale);
                let at = |x, y| {
                    hits.iter()
                        .find(|(rect, _)| rect.contains(x, y))
                        .map(|(_, hit)| *hit)
                };
                let pin = hits[0].0;
                assert_eq!(
                    at(r.right() - scale * 20.0, r.bottom() - scale * 23.0),
                    Some(Hit::FooterTheme(7))
                );
                assert_eq!(at(pin.x, pin.y), Some(Hit::FooterTheme(7)));
                assert_eq!(at(pin.x - 1.0, pin.y), Some(Hit::Preset(7)));
                assert_eq!(at(pin.x, pin.y - 1.0), Some(Hit::Preset(7)));
                assert_eq!(at(r.x + r.w * 0.5, r.y + r.h * 0.5), Some(Hit::Preset(7)));
                assert_eq!(at(r.right(), r.bottom()), None);
            }
        }
    }

    #[test]
    fn miniature_frame_respects_the_gallery_clip_and_candidate_ramp() {
        let mut scene = Scene::new();
        let clip = Rect::new(0.0, 22.0, 180.0, 300.0);
        let r = Rect::new(8.0, 20.0, 168.0, 120.0);
        let theme = Theme::paper();
        let mut surface = Surface {
            shell: Shell::Band,
            ..Default::default()
        };
        scene.layer(Some(clip));
        let pane = window_frame(&mut scene, r, &surface, &theme, 1.0);
        assert_eq!(pane, Rect::new(8.0, 24.0, 168.0, 116.0));
        assert_eq!(scene.clip(), Some(clip));
        assert_eq!(
            scene.layers().last().unwrap().clip,
            Some(Rect::new(8.0, 22.0, 168.0, 2.0))
        );
        surface.shell = Shell::Stroke;
        surface.material = Material::Glass;
        surface.stops = vec![theme.ink, theme.paper];
        window_frame(&mut scene, r, &surface, &theme, 1.0);
        assert_eq!(scene.instances().last().unwrap().color, theme.ink);
        assert_eq!(scene.clip(), Some(clip));
    }

    #[test]
    fn miniature_keeps_the_saved_cut_and_only_reserves_active_fades() {
        let mut scene = Scene::new();
        let rect = Rect::new(8.0, 20.0, 168.0, 120.0);
        let theme = Theme::paper();
        let mut s = Surface {
            shell: Shell::Stroke,
            shell_width: 4.0,
            material: Material::Glass,
            glass_cut: GlassCut::Channel,
            glass_face: GlassFace::Reverse,
            glass_finish: GlassFinish::Prismatic,
            glass_grooves: 4.0,
            frame_light: -0.75,
            ..Default::default()
        };
        window_frame(&mut scene, rect, &s, &theme, 1.0);
        let expected = Instance::carapace(
            rect,
            CarapaceLook {
                radius: 0.0,
                width: 4.0,
                ..s.frame_look(Material::Glass, theme.ink, 1.0)
            },
        );
        assert_eq!(scene.instances().last().unwrap().extra, expected.extra);
        s.material = Material::Dither;
        s.dither_fade = DitherFade::Even;
        assert_eq!(window_frame(&mut scene, rect, &s, &theme, 1.0), rect.inset(4.0));
        s.dither_fade = DitherFade::Inside;
        assert_eq!(window_frame(&mut scene, rect, &s, &theme, 1.0), rect.inset(12.0));
    }

    #[test]
    fn pin_states_have_distinct_atlas_entries() {
        let mut fonts = nus_render::FontSystem::new();
        let off = fonts.icon(PIN, 34.0).unwrap();
        let on = fonts.icon(PINNED, 34.0).unwrap();
        assert_ne!(off.uv, on.uv);
    }
}
