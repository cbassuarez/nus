//! Small illustrations for Start settings. Never open a tab, launch a shell,
//! restore a layout or inspect the contents of the user's current workspace.
use super::*;

struct Mini<'a> {
    app: &'a mut App,
    scene: &'a mut Scene,
    text: Style,
    paper: Color,
    ink: Color,
    line: f32,
}

impl App {
    pub(super) fn draw_start_scene(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        page: &Page,
        over_home: bool,
    ) {
        if r.w < self.px(60.0) || r.h < self.px(36.0) {
            return;
        }
        let px = (r.w * 0.028)
            .min(r.h * 0.09)
            .clamp(self.px(9.0), self.px(14.0))
            .round();
        let mut m = Mini {
            text: Style { px, ..self.ui() },
            ink: self.theme.ink,
            paper: self.theme.paper,
            line: self.px(1.0).max(1.0),
            app: self,
            scene,
        };
        match page {
            Page::Home => {}
            Page::Website(address) => m.browser(r, address),
            Page::Layout(name) => m.workspace(r, name),
            Page::Shell => m.shell(r),
            Page::Picker => m.picker(r),
            Page::Palette | Page::Recent => m.menu(r, matches!(page, Page::Recent), over_home),
            Page::Workspace | Page::Little | Page::Behind => {
                m.workspace(r, "Field notes");
                if matches!(page, Page::Little) {
                    let panel =
                        Rect::new(r.x + r.w * 0.36, r.y + r.h * 0.13, r.w * 0.58, r.h * 0.72);
                    m.shadow(panel);
                    m.browser(panel, "studio.example");
                    m.scene.outline(panel, m.line, m.ink);
                } else if matches!(page, Page::Behind) {
                    let w = (r.w - px * 2.0).min(px * 28.0);
                    let band = Rect::new(r.x + (r.w - w) * 0.5, r.bottom() - px * 3.6, w, px * 2.6);
                    let msg = if w < px * 22.0 {
                        "Opened Behind"
                    } else {
                        "Opened Behind · studio.example"
                    };
                    m.scene.rect(band, m.ink);
                    m.row(band, icons::TO_TAB, msg, m.paper);
                }
            }
        }
    }
}

