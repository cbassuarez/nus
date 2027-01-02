//! Appearance lives above every Look tab. Changing which system slot is
//! being edited never repurposes the gallery or changes its card order.
use super::*;
use nus_render::Mode;

type Icon = (&'static str, &'static str);

fn mode_parts(mode: Option<bool>) -> (&'static str, Icon) {
    match mode {
        None => ("System", icons::DESKTOP),
        Some(false) => ("Light", icons::SUN),
        Some(true) => ("Dark", icons::MOON),
    }
}

impl App {
    fn theme_label(&mut self, scene: &mut Scene, rect: Rect, text: &str, strong: bool) {
        if rect.w < self.px(12.0) {
            return;
        }
        let style = Style {
            tracking: 0.0,
            ..if strong {
                self.label_strong()
            } else {
                self.label()
            }
        };
        let text = self.fit_as_is(style, text, rect.w);
        self.fonts.draw_as_is(
            scene,
            style,
            rect.x,
            (rect.y + rect.h * 0.5 + style.px * 0.35).round(),
            &text,
        );
    }

    fn theme_button(&mut self, scene: &mut Scene, r: Rect, hit: Hit, text: &str, on: bool) {
        let ink = self.theme.ink;
        let hot = self.studio_hover(scene, r, hover_key(&format!("appearance:{hit:?}"), 0));
        if on {
            scene.rect(r, ink);
        } else {
            scene.rect(r, fade(ink, 0.025 + hot * 0.08));
            scene.outline(r, self.px(1.0), fade(ink, 0.38 + hot * 0.54));
        }
        let color = if on { self.on_fill(ink) } else { ink };
        let style = Style {
            color,
            tracking: 0.0,
            ..if on {
                self.label_strong()
            } else {
                self.label()
            }
        };
        let icon = match hit {
            Hit::Appearance => Some(mode_parts(self.appearance_mode()).1),
            Hit::Theme(m) => Some(mode_parts(m).1),
            Hit::ThemeSlot(dark) => Some(mode_parts(Some(dark)).1),
            Hit::UndoTheme => Some(icons::UNDO),
            Hit::UseTheme => Some(icons::CHECK),
            Hit::CancelTheme => Some(icons::CARET_LEFT),
            _ => None,
        };
        let drop = matches!(hit, Hit::Appearance | Hit::ThemeSlot(_));
        let size = self.px(15.0);
        let gap = self.px(6.0);
        let tail = if drop { size + gap } else { 0.0 };
        let room = (r.w - tail - gap * 2.0).max(1.0);
        let icon = icon.filter(|_| {
            self.fonts.measure(style, text) + size + gap < room || matches!(hit, Hit::ThemeSlot(_))
        });
        let lead = if icon.is_some() { size + gap } else { 0.0 };
        let label = self.fit_as_is(style, text, (room - lead).max(1.0));
        let mut x = if matches!(hit, Hit::ThemeSlot(_)) {
            r.x + self.px(10.0)
        } else {
            r.x + (r.w - self.fonts.measure(style, &label) - lead - tail) * 0.5
        };
        let cy = r.y + r.h * 0.5;
        if let Some(icon) = icon {
            self.fonts
                .draw_icon(scene, icon, size, x, cy - size * 0.5, color);
            x += lead;
        }
        self.fonts.draw_as_is(
            scene,
            style,
            x.round(),
            (cy + style.px * 0.35).round(),
            &label,
        );
        if drop {
            self.fonts.draw_icon(
                scene,
                if on { icons::CLOSE } else { icons::CARET_DOWN },
                size,
                r.right() - size - gap,
                cy - size * 0.5,
                color,
            );
        }
        self.settings_hits.push((r, hit));
    }

