//! An event preview with no navigation, command execution, or profile writes.
use super::*;
use nus_render::Instance;

fn short_page(page: &Page) -> &'static str {
    match page {
        Page::Home => "Home",
        Page::Palette => "Palette",
        Page::Shell => "Terminal",
        Page::Website(_) => "Website",
        Page::Layout(_) => "Saved layout",
        Page::Recent => "Recent items",
        Page::Workspace => "Workspace",
        Page::Picker => "Session picker",
        Page::Little => "Little window",
        Page::Behind => "Background tab",
    }
}
fn placement(w: WindowStart) -> &'static str {
    match w {
        WindowStart::Last => "Last position",
        WindowStart::Centered => "Centered",
        WindowStart::Maximized => "Maximized",
        WindowStart::Fullscreen => "Fullscreen",
    }
}
fn page_note(page: &Page, b: &Behavior, plan: &Plan) -> &'static str {
    match page {
        Page::Home if plan.fallback.is_some() => plan.fallback.unwrap(),
        Page::Home if plan.reuse => "NUS returns to your existing Home tab.",
        Page::Home if plan.route == Route::Window && b.new_window == NewWindow::Prompt => {
            "Opens Home in a separate window with folder choices."
        }
        Page::Home if b.lead == Lead::Terminal => "Return on an empty prompt opens a terminal.",
        Page::Home => "Return on an empty prompt opens recent items.",
        Page::Palette => "The palette opens over the current tab. No extra tab is added.",
        Page::Shell if plan.page == Page::Home => "An empty prompt becomes a terminal.",
        Page::Shell => "A terminal opens in the current working folder.",
        Page::Recent => "An empty prompt opens recent items.",
        Page::Website(_) if plan.route == Route::Link => "The link opens in a new foreground tab.",
        Page::Website(_) if b.then == Then::LastPage => {
            "Opens the most recent webpage, independently of session restore."
        }
        Page::Website(_) => "Opens the saved address in the browser.",
        Page::Layout(_) => "Opens the saved tabs and panes. This diagram is illustrative.",
        Page::Picker if b.atlas == AtlasMode::Persistent => {
            "Choose a tab or session to continue. The picker stays open until you choose."
        }
        Page::Picker => "Pick a session or press Esc to dismiss the picker.",
        Page::Little => "The link opens in a little browser. Your tabs stay in place.",
        Page::Behind => "The link opens behind the active tab with a notice.",
        Page::Workspace => "The existing tabs stay in this window.",
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Before,
    Logo(f32),
    Restoring,
    Destination,
    Done,
}
fn phase(plan: &Plan, b: &Behavior, elapsed: f32, draw: f32) -> Phase {
    let mut t = elapsed;
    if plan.startup {
        if b.splash != SplashMode::None {
            let draw = if b.splash == SplashMode::Draw {
                draw
            } else {
                0.
            };
            let hold = b.splash_hold.max(draw);
            if t < hold {
                return Phase::Logo(if draw > 0. { (t / draw).min(1.) } else { 1. });
            }
            t -= hold;
        }
        if plan.restore > 0 {
            if t < 0.72 {
                return Phase::Restoring;
            }
            t -= 0.72;
        }
    } else {
        if t < 0.45 {
            return Phase::Before;
        }
        t -= 0.45;
    }
    if t < if plan.picker { 0.85 } else { 0.48 } {
        Phase::Destination
    } else {
        Phase::Done
    }
}