impl Mini<'_> {
    fn title(&self, px: f32) -> Style {
        Style {
            font: self.app.f.wordmark,
            px: px.round(),
            ..self.text
        }
    }

    fn word(&mut self, r: Rect, st: Style, text: &str, center: bool) {
        if r.w < st.px || r.h < st.px {
            return;
        }
        let shown = self.app.fit_as_is(st, text, r.w);
        let x = if center {
            r.x + (r.w - self.app.fonts.measure_as_is(st, &shown)) * 0.5
        } else {
            r.x
        };
        self.app.fonts.draw_as_is(
            self.scene,
            st,
            x.round(),
            (r.y + r.h * 0.5 + st.px * 0.34).round(),
            &shown,
        );
    }

    fn row(&mut self, r: Rect, id: (&'static str, &'static str), text: &str, color: Color) {
        let em = self.text.px;
        let d = (em * 1.18).min(r.h).round();
        self.app.fonts.draw_icon(
            self.scene,
            id,
            d,
            r.x + em * 0.75,
            r.y + (r.h - d) * 0.5,
            color,
        );
        self.word(
            Rect::new(r.x + em * 2.5, r.y, r.w - em * 3.1, r.h),
            Style { color, ..self.text },
            text,
            false,
        );
    }

    fn shadow(&mut self, r: Rect) {
        let offset = (self.text.px * 0.35).round();
        self.scene
            .rect(Rect::new(r.x + offset, r.y + offset, r.w, r.h), self.ink);
    }

    fn shell(&mut self, r: Rect) {
        let em = self.text.px;
        self.scene.rect(r, self.paper);
        let st = Style {
            font: self.app.f.term,
            ..self.text
        };
        let x = r.x + em;
        let y = r.y + (r.h * 0.5).min(em * 1.65);
        let prompt = if r.w > em * 10.0 {
            "~/studio  $"
        } else {
            "~ $"
        };
        let width = self
            .app
            .fonts
            .draw_as_is(self.scene, st, x, (y + 0.34 * em).round(), prompt);
        self.scene.rect(
            Rect::new(
                (x + width + em * 0.55).round(),
                (y - em * 0.55).round(),
                em * 0.56,
                em * 1.1,
            ),
            self.app.studio_accent(),
        );
    }

    fn workspace(&mut self, r: Rect, name: &str) {
        let em = self.text.px;
        let rail = if r.w > 28.0 * em {
            (r.w * 0.28).round()
        } else {
            0.0
        };
        let rule = fade(self.ink, 0.30);
        self.scene.rect(r, self.paper);
        if rail > 0.0 {
            self.scene
                .rect(Rect::new(r.x, r.y, rail, r.h), fade(self.ink, 0.04));
            for (i, (id, file)) in [
                (icons::FOLDER, "Studio"),
                (icons::BOOK_TEXT, "notes.md"),
                (icons::SPEAKER, "mix.aif"),
                (icons::IMAGE, "draft.svg"),
            ]
            .into_iter()
            .enumerate()
            {
                let area = Rect::new(r.x, r.y + em * (0.45 + i as f32 * 2.05), rail, em * 2.05);
                if area.bottom() > r.bottom() {
                    break;
                }
                if i == 1 {
                    self.scene.rect(area, fade(self.ink, 0.11));
                }
                self.row(area, id, file, self.ink);
            }
            self.scene
                .vline(r.x + rail - self.line, r.y, r.h, self.line, rule);
        }
        let body = Rect::new(r.x + rail, r.y, r.w - rail, r.h);
        let split = (body.y + body.h * 0.64).round();
        let heading = Rect::new(
            body.x + em,
            body.y + em * 0.65,
            body.w - em * 2.0,
            (body.h * 0.31).min(em * 3.0),
        );
        self.word(heading, self.title(heading.h * 0.73), name, false);
        for (i, width) in [0.90, 0.76, 0.84, 0.48].into_iter().enumerate() {
            let y = heading.bottom() + em * (0.75 + i as f32 * 1.12);
            if y + em * 0.8 > split {
                break;
            }
            self.scene.hline(
                heading.x,
                y,
                heading.w * width,
                em * 0.36,
                fade(self.ink, 0.20),
            );
        }
        self.shell(Rect::new(body.x, split, body.w, body.bottom() - split));
        self.scene.hline(body.x, split, body.w, self.line, rule);
    }

    fn browser(&mut self, r: Rect, address: &str) {
        let em = self.text.px;
        self.scene.rect(r, self.paper);
        let top = Rect::new(r.x, r.y, r.w, (em * 2.55).min(r.h * 0.36));
        self.scene.rect(top, fade(self.ink, 0.066));
        self.scene
            .hline(top.x, top.bottom(), top.w, self.line, fade(self.ink, 0.28));
        self.row(top, icons::GLOBE, address, self.ink);
        let page = Rect::new(
            r.x + em * 0.5,
            top.bottom(),
            r.w - em,
            r.bottom() - top.bottom(),
        );
        let mark = if page.h > em * 5.0 {
            (page.h * 0.22).min(em * 3.2)
        } else {
            0.0
        };
        let size = (r.w * 0.085).clamp(em, em * 2.1).min(page.h * 0.6);
        let gap = if mark > 0.0 { em * 0.65 } else { 0.0 };
        let y = page.y + (page.h - mark - gap - size * 1.35) * 0.5;
        if mark > 0.0 {
            let accent = self.app.studio_accent();
            self.app.fonts.draw_icon(
                self.scene,
                icons::GLOBE,
                mark,
                page.x + (page.w - mark) * 0.5,
                y,
                accent,
            );
        }
        self.word(
            Rect::new(page.x, y + mark + gap, page.w, size * 1.35),
            self.title(size),
            "Page preview",
            true,
        );
    }

    fn menu(&mut self, r: Rect, recent: bool, over_home: bool) {
        let em = self.text.px;
        if recent || over_home {
            self.app.draw_start_home(self.scene, r)
        } else {
            self.workspace(r, "Field notes")
        }
        self.scene.rect(r, fade(self.paper, 0.76));
        let choices: Vec<_> = if recent {
            vec![
                (icons::GLOBE, "Field notes"),
                (icons::CODE, "notes.md"),
                (icons::TERMINAL, "~/studio"),
            ]
        } else {
            home::sample_rows(&self.app.behavior.prompt)
                .take(5)
                .map(|name| (icons::FORWARD, name))
                .collect()
        };
        let row = em * 2.15;
        let capacity = ((r.h - em * 1.6) / row) as usize;
        let count = choices.len().min(capacity.saturating_sub(1));
        let height = row * (count + 1) as f32;
        let width = (r.w * 0.75).max(em * 18.0).min(r.w - em * 2.0);
        let box_ = Rect::new(
            (r.x + (r.w - width) * 0.5).round(),
            (r.y + (r.h - height) * 0.34).round(),
            width,
            height,
        );
        self.shadow(box_);
        self.scene.rect(box_, self.paper);
        let heading = Rect::new(box_.x, box_.y, width, row);
        if recent {
            self.row(heading, icons::SEARCH, "Search recent items", self.ink);
        } else {
            self.word(
                Rect::new(heading.x + em * 0.75, heading.y, width - em, row),
                self.title(em * 1.5),
                "go",
                false,
            );
        }
        for (i, (id, name)) in choices.into_iter().take(count).enumerate() {
            let area = Rect::new(heading.x, heading.bottom() + i as f32 * row, width, row);
            if i == 0 {
                self.scene.rect(area, self.ink);
            }
            self.row(area, id, name, if i == 0 { self.paper } else { self.ink });
        }
        self.scene.outline(box_, self.line, self.ink);
    }

    fn picker(&mut self, r: Rect) {
        let em = self.text.px;
        self.scene.rect(r, self.paper);
        let head = Rect::new(r.x, r.y, r.w, (r.h * 0.34).min(2.5 * em));
        self.row(head, icons::PLANET, "Orrery", self.ink);
        self.scene.hline(
            head.x,
            head.bottom(),
            head.w,
            self.line,
            fade(self.ink, 0.38),
        );
        if r.w > em * 21.0 {
            let note = if self.app.behavior.atlas == AtlasMode::Persistent {
                "Pick to continue"
            } else {
                "Esc to dismiss"
            };
            let x = head.right() - self.app.fonts.measure_as_is(self.text, note) - em;
            self.word(
                Rect::new(x, head.y, head.right() - x, head.h),
                self.text,
                note,
                false,
            );
        }
        let w = (r.w * 0.68).max(em * 16.0).min(r.w - em * 1.6);
        let h = (em * 2.8).min(r.h - head.h - em);
        let free = (r.bottom() - head.bottom() - h) * 0.5;
        let mut y = head.bottom() + free;
        let x = r.x + (r.w - w) * 0.5;
        if free > em * 4.5 {
            let height = (free * 1.25).min(em * 8.0);
            y += height * 0.5;
            let thumb = Rect::new(x, y - height, w, height);
            self.scene.rect(thumb, fade(self.ink, 0.045));
            self.scene.outline(thumb, self.line, fade(self.ink, 0.40));
            self.app.fonts.draw_icon(
                self.scene,
                icons::APP_WINDOW,
                em * 2.2,
                thumb.x + w * 0.5 - em * 1.1,
                thumb.y + height * 0.5 - em * 1.1,
                self.ink,
            );
        }
        let pick = Rect::new(x, y, w, h);
        if pick.contains(self.app.mouse.0, self.app.mouse.1) {
            self.scene.outline(
                pick.inset(-self.line * 2.0),
                self.line,
                self.app.studio_accent(),
            );
        }
        self.scene.rect(pick, self.ink);
        self.row(pick, icons::APP_WINDOW, "This window", self.paper);
        self.app.fonts.draw_icon(
            self.scene,
            icons::FORWARD,
            em * 1.2,
            pick.right() - em * 2.0,
            pick.y + (h - em * 1.2) * 0.5,
            self.paper,
        );
        let target = self.scene.clip().map_or(pick, |clip| pick.intersect(&clip));
        if target.w > 0.0 && target.h > 0.0 {
            self.app
                .settings_hits
                .push((target, Hit::Start(Action::Pick)));
        }
    }
}