    pub(super) fn appearance_header(
        &mut self,
        scene: &mut Scene,
        area: Rect,
        title_h: f32,
        compact: bool,
    ) -> f32 {
        let cy = area.y + title_h * 0.5;
        let h = self.px(if compact { 30.0 } else { 34.0 });
        let expanded = self.studio.gallery.expanded;
        let w = self.px(110.0).min(area.w * 0.48);
        let trigger = Rect::new(area.right() - w, cy - h * 0.5, w, h);
        let mode = self.appearance_mode();
        self.theme_button(
            scene,
            trigger,
            Hit::Appearance,
            mode_parts(mode).0,
            expanded,
        );

        self.offer_tip(
            hover_key("appearance-menu", 0),
            trigger,
            "Choose Light, Dark or System and set the two system themes".into(),
        );
        let (committed_mode, palette) = self
            .studio
            .gallery
            .committed
            .unwrap_or_else(|| (self.theme.mode, studio::palette(&self.theme)));
        let mut right = trigger.x - self.px(16.0);
        let left = area.x + self.px(if compact { 70.0 } else { 110.0 });
        let side = self.px(if compact { 11.0 } else { 14.0 });
        if right - left >= 6.0 * side + self.px(116.0) {
            right -= 6.0 * side;
            for (i, col) in palette.into_iter().enumerate() {
                scene.rect(
                    Rect::new(right + i as f32 * side, cy - side * 0.5, side, side),
                    col,
                );
            }
            right -= self.px(12.0);
        }
        let name = self.preset_name.clone();
        let st = Style {
            tracking: 0.0,
            ..self.label_strong()
        };
        let name_w = self
            .fonts
            .measure(st, &name)
            .ceil()
            .min((right - left).max(0.0));
        right -= name_w;
        self.theme_label(
            scene,
            Rect::new(right, area.y, name_w, title_h),
            &name,
            true,
        );
        let status = if mode.is_some() {
            "In use"
        } else if committed_mode == Mode::Ink {
            "System · dark"
        } else {
            "System · light"
        };
        let dim = Style {
            tracking: 0.0,
            color: surface::mix(self.theme.paper, self.theme.ink, 0.68),
            ..self.label()
        };
        let sx = right - self.px(10.0) - self.fonts.measure(dim, status);
        if sx > left {
            self.fonts
                .draw_as_is(scene, dim, sx, cy + dim.px * 0.35, status);
        }

        let y = area.y + title_h;
        if !expanded {
            return y;
        }
        let gap = self.px(8.0);
        let stacked = area.w < self.px(730.0);
        let mode_w = if stacked { area.w } else { self.px(310.0) };
        let mode_y = y + gap;
        let width = (mode_w - 2.0 * self.px(2.0)) / 3.0;
        for (i, value) in [Some(false), Some(true), None].into_iter().enumerate() {
            let r = Rect::new(area.x + i as f32 * (width + self.px(2.0)), mode_y, width, h);
            self.theme_button(
                scene,
                r,
                Hit::Theme(value),
                mode_parts(value).0,
                mode == value,
            );
        }
        let x = if stacked {
            area.x
        } else {
            area.x + mode_w + gap * 2.0
        };
        let slot_y = if stacked { mode_y + h + gap } else { mode_y };
        let width = (area.right() - x - gap) * 0.5;
        for (i, dark) in [false, true].into_iter().enumerate() {
            let rect = Rect::new(x + i as f32 * (width + gap), slot_y, width, h);
            let name = self.system_themes.choice(dark).name;
            let text = if width > self.px(184.0) {
                format!("{} · {name}", mode_parts(Some(dark)).0)
            } else {
                name
            };
            self.theme_button(
                scene,
                rect,
                Hit::ThemeSlot(dark),
                &text,
                self.studio.gallery.slot == Some(dark),
            );
        }
        slot_y + h + gap
    }