struct Outcome {
    page: Page,
    title: String,
    note: String,
    logo: Option<f32>,
    // A replay button never competes with a real application shortcut.
    secondary: Option<(&'static str, Action)>,
}

fn show(plan: &Plan, ws: &Workspace, b: &Behavior, phase: Phase) -> Outcome {
    let playing = phase != Phase::Done;
    let mut page = plan.page.clone();
    let mut logo = None;
    let mut second = None;
    let mut label = None;
    let mut explanation = None;
    match phase {
        Phase::Before => {
            page = Page::Workspace;
            label = Some("Current window");
            explanation = Some("Your window before the action.");
        }
        Phase::Logo(progress) => {
            logo = Some(progress);
            label = Some("Introduction");
            explanation =
                Some("The logo stays until the minimum duration has passed and the app is ready.");
        }
        Phase::Restoring => {
            page = Page::Workspace;
            label = Some("Restoring tabs");
            explanation = Some("The start page opens after your previous workspace returns.");
        }
        Phase::Done if ws.view == View::Enter && page == Page::Home => {
            page = if b.lead == Lead::Terminal {
                Page::Shell
            } else {
                Page::Recent
            };
            second = Some(("Back", Action::Back));
        }
        Phase::Done if plan.picker && ws.view == View::Result => {
            page = Page::Picker;
            if b.atlas != AtlasMode::Persistent {
                second = Some(("Dismiss", Action::Pick))
            } else {
                second = Some(("Pick window", Action::Pick))
            }
        }
        Phase::Done if plan.picker && ws.view == View::Destination => {
            second = Some(("Show picker", Action::Back));
            explanation = Some("The session picker opens after this step.");
        }
        Phase::Done if ws.view == View::AfterPicker || ws.view == View::BehindPalette => {
            if page == Page::Palette {
                page = if plan.restore > 0 || plan.route == Route::Tab {
                    Page::Workspace
                } else {
                    Page::Home
                };
            }
            second = Some(("Back", Action::Back));
        }
        _ if !playing && page == Page::Home => second = Some(("Try Return", Action::TryReturn)),
        _ if !playing && page == Page::Palette => second = Some(("Dismiss", Action::Dismiss)),
        _ => {}
    }
    let title = if let Some(t) = label {
        t.into()
    } else {
        match &page {
            Page::Home => format!("Home · {}", ws.cache.background(b)),
            Page::Layout(name) => format!("Layout · {name}"),
            Page::Website(_) if b.then == Then::LastPage && plan.route != Route::Link => {
                "Last webpage".into()
            }
            _ => short_page(&page).into(),
        }
    };
    let mut note = explanation
        .unwrap_or_else(|| page_note(&page, b, plan))
        .to_owned();
    if page == Page::Picker && plan.page == Page::Palette {
        note = "The picker replaces the palette. ".to_owned() + &note;
    }
    if plan.route == Route::Window && plan.startup && !playing && page != Page::Picker {
        note += " No session is restored.";
    }
    Outcome {
        page,
        title,
        note,
        logo,
        secondary: second,
    }
}

impl App {
    // The event rail and preview are pinned. Only the inspector is returned
    // as a scrolling viewport to the shared settings layout.
    pub(in crate::settings) fn start_header(
        &mut self,
        scene: &mut Scene,
        p: &mut SettingsPane,
        content: Rect,
    ) -> Rect {
        if self
            .start_workspace
            .cache
            .at
            .is_none_or(|t| clock::since(t).as_secs_f32() > 1.5)
        {
            let mut cache = std::mem::take(&mut self.start_workspace.cache);
            cache.refresh(self);
            self.start_workspace.cache = cache;
        }
        self.start_search(p);
        let plan = self.start_plan();
        if !plan.picker && self.start_workspace.view == View::Destination {
            self.start_workspace.view = View::Result;
        }
        scene.layer(Some(content));
        let ink = self.theme.ink;
        let cut = self.px(1.);
        let width = (content.w - self.px(if content.w < self.px(600.) { 24. } else { 52. }))
            .clamp(1., self.px(1190.));
        let x = content.x + ((content.w - width) * 0.5).floor();
        let mut y = content.y;
        let side = width >= self.px(728.);
        let title = content.h > self.px(if side { 410. } else { 590. });
        if title {
            let h = self.px(if content.h < self.px(560.) { 47. } else { 61. });
            let band = Rect::new(x, y, width, h);
            self.start_word(scene, band, self.start_title(32.), "start / new tab", 0.);
            if width > self.px(510.) {
                self.start_word(
                    scene,
                    band,
                    self.start_dim(),
                    "Previews never open tabs or windows",
                    1.,
                );
            }
            y += h;
        }
        let rail_h = self.px(if content.h < self.px(510.) { 34. } else { 42. });
        let w = width / 5.;
        let small = w < self.px(109.);
        for (index, r) in Route::ALL.into_iter().enumerate() {
            let area = Rect::new(x + w * index as f32, y, w, rail_h);
            let selected = r == plan.route;
            let name = if small {
                match r {
                    Route::Window => "Window",
                    Route::Tab => "Tab",
                    Route::Link => "Link",
                    _ => r.name(),
                }
                .into()
            } else if w
                >= self.px(if cfg!(target_os = "macos") {
                    153.
                } else {
                    190.
                })
            {
                match r {
                    Route::Tab => format!("New tab  {}", key("T", !cfg!(target_os = "macos"))),
                    Route::Window => format!("New window  {}", key("N", false)),
                    _ => r.name().into(),
                }
            } else {
                r.name().into()
            };
            self.start_button(
                scene,
                area,
                &name,
                Hit::Start(Action::Route(r)),
                false,
                (!small).then(|| r.icon()),
            );
            if selected {
                scene.rect(area, fade(ink, 0.065));
                scene.hline(
                    area.x,
                    area.bottom() - self.px(2.),
                    area.w,
                    self.px(2.),
                    self.studio_accent(),
                );
            }
        }
        y += rail_h;
        scene.hline(x, y, width, cut, fade(ink, 0.26));
        y += cut;
        let available = (content.bottom() - y).max(1.);
        let (preview, editor) = if side {
            let gap = self.px(40.);
            let panel = (width * 0.39).max(self.px(330.)).min(self.px(454.));
            let edge = x + width - panel;
            scene.vline(edge - gap * 0.5, y, available, cut, fade(ink, 0.16));
            (
                Rect::new(x, y, width - panel - gap, available),
                Rect::new(edge, y, panel, available),
            )
        } else {
            let height = (available * 0.48).min(self.px(390.));
            scene.hline(x, y + height, width, cut, fade(ink, 0.22));
            (
                Rect::new(x, y, width, height),
                Rect::new(
                    x,
                    y + height + cut,
                    width,
                    (available - height - cut).max(1.),
                ),
            )
        };
        if preview.h >= self.px(55.) {
            scene.layer(Some(preview));
            self.start_preview(scene, preview, &plan, side);
        }
        scene.layer(None);
        editor
    }

