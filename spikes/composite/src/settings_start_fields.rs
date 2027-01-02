//! The editor only builds rows reachable from the event being previewed.
use super::*;
use Field::{
    Address, Artwork, Background, Destination, Hold, Keep, Layout, Lead, Login, Logo, Outside,
    Picker, Place, Placement, Weather, Window,
};

type Options = Vec<(String, Hit)>;
enum Row {
    Heading(&'static str, String),
    Note(String),
    Select(Field, String, Options, Option<usize>),
    Item(Field, String, Hit, bool),
    Buttons(Field, &'static str, Options, Option<usize>),
    Hold,
}
impl Row {
    fn field(&self) -> Option<Field> {
        match self {
            Self::Select(k, ..) | Self::Item(k, ..) | Self::Buttons(k, ..) => Some(*k),
            Self::Hold => Some(Hold),
            _ => None,
        }
    }
}
fn choices<const N: usize>(items: [(&str, Hit); N]) -> Options {
    items.into_iter().map(|(s, h)| (s.to_owned(), h)).collect()
}
fn yes_no(k: Field, on: bool, hit: fn(bool) -> Hit) -> Row {
    Row::Buttons(
        k,
        k.label(),
        choices([("Off", hit(false)), ("On", hit(true))]),
        Some(usize::from(on)),
    )
}

fn select(
    rows: &mut Vec<Row>,
    open: Option<Field>,
    field: Field,
    options: Options,
    selected: Option<usize>,
    fallback: &str,
) {
    let name = selected
        .and_then(|i| options.get(i))
        .map(|(n, _)| n.clone())
        .unwrap_or_else(|| fallback.into());
    let menu = if open == Some(field) {
        options
            .iter()
            .enumerate()
            .map(|(i, (s, h))| Row::Item(field, s.clone(), *h, selected == Some(i)))
            .collect()
    } else {
        Vec::new()
    };
    rows.push(Row::Select(field, name, options, selected));
    rows.extend(menu);
}

fn inspector(plan: &Plan, b: &Behavior, ws: &Workspace, login_note: &str) -> Vec<Row> {
    use Row::{Buttons, Heading, Note};
    let menu = ws.menu;
    let c = &ws.cache;
    let mut rows = Vec::new();
    if plan.route == Route::Link {
        rows.push(Heading("Links from other apps", String::new()));
        rows.push(Buttons(
            Outside,
            "Open in",
            choices([
                ("Little window", Hit::Outside(super::Outside::Little)),
                ("New tab here", Hit::Outside(super::Outside::NewTab)),
            ]),
            Some(usize::from(b.outside == super::Outside::NewTab)),
        ));
        if b.outside == super::Outside::NewTab {
            rows.push(Buttons(
                Outside,
                "Focus",
                choices([
                    ("Behind", Hit::OpenedBy(OpenedBy::Behind)),
                    ("In front", Hit::OpenedBy(OpenedBy::Front)),
                ]),
                Some(usize::from(b.opened_by_others == OpenedBy::Front)),
            ));
            rows.push(Note(
                "Shared with Tabs. This also affects tabs opened by agents and rules.".into(),
            ));
        } else {
            rows.push(Note(
                "An available little browser window is reused. Your active tab stays in place."
                    .into(),
            ))
        }
        rows.push(Heading("Connected setting", String::new()));
        rows.push(Note("Changing what Return does on an empty Home prompt resets where outside links open. You can override that choice here.".into()));
        rows.push(Buttons(
            Outside,
            "",
            choices([("Edit Home prompt →", Hit::Start(Action::Route(Route::Home)))]),
            None,
        ));
        return rows;
    }
    if plan.route == Route::Window {
        rows.push(Heading("New window", key("N", false)));
        let opts = choices([
            ("Home prompt", Hit::NewWindow(NewWindow::Prompt)),
            ("Terminal", Hit::NewWindow(NewWindow::Shell)),
            ("Same as launch", Hit::NewWindow(NewWindow::Launch)),
        ]);
        let selected = opts
            .iter()
            .position(|i| i.1 == Hit::NewWindow(b.new_window));
        select(&mut rows, menu, Window, opts, selected, "");
        rows.push(Note(match b.new_window{
            NewWindow::Prompt=>"Home opens with folder choices, independent of the shared start page.",
            NewWindow::Shell=>"Start a terminal in the current window’s working folder.",
            NewWindow::Launch=>"Use the launch logo, start page and picker. Keep the original session in its own window.",
        }.into()));
    }
    if plan.shared {
        let mut badge = format!("Launch + {}", key("T", !cfg!(target_os = "macos")));
        if b.new_window == NewWindow::Launch {
            badge += &format!(" + {}", key("N", false));
        }
        rows.push(Heading("Start page", badge));
        let opts = choices([
            ("Home prompt", Hit::Then(Then::Prompt)),
            ("Palette only", Hit::Then(Then::Palette)),
            ("Website", Hit::Then(Then::HomePage)),
            ("Saved layout", Hit::Then(Then::Layout)),
            ("Last webpage", Hit::Then(Then::LastPage)),
        ]);
        let selected = opts.iter().position(|i| i.1 == Hit::Then(b.then));
        select(
            &mut rows,
            menu,
            Destination,
            opts,
            selected,
            match b.then {
                Then::Shell => "Terminal",
                _ => "Restore session",
            },
        );
        match b.then {
            Then::HomePage => {
                rows.push(Buttons(
                    Address,
                    "Address",
                    vec![(
                        if b.home_url.is_empty() {
                            "Set address".into()
                        } else {
                            b.home_url.clone()
                        },
                        Hit::EditHomeUrl,
                    )],
                    None,
                ));
                rows.push(Note(
                    "Edit the address in the prompt. The preview never loads the website.".into(),
                ));
            }
            Then::Layout => {
                if !c.layouts.is_empty() {
                    let opts = c
                        .layouts
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (n.clone(), Hit::StartupLayout(i)))
                        .collect();
                    let selected = c
                        .layouts
                        .iter()
                        .position(|n| b.then_layout.is_empty() || *n == b.then_layout);
                    select(
                        &mut rows,
                        menu,
                        Layout,
                        opts,
                        selected,
                        "Unavailable layout",
                    );
                } else {
                    rows.push(Note(
                        "No layouts saved. Save this window to use its tabs and panes.".into(),
                    ));
                }
                let exists = c.layouts.iter().any(|n| n == "launch");
                let mut actions = Vec::new();
                if c.can_save_layout {
                    actions.push((
                        if exists {
                            "Replace “launch”"
                        } else {
                            "Save this window as “launch”"
                        }
                        .to_owned(),
                        Hit::SetLaunchTabs,
                    ));
                } else {
                    rows.push(Note(
                        "Open a terminal, webpage or saved file to save this window as “launch”."
                            .into(),
                    ));
                }
                if exists {
                    actions.push(("Clear “launch”".into(), Hit::ClearLaunchTabs));
                }
                if !actions.is_empty() {
                    rows.push(Buttons(Layout, "", actions, None));
                }
                if c.can_save_layout && exists && b.then_layout != "launch" {
                    rows.push(Note(
                        "Replacing “launch” also selects it as your start page.".into(),
                    ));
                }
            }
            Then::LastPage => rows.push(Note(
                "Uses your most recent webpage, even when session restore is off.".into(),
            )),
            Then::Palette => rows.push(Note(
                "The command palette opens over the current tab without adding another.".into(),
            )),
            _ => {}
        }
        if let Some(why) = plan.fallback {
            rows.push(Note(why.into()));
        }
    } else if plan.page == Page::Home {
        rows.push(Heading("Home prompt", "All Home tabs".into()));
    }
    if plan.page == Page::Home {
        let mut opts = choices([
            ("Prompt only", Hit::HomeLook(HomeLook::Line)),
            ("Logo & prompt", Hit::HomeLook(HomeLook::Plate)),
        ]);
        opts.extend(
            c.art
                .iter()
                .enumerate()
                .map(|(i, a)| (art_name(a), Hit::HomeArt(i))),
        );
        let selected = match b.home_look {
            HomeLook::Line => Some(0),
            HomeLook::Plate => Some(1),
            HomeLook::Art => c
                .art
                .iter()
                .position(|a| a.key == b.home_art)
                .map(|i| i + 2),
        };
        select(
            &mut rows,
            menu,
            Background,
            opts,
            selected,
            "Unavailable artwork",
        );
        if uses_place(b) {
            let place = b.place.map(|[lat, lon]| {
                format!(
                    "{:.1}° {} · {:.1}° {}",
                    lat.abs(),
                    if lat < 0. { "S" } else { "N" },
                    lon.abs(),
                    if lon < 0. { "W" } else { "E" }
                )
            });
            rows.push(Buttons(
                Place,
                "Location",
                vec![(
                    place.unwrap_or_else(|| "Choose location".into()),
                    Hit::PlaceEdit,
                )],
                None,
            ));
            if sky(b) && (b.place.is_some() || b.sky_weather) {
                if b.place.is_none() {
                    rows.push(Note("Adding a location will resume local weather.".into()));
                    rows.push(Buttons(
                        Weather,
                        "Weather",
                        choices([("Turn off weather", Hit::SkyWeather(false))]),
                        None,
                    ));
                } else {
                    rows.push(yes_no(Weather, b.sky_weather, Hit::SkyWeather));
                }
                rows.push(Note("Local weather sends your IP and coordinates rounded to 0.001° to MET Norway. The preview shows an illustrated sky.".into()));
                if b.sky_weather {
                    rows.push(Note("Forecast data from MET Norway · api.met.no · CC BY 4.0. Turning weather off clears the cached forecast.".into()));
                }
            } else {
                rows.push(Note(
                    if sky(b) {
                        "Optional. Choose a place for the sun, moon and local weather."
                    } else {
                        "Optional. A place sets your local view of the sky."
                    }
                    .into(),
                ));
            }
        }
        rows.push(Buttons(
            Lead,
            "Empty prompt ↵",
            choices([
                ("Terminal", Hit::Lead(super::Lead::Terminal)),
                ("Recent items", Hit::Lead(super::Lead::Browser)),
            ]),
            Some(usize::from(b.lead == super::Lead::Browser)),
        ));
        rows.push(Note(format!("Return opens {}. Changing this also puts {} first in the menu and resets outside links.",if b.lead==super::Lead::Terminal{"a terminal"}else{"recent items"},if b.lead==super::Lead::Terminal{"shells"}else{"pages"})));
        rows.push(Buttons(
            Lead,
            "Outside links",
            vec![(
                if b.outside == super::Outside::Little {
                    "Little window →"
                } else {
                    "New tab here →"
                }
                .into(),
                Hit::Start(Action::Route(Route::Link)),
            )],
            None,
        ));
        rows.push(Buttons(
            Artwork,
            "",
            choices([
                ("Create artwork", Hit::AddArt),
                ("Ask assistant", Hit::AskArt),
                ("Open folder", Hit::OpenArtFolder),
            ]),
            None,
        ));
    } else if plan.shared {
        rows.push(Buttons(
            Background,
            "",
            choices([(
                "Edit Home separately →",
                Hit::Start(Action::Route(Route::Home)),
            )]),
            None,
        ));
    }
    if plan.startup {
        rows.push(Heading(
            if plan.route == Route::Launch {
                "Window & introduction"
            } else {
                "Introduction"
            },
            String::new(),
        ));
        if plan.route == Route::Launch {
            let opts = choices([
                ("Last size & position", Hit::WindowStart(WindowStart::Last)),
                (
                    "Centered · 1440 × 900",
                    Hit::WindowStart(WindowStart::Centered),
                ),
                ("Maximized", Hit::WindowStart(WindowStart::Maximized)),
                ("Fullscreen", Hit::WindowStart(WindowStart::Fullscreen)),
            ]);
            let selected = opts
                .iter()
                .position(|i| i.1 == Hit::WindowStart(b.window_start));
            select(&mut rows, menu, Placement, opts, selected, "");
        }
        let opts = choices([
            ("Draw", Hit::Splash(SplashMode::Draw)),
            ("Still", Hit::Splash(SplashMode::Still)),
            ("None", Hit::Splash(SplashMode::None)),
        ]);
        let selected = opts.iter().position(|i| i.1 == Hit::Splash(b.splash));
        rows.push(Buttons(Logo, "Logo", opts, selected));
        if b.splash != SplashMode::None {
            rows.push(Row::Hold);
        }
        rows.push(Heading("Session", String::new()));
        if plan.route == Route::Launch {
            rows.push(Buttons(
                Keep,
                "On quit",
                choices([
                    ("Keep tabs", Hit::Remember(true)),
                    ("Start fresh", Hit::Remember(false)),
                ]),
                Some(usize::from(!b.remember)),
            ));
            rows.push(Note(if b.remember{"Reopen tabs and windows before the start page. Start fresh clears the saved session immediately."}else{"No session is saved. Recent webpages and saved layouts are separate."}.into()));
        }
        let opts = choices([
            ("On demand", Hit::Atlas(AtlasMode::Planet)),
            ("Show at launch", Hit::Atlas(AtlasMode::AtLaunch)),
            ("Require selection", Hit::Atlas(AtlasMode::Persistent)),
        ]);
        let selected = opts.iter().position(|i| i.1 == Hit::Atlas(b.atlas));
        select(&mut rows, menu, Picker, opts, selected, "");
        if plan.picker {
            let mut note = if b.then == Then::Palette {
                "The session picker replaces the palette. ".to_owned()
            } else {
                String::new()
            };
            note += if b.atlas == AtlasMode::Persistent {
                "Choose a tab or session to continue."
            } else {
                "Press Esc to dismiss it."
            };
            rows.push(Note(note));
        }
        if plan.route == Route::Launch {
            rows.push(yes_no(Login, c.login, Hit::LoginItem));
            if !login_note.is_empty() {
                rows.push(Note(login_note.into()));
            }
        }
    }
    rows
}

impl App {
    pub(in crate::settings) fn draw_start_fields(
        &mut self,
        scene: &mut Scene,
        view: Rect,
        scroll: f32,
    ) -> f32 {
        let rows = inspector(
            &self.start_plan(),
            &self.behavior,
            &self.start_workspace,
            &self.login_note,
        );
        self.start_workspace.selections.clear();
        let inset = self.px(5.);
        let width = (view.w - inset).max(1.);
        let dim = self.start_dim();
        let bold = self.start_bold();
        let ink = self.theme.ink;
        let cut = self.px(1.);
        let mut y = view.y - scroll;
        let h = self.px(39.).max(bold.px * 2.7);
        let lh = dim.px * 1.52;
        let mut reveal = None;
        for (idx, row) in rows.into_iter().enumerate() {
            let field = row.field();
            let y0 = y;
            let mut r = Rect::new(view.x, y, width, h);
            match row {
                Row::Heading(title, badge) => {
                    if idx != 0 {
                        y += self.px(12.);
                        scene.hline(view.x, y, width, cut, fade(ink, 0.20));
                    }
                    y += self.px(9.);
                    let height = self.px(36.);
                    let size = self.px(if width < self.px(330.) { 22. } else { 24. });
                    let st = Style {
                        font: self.f.wordmark,
                        px: size,
                        tracking: 0.,
                        color: ink,
                    };
                    let need = self.fonts.measure_as_is(dim, &badge) + self.px(10.);
                    let stack =
                        !badge.is_empty() && need + self.fonts.measure_as_is(st, title) > width;
                    let label = Rect::new(view.x, y, width, height);
                    self.start_word(scene, label, st, title, 0.);
                    if stack {
                        y += lh;
                        self.start_word(
                            scene,
                            Rect::new(view.x, y + height - lh, width, lh),
                            dim,
                            &badge,
                            0.,
                        );
                    } else {
                        self.start_word(scene, label, dim, &badge, 1.);
                    }
                    y += height;
                }
                Row::Note(text) => {
                    for line in crate::reader::wrap(&self.fonts, dim, &text, width) {
                        self.start_word(scene, Rect::new(view.x, y, width, lh), dim, &line, 0.);
                        y += lh;
                    }
                    y += self.px(5.);
                }
                Row::Item(_, name, hit, on) => {
                    r.h = h * 0.81;
                    let hot = r.contains(self.mouse.0, self.mouse.1);
                    scene.rect(
                        r,
                        fade(
                            ink,
                            if on {
                                0.12
                            } else if hot {
                                0.09
                            } else {
                                0.04
                            },
                        ),
                    );
                    if on {
                        self.fonts.draw_icon(
                            scene,
                            icons::CHECK,
                            self.px(14.),
                            r.x + self.px(10.),
                            r.y + r.h * 0.5 - self.px(7.),
                            ink,
                        );
                    }
                    let text =
                        Rect::new(r.x + self.px(35.), r.y, (r.w - self.px(43.)).max(1.), r.h);
                    self.start_word(
                        scene,
                        text,
                        if on {
                            bold
                        } else {
                            Style { color: ink, ..dim }
                        },
                        &name,
                        0.,
                    );
                    self.settings_hits.push((r, hit));
                    y += r.h;
                }
                Row::Select(k, name, options, active) => {
                    self.start_workspace.selections.push((k, name.clone()));
                    let cycle = k == Background && options.len() > 1;
                    let label = if matches!(k, Destination | Window) {
                        "Open"
                    } else {
                        k.label()
                    };
                    let lw = self.fonts.measure_as_is(bold, label) + self.px(12.);
                    let gap = if cycle { self.px(26.) } else { 0. };
                    let stack = lw + self.px(115.) + 2. * gap > width;
                    self.start_word(
                        scene,
                        Rect::new(
                            r.x,
                            r.y,
                            if stack { width } else { lw },
                            if stack { lh } else { h },
                        ),
                        bold,
                        label,
                        0.,
                    );
                    if stack {
                        y += lh;
                    }
                    let avail = if stack { width } else { width - lw };
                    let need = if cycle {
                        self.px(169.)
                    } else {
                        self.fonts.measure_as_is(dim, &name) + self.px(42.)
                    };
                    let w = need.max(self.px(110.)).min(avail - 2. * gap).max(1.);
                    let area = Rect::new(r.right() - gap - w, y + self.px(4.), w, h - self.px(8.));
                    if cycle && self.start_workspace.menu != Some(k) {
                        let current = active.unwrap_or_default();
                        for (x, i, id) in [
                            (
                                area.x - gap,
                                (current + options.len() - 1) % options.len(),
                                icons::CARET_LEFT,
                            ),
                            (
                                area.right(),
                                (current + 1) % options.len(),
                                icons::CARET_RIGHT,
                            ),
                        ] {
                            self.start_button(
                                scene,
                                Rect::new(x, area.y, gap, area.h),
                                "",
                                options[i].1,
                                false,
                                Some(id),
                            );
                        }
                    }
                    let open = self.start_workspace.menu == Some(k);
                    if open || area.contains(self.mouse.0, self.mouse.1) {
                        scene.rect(area, fade(ink, 0.08));
                    }
                    scene.outline(area, cut, fade(ink, if open { 0.82 } else { 0.32 }));
                    self.start_word(
                        scene,
                        Rect::new(area.x + self.px(10.), area.y, area.w - self.px(32.), area.h),
                        Style { color: ink, ..dim },
                        &name,
                        0.,
                    );
                    self.fonts.draw_icon(
                        scene,
                        icons::CARET_DOWN,
                        self.px(14.),
                        area.right() - self.px(21.),
                        area.y + area.h * 0.5 - self.px(7.),
                        ink,
                    );
                    self.settings_hits.push((area, Hit::Start(Action::Menu(k))));
                    y += h;
                }
                Row::Buttons(k, label, options, selected) => {
                    let xpad = self.px(10.);
                    let min = options
                        .iter()
                        .map(|(s, _)| self.fonts.measure_as_is(bold, s) + 2. * xpad)
                        .sum::<f32>();
                    let lw = if label.is_empty() {
                        0.
                    } else {
                        self.fonts.measure_as_is(bold, label) + xpad
                    };
                    let stack = lw > 0. && lw + min > width;
                    if lw > 0. {
                        self.start_word(
                            scene,
                            Rect::new(
                                view.x,
                                y,
                                if stack { width } else { lw },
                                if stack { lh } else { h },
                            ),
                            bold,
                            label,
                            0.,
                        );
                    }
                    if stack {
                        y += lh;
                    }
                    let mut x = if lw == 0. || min > width {
                        view.x
                    } else {
                        r.right() - min
                    };
                    for (i, (name, hit)) in options.iter().enumerate() {
                        let w = (self.fonts.measure_as_is(bold, name) + 2. * xpad).min(width);
                        if x + w > r.right() + 0.5 && x > view.x + 0.5 {
                            y += h;
                            x = view.x;
                        }
                        let b = Rect::new(x, y + self.px(5.), w, h - self.px(10.));
                        if selected.is_some() {
                            scene.rect(b, fade(ink, 0.065));
                        } else if k == Address || k == Place {
                            scene.outline(b, cut, fade(ink, 0.34));
                        }
                        self.start_button(scene, b, name, *hit, selected == Some(i), None);
                        if selected.is_none() && k != Address && k != Place {
                            scene.hline(
                                x + xpad,
                                b.bottom() - self.px(3.),
                                (w - 2. * xpad).max(1.),
                                cut,
                                fade(ink, 0.4),
                            );
                        }
                        x += w;
                    }
                    y += h;
                }
                Row::Hold => {
                    let w = self.fonts.measure_as_is(bold, Hold.label()) + self.px(12.);
                    let stack = width < w + self.px(155.);
                    self.start_word(
                        scene,
                        Rect::new(
                            view.x,
                            y,
                            if stack { width } else { w },
                            if stack { lh } else { h },
                        ),
                        bold,
                        Hold.label(),
                        0.,
                    );
                    if stack {
                        y += lh;
                    }
                    let pad = if stack { 0. } else { w };
                    let control = Rect::new(
                        view.x + pad,
                        y + h * 0.5 - self.px(16.),
                        (width - pad).max(1.),
                        h,
                    );
                    self.studio_slider(
                        scene,
                        control,
                        Slider::SplashHold,
                        self.slider_value(Slider::SplashHold),
                        &format!("{:.1} s", self.behavior.splash_hold),
                    );
                    y += h;
                }
            }
            if let Some(k) = field {
                if self.start_workspace.jump == Some(k) && reveal.is_none() {
                    let open = self.start_workspace.menu == Some(k);
                    let pos = if open
                        && y0 >= view.y
                        && view.bottom() - y0 >= view.h.min(self.px(182.))
                    {
                        scroll
                    } else {
                        let headroom = if open { self.px(6.) } else { view.h * 0.22 };
                        (y0 + scroll - view.y - headroom).max(0.)
                    };
                    reveal = Some((k, pos));
                }
                if let Some((_, at)) = self
                    .start_workspace
                    .highlight
                    .filter(|(marked, _)| *marked == k)
                {
                    let alpha = 1. - clock::since(at).as_secs_f32() / 1.1;
                    if alpha > 0. {
                        scene.rect(
                            Rect::new(view.x, y0, width, y - y0),
                            fade(ink, alpha * 0.11),
                        );
                        self.dirty = true;
                    }
                }
            }
        }
        self.start_workspace.jump = None;
        if let Some((k, pos)) = reveal {
            self.start_workspace.highlight = Some((k, clock::now()));
            self.dirty = true;
            self.start_workspace.scroll_to = Some(pos);
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Lead as PromptLead, Outside as External};
    #[test]
    fn start_workspace_shows_only_controls_that_can_affect_the_event() {
        let ws = Workspace::default();
        for route in Route::ALL {
            for new_window in [NewWindow::Shell, NewWindow::Launch, NewWindow::Prompt] {
                for then in [
                    Then::HomePage,
                    Then::Prompt,
                    Then::LastPage,
                    Then::Layout,
                    Then::Palette,
                ] {
                    for splash in [SplashMode::None, SplashMode::Draw, SplashMode::Still] {
                        for art in ["sky", "space", "pond"] {
                            for place in [None, Some([0., 0.])] {
                                let b = Behavior {
                                    new_window,
                                    then,
                                    splash,
                                    home_look: HomeLook::Art,
                                    home_art: art.into(),
                                    place,
                                    home_url: "example.org".into(),
                                    ..Default::default()
                                };
                                let plan = destination(
                                    &b,
                                    route,
                                    Some("Work"),
                                    Some("https://example.org"),
                                    3,
                                    true,
                                );
                                let rows = inspector(&plan, &b, &ws, "");
                                let has = |k| rows.iter().any(|r| r.field() == Some(k));
                                let launch = route == Route::Launch;
                                let followed =
                                    route == Route::Window && new_window == NewWindow::Launch;
                                let shared = launch || followed || route == Route::Tab;
                                let home = shared && then == Then::Prompt
                                    || route == Route::Home
                                    || route == Route::Window && new_window == NewWindow::Prompt;
                                assert_eq!(has(Window), route == Route::Window);
                                assert_eq!(has(Outside), route == Route::Link);
                                assert_eq!(has(Placement), launch);
                                assert_eq!(has(Keep), launch);
                                assert_eq!(has(Login), launch);
                                assert_eq!(has(Picker), launch || followed);
                                assert_eq!(
                                    has(Hold),
                                    (launch || followed) && splash != SplashMode::None
                                );
                                assert_eq!(has(Destination), shared);
                                assert_eq!(has(Address), shared && then == Then::HomePage);
                                assert_eq!(has(Lead), home);
                                assert_eq!(has(Place), home && art != "pond");
                                assert_eq!(has(Weather), home && art == "sky" && place.is_some());
                                assert_eq!(
                                    plan.reuse,
                                    home && matches!(route, Route::Home | Route::Tab)
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn home_fallback_and_hidden_search_results_keep_the_controlling_choice() {
        let mut b = Behavior {
            splash: SplashMode::None,
            home_look: HomeLook::Line,
            ..Default::default()
        };
        for target in [Then::HomePage, Then::LastPage, Then::Layout] {
            b.then = target;
            b.home_url = "invalid url".into();
            let plan = destination(&b, Route::Launch, None, None, 3, false);
            assert_eq!(plan.page, Page::Home);
            assert!(plan.fallback.is_some());
            assert_eq!(b.then, target);
        }
        assert_eq!(Address.reveal(&b), Destination);
        assert_eq!(Place.reveal(&b), Background);
        assert_eq!(Hold.reveal(&b), Logo);
        b.home_look = HomeLook::Art;
        b.home_art = "sky".into();
        b.place = None;
        assert_eq!(Weather.reveal(&b), Place);
        b.sky_weather = true;
        assert_eq!(Weather.reveal(&b), Weather);
        b.then = Then::Prompt;
        let p = destination(&b, Route::Launch, None, None, 0, false);
        let rows = inspector(&p, &b, &Workspace::default(), "");
        assert!(rows.iter().any(|r| r.field() == Some(Weather)));
    }
    #[test]
    fn preview_actions_never_save_settings() {
        let mut ws = Workspace::default();
        ws.route_to(Route::Window);
        ws.changed(Hit::Splash(SplashMode::None));
        assert_eq!(ws.route, Route::Window);
        assert!(ws.play.is_none());
        ws.changed(Hit::Lead(PromptLead::Browser));
        assert_eq!(ws.view, View::Enter);
        ws.changed(Hit::Outside(External::NewTab));
        assert_eq!(ws.view, View::Result);
        for route in Route::ALL {
            assert!(!Hit::Start(Action::Route(route)).saves_setting());
        }
        assert!(!Hit::Start(Action::Play).saves_setting());
        assert!(!Hit::Start(Action::Pick).saves_setting());
        assert!(Hit::Then(Then::HomePage).saves_setting());
    }
}