    pub(super) fn theme_toolbar(
        &mut self,
        scene: &mut Scene,
        area: Rect,
        y: f32,
        compact: bool,
    ) -> f32 {
        let h = self.px(if compact { 40.0 } else { 48.0 });
        let gap = self.px(8.0);
        let mut right = area.right();
        let mut button = |app: &mut Self, hit, text, w: f32, on| {
            right -= app.px(w);
            let r = Rect::new(right, y + gap, app.px(w), h - gap * 1.5);
            app.theme_button(scene, r, hit, text, on);
            right -= gap;
        };
        let trial = self
            .studio
            .gallery
            .trial
            .as_ref()
            .map(|t| (t.name.clone(), t.port, t.prefers_ink));
        let mut extra = 0.0;
        let guide = if let Some((name, port, dark)) = trial {
            let system = self.behavior.follow_os_theme;
            let long = system && area.w >= self.px(346.0);
            let action = if long {
                "Use instead of System"
            } else if system {
                "Use & stop System"
            } else {
                "Use theme"
            };
            button(
                self,
                Hit::UseTheme,
                action,
                if long {
                    204.0
                } else if system {
                    146.0
                } else {
                    118.0
                },
                true,
            );
            button(self, Hit::CancelTheme, "Back", 76.0, false);
            if port {
                let mut x = area.x;
                let mut by = y + gap;
                let variants = self.px(154.0);
                if right - x < variants + gap + self.px(84.0) {
                    extra = h;
                    by += h;
                    self.theme_label(scene, Rect::new(x, y, right - x, h), &name, true);
                    self.theme_label(
                        scene,
                        Rect::new(x, y + h, area.w - variants - gap, h),
                        "Color variant",
                        false,
                    );
                    x = area.right() - variants;
                } else {
                    let room = right - x - variants - gap;
                    let text = if room >= self.px(175.0) {
                        format!("Previewing {name}")
                    } else {
                        name
                    };
                    self.theme_label(scene, Rect::new(x, y, room, h), &text, false);
                    x = right - variants;
                }
                for ink in [false, true] {
                    self.theme_button(
                        scene,
                        Rect::new(x, by, self.px(76.0), h - gap * 1.5),
                        Hit::ThemeVariant(ink),
                        mode_parts(Some(ink)).0,
                        dark == ink,
                    );
                    x += self.px(78.0);
                }
                return y + h + extra;
            }
            if area.w < self.px(430.0) {
                name
            } else {
                format!("Previewing {name}")
            }
        } else if self.studio.gallery.undo.is_some() {
            button(self, Hit::UndoTheme, "Undo", 88.0, false);
            format!("{} in use", self.preset_name)
        } else {
            "Select a theme to preview".into()
        };
        self.theme_label(
            scene,
            Rect::new(area.x, y + gap * 0.25, right - area.x, h),
            &guide,
            false,
        );
        y + h
    }

    pub(super) fn theme_slot_picker(&mut self, scene: &mut Scene, r: Rect, dark: bool) -> f32 {
        let assigned = self.system_themes.choice(dark).name;
        let title = format!(
            "Choose a theme for {} mode",
            if dark { "dark" } else { "light" }
        );
        let gap = self.px(10.0);
        let row = self.px(50.0);
        self.theme_label(scene, Rect::new(r.x, r.y, r.w, self.px(40.0)), &title, true);
        let start = r.y + self.px(42.0);
        let cols = ((r.w + gap) / (self.px(286.0) + gap)).floor().max(1.0) as usize;
        let width = (r.w - gap * (cols - 1) as f32) / cols as f32;
        let mut bottom = start;
        for (n, (i, t)) in look::slot_themes(dark).enumerate() {
            let card = Rect::new(
                r.x + (n % cols) as f32 * (width + gap),
                start + (n / cols) as f32 * (row + gap),
                width,
                row,
            );
            bottom = card.bottom();
            if scene
                .clip()
                .is_some_and(|clip| clip.intersect(&card).h <= 0.0)
            {
                continue;
            }
            let on = assigned == t.name;
            let hot = self.studio_hover(scene, card, hover_key("system-theme", i));
            let resolved = t.resolved();
            scene.rect(card, resolved.paper);
            let st = Style {
                color: resolved.ink,
                tracking: 0.0,
                ..self.label_strong()
            };
            let side = self.px(11.0);
            let label = self.fit_as_is(st, &t.name, (width - side * 6.0 - self.px(62.0)).max(0.0));
            let cy = card.y + row * 0.5;
            self.fonts
                .draw_as_is(scene, st, card.x + self.px(13.0), cy + st.px * 0.35, &label);
            for (j, col) in studio::palette(&resolved).into_iter().enumerate() {
                scene.rect(
                    Rect::new(
                        card.right() - self.px(34.0) - (6 - j) as f32 * side,
                        cy - side * 0.5,
                        side,
                        side,
                    ),
                    col,
                );
            }
            if on {
                self.fonts.draw_icon(
                    scene,
                    icons::CHECK,
                    self.px(16.0),
                    card.right() - self.px(24.0),
                    cy - self.px(8.0),
                    resolved.ink,
                );
            }
            scene.outline(card, self.px(1.0), fade(self.theme.ink, 0.45 + hot * 0.55));
            if on {
                scene.outline(card.inset(-self.px(3.0)), self.px(2.0), self.theme.ink);
            }
            self.settings_hits.push((card, Hit::SystemTheme(dark, i)));
        }
        bottom
    }

