//! Persisted desktop icon selection; Mercury ownership is independent of wearing it.
use crate::settings::Hit;
use nus_render::text::icons;
use nus_render::{
    dock_icon::{self, Face},
    Color, Rect, Scene, Style,
};
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Choice {
    #[default]
    Automatic,
    Newsreader,
    Plex,
    Silkscreen,
    PlexItalic,
    Bungee,
    Rubik,
    Mercury,
}
impl Choice {
    pub const ALL: [Self; 8] = [
        Self::Automatic,
        Self::Newsreader,
        Self::Plex,
        Self::Silkscreen,
        Self::PlexItalic,
        Self::Bungee,
        Self::Rubik,
        Self::Mercury,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Newsreader => "Newsreader",
            Self::Plex => "Plex",
            Self::Silkscreen => "Silkscreen",
            Self::PlexItalic => "Plex Italic",
            Self::Bungee => "Bungee",
            Self::Rubik => "Rubik Mono",
            Self::Mercury => "Mercury",
        }
    }
    pub fn face(self) -> Face {
        match self {
            Self::Plex => Face::Plex,
            Self::Silkscreen => Face::Silkscreen,
            Self::PlexItalic => Face::PlexItalic,
            Self::Bungee => Face::Bungee,
            Self::Rubik => Face::Rubik,
            _ => Face::Newsreader,
        }
    }
    pub const STANDARD: [Self; 6] = [
        Self::Newsreader,
        Self::Plex,
        Self::PlexItalic,
        Self::Silkscreen,
        Self::Bungee,
        Self::Rubik,
    ];

    // Automatic is retained on disk for compatibility. Only old profiles
    // which previously claimed Mercury used to resolve it to the metal icon.
    fn resolve(self, eligible: bool, claimed: bool) -> Self {
        match self {
            Self::Mercury if !eligible => Self::Newsreader,
            Self::Automatic if eligible && claimed => Self::Mercury,
            Self::Automatic => Self::Newsreader,
            explicit => explicit,
        }
    }
    pub fn resolved(self) -> Self {
        self.resolve(crate::mercury::earned(), crate::mercury::legacy_claimed())
    }
    pub fn mercury(self) -> bool {
        self.resolved() == Self::Mercury
    }
    /// Terminus keeps the packaged red orbit against its white letter. An
    /// edited accent, Mercury's seam and other themes still use the Space color.
    pub(crate) fn orbit(self, preset: &str, signal: Color) -> Color {
        if self != Self::Mercury && preset == crate::themes::TERMINUS && signal == [1.; 4] {
            nus_render::theme::signal::RED
        } else {
            signal
        }
    }
    fn render(self, size: u32, signal: Color) -> Vec<u8> {
        if self.mercury() {
            crate::mercury::icon_with_signal(size, signal)
        } else {
            dock_icon::render(size, signal, self.face())
        }
    }
}
static SELECTED: AtomicU8 = AtomicU8::new(0);
pub fn select(choice: Choice) {
    SELECTED.store(choice as u8, Ordering::Relaxed);
}
pub fn selected() -> Choice {
    Choice::ALL[usize::from(SELECTED.load(Ordering::Relaxed)).min(7)]
}
pub fn mercury() -> bool {
    selected().mercury()
}
pub fn face() -> Face {
    selected().face()
}
pub struct Preview {
    choice: Choice,
    signal: Color,
    earned: bool,
    size: u32,
    bind: Arc<wgpu::BindGroup>,
}
pub(crate) const KIT_URL: &str = "https://cbassuarez.com/nus.dev/icons/";

impl crate::app::App {
    pub(crate) fn standard_icon_signal(&self) -> Color {
        Choice::Newsreader.orbit(&self.preset_name, self.surface.signal)
    }

    pub(crate) fn selected_icon_signal(&self) -> Color {
        self.behavior.app_icon.resolved().orbit(&self.preset_name, self.surface.signal)
    }