    fn start_preview(&mut self, scene: &mut Scene, area: Rect, plan: &Plan, side: bool) {
        let phase = if let Some(begin) = self.start_workspace.play {
            let draw = if self.motion.reduced() {
                0.
            } else {
                crate::plate::DRAW * self.plate_k()
            };
            let phase = phase(
                plan,
                &self.behavior,
                clock::since(begin).as_secs_f32(),
                draw,
            );
            if phase == Phase::Done {
                self.start_workspace.play = None;
            } else {
                self.dirty = true;
            }
            phase
        } else {
            Phase::Done
        };
        let out = show(plan, &self.start_workspace, &self.behavior, phase);
        self.start_workspace.status =
            format!("{} preview. {}. {}", plan.route.name(), out.title, out.note);
        let running = self.start_workspace.play.is_some();
        let compact = area.h < self.px(310.) || area.w < self.px(360.);
        let top = self.px(if compact { 37. } else { 66. });
        let bh = self.px(if compact { 26. } else { 32. });
        let play_name = if running {
            "Stop"
        } else if compact {
            "Play"
        } else {
            match plan.route {
                Route::Launch => "Play launch",
                Route::Tab => "Try tab",
                Route::Window => "Try window",
                Route::Link => "Try link",
                Route::Home => "Try Home",
            }
        };
        let play_icon = if running {
            icons::PAUSE_FILL
        } else {
            icons::PLAY_FILL
        };
        let bw = (self.fonts.measure_as_is(self.start_bold(), play_name) + self.px(38.))
            .min(area.w * 0.38);
        let b = Rect::new(area.right() - bw, area.y + (top - bh) * 0.5, bw, bh);
        self.start_button(
            scene,
            b,
            play_name,
            Hit::Start(if running { Action::Stop } else { Action::Play }),
            true,
            Some(play_icon),
        );
        let mut edge = b.x - self.px(6.);
        if let Some((word, action)) = out.secondary {
            let w = (self.fonts.measure_as_is(self.start_bold(), word) + self.px(28.))
                .min(area.w * 0.34);
            let id = match action {
                Action::Back => icons::BACK,
                Action::TryReturn => icons::ENTER,
                _ => icons::CHECK,
            };
            edge -= w;
            self.start_button(
                scene,
                Rect::new(edge, b.y, w, b.h),
                word,
                Hit::Start(action),
                false,
                Some(id),
            );
        }
        let head = Rect::new(area.x, area.y, edge - area.x - self.px(4.), top);
        self.start_word(
            scene,
            head,
            self.start_title(if compact {
                19.
            } else if head.w < self.px(200.) {
                22.
            } else {
                27.
            }),
            &out.title,
            0.,
        );
        let chain = plan.startup && area.h > self.px(315.);
        let summary_h = if chain { self.px(38.) } else { 0. };
        let dim = self.start_dim();
        let lh = dim.px * 1.48;
        let lines = crate::reader::wrap(&self.fonts, dim, &out.note, area.w);
        let foot = if area.h < self.px(135.) {
            0.
        } else if compact {
            lh * 2. + self.px(7.)
        } else {
            lh * 3. + self.px(16.)
        };
        let receipt_h = if side && area.h >= self.px(413.) {
            self.px(38.)
        } else {
            0.
        };
        let free = (area.h - top - summary_h - foot - receipt_h).max(1.);
        let width = area.w.min(free * if side { 1.82 } else { 2.0 });
        let height = free.min(width * 0.65);
        let screen = Rect::new(area.x + (area.w - width) * 0.5, area.y + top, width, height);
        if width >= self.px(74.) && height >= self.px(42.) {
            self.start_desktop(scene, screen, plan, &out);
        }
        let mut y = screen.bottom() + self.px(5.);
        if receipt_h > 0. {
            self.start_receipt(
                scene,
                Rect::new(area.x, y, area.w, receipt_h),
                plan,
                &out,
                phase,
            );
            y += receipt_h;
        }
        if chain {
            self.start_sequence(scene, Rect::new(area.x, y, area.w, summary_h), plan);
            y += summary_h;
        } else if !compact {
            y += self.px(7.);
        }
        for line in lines.iter().take(if compact { 2 } else { 3 }) {
            if y + lh > area.bottom() + 1. {
                break;
            }
            self.start_word(scene, Rect::new(area.x, y, area.w, lh), dim, line, 0.);
            y += lh;
        }
    }

