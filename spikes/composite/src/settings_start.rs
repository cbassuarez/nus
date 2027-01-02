//! The Start / New Tab workspace. Real preferences still go through Hit.
//! Previewing an event only changes this window's transient illustration.
use super::*;
use crate::clock;
use std::time::Instant;

#[path = "settings_start_fields.rs"]
mod fields;
#[path = "settings_start_home.rs"]
mod home;
#[path = "settings_start_preview.rs"]
mod preview;
#[path = "settings_start_scenes.rs"]
mod scenes;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Route {
    #[default]
    Launch,
    Tab,
    Window,
    Link,
    Home,
}
impl Route {
    pub(super) fn adjacent(self, forward: bool) -> Self {
        let i = Self::ALL
            .iter()
            .position(|r| *r == self)
            .unwrap_or_default();
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }
    const ALL: [Self; 5] = [
        Self::Launch,
        Self::Tab,
        Self::Window,
        Self::Link,
        Self::Home,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Launch => "Launch",
            Self::Tab => "New tab",
            Self::Window => "New window",
            Self::Link => "Outside link",
            Self::Home => "Home",
        }
    }
    fn icon(self) -> (&'static str, &'static str) {
        match self {
            Self::Launch => icons::ROCKET,
            Self::Tab => icons::PLUS,
            Self::Window => icons::APP_WINDOW,
            Self::Link => icons::LINK,
            Self::Home => icons::HOME,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Destination,
    Background,
    Address,
    Layout,
    Place,
    Weather,
    Lead,
    Artwork,
    Placement,
    Logo,
    Hold,
    Keep,
    Picker,
    Login,
    Window,
    Outside,
}
impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::Destination => "Start page",
            Self::Background => "Background",
            Self::Address => "Address",
            Self::Layout => "Layout",
            Self::Place => "Location",
            Self::Weather => "Local weather",
            Self::Lead => "Empty prompt",
            Self::Artwork => "Artwork",
            Self::Placement => "Placement",
            Self::Logo => "Logo",
            Self::Hold => "Hold at least",
            Self::Keep => "On quit",
            Self::Picker => "Session picker",
            Self::Login => "Open at login",
            Self::Window => "New window",
            Self::Outside => "Open links in",
        }
    }
    fn from_hit(hit: Hit) -> Option<Self> {
        Some(match hit {
            Hit::Then(_) => Self::Destination,
            Hit::HomeArt(_) | Hit::HomeLook(_) => Self::Background,
            Hit::PlaceEdit => Self::Place,
            Hit::SkyWeather(_) => Self::Weather,
            Hit::Lead(_) => Self::Lead,
            Hit::AddArt | Hit::AskArt | Hit::OpenArtFolder => Self::Artwork,
            Hit::StartupLayout(_) | Hit::SetLaunchTabs | Hit::ClearLaunchTabs => Self::Layout,
            Hit::WindowStart(_) => Self::Placement,
            Hit::NewWindow(_) => Self::Window,
            Hit::EditHomeUrl => Self::Address,
            Hit::Splash(_) => Self::Logo,
            Hit::Slider(Slider::SplashHold, ..) => Self::Hold,
            Hit::Remember(_) => Self::Keep,
            Hit::LoginItem(_) => Self::Login,
            Hit::Atlas(_) => Self::Picker,
            Hit::Outside(_) | Hit::OpenedBy(_) => Self::Outside,
            _ => return None,
        })
    }
    fn search_route(self) -> Route {
        match self {
            Self::Background | Self::Place | Self::Weather | Self::Artwork | Self::Lead => {
                Route::Home
            }
            Self::Window => Route::Window,
            Self::Outside => Route::Link,
            _ => Route::Launch,
        }
    }
    // Reveal the switch controlling an unavailable preference without changing it.
    fn reveal(self, b: &Behavior) -> Self {
        match self {
            Self::Hold if b.splash == SplashMode::None => Self::Logo,
            Self::Address if b.then != Then::HomePage => Self::Destination,
            Self::Layout if b.then != Then::Layout => Self::Destination,
            Self::Place if !uses_place(b) => Self::Background,
            Self::Weather if !sky(b) => Self::Background,
            Self::Weather if b.place.is_none() && !b.sky_weather => Self::Place,
            _ => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Route(Route),
    Menu(Field),
    Jump(Field),
    Play,
    Stop,
    TryReturn,
    Back,
    Pick,
    Dismiss,
}

#[derive(Default)]
pub(crate) struct Workspace {
    route: Route,
    menu: Option<Field>,
    jump: Option<Field>,
    highlight: Option<(Field, Instant)>,
    // Never persist the replay clock or simulated panes.
    play: Option<Instant>,
    view: View,
    cache: Catalog,
    pub(crate) status: String,
    selections: Vec<(Field, String)>,
    pub(super) scroll_to: Option<f32>,
}

#[derive(Default)]
struct Catalog {
    at: Option<Instant>,
    layouts: Vec<String>,
    art: Vec<crate::art::Info>,
    login: bool,
    savable: usize,
    can_save_layout: bool,
}
impl Catalog {
    // Animation frames must not enumerate user files or inspect login items.
    fn refresh(&mut self, app: &App) {
        self.savable = app.session_tab_count();
        self.can_save_layout =
            app.behavior.then == Then::Layout && app.current_layout().has_start_panes();
        self.at = Some(clock::now());
        self.layouts = crate::layout_file::saved()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        self.art = crate::art::list();
        self.login = crate::little::login_item_registered();
    }
    fn selected_layout(&self, b: &Behavior) -> Option<&str> {
        self.layouts
            .iter()
            .find(|n| b.then_layout.is_empty() || **n == b.then_layout)
            .map(String::as_str)
    }
    fn background(&self, b: &Behavior) -> String {
        match b.home_look {
            HomeLook::Line => "Prompt only".into(),
            HomeLook::Plate => "Logo & prompt".into(),
            HomeLook::Art => self
                .art
                .iter()
                .find(|entry| entry.key == b.home_art)
                .map(art_name)
                .unwrap_or_else(|| "Artwork unavailable".into()),
        }
    }
}
fn art_name(a: &crate::art::Info) -> String {
    if a.path.is_some() {
        return a.name.clone();
    }
    match a.key.as_str() {
        "pond" => "The Pond",
        "sky" => "The Sky",
        "brain" => "The Brain",
        "memphis" => "Memphis",
        "space" => "Space",
        _ => &a.name,
    }
    .to_owned()
}
fn sky(b: &Behavior) -> bool {
    b.home_look == HomeLook::Art && b.home_art == "sky"
}
fn uses_place(b: &Behavior) -> bool {
    sky(b) || (b.home_look == HomeLook::Art && b.home_art == "space")
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum View {
    #[default]
    Result,
    Destination,
    Enter,
    AfterPicker,
    BehindPalette,
}
impl Workspace {
    pub(crate) fn expanded(&self, k: Field) -> bool {
        self.menu == Some(k)
    }
    // Resolve a click against the catalogue actually drawn, even when an
    // external editor added or renamed another file before the click.
    pub(super) fn layout_name(&self, i: usize) -> Option<String> {
        if self.cache.at.is_none() && self.cache.layouts.is_empty() {
            return crate::layout_file::saved().get(i).map(|v| v.0.clone());
        }
        self.cache.layouts.get(i).cloned()
    }
    pub(super) fn art_key(&self, i: usize) -> Option<String> {
        if self.cache.art.is_empty() {
            return crate::art::list().get(i).map(|a| a.key.clone());
        }
        self.cache.art.get(i).map(|a| a.key.clone())
    }
    pub(super) fn states(&self, out: &mut Vec<(Hit, bool)>) {
        out.extend(Route::ALL.map(|r| (Hit::Start(Action::Route(r)), self.route == r)));
    }
    pub(super) fn label(&self, a: Action) -> String {
        match a {
            Action::Route(r) => format!("Preview {}", r.name()),
            Action::Menu(k) => {
                let value = self
                    .selections
                    .iter()
                    .find(|(id, _)| *id == k)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or_default();
                format!(
                    "{} {} · {value}",
                    if self.menu == Some(k) {
                        "Close"
                    } else {
                        "Choose"
                    },
                    k.label()
                )
            }
            Action::Jump(k) => format!("Edit {}", k.label()),
            Action::Play => format!("Play {} preview", self.route.name()),
            Action::Stop => "Stop preview".into(),
            Action::TryReturn => "Try Return on an empty Home prompt".into(),
            Action::Back => "Back to the preview".into(),
            Action::Pick => "Choose this window in the preview".into(),
            Action::Dismiss => "Dismiss the preview overlay".into(),
        }
    }
    pub(super) fn changed(&mut self, hit: Hit) {
        let Some(k) = Field::from_hit(hit) else {
            return;
        };
        self.play =
            matches!(hit, Hit::Splash(SplashMode::Draw | SplashMode::Still)).then(clock::now);
        self.menu = None;
        self.view = match k {
            Field::Destination
            | Field::Background
            | Field::Place
            | Field::Weather
            | Field::Artwork
            | Field::Address
            | Field::Layout => View::Destination,
            Field::Lead => View::Enter,
            _ => View::Result,
        };
        if matches!(
            k,
            Field::Destination | Field::Login | Field::Layout | Field::Artwork
        ) {
            self.cache.at = None;
        }
    }
    fn route_to(&mut self, route: Route) {
        self.route = route;
        self.view = View::Result;
        self.play = None;
        self.menu = None;
        self.jump = None;
        self.highlight = None;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    Home,
    Website(String),
    Layout(String),
    Palette,
    Shell,
    Recent,
    Picker,
    Workspace,
    Little,
    Behind,
}
struct Plan {
    route: Route,
    startup: bool,
    shared: bool,
    restore: usize,
    picker: bool,
    reuse: bool,
    page: Page,
    fallback: Option<&'static str>,
}

fn destination(
    b: &Behavior,
    route: Route,
    layout: Option<&str>,
    recent: Option<&str>,
    saved: usize,
    has_home: bool,
) -> Plan {
    let primary = route == Route::Launch;
    let startup = primary || (route == Route::Window && b.new_window == NewWindow::Launch);
    let shared = startup || route == Route::Tab;
    let restore = if primary && b.remember { saved } else { 0 };
    let mut fallback = None;
    let page = if shared {
        match b.then {
            Then::Prompt => Page::Home,
            Then::Palette => Page::Palette,
            Then::Shell => Page::Shell,
            Then::Restore if primary && restore > 0 => Page::Workspace,
            Then::Restore => Page::Home,
            Then::HomePage => match crate::links::home_address(&b.home_url) {
                Some(url) => Page::Website(site_label(&url)),
                None => {
                    fallback = Some("The address is invalid. Home opens instead.");
                    Page::Home
                }
            },
            Then::LastPage => match recent.filter(|url| !url.trim().is_empty()) {
                Some(url) => Page::Website(site_label(url)),
                None => {
                    fallback = Some("No recent webpage is available. Home opens instead.");
                    Page::Home
                }
            },
            // Layouts can run code. Read only the catalogue, never evaluate a
            // layout or open any of its resources to paint the diagram.
            Then::Layout => match layout {
                Some(name) => Page::Layout(name.to_owned()),
                None => {
                    fallback = Some("No matching saved layout. Home opens instead.");
                    Page::Home
                }
            },
        }
    } else if route == Route::Link {
        match b.outside {
            Outside::Little => Page::Little,
            Outside::NewTab if b.opened_by_others == OpenedBy::Behind => Page::Behind,
            Outside::NewTab => Page::Website("Outside link".into()),
        }
    } else if route == Route::Window && b.new_window == NewWindow::Shell {
        Page::Shell
    } else {
        Page::Home
    };
    let reuse = matches!(route, Route::Tab | Route::Home) && page == Page::Home && has_home;
    Plan {
        route,
        startup,
        shared,
        restore,
        picker: startup && b.atlas != AtlasMode::Planet,
        reuse,
        page,
        fallback,
    }
}

fn site_label(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|v| v.host_str().map(str::to_owned))
        .unwrap_or_else(|| "Local page".into())
}

impl App {
    pub(crate) fn dismiss_start_preview(&mut self) -> bool {
        if !self
            .settings_pane()
            .is_some_and(|p| p.section == SEC_STARTUP && p.drill)
        {
            return false;
        }
        let ws = &mut self.start_workspace;
        if ws.menu.take().is_some() || ws.play.take().is_some() {
            self.dirty = true;
            return true;
        }
        if matches!(ws.view, View::Destination | View::Enter) {
            ws.view = View::Result;
        } else {
            // Esc in a preview should never trap someone in Settings.
            if self.start_workspace.view != View::Result {
                return false;
            }
            let plan = self.start_plan();
            if plan.picker && self.behavior.atlas != AtlasMode::Persistent {
                self.start_action(Action::Pick)
            } else if !plan.picker && plan.page == Page::Palette {
                self.start_action(Action::Dismiss)
            } else {
                return false;
            }
        }
        self.dirty = true;
        true
    }
    pub(super) fn start_action(&mut self, a: Action) {
        self.dirty = true;
        let ws = &mut self.start_workspace;
        ws.play = None;
        let previous = ws.menu.take();
        match a {
            Action::Route(r) => {
                ws.route_to(r);
                self.settings_focus = None;
                self.glide_stop(crate::scrolling::Glider::Settings(0));
                if let Some(p) = self.settings_pane_mut() {
                    p.scroll = 0.
                }
            }
            Action::Menu(k) => {
                if previous != Some(k) {
                    ws.menu = Some(k);
                    ws.jump = Some(k);
                }
            }
            Action::Jump(k) => ws.jump = Some(k),
            Action::Play => {
                ws.play = Some(clock::now());
                ws.view = View::Result;
            }
            Action::Stop | Action::Back => ws.view = View::Result,
            Action::TryReturn => ws.view = View::Enter,
            Action::Pick => ws.view = View::AfterPicker,
            Action::Dismiss => ws.view = View::BehindPalette,
        }
    }
    fn start_plan(&self) -> Plan {
        let b = &self.behavior;
        let saved = self.start_workspace.cache.savable;
        let recent = self.recent.iter().find_map(|r| match &r.item {
            crate::start::Saved::Page { url, .. } => Some(url.as_str()),
            _ => None,
        });
        destination(
            b,
            self.start_workspace.route,
            self.start_workspace.cache.selected_layout(b),
            recent,
            saved,
            self.reusable_home().is_some(),
        )
    }
    fn start_search(&mut self, p: &mut SettingsPane) {
        let Some((SEC_STARTUP, tab, row)) = self.settings_target else {
            return;
        };
        self.settings_target = None;
        let rows = self.rows_for_at(SEC_STARTUP, tab);
        let field = rows
            .get(row)
            .and_then(|(title, control)| {
                let hit = match control {
                    Control::Strip(items) | Control::Choice(items) => items.first().map(|i| i.1),
                    Control::Pics(items) => items.first().map(|i| i.3),
                    Control::Buttons(items) => items.first().map(|i| i.2),
                    Control::Actions(items) => items.first().map(|i| i.3),
                    Control::Art(_) => return Some(Field::Background),
                    Control::Slider(Slider::SplashHold, ..) => return Some(Field::Hold),
                    _ => None,
                };
                hit.and_then(Field::from_hit)
                    .or_else(|| (title == "SAVED LAYOUT").then_some(Field::Layout))
            })
            .unwrap_or(Field::Destination);
        let ws = &mut self.start_workspace;
        ws.route_to(field.search_route());
        let reveal = field.reveal(&self.behavior);
        ws.jump = Some(reveal);
        if reveal != field && matches!(reveal, Field::Background | Field::Destination) {
            ws.menu = Some(reveal);
        }
        self.settings_highlight = Some((SEC_STARTUP, tab, row, clock::now()));
        p.scroll = 0.;
    }
}

impl App {
    pub(super) fn start_dim(&self) -> Style {
        Style {
            tracking: 0.,
            color: surface::mix(self.theme.paper, self.theme.ink, 0.72),
            ..self.label()
        }
    }
    pub(super) fn start_bold(&self) -> Style {
        Style {
            tracking: 0.,
            ..self.label_strong()
        }
    }
    pub(super) fn start_title(&self, size: f32) -> Style {
        Style {
            font: self.f.wordmark,
            px: self.px(size),
            tracking: 0.,
            color: self.theme.ink,
        }
    }
    pub(super) fn start_word(&mut self, scene: &mut Scene, r: Rect, style: Style, words: &str, align: f32) {
        if r.w <= 0. || r.h <= 0. {
            return;
        }
        let txt = self.fit_as_is(style, words, r.w);
        let x = r.x + align * (r.w - self.fonts.measure_as_is(style, &txt));
        self.fonts.draw_as_is(
            scene,
            style,
            x.round(),
            (r.y + r.h * 0.5 + style.px * 0.34).round(),
            &txt,
        );
    }
    pub(super) fn start_button(
        &mut self,
        scene: &mut Scene,
        r: Rect,
        words: &str,
        hit: Hit,
        on: bool,
        icon: Option<(&'static str, &'static str)>,
    ) {
        let ink = self.theme.ink;
        let hot = r.contains(self.mouse.0, self.mouse.1)
            && scene
                .clip()
                .is_none_or(|c| c.contains(self.mouse.0, self.mouse.1));
        if on {
            scene.rect(r, ink)
        } else if hot {
            scene.rect(r, fade(ink, 0.12))
        }
        let color = if on { self.on_fill(ink) } else { ink };
        let st = Style {
            color,
            ..if on {
                self.start_bold()
            } else {
                Style {
                    tracking: 0.,
                    ..self.label()
                }
            }
        };
        let mut area = Rect::new(r.x + self.px(3.), r.y, r.w - self.px(6.), r.h);
        if let Some(id) = icon {
            let size = self.px(14.).min(area.w.max(1.));
            let gap = if words.is_empty() { 0. } else { self.px(6.) };
            let w = self.fonts.measure_as_is(st, words) + size + gap;
            if words.is_empty() || w <= area.w {
                let x = area.x + (area.w - w) * 0.5;
                self.fonts
                    .draw_icon(scene, id, size, x, r.y + (r.h - size) * 0.5, color);
                area.x += size + gap;
                area.w -= size + gap;
            }
        }
        self.start_word(scene, area, st, words, 0.5);
        self.settings_hits.push((r, hit));
    }
}