    // A secondary window belongs to its opener, which may not be the app
    // currently driving the process-wide Dock icon.
    pub(crate) fn window_icon(&self) -> Option<winit::window::Icon> {
        if cfg!(target_os = "macos") { return None; }
        let choice = self.behavior.app_icon.resolved();
        let signal = choice.orbit(&self.preset_name, self.surface.signal);
        winit::window::Icon::from_rgba(choice.render(64, signal), 64, 64).ok()
    }

    fn icon_texture(&mut self, choice: Choice) -> Arc<wgpu::BindGroup> {
        let signal = choice.orbit(&self.preset_name, self.surface.signal);
        let earned = crate::mercury::earned();
        let native_size = (self.px(136.0).ceil() as u32)
            .max(128)
            .next_power_of_two()
            .min(1024);
        // Mercury and Standard can have different colors on the same card row.
        self.icon_previews.retain(|p| {
            (p.choice != choice || p.signal == signal) && p.earned == earned && p.size == native_size
        });
        let bind = if let Some(p) = self.icon_previews.iter().find(|p| p.choice == choice) {
            p.bind.clone()
        } else {
            let size = native_size;
            let rgba = if choice == Choice::Mercury {
                crate::mercury::icon_with_signal(size, signal)
            } else {
                choice.render(size, signal)
            };
            let bgra: Vec<u8> = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], p[3]])
                .collect();
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("app icon choice"),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Bgra8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bgra,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size * 4),
                    rows_per_image: Some(size),
                },
                wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
            );
            let bind = (self.bind_texture)(&tex);
            self.icon_previews.push(Preview {
                choice,
                signal,
                earned,
                size,
                bind: bind.clone(),
            });
            bind
        };
        bind
    }
    pub(crate) fn standard_icon(&self) -> Choice {
        [self.behavior.app_icon, self.behavior.standard_icon]
            .into_iter()
            .find(|c| Choice::STANDARD.contains(c))
            .unwrap_or(Choice::Newsreader)
    }

    pub(crate) fn icon_states(&self) -> Vec<(Hit, bool)> {
        let mercury = self.behavior.app_icon.mercury();
        let standard = self.standard_icon();
        let mut states = vec![(Hit::IconMenu, !mercury)];
        if crate::mercury::earned() {
            states.push((Hit::AppIcon(Choice::Mercury), mercury));
        }
        states.extend(
            Choice::STANDARD.map(|face| (Hit::IconFace(face), !mercury && face == standard)),
        );
        states
    }

    pub(crate) fn choose_icon(&mut self, choice: Choice) {
        if choice == Choice::Automatic || (choice == Choice::Mercury && !crate::mercury::earned()) {
            return;
        }
        self.behavior.standard_icon = if choice == Choice::Mercury {
            self.standard_icon()
        } else {
            choice
        };
        self.behavior.app_icon = choice;
        self.studio.icon_menu = None;
        select(choice);
        self.refresh_icon();
        self.dirty = true;
    }

    pub(crate) fn dismiss_icon_menu(&mut self) {
        self.studio.icon_menu = None;
        self.settings_focus = self
            .settings_hits
            .iter()
            .position(|(_, h)| *h == Hit::IconMenu);
        self.dirty = true;
    }

    pub(crate) fn icon_menu_key(&mut self, key: &winit::keyboard::Key) -> bool {
        use winit::keyboard::{Key, NamedKey::*};
        let focused = self
            .settings_focus
            .and_then(|i| self.settings_hits.get(i))
            .is_some_and(|(_, h)| *h == Hit::IconMenu);
        if self.studio.icon_menu.is_none()
            && focused
            && matches!(key, Key::Named(ArrowUp | ArrowDown))
        {
            self.studio.icon_menu = Some(self.standard_icon());
            self.studio.reveal_icon_menu = true;
            self.dirty = true;
            return true;
        }
        let Some(chosen) = self.studio.icon_menu else {
            return false;
        };
        let faces = Choice::STANDARD;
        let index = faces.iter().position(|f| *f == chosen).unwrap_or_default();
        let next = match key {
            Key::Named(ArrowUp | ArrowLeft) => (index + faces.len() - 1) % faces.len(),
            Key::Named(ArrowDown | ArrowRight) => (index + 1) % faces.len(),
            Key::Named(Home) => 0,
            Key::Named(End) => faces.len() - 1,
            Key::Named(Enter | Space) => {
                self.choose_icon(chosen);
                self.dismiss_icon_menu();
                self.save_prefs();
                return true;
            }
            Key::Named(Tab) => {
                self.dismiss_icon_menu();
                return false;
            }
            Key::Named(Escape) => {
                self.dismiss_icon_menu();
                return true;
            }
            _ => return false,
        };
        self.studio.icon_menu = Some(faces[next]);
        self.studio.reveal_icon_menu = true;
        self.dirty = true;
        true
    }

    // The menu cursor only affects the card preview. Even a legacy
    // Automatic preference must survive a hover followed by Escape.
    pub(crate) fn preview_icon_at(&mut self, x: f32, y: f32) {
        if self.studio.icon_menu.is_none() {
            return;
        }
        if let Some((_, Hit::IconFace(face))) = self
            .settings_hits
            .iter()
            .find(|(rect, hit)| matches!(hit, Hit::IconFace(_)) && rect.contains(x, y))
        {
            self.studio.icon_menu = Some(*face);
        }
    }

    fn icon_menu_row(&self) -> f32 {
        // Leave room for the large live preview above the six thumbnails.
        let available = self.studio.viewport - self.px(212.) - self.px(8.);
        (available / Choice::STANDARD.len() as f32)
            .floor()
            .clamp(self.px(34.), self.px(56.))
    }

    fn icon_menu_height(&self) -> f32 {
        if self.studio.icon_menu.is_some() {
            self.icon_menu_row() * Choice::STANDARD.len() as f32
        } else {
            0.
        }
    }

    // Keep the whole list in view if possible. In short panes track the
    // keyboard cursor without forcing the user back while they scroll.
    pub(crate) fn icon_menu_scroll_delta(&self, area: Rect, viewport: Rect) -> f32 {
        let Some(cursor) = self.studio.icon_menu else {
            return 0.;
        };
        let row = self.icon_menu_row();
        let top = area.y + self.px(212.);
        let (start, end) = if viewport.h >= self.icon_menu_height() + self.px(212.) + self.px(8.) {
            (
                area.y - self.px(4.),
                top + self.icon_menu_height() + self.px(4.),
            )
        } else if viewport.h >= self.icon_menu_height() + self.px(46.) {
            (
                top - self.px(42.),
                top + self.icon_menu_height() + self.px(4.),
            )
        } else {
            let index = Choice::STANDARD
                .iter()
                .position(|f| *f == cursor)
                .unwrap_or(0);
            let y = top + row * index as f32;
            (y, y + row)
        };
        (start - viewport.y).min(0.) + (end - viewport.bottom()).max(0.)
    }

    fn icon_stacked(&self, width: f32) -> bool {
        crate::mercury::earned() && width < self.px(458.)
    }

    pub(crate) fn icon_choices_height(&self, width: f32) -> f32 {
        self.px(212.)
            + self.icon_menu_height()
            + if self.icon_stacked(width) {
                self.px(226.)
            } else {
                0.
            }
    }

    pub(crate) fn draw_icon_choices(&mut self, scene: &mut Scene, r: Rect) {
        let clip = scene.clip();
        let eligible = crate::mercury::earned();
        let standard = self.standard_icon();
        let gap = self.px(14.);
        let stacked = self.icon_stacked(r.w);
        let w = if stacked {
            r.w
        } else {
            ((r.w - gap) * 0.5).max(self.px(205.)).min(r.w)
        };
        let h = self.px(212.);
        let top = Rect::new(r.x, r.y, w, h);
        let ink = self.theme.ink;
        let accent = self.studio_accent();
        let selected = self.behavior.app_icon.resolved();
        let open = self.studio.icon_menu.is_some();
        let preview = self.studio.icon_menu.unwrap_or(standard);
        for (i, choice) in [standard, Choice::Mercury].into_iter().enumerate() {
            let metal = choice == Choice::Mercury;
            if metal && !eligible {
                continue;
            }
            let tile = if !metal {
                top
            } else if stacked {
                Rect::new(r.x, r.y + h + gap + self.icon_menu_height(), w, h)
            } else {
                Rect::new(r.x + w + gap, r.y, w, h)
            };
            let active = choice == selected;
            let pad = self.px(14.);
            // The entire Standard card is a single dropdown trigger. Only
            // Mercury has a separate action for playing the animation.
            let footer_h = self.px(42.);
            let footer = Rect::new(tile.x, tile.bottom() - footer_h, w, footer_h);
            let card = if metal {
                Rect::new(tile.x, tile.y, w, h - footer_h)
            } else {
                tile
            };
            let expanded = !metal && open;
            let hot = self.studio_hover(scene, card, 0x8f03_1200 + i as u64);
            scene.rect(
                tile,
                crate::app::fade(
                    if active { accent } else { ink },
                    (if active { 0.055 } else { 0.012 }) + hot * 0.045,
                ),
            );
            scene.outline(
                tile,
                self.px(if active || expanded { 2. } else { 1. }),
                if expanded {
                    ink
                } else if active {
                    accent
                } else {
                    crate::app::fade(ink, 0.30 + 0.35 * hot)
                },
            );
            let mark = Rect::new(
                tile.right() - pad - self.px(18.),
                tile.y + pad,
                self.px(18.),
                self.px(18.),
            );
            if active && (!expanded || preview == selected) {
                scene.rect(mark, accent);
                self.fonts.draw_icon(
                    scene,
                    icons::CHECK,
                    mark.w,
                    mark.x,
                    mark.y,
                    self.on_fill(accent),
                );
            }
            let title = if metal { "Mercury" } else { "Standard" };
            self.fonts.draw(
                scene,
                self.ui_strong(),
                tile.x + pad,
                tile.y + self.px(28.),
                title,
            );
            if metal {
                let tag = self.label();
                let text = crate::mercury::label();
                if w > self.px(162.) + self.fonts.measure(tag, text) {
                    let x = mark.x - pad - self.fonts.measure(tag, text);
                    self.fonts.draw(scene, tag, x, tile.y + self.px(28.), text);
                }
            }
            let size = self.px(132. + hot * 4.).min(w - self.px(14.)).max(1.);
            let bind = self.icon_texture(if metal { choice } else { preview });
            scene.texture(
                Rect::new(
                    tile.x + (w - size) * 0.5,
                    tile.y + self.px(104.) - size * 0.5,
                    size,
                    size,
                ),
                bind,
                clip,
            );
            scene.layer(clip);
            let (text, glyph, hover) = if metal {
                self.settings_hits.push((card, Hit::AppIcon(choice)));
                self.settings_hits.push((footer, Hit::Mercury));
                (
                    "Watch reveal",
                    icons::PLAY,
                    self.studio_hover(scene, footer, 0x8f03_1210),
                )
            } else {
                self.settings_hits.push((tile, Hit::IconMenu));
                (preview.name(), icons::CARET_DOWN, hot)
            };
            if expanded {
                scene.rect(footer, ink);
            } else if metal {
                scene.rect(footer, crate::app::fade(ink, 0.07 * hover));
                scene.hline(
                    footer.x,
                    footer.y,
                    footer.w,
                    self.px(1.),
                    crate::app::fade(ink, 0.18),
                );
            }
            let color = if expanded { self.on_fill(ink) } else { ink };
            let style = Style { color, ..self.ui() };
            let label = self.fit(style, text, (footer.w - self.px(56.)).max(1.));
            self.fonts.draw(
                scene,
                style,
                footer.x + pad,
                footer.y + footer.h * 0.5 + style.px * 0.34,
                &label,
            );
            let glyph_size = self.px(16.);
            self.fonts.draw_icon(
                scene,
                glyph,
                glyph_size,
                footer.right() - pad - glyph_size,
                footer.y + (footer.h - glyph_size) * 0.5,
                color,
            );
        }
        if let Some(cursor) = self.studio.icon_menu {
            let y = top.bottom();
            let menu = Rect::new(top.x, y, top.w, self.icon_menu_height());
            scene.rect(menu, self.theme.paper);
            let row_h = self.icon_menu_row();
            for (i, face) in Choice::STANDARD.into_iter().enumerate() {
                let row = Rect::new(menu.x, y + i as f32 * row_h, menu.w, row_h);
                if face == cursor {
                    scene.rect(row, crate::app::fade(accent, 0.15));
                }
                let thumb = self.icon_texture(face);
                let size = row.h - self.px(2.);
                scene.texture(
                    Rect::new(
                        row.x + self.px(10.),
                        row.y + (row.h - size) / 2.,
                        size,
                        size,
                    ),
                    thumb,
                    clip,
                );
                scene.layer(clip);
                let label = Rect::new(
                    row.x + size + self.px(20.),
                    row.y,
                    (row.w - size - self.px(58.)).max(1.),
                    row.h,
                );
                let style = self.ui();
                let name = self.fit(style, face.name(), label.w);
                self.fonts.draw(
                    scene,
                    style,
                    label.x,
                    label.y + label.h * 0.5 + style.px * 0.34,
                    &name,
                );
                if face == selected {
                    self.fonts.draw_icon(
                        scene,
                        icons::CHECK,
                        self.px(15.),
                        row.right() - self.px(30.),
                        row.y + (row.h - self.px(15.)) * 0.5,
                        accent,
                    );
                }
                self.settings_hits.push((row, Hit::IconFace(face)));
            }
            scene.outline(menu, self.px(2.), ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_choices_roundtrip_and_remain_distinct() {
        for choice in Choice::ALL {
            assert_eq!(
                serde_json::from_str::<Choice>(&serde_json::to_string(&choice).unwrap()).unwrap(),
                choice
            );
        }
        assert_ne!(
            Choice::Plex.render(32, [1., 0., 0., 1.]),
            Choice::Newsreader.render(32, [1., 0., 0., 1.])
        );
    }
    #[test]
    fn terminus_keeps_the_packaged_orbit_for_every_standard_face() {
        use crate::themes::TERMINUS;
        use nus_render::theme::signal::{BLUE, RED};

        let theme = crate::themes::stock().into_iter().find(|t| t.name == TERMINUS).unwrap();
        let white = theme.surface.signal;
        assert_eq!(white, [1.; 4]);
        for face in Choice::STANDARD {
            assert_eq!(face.orbit(TERMINUS, white), RED);
            assert_eq!(face.orbit(TERMINUS, BLUE), BLUE);
            assert_eq!(face.orbit("blueprint", white), white);
        }
        assert_eq!(Choice::Mercury.orbit(TERMINUS, white), white);
    }
    #[test]
    fn membership_and_icon_preference_are_separate() {
        use Choice::*;
        for earned in [true, false] {
            assert_eq!(Automatic.resolve(earned, false), Newsreader);
            for f in Choice::STANDARD {
                assert_eq!(f.resolve(earned, true), f);
            }
        }
        assert_eq!(Automatic.resolve(true, true), Mercury);
        assert_eq!(Mercury.resolve(true, false), Mercury);
        assert_eq!(Mercury.resolve(false, true), Newsreader);
        assert_eq!(Automatic.resolve(false, true), Newsreader);
    }
}