    fn start_receipt(&mut self, scene: &mut Scene, r: Rect, p: &Plan, out: &Outcome, phase: Phase) {
        let prior = match p.route {
            Route::Launch => p.restore,
            Route::Window => 0,
            _ => self
                .tabs
                .iter()
                .filter(|t| t.peek.is_none() && !t.hatch)
                .count(),
        };
        let count = |n| format!("{n} tab{}", if n == 1 { "" } else { "s" });
        let before = if prior == 0 {
            "New window".to_string()
        } else if p.route == Route::Launch {
            format!("{} to restore", count(prior))
        } else {
            count(prior)
        };
        let change = match phase {
            Phase::Before => "Before".into(),
            Phase::Logo(_) => "Opening…".into(),
            Phase::Restoring => "Restoring…".into(),
            _ => match &p.page {
                Page::Layout(name) => format!("+ {name}"),
                Page::Home if p.reuse => "Existing Home".into(),
                Page::Palette if out.page == Page::Picker => if prior == 0 {
                    "Picker over Home"
                } else {
                    "Same tabs · picker"
                }
                .into(),
                Page::Palette if out.page != Page::Palette => {
                    if prior == 0 { "Home" } else { "Same tabs" }.into()
                }
                Page::Palette => if prior == 0 {
                    "Palette over Home"
                } else {
                    "Same tabs · palette"
                }
                .into(),
                Page::Workspace => "Restored session".into(),
                Page::Little => "Separate window".into(),
                Page::Behind => "+ Link behind".into(),
                _ => format!(
                    "+ {}",
                    if out.page == Page::Shell {
                        "Terminal"
                    } else {
                        short_page(&p.page)
                    }
                ),
            },
        };
        let st = self.start_dim();
        let gap = self.px(10.);
        let left = (self.fonts.measure_as_is(st, &before) + gap).min(r.w * 0.47);
        self.start_word(scene, Rect::new(r.x, r.y, left, r.h), st, &before, 0.);
        let tag = Rect::new(
            r.x + left,
            r.y + self.px(5.),
            (self.fonts.measure_as_is(self.start_bold(), &change) + gap * 2.).min(r.w - left),
            r.h - self.px(10.),
        );
        scene.rect(tag, fade(self.theme.ink, 0.08));
        self.start_word(scene, tag, self.start_bold(), &change, 0.5);
        scene.hline(
            r.x,
            r.bottom(),
            r.w,
            self.px(1.),
            fade(self.theme.ink, 0.18),
        );
    }