    pub(super) fn theme_shortcuts(&mut self, scene: &mut Scene, r: Rect, cards: &[studio::Sample]) {
        let ink = self.theme.ink;
        scene.hline(r.x, r.y, r.w, self.px(1.0), fade(ink, 0.28));
        let cy = r.y + r.h * 0.5;
        self.fonts.draw_icon(
            scene,
            icons::PIN,
            self.px(15.0),
            r.x,
            cy - self.px(7.5),
            ink,
        );
        let mut x = r.x + self.px(21.0);
        let label_w = self.px(56.0);
        self.theme_label(scene, Rect::new(x, r.y, label_w, r.h), "Pinned", false);
        x += label_w;
        let pins: Vec<_> = if let Some(names) = &self.behavior.footer_themes {
            names
                .iter()
                .filter_map(|n| cards.iter().find(|s| &s.theme.name == n))
                .collect()
        } else {
            cards.iter().filter(|s| s.pinned).collect()
        };
        if pins.is_empty() {
            self.theme_label(
                scene,
                Rect::new(x, r.y, r.right() - x, r.h),
                "Pin a theme to show it here",
                false,
            );
            return;
        }
        let start = self.studio.gallery.footer_start % pins.len();
        let mut end = start;
        let st = Style {
            tracking: 0.0,
            ..self.label()
        };
        let h = self.px(28.0);
        let gap = self.px(6.0);
        let more = self.px(52.0);
        for card in &pins[start..] {
            let (index, t) = (card.index, &card.theme);
            let space = r.right()
                - x
                - if start > 0 || end + 1 < pins.len() {
                    more + gap
                } else {
                    0.0
                };
            let width =
                (self.fonts.measure(st, &t.name).ceil() + self.px(34.0)).min(self.px(150.0));
            if width > space && end > start {
                break;
            }
            let chip = Rect::new(x, cy - h * 0.5, width.min(space.max(0.0)), h);
            let hot = self.studio_hover(scene, chip, hover_key("theme-shortcut", index));
            let selected = self
                .studio
                .gallery
                .trial
                .as_ref()
                .is_some_and(|v| t.name == v.name);
            scene.rect(chip, fade(ink, 0.08 * hot));
            scene.outline(
                chip,
                self.px(1.0),
                fade(ink, if selected { 1.0 } else { 0.32 + 0.68 * hot }),
            );
            let swatch = Rect::new(
                x + self.px(7.0),
                cy - self.px(6.0),
                self.px(12.0),
                self.px(12.0),
            );
            scene.rect(swatch, t.resolved().paper);
            scene.outline(swatch, self.px(1.0), fade(ink, 0.3));
            self.theme_label(
                scene,
                Rect::new(x + self.px(25.0), chip.y, chip.w - self.px(29.0), h),
                &t.name,
                false,
            );
            if chip.contains(self.mouse.0, self.mouse.1) {
                self.offer_tip(
                    hover_key("shortcut-preview", index),
                    chip,
                    format!("Preview {}", t.name),
                );
            }
            self.settings_hits.push((chip, Hit::ThemeShortcut(index)));
            x += chip.w + gap;
            end += 1;
        }
        if start > 0 || end < pins.len() {
            let text = if end == pins.len() {
                "First".to_owned()
            } else {
                format!("+{}", pins.len() - end)
            };
            self.studio.gallery.footer_next = end % pins.len();
            self.theme_button(
                scene,
                Rect::new(x, cy - h * 0.5, more, h),
                Hit::MoreShortcuts,
                &text,
                false,
            );
        }
    }
}
