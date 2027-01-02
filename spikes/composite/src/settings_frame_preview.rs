//! The inspection surface uses the window's live colors, phase and physical
//! dimensions. Magnification and the pixel grid never enter the saved look.
use super::*;
use nus_render::{theme::hex, Instance, Mode};

impl App {
    fn frame_caption(&self, material: Material) -> (String, String) {
        let s = &self.surface;
        let title = material.name().caps();
        let detail = match material {
            Material::Glass if s.glass_fluting > 0.0 => {
                return (
                    s.glass_cut.name().caps(),
                    format!(
                        "{} glass  /  {} face",
                        s.glass_finish.name().caps(),
                        s.glass_face.name().caps()
                    ),
                )
            }
            Material::Glass => format!("{} glass  /  Smooth", s.glass_finish.name().caps()),
            Material::Dither => {
                return (
                    s.dither_pattern.name().caps(),
                    format!(
                        "{}  /  {:.0}% density",
                        match s.dither_fade {
                            DitherFade::Both => "Both edges",
                            DitherFade::Desktop => "Fade to desktop",
                            DitherFade::Inside => "Fade to inside",
                            DitherFade::Even => "Even coverage",
                        },
                        s.dither_density * 100.0
                    ),
                )
            }
            Material::Mercury if self.motion.reduced() => "Reduced motion".into(),
            Material::Mercury
                if s.mercury_flow == MercuryFlow::Paused || s.mercury_ripple == 0.0 =>
            {
                "Still".into()
            }
            Material::Mercury => format!(
                "{}  /  {:.2}×",
                s.mercury_flow.name().caps(),
                s.mercury_speed
            ),
            Material::Enamel => format!("Glazed silver  /  {:.0}% gold trim", s.gold_trim * 100.0),
            Material::Clasp => format!("Metal corners  /  {:.0} px arms", s.clasp_length),
            Material::OpenCorners => "Four open corner marks".into(),
            Material::Plain => s.shell.name().caps(),
        };
        (title, detail)
    }

    pub(super) fn draw_frame_preview(&mut self, scene: &mut Scene, r: Rect) {
        let old = scene.clip();
        let clip = old.map_or(r, |c| c.intersect(&r));
        if clip.h <= 0.0 || clip.w <= 0.0 {
            return;
        }
        scene.layer(Some(clip));
        let material = self.inspected_material();
        let plain = material == Material::Plain;
        let pixels = self.studio.frame_pixels && !plain;
        let paper = self.theme.mode == Mode::Paper;
        let dark = hex(0x090a0e);
        let text = hex(0xf6f3ec);
        let bar = if plain { 0.0 } else { self.px(42.0) };
        let photo = Rect::new(r.x, r.y, r.w, r.h - bar);
        let side = photo.w.min(photo.h);
        let width = self.px(self.surface.shell_width);
        let radius = self.px(self.surface.shell_radius);
        let spread = self.dither_fade_px(material);
        let pad = (side * 0.055).clamp(self.px(9.0), self.px(26.0));
        let label = Style {
            color: text,
            ..self.label()
        };
        scene.rect(r, dark);
        if plain {
            let plate = Rect::new(
                photo.x + photo.w * 0.075,
                photo.y + photo.h * 0.095,
                photo.w * 0.85,
                photo.h * 0.54,
            );
            let zoom = (plate.w / self.px(112.0)).min(plate.h / self.px(54.0));
            scene.push(Instance::rounded(
                plate,
                radius * zoom,
                if paper { hex(0xf4efe5) } else { hex(0x25262e) },
            ));
            self.draw_frame(scene, plate, material, width * zoom, radius * zoom, 0.0);
        } else {
            let look = self.material_look(material, width, radius, spread);
            scene.push(Instance::frame_inspector(photo, look, pixels, paper));
        }
        if !pixels {
            let plate = plain || material == Material::Dither;
            let mark = Style {
                font: self.f.wordmark,
                px: side * 0.14,
                tracking: 0.0,
                color: if paper { hex(0x29272a) } else { hex(0xe5e1dc) },
            };
            let x =
                r.x + r.w * if plate { 0.5 } else { 0.57 } - self.fonts.measure(mark, "nus") * 0.5;
            let y = r.y + photo.h * if plate { 0.365 } else { 0.53 } + mark.px * 0.24;
            self.fonts.draw(scene, mark, x, y, "nus");
        }

        let (name, caption) = self.frame_caption(material);
        let available = photo.w - 2.0 * pad;
        let mut title = Style {
            font: self.f.wordmark,
            px: (side * 0.135).min(self.px(74.0)),
            color: text,
            tracking: 0.0,
        };
        title.px *= (available / self.fonts.measure(title, &name)).min(1.0);
        let base = photo.bottom() - pad;
        let compact = photo.h < self.px(175.0);
        let baseline = if compact { base } else { base - label.px * 1.9 };
        self.fonts.draw(scene, title, r.x + pad, baseline, &name);
        if !compact {
            let caption = self.fit(label, &caption, available);
            self.fonts.draw(scene, label, r.x + pad, base, &caption);
        }
        if !plain {
            let drag = Hit::FrameInspect(photo.x, photo.w);
            let interactive =
                drag.frame_slider(&self.surface).is_some() && self.surface.material == material;
            if interactive {
                self.settings_hits.push((photo.intersect(&clip), drag));
            }
            let gap = self.px(8.0);
            let w = (self.fonts.measure(label, "Surface") + gap * 3.0).min((r.w - gap * 2.0) * 0.5);
            let top = photo.bottom();
            scene.rect(Rect::new(r.x, top, r.w, self.px(1.0)), hex(0x36363e));
            let mut x = r.x + gap;
            let y = top + bar * 0.5 + label.px * 0.35;
            for (value, name) in [(false, "Surface"), (true, "Pixels")] {
                let button = Rect::new(x, top + gap, w, bar - gap * 2.0);
                let selected = value == pixels;
                scene.rect(button, if selected { text } else { hex(0x27282e) });
                let style = Style {
                    color: if selected { dark } else { text },
                    ..label
                };
                let left = x + (w - self.fonts.measure(style, name)) * 0.5;
                self.fonts.draw(scene, style, left, y, name);
                let hit = button.intersect(&clip);
                if hit.h > 0.0 {
                    self.settings_hits.push((hit, Hit::FramePixels(value)));
                }
                x += w;
            }
            let hint = if !interactive {
                "Hold Space to preview"
            } else if material == Material::Dither {
                "Drag for density"
            } else {
                "Drag to move light"
            };
            if x + gap * 3.0 + self.fonts.measure(label, hint) <= r.right() {
                self.fonts.draw(
                    scene,
                    Style {
                        color: hex(0xc1c1c8),
                        ..label
                    },
                    x + gap * 2.0,
                    y,
                    hint,
                );
            }
        }
        scene.layer(old);
    }
}