    fn start_sequence(&mut self, scene: &mut Scene, r: Rect, plan: &Plan) {
        let b = &self.behavior;
        let mut parts = vec![];
        if plan.route == Route::Launch {
            parts.push((Field::Placement, placement(b.window_start).to_string()));
        }
        let intro = if b.splash == SplashMode::None {
            "No logo".to_owned()
        } else {
            format!(
                "{} {:.1}s",
                if b.splash == SplashMode::Draw {
                    "Draw"
                } else {
                    "Still"
                },
                b.splash_hold
            )
        };
        parts.push((Field::Logo, intro));
        if plan.route == Route::Launch {
            parts.push((
                Field::Keep,
                if !b.remember {
                    "Fresh".into()
                } else if plan.restore == 0 {
                    "No saved tabs".into()
                } else {
                    format!("Restore {}", plan.restore)
                },
            ));
        }
        parts.push((Field::Destination, short_page(&plan.page).into()));
        if plan.picker {
            parts.push((Field::Picker, "Picker".into()));
        }
        let gap = self.px(11.);
        let label = Style {
            color: self.studio_accent(),
            ..self.start_dim()
        };
        let need = parts
            .iter()
            .map(|(_, t)| self.fonts.measure_as_is(label, t) + self.px(10.))
            .sum::<f32>();
        let room = r.w - gap * (parts.len() - 1) as f32;
        let mut x = r.x;
        for (i, (field, text)) in parts.iter().enumerate() {
            if i != 0 {
                self.fonts.draw_icon(
                    scene,
                    icons::CARET_RIGHT,
                    gap,
                    x,
                    r.y + (r.h - gap) * 0.5,
                    self.theme.dim,
                );
                x += gap;
            }
            let full = self.fonts.measure_as_is(label, text) + self.px(10.);
            let rect = Rect::new(x, r.y, full * (room / need).min(1.), r.h);
            if rect.contains(self.mouse.0, self.mouse.1) {
                scene.rect(rect, fade(self.theme.ink, 0.07));
            }
            self.start_word(scene, rect, label, text, 0.5);
            self.settings_hits
                .push((rect, Hit::Start(Action::Jump(*field))));
            x += rect.w;
        }
    }

