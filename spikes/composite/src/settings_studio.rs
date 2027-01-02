//! Persistent navigation and direct manipulation for Look. Rows, actions,
//! saved values and search still come from the settings catalogue.
use super::*;
use nus_render::Instance;

#[derive(Default)]
pub(crate) struct Studio {
    pub(crate) gallery: super::look::Gallery,
    pub(super) fonts: super::type_studio::FontStudio,
    pub viewport: f32,
    pub(crate) cursor: super::cursor_studio::CursorStudio,
    pub(crate) icon_menu: Option<crate::app_icon::Choice>,
    pub(crate) reveal_icon_menu: bool,
    pub(super) resizing_frame: Option<Slider>,
    pub(super) frame_pixels: bool,
    underline: Option<Indicator>,
}

struct Indicator {
    x: Anim,
    width: Anim,
    row: f32,
    viewport: f32,
}

pub(super) struct Sample {
    pub theme: crate::themes::StockTheme,
    pub index: usize,
    pub selected: bool,
    pub pinned: bool,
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

// Share the spare width between the rows. Seven finishes fit as 7,
// 4 + 3 or 3 + 2 + 2 without making the last material a full-width tile.
fn material_rows(count: usize, capacity: usize) -> impl ExactSizeIterator<Item = usize> {
    let rows = count.div_ceil(capacity);
    (0..rows).map(move |row| count / rows + usize::from(row < count % rows))
}

impl App {
    pub(crate) fn studio_hover(&mut self, scene: &Scene, rect: Rect, key: u64) -> f32 {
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

    pub(crate) fn studio_accent(&self) -> Color {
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
        let mut y = self.appearance_header(scene, area, title_h, compact);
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
        if self.look_tab == LOOK_PRESETS && self.studio.gallery.slot.is_none() {
            y = self.theme_toolbar(scene, area, y, compact);
        }
        y
    }

    pub(super) fn studio_samples_grid(&self, w: f32) -> (usize, f32) {
        grid(w, self.px(if w < self.px(440.0) { 184.0 } else { 220.0 }), self.px(16.0))
    }

    // A single strip on desktop. Wrap into balanced lines before clipping
    // names when the settings pane is narrow or the UI font is large.
    fn material_layout(&self, items: &[(String, Hit, bool)], w: f32) -> (usize, f32) {
        let widest = items
            .iter()
            .map(|(name, _, _)| self.fonts.measure(self.label_strong(), name))
            .fold(0.0, f32::max);
        (grid(w, widest.ceil() + self.px(14.0), 0.0).0, self.px(44.0))
    }

    pub(super) fn material_strip_height(&self, items: &[(String, Hit, bool)], w: f32) -> f32 {
        let (capacity, height) = self.material_layout(items, w);
        height * material_rows(items.len(), capacity).len() as f32
    }

    pub(super) fn material_strip(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        items: &[(String, Hit, bool)],
    ) {
        let (capacity, height) = self.material_layout(items, r.w);
        let mut items = items.iter().enumerate();
        for (row, cols) in material_rows(items.len(), capacity).enumerate() {
            let edge = |i: usize| r.x + (r.w * i as f32 / cols as f32).round();
            let y = r.y + row as f32 * height;
            scene.hline(r.x, y + height - self.px(1.0), r.w, self.px(1.0), self.theme.tint);
            for (col, (i, (name, hit, selected))) in items.by_ref().take(cols).enumerate() {
                let tile = Rect::new(edge(col), y, edge(col + 1) - edge(col), height);
                if scene.clip().is_some_and(|clip| clip.intersect(&tile).h <= 0.0) {
                    continue;
                }
                let hot = self.studio_hover(scene, tile, hover_key("studio-material", i));
                let style = if *selected {
                    let accent = self.studio_accent();
                    scene.hline(tile.x, tile.bottom() - self.px(2.0), tile.w, self.px(2.0), accent);
                    Style { color: accent, ..self.label_strong() }
                } else {
                    self.label()
                };
                if hot > 0.0 {
                    scene.rect(tile, fade(style.color, hot * 0.08));
                }
                let text = self.fit(style, name, (tile.w - self.px(6.0)).max(1.0));
                let left = tile.x + ((tile.w - self.fonts.measure(style, &text)) * 0.5).round();
                self.fonts.draw(scene, style, left, y + height * 0.5 + style.px * 0.32, &text);
                self.settings_hits.push((tile, *hit));
            }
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
            Slider::Motion | Slider::Opacity if text.contains('·') => self.px(224.0),
            Slider::SplashHold => self.px(48.0),
            Slider::Drift => self.px(130.0),
            _ => self.px(106.0),
        };
        let frame = self.look_tab == LOOK_SURFACE && kind != Slider::SplashHold;
        let full_track = matches!(kind, Slider::Font(_)) || kind.cursor_step().is_some();
        let label_w = reserve.min(r.w * 0.54);
        let w = if frame || full_track { (r.w - 2.0 * pad).max(1.0) }
            else { (r.w - label_w - self.px(38.0)).max(self.px(34.0)) };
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
        if frame {
            let text = self.fit(label, text.split(" · ").next().unwrap_or(text), r.w);
            let pos = r.right() - self.fonts.measure(label, &text);
            self.fonts.draw(scene, label, pos, r.y - self.px(13.0), &text);
        } else if !full_track {
            let pos = x + w + self.px(19.0);
            let cap = self.fit(label, text, (r.right() - pos).max(1.0));
            self.fonts.draw(scene, label, pos, y + label.px * 0.35, &cap);
        }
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
    fn material_grid_balances_the_last_row_without_losing_any_controls() {
        let count = Material::ALL.len();
        for capacity in 1..=count + 2 {
            let rows: Vec<_> = material_rows(count, capacity).collect();
            assert_eq!(rows.iter().sum::<usize>(), count);
            assert!(rows.iter().all(|&n| (1..=capacity).contains(&n)));
            assert!(rows[0] - rows.last().unwrap() <= 1);
        }
        assert_eq!(material_rows(7, 3).collect::<Vec<_>>(), [3, 2, 2]);
        assert_eq!(material_rows(7, 6).collect::<Vec<_>>(), [4, 3]);
    }

    #[test]
    fn gallery_uses_full_rows_without_clipping() {
        for width in 100..=1600 {
            let (count, w) = grid(width as f32, 220.0, 16.0);
            let remaining = width as f32 - w * count as f32 - 16.0 * (count - 1) as f32;
            assert!(count >= 1 && w >= 1.0 && remaining >= 0.0 && remaining < count as f32);
        }
    }
}
