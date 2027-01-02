use super::*;
use crate::settings::font_proof::ProofFace;

// Drawing stays in the native settings scroll clip. Only the active inspector
// owns live hit targets. A comparison resolves faces without applying them.
type Icon = (&'static str, &'static str);
const ICONS: [Icon; 5] = [
    icons::APP_WINDOW,
    icons::TERMINAL,
    icons::CODE,
    icons::BOOK_TEXT,
    icons::GLOBE,
];
impl App {
    fn font_word(&mut self, scene: &mut Scene, r: Rect, text: &str, st: Style, center: bool) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let word = self.fit(st, text, r.w);
        let x = if center {
            r.x + (r.w - self.fonts.measure(st, &word)) * 0.5
        } else {
            r.x
        };
        self.fonts.draw_as_is(
            scene,
            st,
            x.round(),
            (r.y + r.h * 0.5 + st.px * 0.35).round(),
            &word,
        );
    }
    fn type_button(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        text: &str,
        hit: Hit,
        on: bool,
        icon: Option<Icon>,
    ) {
        let ink = self.theme.ink;
        let hot = self.studio_hover(scene, r, hover_key(&format!("font:{hit:?}"), 0));
        if on {
            scene.rect(r, ink)
        } else {
            scene.rect(r, fade(ink, 0.025 + 0.08 * hot));
            scene.outline(r, self.px(1.0), fade(ink, 0.36 + 0.5 * hot));
        }
        let color = if on { self.on_fill(ink) } else { ink };
        let st = Style {
            color,
            tracking: 0.0,
            ..if on {
                self.label_strong()
            } else {
                self.label()
            }
        };
        let mut body = r.inset(self.px(4.0));
        if let Some(id) = icon {
            let d = self.px(15.0).min(body.w);
            let advance = if text.is_empty() {
                0.0
            } else {
                self.px(6.0) + d
            };
            let w = (self.fonts.measure(st, text) + advance).max(d);
            let x = r.x + ((r.w - w) * 0.5).max(self.px(4.0));
            self.fonts
                .draw_icon(scene, id, d, x, r.y + (r.h - d) * 0.5, color);
            body.x = x + advance;
            body.w = r.right() - self.px(4.0) - body.x;
        }
        if !text.is_empty() {
            self.font_word(scene, body, text, st, icon.is_none());
        }
        self.settings_hits.push((r, hit));
    }
    fn type_note(&mut self, scene: &mut Scene, r: Rect, text: &str) -> f32 {
        let style = Style {
            color: surface::mix(self.theme.paper, self.theme.ink, 0.73),
            tracking: 0.0,
            ..self.label()
        };
        let line = style.px * 1.55;
        let mut y = r.y;
        for part in crate::reader::wrap(&self.fonts, style, text, r.w) {
            self.font_word(scene, Rect::new(r.x, y, r.w, line), &part, style, false);
            y += line;
        }
        y
    }
    fn font_reveal(&mut self, index: usize) {
        let rows = self.rows_for_at(SEC_LOOK, LOOK_FONTS);
        let Some((_, control)) = rows.get(index) else {
            return;
        };
        self.leave_font_picker();
        let target = match control {
            Control::Strip(opts) => match opts.first().map(|v| v.1) {
                Some(Hit::Workspace(W::Pairing(i))) => {
                    self.studio.fonts.pairs = true;
                    Hit::Workspace(W::Pairing(i))
                }
                Some(Hit::Font(A::Picker(r, i))) => {
                    self.start_picker(r, i);
                    Hit::Font(A::Compare)
                }
                Some(hit) => {
                    self.studio.fonts.role = match hit {
                        Hit::UiWeight(_) => 0,
                        Hit::TermWeight(_) => 1,
                        Hit::Workspace(W::EditorWeight(_)) => 2,
                        _ => 3,
                    };
                    opts.iter().find(|v| v.2).map_or(hit, |v| v.1)
                }
                _ => return,
            },
            Control::Slider(Slider::Font(m), ..) => {
                self.studio.fonts.role = m.role();
                m.hit(1)
            }
            _ => return,
        };
        self.studio.fonts.highlight = Some(target);
    }
    pub(in crate::settings) fn draw_font_studio(
        &mut self,
        scene: &mut Scene,
        page: &mut SettingsPane,
        r: Rect,
    ) -> f32 {
        let target = self.settings_target.take();
        if let Some((SEC_LOOK, LOOK_FONTS, index)) = target {
            self.font_reveal(index)
        }
        let bottom = if self.studio.fonts.picker.is_some() {
            self.draw_picker(scene, r)
        } else if self.studio.fonts.pairs {
            self.draw_pairs(scene, r)
        } else {
            self.font_workspace(scene, r)
        };
        if let Some(h) = self.studio.fonts.highlight {
            let found = self
                .settings_hits
                .iter()
                .find(|(_, hit)| *hit == h)
                .map(|(rect, _)| *rect);
            if let Some((sec, tab, i)) = target {
                if let Some(rect) = found {
                    let viewport = scene.clip().unwrap_or(r);
                    page.scroll = (page.scroll
                        + (rect.bottom() + self.px(20.0) - viewport.bottom()).max(0.0))
                    .max(0.0);
                }
                self.settings_highlight = Some((sec, tab, i, crate::clock::now()));
                self.dirty = true;
            }
            if let Some(area) = found.filter(|_| {
                self.settings_highlight
                    .is_some_and(|(_, _, _, at)| crate::clock::since(at).as_secs_f32() < 3.0)
            }) {
                scene.outline(
                    area.inset(-self.px(2.0)),
                    self.px(2.0),
                    self.studio_accent(),
                );
                self.dirty = true;
            } else {
                self.studio.fonts.highlight = None;
            }
        }
        bottom
    }
    fn font_workspace(&mut self, scene: &mut Scene, r: Rect) -> f32 {
        let small = r.w < self.px(810.0);
        let bar = self.px(32.0);
        let gap = self.px(10.0);
        let pw = self.px(if r.w < self.px(420.0) { 91.0 } else { 115.0 });
        let pair = Rect::new(r.right() - pw, r.y, pw, bar);
        let undo = Rect::new(pair.x - gap - self.px(72.0), r.y, self.px(72.0), bar);
        self.type_button(
            scene,
            pair,
            "Pairings",
            Hit::Font(A::Pairings),
            false,
            Some(icons::STACK),
        );
        let end = if self.studio.fonts.undo.is_empty() {
            pair.x
        } else {
            self.type_button(
                scene,
                undo,
                "Undo",
                Hit::Font(A::Undo),
                false,
                Some(icons::UNDO),
            );
            undo.x
        };
        let hdr = Rect::new(r.x, r.y, end - r.x - gap, bar);
        self.font_word(
            scene,
            hdr,
            if hdr.w >= self.px(145.0) {
                "Workspace preview"
            } else {
                "Workspace"
            },
            self.label_strong(),
            false,
        );
        if hdr.w > self.px(420.0) {
            let hint = Style {
                color: self.theme.dim,
                ..self.label()
            };
            self.font_word(
                scene,
                Rect::new(r.x + self.px(172.0), r.y, hdr.w - self.px(172.0), bar),
                "Select an area to edit",
                hint,
                false,
            );
        }
        let y = r.y + bar + self.px(15.0);
        let gutter = if small { 0.0 } else { self.px(32.0) };
        let sidebar = if small {
            r.w
        } else {
            (r.w * 0.35).max(self.px(328.0))
        };
        let left = if small { r.w } else { r.w - sidebar - gutter };
        let role = self.studio.fonts.role;
        let head = self.px(36.0);
        let top = Rect::new(r.x, y, left, self.px(50.0));
        self.role_pane(scene, top, 0, true);
        let mut edge = top.bottom();
        if small {
            for k in 1..=4 {
                let h = head
                    + if role == k {
                        self.px(if k == 4 { 174.0 } else { 148.0 })
                    } else {
                        0.0
                    };
                self.role_pane(scene, Rect::new(r.x, edge, left, h), k, k == role);
                edge += h;
            }
        } else {
            let w = (left * 0.5).floor();
            for k in [1, 3] {
                let h = head + self.px(if k == 1 { 174.0 } else { 190.0 });
                self.role_pane(scene, Rect::new(r.x, edge, w, h), k, true);
                self.role_pane(scene, Rect::new(r.x + w, edge, left - w, h), k + 1, true);
                edge += h;
            }
        }
        let side_y = if small { edge + self.px(16.0) } else { y };
        let side = Rect::new(r.right() - sidebar, side_y, sidebar, 0.0);
        let reset = self.px(76.0);
        let title = Style {
            font: self.f.wordmark,
            px: self.px(32.0),
            tracking: 0.0,
            ..self.ui()
        };
        self.font_word(
            scene,
            Rect::new(side.x, side.y, sidebar - reset - gap, self.px(38.0)),
            ROLES[role as usize],
            title,
            false,
        );
        self.type_button(
            scene,
            Rect::new(side.right() - reset, side.y + self.px(4.0), reset, bar),
            "Reset",
            Hit::Font(A::Reset(role)),
            false,
            Some(icons::RELOAD),
        );
        let mut fy = side_y + self.px(53.0);
        if role == 4 {
            for i in 0..4 {
                let label = (sidebar * 0.30).max(self.px(90.0));
                let row = Rect::new(side.x, fy, label, self.px(36.0));
                self.font_word(scene, row, WEB[i], self.label(), false);
                self.type_selector(
                    scene,
                    Rect::new(row.right(), fy, sidebar - label, row.h),
                    role,
                    i as u8,
                );
                fy += row.h + self.px(8.0);
            }
            fy += self.px(6.0);
        } else {
            let row = Rect::new(side.x, fy, sidebar, self.px(21.0));
            self.font_word(scene, row, "Font family", self.label_strong(), false);
            self.type_selector(
                scene,
                Rect::new(side.x, row.bottom() + self.px(4.0), sidebar, self.px(43.0)),
                role,
                0,
            );
            fy += self.px(90.0);
            self.font_word(
                scene,
                Rect::new(side.x, fy, sidebar, self.px(21.0)),
                "Weight",
                self.label_strong(),
                false,
            );
            fy += self.px(25.0);
            let width = sidebar / 3.0;
            for (i, w) in Weight::ALL.into_iter().enumerate() {
                let box_r = Rect::new(side.x + width * i as f32, fy, width, self.px(34.0));
                self.type_button(
                    scene,
                    box_r,
                    ["Regular", "Medium", "Bold"][i],
                    weight_hit(role, w),
                    self.role_font(role).1 == w,
                    None,
                );
            }
            fy += self.px(56.0);
        }
        let mut end = self.font_metrics_view(scene, Rect::new(side.x, fy, sidebar, 0.0), role);
        let line_hint;
        let note = match role {
            1 => "Fixed-width fonts keep terminal columns aligned.",
            2 => "Code in Notes uses the Editor font too.",
            3 => {
                let t = &self.behavior.typography;
                let st = Style {
                    font: self.f.notes,
                    px: t.notes_size * self.scale * 96.0 / 72.0,
                    tracking: t.notes_spacing * self.scale,
                    ..self.ui()
                };
                let avg =
                    (self.fonts.measure_as_is(st, "abcdefghijklmnopqrstuvwxyz ") / 27.0).max(1.0);
                let width = if small { left } else { (left * 0.5).floor() };
                let cap = ((width - self.px(26.0)) / avg).floor() as u32;
                line_hint = format!("This preview fits about {cap} characters per line. Wider panes use your line width limit. Code uses the Editor font.");
                &line_hint
            }
            4 => "Sites can set their own fonts and sizes. Code size applies to monospace text.",
            _ => {
                "Applies to menus, tabs and controls. The nus wordmark stays in Newsreader Italic."
            }
        };
        end = self.type_note(
            scene,
            Rect::new(side.x, end + self.px(14.0), sidebar, 0.0),
            note,
        );
        end.max(edge)
    }
    fn type_selector(&mut self, scene: &mut Scene, r: Rect, role: u8, slot: u8) {
        let hit = Hit::Font(A::Picker(role, slot));
        let face = self.current_face(role, slot);
        let ink = self.theme.ink;
        let anim = self.studio_hover(scene, r, hover_key("type-family", slot as usize));
        scene.rect(r, fade(ink, 0.035 + anim * 0.09));
        scene.outline(r, self.px(1.0), fade(ink, 0.45 + anim * 0.4));
        let d = self.px(15.0);
        self.fonts.draw_icon(
            scene,
            icons::CARET_DOWN,
            d,
            r.right() - self.px(27.0),
            r.y + (r.h - d) * 0.5,
            ink,
        );
        let text = Rect::new(r.x + self.px(12.0), r.y, r.w - self.px(48.0), r.h);
        self.font_word(scene, text, face.name(), self.ui(), false);
        self.settings_hits.push((r, hit));
    }
    fn role_pane(&mut self, scene: &mut Scene, r: Rect, role: u8, expanded: bool) {
        let selected = self.studio.fonts.role == role;
        let target = if selected { 1.0 } else { 0.0 };
        let duration = self.motion.dur(110.0);
        let focus =
            self.studio.fonts.selection[role as usize].get_or_insert_with(|| Anim::at(target));
        if duration <= 0.0 {
            *focus = Anim::at(target);
        } else {
            focus.go(target, duration);
        }
        self.dirty |= focus.active();
        let strength = focus.value();
        let blend = |a: Color, b: Color| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * strength);
        let hot = self.studio_hover(scene, r, hover_key("font-role", role as usize));
        let ink = self.theme.ink;
        let label = ROLES[role as usize];
        let head = if role == 0 {
            Rect::new(
                r.right() - self.px(113.0),
                r.y + self.px(9.0),
                self.px(103.0),
                self.px(32.0),
            )
        } else {
            Rect::new(r.x, r.y, r.w, self.px(36.0))
        };
        scene.rect(r, fade(ink, 0.012 + hot * 0.05));
        scene.rect(head, fade(ink, 0.055 + 0.945 * strength));
        let color = blend(ink, self.on_fill(ink));
        let st = Style {
            color,
            tracking: 0.0,
            ..self.label_strong()
        };
        let pad = self.px(13.0);
        if role > 0 {
            let d = self.px(15.0);
            self.fonts.draw_icon(
                scene,
                ICONS[role as usize],
                d,
                head.x + pad,
                head.y + (head.h - d) * 0.5,
                color,
            );
            let x = head.x + pad + d + self.px(8.0);
            self.font_word(
                scene,
                Rect::new(x, head.y, head.w * 0.42, head.h),
                label,
                st,
                false,
            );
            let info = if !expanded {
                self.current_face(role, 0).name().to_string()
            } else {
                ["", "zsh", "main.rs", "Journal", "Browser"][role as usize].to_string()
            };
            let st = Style {
                color: blend(self.theme.dim, self.on_fill(ink)),
                tracking: 0.0,
                ..self.label()
            };
            let right = head.right() - pad - (self.px(22.0) * strength).round();
            let width = self
                .fonts
                .measure(st, &info)
                .min((right - x - self.px(88.0)).max(0.0));
            self.font_word(
                scene,
                Rect::new(right - width, head.y, width, head.h),
                &info,
                st,
                false,
            );
            if strength > 0.0 {
                self.fonts.draw_icon(
                    scene,
                    icons::CHECK,
                    d,
                    head.right() - pad - d,
                    head.y + (head.h - d) * 0.5,
                    fade(color, strength),
                );
            }
        } else {
            self.font_word(scene, head, label, st, true);
        }
        if expanded {
            let body = if role == 0 {
                Rect::new(
                    r.x + pad,
                    r.y + self.px(9.0),
                    r.w - head.w - pad * 3.0,
                    self.px(32.0),
                )
            } else {
                Rect::new(
                    r.x + pad,
                    head.bottom() + pad,
                    r.w - 2.0 * pad,
                    r.bottom() - head.bottom() - 2.0 * pad,
                )
            };
            let face = [
                self.f.ui,
                self.f.term,
                self.f.editor,
                self.f.notes,
                self.f.ui,
            ][role as usize];
            let mut proof = Scene::new();
            self.draw_font_proof(
                &mut proof,
                Rect::new(0.0, 0.0, body.w, body.h),
                role,
                None,
                ProofFace {
                    body: face,
                    bold: self.f.notes_bold,
                    peer: None,
                },
                None,
            );
            let seconds = self.motion.dur(115.0);
            self.dirty |= self.studio.fonts.previews[role as usize].composite(
                scene,
                body,
                &proof,
                self.fonts.atlas_generation(),
                seconds,
            );
        }
        scene.outline(
            r,
            self.px(1.0) * (1.0 + strength),
            blend(fade(ink, 0.29 + hot * 0.5), ink),
        );
        self.settings_hits.push((r, Hit::Font(A::Role(role))));
    }
    fn font_metrics_view(&mut self, scene: &mut Scene, r: Rect, role: u8) -> f32 {
        let mut y = r.y;
        let h = self.px(61.0);
        for &m in Metric::for_role(role) {
            let z = self.px(26.0);
            let v = m.value(&self.behavior);
            let text = m.text(&self.behavior.typography);
            let width = self
                .px(72.0)
                .max(self.fonts.measure(self.label(), &text) + self.px(12.0));
            let left = (r.right() - 2.0 * z - width).max(r.x);
            self.font_word(
                scene,
                Rect::new(r.x, y, left - r.x - self.px(4.0), z),
                m.label(),
                self.label(),
                false,
            );
            self.font_word(
                scene,
                Rect::new(left + z, y, width, z),
                &text,
                self.label_strong(),
                true,
            );
            for (x, d, glyph) in [(left, -1, "−"), (r.right() - z, 1, "+")] {
                self.type_button(scene, Rect::new(x, y, z, z), glyph, m.hit(d), false, None);
            }
            self.studio_slider(
                scene,
                Rect::new(r.x, y + z, r.w, h - z),
                Slider::Font(m),
                v,
                "",
            );
            y += h;
        }
        y
    }

    fn picker_header(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        title: &str,
        pair: bool,
        compare: bool,
    ) -> f32 {
        let h = self.px(33.0);
        let gap = self.px(9.0);
        let narrow = r.w < self.px(580.0);
        let back = Rect::new(r.x, r.y, self.px(76.0), h);
        self.type_button(
            scene,
            back,
            "Back",
            Hit::Font(A::Back),
            false,
            Some(icons::BACK),
        );
        let mut y = r.y;
        if narrow {
            y += h + gap;
        }
        let x = if pair {
            let reset = Rect::new(r.right() - self.px(148.0), y, self.px(148.0), h);
            self.type_button(
                scene,
                reset,
                "Reset app fonts",
                Hit::Workspace(W::ResetType),
                false,
                Some(icons::RELOAD),
            );
            reset.x
        } else {
            let apply = Rect::new(r.right() - self.px(102.0), y, self.px(102.0), h);
            self.type_button(
                scene,
                apply,
                "Use font",
                Hit::Font(A::Apply),
                true,
                Some(icons::CHECK),
            );
            let toggle = Rect::new(
                if narrow {
                    r.x
                } else {
                    apply.x - gap - self.px(112.0)
                },
                y,
                self.px(112.0),
                h,
            );
            self.type_button(
                scene,
                toggle,
                "Compare",
                Hit::Font(A::Compare),
                compare,
                Some(icons::SWAP),
            );
            toggle.x
        };
        let title_style = Style {
            font: self.f.wordmark,
            px: self.px(26.0),
            tracking: 0.0,
            ..self.ui()
        };
        let start = back.right() + self.px(15.0);
        self.font_word(
            scene,
            Rect::new(
                start,
                r.y,
                if narrow { r.right() } else { x - gap } - start,
                h,
            ),
            title,
            title_style,
            false,
        );
        y + h + self.px(18.0)
    }
    fn draw_pairs(&mut self, scene: &mut Scene, r: Rect) -> f32 {
        let mut y = self.picker_header(scene, r, "Font pairings", true, false);
        y = self.type_note(
            scene,
            Rect::new(r.x, y, r.w, 0.0),
            "Choose families for Interface, Terminal and Editor. Pairings keep your sizes, weights, spacing, Notes and Web settings.",
        ) + self.px(18.0);
        let cols = if r.w >= self.px(920.0) {
            4
        } else if r.w >= self.px(490.0) {
            2
        } else {
            1
        };
        let gap = self.px(12.0);
        let w = (r.w + gap) / cols as f32;
        let h = self.px(169.0);
        for (i, (name, ui, mono)) in workspace::PAIRINGS.into_iter().enumerate() {
            let card = Rect::new(
                r.x + w * (i % cols) as f32,
                y + (h + gap) * (i / cols) as f32,
                w - gap,
                h,
            );
            let on = self.matches_pair(i as u8);
            let ink = self.theme.ink;
            let hot = self.studio_hover(scene, card, hover_key("type-pair", i));
            scene.rect(card, fade(ink, 0.03 + hot * 0.075));
            scene.outline(
                card,
                self.px(if on { 2.0 } else { 1.0 }),
                if on { ink } else { fade(ink, 0.32 + hot * 0.5) },
            );
            let p = card.inset(self.px(14.0));
            self.font_word(
                scene,
                Rect::new(p.x, p.y, p.w, self.px(24.0)),
                name,
                self.ui_strong(),
                false,
            );
            if on {
                self.fonts.draw_icon(
                    scene,
                    icons::CHECK,
                    self.px(16.0),
                    p.right() - self.px(16.0),
                    p.y,
                    ink,
                );
            }
            for (j, (role, f)) in [("Interface", ui), ("Terminal & Editor", mono)]
                .into_iter()
                .enumerate()
            {
                let y = p.y + self.px(35.0 + j as f32 * 57.0);
                self.font_word(
                    scene,
                    Rect::new(p.x, y, p.w, self.px(18.0)),
                    role,
                    Style {
                        color: self.theme.dim,
                        ..self.label()
                    },
                    false,
                );
                let mut st = Style {
                    font: self.font_face(f, self.role_font(j as u8).1, ""),
                    px: self.px(19.0),
                    ..self.ui()
                };
                st.px *= (p.w / self.fonts.measure(st, f.name()).max(1.0)).min(1.0);
                self.font_word(
                    scene,
                    Rect::new(p.x, y + self.px(20.0), p.w, self.px(26.0)),
                    f.name(),
                    st,
                    false,
                );
            }
            self.settings_hits
                .push((card, Hit::Workspace(W::Pairing(i as u8))));
        }
        y + 4usize.div_ceil(cols) as f32 * (h + gap)
    }
    fn draw_picker(&mut self, scene: &mut Scene, r: Rect) -> f32 {
        let f = &self.studio.fonts;
        let role = f.role;
        let p = f.picker.as_ref().unwrap();
        let slot = p.slot;
        let current = self.current_face(role, slot);
        let candidate = p.candidate.clone();
        let compare = p.compare;
        let mode = p.sample;
        let sample = match mode {
            A::Custom => Some(f.samples[role as usize].clone()),
            A::Glyphs => Some(GLYPHS.into()),
            _ => None,
        };
        let mut choices: Vec<_> = if role == 4 {
            let mut v = vec![(A::Default, Face::Browser)];
            v.extend(
                p.suggested
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (A::Suggested(i), Face::Installed(s.clone()))),
            );
            v
        } else {
            families(role)
                .iter()
                .map(|&fam| (A::Candidate(fam), Face::Bundled(fam)))
                .collect()
        };
        let installed = !p.available.is_empty();
        let title = if role == 4 {
            format!("Web · {}", WEB[slot as usize])
        } else {
            format!("{} font", ROLES[role as usize])
        };
        let mut y = self.picker_header(scene, r, &title, false, compare);
        let gap = self.px(12.0);
        let narrow = r.w < self.px(635.0);
        let stack = compare && narrow;
        let col_w = if compare && !stack {
            ((r.w - gap) * 0.5).floor()
        } else {
            r.w
        };
        let h = self.px(if stack { 160.0 } else { 219.0 });
        let top = y;
        let ink = self.theme.ink;
        for (i, face) in [&current, &candidate].into_iter().enumerate() {
            if !compare && i == 0 {
                continue;
            }
            let frame = Rect::new(
                if compare && !stack && i == 1 {
                    r.x + gap + col_w
                } else {
                    r.x
                },
                if stack && i == 1 { top + h + gap } else { top },
                col_w,
                h,
            );
            let head = Rect::new(frame.x, frame.y, frame.w, self.px(35.0));
            let tag = if i == 0 { "Current" } else { "Preview" };
            let name = format!("{tag}  /  {}", face.name());
            scene.rect(head, fade(ink, 0.055));
            scene.outline(frame, self.px(1.0), fade(ink, 0.38));
            self.font_word(
                scene,
                head.inset(self.px(9.0)),
                &name,
                self.label_strong(),
                false,
            );
            let body =
                Rect::new(frame.x, head.bottom(), frame.w, frame.h - head.h).inset(self.px(14.0));
            let id = self.preview_face(role, slot, face);
            let bold = match face {
                Face::Bundled(f) if role == 3 => self.font_face(*f, Weight::Bold, ""),
                _ => id,
            };
            let peer = compare
                .then(|| self.preview_face(role, slot, if i == 0 { &candidate } else { &current }));
            let mut proof = Scene::new();
            self.draw_font_proof(
                if i == 1 { &mut proof } else { scene },
                if i == 1 {
                    Rect::new(0.0, 0.0, body.w, body.h)
                } else {
                    body
                },
                role,
                (role == 4).then_some(slot),
                ProofFace {
                    body: id,
                    bold,
                    peer,
                },
                sample.as_deref(),
            );
            if i == 1 {
                let duration = self.motion.dur(105.0);
                self.dirty |= self.studio.fonts.candidate_preview.composite(
                    scene,
                    body,
                    &proof,
                    self.fonts.atlas_generation(),
                    duration,
                );
            }
            y = frame.bottom() + gap;
        }
        let row = self.px(31.0);
        let w = (r.w / 3.0).min(self.px(90.0));
        for (i, (a, name)) in [
            (A::Example, "Example"),
            (A::Glyphs, "Glyphs"),
            (A::Custom, "Custom…"),
        ]
        .into_iter()
        .enumerate()
        {
            self.type_button(
                scene,
                Rect::new(r.x + w * i as f32, y, w, row),
                name,
                Hit::Font(a),
                mode == a,
                None,
            );
        }
        if !narrow {
            let m = if role == 4 {
                Metric::Web(slot == 3)
            } else {
                Metric::Size(role)
            };
            let detail = if role == 4 {
                format!(
                    "{} · {}",
                    m.text(&self.behavior.typography),
                    WEB[slot as usize]
                )
            } else {
                format!(
                    "{} · {}",
                    m.text(&self.behavior.typography),
                    self.role_font(role).1.name()
                )
            };
            self.font_word(
                scene,
                Rect::new(r.x + 3.0 * w + gap, y, r.w - 3.0 * w - gap, row),
                &detail,
                Style {
                    color: self.theme.dim,
                    ..self.label()
                },
                false,
            );
        }
        y += row + self.px(22.0);
        let heading = if role == 4 {
            "System fonts"
        } else if matches!(role, 1 | 2) {
            "Fixed width"
        } else {
            "Bundled fonts"
        };
        let search = Rect::new(r.right() - self.px(146.0), y, self.px(146.0), row);
        self.font_word(
            scene,
            Rect::new(r.x, y, r.w - search.w - gap, row),
            heading,
            self.label_strong(),
            false,
        );
        if installed {
            self.type_button(
                scene,
                search,
                "Installed fonts…",
                Hit::Font(A::Installed),
                false,
                Some(icons::SEARCH),
            );
        }
        y += row + gap;
        let count = choices.len();
        let cols = if r.w < self.px(430.0) {
            1
        } else if count == 4 && r.w > self.px(900.0) {
            4
        } else if count >= 5 && r.w > self.px(720.0) {
            3
        } else {
            2
        };
        let cell = (r.w + gap) / cols as f32;
        let height = self.px(if cols == 1 { 60.0 } else { 78.0 });
        for (i, (a, face)) in choices.drain(..).enumerate() {
            let card = Rect::new(
                r.x + cell * (i % cols) as f32,
                y + (height + gap) * (i / cols) as f32,
                cell - gap,
                height,
            );
            let on = face == candidate;
            let hot = self.studio_hover(scene, card, hover_key("type-candidate", i));
            let color = if on { self.on_fill(ink) } else { ink };
            scene.rect(
                card,
                if on {
                    ink
                } else {
                    fade(ink, 0.025 + hot * 0.09)
                },
            );
            scene.outline(
                card,
                self.px(1.0),
                if on { ink } else { fade(ink, 0.32 + 0.5 * hot) },
            );
            let p = card.inset(self.px(10.0));
            let face_id = self.preview_face(role, slot, &face);
            let specimen = Style {
                color,
                font: face_id,
                tracking: 0.0,
                px: self.px(if cols == 1 { 19.0 } else { 23.0 }),
            };
            self.font_word(
                scene,
                Rect::new(p.x, p.y, p.w - self.px(24.0), p.h * 0.55),
                "Aa 0O 1lI",
                specimen,
                false,
            );
            let label = Style {
                color,
                tracking: 0.0,
                ..self.label()
            };
            self.font_word(
                scene,
                Rect::new(p.x, p.y + p.h * 0.6, p.w, p.h * 0.4),
                face.name(),
                label,
                false,
            );
            if on {
                self.fonts.draw_icon(
                    scene,
                    icons::CHECK,
                    self.px(16.0),
                    p.right() - self.px(16.0),
                    p.y,
                    color,
                );
            }
            self.settings_hits.push((card, Hit::Font(a)));
        }
        y += count.div_ceil(cols) as f32 * (height + gap);
        if role != 3 {
            let note = if role == 4 {
                "Web pages use fonts installed on this computer. Browser default restores this family."
            } else {
                "Installed fonts also include files in profile/fonts."
            };
            y = self.type_note(scene, Rect::new(r.x, y, r.w, 0.0), note);
        }
        y
    }
}