    fn start_desktop(&mut self, scene: &mut Scene, screen: Rect, plan: &Plan, out: &Outcome) {
        let parent = scene.clip();
        scene.layer(Some(screen));
        let ink = self.theme.ink;
        let paper = self.paper();
        let palette = super::studio::palette(&self.theme);
        let mut window = screen;
        if plan.route == Route::Launch && self.behavior.window_start != WindowStart::Fullscreen {
            let stops = [
                surface::mix(paper, palette[1], 0.72),
                palette[0],
                surface::mix(palette[5], ink, 0.50),
            ];
            scene.push(Instance::rounded_stops(screen, 0., &stops, 35., 0., false));
            let bar = screen.h * 0.052;
            scene.rect(
                Rect::new(screen.x, screen.y, screen.w, bar),
                fade(paper, 0.90),
            );
            if bar >= self.px(10.) {
                let menu = Rect::new(screen.x + bar * 0.75, screen.y, screen.w - bar * 1.5, bar);
                let st = Style {
                    px: (bar * 0.53).round(),
                    color: ink,
                    ..self.start_dim()
                };
                self.start_word(scene, menu, st, "nus     File     Edit     View", 0.);
                self.start_word(scene, menu, st, "9:41", 1.);
            }
            window = match self.behavior.window_start {
                WindowStart::Last => Rect::new(
                    screen.x + screen.w * 0.055,
                    screen.y + screen.h * 0.108,
                    screen.w * 0.84,
                    screen.h * 0.82,
                ),
                WindowStart::Centered => Rect::new(
                    screen.x + screen.w * 0.125,
                    screen.y + screen.h * 0.15,
                    screen.w * 0.75,
                    screen.h * 0.75,
                ),
                _ => Rect::new(screen.x, screen.y + bar, screen.w, screen.h - bar),
            };
            for i in [3., 2., 1.] {
                let d = screen.w * 0.006 * i;
                scene.push(Instance::rounded(
                    Rect::new(
                        window.x - d,
                        window.y - d * 0.2,
                        window.w + 2. * d,
                        window.h + 2. * d,
                    ),
                    d,
                    fade(ink, 0.09),
                ));
            }
        }
        let stroke = self.px(1.).min(window.w * 0.01);
        let r = window.inset(stroke);
        scene.rect(window, self.surface.signal);
        scene.rect(r, paper);
        scene.layer(Some(r));
        if let Some(progress) = out.logo {
            self.draw_start_logo(scene, r, progress);
        } else {
            let height = (r.h * 0.08).clamp(self.px(9.), self.px(24.));
            let bar = Rect::new(r.x, r.y, r.w, height);
            let mut x = bar.x + height * 0.4;
            for col in [palette[0], palette[1], palette[2]] {
                let d = height * 0.33;
                scene.push(Instance::rounded(
                    Rect::new(x, bar.y + (height - d) * 0.5, d, d),
                    d * 0.5,
                    col,
                ));
                x += d * 1.55;
            }
            x += height * 0.25;
            let size = height * 0.69;
            let wordmark = Style {
                px: size,
                font: self.f.wordmark,
                color: ink,
                tracking: 0.,
            };
            self.start_word(
                scene,
                Rect::new(x, r.y, height * 1.9, height),
                wordmark,
                "nus",
                0.,
            );
            x += height * 1.65;
            let label = Style {
                px: height * 0.51,
                color: ink,
                ..self.start_dim()
            };
            let name = short_page(&out.page);
            let title = if plan.restore > 0 && plan.route == Route::Launch {
                format!("{name}   ·   {} to restore", plan.restore)
            } else {
                name.into()
            };
            self.start_word(
                scene,
                Rect::new(x, r.y, (r.right() - x - height * 3.).max(1.), height),
                label,
                &title,
                0.,
            );
            for (i, id) in [icons::SEARCH, icons::SETTINGS, icons::SIDEBAR]
                .into_iter()
                .enumerate()
            {
                self.fonts.draw_icon(
                    scene,
                    id,
                    height * 0.54,
                    r.right() - height * (0.82 + i as f32 * 0.86),
                    r.y + height * 0.22,
                    ink,
                );
            }
            scene.hline(r.x, bar.bottom(), r.w, stroke, fade(ink, 0.28));
            let inner = Rect::new(
                r.x,
                bar.bottom() + stroke,
                r.w,
                r.bottom() - bar.bottom() - stroke,
            );
            scene.layer(Some(inner));
            if out.page == Page::Home {
                self.draw_start_home(scene, inner);
                if out.secondary.is_some_and(|(_, a)| a == Action::TryReturn) {
                    self.settings_hits
                        .push((inner, Hit::Start(Action::TryReturn)));
                }
            } else {
                self.draw_start_scene(scene, inner, &out.page, plan.startup && plan.restore == 0);
            }
        }
        scene.layer(parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_workspace_launch_order_and_picker_precedence() {
        let b = Behavior {
            remember: true,
            then: Then::Palette,
            atlas: AtlasMode::Persistent,
            splash: SplashMode::Still,
            splash_hold: 1.5,
            new_window: NewWindow::Launch,
            ..Default::default()
        };
        let ws = Workspace::default();
        let launch = destination(&b, Route::Launch, None, None, 4, false);
        assert_eq!(phase(&launch, &b, 0.2, 0.56), Phase::Logo(1.));
        assert_eq!(phase(&launch, &b, 1.55, 0.56), Phase::Restoring);
        assert_eq!(phase(&launch, &b, 2.25, 0.56), Phase::Destination);
        assert_eq!(show(&launch, &ws, &b, Phase::Done).page, Page::Picker);
        let win = destination(&b, Route::Window, None, None, 4, false);
        assert_eq!(win.restore, 0);
        assert_eq!(phase(&win, &b, 1.55, 0.56), Phase::Destination);
        assert_eq!(show(&win, &ws, &b, Phase::Done).page, Page::Picker);
        let tab = destination(&b, Route::Tab, None, None, 4, false);
        assert_eq!(show(&tab, &ws, &b, Phase::Done).page, Page::Palette);
        assert!(!tab.startup);
        let ws = Workspace {
            view: View::AfterPicker,
            ..Default::default()
        };
        assert_eq!(show(&launch, &ws, &b, Phase::Done).page, Page::Workspace);
        assert_eq!(show(&win, &ws, &b, Phase::Done).page, Page::Home);
    }
    #[test]
    fn start_workspace_no_splash_skips_a_long_hold() {
        let b = Behavior {
            then: Then::Prompt,
            splash: SplashMode::None,
            splash_hold: 2.6,
            remember: false,
            ..Default::default()
        };
        let launch = destination(&b, Route::Launch, None, None, 5, true);
        assert_eq!(phase(&launch, &b, 0., 0.56), Phase::Destination);
        assert!(!launch.reuse);
        assert_eq!(launch.restore, 0);
        assert_eq!(
            site_label("https://name@example.org/path?private=value"),
            "example.org"
        );
    }
}
