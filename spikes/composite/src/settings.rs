//! The settings tab (Ctrl+,): a ruled nav on the left, one section at a
//! time on the right. Every control is a click target recorded in
//! `App::settings_hits` — choice chips, sliders, swatches, buttons — so the
//! page is native chrome like everything else. The Luau file is the other
//! way in; the RULES section shows it and reloads it.

#[path = "workspace_settings.rs"]
pub(crate) mod workspace;
use crate::anim::Anim;
use crate::me::sync_panel::Tool as SyncTool;
use crate::app::{Caps, fade, hover_key, Hover};
use crate::app::{App, Pane, SettingsPane};
use crate::anim::{BarColor, BarStyle};
use crate::surface::{
    self, ActivitySource, DitherFade, DitherPattern, Fullscreen, GlassCut, GlassFace, GlassFinish,
    HoverFrom, Material, MercuryFlow, OpacityOn, Reaction, Shell, Side, SWATCHES,
};
use nus_render::text::icons;
use nus_render::Style;
use nus_render::theme::metric as m;
use nus_render::{Color, Rect, Scene};

/// Preview cards keep their renderer when scrolling, hovering, or resizing.
/// The upper bit separates their stable art-key hashes from Home pane IDs.
fn art_preview_view_id(key: &str) -> u64 {
    key.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)) | (1_u64 << 63)
}

fn git_account_action(signed_in: bool, browser_sign_in: bool) -> &'static str {
    match (signed_in, browser_sign_in) {
        (true, _) => "Change account",
        (false, true) => "Sign in",
        (false, false) => "Git account",
    }
}

/// Where links a page opens go (target=_blank, window.open).
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Links {
    Stack,
    Split,
    NewTab,
}

/// The hatch's look: a sheet from the top edge, or a framed card, centred.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum HatchLook {
    #[default]
    Sheet,
    Card,
}

/// Which monitor the hatch lands on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum HatchMonitor {
    #[default]
    Pointer,
    Foreground,
    Primary,
}

/// One hatch per Space (follows the Space you're in), or one for all.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum HatchSpaces {
    Follow,
    #[default]
    One,
}

fn default_hatch_size() -> u8 {
    40
}

/// How the ports board groups its rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum PortsGrouping {
    /// MINE · OTHERS · SYSTEM · CONNECTIONS · DOCKER.
    #[default]
    Origin,
    Port,
    Process,
}

impl PortsGrouping {
    pub fn name(self) -> &'static str {
        match self {
            PortsGrouping::Origin => "by origin",
            PortsGrouping::Port => "by port",
            PortsGrouping::Process => "by process",
        }
    }
    pub fn next(self) -> PortsGrouping {
        match self {
            PortsGrouping::Origin => PortsGrouping::Port,
            PortsGrouping::Port => PortsGrouping::Process,
            PortsGrouping::Process => PortsGrouping::Origin,
        }
    }
}

/// Where OPEN on a port row goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum PortsOpen {
    Tab,
    #[default]
    Split,
    Peek,
}

/// When KILL asks first.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum KillConfirm {
    /// Only for processes nus didn't start.
    #[default]
    System,
    Always,
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Tunnel {
    #[default]
    Cloudflared,
    Ngrok,
}

fn default_ports_poll() -> u8 {
    1
}

/// What a shell's OSC 10/11 (set foreground/background) does to the look.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ShellColours {
    /// The pane changes; a chip offers to apply it to the whole look.
    #[default]
    Chip,
    /// The look follows at once.
    Always,
    /// The pane only, as any terminal.
    PaneOnly,
}

/// The contrast every program's text must reach against its background
/// (WCAG 2); what doesn't is walked toward ink until it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Grade {
    Off,
    /// 3:1 — large text.
    Large,
    /// 4.5:1 — AA for text. VS Code's terminal default; ours.
    #[default]
    Aa,
    /// 7:1 — AAA.
    Aaa,
}

impl Grade {
    pub fn ratio(self) -> f32 {
        match self {
            Grade::Off => 0.0,
            Grade::Large => 3.0,
            Grade::Aa => 4.5,
            Grade::Aaa => 7.0,
        }
    }
}

/// What a program's truecolour and 256-colour text does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Truecolour {
    /// As sent, graded.
    #[default]
    AsSent,
    /// Snapped to the nearest of the theme's sixteen: the program wears the theme.
    Snapped,
}

/// How often TIDY suggests groups on its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum TidyEvery {
    #[default]
    Off,
    Hourly,
    Daily,
}

fn default_sync_every() -> u16 {
    10
}

// Page contents and browser metadata require a fresh gesture per submission,
// including profiles saved before sharing became opt-in.
fn load_ask_ctx<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let mut keys = <Vec<String> as serde::Deserialize>::deserialize(d)?;
    keys.retain(|key| !matches!(key.as_str(), "page" | "tabs"));
    Ok(keys)
}

fn default_ask_ctx() -> Vec<String> {
    vec!["shell".into(), "block".into()]
}

pub fn default_hidden_processes() -> Vec<String> {
    crate::app::SYSTEM_PROCS.iter().map(|s| s.to_string()).collect()
}

/// How loud the prompt line's language server is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum PromptLsp {
    Off,
    /// A dotted underline for a diagnostic, hover for the message;
    /// completions ride the ghost and Tab accepts.
    #[default]
    Quiet,
    /// A small completion list under the caret.
    Menu,
}

/// Where a URL typed at a prompt goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum PromptUrl {
    Split,
    NewTab,
}

/// The sidebar header: what it does is what it's called.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum HeaderStyle {
    /// One ruled row: the window's name and NEW TAB.
    Bar,
    /// A rail of windows along the sidebar's edge; the name above the tabs.
    Rail,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HeaderPrefs {
    pub style: HeaderStyle,
    /// The name set large in Newsreader (masthead) instead of caps.
    pub masthead: bool,
    /// A dateline under the name: where · tabs · ports.
    pub dateline: bool,
    /// NEW TAB in the header row.
    pub header_button: bool,
    /// The ruled line after the last tab is also NEW TAB.
    pub next_row: bool,
    /// The window's name in the bar's cell (else just its square).
    pub show_name: bool,
    /// A split caret on NEW TAB that fans the kinds out.
    pub kinds_caret: bool,
    /// The rail only while the pointer is over the sidebar.
    pub rail_hover: bool,
    /// Press feedback on NEW TAB: a flash through the signal.
    pub flash: bool,
}

impl Default for HeaderPrefs {
    fn default() -> Self {
        HeaderPrefs { style: HeaderStyle::Bar, masthead: false, dateline: false, header_button: true, next_row: true, show_name: true, kinds_caret: true, rail_hover: false, flash: true }
    }
}

/// The terminal's shape override. Native text fields always use a pipe.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum CursorShapePref {
    Shell,
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Blink {
    Never,
    AfterIdle,
    Always,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum CursorColor {
    /// The theme's caret token (the ink unless the theme says).
    #[serde(alias = "Ink")]
    Theme,
    Signal,
    Tab,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum CursorMotion {
    Jump,
    Glide,
    Comet,
    /// Neovide's smear: the body stretches from where it was to where it
    /// goes, the tail catching up a beat behind the head.
    Smear,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(from = "StoredCursorPrefs")]
pub struct CursorPrefs {
    pub shape: CursorShapePref,
    pub blink: Blink,
    /// One complete visible/hidden blink cycle, in milliseconds.
    pub period: u32,
    pub color: CursorColor,
    pub motion: CursorMotion,
    /// Beam / underline weight, logical px.
    pub weight: f32,
    pub hollow_unfocused: bool,
    pub hide_while_typing: bool,
    /// Neovide's trail_size: how far the smear's tail lags its head, 0..1.
    #[serde(default = "default_smear")]
    pub smear: f32,
    /// The shared caret's close halo, from none (0) to full (1).
    #[serde(default = "default_caret_glow")]
    pub glow: f32,
    /// Highlight gain above paper white on an HDR-capable surface.
    #[serde(default = "default_caret_hdr_gain")]
    pub hdr_gain: f32,
    /// Version 1 stores a full cycle; older profiles stored one blink phase.
    pub cadence_version: u8,
}

#[derive(serde::Deserialize)]
struct StoredCursorPrefs {
    shape: CursorShapePref,
    blink: Blink,
    period: u32,
    color: CursorColor,
    motion: CursorMotion,
    weight: f32,
    hollow_unfocused: bool,
    hide_while_typing: bool,
    #[serde(default = "default_smear")]
    smear: f32,
    #[serde(default = "default_caret_glow")]
    glow: f32,
    #[serde(default = "default_caret_hdr_gain")]
    hdr_gain: f32,
    #[serde(default)]
    cadence_version: u8,
}

impl From<StoredCursorPrefs> for CursorPrefs {
    fn from(p: StoredCursorPrefs) -> Self {
        Self {
            shape: p.shape, blink: p.blink,
            period: if p.cadence_version == 0 { p.period.max(100).saturating_mul(2) } else { p.period },
            color: p.color, motion: p.motion, weight: p.weight,
            hollow_unfocused: p.hollow_unfocused, hide_while_typing: p.hide_while_typing,
            smear: p.smear, glow: p.glow, hdr_gain: p.hdr_gain, cadence_version: 1,
        }
    }
}

fn default_smear() -> f32 {
    1.0
}

fn default_caret_glow() -> f32 { 0.55 }
fn default_caret_hdr_gain() -> f32 { 1.5 }

impl Default for CursorPrefs {
    fn default() -> Self {
        CursorPrefs { shape: CursorShapePref::Shell, blink: Blink::AfterIdle, period: 1200, color: CursorColor::Theme, motion: CursorMotion::Jump, weight: 2.0, hollow_unfocused: true, hide_while_typing: true, smear: 1.0, glow: default_caret_glow(), hdr_gain: default_caret_hdr_gain(), cadence_version: 1 }
    }
}

/// How the window comes up.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum WindowStart {
    Last,
    Maximized,
    Fullscreen,
    Centered,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum SplashMode {
    Draw,
    Still,
    None,
}

/// Which comes first: a terminal that also browses, or a browser that
/// also has shells. It sets what NEW TAB opens with nothing typed, what
/// leads the palette, and (once, when picked) LINKS FROM OTHER APPS.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Lead {
    #[default]
    Terminal,
    Browser,
}

/// What happens once the splash has gone.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Then {
    Restore,
    Shell,
    LastPage,
    /// The layout named in `then_layout` (a name under profile/layouts).
    Layout,
    /// The prompt: a terminal with no PTY behind it (home.rs).
    Prompt,
    /// One page, `home_url`, as the whole window.
    HomePage,
    /// The command palette, without creating a tab.
    Palette,
}

/// What a new window comes up as. A window is a surface of its own — its
/// tabs, its name, and the folder it works in — never a copy of the one
/// that asked. The prompt offers folders in its rows; a shell is born in
/// the asking window's folder; launch does what the first window does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum NewWindow {
    #[default]
    Prompt,
    Shell,
    Launch,
}

/// A tab opened by something other than your own hand (`nus open`, an
/// assistant, a rule, a link from outside): behind with a toast, or in front.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum OpenedBy {
    #[default]
    Behind,
    Front,
}

/// Where a tab you open goes: under the one you're on (with its stack),
/// or at the end of the list.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum NewTabPlace {
    #[default]
    Next,
    End,
}

/// What the prompt looks like: the line alone, or the line under the
/// plate — the icon at a plate's size, your last places as stops on its
/// band (plate.rs). The same typing, rows and enter either way.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum HomeLook {
    #[default]
    Line,
    Plate,
    /// One of the arts (art.rs): `home_art` names it.
    Art,
}

/// What a sideways swipe on a page draws while it goes (swipe.rs): the
/// arrow alone, the arrow with the words for what it will do, a band down
/// the page's edge, or nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum SwipeLook {
    #[default]
    Arrow,
    Card,
    Edge,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum AtlasMode {
    Planet,
    AtLaunch,
    Persistent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Outside {
    Little,
    NewTab,
}

/// Tab and terminal behaviour the settings page edits.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Behavior {
    #[serde(default)] pub app_icon: crate::app_icon::Choice,
    /// Remember the Standard n while wearing Mercury.
    #[serde(default)] pub standard_icon: crate::app_icon::Choice,
    #[serde(default = "default_true")]
    pub update_checks: bool,
    /// Where a link clicked on a page opens. Its own tab by default; the key
    /// was `links` while a stack was the default, which profiles saved
    /// without anyone choosing it, so the old key is left behind.
    #[serde(rename = "link_opens")]
    pub links: Links,
    pub prompt_url: PromptUrl,
    /// Closing a tab with a foreground process asks first.
    pub close_asks: bool,
    pub default_profile: usize,
    /// The default shell by name: positions move as shells come and go (shells.rs).
    pub default_shell_name: String,
    /// Shells kept out of NEW TAB and the lists; quiet ones asked for back.
    pub shells_hidden: Vec<String>,
    pub shells_shown: Vec<String>,
    /// When each shell or machine was last opened (seconds): recent machines first.
    pub shells_used: std::collections::BTreeMap<String, u64>,
    pub follow_os_theme: bool,
    /// The Start modal at launch.
    pub start_on_launch: bool,
    /// Keep the legacy launch chime preference readable by older versions.
    pub startup_sound: bool,
    #[serde(default = "default_window_start")]
    pub window_start: WindowStart,
    #[serde(default = "default_splash")]
    pub splash: SplashMode,
    /// Seconds the splash holds at least.
    #[serde(default = "default_splash_hold")]
    pub splash_hold: f32,
    #[serde(default = "default_then")]
    pub then: Then,
    #[serde(default = "default_atlas")]
    pub atlas: AtlasMode,
    #[serde(default = "default_outside")]
    pub outside: Outside,
    /// Terminal first or browser first.
    #[serde(default)]
    pub lead: Lead,
    /// Shells get prompt marks, cwd and exit codes injected at spawn.
    #[serde(default = "default_true")]
    pub shell_integration: bool,
    /// Colour the command line's tokens as you type.
    #[serde(default = "default_true")]
    pub highlight: bool,
    /// The editor formats through the language server on Ctrl+S.
    #[serde(default = "default_true")]
    pub format_on_save: bool,
    /// The prompt line's language server: quiet, a menu, or off.
    #[serde(default)]
    pub prompt_lsp: PromptLsp,
    // Sync: the carriers, what travels, how often.
    #[serde(default)]
    pub sync_folder: String,
    #[serde(default)]
    pub sync_git: String,
    #[serde(default)]
    pub sync_session: bool,
    /// Sensitive cross-device content. Existing profiles retain their previous policy.
    #[serde(default = "default_true")]
    pub sync_personal: bool,
    #[serde(default)]
    pub sync_snapshots: bool,
    /// Minutes between reconciliation checks. Zero is strictly manual.

    #[serde(default = "default_sync_every")]
    pub sync_every_min: u16,
    #[serde(default = "default_true")]
    pub sync_at_quit: bool,
    /// OSC 10/11 from a shell: a chip offers the look, or it applies, or the pane only.
    #[serde(default)]
    pub shell_colours: ShellColours,
    /// SHELL COLORS: how a new shell stack gets its color (shell_colors.rs).
    #[serde(default)]
    pub shell_tint: crate::shell_colors::ShellTint,
    /// Program colours: the contrast they must reach, and whether their
    /// truecolour wears the theme.
    #[serde(default)]
    pub grade: Grade,
    #[serde(default)]
    pub truecolour: Truecolour,
    /// Tidy: how often to suggest groups; dedupe bands on/off.
    #[serde(default)]
    pub tidy_every: TidyEvery,
    #[serde(default = "default_true")]
    pub dedupe: bool,
    /// ssh profiles bring the shell integration to the remote.
    #[serde(default = "default_true")]
    pub ssh_integration: bool,
    /// Letter the edge of a shell that runs somewhere else (selvedge.rs).
    pub selvedge: bool,
    /// git in every shell uses the forge sign-in (nus as its credential helper).
    pub forge_git: bool,
    /// Places whose names match one of these (`*` any run) are guarded.
    pub guarded_places: Vec<String>,
    /// THEN · LAYOUT: which saved layout opens at launch.
    #[serde(default)]
    pub then_layout: String,
    /// The assistant's default context, as chip keys (shell, block, page, tabs, editor, memory).
    #[serde(default = "default_ask_ctx", deserialize_with = "load_ask_ctx")]
    pub ask_ctx: Vec<String>,
    /// OSC 9;4 progress: in the sidebar row and strip crumb, on the taskbar button.
    #[serde(default = "default_true")]
    pub progress_sidebar: bool,
    /// SIDEBAR · ASSISTANTS IN TAB ROWS: the Ledger's lines (ledger.rs).
    #[serde(default = "default_true")]
    pub ledger: bool,
    /// SIDEBAR · TAB ROWS: where each tab is, under its title, and what it
    /// is doing, in a cell at the row's end (tab_state.rs).
    #[serde(default = "default_true")]
    pub tab_state: bool,
    #[serde(default = "default_true")]
    pub progress_taskbar: bool,
    /// Blocks: lamps in the gutter, and output longer than this folds itself (0 = never).
    #[serde(default = "default_true")]
    pub blocks: bool,
    /// A note's formatting rail is folded to its tab (notes_format.rs).
    pub notes_rail_folded: bool,
    /// A note's lines are numbered in its margin.
    #[serde(default = "default_true")]
    pub notes_numbers: bool,
    #[serde(default)]
    pub fold_over: u32,
    /// The journal: one line per finished block, per folder, kept this many days.
    #[serde(default = "default_true")]
    pub journal: bool,
    #[serde(default = "default_journal_keep")]
    pub journal_keep: u32,
    /// Cut off: what a restart-killed command's chip does. Chip · run again · nothing.
    #[serde(default)]
    pub cutoff: CutOff,
    /// Ports that remember: departed dev servers with a known command come back
    /// on the board with a start-again action.
    #[serde(default = "default_true")]
    pub ports_remember: bool,
    /// Held: shells run in a holder process that outlives the app. At quit
    /// an idle prompt is let go; a running command is kept.
    #[serde(default)]
    pub keep_alive: KeepAlive,
    /// The page THEN · HOME PAGE opens.
    #[serde(default = "default_home_url")]
    pub home_url: String,
    /// HOME: the prompt as the line alone, or under the plate.
    #[serde(default)]
    pub home_look: HomeLook,
    /// BACK & FORWARD · SWIPE OVERLAY and how far a swipe goes (swipe.rs).
    #[serde(default)]
    pub swipe_look: SwipeLook,
    #[serde(default = "default_swipe_reach")]
    pub swipe_reach: u16,
    /// TABS · OPENED BY OTHERS.
    #[serde(default)]
    pub opened_by_others: OpenedBy,
    /// WHERE NEW PAGES OPEN · A NEW TAB GOES.
    #[serde(default)]
    pub new_tab_place: NewTabPlace,
    /// STARTUP · A NEW WINDOW.
    #[serde(default)]
    pub new_window: NewWindow,
    /// ASSISTANTS · the backend the ask panel uses ("" = the best on the machine).
    #[serde(default)]
    pub ask_backend: String,
    #[serde(default)]
    pub prompt: crate::prompt::Config,
    #[serde(default)]
    pub assistants: crate::assistants::Config,
    #[serde(default)]
    pub typography: crate::fonts::Typography,
    /// SYNC · THE PHONE: this window served as a page on the LAN.
    #[serde(default)]
    pub phone: bool,
    /// HOME · ART: which art plays behind the line (a built-in's name or a file's stem).
    #[serde(default = "default_home_art")]
    pub home_art: String,
    /// Where this machine is, for the sky: [lat, lon]; none = not configured; never inferred.
    #[serde(default)]
    pub place: Option<[f32; 2]>,
    /// Explicit consent to send the chosen Place to MET Norway for Sky weather.
    #[serde(default)]
    pub sky_weather: bool,
    /// None shows all authored themes. An explicit list keeps the user’s order.
    #[serde(default)]
    pub footer_themes: Option<Vec<String>>,
    #[serde(default)] pub download_rename: crate::downloads::Rename,
    #[serde(default)] pub ui_font: crate::fonts::Family,
    #[serde(default)] pub ui_weight: crate::fonts::Weight,
    #[serde(default)] pub term_font: crate::fonts::Family,
    #[serde(default)] pub term_weight: crate::fonts::Weight,
    /// Remember tabs and windows between launches (session.json); off, nothing is written.
    #[serde(default = "default_true")]
    pub remember: bool,
    /// A plain click on a URL in the shell: ask first, open, or leave it to hints mode.
    #[serde(default)]
    pub link_click: LinkClick,
    /// The loop: Alt+Shift+click on a localhost page opens the editor at the element's source.
    #[serde(default = "default_true")]
    pub click_to_source: bool,
    /// PICTURE IN PICTURE · THE BAND: the signal stripe along the top of
    /// the floating window — what says it is ours and where you take
    /// hold of it. On.
    #[serde(default = "default_true")]
    pub pip_band: bool,
    #[serde(default)]
    pub pip_policy: crate::pip_policy::Policy,
    #[serde(default)]
    pub viewers: crate::file_viewer::Preferences,
    /// PICTURE IN PICTURE · PROGRESS RULE: a hairline of played time
    /// along the foot, there whether or not the controls are. Off: the
    /// controls carry the scrubber, and a resting window stays a picture.
    #[serde(default)]
    pub pip_progress: bool,
    #[serde(default = "default_pip_skip")]
    pub pip_skip_seconds: u16,
    /// Replay: casts and checkpoints under profile/replay, kept this long.
    #[serde(default)]
    pub replay: ReplayKeep,
    /// Hands: what an assistant may do on the page beside its shell.
    #[serde(default)]
    pub hands: HandsMode,
    /// Hosts where hands need no asking (ALLOW ON THIS HOST).
    #[serde(default)]
    pub hands_hosts: Vec<String>,
    /// Even on an allowed host, a submit (Enter, a submit button, a navigation) asks.
    #[serde(default = "default_true")]
    pub hands_confirm_submit: bool,
    // The ports board.
    #[serde(default)]
    pub ports_grouping: PortsGrouping,
    #[serde(default)]
    pub ports_open: PortsOpen,
    /// Seconds between polls while the board is open (10 s when closed).
    #[serde(default = "default_ports_poll")]
    pub ports_poll: u8,
    #[serde(default = "default_true")]
    pub ports_toast: bool,
    /// BROWSER · GITHUB NOTIFICATIONS: asked with the forge sign-in (notices.rs).
    #[serde(default)]
    pub github_notices: bool,
    #[serde(default)]
    pub ports_show_system: bool,
    #[serde(default)]
    pub ports_show_udp: bool,
    #[serde(default = "default_true")]
    pub ports_show_connections: bool,
    #[serde(default = "default_true")]
    pub ports_show_docker: bool,
    #[serde(default)]
    pub ports_kill_confirm: KillConfirm,
    #[serde(default = "default_true")]
    pub ports_probe: bool,
    #[serde(default)]
    pub ports_tunnel: Tunnel,
    /// Process names the board hides (the system set to start).
    #[serde(default = "default_hidden_processes")]
    pub ports_hidden: Vec<String>,
    // The hatch.
    #[serde(default)]
    pub hatch_look: HatchLook,
    #[serde(default)]
    pub hatch_hotkey: crate::hotkey::Chord,
    /// The sheet's height as a percentage of the monitor.
    #[serde(default = "default_hatch_size")]
    pub hatch_size: u8,
    #[serde(default)]
    pub hatch_monitor: HatchMonitor,
    #[serde(default = "default_true")]
    pub hatch_autohide: bool,
    #[serde(default)]
    pub hatch_spaces: HatchSpaces,
    #[serde(default = "default_true")]
    pub hatch_status: bool,
    #[serde(default = "default_true")]
    pub hatch_background: bool,
    #[serde(default)]
    pub hatch_dim: bool,
    #[serde(default)]
    pub hatch_notify: bool,
    #[serde(default)]
    pub menu_drawer: crate::menu_drawer::Config,
    /// The quiet extras (skyview.rs): which are on, and whether the chord has been found.
    #[serde(default)]
    pub eggs: crate::skyview::Eggs,
    /// Ghost the history entry that continues what's typed; Right/End accepts.
    #[serde(default = "default_true")]
    pub predict: bool,
    /// Refuse requests to known ad and tracker hosts.
    #[serde(default = "default_true")]
    pub block_content: bool,
    /// Blank an idle page after this many minutes (0 = never).
    #[serde(default = "default_sleep")]
    pub sleep_after_min: u32,
    /// Archive an idle page tab into recently closed after this many hours (0 = never).
    #[serde(default = "default_archive")]
    pub archive_after_h: u32,
    /// The page's status at the end of its tools row: a lamp, the word, or nothing.
    #[serde(default)]
    pub status: Status,
    /// A selection in the shell copies itself as it ends.
    #[serde(default)]
    pub copy_on_select: bool,
    /// The middle button pastes into the shell.
    #[serde(default)]
    pub middle_paste: bool,
    /// What programs in the shell may do with the clipboard through OSC 52.
    #[serde(default)]
    pub osc52: Osc52,
    /// The cluster at a split pane's corner: on hover, always, never.
    #[serde(default)]
    pub pane_controls: crate::panes::Controls,
    /// The rule between a split's panes drags to resize.
    #[serde(default = "default_true")]
    pub pane_divider: bool,
    /// How the shell's view moves: neoscroll's curves, or at once.
    #[serde(default)]
    pub scroll_easing: crate::scrolling::Easing,
    /// Lines per wheel tick in the shell.
    #[serde(default = "default_wheel_lines")]
    pub wheel_lines: u32,
    /// Chromium's smooth scrolling in pages (takes a restart).
    #[serde(default = "default_true")]
    pub page_smooth_scroll: bool,
    /// Logical px one wheel notch moves a page or one of nus's own lists.
    #[serde(default = "default_wheel_px")]
    pub wheel_px: u16,
    /// Pages' scrollbars: Chromium's overlay ones, the classic ones, or none (hidden applies live; the others when Chromium starts).
    #[serde(default)]
    pub scrollbars: Scrollbars,
    /// Where downloads go; empty is ~/Downloads.
    #[serde(default)]
    pub download_dir: String,
    /// Ask where to save each download, with the system's dialog.
    #[serde(default)]
    pub download_ask: bool,
    /// What happens when a download finishes.
    #[serde(default)]
    pub download_done: DownloadDone,
    /// Pages' zoom when a site has none of its own, in percent.
    #[serde(default = "default_zoom")]
    pub page_zoom: u16,
    /// Send Global Privacy Control and DNT with every request.
    #[serde(default)]
    pub privacy_signal: bool,
    /// Lines of scrollback a new shell keeps.
    #[serde(default = "default_scrollback")]
    pub scrollback: u32,
}

fn default_wheel_lines() -> u32 {
    3
}
fn default_wheel_px() -> u16 {
    100
}
fn default_zoom() -> u16 {
    100
}
fn default_scrollback() -> u32 {
    10_000
}

/// Pages' scrollbars, as Chromium draws them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scrollbars {
    /// Thin, over the content, gone when still (the system's on macOS).
    #[default]
    Overlay,
    /// The classic track beside the content.
    Classic,
    /// None drawn; the wheel and the keys still scroll.
    Hidden,
}

impl Scrollbars {
    pub const ALL: [Scrollbars; 3] = [Scrollbars::Overlay, Scrollbars::Classic, Scrollbars::Hidden];
    pub fn name(self) -> &'static str {
        match self {
            Scrollbars::Overlay => "overlay",
            Scrollbars::Classic => "classic",
            Scrollbars::Hidden => "hidden",
        }
    }
}

/// What a finished download does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DownloadDone {
    /// A notice in the footer.
    #[default]
    Notice,
    /// The file, shown in its folder.
    Reveal,
    /// The file, opened with its program.
    Open,
    /// Nothing said.
    Quiet,
}

impl DownloadDone {
    pub const ALL: [DownloadDone; 4] = [DownloadDone::Notice, DownloadDone::Reveal, DownloadDone::Open, DownloadDone::Quiet];
    pub fn name(self) -> &'static str {
        match self {
            DownloadDone::Notice => "notice",
            DownloadDone::Reveal => "reveal",
            DownloadDone::Open => "open",
            DownloadDone::Quiet => "quiet",
        }
    }
}

/// OSC 52: tmux, neovim and friends setting (and reading) the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Osc52 {
    Off,
    /// Programs may set the clipboard; reading it back is refused.
    #[default]
    Write,
    /// Programs may set it and read it.
    ReadWrite,
}

/// How a page says it's live, loading, local or asleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Status {
    /// A small lamp: signal while loading, ink when live, Plot corners when local, hollow asleep.
    #[default]
    Lamp,
    /// The lamp and the word.
    Both,
    /// The word alone (LIVE · LOCAL · ASLEEP).
    Word,
    None,
}

fn default_sleep() -> u32 {
    30
}
fn default_archive() -> u32 {
    12
}

fn default_home_url() -> String {
    "https://cbassuarez.com/nus.dev".into()
}

/// What a click on a link in the shell does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LinkClick {
    #[default]
    Ask,
    Open,
    HintsOnly,
}

/// How long replay sessions are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ReplayKeep {
    #[default]
    Days7,
    Day1,
    Off,
}

impl ReplayKeep {
    pub fn days(self) -> Option<u32> {
        match self {
            ReplayKeep::Days7 => Some(7),
            ReplayKeep::Day1 => Some(1),
            ReplayKeep::Off => None,
        }
    }
}

/// What an assistant's hands may do on a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HandsMode {
    #[default]
    Ask,
    Always,
    Never,
}

/// Whether shells are held (see `nus_pty::hold`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum KeepAlive {
    #[default]
    On,
    Off,
}

fn default_journal_keep() -> u32 {
    30
}

/// What a command the restart killed gets on the next launch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CutOff {
    #[default]
    Chip,
    RunAgain,
    Off,
}

fn default_true() -> bool {
    true
}

fn default_window_start() -> WindowStart {
    WindowStart::Last
}
fn default_splash() -> SplashMode {
    SplashMode::Draw
}
fn default_splash_hold() -> f32 {
    1.0
}
fn default_home_art() -> String {
    "pond".into()
}
fn default_then() -> Then {
    Then::Prompt
}
fn default_atlas() -> AtlasMode {
    AtlasMode::Planet
}
fn default_outside() -> Outside {
    Outside::Little
}

impl Default for Behavior {
    fn default() -> Self {
        Behavior {
            app_icon: Default::default(),
            standard_icon: Default::default(),
            update_checks: true,
            links: Links::NewTab,
            prompt_url: PromptUrl::Split,
            close_asks: true,
            default_profile: 0,
            default_shell_name: String::new(),
            shells_hidden: Vec::new(),
            shells_shown: Vec::new(),
            shells_used: std::collections::BTreeMap::new(),
            follow_os_theme: true,
            start_on_launch: false,
            startup_sound: false,
            window_start: WindowStart::Last,
            splash: SplashMode::Draw,
            splash_hold: 1.0,
            then: Then::Prompt,
            atlas: AtlasMode::Planet,
            outside: Outside::Little,
            lead: Lead::Terminal,
            shell_integration: true,
            highlight: true,
            format_on_save: true,
            prompt_lsp: PromptLsp::Quiet,
            blocks: true,
            notes_rail_folded: false,
            notes_numbers: true,
            fold_over: 0,
            journal: true,
            journal_keep: 30,
            cutoff: CutOff::Chip,
            ports_remember: true,
            keep_alive: KeepAlive::On,
            hands: HandsMode::Ask,
            replay: ReplayKeep::Days7,
            click_to_source: true,
            pip_band: true,
            pip_policy: Default::default(),
            viewers: Default::default(),
            pip_progress: false,
            pip_skip_seconds: default_pip_skip(),
            link_click: LinkClick::Ask,
            home_url: default_home_url(),
            home_look: HomeLook::Line,
            swipe_look: SwipeLook::Arrow,
            swipe_reach: default_swipe_reach(),
            opened_by_others: OpenedBy::Behind,
            new_tab_place: NewTabPlace::Next,
            new_window: NewWindow::Prompt,
            ask_backend: String::new(),
            prompt: Default::default(),
            assistants: Default::default(),
            typography: Default::default(),
            phone: false,
            home_art: default_home_art(),
            place: None,
            sky_weather: false,
            footer_themes: None,
            download_rename: Default::default(),
            ui_font: Default::default(), ui_weight: Default::default(), term_font: Default::default(), term_weight: Default::default(),
            remember: true,
            hands_hosts: Vec::new(),
            hands_confirm_submit: true,
            progress_sidebar: true,
            ledger: true,
            tab_state: true,
            progress_taskbar: true,
            ask_ctx: default_ask_ctx(),
            then_layout: String::new(),
            ssh_integration: true,
            selvedge: true,
            forge_git: false,
            guarded_places: vec!["*prod*".into()],
            shell_colours: ShellColours::Chip,
            shell_tint: crate::shell_colors::ShellTint::Random,
            grade: Grade::Aa,
            truecolour: Truecolour::AsSent,
            sync_folder: String::new(),
            sync_git: String::new(),
            sync_session: false,
            sync_personal: false,
            sync_snapshots: false,
            sync_every_min: 10,
            sync_at_quit: true,
            tidy_every: TidyEvery::Off,
            dedupe: true,
            ports_grouping: PortsGrouping::Origin,
            ports_open: PortsOpen::Split,
            ports_poll: 1,
            ports_toast: true,
            github_notices: false,
            ports_show_system: false,
            ports_show_udp: false,
            ports_show_connections: true,
            ports_show_docker: true,
            ports_kill_confirm: KillConfirm::System,
            ports_probe: true,
            ports_tunnel: Tunnel::Cloudflared,
            ports_hidden: default_hidden_processes(),
            hatch_look: HatchLook::Sheet,
            hatch_hotkey: crate::hotkey::Chord::platform_default(),
            hatch_size: 40,
            hatch_monitor: HatchMonitor::Pointer,
            hatch_autohide: true,
            hatch_spaces: HatchSpaces::One,
            hatch_status: true,
            hatch_background: true,
            hatch_dim: false,
            hatch_notify: false,
            menu_drawer: crate::menu_drawer::Config::default(),
            eggs: crate::skyview::Eggs::default(),
            predict: true,
            block_content: true,
            sleep_after_min: 30,
            archive_after_h: 12,
            status: Status::Lamp,
            copy_on_select: false,
            middle_paste: false,
            osc52: Osc52::Write,
            pane_controls: crate::panes::Controls::Near,
            pane_divider: true,
            scroll_easing: crate::scrolling::Easing::Cubic,
            wheel_lines: 3,
            page_smooth_scroll: true,
            wheel_px: default_wheel_px(),
            scrollbars: Scrollbars::Overlay,
            download_dir: String::new(),
            download_ask: false,
            download_done: DownloadDone::Notice,
            page_zoom: default_zoom(),
            privacy_signal: false,
            scrollback: default_scrollback(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slider {
    Font(type_studio::Metric),
    PipSkip,
    Tint,
    Opacity,
    ShellWidth,
    DitherSize,
    DitherDensity,
    DitherSpread,
    GlassFluting,
    GlassSpacing,
    GlassGrooves,
    GoldTrim,
    ClaspLength,
    MercuryRipple,
    MercurySpeed,
    FrameLight,
    Radius,
    Grace,
    SidebarWidth,
    FooterSize,
    Motion,
    BarThickness,
    BarChase,
    Angle,
    Drift,
    Breath,
    Volume,
    SplashHold,
    Saturation,
    BlinkPeriod,
    CurWeight,
    CurGlow,
    CurHdrGain,
    Smear,
    Hue,
    Sat,
    Light,
}

/// The prompt line's language servers: bundle id, the shells it reads.
pub(crate) const LSP_TOOLS: [(&str, &str); 2] = [("bash-language-server", "BASH & ZSH"), ("powershell-editor-services", "POWERSHELL")];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Font(type_studio::FontAction),
    Start(start::Action),
    Terminal(terminal::Action),
    AppIcon(crate::app_icon::Choice),
    IconMenu,
    IconFace(crate::app_icon::Choice),
    IconKit,
    Mercury,
    CopySupportDetails,
    RecoverPrevious,
    UpdateCheck,
    UpdateInstall,
    UpdateConfirm,
    UpdateCancel,
    UpdateChecks(bool),
    UpdateDetails(u8),
    /// UPDATES · PROFILE: this copy keeps its own (`true`) or shares (install.rs).
    ProfileSeparate(bool),
    /// UPDATES · PROFILE: show the channel's profiles in the file manager.
    ProfileFolder,
    Report(crate::support::Kind),
    Workspace(workspace::Hit),
    /// EXPERIMENTS: one quiet extra, on or off (skyview.rs).
    Egg(crate::skyview::Egg, bool),
    Section(usize),
    Theme(Option<bool>),
    Appearance,
    ThemeSlot(bool),
    UseTheme,
    CancelTheme,
    UndoTheme,
    ThemeShortcut(usize),
    MoreShortcuts,
    ThemeVariant(bool),
    SystemTheme(bool, usize),
    Signal(Color),
    Base(Option<Color>),
    Shell(Shell),
    Material(Material),
    FramePixels(bool),
    FrameInspect(f32, f32),
    DitherPattern(DitherPattern),
    DitherFade(DitherFade),
    GlassFinish(GlassFinish),
    GlassCut(GlassCut),
    GlassFace(GlassFace),
    MercuryFlow(MercuryFlow),
    Reaction(Reaction),
    ReactTo(ActivitySource, bool),
    /// A slider bar: kind, bar x, bar width.
    Slider(Slider, f32, f32),
    Side(Side),
    HoverFrom(HoverFrom),
    Fullscreen(Fullscreen),
    Pin(bool),
    Links(Links),
    PromptUrl(PromptUrl),
    CloseAsks(bool),
    DefaultProfile(usize),
    ReloadRules,
    OpenRules,
    ResetRules,
    Reduce(Option<bool>),
    BarStyle(BarStyle),
    BarColor(BarColor),
    /// Tile grid → section, and back.
    Tile(usize),
    Back,
    MakeDefault,
    Unregister,
    Widevine,
    /// BROWSER · PASSWORDS: delete every saved sign-in.
    ForgetPasswords,
    OpenPasswords,
    /// BROWSER · AUTOFILL: delete every kept card and address.
    ForgetWallet,
    /// TERMINAL · SHELLS (shells.rs): open one, hide or show it, take one
    /// of your own out, get a missing one, add yours, edit shells.json,
    /// look for newly installed ones.
    ShellOpen(usize),
    ShellHide(usize),
    ShellRemove(usize),
    ShellGet(usize),
    ShellAdd,
    ShellEdit,
    ShellRescan,
    /// PROMPT LSP: GET or REMOVE a prompt language server (index into LSP_TOOLS).
    LspTool(usize),
    StartOnLaunch(bool),
    ReloadAvatar,
    /// Browse for a picture for the face, on any platform.
    PickAvatar,
    OpenProfileDir,
    Preset(usize),
    /// Apply the Blueprint palette and terminal appearance through existing settings.
    ApplyBlueprint,
    SavePreset,
    OpenPresets,
    StopSel(usize),
    StopAdd,
    StopRemove,
    StopColor(Color),
    OpacityOn(OpacityOn),
    TokPaper(Color),
    TokInk(Color),
    TokPage(Color),
    TokCaret(Option<Color>),
    TokSelection(Option<Color>),
    TokReset,
    AnsiSel(usize),
    AnsiSet(Color),
    Family(crate::theme_edit::Family),
    Import(usize),
    OpenThemes,
    Starter(usize),
    LookTab(usize),
    TokSel(TokSel),
    /// Set the selected token to this colour.
    TokSet(Color),
    ShellInt(bool),
    Welcome,
    PinDisplay(crate::pins::Display),
    Block(bool),
    StatusStyle(Status),
    SleepAfter(u32),
    ArchiveAfter(u32),
    Highlight(bool),
    CopyOnSelect(bool),
    PaneControls(crate::panes::Controls),
    ScrollEasing(crate::scrolling::Easing),
    WheelLines(u32),
    PageSmooth(bool),
    PaneDivider(bool),
    MiddlePaste(bool),
    Osc52(Osc52),
    Predict(bool),
    PromptLsp(PromptLsp),
    FormatOnSave(bool),
    Blocks(bool),
    Journal(bool),
    JournalKeep(u32),
    CutOffMode(CutOff),
    PortsRemember(bool),
    KeepAlive(KeepAlive),
    Hands(HandsMode),
    Replay(ReplayKeep),
    ClickToSource(bool),
    PipBand(bool),
    PipPolicy(crate::pip_policy::Event, bool),
    Viewer(crate::file_viewer::Setting),
    /// FILE VIEWERS · OPENED FROM YOUR COMPUTER: ask for a kind to open in
    /// nus; look again at what opens each.
    DefaultDoc(crate::default_browser::files::Doc),
    DefaultDocCheck,
    PipProgress(bool),
    LinkClick(LinkClick),
    Remember(bool),
    SetLaunchTabs,
    ClearLaunchTabs,
    HandsSubmit(bool),
    HandsForget,
    FoldOver(u32),
    ProgressSidebar(bool),
    Ledger(bool),
    TabState(bool),
    ProgressTaskbar(bool),
    AskCtx(crate::askctx::Ctx),
    ForgetMemory,
    SshIntegration(bool),
    Selvedge(bool),
    ForgeGit(bool),
    TidyEvery(TidyEvery),
    Dedupe(bool),
    ShellColours(ShellColours),
    ShellTint(crate::shell_colors::ShellTint),
    Lead(Lead),
    Grade(Grade),
    Truecolour(Truecolour),
    /// The profile card at one of its steps (name, face, device).
    MeEdit(u8),
    MeCard,
    MeFolder,
    MeForget,
    SyncTool(SyncTool),
    SyncPersonal(bool),
    SyncSnapshots(bool),
    SyncSession(bool),
    SyncNotes(bool),
    SyncEvery(u16),
    SyncAtQuit(bool),
    SyncForget,
    SyncNow,
    SyncKey,
    SyncEdit(u8),
    /// The card's walk, at how the profile lives / the forge.
    MeWalk(u8),
    ForgeForget,
    PortsGrouping(PortsGrouping),
    PortsOpen(PortsOpen),
    PortsPoll(u8),
    PortsToast(bool),
    GithubNotices(bool),
    PortsShow(u8, bool),
    PortsKill(KillConfirm),
    PortsProbe(bool),
    PortsTunnel(Tunnel),
    PortsHidden,
    HatchLook(HatchLook),
    HatchHotkey(crate::hotkey::Chord),
    /// Record a hotkey of your own: the next chord pressed.
    HatchRecord,
    HatchSize(u8),
    HatchMonitor(HatchMonitor),
    HatchAutohide(bool),
    HatchSpaces(HatchSpaces),
    HatchStatus(bool),
    HatchBackground(bool),
    HatchDim(bool),
    HatchNotify(bool),
    MenuEnabled(bool),
    MenuSignal(crate::menu_drawer::SignalStyle),
    MenuDensity(crate::menu_drawer::Module,crate::menu_drawer::Density),
    MenuMove(crate::menu_drawer::Module,bool),
    MenuNames(bool),
    MenuRecent(bool),
    MenuPreview,
    HdrStyle(HeaderStyle),
    HdrMasthead(bool),
    HdrDateline(bool),
    HdrButton(bool),
    HdrNextRow(bool),
    HdrName(bool),
    HdrCaret(bool),
    HdrRailHover(bool),
    HdrFlash(bool),
    Compact(bool),
    SmallTabs(crate::sidebar::SmallTabs),
    DownloadRename(crate::downloads::Rename),
    /// 0 choose a folder · 1 back to the default · 2 open it.
    DownloadDir(u8),
    DownloadAsk(bool),
    DownloadDone(DownloadDone),
    WheelPx(u16),
    Scrollbars(Scrollbars),
    PageZoom(u16),
    PrivacySignal(bool),
    Scrollback(u32),
    /// 0 cookies · 1 the cache.
    ClearBrowsing(u8),
    Downloads,
    CursorSample,
    CursorFocus(bool),
    CurShape(CursorShapePref),
    CurBlink(Blink),
    CurColor(CursorColor),
    CurMotion(CursorMotion),
    CurHollow(bool),
    CurHide(bool),
    WindowStart(WindowStart),
    Splash(SplashMode),
    HomeLook(HomeLook),
    SwipeLook(SwipeLook),
    SwipeReach(u16),
    OpenedBy(OpenedBy),
    NewTabPlace(NewTabPlace),
    NewWindow(NewWindow),
    /// ASSISTANTS · ASK WITH: an index into the backends on the machine.
    AskBackend(usize),
    /// SYNC · THE PHONE, on or off.
    Phone(bool),
    CopyPhoneUrl,
    /// An art from the picker, by its place in art::list().
    HomeArt(usize),
    AddArt,
    AskArt,
    OpenArtFolder,
    PlaceEdit,
    SkyWeather(bool),
    FooterTheme(usize),
    FooterDefaults,
    Search,
    Preview,
    UiFont(crate::fonts::Family), UiWeight(crate::fonts::Weight),
    TermFont(crate::fonts::Family), TermWeight(crate::fonts::Weight),
    Then(Then),
    StartupLayout(usize),
    EditHomeUrl,
    Atlas(AtlasMode),
    Outside(Outside),
    LoginItem(bool),
    SoundOn(bool),
    /// Explicit previews never change the automatic playback settings.
    Play(usize),
    /// Index into sound::EVENTS and the desired state.
    SoundEvent(usize, bool),
}

/// The sections, grouped by what they're about: how nus looks, how it
/// feels, what you work in, and the machine.
pub const GROUPS: [(&str, std::ops::Range<usize>); 8] = [
    ("INTERFACE", 0..5), ("WORK", 5..9), ("COMMANDS", 19..20), ("SYSTEM", 9..12),
    ("DESKTOP", 17..19), ("YOU", 12..15), ("INPUT", 16..17), ("EXPERIMENTS", 20..21),
];

#[path = "settings_start.rs"]
pub(crate) mod start;
#[path = "settings_terminal.rs"]
pub(crate) mod terminal;
#[path = "settings_sound.rs"]
mod resonance;
#[path = "settings_look.rs"]
mod look;
#[path = "settings_theme_card.rs"]
mod theme_card;
#[path = "settings_theme_trial.rs"]
mod trial;
#[path = "settings_theme_header.rs"]
mod theme_header;
#[path = "settings_frame.rs"]
mod frame;
#[path = "settings_frame_preview.rs"]
mod frame_preview;
#[path = "settings_fonts.rs"]
pub(crate) mod type_studio;
#[path = "settings_cursor.rs"]
pub(crate) mod cursor_studio;
#[path = "settings_font_proof.rs"]
mod font_proof;
#[path = "settings_studio.rs"]
pub(crate) mod studio;

pub const LOOK_TABS: [&str; 7] = ["THEMES", "FRAME", "COLORS", "FONTS", "CURSOR", "APP ICON", "MOTION"];
pub const LOOK_PRESETS: usize = 0;
pub const LOOK_SURFACE: usize = 1;
pub const LOOK_TOKENS: usize = 2;
pub const LOOK_FONTS: usize = 3;
pub const LOOK_CURSOR: usize = 4;
pub const LOOK_APP_ICON: usize = 5;
pub const LOOK_MOTION: usize = 6;

/// Which token the picker is editing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokSel {
    Signal,
    Stop(usize),
    Paper,
    Ink,
    Page,
    Caret,
    Selection,
    Ansi(usize),
}

pub const SECTIONS: [(&str, (&str, &str)); 21] = [
    ("LOOK", icons::PALETTE),
    ("SOUND", icons::SPEAKER),
    ("START/NEW TAB", icons::ROCKET),
    ("SIDEBAR", icons::SIDEBAR),
    ("TABS", icons::SQUARES),
    ("TERMINAL", icons::TERMINAL),
    ("BROWSER", icons::GLOBE),
    ("PORTS", icons::PORTS),
    ("HATCH", icons::TERMINAL),
    ("ASSISTANTS", icons::ASSISTANT),
    ("RULES", icons::CODE),
    ("KEYS", icons::KEYBOARD),
    ("SYNC", icons::BROADCAST),
    ("PROFILE", icons::USER),
    ("UPDATES", icons::DOWNLOAD),
    ("FONTS", icons::CODE),
    ("PROMPT", icons::SEARCH),
    ("MENU & TRAY", icons::SQUARES),
    ("FILE VIEWERS", icons::BOOK),
    ("SAVED COMMANDS", icons::COMMAND),
    ("EXPERIMENTS", icons::PLANET),
];
pub const SEC_SAVED: usize = 19;
/// Found with a chord on the Home prompt; on the list from then on.
pub const SEC_EXPERIMENTS: usize = 20;

pub const SEC_VIEWERS: usize = 18;
pub const SEC_MENU: usize = 17;
/// Legacy deep link. Excluded from navigation, palettes and search.
pub const SEC_FONTS: usize = 15;
pub const SEC_PROMPT: usize = 16;
pub const SEC_ASSISTANTS: usize = 9;
pub const SEC_LOOK: usize = 0;
pub const SEC_SOUND: usize = 1;
pub const SEC_STARTUP: usize = 2;
pub const SEC_TERMINAL: usize = 5;
pub const SEC_BROWSER: usize = 6;
pub const SEC_PORTS: usize = 7;
pub const SEC_HATCH: usize = 8;
pub const SEC_SYNC: usize = 12;
pub const SEC_PROFILE: usize = 13;
pub const RULES: usize = 10;

/// How many lines a run of widths takes at `gap` apart within `width`.
fn wrap_count(widths: &[f32], gap: f32, width: f32) -> usize {
    let mut lines = 1;
    let mut x = 0.0;
    for &w in widths {
        if x > 0.0 && x + w > width {
            lines += 1;
            x = 0.0;
        }
        x += w + gap;
    }
    lines
}

/// What this desktop calls the strip of small icons nus can sit in.
pub(crate) fn tray_word() -> &'static str {
    if cfg!(target_os = "macos") { "menu bar" } else { "tray" }
}

pub(crate) fn key(k: &str, shift: bool) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{}{}", if shift { "⇧" } else { "" }, k)
    } else {
        format!("CTRL+{}{}", if shift { "SHIFT+" } else { "" }, k)
    }
}

type TokenTile = (String, Option<Color>, String, Hit, bool);

/// One row's control.
enum Control {
    AppIcons,
    /// The intelligence ring and what a launch sends.
    Intelligence,
    SavedCommand(usize),
    /// A wrapping row of named choices.
    Strip(Vec<(String, Hit, bool)>),
    Cards(Vec<studio::Sample>),
    /// Token tiles: name, colour (None = dashed "none/add"), caption, hit, selected, big.
    Tokens(Vec<TokenTile>, bool),
    Info(String),
    UpdateStatus(crate::updates::Presentation),
    Disclosure(u8, bool),
    Choice(Vec<(String, Hit, bool)>),
    Slider(Slider, f32, String),
    Swatches(Vec<(Option<Color>, Hit, bool)>),
    Buttons(Vec<(String, (&'static str, &'static str), Hit)>),
    /// A mini sidebar: (bg, signal, title, child) rows the rules produced.
    Tabs(Vec<(Option<Color>, Option<Color>, String, bool)>),
    /// The art picker: (key, name, says, hit, current, built-in), each card alive.
    Art(Vec<(String, String, String, Hit, bool, bool)>),
    /// Event index, selected state and trigger description.
    Cue(usize, bool, String),
    /// A chord as keycaps, then what it does.
    Keys(Vec<String>, String),
    /// A group heading within a page: the row's label, small and dim.
    Caption,
    /// A part of a page: a rule and a heading, above its captions.
    Section,
    /// The prompt's sources as a table: (source, before typing, while
    /// typing, how many), in display order.
    Sources(Vec<(crate::prompt::Source, bool, bool, u8)>),
    /// A number with − and +: (shown value, minus, plus).
    Stepper(String, Hit, Hit),
    /// What the setting above does as it is set now: quieter than a note,
    /// and joined to its setting with no rule between.
    Help(String),
    /// Picture cards: (name, caption, picture, hit, current). Each option
    /// drawn as what it does, so it's clear what you're clicking on.
    Pics(Vec<(String, String, Pic, Hit, bool)>),
    /// Settings · Menu: the real drawer and tray icon, live.
    DrawerPreview,
    /// Settings · Profile: where the profile lives, as a map (profile_orbit.rs).
    ProfileOrbit,
    /// Settings · Terminal: every shell and machine, grouped (shells.rs).
    ShellList,
    /// Buttons that say what they do: (label, caption, icon, hit).
    Actions(Vec<(String, String, (&'static str, &'static str), Hit)>),
}

/// What a picture card shows: a small drawing of the option itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Pic {
    Setting(Hit),
    LeadTerminal,
    LeadBrowser,
    WinLast,
    WinMax,
    WinFull,
    WinCentered,
    SplashDraw,
    SplashStill,
    SplashNone,
    StartPrompt,
    StartHome,
    StartLayout,
    StartLast,
    LookLine,
    LookPlate,
    NewPrompt,
    NewShell,
    NewLaunch,
}

/// Group headings for a page's rows: each caption goes in before the row
/// whose label it names, so the pages read in parts.
fn captioned(mut rows: Vec<(String, Control)>, caps: &[(&str, &str)]) -> Vec<(String, Control)> {
    for (before, cap) in caps {
        if let Some(i) = rows.iter().position(|(k, _)| k == before) {
            rows.insert(i, (cap.to_string(), Control::Caption));
        }
    }
    rows
}

/// Section headings: stronger than a caption, for a page whose parts
/// must not run together (Start/New Tab: launch vs. every new tab).
fn sectioned(mut rows: Vec<(String, Control)>, heads: &[(&str, &str)]) -> Vec<(String, Control)> {
    for (before, head) in heads {
        if let Some(i) = rows.iter().position(|(k, _)| k == before) {
            rows.insert(i, (head.to_string(), Control::Section));
        }
    }
    rows
}

impl App {
    pub(crate) fn slider_value(&self, s: Slider) -> f32 {
        match s {
            Slider::Font(metric) => metric.value(&self.behavior),
            Slider::Tint => self.surface.tint,
            Slider::Opacity => (self.surface.opacity - 0.5) / 0.5,
            Slider::GlassFluting => self.surface.glass_fluting,
            Slider::GlassSpacing => (self.surface.glass_spacing - 2.0) / 16.0,
            Slider::GlassGrooves => (self.surface.glass_grooves - 1.0) / 4.0,
            Slider::GoldTrim => self.surface.gold_trim,
            Slider::ClaspLength => (self.surface.clasp_length - 10.0) / 40.0,
            Slider::MercuryRipple => self.surface.mercury_ripple,
            Slider::MercurySpeed => (self.surface.mercury_speed - 0.25) / 1.75,
            Slider::FrameLight => (self.surface.frame_light + 1.0) * 0.5,
            Slider::DitherSize => (self.surface.dither_size - 0.5) / 5.5,
            Slider::DitherDensity => (self.surface.dither_density - 0.05) / 0.95,
            Slider::DitherSpread => self.surface.dither_spread / 24.0,
            Slider::ShellWidth => (self.surface.shell_width - 1.0) / 11.0,
            Slider::Radius => self.surface.shell_radius / 24.0,
            Slider::Grace => self.sidebar_rules.grace_ms as f32 / 1000.0,
            Slider::SidebarWidth => (self.sidebar_rules.width-48.0)/432.0,
            Slider::FooterSize => (self.sidebar_rules.footer_row-28.0)/36.0,
            Slider::Smear => self.cursor.smear,
            Slider::Motion => self.motion.register,
            Slider::BarThickness => (self.load_bar.thickness - 1.0) / 5.0,
            Slider::BarChase => (self.load_bar.chase - 2.0) / 14.0,
            Slider::Angle => self.surface.angle / 360.0,
            Slider::Drift => self.surface.drift / 0.5,
            Slider::Breath => self.surface.breath,
            Slider::PipSkip => (self.behavior.pip_skip_seconds.clamp(1,120)-1) as f32 / 119.0,
            Slider::Volume => self.sound.prefs.volume,
            Slider::SplashHold => (self.behavior.splash_hold - 0.4) / 2.2,
            Slider::Saturation => (self.theme_edit.saturation - 0.5) / 1.0,
            Slider::Hue => surface::to_hsl(self.tok_color()).0,
            Slider::Sat => surface::to_hsl(self.tok_color()).1,
            Slider::Light => surface::to_hsl(self.tok_color()).2,
            Slider::BlinkPeriod => ((self.cursor.period as f32 - 400.0) / 2000.0).clamp(0.0, 1.0),
            Slider::CurWeight => (self.cursor.weight - 1.0) / 5.0,
            Slider::CurGlow => self.cursor.glow.clamp(0.0, 1.0),
            Slider::CurHdrGain => (self.cursor.hdr_gain.clamp(1.0, 3.0) - 1.0) / 2.0,
        }
    }

    pub(crate) fn set_slider(&mut self, s: Slider, v: f32) {
        let v = v.clamp(0.0, 1.0);
        if matches!(s, Slider::ShellWidth | Slider::DitherSpread) && self.look_tab == LOOK_SURFACE
            && self.settings_pane().is_some_and(|p| p.section == SEC_LOOK)
        {
            self.studio.resizing_frame = Some(s);
        }
        if s.cursor_step().is_some() { self.show_cursor_change(s == Slider::Smear); }
        match s {
            Slider::Font(metric) => return self.set_font_metric(metric, v),
            Slider::Tint => self.surface.tint = v,
            Slider::Opacity => self.surface.opacity = 0.5 + v * 0.5,
            Slider::GlassFluting => self.surface.glass_fluting = (100.0 * v).round() / 100.0,
            Slider::GlassSpacing => self.surface.glass_spacing = 2.0 + (v * 32.0).round() / 2.0,
            Slider::GlassGrooves => self.surface.glass_grooves = 1.0 + (v * 4.0).round(),
            Slider::GoldTrim => self.surface.gold_trim = (100.0 * v).round() / 100.0,
            Slider::ClaspLength => self.surface.clasp_length = 10.0 + (v * 40.0).round(),
            Slider::MercuryRipple => self.surface.mercury_ripple = (100.0 * v).round() / 100.0,
            Slider::MercurySpeed => self.surface.mercury_speed = 0.25 + (v * 35.0).round() / 20.0,
            Slider::FrameLight => self.surface.frame_light = (v * 200.0 - 100.0).round() / 100.0,
            Slider::DitherSize => self.surface.dither_size = (1.0 + v * 11.0).round() / 2.0,
            Slider::DitherDensity => self.surface.dither_density = (5.0 + v * 95.0).round() / 100.0,
            Slider::DitherSpread => self.surface.dither_spread = (v * 48.0).round() / 2.0,
            Slider::ShellWidth => self.surface.shell_width = (1.0 + v * 11.0).round(),
            Slider::Radius => self.surface.shell_radius = (v * 24.0).round(),
            Slider::Grace => self.sidebar_rules.grace_ms = (v * 1000.0).round() as u64,
            Slider::SidebarWidth => {self.sidebar_rules.compact=false;self.sidebar_rules.width=(48.0+v*432.0).round();},
            Slider::FooterSize => self.sidebar_rules.footer_row=(28.0+v*36.0).round(),
            Slider::Smear => self.cursor.smear = v,
            Slider::Motion => self.motion.register = v,
            Slider::BarThickness => self.load_bar.thickness = (1.0 + v * 5.0).round(),
            Slider::BarChase => self.load_bar.chase = (2.0 + v * 14.0).round(),
            Slider::Angle => self.surface.angle = (v * 360.0 / 15.0).round() * 15.0 % 360.0,
            Slider::Drift => self.surface.drift = (v * 0.5 * 100.0).round() / 100.0,
            Slider::Breath => self.surface.breath = (v * 20.0).round() / 20.0,
            Slider::PipSkip => self.behavior.pip_skip_seconds = (1.0 + v * 119.0).round() as u16,
            Slider::Volume => self.sound.set_volume((v * 20.0).round() / 20.0),
            Slider::SplashHold => self.behavior.splash_hold = ((0.4 + v * 2.2) * 10.0).round() / 10.0,
            Slider::Saturation => {
                self.theme_edit.saturation = ((0.5 + v) * 20.0).round() / 20.0;
                self.rebuild_theme();
            }
            Slider::Hue | Slider::Sat | Slider::Light => {
                let (h, sa, l) = surface::to_hsl(self.tok_color());
                let c = match s {
                    Slider::Hue => surface::from_hsl(v, sa.max(0.02), l, 1.0),
                    Slider::Sat => surface::from_hsl(h, v, l, 1.0),
                    _ => surface::from_hsl(h, sa, v, 1.0),
                };
                self.set_tok(c);
            }
            Slider::BlinkPeriod => self.cursor.period = ((400.0 + v * 2000.0) / 10.0).round() as u32 * 10,
            Slider::CurWeight => self.cursor.weight = ((1.0 + v * 5.0) * 2.0).round() / 2.0,
            Slider::CurGlow => self.cursor.glow = (v * 100.0).round() / 100.0,
            Slider::CurHdrGain => self.cursor.hdr_gain = ((1.0 + v * 2.0) * 20.0).round() / 20.0,
        }
        self.layout();
    }

    /// Registration is a `reg query` away; ask once per visit, not per frame.
    pub(crate) fn refresh_register_note(&mut self) {
        crate::default_browser::refresh();
        self.register_note = crate::default_browser::status().1;
    }

    /// Keyboard navigation stays in the active settings pane.
    pub(crate) fn settings_key(&mut self, ev:&crate::app::KeyIn)->bool {
        use winit::keyboard::{Key,NamedKey};
        if ev.state!=winit::event::ElementState::Pressed || self.settings_view.is_none() {return false;}
        if self.settings_hits.is_empty(){return false;}
        if self.icon_menu_key(&ev.logical_key) {return true;}
        let focus = self.settings_focus.and_then(|i| self.settings_hits.get(i)).map(|(_, h)| *h);
        if focus == Some(Hit::CursorSample) && self.cursor_sample_key(&ev.logical_key) { return true; }
        if let Some(Hit::CursorFocus(active)) = focus {
            if matches!(ev.logical_key, Key::Named(NamedKey::Enter | NamedKey::Space)) {
                self.set_cursor_focus(active);
                return true;
            }
        }
        let preview_focus = focus == Some(Hit::Preview);
        let material_focus = matches!(focus, Some(Hit::Material(_) | Hit::Preset(_) | Hit::ThemeShortcut(_)));
        if (matches!(ev.logical_key, Key::Named(NamedKey::Space)) && (self.settings_focus.is_none() || preview_focus || material_focus || self.settings_drag.is_some()))
            || (preview_focus && matches!(ev.logical_key, Key::Named(NamedKey::Enter))) {
            if !ev.repeat { self.settings_preview = Some(crate::live::Preview::Keyboard(ev.physical_key)); }
            self.dirty = true;
            return true;
        }
        match &ev.logical_key {
            Key::Named(NamedKey::ArrowLeft)|Key::Named(NamedKey::ArrowRight) if self.settings_focus.is_some()=>{
                let Some((_,hit))=self.settings_hits.get(self.settings_focus.unwrap()).copied() else {return false;};
                if let Hit::Terminal(terminal::Action::Group(group)) = hit {
                    let next = group.adjacent(ev.logical_key == Key::Named(NamedKey::ArrowRight));
                    let target = Hit::Terminal(terminal::Action::Group(next));
                    self.apply_setting(target, 0.);
                    self.settings_focus = self.settings_hits.iter().position(|(_, h)| *h == target);
                    return true;
                }
                if let Hit::Start(start::Action::Route(route)) = hit {
                    let target = Hit::Start(start::Action::Route(route.adjacent(ev.logical_key == Key::Named(NamedKey::ArrowRight))));
                    self.apply_setting(target, 0.0);
                    self.settings_focus = self.settings_hits.iter().position(|(_, h)| *h == target);
                    return true;
                }
                if let Hit::LookTab(k)=hit {
                    let n=LOOK_TABS.len();
                    let to=if ev.logical_key==Key::Named(NamedKey::ArrowLeft){(k+n-1)%n}else{(k+1)%n};
                    self.apply_setting(Hit::LookTab(to),0.0);
                    self.settings_focus=self.settings_hits.iter().position(|(_,h)|*h==Hit::LookTab(to));
                    return true;
                }
                if let Hit::Material(_) = hit {
                    let direction = if ev.logical_key == Key::Named(NamedKey::ArrowLeft) { -1 } else { 1 };
                    let i = self.settings_focus.unwrap().saturating_add_signed(direction);
                    if matches!(self.settings_hits.get(i), Some((_, Hit::Material(_)))) {
                        self.settings_focus = Some(i);
                        self.dirty = true;
                    }
                    return true;
                }
                if matches!(hit, Hit::FramePixels(_)) {
                    let target = Hit::FramePixels(ev.logical_key == Key::Named(NamedKey::ArrowRight));
                    self.apply_setting(target, 0.0);
                    self.settings_focus = self.settings_hits.iter().position(|(_, h)| *h == target);
                    return true;
                }
                let Some(kind) = hit.frame_slider(&self.surface) else {return false;};
                // Each key press must cross one detent even on coarse tracks.
                let step = match kind {
                    Slider::Font(metric) => metric.step(),
                    Slider::SplashHold => 1.0 / 22.0,
                    Slider::PipSkip => 1.0 / 119.0,
                    Slider::Volume => 1.0 / 20.0,
                    _ => kind.frame_step().or_else(|| kind.cursor_step()).unwrap_or(0.01),
                };
                let delta=if ev.logical_key==Key::Named(NamedKey::ArrowLeft){-step}else{step};
                self.set_slider(kind,self.slider_value(kind)+delta);self.save_prefs();
            },
            Key::Named(NamedKey::Tab)=>{let n=self.settings_hits.len();self.settings_focus=Some(match self.settings_focus{Some(i) if self.mods.shift_key()=>(i+n-1)%n,Some(i)=>(i+1)%n,None=>0});},
            Key::Named(NamedKey::Enter)|Key::Named(NamedKey::Space) if self.settings_focus.is_some()=>{
                let i=self.settings_focus.take().unwrap();
                if let Some((r,h))=self.settings_hits.get(i).copied(){
                    self.apply_setting(h,r.x+r.w*0.5);
                    if matches!(h,Hit::Start(start::Action::Menu(_) | start::Action::Route(_)) | Hit::Terminal(terminal::Action::Group(_))) {
                        self.settings_focus=Some(i);
                    }
                    if h.saves_setting() {self.save_prefs();}
                }
            },
            Key::Named(NamedKey::PageDown)|Key::Named(NamedKey::PageUp)=>{let down=matches!(ev.logical_key,Key::Named(NamedKey::PageDown));let limit=self.settings_scroll_max;let step=self.studio.viewport*0.75;if let Some(p) = self.settings_pane_mut(){p.scroll=(p.scroll+if down{step}else{-step}).clamp(0.0,limit);}self.settings_focus=None;},
            Key::Named(NamedKey::Escape) if self.settings_focus.is_some()=>self.settings_focus=None,
            _=>return false,
        }
        self.dirty=true;true
    }

    pub(crate) fn settings_click(&mut self, x: f32, y: f32) -> bool {
        let Some(s) = self.settings_pane() else { return false };
        if !s.rect.contains(x, y) {
            return false;
        }
        let pad = self.touch_pad();
        self.settings_focus=None;
        if self.studio.icon_menu.is_some() && !self.settings_hits.iter().any(|(r,h)| r.contains(x,y) && matches!(h, Hit::IconMenu | Hit::IconFace(_))) {
            self.dismiss_icon_menu();
            return true;
        }
        let hit = self.settings_hits.iter().find(|(r, _)| r.contains(x, y))
            .or_else(|| self.settings_hits.iter().find(|(r, _)| crate::touch::grown(*r, pad).contains(x, y))).map(|(_,hit)| *hit);
        if !matches!(hit, Some(Hit::Terminal(terminal::Action::Prompt(_)))) {
            self.terminal_workspace.prompt.blur();
        }
        let Some(hit) = hit else { self.dirty = true; return true };
        if matches!(hit, Hit::CursorSample | Hit::CursorFocus(_)) {
            self.apply_setting(hit, x);
            return true;
        }
        if hit == Hit::Preview {
            self.settings_preview = Some(crate::live::Preview::Pointer);
            self.dirty = true;
            return true;
        }
        match hit {
            // A bundle's GET plays its own press.
            Hit::Play(_) | Hit::SoundEvent(..) | Hit::SoundOn(_) | Hit::Slider(..) | Hit::FrameInspect(..) | Hit::LspTool(_) => {}
            Hit::ReloadRules | Hit::OpenRules | Hit::ResetRules | Hit::MakeDefault | Hit::Unregister | Hit::Widevine | Hit::ReloadAvatar | Hit::PickAvatar | Hit::OpenProfileDir | Hit::ApplyBlueprint | Hit::SavePreset | Hit::OpenPresets | Hit::StopAdd | Hit::StopRemove | Hit::ShellOpen(_) | Hit::ShellRemove(_) | Hit::ShellGet(_) | Hit::ShellAdd | Hit::ShellEdit | Hit::ShellRescan => {
                self.play_event("control.press")
            }
            _ => self.play_event("toggle"),
        }
        if matches!(hit, Hit::Slider(..) | Hit::FrameInspect(..)) {
            self.studio.fonts.recorded_drag = false;
            self.settings_drag = Some(hit);
        }
        self.apply_setting(hit, x);
        if hit.saves_setting() { self.save_prefs(); }
        self.dirty = true;
        true
    }

    /// Whether AccessKit should present the control as an action.
    pub(crate) fn setting_is_action(hit: Hit) -> bool { type_studio::is_font_action(hit) || matches!(hit, Hit::Start(_) | Hit::Terminal(_) | Hit::CursorSample | Hit::StopAdd | Hit::StopRemove | Hit::IconKit | Hit::IconMenu | Hit::Mercury) || catalog::is_action(hit) }

    pub(crate) fn setting_states(&self, section: usize) -> Vec<(Hit, bool)> {
        let mut states: Vec<_> = self.rows_for(section).into_iter().flat_map(|(_,control)| match control {
            Control::Cards(cards) => cards.into_iter().flat_map(|s| [
                (Hit::Preset(s.index), s.selected), (Hit::FooterTheme(s.index), s.pinned),
            ]).collect(),
            Control::Pics(cards) => cards.into_iter().map(|(_,_,_,hit,on)|(hit,on)).collect(),
            Control::Art(cards) => cards.into_iter().map(|(_,_,_,hit,on,_)|(hit,on)).collect(),
            Control::Choice(cards) | Control::Strip(cards) => cards.into_iter().map(|(_,hit,on)|(hit,on)).collect(),
            Control::Tokens(tiles,_) => tiles.into_iter().filter(|(_,_,_,hit,_)| matches!(hit, Hit::TokSel(_) | Hit::TokSet(_))).map(|(_,_,_,hit,on)|(hit,on)).collect(),
            Control::Cue(i, enabled, _) => vec![(Hit::SoundEvent(i, true), enabled), (Hit::SoundEvent(i, false), !enabled)],
            Control::AppIcons => self.icon_states(),
            Control::Disclosure(k,on)=>vec![(Hit::UpdateDetails(k),on)],
            _ => Vec::new(),
        }).collect();
        if section == SEC_STARTUP { self.start_workspace.states(&mut states); }
        if section == SEC_TERMINAL { self.terminal_workspace.states(&mut states); }
        if section==SEC_LOOK { self.appearance_states(&mut states); }
        if section==SEC_LOOK && self.look_tab==LOOK_FONTS {states.extend(self.font_states());}
        if section==SEC_LOOK && self.look_tab==LOOK_SURFACE {
            states.extend([false, true].map(|pixels| (Hit::FramePixels(pixels), pixels == self.studio.frame_pixels)));
        }
        if section==SEC_LOOK && self.look_tab==LOOK_CURSOR {
            states.extend([true, false].map(|on| (Hit::CursorFocus(on), on != self.studio.cursor.inactive)));
        }
        states
    }

    pub(crate) fn startup_choice_selected(&self, hit: Hit) -> Option<bool> {
        let b = &self.behavior;
        Some(match hit {
            Hit::OpenedBy(v) => b.opened_by_others == v,
            Hit::Lead(v) => b.lead == v,
            Hit::WindowStart(v) => b.window_start == v,
            Hit::Splash(v) => b.splash == v,
            Hit::Then(v) => b.then == v,
            Hit::HomeLook(v) => b.home_look == v,
            Hit::SwipeLook(v) => b.swipe_look == v,
            Hit::SwipeReach(v) => b.swipe_reach == v,
            Hit::HomeArt(i) => b.home_look == HomeLook::Art && crate::art::list().get(i).is_some_and(|a| a.key == b.home_art),
            Hit::NewWindow(v) => b.new_window == v,
            Hit::StartupLayout(i) => b.then == Then::Layout && crate::layout_file::saved().get(i).is_some_and(|(name, _)| *name == b.then_layout || (b.then_layout.is_empty() && i == 0)),
            _ => return None,
        })
    }

    /// PROMPT LSP's servers for the shells this profile has (both when
    /// none of them has one), each as a button that GETs or REMOVEs it.
    fn lsp_tool_buttons(&self) -> Vec<(String, (&'static str, &'static str), Hit)> {
        let kinds: Vec<_> = self.profiles.iter().map(|p| crate::shell::kind_of(&p.program)).collect();
        let wanted = |i: usize| match i {
            0 => kinds.iter().any(|k| matches!(k, crate::shell::Kind::Bash | crate::shell::Kind::Zsh)),
            _ => kinds.contains(&crate::shell::Kind::PowerShell),
        };
        let mut picked: Vec<usize> = (0..LSP_TOOLS.len()).filter(|&i| wanted(i)).collect();
        if picked.is_empty() {
            picked = (0..LSP_TOOLS.len()).collect();
        }
        picked
            .into_iter()
            .map(|i| {
                let (label, _, icon) = self.lsp_tool_state(i);
                (label, icon, Hit::LspTool(i))
            })
            .collect()
    }

    /// A prompt server's button words and the line under them.
    fn lsp_tool_words(&self, i: usize) -> (String, String) {
        let (label, line, _) = self.lsp_tool_state(i);
        (label, line)
    }

    fn lsp_tool_state(&self, i: usize) -> (String, String, (&'static str, &'static str)) {
        use crate::bundles::State;
        let Some(&(id, shells)) = LSP_TOOLS.get(i) else { return (String::new(), String::new(), icons::WARNING) };
        let Some(b) = crate::bundles::list().into_iter().find(|b| b.id == id) else {
            return (format!("{} · UNAVAILABLE", shells), format!("{id} is not in this build's tool list"), icons::WARNING);
        };
        match self.bundle_state(&b) {
            State::Absent => (format!("GET · {shells}"), format!("{} · about {} MB into profile/tools/{id}", b.name, b.size_mb), icons::DOWNLOAD),
            State::Fetching => (format!("FETCHING · {shells}"), format!("{} · installing, you can keep working", b.name), icons::DOWNLOAD),
            State::Installed => (format!("REMOVE · {shells}"), format!("{} · installed in this profile", b.name), icons::CHECK),
            State::External => (format!("READY · {shells}"), format!("{} · on this machine, managed outside nus", b.name), icons::CHECK),
            State::Failed(e) => (format!("TRY AGAIN · {shells}"), format!("{} · failed: {e}", b.name), icons::WARNING),
            State::Soon | State::NoPlatform => (format!("UNAVAILABLE · {shells}"), format!("{} · not offered for this platform yet", b.name), icons::WARNING),
        }
    }

    pub(crate) fn setting_label(&self, hit: Hit) -> String {
        match hit {
            Hit::Start(action) => self.start_workspace.label(action),
            Hit::Terminal(action) => self.terminal_workspace.label(action),
            Hit::Slider(Slider::SplashHold, ..) => format!("Minimum logo duration, {:.1} seconds", self.behavior.splash_hold),
            Hit::Workspace(h) => workspace::label(h),
            Hit::Egg(e, on) => format!("{} {}", e.label().to_lowercase(), if on { "on" } else { "off" }),
            Hit::Section(k) | Hit::Tile(k) => SECTIONS[k].0.to_lowercase(),
            Hit::Back => "back to settings".into(),
            Hit::Appearance => "Appearance, light, dark or follow system".into(),
            Hit::ThemeSlot(dark) => format!("System {} theme, {}", if dark {"dark"} else {"light"}, self.system_themes.choice(dark).name),
            Hit::UseTheme => format!("Use {}{}", self.studio.gallery.trial.as_ref().map_or("theme",|t| t.name.as_str()), if self.behavior.follow_os_theme { " instead of System" } else { "" }),
            Hit::CancelTheme => "Cancel theme preview".into(),
            Hit::UndoTheme => "Undo theme change".into(),
            Hit::MoreShortcuts => "Show more pinned themes".into(),
            Hit::ThemeVariant(dark) => format!("{} variant", if dark { "dark" } else { "light" }),
            Hit::SystemTheme(dark, i) => format!("{} system theme {}", if dark { "dark" } else { "light" }, crate::themes::all().get(i).map(|t| t.name.as_str()).unwrap_or("")),
            Hit::Theme(None) => "theme follows the OS".into(),
            Hit::Theme(Some(true)) => "dark system choice".into(),
            Hit::Theme(Some(false)) => "light system choice".into(),
            Hit::Signal(c) => format!("signal {}", surface::hex(c)),
            Hit::Base(None) => "no base".into(),
            Hit::Base(Some(c)) => format!("base {}", surface::hex(c)),
            Hit::Shell(s) => format!("frame {}", match s {
                Shell::Band => "top band",
                Shell::Stroke if self.surface.material == Material::Plain => "solid",
                Shell::Stroke => "outline",
                _ => s.name(),
            }),
            Hit::Material(m) => format!("frame material {}", m.name()),
            Hit::FramePixels(false) => "Frame preview, surface".into(),
            Hit::FramePixels(true) => "Frame preview, pixels".into(),
            Hit::FrameInspect(x, w) => hit.frame_slider(&self.surface)
                .map(|k| format!("Frame preview, {}", self.setting_label(Hit::Slider(k, x, w))))
                .unwrap_or_else(|| "Frame preview".into()),
            Hit::DitherPattern(p) => format!("dither pattern {}", p.name()),
            Hit::DitherFade(f) => format!("dither fade {}", f.name()),
            Hit::GlassFinish(f) => format!("glass finish {}", f.name()),
            Hit::GlassCut(c) => format!("glass cut {}", c.name()),
            Hit::GlassFace(f) => format!("glass face {}", f.name()),
            Hit::MercuryFlow(f) => format!("mercury flow {}", f.name()),
            Hit::Font(action) => self.font_action_label(action),
            Hit::Slider(Slider::Volume, ..) => "Resonance volume".into(),
            Hit::Slider(Slider::Font(metric), ..) => metric.description(&self.behavior),
            Hit::Slider(Slider::CurWeight, ..) => format!("Cursor thickness, {} pixels",self.cursor.weight),
            Hit::Slider(Slider::CurHdrGain, ..) => format!("HDR brightness, {:.2} times",self.cursor.hdr_gain),
            Hit::Slider(Slider::CurGlow, ..) => format!("Cursor glow, {:.0} percent",self.cursor.glow*100.),
            Hit::Slider(Slider::BlinkPeriod, ..) => format!("Blink cycle, {} milliseconds",self.cursor.period),
            Hit::Slider(Slider::Smear, ..) => format!("Smear trail length, {:.0} percent",self.cursor.smear*100.),
            Hit::Slider(Slider::GlassFluting, ..) => format!("glass cut depth {:.0} percent", self.surface.glass_fluting * 100.0),
            Hit::Slider(Slider::GlassSpacing, ..) => format!("glass spacing {} pixels", self.surface.glass_spacing),
            Hit::Slider(Slider::GlassGrooves, ..) => format!("{} glass grooves", self.surface.glass_grooves),
            Hit::Slider(Slider::GoldTrim, ..) => format!("gold trim {:.0} percent", self.surface.gold_trim * 100.0),
            Hit::Slider(Slider::ClaspLength, ..) => format!("clasp arm length {} pixels", self.surface.clasp_length),
            Hit::Slider(Slider::MercuryRipple, ..) => format!("mercury ripple {:.0} percent", self.surface.mercury_ripple * 100.0),
            Hit::Slider(Slider::MercurySpeed, ..) => format!("mercury speed {:.2} times", self.surface.mercury_speed),
            Hit::Slider(Slider::FrameLight, ..) => format!("frame light {}", frame::light_label(self.surface.frame_light)),
            Hit::Slider(Slider::DitherSize, ..) => "dither pixel size".into(),
            Hit::Slider(Slider::DitherDensity, ..) => format!("dither density {:.0} percent",self.surface.dither_density * 100.0),
            Hit::Slider(Slider::ShellWidth, ..) if self.surface.material == Material::Dither && self.surface.dither_fade != DitherFade::Even => "dither core width".into(),
            Hit::Slider(Slider::ShellWidth, ..) => "frame width".into(),
            Hit::Slider(Slider::Radius, ..) => "corner radius".into(),
            Hit::Slider(Slider::DitherSpread, ..) => format!("dither fade span {} pixels", self.surface.dither_spread),
            Hit::Reaction(r) => format!("carapace reaction: {}", r.name()),
            Hit::ReactTo(source, on) => format!("{} carapace response to {}", if on { "enable" } else { "disable" }, source.name()),
            Hit::Slider(k, _, _) => format!("{:?}", k).to_lowercase(),
            Hit::Side(s) => format!("sidebar {:?}", s).to_lowercase(),
            Hit::SmallTabs(mode)=>format!("small sidebar {mode:?}"),
            Hit::Downloads => "open downloads".into(),
            Hit::DownloadRename(mode) => format!("download naming {mode:?}"),
            Hit::DownloadDir(0) => "choose the downloads folder".into(),
            Hit::DownloadDir(1) => "downloads to the system's folder".into(),
            Hit::DownloadDir(_) => "open the downloads folder".into(),
            Hit::DownloadAsk(on) => (if on { "ask where to save each download" } else { "save downloads without asking" }).into(),
            Hit::DownloadDone(what) => format!("when a download finishes · {}", what.name()),
            Hit::WheelPx(px) => format!("wheel speed {px} px"),
            Hit::Scrollbars(s) => format!("scrollbars {}", s.name()),
            Hit::PageZoom(pct) => format!("default zoom {pct}%"),
            Hit::PrivacySignal(on) => (if on { "send the privacy signal" } else { "no privacy signal" }).into(),
            Hit::Scrollback(n) => format!("scrollback {n} lines"),
            Hit::ClearBrowsing(0) => "clear cookies".into(),
            Hit::ClearBrowsing(_) => "clear the cache".into(),
            Hit::Compact(c) => (if c { "compact sidebar" } else { "full sidebar" }).into(),
            Hit::HoverFrom(h) => format!("reveal from {:?}", h).to_lowercase(),
            Hit::Fullscreen(f) => format!("fullscreen {:?}", f).to_lowercase(),
            Hit::Pin(p) => if p { "pin sidebar".into() } else { "sidebar on hover".into() },
            Hit::Links(l) => format!("links {:?}", l).to_lowercase(),
            Hit::PromptUrl(p) => format!("url at prompt {:?}", p).to_lowercase(),
            Hit::CloseAsks(a) => if a { "ask before closing a busy tab".into() } else { "never ask".into() },
            Hit::DefaultProfile(i) => format!("default shell {}", self.profiles.get(i).map(|p| p.name.as_str()).unwrap_or("")),
            Hit::ReloadRules => "reload rules".into(),
            Hit::OpenRules => "open rules in editor".into(),
            Hit::ResetRules => "reset rules to default".into(),
            Hit::Reduce(None) => "reduce motion follows the OS".into(),
            Hit::Reduce(Some(r)) => format!("reduce motion {}", if r { "on" } else { "off" }),
            Hit::Preset(k) | Hit::ThemeShortcut(k) => format!("Preview theme {}", crate::themes::all().get(k).map(|p| p.name.clone()).unwrap_or_default()),
            Hit::ApplyBlueprint => "apply Blueprint terminal appearance".into(),
            Hit::SavePreset => "save the look as a theme".into(),
            Hit::OpenPresets => "open the presets folder".into(),
            Hit::StopSel(i) => format!("stop {}", i + 1),
            Hit::StopAdd => "add a stop".into(),
            Hit::StopRemove => "remove a stop".into(),
            Hit::StopColor(c) => format!("stop color {}", surface::hex(c)),
            Hit::TokPaper(c) => format!("paper {}", surface::hex(c)),
            Hit::TokInk(c) => format!("ink {}", surface::hex(c)),
            Hit::TokPage(c) => format!("page {}", surface::hex(c)),
            Hit::TokCaret(c) => c.map(|c| format!("caret {}", surface::hex(c))).unwrap_or_else(|| "caret follows the ink".into()),
            Hit::TokSelection(c) => c.map(|c| format!("selection {}", surface::hex(c))).unwrap_or_else(|| "selection follows the ink".into()),
            Hit::TokReset => "reset theme and terminal colors".into(),
            Hit::AnsiSel(i) => format!("ansi {i}"),
            Hit::AnsiSet(c) => format!("set to {}", surface::hex(c)),
            Hit::Family(f) => format!("family {}", f.name()),
            Hit::Import(k) => format!("import {}", crate::theme_edit::imports().get(k).map(|t| t.name.clone()).unwrap_or_default()),
            Hit::OpenThemes => "open the themes folder".into(),
            Hit::Starter(k) => format!("start from {}", surface::STARTERS.get(k).map(|s| s.0).unwrap_or("")),
            Hit::LookTab(k) => LOOK_TABS.get(k).map(|t| t.to_lowercase()).unwrap_or_default(),
            Hit::TokSel(TokSel::Signal) => "edit accent".into(),
            Hit::TokSel(TokSel::Stop(i)) => format!("edit frame stop {}", i + 1),
            Hit::TokSel(t) => format!("edit {:?}", t).to_lowercase(),
            Hit::TokSet(c) => format!("set to {}", surface::hex(c)),
            Hit::ShellInt(b) => if b { "shell integration auto".into() } else { "shell integration off".into() },
            Hit::Welcome => "open the welcome page".into(),
            Hit::PinDisplay(mode) => format!("pinned tiles {mode:?}"),
            Hit::Report(crate::support::Kind::Bug) => "Report a bug · opens a GitHub draft with version and OS".into(),
            Hit::AppIcon(crate::app_icon::Choice::Mercury) => "Use Mercury app icon".into(),
            Hit::AppIcon(choice) => format!("Use Standard app icon with {} n",choice.name()),
            Hit::IconMenu => format!("Standard app icon, {}. Choose an n", self.standard_icon().name()),
            Hit::IconFace(choice) => format!("{} n",choice.name()),
            Hit::IconKit => "Design an icon for nus. Open the icon kit and submission guide".into(),
            Hit::Mercury => "Watch the Mercury reveal".into(),
            Hit::CopySupportDetails=>"Copy the support details shown below".into(),
            Hit::RecoverPrevious=>"Review recovery to the previous version".into(),
            Hit::UpdateDetails(k)=>if k==0 {"Profile & recovery".into()} else {"Support & privacy".into()},
            Hit::UpdateCheck=>"Check GitHub Releases for an update".into(),
            Hit::UpdateInstall=>"Review update and restart warning".into(),
            Hit::UpdateConfirm=>"Download, verify, install and restart nus".into(),
            Hit::UpdateCancel=>"Cancel update".into(),
            Hit::UpdateChecks(on)=>format!("Automatic update checks {}",if on{"on"}else{"off"}),
            Hit::ProfileSeparate(own)=>if own{"this copy keeps its own profile".into()}else{"this copy shares the profile".into()},
            Hit::ProfileFolder=>"show profiles".into(),
            Hit::Report(crate::support::Kind::Feature) => "Request a feature · opens a GitHub draft with version and OS".into(),
            Hit::Block(b) => if b { "content blocking on".into() } else { "content blocking off".into() },
            Hit::StatusStyle(s) => format!("page status {:?}", s).to_lowercase(),
            Hit::SleepAfter(n) => if n == 0 { "never sleep tabs".into() } else { format!("sleep after {n} minutes") },
            Hit::ArchiveAfter(n) => if n == 0 { "never archive".into() } else { format!("archive after {n} hours") },
            Hit::Highlight(b) => if b { "highlight the command line".into() } else { "plain command line".into() },
            Hit::CopyOnSelect(b) => if b { "copy on select on".into() } else { "copy on select off".into() },
            Hit::PaneControls(c) => format!("pane controls {:?}", c).to_lowercase(),
            Hit::ScrollEasing(e) => format!("scroll {}", e.name()),
            Hit::WheelLines(n) => format!("{n} lines per wheel tick"),
            Hit::PageSmooth(b) => if b { "smooth page scrolling".into() } else { "instant page scrolling".into() },
            Hit::PaneDivider(b) => if b { "pane divider drags".into() } else { "pane divider fixed".into() },
            Hit::MiddlePaste(b) => if b { "middle click pastes".into() } else { "middle click does nothing".into() },
            Hit::Osc52(o) => format!("osc 52 {:?}", o).to_lowercase(),
            Hit::Predict(b) => if b { "predictions on".into() } else { "predictions off".into() },
            Hit::PromptLsp(m) => match m { PromptLsp::Quiet => "prompt lsp quiet".into(), PromptLsp::Menu => "prompt lsp menu".into(), PromptLsp::Off => "prompt lsp off".into() },
            Hit::FormatOnSave(b) => if b { "format on save".into() } else { "save as is".into() },
            Hit::Blocks(b) => if b { "block lamps on".into() } else { "block lamps off".into() },
            Hit::Journal(b) => if b { "remember commands".into() } else { "don't remember commands".into() },
            Hit::JournalKeep(n) => format!("keep command history {n} days"),
            Hit::CutOffMode(m) => match m { CutOff::Chip => "cut off: a chip".into(), CutOff::RunAgain => "cut off: run again".into(), CutOff::Off => "cut off: nothing".into() },
            Hit::PortsRemember(b) => if b { "remember server commands and folders".into() } else { "stop saving server commands and folders".into() },
            Hit::KeepAlive(k) => if k == KeepAlive::On { "shells are held".into() } else { "shells die with the app".into() },
            Hit::ClickToSource(b) => if b { "click to source on".into() } else { "click to source off".into() },
            Hit::Viewer(v) => v.label(),
            Hit::PipPolicy(e,b) => format!("picture in picture {} {}",e.label(),if b {"on"} else {"off"}),
            Hit::PipBand(b) => if b { "picture in picture band on".into() } else { "picture in picture band off".into() },
            Hit::PipProgress(b) => if b { "picture in picture progress rule on".into() } else { "picture in picture progress rule off".into() },
            Hit::Remember(b) => if b { "tabs and windows remembered".into() } else { "nothing remembered between launches".into() },
            Hit::SetLaunchTabs => "this window is the launch tabs".into(),
            Hit::ClearLaunchTabs => "launch tabs cleared".into(),
            Hit::LinkClick(l) => match l { LinkClick::Ask => "links ask before opening".into(), LinkClick::Open => "links open on click".into(), LinkClick::HintsOnly => "links open from hints mode only".into() },
            Hit::Replay(k) => match k { ReplayKeep::Days7 => "replay keeps a week".into(), ReplayKeep::Day1 => "replay keeps a day".into(), ReplayKeep::Off => "replay off".into() },
            Hit::Hands(h) => match h { HandsMode::Ask => "hands ask first".into(), HandsMode::Always => "hands never ask".into(), HandsMode::Never => "hands off".into() },
            Hit::HandsSubmit(b) => if b { "a submit always asks".into() } else { "a submit does not ask on allowed hosts".into() },
            Hit::HandsForget => "allowed hosts forgotten".into(),
            Hit::FoldOver(n) => if n == 0 { "never fold on its own".into() } else { format!("fold output over {n} lines") },
            Hit::ProgressSidebar(b) => if b { "progress in the sidebar".into() } else { "progress in the pane only".into() },
            Hit::Ledger(b) => if b { "assistants in tab rows".into() } else { "assistants as a dot".into() },
            Hit::TabState(b) => if b { "tab rows: where, and what's happening".into() } else { "tab rows: one line".into() },
            Hit::ProgressTaskbar(b) => if b { "progress on the taskbar".into() } else { "taskbar left alone".into() },
            Hit::AskCtx(c) => format!("ask context · {}", c.key()),
            Hit::ForgetMemory => "memory cleared".into(),
            Hit::SshIntegration(b) => if b { "ssh brings the integration".into() } else { "ssh as is".into() },
            Hit::Selvedge(b) => if b { "shells elsewhere lettered".into() } else { "shells elsewhere plain".into() },
            Hit::ForgeGit(b) => if b { "git uses the sign-in".into() } else { "git asks as before".into() },
            Hit::TidyEvery(e) => format!("tidy {:?}", e).to_lowercase(),
            Hit::Dedupe(b) => if b { "dedupe bands on".into() } else { "dedupe bands off".into() },
            Hit::ShellColours(c) => format!("shell colors: {:?}", c).to_lowercase(),
            Hit::ShellTint(t) => format!("new shell colors: {:?}", t).to_lowercase(),
            Hit::Grade(g) => match g { Grade::Off => "program colors as they come".into(), g => format!("program colors graded to {}:1", g.ratio()) },
            Hit::Truecolour(t) => match t { Truecolour::AsSent => "truecolor as sent".into(), Truecolour::Snapped => "truecolor wears the theme".into() },
            Hit::SyncNotes(b) => if b { "personal notes and saved revisions sync".into() } else { "note history stays on this device".into() },
            Hit::SyncSession(b) => if b { "the session syncs".into() } else { "the session stays here".into() },
            Hit::SyncEvery(n) => if n == 0 { "sync on demand".into() } else { format!("sync every {n} min") },
            Hit::SyncAtQuit(b) => if b { "sync at quit".into() } else { "no sync at quit".into() },
            Hit::SyncForget => "key forgotten".into(),
            Hit::SyncNow => "syncing".into(),
            Hit::SyncKey => "profile recovery".into(),
            Hit::SyncTool(tool) => tool.title().into(),
            Hit::SyncPersonal(on) => if on {"personal data syncs".into()}else{"personal data stays here".into()},
            Hit::SyncSnapshots(on) => if on {"local snapshots enabled".into()}else{"automatic snapshots off".into()},
            Hit::SyncEdit(0) => "Choose folder".into(),
            Hit::SyncEdit(1) => git_account_action(crate::forge::load().is_some(), crate::forge::client_id().is_some()).into(),
            Hit::SyncEdit(_) => "sync".into(),
            Hit::MeWalk(0) => "how the profile lives".into(),
            Hit::MeWalk(2) => "import from another application".into(),
            Hit::MeWalk(_) => "a forge".into(),
            Hit::ForgeForget => "Sign out of Git account".into(),
            Hit::PortsGrouping(g) => g.name().into(),
            Hit::PortsOpen(o) => format!("open in {}", match o { PortsOpen::Tab => "a tab", PortsOpen::Split => "the split", PortsOpen::Peek => "a peek" }),
            Hit::PortsPoll(n) => format!("refresh the open Ports board every {n}s"),
            Hit::PortsToast(b) => if b { "new port alerts on".into() } else { "new port alerts off".into() },
            Hit::GithubNotices(b) => if b { "GitHub notifications on".into() } else { "GitHub notifications off".into() },
            Hit::PortsShow(k, b) => format!("{} {}", ["system services", "UDP listeners", "active connections", "Docker ports"][(k as usize).min(3)], if b { "shown" } else { "hidden" }),
            Hit::PortsKill(KillConfirm::System) => "ask before stopping processes outside your nus shells".into(),
            Hit::PortsKill(KillConfirm::Always) => "always ask before stopping a process".into(),
            Hit::PortsKill(KillConfirm::Never) => "stop processes without asking".into(),
            Hit::PortsProbe(b) => if b { "detect web servers with HTTP requests".into() } else { "list ports without sending HTTP requests".into() },
            Hit::PortsTunnel(t) => format!("use {t:?} for tunnels").to_lowercase(),
            Hit::PortsHidden => "restore the default hidden process list".into(),
            Hit::HatchLook(l) => format!("the {:?}", l).to_lowercase(),
            Hit::MenuEnabled(b)=>format!("{} icon {}",tray_word(),if b{"on"}else{"off"}),
            Hit::MenuSignal(style)=>format!("signal icon {style:?}"),
            Hit::MenuDensity(module,density)=>format!("{} section {density:?}",module.label()),
            Hit::MenuMove(module,down)=>format!("move {} {}",module.label(),if down{"down"}else{"up"}),
            Hit::MenuNames(b)=>if b{"show task and file names"}else{"hide task and file names"}.into(),
            Hit::MenuRecent(b)=>if b{"include finished work and downloads"}else{"only active work and downloads"}.into(),
            Hit::MenuPreview=>"open menu drawer".into(),
            Hit::HatchHotkey(c) => c.label().to_lowercase(),
            Hit::HatchRecord => "record a hatch hotkey".into(),
            Hit::HatchSize(n) => format!("{n}% {}", if cfg!(target_os = "macos") { "tall" } else { "wide" }),
            Hit::HatchMonitor(m) => format!("on the {:?} monitor", m).to_lowercase(),
            Hit::HatchStatus(b) => if b { "compact work status on".into() } else { "compact work status off".into() },
            Hit::HatchBackground(b) => if b { "keep nus available in the background".into() } else { "closing windows ends their sessions".into() },
            Hit::HatchNotify(b) => if b { "brief completion notices on".into() } else { "completion notices off".into() },
            Hit::HatchDim(b) => if b { "dim behind the modal".into() } else { "leave the desktop visible".into() },
            Hit::HatchAutohide(b) => if b { "hides when you look away".into() } else { "stays up".into() },
            Hit::HatchSpaces(s) => match s { HatchSpaces::Follow => "one hatch per space".into(), HatchSpaces::One => "one hatch for all".into() },
            Hit::HdrStyle(s) => format!("header {:?}", s).to_lowercase(),
            Hit::HdrMasthead(b) => if b { "masthead title".into() } else { "caps title".into() },
            Hit::HdrDateline(b) => if b { "dateline on".into() } else { "dateline off".into() },
            Hit::HdrButton(b) => if b { "new tab in the header".into() } else { "no new tab in the header".into() },
            Hit::HdrNextRow(b) => if b { "next row is new tab".into() } else { "next row off".into() },
            Hit::HdrName(b) => if b { "window name shown".into() } else { "window square only".into() },
            Hit::HdrCaret(b) => if b { "kinds caret on".into() } else { "kinds caret off".into() },
            Hit::HdrRailHover(b) => if b { "rail on hover".into() } else { "rail always".into() },
            Hit::HdrFlash(b) => if b { "press flash".into() } else { "no press flash".into() },
            Hit::CursorSample => "Terminal preview. Click to move the cursor or use the arrow keys.".into(),
            Hit::CursorFocus(on) => if on { "Preview active terminal".into() } else { "Preview inactive terminal".into() },
            Hit::CurShape(s) => format!("Terminal cursor shape, {}",s.caption()),
            Hit::CurBlink(b) => format!("Cursor blink, {}",b.caption()),
            Hit::CurColor(c) => format!("Cursor color, {}", c.caption()),
            Hit::CurMotion(m) => format!("cursor motion {:?}", m).to_lowercase(),
            Hit::CurHollow(h) => if h { "hollow when unfocused".into() } else { "hidden when unfocused".into() },
            Hit::CurHide(h) => if h { "hide the pointer while typing".into() } else { "keep the pointer while typing".into() },
            Hit::WindowStart(w) => format!("window {:?}", w).to_lowercase(),
            Hit::Splash(m) => format!("splash {:?}", m).to_lowercase(),
            Hit::HomeLook(l) => format!("home {:?}", l).to_lowercase(),
            Hit::OpenedBy(o) => format!("opened by others {:?}", o).to_lowercase(),
            Hit::NewTabPlace(p) => match p { NewTabPlace::Next => "a new tab goes under the current tab".into(), NewTabPlace::End => "a new tab goes at the end".into() },
            Hit::SwipeLook(l) => format!("swipe overlay {:?}", l).to_lowercase(),
            Hit::SwipeReach(r) => format!("swipe distance {r} px"),
            Hit::NewWindow(w) => format!("a new window {:?}", w).to_lowercase(),
            Hit::AskBackend(i) => format!("ask with {}", crate::ask::backends().get(i).map(|b| b.name.clone()).unwrap_or_default()),
            Hit::Phone(on) => if on { "serve this window to the phone".into() } else { "stop serving the phone".into() },
            Hit::CopyPhoneUrl => "copy the phone's address".into(),
            Hit::HomeArt(i) => format!("art · {}", crate::art::list().get(i).map(|a| a.name.clone()).unwrap_or_default()),
            Hit::AddArt => "a new art of your own".into(),
            Hit::AskArt => "asking for an art".into(),
            Hit::OpenArtFolder => "the art folder".into(),
            Hit::PlaceEdit => "location".into(),
            Hit::SkyWeather(on) => if on { "use local weather from MET Norway" } else { "keep sky weather illustrated" }.into(),
            Hit::FooterTheme(i) => format!("Pin {} to the sidebar’s Look menu", crate::themes::all().get(i).map(|t|t.name.as_str()).unwrap_or("")),
            Hit::FooterDefaults => "Reset pinned themes".into(),
            Hit::Search => "Search settings".into(),
            Hit::Preview => "Preview workspace. Escape returns to Settings.".into(),
            Hit::UiFont(f)|Hit::TermFont(f) => f.name().into(),
            Hit::UiWeight(w)|Hit::TermWeight(w) => w.name().into(),
            Hit::Then(t) => format!("start page: {}", match t {
                Then::Palette => "command palette", Then::Prompt => "home prompt", Then::HomePage => "home page", Then::Layout => "custom layout",
                Then::LastPage => "the last page", Then::Restore => "saved session", Then::Shell => "shell",
            }),
            Hit::StartupLayout(i) => format!("startup layout {}", crate::layout_file::saved().get(i).map(|(n, _)| n.as_str()).unwrap_or("missing")),
            Hit::EditHomeUrl => "edit home page address".into(),
            Hit::Atlas(a) => format!("atlas {:?}", a).to_lowercase(),
            Hit::Outside(o) => format!("links from outside {:?}", o).to_lowercase(),
            Hit::Lead(l) => match l { Lead::Terminal => "terminal first".into(), Lead::Browser => "browser first".into() },
            Hit::MeEdit(k) => match k { 0 => "your name".into(), 1 => "your face".into(), _ => "this device's name".into() },
            Hit::MeCard => "the profile card".into(),
            Hit::MeFolder => "open the profile folder".into(),
            Hit::MeForget => "start the profile over".into(),
            Hit::LoginItem(on) => if on { "start with the system".into() } else { "do not start with the system".into() },
            Hit::SoundOn(b) => format!("Agent sounds {}", if b { "on" } else { "off" }),
            Hit::Play(i) => format!("Preview {}. {}", crate::sound::EVENTS[i].1, crate::sound::EVENTS[i].2),
            Hit::SoundEvent(i, b) => format!("{} sound {}", crate::sound::EVENTS[i].1, if b { "on" } else { "off" }),
            Hit::OpacityOn(o) => format!("opacity on {:?}", o).to_lowercase(),
            Hit::ReloadAvatar => "reload avatar".into(),
            Hit::PickAvatar => "choose a picture for your profile".into(),
            Hit::OpenProfileDir => "open the profile folder".into(),
            Hit::StartOnLaunch(b) => if b { "atlas also at launch".into() } else { "atlas from the planet".into() },
            Hit::MakeDefault => "make nus the default browser".into(),
            Hit::DefaultDoc(doc) => if cfg!(windows) {
                format!("open Default Apps to choose nus for {} files", doc.label())
            } else {
                format!("make nus the default app for {} files", doc.label())
            },
            Hit::DefaultDocCheck => "check system file defaults again".into(),
            Hit::Unregister => "check current default browser".into(),
            Hit::Widevine => "fetch the Widevine module now".into(),
            Hit::LspTool(i) => self.lsp_tool_words(i).1,
            Hit::ForgetPasswords => "forget every saved password".into(),
            Hit::OpenPasswords => "open Apple Passwords".into(),
            Hit::ForgetWallet => "forget every kept card and address".into(),
            Hit::ShellOpen(i) => format!("open {}", self.profiles.get(i).map(|p| p.name.as_str()).unwrap_or("shell")),
            Hit::ShellHide(i) => format!("{} {}", if self.shell_hidden(i) { "show" } else { "hide" }, self.profiles.get(i).map(|p| p.name.as_str()).unwrap_or("shell")),
            Hit::ShellRemove(i) => format!("remove {}", self.profiles.get(i).map(|p| p.name.as_str()).unwrap_or("shell")),
            Hit::ShellGet(k) => self.shell_offers().get(k).map(|o| format!("get {}", o.shell)).unwrap_or_default(),
            Hit::ShellAdd => "add your own shell".into(),
            Hit::ShellEdit => "edit shells.json".into(),
            Hit::ShellRescan => "look for new shells".into(),
            Hit::BarStyle(b) => format!("loading bar {}", b.name()),
            Hit::BarColor(c) => format!("bar color {:?}", c).to_lowercase(),
        }
    }

    pub(crate) fn apply_setting(&mut self, hit: Hit, x: f32) {
        // Choosing another control ends capture before any navigation or search.
        if hit != Hit::HatchRecord { self.hotkey_recording = false; }
        if !matches!(hit, Hit::IconMenu | Hit::IconFace(_)) { self.studio.icon_menu = None; }
        if matches!(hit, Hit::CurShape(_) | Hit::CurColor(_) | Hit::CurBlink(_) | Hit::CurMotion(_)) {
            self.show_cursor_change(matches!(hit, Hit::CurMotion(_)));
        }
        if matches!(hit, Hit::Import(_) | Hit::SavePreset) {
            self.studio.gallery.clear_trial();
        }
        if self.settings_pane().is_some_and(|p| p.section == SEC_STARTUP) { self.start_workspace.changed(hit); }
        if self.settings_pane().is_some_and(|p| p.section == SEC_TERMINAL) { self.terminal_changed(hit); }
        let font_before = self.font_before(hit);
        match hit {
            Hit::Start(action) => { self.start_action(action); return; }
            Hit::Terminal(action) => { self.terminal_action(action); return; }
            Hit::Font(action) => self.font_action(action),
            Hit::Workspace(h) => self.apply_workspace_setting(h),
            Hit::Egg(e, on) => self.behavior.eggs.set(e, on),
            Hit::Section(k) | Hit::Tile(k) => self.open_settings_at(k, None),
            Hit::Appearance | Hit::ThemeSlot(_) | Hit::Preset(_) | Hit::ThemeShortcut(_) | Hit::MoreShortcuts |
            Hit::SystemTheme(..) | Hit::Theme(_) | Hit::ThemeVariant(_) | Hit::UseTheme | Hit::CancelTheme |
            Hit::UndoTheme => {
                self.gallery_action(hit);
                self.dirty = true;
                return;
            }
            Hit::Signal(c) => {
                self.surface.signal = c;
                if self.theme_edit.family == crate::theme_edit::Family::FromSignal {
                    self.rebuild_theme();
                }
                self.refresh_icon();
            }
            Hit::Base(b) => {
                self.surface.base = b;
                if b.is_some() && self.surface.tint == 0.0 {
                    self.surface.tint = 0.35;
                }
                self.refresh_icon();
            }
            Hit::Shell(sh) => {
                self.surface.shell = sh;
                self.layout();
            }
            Hit::Material(material) => {
                if self.surface.material != material {
                    self.surface.material = material;
                    if let Some(p) = self.settings_pane_mut() { p.scroll = 0.0; }
                }
            }
            Hit::FramePixels(pixels) => {
                self.studio.frame_pixels = pixels;
                self.dirty = true;
                return;
            }
            Hit::FrameInspect(x0, width) => {
                if let Some(kind) = hit.frame_slider(&self.surface) {
                    self.set_slider(kind, (x - x0) / width.max(1.0));
                }
            }
            Hit::DitherPattern(pattern) => self.surface.dither_pattern = pattern,
            Hit::DitherFade(fade) => self.surface.dither_fade = fade,
            Hit::GlassFinish(finish) => self.surface.glass_finish = finish,
            Hit::GlassCut(cut) => {
                self.surface.glass_cut = cut;
                if self.surface.glass_fluting == 0.0 { self.surface.glass_fluting = 0.8; }
            }
            Hit::GlassFace(face) => {
                self.surface.glass_face = face;
                if self.surface.glass_fluting == 0.0 { self.surface.glass_fluting = 0.8; }
            }
            Hit::MercuryFlow(flow) => {
                self.surface.mercury_flow = flow;
                if flow != MercuryFlow::Paused && self.surface.mercury_ripple == 0.0 {
                    self.surface.mercury_ripple = surface::Surface::default().mercury_ripple;
                }
            }
            Hit::Reaction(reaction) => self.surface.reaction = reaction,
            Hit::ReactTo(source, on) => self.surface.react_to.set(source, on),
            Hit::Slider(kind, x0, w) => self.set_slider(kind, (x - x0) / w),
            Hit::Side(side) => {
                self.sidebar_rules.side = side;
                self.sidebar_hover = false;
                self.layout();
                // The hatch keeps to the other side.
                self.hatch_settings_changed();
            }
            Hit::HoverFrom(h) => self.sidebar_rules.hover_from = h,
            Hit::SmallTabs(mode)=>{self.sidebar_rules.small_tabs=mode;self.layout();},
            Hit::Downloads => self.open_downloads(),
            Hit::DownloadRename(mode) => { self.behavior.download_rename=mode;crate::downloads::set_rename(mode); },
            Hit::DownloadDir(0) => self.pick_download_dir(),
            Hit::DownloadDir(1) => { self.behavior.download_dir.clear(); let b = self.behavior.clone(); self.apply_behavior_statics(&b); self.notice(nus_render::text::icons::FOLDER, "Downloads Folder Reset", "back to the system's folder"); }
            Hit::DownloadDir(_) => self.download_action(crate::downloads::Hit::Folder),
            Hit::DownloadAsk(on) => { self.behavior.download_ask = on; let b = self.behavior.clone(); self.apply_behavior_statics(&b); }
            Hit::DownloadDone(what) => self.behavior.download_done = what,
            Hit::WheelPx(px) => self.behavior.wheel_px = px,
            Hit::Scrollbars(s) => {
                self.behavior.scrollbars = s;
                // Hidden applies to open pages now; overlay and classic
                // are Chromium features, read when it starts.
                crate::browser::SCROLLBARS.store(s as u8, std::sync::atomic::Ordering::Relaxed);
                for tab in &self.tabs {
                    for pane in std::iter::once(&tab.left).chain(tab.right.as_ref()) {
                        if let Pane::Web(w) = pane {
                            w.tab.hide_scrollbars(s == Scrollbars::Hidden);
                        }
                    }
                }
            }
            Hit::PageZoom(pct) => { self.behavior.page_zoom = pct; let b = self.behavior.clone(); self.apply_behavior_statics(&b); self.rezoom_pages(); }
            Hit::PrivacySignal(on) => { self.behavior.privacy_signal = on; let b = self.behavior.clone(); self.apply_behavior_statics(&b); }
            Hit::Scrollback(n) => self.behavior.scrollback = n,
            Hit::ClearBrowsing(what) => self.clear_browsing(what),
            Hit::Compact(c) => {
                if self.sidebar_rules.compact != c {
                    self.toggle_compact();
                }
            }
            Hit::Fullscreen(f) => {
                self.sidebar_rules.fullscreen = f;
                self.layout();
            }
            Hit::Pin(p) => {
                self.sidebar = p;
                self.sidebar_hover = false;
                self.layout();
            }
            Hit::Links(l) => self.behavior.links = l,
            Hit::PromptUrl(p) => self.behavior.prompt_url = p,
            Hit::CloseAsks(a) => self.behavior.close_asks = a,
            Hit::DefaultProfile(i) => self.set_default_shell(i),
            Hit::ShellOpen(i) => self.new_tab(i),
            Hit::ShellHide(i) => self.toggle_shell_hidden(i),
            Hit::ShellRemove(i) => self.remove_custom_shell(i),
            Hit::ShellGet(k) => self.get_shell(k),
            Hit::ShellAdd => self.open_palette(crate::app::PaletteMode::ShellAdd),
            Hit::ShellEdit => self.open_shells_file(),
            Hit::ShellRescan => self.rescan_shells(),
            Hit::ReloadRules => {
                self.rules.reload();
                self.refresh_rules_folders();
            }
            Hit::OpenRules => {
                let path = self.rules.path.to_string_lossy().to_string();
                let cmd = if cfg!(target_os = "windows") {
                    format!("start \"\" \"{path}\"")
                } else if cfg!(target_os = "macos") {
                    format!("open \"{path}\"")
                } else {
                    format!("xdg-open \"{path}\"")
                };
                self.run_in_shell(&cmd);
            }
            Hit::ResetRules => {
                let _ = std::fs::write(&self.rules.path, surface::DEFAULT_RULES);
                self.rules.reload();
                self.refresh_rules_folders();
            }
            Hit::Back => {
                self.studio.gallery = Default::default();
                self.glide_stop(crate::scrolling::Glider::Settings(0));
                if let Some(s) = self.settings_pane_mut() {
                    s.drill = false;
                    s.scroll = 0.0;
                }
            }
            Hit::ForgetPasswords => self.ask_forget_passwords(),
            Hit::OpenPasswords => self.open_passwords(),
            Hit::ForgetWallet => self.ask_forget_wallet(),
            Hit::LspTool(i) => {
                if let Some((id, _)) = LSP_TOOLS.get(i) {
                    self.bundle_toggle(id);
                }
            }
            Hit::Widevine => {
                crate::browser_runtime::ensure();
                crate::widevine::fetch();
                self.notice(icons::DOWNLOAD, "Widevine", "asked Chromium for the protected-content module");
            }
            Hit::DefaultDoc(doc) => crate::default_browser::files::request(doc),
            Hit::DefaultDocCheck => crate::default_browser::files::refresh(),
            Hit::MakeDefault => {
                crate::default_browser::request();
                self.register_note = crate::default_browser::status().1;
            },
            Hit::Unregister => {
                // Existing internal tag now means Check Again; no deletion.
                self.refresh_register_note();
            }
            Hit::ApplyBlueprint => self.apply_blueprint_terminal(),
            Hit::SavePreset => {
                if let Ok(name) = crate::themes::save_copy(self.current_theme(&self.preset_name)) {
                    self.preset_name = name;
                    self.behavior.follow_os_theme = false;
                } else {
                    self.notice(icons::WARNING, "Couldn’t save theme", "Check write access to profile/themes and available space.");
                }
            }
            Hit::OpenPresets => {
                let dir = std::env::current_dir().unwrap_or_default().join("profile").join("surfaces");
                let _ = std::fs::create_dir_all(&dir);
                let cmd = if cfg!(target_os = "windows") {
                    format!("start \"\" \"{}\"", dir.display())
                } else if cfg!(target_os = "macos") {
                    format!("open \"{}\"", dir.display())
                } else {
                    format!("xdg-open \"{}\"", dir.display())
                };
                self.run_in_shell(&cmd);
            }
            Hit::StopSel(i) => {
                self.stop_sel = i;
                self.tok_sel = TokSel::Stop(i);
            }
            Hit::StopAdd => {
                if self.surface.stops.len() < 4 {
                    let ink = self.theme.ink;
                    let mut stops = self.surface.ramp(ink);
                    let last = *stops.last().unwrap();
                    stops.push(surface::rotate_hue(last, 0.12));
                    self.surface.stops = stops;
                    self.stop_sel = self.surface.stops.len() - 1;
                    self.tok_sel = TokSel::Stop(self.stop_sel);
                }
            }
            Hit::StopRemove => {
                if self.surface.stops.len() > 2 {
                    self.surface.stops.pop();
                    self.stop_sel = self.stop_sel.min(self.surface.stops.len() - 1);
                } else {
                    self.surface.stops.clear();
                    self.stop_sel = 0;
                }
                self.tok_sel = TokSel::Stop(self.stop_sel);
            }
            Hit::StopColor(c) => {
                let ink = self.theme.ink;
                if self.surface.stops.len() < 2 {
                    self.surface.stops = self.surface.ramp(ink);
                }
                let i = self.stop_sel.min(self.surface.stops.len() - 1);
                self.surface.stops[i] = c;
            }
            Hit::TokPaper(c) => {
                let mode = self.theme.mode;
                self.theme_edit.edit_mut(mode).paper = Some(c);
                self.rebuild_theme();
            }
            Hit::TokInk(c) => {
                let mode = self.theme.mode;
                self.theme_edit.edit_mut(mode).ink = Some(c);
                self.rebuild_theme();
            }
            Hit::TokPage(c) => {
                let mode = self.theme.mode;
                self.theme_edit.edit_mut(mode).page = Some(c);
                self.rebuild_theme();
            }
            Hit::TokCaret(c) => {
                let mode = self.theme.mode;
                self.theme_edit.edit_mut(mode).caret = c;
                self.rebuild_theme();
            }
            Hit::TokSelection(c) => {
                let mode = self.theme.mode;
                self.theme_edit.edit_mut(mode).selection = c;
                self.rebuild_theme();
            }
            Hit::TokReset => {
                let mode = self.theme.mode;
                *self.theme_edit.edit_mut(mode) = Default::default();
                self.theme_edit.family = crate::theme_edit::Family::Broadsheet;
                self.theme_edit.saturation = 1.0;
                self.rebuild_theme();
            }
            Hit::AnsiSel(i) => self.ansi_sel = i.min(15),
            Hit::AnsiSet(c) => {
                let mode = self.theme.mode;
                let current: [Color; 16] = std::array::from_fn(|i| crate::theme_edit::from_rgb(self.theme.ansi[i]));
                let e = self.theme_edit.edit_mut(mode);
                let mut a = e.ansi.unwrap_or(current);
                a[self.ansi_sel.min(15)] = c;
                e.ansi = Some(a);
                self.theme_edit.family = crate::theme_edit::Family::Imported;
                self.rebuild_theme();
            }
            Hit::Family(f) => {
                self.theme_edit.family = f;
                if f == crate::theme_edit::Family::Broadsheet {
                    let mode = self.theme.mode;
                    self.theme_edit.edit_mut(mode).ansi = None;
                }
                self.rebuild_theme();
            }
            Hit::Import(k) => {
                if let Some(t) = crate::theme_edit::imports().get(k) {
                    let mode = self.theme.mode;
                    let e = self.theme_edit.edit_mut(mode);
                    e.ansi = t.ansi;
                    if let Some(p) = t.paper {
                        e.paper = Some(p);
                    }
                    if let Some(i) = t.ink {
                        e.ink = Some(i);
                    }
                    self.theme_edit.family = crate::theme_edit::Family::Imported;
                    self.rebuild_theme();
                }
            }
            Hit::Starter(k) => self.rules.write_starter(k),
            Hit::LookTab(k) => {
                self.leave_font_picker();
                self.glide_stop(crate::scrolling::Glider::Settings(0));
                self.studio.gallery = Default::default();
                self.look_tab = k;
                if let Some(s) = self.settings_pane_mut() {
                    s.scroll = 0.0;
                }
            }
            Hit::TokSel(t) => {
                self.tok_sel = t;
                match t {
                    TokSel::Stop(i) => self.stop_sel = i,
                    TokSel::Ansi(i) => self.ansi_sel = i,
                    _ => {}
                }
            }
            Hit::TokSet(c) => self.set_tok(c),
            Hit::ShellInt(b) => self.behavior.shell_integration = b,
            Hit::Welcome => self.open_welcome(),
            Hit::PinDisplay(mode) => self.sidebar_rules.pin_display = mode,
            Hit::Report(kind) => self.run(crate::app::Action::Report(kind)),
            Hit::AppIcon(choice) | Hit::IconFace(choice) => self.choose_icon(choice),
            Hit::IconMenu => {
                self.studio.icon_menu = self.studio.icon_menu.is_none().then(||self.standard_icon());
                self.studio.reveal_icon_menu = self.studio.icon_menu.is_some();
                self.dirty = true;
            }
            Hit::IconKit => self.run(crate::app::Action::NewBrowser(crate::app_icon::KIT_URL.into())),
            Hit::Mercury => self.claim_mercury(),
            Hit::CopySupportDetails => {
                match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(crate::support::details())) {
                    Ok(()) => self.notice(nus_render::text::icons::COPY, "Copied", "support details · review them before sharing"),
                    Err(_) => self.notice_problem("Could Not Use Clipboard", ""),
                }
            }
            Hit::RecoverPrevious => self.recover_previous_version(),
            Hit::UpdateDetails(k)=>if let Some(on)=self.update_details.get_mut(k as usize){*on=!*on;},
            Hit::UpdateCheck=>crate::updates::check(),
            Hit::UpdateInstall=>crate::updates::confirm(true),
            Hit::UpdateCancel=>crate::updates::confirm(false),
            Hit::UpdateChecks(on)=>self.behavior.update_checks=on,
            Hit::ProfileSeparate(own)=>{
                match crate::install::set_separate(own) {
                    Ok(()) => self.notice(icons::RELOAD, "Restart To Switch", if own { "this copy keeps a profile of its own from its next launch" } else { "this copy shares the channel's profile from its next launch" }),
                    Err(e) => self.notice_problem("Could Not Change Profile", e.to_string()),
                }
            },
            Hit::ProfileFolder=>if let Some(p)=crate::install::placement(){crate::downloads::reveal(&p.channel_root,false);},
            Hit::UpdateConfirm=>self.install_update(),
            Hit::Block(b) => {
                self.behavior.block_content = b;
                crate::browser::BLOCKING.store(b, std::sync::atomic::Ordering::Relaxed);
            }
            Hit::StatusStyle(s) => self.behavior.status = s,
            Hit::SleepAfter(n) => self.behavior.sleep_after_min = n,
            Hit::ArchiveAfter(n) => self.behavior.archive_after_h = n,
            Hit::Highlight(b) => self.behavior.highlight = b,
            Hit::CopyOnSelect(b) => self.behavior.copy_on_select = b,
            Hit::PaneControls(c) => self.behavior.pane_controls = c,
            Hit::ScrollEasing(e) => self.behavior.scroll_easing = e,
            Hit::WheelLines(n) => self.behavior.wheel_lines = n,
            Hit::PageSmooth(b) => {
                self.behavior.page_smooth_scroll = b;
                self.notice(nus_render::text::icons::RELOAD, "Restart To Apply", "page scrolling changes after you restart nus");
            }
            Hit::PaneDivider(b) => self.behavior.pane_divider = b,
            Hit::MiddlePaste(b) => self.behavior.middle_paste = b,
            Hit::Osc52(o) => self.behavior.osc52 = o,
            Hit::Predict(b) => self.behavior.predict = b,
            Hit::PromptLsp(m) => self.behavior.prompt_lsp = m,
            Hit::FormatOnSave(b) => self.behavior.format_on_save = b,
            Hit::Blocks(b) => self.behavior.blocks = b,
            Hit::Journal(b) => self.behavior.journal = b,
            Hit::JournalKeep(n) => self.behavior.journal_keep = n,
            Hit::CutOffMode(m) => self.behavior.cutoff = m,
            Hit::PortsRemember(b) => self.behavior.ports_remember = b,
            Hit::KeepAlive(k) => self.behavior.keep_alive = k,
            Hit::Hands(h) => self.behavior.hands = h,
            Hit::Replay(k) => {
                if self.behavior.replay != k {
                    self.recorder = k.days().and_then(crate::replay::Recorder::new);
                    self.behavior.replay = if k.days().is_some() && self.recorder.is_none() { ReplayKeep::Off } else { k };
                    if k.days().is_some() && self.recorder.is_none() { self.notice_problem("Could Not Start Recording", "check that the profile folder is writable"); }
                }
            },
            Hit::ClickToSource(b) => self.behavior.click_to_source = b,
            Hit::PipBand(b) => self.behavior.pip_band = b,
            Hit::PipPolicy(e,b) => self.behavior.pip_policy.set(e,b),
            Hit::Viewer(v) => {self.behavior.viewers.set(v);self.sync_viewer_preferences(true);},
            Hit::PipProgress(b) => self.behavior.pip_progress = b,
            Hit::LinkClick(l) => self.behavior.link_click = l,
            Hit::Remember(b) => {
                self.behavior.remember = b;
                if !b {
                    let _ = std::fs::remove_file(std::env::current_dir().unwrap_or_default().join("profile").join("session.json"));
                    self.last_session = None;
                }
            }
            Hit::SetLaunchTabs => {
                self.save_start_layout();
            }
            Hit::ClearLaunchTabs => {
                let _ = std::fs::remove_file(std::env::current_dir().unwrap_or_default().join("profile").join("layouts").join("launch.nus.luau"));
                if self.behavior.then == Then::Layout && self.behavior.then_layout == "launch" {
                    self.behavior.then = Then::Prompt;
                    self.behavior.then_layout.clear();
                }
            }
            Hit::HandsSubmit(b) => self.behavior.hands_confirm_submit = b,
            Hit::HandsForget => self.behavior.hands_hosts.clear(),
            Hit::FoldOver(n) => self.behavior.fold_over = n,
            Hit::ProgressSidebar(b) => self.behavior.progress_sidebar = b,
            Hit::Ledger(b) => self.behavior.ledger = b,
            Hit::TabState(b) => self.behavior.tab_state = b,
            Hit::ProgressTaskbar(b) => self.behavior.progress_taskbar = b,
            Hit::AskCtx(crate::askctx::Ctx::Page | crate::askctx::Ctx::Tabs) => return,
            Hit::AskCtx(c) => {
                let k = c.key().to_string();
                if let Some(i) = self.behavior.ask_ctx.iter().position(|x| *x == k) {
                    self.behavior.ask_ctx.remove(i);
                } else {
                    self.behavior.ask_ctx.push(k);
                }
            }
            Hit::SshIntegration(b) => self.behavior.ssh_integration = b,
            Hit::Selvedge(b) => self.behavior.selvedge = b,
            Hit::ForgeGit(b) => match crate::forge::load() {
                Some(f) => match crate::forge::set_git_uses(&f.host, b) {
                    Ok(()) => self.behavior.forge_git = b,
                    Err(e) => self.toast_problem("Git Wasn't Changed", e, None),
                },
                None => self.behavior.forge_git = false,
            },
            Hit::TidyEvery(e) => self.behavior.tidy_every = e,
            Hit::Dedupe(b) => self.behavior.dedupe = b,
            Hit::ShellColours(c) => self.behavior.shell_colours = c,
            Hit::ShellTint(t) => {
                self.behavior.shell_tint = t;
                self.recolor_shells();
            }
            Hit::Grade(g) => self.behavior.grade = g,
            Hit::Truecolour(t) => self.behavior.truecolour = t,
            Hit::MeEdit(k) => self.open_me_card_at(match k { 0 => crate::me::Step::Name, 1 => crate::me::Step::Face, _ => crate::me::Step::Device }),
            Hit::MeCard => self.open_me_card(),
            Hit::MeFolder => {
                let dir = std::env::current_dir().unwrap_or_default().join("profile");
                let cmd = if cfg!(target_os = "windows") {
                    format!("start \"\" \"{}\"", dir.display())
                } else if cfg!(target_os = "macos") {
                    format!("open \"{}\"", dir.display())
                } else {
                    format!("xdg-open \"{}\"", dir.display())
                };
                self.run_in_shell(&cmd);
            }
            Hit::MeForget => {
                crate::me::Me::forget();
                self.me = None;
                self.user_name = self.me_name();
                self.open_me_card();
            }
            Hit::SyncTool(tool) => self.sync_tool(tool),
            Hit::SyncPersonal(on) => self.behavior.sync_personal=on,
            Hit::SyncSnapshots(on) => { self.behavior.sync_snapshots=on; self.sync.last_snapshot=None; }
            Hit::SyncSession(b) => self.behavior.sync_session = b,
            Hit::SyncNotes(on) => {
                if let Err(error) = crate::syncui::set_notes_enabled(on) {
                    self.notice_problem("Could Not Change Notes Sync", error);
                    return;
                }
                if on && self.sync_ready() { self.sync_now(); }
            }
            Hit::SyncEvery(n) => self.behavior.sync_every_min = n,
            Hit::SyncAtQuit(b) => self.behavior.sync_at_quit = b,
            Hit::SyncForget => self.sync_tool(SyncTool::Forget),
            Hit::SyncNow => self.sync_now(),
            Hit::SyncKey => self.run(crate::app::Action::SyncKey),
            Hit::SyncEdit(k) => self.open_me_card_at(match k {0=>crate::me::Step::Folder,1=>crate::me::Step::Forge,_=>crate::me::Step::Sync}),
            Hit::MeWalk(k) => self.open_me_card_at(match k {0 if self.behavior.sync_folder.is_empty() && self.behavior.sync_git.is_empty()=>crate::me::Step::Hello,0=>crate::me::Step::Sync,2=>crate::me::Step::Import,_=>crate::me::Step::Forge}),
            Hit::ForgeForget => {
                if let Err(e) = self.sign_out_sync() { self.notice_problem("Could not sign out", e); return; }
                self.notice(nus_render::text::icons::GITHUB, "Forge Forgotten", "the repo is still yours to delete");
            }
            Hit::ForgetMemory => {
                let _ = crate::protected_state::write(&std::env::current_dir().unwrap_or_default().join("profile").join("memory.md"), b"");
            }
            Hit::PortsGrouping(g) => self.behavior.ports_grouping = g,
            Hit::PortsOpen(o) => self.behavior.ports_open = o,
            Hit::PortsPoll(n) => self.behavior.ports_poll = n,
            Hit::PortsToast(b) => self.behavior.ports_toast = b,
            Hit::GithubNotices(b) => self.behavior.github_notices = b,
            Hit::PortsShow(k, b) => match k {
                0 => self.behavior.ports_show_system = b,
                1 => self.behavior.ports_show_udp = b,
                2 => self.behavior.ports_show_connections = b,
                _ => self.behavior.ports_show_docker = b,
            },
            Hit::PortsKill(k) => self.behavior.ports_kill_confirm = k,
            Hit::PortsProbe(b) => {
                self.behavior.ports_probe = b;
                if let Ok(mut wants) = self.board.wants.lock() { wants.set_probe(b); }
            }
            Hit::PortsTunnel(t) => self.behavior.ports_tunnel = t,
            Hit::PortsHidden => self.behavior.ports_hidden = default_hidden_processes(),
            Hit::HatchLook(l) => {
                self.behavior.hatch_look = l;
                self.hatch_settings_changed();
            }
            Hit::MenuEnabled(b)=>self.behavior.menu_drawer.enabled=b,
            Hit::MenuSignal(style)=>self.behavior.menu_drawer.signal=style,
            Hit::MenuDensity(module,density)=>self.behavior.menu_drawer.set_density(module,density),
            Hit::MenuMove(module,down)=>self.behavior.menu_drawer.move_section(module,down),
            Hit::MenuNames(b)=>self.behavior.menu_drawer.names=b,
            Hit::MenuRecent(b)=>self.behavior.menu_drawer.recent=b,
            Hit::MenuPreview=>self.toggle_menu_drawer(None),
            Hit::HatchHotkey(c) => {
                self.behavior.hatch_hotkey = c;
                self.hatch_settings_changed();
            }
            Hit::HatchRecord => {
                self.hotkey_recording = !self.hotkey_recording;
            }
            Hit::HatchSize(n) => {
                self.behavior.hatch_size = n;
                self.hatch_settings_changed();
            }
            Hit::HatchMonitor(m) => { self.behavior.hatch_monitor = m; self.hatch_settings_changed(); },
            Hit::HatchAutohide(b) => self.behavior.hatch_autohide = b,
            Hit::HatchStatus(b) => self.behavior.hatch_status = b,
            Hit::HatchNotify(b) => { self.behavior.hatch_notify = b; if !b { self.hatch_state.completion = None; } },
            Hit::HatchBackground(b) => self.behavior.hatch_background = b,
            Hit::HatchDim(b) => { self.behavior.hatch_dim = b; self.hatch_settings_changed(); },
            Hit::HatchSpaces(s) => self.behavior.hatch_spaces = s,
            Hit::HdrStyle(s) => {
                self.header.style = s;
            }
            Hit::HdrMasthead(b) => self.header.masthead = b,
            Hit::HdrDateline(b) => self.header.dateline = b,
            Hit::HdrButton(b) => self.header.header_button = b,
            Hit::HdrNextRow(b) => self.header.next_row = b,
            Hit::HdrName(b) => self.header.show_name = b,
            Hit::HdrCaret(b) => self.header.kinds_caret = b,
            Hit::HdrRailHover(b) => self.header.rail_hover = b,
            Hit::HdrFlash(b) => self.header.flash = b,
            Hit::CurShape(s) => self.cursor.shape = s,
            Hit::CurBlink(b) => self.cursor.blink = b,
            Hit::CurColor(c) => self.cursor.color = c,
            Hit::CurMotion(m) => self.cursor.motion = m,
            Hit::CursorSample => return self.move_cursor_sample(self.studio.cursor.terminal.column_at(x)),
            Hit::CursorFocus(on) => return self.set_cursor_focus(on),
            Hit::CurHollow(h) => {
                self.cursor.hollow_unfocused = h;
                self.set_cursor_focus(false);
            }
            Hit::CurHide(h) => self.cursor.hide_while_typing = h,
            Hit::OpenThemes => {
                let dir = crate::theme_edit::themes_dir();
                let _ = std::fs::create_dir_all(&dir);
                let cmd = if cfg!(target_os = "windows") {
                    format!("start \"\" \"{}\"", dir.display())
                } else if cfg!(target_os = "macos") {
                    format!("open \"{}\"", dir.display())
                } else {
                    format!("xdg-open \"{}\"", dir.display())
                };
                self.run_in_shell(&cmd);
            }
            Hit::WindowStart(w) => self.behavior.window_start = w,
            Hit::Splash(m) => self.behavior.splash = m,
            Hit::HomeLook(l) => self.behavior.home_look = l,
            Hit::OpenedBy(o) => self.behavior.opened_by_others = o,
            Hit::NewTabPlace(p) => self.behavior.new_tab_place = p,
            Hit::SwipeLook(l) => self.behavior.swipe_look = l,
            Hit::SwipeReach(r) => self.behavior.swipe_reach = r,
            Hit::NewWindow(w) => self.behavior.new_window = w,
            Hit::AskBackend(i) => {
                if let Some(b) = crate::ask::backends().get(i) {
                    self.set_ask_destination(b.name.clone());
                }
            }
            Hit::Phone(on) => {
                self.behavior.phone = on;
                if on {
                    self.phone_on();
                    self.behavior.phone = crate::phone::current().is_some();
                } else {
                    crate::phone::stop();
                    self.notice(nus_render::text::icons::BROADCAST, "Phone Access Stopped", "the old address no longer works");
                }
            }
            Hit::CopyPhoneUrl => {
                if let Some(p) = crate::phone::current() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(p.url());
                    }
                    self.toast(icons::COPY, "Copied", p.url(), None);
                }
            }
            Hit::HomeArt(i) => {
                if let Some(key) = self.start_workspace.art_key(i) {
                    self.behavior.home_look = HomeLook::Art;
                    self.behavior.home_art = key;
                }
            }
            Hit::AddArt => self.add_art(),
            Hit::AskArt => self.ask_for_art(),
            Hit::OpenArtFolder => crate::art::open_dir(),
            Hit::PlaceEdit => self.open_palette(crate::app::PaletteMode::Place),
            Hit::SkyWeather(on) => {
                self.behavior.sky_weather = on;
                if !on { crate::weather::revoke(); }
            }
            Hit::FooterTheme(i) => {
                self.studio.gallery.footer_start = 0;
                if let Some(theme) = crate::themes::all().get(i) {
                    let mut names = self.footer_theme_names();
                    if let Some(at) = names.iter().position(|name| name == &theme.name) { names.remove(at); }
                    else { names.push(theme.name.clone()); }
                    self.behavior.footer_themes = Some(names);
                    self.look_scroll = 0.0;
                }
            }
            Hit::Preview => self.settings_preview = Some(crate::live::Preview::Accessible),
            Hit::Search => self.open_palette(crate::app::PaletteMode::Settings),
            Hit::FooterDefaults => { self.studio.gallery.footer_start = 0; self.behavior.footer_themes = None; self.look_scroll = 0.0; }
            Hit::UiFont(f) => {self.behavior.typography.system[0].clear();self.behavior.ui_font=f;self.apply_fonts();}
            Hit::UiWeight(w) => {self.behavior.ui_weight=w;self.apply_fonts();}
            Hit::TermFont(f) => {self.behavior.typography.system[1].clear();self.behavior.term_font=f;self.apply_fonts();}
            Hit::TermWeight(w) => {self.behavior.term_weight=w;self.apply_fonts();}

            Hit::Then(t) => self.behavior.then = t,
            Hit::StartupLayout(i) => {
                if let Some(name) = self.start_workspace.layout_name(i) {
                    self.behavior.then_layout = name;
                    self.behavior.then = Then::Layout;
                }
            }
            Hit::EditHomeUrl => {
                self.open_palette(crate::app::PaletteMode::Go);
                if let Some((_, input)) = self.palette.as_mut() {
                    *input = format!("home {}", self.behavior.home_url);
                }
            }
            Hit::Atlas(a) => {
                self.behavior.atlas = a;
                self.behavior.start_on_launch = a != AtlasMode::Planet;
            }
            Hit::Outside(o) => self.behavior.outside = o,
            Hit::Lead(l) => {
                self.behavior.lead = l;
                // Picked, not merely loaded: the two settings that follow from it.
                self.behavior.outside = match l {
                    Lead::Terminal => Outside::Little,
                    Lead::Browser => Outside::NewTab,
                };
            }
            Hit::LoginItem(on) => {
                self.login_note = match crate::little::login_item(on) {
                    Ok(()) => if on { "registered · nus starts with the system".into() } else { "removed".into() },
                    Err(e) => e,
                };
            }
            Hit::SoundOn(b) => self.sound.set_enabled(b),
            Hit::Play(i) => self.sound.preview(i),
            Hit::SoundEvent(i, b) => self.sound.set_listens(i, b),
            Hit::OpacityOn(o) => self.surface.opacity_on = o,
            Hit::ReloadAvatar => self.load_avatar(),
            Hit::PickAvatar => self.pick_avatar(),
            Hit::OpenProfileDir => {
                let dir = std::env::current_dir().unwrap_or_default().join("profile");
                let cmd = if cfg!(target_os = "windows") {
                    format!("start \"\" \"{}\"", dir.display())
                } else if cfg!(target_os = "macos") {
                    format!("open \"{}\"", dir.display())
                } else {
                    format!("xdg-open \"{}\"", dir.display())
                };
                self.run_in_shell(&cmd);
            }
            Hit::StartOnLaunch(b) => self.behavior.start_on_launch = b,
            Hit::Reduce(r) => self.motion.reduce = r,
            Hit::BarStyle(b) => self.load_bar.style = b,
            Hit::BarColor(c) => self.load_bar.color = c,
        }
        if let Some(snapshot)=font_before {self.remember_fonts(snapshot);}
        // A preference can change row heights, hit targets and pane geometry.
        // Recompute them for every input path, including accessibility.
        self.layout();
        self.dirty = true;
    }

    fn active_token(&self) -> TokSel {
        if self.look_tab == LOOK_SURFACE { self.frame_token() } else { self.colors_token() }
    }

    fn colors_token(&self) -> TokSel {
        match self.tok_sel {
            TokSel::Stop(i) if i >= self.surface.ramp(self.theme.ink).len() => TokSel::Signal,
            token => token,
        }
    }

    /// The colour of the token the picker is on.
    pub(crate) fn tok_color(&self) -> Color {
        self.token_color(self.active_token())
    }

    fn token_color(&self, token: TokSel) -> Color {
        let ink = self.theme.ink;
        // The tokens as the user set them, before they were made legible on
        // the tinted paper; editing the drawn ones would tint twice.
        let own = self.theme_edit.build(self.theme.mode, self.surface.signal);
        match token {
            TokSel::Signal => self.surface.signal,
            TokSel::Stop(i) => self.surface.ramp(ink).get(i).copied().unwrap_or(self.surface.signal),
            TokSel::Paper => own.paper,
            TokSel::Ink => own.ink,
            TokSel::Page => own.page,
            TokSel::Caret => own.caret,
            TokSel::Selection => nus_render::Theme::with_alpha(own.selection, 1.0),
            TokSel::Ansi(i) => crate::theme_edit::from_rgb(own.ansi[i.min(15)]),
        }
    }

    /// Set the token the picker is on.
    pub(crate) fn set_tok(&mut self, c: Color) {
        self.tok_sel = self.active_token();
        let hit = match self.tok_sel {
            TokSel::Signal => Hit::Signal(c),
            TokSel::Stop(i) => {
                self.stop_sel = i;
                Hit::StopColor(c)
            }
            TokSel::Paper => Hit::TokPaper(c),
            TokSel::Ink => Hit::TokInk(c),
            TokSel::Page => Hit::TokPage(c),
            TokSel::Caret => Hit::TokCaret(Some(c)),
            TokSel::Selection => Hit::TokSelection(Some(c)),
            TokSel::Ansi(i) => {
                self.ansi_sel = i;
                Hit::AnsiSet(c)
            }
        };
        self.apply_setting(hit, 0.0);
    }

    /// A neobrutal tile: hard offset shadow, 2px ink outline, the colour
    /// inside; lifts on hover; a double ring when selected. None = a
    /// dashed "nothing here" tile.
    fn draw_tile(&mut self, scene: &mut Scene, r: Rect, color: Option<Color>, on: bool, key: u64) {
        let t = self.theme.clone();
        let ink = t.ink;
        let (mx, my) = self.mouse;
        let hot = r.contains(mx, my) && scene.clip().is_none_or(|clip| clip.contains(mx, my));
        let dur = self.motion.dur(120.0);
        let h = self.hovers.entry(key).or_insert_with(|| Hover { alpha: Anim::at(0.0), pulse: Anim::at(1.0), hot: false, since: crate::clock::now() });
        if hot != h.hot {
            h.hot = hot;
            h.alpha.go(if hot { 1.0 } else { 0.0 }, dur);
        }
        let a = h.alpha.value();
        if h.alpha.active() {
            self.dirty = true;
        }
        let lift = self.px(2.0) * a;
        let off = self.px(4.0) + lift;
        let tile = Rect::new(r.x - lift, r.y - lift, r.w, r.h);
        let sw = self.px(m::STRUCTURE);
        scene.rect(Rect::new(tile.x + off, tile.y + off, tile.w, tile.h), ink);
        match color {
            Some(c) => scene.rect(tile, c),
            None => {
                scene.rect(tile, t.paper);
                scene.push(nus_render::Instance::hazard(tile, self.px(1.0), fade(ink, 0.35), [0.0, 0.0, 0.0, 0.0], self.px(8.0)));
            }
        }
        scene.outline(tile, sw, ink);
        if on {
            // Double ring: paper inside the ink.
            let inner = Rect::new(tile.x + sw, tile.y + sw, tile.w - 2.0 * sw, tile.h - 2.0 * sw);
            scene.outline(inner, sw, t.paper);
            let inner2 = Rect::new(inner.x + sw, inner.y + sw, inner.w - 2.0 * sw, inner.h - 2.0 * sw);
            scene.outline(inner2, sw, ink);
        }
    }

    /// A preset card: the ramp as its face, the signal as a chip, the name
    /// set in Newsreader; hard shadow, ink outline.
    #[allow(clippy::too_many_arguments)]
    /// An art's card: the art itself, small and alive, a paper strip with its name, its line beneath.
    /// A picture card: a small drawing of what the option does, its name,
    /// and a plain line saying what you get. The same neobrutal card as
    /// the theme chips — outline, hard shadow, the signal under the one
    /// that's on.
    fn draw_pic_card(&mut self, scene: &mut Scene, r: Rect, name: &str, caption: &str, pic: Pic, on: bool, hit: Hit) {
        let t = self.theme.clone();
        let ink = t.ink;
        let hk = hover_key(&format!("piccard:{hit:?}"), 0);
        let (mx, my) = self.mouse;
        let hot = Rect::new(r.x, r.y, r.w + self.px(6.0), r.h + self.px(50.0)).contains(mx, my) && scene.clip().is_none_or(|clip| clip.contains(mx, my));
        let dur = self.motion.dur(140.0);
        let h = self.hovers.entry(hk).or_insert_with(|| Hover { alpha: Anim::at(0.0), pulse: Anim::at(1.0), hot: false, since: crate::clock::now() });
        if hot != h.hot {
            h.hot = hot;
            h.alpha.go(if hot { 1.0 } else { 0.0 }, dur);
        }
        let a = h.alpha.value();
        if h.alpha.active() {
            self.dirty = true;
        }
        let lift = self.px(3.0) * a;
        let off = self.px(5.0) + lift;
        let card = Rect::new(r.x - lift, r.y - lift, r.w, r.h);
        scene.rect(Rect::new(card.x + off, card.y + off, card.w, card.h), if on { self.surface.signal } else { ink });
        scene.rect(card, t.paper);
        let pad = self.px(12.0);
        self.draw_pic(scene, Rect::new(card.x + pad, card.y + pad, card.w - pad * 2.0, card.h - pad * 2.0), pic);
        scene.outline(card, self.px(m::STRUCTURE), ink);
        if on {
            let badge = Rect::new(card.right() - self.px(22.0), card.y, self.px(22.0), self.px(22.0));
            scene.rect(badge, ink);
            self.fonts.draw_icon(scene, icons::CHECK, self.px(14.0), badge.x + self.px(4.0), badge.y + self.px(4.0), t.paper);
        }
        let label = self.label();
        let dim = Style { color: t.dim, ..label };
        let nm = self.fit(label, name, r.w + self.px(6.0));
        self.fonts.draw(scene, Style { color: ink, ..label }, r.x, r.y + r.h + self.px(18.0), &nm);
        let lines = crate::reader::wrap(&self.fonts, dim, caption, r.w + self.px(6.0));
        let mut cy = r.y + r.h + self.px(31.0);
        for l in lines.into_iter().take(2) {
            self.fonts.draw(scene, dim, r.x, cy, &l);
            cy += self.px(12.0);
        }
    }

    /// The drawing inside a picture card: windows, pages, shells and the
    /// icon, at a size where the shape is the whole message.
    pub(crate) fn draw_pic(&mut self, scene: &mut Scene, r: Rect, pic: Pic) {
        // Drawn by the real thing where it can be (real_pics.rs).
        if let Pic::Setting(h) = pic {
            if self.draw_real_pic(scene, r, h) {
                return;
            }
        }
        let t = self.theme.clone();
        let ink = t.ink;
        let sig = self.surface.signal;
        let hair = self.px(m::HAIRLINE).max(1.0);
        let edge = self.px(1.5).max(1.0);
        let faint = fade(ink, 0.28);
        let mid = fade(ink, 0.5);
        // A window: its frame, and the rule under its tab bar.
        let frame = |scene: &mut Scene, w: Rect, bar: bool, c: Color| {
            scene.outline(w, edge, c);
            if bar {
                scene.hline(w.x, w.y + (w.h * 0.22).round(), w.w, hair, c);
            }
        };
        // Lines of text: n of them, from a fraction of the way down.
        let text = |scene: &mut Scene, w: Rect, from: f32, n: usize, c: Color| {
            let step = self.px(7.0);
            let widths = [0.62f32, 0.84, 0.46, 0.72];
            for i in 0..n {
                let y = w.y + w.h * from + i as f32 * step;
                scene.hline(w.x + self.px(7.0), y, (w.w - self.px(14.0)) * widths[i % 4], hair * 2.0, c);
            }
        };
        // A shell's body: ink, with paper lines and a caret waiting.
        let shell = |scene: &mut Scene, b: Rect| {
            scene.rect(b, ink);
            let step = self.px(7.0);
            for (i, f) in [0.6f32, 0.4, 0.75].iter().enumerate() {
                let y = b.y + self.px(9.0) + i as f32 * step;
                scene.hline(b.x + self.px(7.0), y, (b.w - self.px(14.0)) * f, hair * 2.0, fade(t.paper, 0.75));
            }
            scene.rect(Rect::new(b.x + self.px(7.0), b.y + self.px(9.0) + step * 3.0 - self.px(4.0), self.px(5.0), self.px(6.0)), sig);
        };
        // The prompt: one line across the middle, with the caret at its head.
        let prompt = |app: &Self, scene: &mut Scene, b: Rect, rows: bool| {
            let y = (b.y + b.h * 0.46).round();
            let x = b.x + b.w * 0.16;
            let w = b.w * 0.68;
            scene.hline(x, y, w, hair * 2.0, mid);
            scene.rect(Rect::new(x, y - app.px(7.0), app.px(4.0), app.px(8.0)), sig);
            if rows {
                for i in 0..2 {
                    scene.hline(x, y + app.px(10.0) + i as f32 * app.px(7.0), w * if i == 0 { 0.8 } else { 0.55 }, hair, faint);
                }
            }
        };
        // A page: its masthead, a picture, and prose.
        let page = |scene: &mut Scene, b: Rect| {
            scene.rect(Rect::new(b.x + self.px(7.0), b.y + self.px(7.0), (b.w - self.px(14.0)) * 0.5, self.px(6.0)), ink);
            scene.rect(Rect::new(b.x + self.px(7.0), b.y + self.px(18.0), (b.w - self.px(14.0)) * 0.38, b.h - self.px(25.0)), faint);
            let x = b.x + self.px(7.0) + (b.w - self.px(14.0)) * 0.44;
            let w = (b.w - self.px(14.0)) * 0.56;
            for i in 0..4 {
                scene.hline(x, b.y + self.px(22.0) + i as f32 * self.px(7.0), w * [0.94f32, 0.8, 0.9, 0.5][i], hair * 2.0, mid);
            }
        };
        // The app icon at a moment of its draw-in.
        let icon = |app: &mut Self, scene: &mut Scene, b: Rect, progress: f32, alpha: f32| {
            let size = (b.w.min(b.h).round() as u32).clamp(32, 512);
            let bind = app.pic_icon(size, progress);
            let d = b.w.min(b.h);
            let rect = Rect::new((b.x + (b.w - d) / 2.0).round(), (b.y + (b.h - d) / 2.0).round(), d, d);
            let outer = scene.clip();
            let clip = outer.map_or(rect, |o| rect.intersect(&o));
            if alpha >= 0.999 {
                scene.texture(rect, bind, Some(clip));
            } else {
                scene.texture_uv_alpha(rect, [0.0, 0.0, 1.0, 1.0], bind, Some(clip), alpha);
            }
            scene.layer(outer);
        };
        // The screen a window comes up on.
        let screen = |scene: &mut Scene, r: Rect| {
            scene.outline(r, hair, faint);
        };
        let body = |w: Rect| Rect::new(w.x, w.y + (w.h * 0.22).round(), w.w, w.h - (w.h * 0.22).round());
        match pic {
            Pic::Setting(hit) => self.draw_setting_picture(scene, r, hit),
            Pic::LeadTerminal => {
                frame(scene, r, true, ink);
                // The live tab, filled; a page waiting beside it.
                scene.rect(Rect::new(r.x + hair, r.y + hair, r.w * 0.42, (r.h * 0.22).round() - hair), ink);
                scene.hline(r.x + r.w * 0.5, r.y + (r.h * 0.11).round(), r.w * 0.3, hair * 2.0, faint);
                shell(scene, body(r).inset(hair));
            }
            Pic::LeadBrowser => {
                frame(scene, r, true, ink);
                // The address, across the bar.
                let bar = Rect::new(r.x + self.px(6.0), r.y + self.px(4.0), r.w - self.px(12.0), (r.h * 0.22).round() - self.px(8.0));
                scene.outline(bar, hair, mid);
                scene.hline(bar.x + self.px(4.0), bar.y + bar.h / 2.0, bar.w * 0.5, hair * 2.0, mid);
                page(scene, body(r));
            }
            Pic::WinLast => {
                screen(scene, r);
                // Where it was, and where it comes back.
                let ghost = Rect::new(r.x + self.px(6.0), r.y + self.px(5.0), r.w * 0.5, r.h * 0.5);
                scene.outline(ghost, hair, faint);
                let w = Rect::new(r.x + r.w * 0.34, r.y + r.h * 0.34, r.w * 0.58, r.h * 0.56);
                scene.rect(w, t.paper);
                frame(scene, w, true, ink);
            }
            Pic::WinMax => {
                screen(scene, r);
                // The system bar stays; the window takes the rest.
                scene.rect(Rect::new(r.x + hair, r.y + hair, r.w - hair * 2.0, self.px(6.0)), faint);
                let w = Rect::new(r.x + self.px(3.0), r.y + self.px(9.0), r.w - self.px(6.0), r.h - self.px(12.0));
                scene.rect(w, t.paper);
                frame(scene, w, true, ink);
            }
            Pic::WinFull => {
                let w = r;
                scene.rect(w, t.paper);
                frame(scene, w, false, ink);
                shell(scene, w.inset(self.px(6.0)));
            }
            Pic::WinCentered => {
                screen(scene, r);
                let w = Rect::new((r.x + r.w * 0.22).round(), (r.y + r.h * 0.24).round(), r.w * 0.56, r.h * 0.52);
                scene.rect(w, t.paper);
                frame(scene, w, true, ink);
            }
            Pic::SplashDraw => {
                icon(self, scene, Rect::new(r.x, r.y, r.w, r.h - self.px(6.0)), 0.62, 1.0);
            }
            Pic::SplashStill => {
                icon(self, scene, Rect::new(r.x, r.y, r.w, r.h - self.px(6.0)), 1.0, 1.0);
            }
            Pic::SplashNone => {
                // No icon on the way in: the start page, straight away.
                icon(self, scene, Rect::new(r.x, r.y, r.w, r.h - self.px(6.0)), 1.0, 0.12);
                frame(scene, r, true, ink);
                prompt(self, scene, body(r), false);
            }
            Pic::StartPrompt => {
                frame(scene, r, true, ink);
                prompt(self, scene, body(r), true);
            }
            Pic::StartHome => {
                frame(scene, r, true, ink);
                let bar = Rect::new(r.x + self.px(6.0), r.y + self.px(4.0), r.w * 0.5, (r.h * 0.22).round() - self.px(8.0));
                scene.outline(bar, hair, mid);
                page(scene, body(r));
            }
            Pic::StartLayout => {
                frame(scene, r, true, ink);
                // Tabs across the top, two panes below.
                let bh = (r.h * 0.22).round();
                scene.rect(Rect::new(r.x + hair, r.y + hair, r.w * 0.3, bh - hair), ink);
                for i in 1..3 {
                    scene.vline(r.x + r.w * (0.3 + 0.24 * i as f32), r.y + hair, bh - hair, hair, faint);
                }
                let b = body(r);
                let split = (b.x + b.w * 0.5).round();
                shell(scene, Rect::new(b.x + hair, b.y + hair, split - b.x - hair, b.h - hair * 2.0));
                scene.vline(split, b.y, b.h, hair, ink);
                text(scene, Rect::new(split, b.y, b.w - (split - b.x), b.h), 0.18, 4, mid);
            }
            Pic::StartLast => {
                frame(scene, r, true, ink);
                page(scene, body(r));
                // The one you had open: its tab, still lit.
                scene.rect(Rect::new(r.x + hair, r.y + hair, r.w * 0.4, (r.h * 0.22).round() - hair), ink);
                let isz = self.px(11.0);
                self.fonts.draw_icon(scene, icons::BACK, isz, r.x + self.px(6.0), r.y + (r.h * 0.11).round() - isz / 2.0, t.paper);
            }
            Pic::LookLine => {
                prompt(self, scene, r, true);
            }
            Pic::LookPlate => {
                let d = (r.h * 0.62).min(r.w * 0.62);
                icon(self, scene, Rect::new((r.x + (r.w - d) / 2.0).round(), r.y, d, d), 1.0, 1.0);
                let y = (r.y + d + self.px(10.0)).round();
                scene.hline(r.x + r.w * 0.14, y, r.w * 0.72, hair * 2.0, mid);
                scene.rect(Rect::new(r.x + r.w * 0.14, y - self.px(7.0), self.px(4.0), self.px(8.0)), sig);
            }
            Pic::NewPrompt | Pic::NewShell | Pic::NewLaunch => {
                // This window, and the one the keystroke makes.
                let here = Rect::new(r.x, r.y, r.w * 0.6, r.h * 0.62);
                scene.rect(here, t.paper);
                frame(scene, here, true, faint);
                let w = Rect::new((r.x + r.w * 0.3).round(), (r.y + r.h * 0.3).round(), r.w * 0.7, r.h * 0.7);
                scene.rect(w, t.paper);
                frame(scene, w, true, ink);
                let b = body(w);
                match pic {
                    Pic::NewShell => shell(scene, b.inset(hair)),
                    Pic::NewLaunch => icon(self, scene, Rect::new(b.x, b.y, b.w, b.h - self.px(2.0)), 0.62, 1.0),
                    _ => prompt(self, scene, b, true),
                }
            }
        }
    }

    fn draw_art_card(&mut self, scene: &mut Scene, r: Rect, key: &str, name: &str, says: &str, on: bool, builtin: bool, hit: Hit) {
        let t = self.theme.clone();
        let ink = t.ink;
        let hk = hover_key(&format!("artcard:{hit:?}"), 0);
        let (mx, my) = self.mouse;
        let hot = Rect::new(r.x, r.y, r.w + self.px(6.0), r.h + self.px(50.0)).contains(mx, my) && scene.clip().is_none_or(|clip| clip.contains(mx, my));
        let dur = self.motion.dur(140.0);
        let h = self.hovers.entry(hk).or_insert_with(|| Hover { alpha: Anim::at(0.0), pulse: Anim::at(1.0), hot: false, since: crate::clock::now() });
        if hot != h.hot {
            h.hot = hot;
            h.alpha.go(if hot { 1.0 } else { 0.0 }, dur);
        }
        let a = h.alpha.value();
        if h.alpha.active() {
            self.dirty = true;
        }
        let lift = self.px(3.0) * a;
        let off = self.px(5.0) + lift;
        let card = Rect::new(r.x - lift, r.y - lift, r.w, r.h);
        scene.rect(Rect::new(card.x + off, card.y + off, card.w, card.h), if on { self.surface.signal } else { ink });
        scene.rect(card, t.paper);
        // The art, alive, run at a pane's size and shrunk into the card;
        // its line a small box a third of the way down.
        // The same native camera/aspect for preview and full-sized Home.
        let sc = card.w / self.px(1280.0);
        let cmds = {
            let (w, h) = (card.w / sc, card.h / sc);
            let env = crate::art::Env {
                view_id: art_preview_view_id(key),
                w,
                h,
                line: [w * 0.2, h * 0.34, w * 0.6, self.px(40.0)],
                rows: 0.0,
                pointer: None,
                typed: String::new(),
                taps: Vec::new(),
                face: if self.theme.mode == nus_render::Mode::Ink { "ink".into() } else { "paper".into() },
                paper: t.paper,
                ink: t.ink,
                signal: self.surface.signal,
                signals: self.theme_edit.art,
                dim: t.dim,
                tint: t.tint,
                place: self.place(),
                now_ms: None,
                weather: if key == "sky" { crate::weather::sample(self.behavior.sky_weather, self.place()) } else { None },
                pieces: Vec::new(),
                procs: Some(self.procs_shared()),
                scale: self.scale,
            };
            let art = self.art_previews.entry(key.to_string()).or_insert_with(|| crate::art::Art::open(key));
            art.tend();
            if self.motion.reduced() { art.frame_at(env, 8.0) } else { art.frame(env) }
        };
        let native_sky = cmds.iter().any(|cmd| matches!(cmd, crate::art::Cmd::Atmosphere(..)));
        let native_space = cmds.iter().any(|cmd| matches!(cmd, crate::art::Cmd::Space(..)));
        let commands = self.draw_art_cmds_scaled(scene, card, cmds, sc);
        self.art_previews.get_mut(key).unwrap().recycle_commands(commands);
        // The line, in miniature.
        let lx = card.x + card.w * 0.2;
        let ly = card.y + card.h * 0.34 + self.px(10.0);
        let backdrop = self.art_previews.get(key).map(|a| a.backdrop).unwrap_or_default();
        let line_ink = if key == "sky" { backdrop.sky_foreground(t.mode, ink, t.paper) }
            else { backdrop.foreground(t.mode, ink, t.paper) };
        scene.hline(lx, ly, card.w * 0.6, self.px(m::HAIRLINE), fade(line_ink, 0.5));
        scene.rect(Rect::new(lx, ly - self.px(6.0), self.px(3.0), self.px(5.0)), self.surface.signal);
        scene.outline(card, self.px(m::STRUCTURE), ink);
        if on {
            let badge = Rect::new(card.right() - self.px(22.0), card.y, self.px(22.0), self.px(22.0));
            scene.rect(badge, ink);
            self.fonts.draw_icon(scene, icons::CHECK, self.px(14.0), badge.x + self.px(4.0), badge.y + self.px(4.0), t.paper);
        }
        let label = self.label();
        let dim = Style { color: t.dim, ..label };
        let nm = self.fit(label, name.to_uppercase(), r.w);
        self.fonts.draw(scene, Style { color: ink, ..label }, r.x, r.y + r.h + self.px(18.0), &nm);
        let sub = if says.is_empty() { if builtin { "ships with nus".to_string() } else { "yours".to_string() } } else { says.to_string() };
        for (i, line) in crate::reader::wrap(&self.fonts, dim, &sub, r.w).into_iter().take(2).enumerate() {
            self.fonts.draw(scene, dim, r.x, r.y + r.h + self.px(31.0 + i as f32 * 12.0), &line);
        }
        if !self.motion.reduced() && !native_space {
            if native_sky { self.request_sky_frame(); } else { self.request_art_frame(); }
        }
    }

    pub(crate) fn draw_card(&mut self, scene: &mut Scene, r: Rect, name: &str, ramp: &[Color], signal: Color, angle: f32, on: bool, faces: Option<(Color, Color, Color, Color)>, key: u64) {
        let t = self.theme.clone();
        let ink = t.ink;
        let (mx, my) = self.mouse;
        let hot = Rect::new(r.x, r.y, r.w + self.px(6.0), r.h + self.px(6.0)).contains(mx, my) && scene.clip().is_none_or(|clip| clip.contains(mx, my));
        let dur = self.motion.dur(140.0);
        let h = self.hovers.entry(key).or_insert_with(|| Hover { alpha: Anim::at(0.0), pulse: Anim::at(1.0), hot: false, since: crate::clock::now() });
        if hot != h.hot {
            h.hot = hot;
            h.alpha.go(if hot { 1.0 } else { 0.0 }, dur);
        }
        let a = h.alpha.value();
        if h.alpha.active() {
            self.dirty = true;
        }
        let lift = self.px(3.0) * a;
        let off = self.px(5.0) + lift;
        let card = Rect::new(r.x - lift, r.y - lift, r.w, r.h);
        let sw = self.px(m::STRUCTURE);
        scene.rect(Rect::new(card.x + off, card.y + off, card.w, card.h), if on { signal } else { ink });
        if ramp.is_empty() {
            // Save-as: paper face, dashed feel via a hazard, a plus.
            scene.rect(card, t.paper);
            scene.push(nus_render::Instance::hazard(card, self.px(1.0), fade(ink, 0.25), [0.0, 0.0, 0.0, 0.0], self.px(10.0)));
            let isz = self.px(22.0);
            self.fonts.draw_icon(scene, icons::PLUS, isz, card.x + (card.w - isz) / 2.0, card.y + (card.h - isz) / 2.0 - self.px(8.0), ink);
        } else {
            scene.push(nus_render::Instance::rounded_stops(card, 0.0, ramp, angle, 0.0, false));
            // A paper strip along the bottom for the name, like a label.
            let strip_h = self.px(30.0);
            scene.rect(Rect::new(card.x, card.bottom() - strip_h, card.w, strip_h), t.paper);
            scene.hline(card.x, card.bottom() - strip_h, card.w, sw, ink);
            let chip = self.px(12.0);
            scene.rect(Rect::new(card.x + self.px(12.0), card.bottom() - strip_h + (strip_h - chip) / 2.0, chip, chip), signal);
            scene.outline(Rect::new(card.x + self.px(12.0), card.bottom() - strip_h + (strip_h - chip) / 2.0, chip, chip), self.px(1.0), ink);
            // Complete appearances get one text specimen. Legacy two-face
            // callers still display both palettes.
            if let Some((pp, pi, ip, ii)) = faces {
                if pp == ip && pi == ii {
                    self.fonts.draw(scene, Style { color: pi, px: self.px(24.0), ..self.label() }, card.x + self.px(12.0), card.y + self.px(33.0), "Aa");
                    for k in 0..3 {
                        scene.rect(Rect::new(card.right()-self.px(37.0), card.y+self.px(13.0+k as f32*7.0), self.px(if k==2 {15.0} else {25.0}), self.px(2.0)), pi);
                    }
                } else {
                let pw = self.px(22.0);
                let ph = self.px(28.0);
                let mut fx = card.right() - self.px(12.0) - pw;
                for (bg, fg) in [(ip, ii), (pp, pi)] {
                    let pr = Rect::new(fx, card.y + self.px(10.0), pw, ph);
                    scene.rect(pr, bg);
                    scene.outline(pr, self.px(1.0), ink);
                    for k in 0..3 {
                        scene.rect(Rect::new(pr.x + self.px(4.0), pr.y + self.px(6.0) + k as f32 * self.px(6.0), pw - self.px(8.0) - if k == 2 { self.px(6.0) } else { 0.0 }, self.px(2.0)), fg);
                    }
                    fx -= pw + self.px(6.0);
                }
                }
            }
        }
        let wm = Style { font: self.f.wordmark, px: self.px(19.0), color: ink, tracking: 0.0 };
        let ny = if ramp.is_empty() { card.bottom() - self.px(14.0) } else { card.bottom() - self.px(10.0) };
        let nx = if ramp.is_empty() { card.x + self.px(12.0) } else { card.x + self.px(32.0) };
        let nm = self.fit(wm, name, card.w - (nx - card.x) - self.px(if on { 36.0 } else { 10.0 }));
        self.fonts.draw(scene, wm, nx, ny, &nm);
        scene.outline(card, sw, ink);
        if on {
            let inner = Rect::new(card.x + sw, card.y + sw, card.w - 2.0 * sw, card.h - 2.0 * sw);
            scene.outline(inner, sw, t.paper);
            let check = Rect::new(card.right()-self.px(27.0), card.bottom()-self.px(24.0), self.px(18.0), self.px(18.0));
            scene.rect(check, ink);
            self.fonts.draw_icon(scene, icons::CHECK, check.w, check.x, check.y, self.on_fill(ink));
        }
    }

    /// The row labels of a section, for the palette.
    pub(crate) fn settings_labels(&self, section: usize) -> Vec<(String, ())> {
        self.rows_for(section).into_iter().map(|(l, _)| (l, ())).collect()
    }

    fn rows_for(&self, section: usize) -> Vec<(String, Control)> {
        self.rows_for_at(section, self.look_tab)
    }

    fn rows_for_at(&self, section: usize, look_tab: usize) -> Vec<(String,Control)> {
        // These pages already provide direct choices, actions and contextual help.
        let raw = self.rows_for_raw(section, look_tab);
        let mut rows = if matches!(section, SEC_EXPERIMENTS | SEC_PORTS | SEC_VIEWERS | 14) { raw } else { self.visual_settings(section, raw) };
        rows.retain(|(k, c)| !(k.is_empty() && matches!(c, Control::Info(s) if s.is_empty())));
        let mut rows = match section {
            2 => sectioned(rows, &[("WINDOW AT LAUNCH", "WHEN NUS LAUNCHES"), ("TERMINAL OR BROWSER", "START PAGE · AT LAUNCH AND EVERY NEW TAB"), (key("N", false).as_str(), "NEW WINDOWS"), ("LINKS FROM OTHER APPS", "FROM OTHER APPS")]),
            5 => rows,
            6 => captioned(rows, &[("LOADING BAR", "LOADING"), ("DEFAULT BROWSER", "THE SYSTEM"), ("SEARCH", "AS SHIPPED")]),
            _ => rows,
        };
        // An unlabelled note under a setting is that setting's: it joins it
        // as help, so it never reads as a part of its own with no title.
        // A note that opens a page or follows a heading stays an intro.
        for i in 1..rows.len() {
            let joins = rows[i].0.is_empty() && matches!(rows[i].1, Control::Info(_))
                && !matches!(rows[i - 1].1, Control::Caption | Control::Section | Control::Strip(_) | Control::Disclosure(..));
            if joins {
                if let Control::Info(s) = std::mem::replace(&mut rows[i].1, Control::Caption) { rows[i].1 = Control::Help(s); }
            }
        }
        rows
    }

    fn rows_for_raw(&self, section: usize, look_tab: usize) -> Vec<(String, Control)> {
        use Control::*;
        match section {
            SEC_EXPERIMENTS => {
                let mut rows: Vec<(String, Control)> = vec![("".into(), Info("Small things, each a switch. They are quiet on purpose: nothing here interrupts work, and every one answers only when asked or left alone.".into()))];
                for e in crate::skyview::Egg::ALL {
                    let on = self.behavior.eggs.get(e);
                    rows.push((e.label().into(), Choice(vec![("ON".into(), Hit::Egg(e, true), on), ("OFF".into(), Hit::Egg(e, false), !on)])));
                    rows.push(("".into(), Info(e.says().into())));
                }
                rows
            }
            SEC_VIEWERS => ports_files::viewers(&self.behavior.viewers),
            SEC_MENU=>{
                use crate::menu_drawer::{SignalStyle,Density};
                let c=&self.behavior.menu_drawer;
                // Text beside the icon is the menu bar's; a tray icon carries a badge only.
                let mac=cfg!(target_os="macos");
                let mut signal=vec![("DOT".into(),Hit::MenuSignal(SignalStyle::Dot),c.signal==SignalStyle::Dot||(!mac&&c.signal==SignalStyle::Text)),("COUNT".into(),Hit::MenuSignal(SignalStyle::Count),c.signal==SignalStyle::Count)];
                if mac{signal.push(("STATUS TEXT".into(),Hit::MenuSignal(SignalStyle::Text),c.signal==SignalStyle::Text));}
                let mut rows=vec![
                    ("".into(),Info("Choose your Signal icon, then arrange its drawer. Mix compact work lists with expanded download cards and quick actions. Each section has its own look and position.".into())),
                    (format!("{} ICON",tray_word().to_uppercase()),Choice(vec![("ON".into(),Hit::MenuEnabled(true),c.enabled),("OFF".into(),Hit::MenuEnabled(false),!c.enabled)])),
                    ("SIGNAL ICON".into(),Choice(signal)),
                    ("".into(),Info("The orbit follows your theme.".into())),
                    ("DRAWER".into(),DrawerPreview),
                    ("".into(),Info(format!("This is the drawer itself, drawn here as it opens from the {}, with your work and downloads in it. Every change below shows at once.",tray_word()))),
                    ("".into(),Buttons(vec![("OPEN YOUR DRAWER".into(),icons::SQUARES,Hit::MenuPreview)])),
                ];
                for (i,s) in c.sections().iter().enumerate(){
                    rows.push((format!("{}. {}",i+1,s.module.label().to_uppercase()),Choice(vec![("HIDDEN".into(),Hit::MenuDensity(s.module,Density::Hidden),s.density==Density::Hidden),("COMPACT".into(),Hit::MenuDensity(s.module,Density::Compact),s.density==Density::Compact),("EXPANDED".into(),Hit::MenuDensity(s.module,Density::Expanded),s.density==Density::Expanded)])));
                    let mut buttons=Vec::new();if i>0{buttons.push(("MOVE UP".into(),icons::SQUARES,Hit::MenuMove(s.module,false)));}if i<2{buttons.push(("MOVE DOWN".into(),icons::SQUARES,Hit::MenuMove(s.module,true)));}rows.push(("ORDER".into(),Buttons(buttons)));
                }
                rows.extend([
                    ("SHOW TASK & FILE NAMES".into(),Choice(vec![("ON".into(),Hit::MenuNames(true),c.names),("OFF".into(),Hit::MenuNames(false),!c.names)])),
                    ("INCLUDE FINISHED ITEMS".into(),Choice(vec![("ON".into(),Hit::MenuRecent(true),c.recent),("OFF".into(),Hit::MenuRecent(false),!c.recent)])),
                    ("".into(),Info("The drawer is also in the nus footer. Escape or clicking outside closes it. Opening the drawer never starts a terminal.".into())),
                ]);rows
            }
            0 => {
                let tab = look_tab.min(LOOK_TABS.len() - 1);
                let strip: Vec<(String, Hit, bool)> = LOOK_TABS.iter().enumerate().map(|(k, n)| (n.to_string(), Hit::LookTab(k), k == tab)).collect();
                let mut v = vec![("".into(), Strip(strip))];
                let rest: Vec<(String, Control)> = match tab {
                    LOOK_PRESETS => self.theme_settings(),
                    LOOK_SURFACE => self.frame_settings(),
                    LOOK_TOKENS => {
                use crate::theme_edit::{contrast, grade, Family};
                let t = self.theme.clone();
                let token = self.colors_token();
                let ink_mode = t.mode == nus_render::Mode::Ink;
                let papers: &[u32] = if ink_mode { &[0x141414, 0x0f0f0f, 0x1b1a1a, 0x1c1b19, 0x1e2126, 0x16253a, 0x201c1c, 0x0d1117] } else { &[0xffffff, 0xfcfcfa, 0xf4f1ea, 0xfffdf7, 0xf7f3e8, 0xece7da, 0xfbf1c7, 0xfdf6e3] };
                let inks: &[u32] = if ink_mode { &[0xece7da, 0xf4f1ea, 0xffffff, 0xd8d2c4, 0xe6e1d3, 0xcdd6f4, 0xa89984, 0x93a1a1] } else { &[0x141414, 0x000000, 0x2b2a27, 0x3c3836, 0x073642, 0x1c1b19, 0x3b4252, 0x4a4740] };
                let pages: &[u32] = &[0xffffff, 0xf4f1ea, 0xfdf6e3, 0x141414, 0x1b1a1a, 0x0f0f0f];
                let ansi: Vec<Color> = (0..16).map(|i| crate::theme_edit::from_rgb(t.ansi[i])).collect();
                let edit = if self.theme_edit.source_mode(t.mode) == nus_render::Mode::Ink { self.theme_edit.ink.clone() } else { self.theme_edit.paper.clone() };
                // What a caret or a selection might be: the ink, the signal, the brights.
                let marks: Vec<Color> = std::iter::once(t.ink).chain(std::iter::once(self.surface.signal)).chain(surface::family(self.surface.signal)).chain((9..16).map(|i| ansi[i])).collect();
                let c_ink = contrast(t.ink, t.paper);
                let c_dim = contrast(t.dim, t.paper);
                let c_sig = contrast(self.surface.signal, t.paper);
                let hx = surface::hex;
                let tiles: Vec<TokenTile> = vec![
                    ("BACKGROUND".into(), Some(t.paper), hx(t.paper), Hit::TokSel(TokSel::Paper), token == TokSel::Paper),
                    ("TEXT".into(), Some(t.ink), hx(t.ink), Hit::TokSel(TokSel::Ink), token == TokSel::Ink),
                    ("PAGE BASE".into(), Some(t.page), hx(t.page), Hit::TokSel(TokSel::Page), token == TokSel::Page),
                    ("ACCENT".into(), Some(self.surface.signal), hx(self.surface.signal), Hit::TokSel(TokSel::Signal), token == TokSel::Signal),
                    ("CURSOR".into(), Some(t.caret), if edit.caret.is_some() { hx(t.caret) } else { "Match text".into() }, Hit::TokSel(TokSel::Caret), token == TokSel::Caret),
                    ("SELECTION".into(), Some(nus_render::Theme::with_alpha(t.selection, 1.0)), if edit.selection.is_some() { hx(t.selection) } else { "Match text".into() }, Hit::TokSel(TokSel::Selection), token == TokSel::Selection),
                ];
                let ansi_tiles: Vec<TokenTile> = (0..16).map(|i| (format!("{i}"), Some(ansi[i]), hx(ansi[i]), Hit::TokSel(TokSel::Ansi(i)), token == TokSel::Ansi(i))).collect();
                let mut bases = vec![("NONE".into(), None, String::new(), Hit::Base(None), self.surface.base.is_none())];
                bases.extend(SWATCHES[6..].iter().chain(SWATCHES[..6].iter()).map(|&(_, color)|
                    (String::new(), Some(color), hx(color), Hit::Base(Some(color)), self.surface.base == Some(color))));
                let cur = self.token_color(token);
                let mut tray: Vec<TokenTile> = match token {
                    TokSel::Paper => papers.iter().map(|&v| { let c = nus_render::theme::hex(v); (String::new(), Some(c), hx(c), Hit::TokSet(c), c == cur) }).collect(),
                    TokSel::Ink => inks.iter().map(|&v| { let c = nus_render::theme::hex(v); (String::new(), Some(c), hx(c), Hit::TokSet(c), c == cur) }).collect(),
                    TokSel::Page => pages.iter().map(|&v| { let c = nus_render::theme::hex(v); (String::new(), Some(c), hx(c), Hit::TokSet(c), c == cur) }).collect(),
                    TokSel::Caret | TokSel::Selection => marks.iter().map(|&c| (String::new(), Some(c), hx(c), Hit::TokSet(c), c == cur)).collect(),
                    TokSel::Ansi(_) => nus_render::theme::signal::ALL.into_iter().flat_map(surface::family).take(24)
                        .map(|c| (String::new(),Some(c),hx(c),Hit::TokSet(c),c==cur)).collect(),
                    TokSel::Signal | TokSel::Stop(_) => self.frame_swatches(cur),
                };
                // The accent family and stock swatches may contain the same color.
                let mut seen = std::collections::HashSet::new();
                tray.retain(|(_, _, caption, _, _)| seen.insert(caption.clone()));
                let mut v: Vec<(String, Control)> = vec![
                    ("THEME COLORS".into(), Tokens(tiles, true)),
                ];
                match token {
                    TokSel::Ansi(_) | TokSel::Stop(_) => {}
                    token => {
                        let name = match token {
                            TokSel::Signal => "accent", TokSel::Paper => "background", TokSel::Ink => "text",
                            TokSel::Page => "page base", TokSel::Caret => "cursor", _ => "selection",
                        };
                        v.extend(self.color_sliders(name, cur));
                        v.push(("SUGGESTED COLORS".into(), Tokens(std::mem::take(&mut tray), false)));
                        if token == TokSel::Caret && edit.caret.is_some() {
                            v.push(("".into(), Choice(vec![("MATCH CURSOR TO TEXT".into(), Hit::TokCaret(None), false)])));
                        }
                        if token == TokSel::Selection && edit.selection.is_some() {
                            v.push(("".into(), Choice(vec![("MATCH SELECTION TO TEXT".into(), Hit::TokSelection(None), false)])));
                        }
                    }
                }
                v.push(("CONTRAST ON BACKGROUND".into(), Info(format!("Text {:.1}:1 {} · Secondary text {:.1}:1 {} · Accent {:.1}:1 {}", c_ink, grade(c_ink), c_dim, grade(c_dim), c_sig, grade(c_sig)))));
                v.push(("BACKGROUND TINT".into(), Tokens(bases, false)));
                v.push(("TINT STRENGTH".into(), Slider(self::Slider::Tint, self.slider_value(self::Slider::Tint),
                    if self.surface.base.is_some() {format!("{}% · {}", (self.surface.tint * 100.0).round(), hx(self.paper()))}
                    else {"Choose a tint first".into()})));
                v.push(("FRAME GRADIENT".into(), Tokens(self.stop_tiles(token, false), true)));
                if let TokSel::Stop(i) = token {
                    v.extend(self.color_sliders(&format!("stop {}", i+1), cur));
                    v.push(("SUGGESTED COLORS".into(), Tokens(std::mem::take(&mut tray), false)));
                }
                v.push(("TERMINAL COLORS".into(), Caption));
                v.push(("ANSI PALETTE".into(), Choice(Family::ALL.iter().copied().chain([Family::Imported]).map(|f|
                    (f.name().caps(),Hit::Family(f),f==self.theme_edit.family)).collect())));
                v.push(("ANSI SATURATION".into(), Slider(self::Slider::Saturation, self.slider_value(self::Slider::Saturation), format!("{}%", (self.theme_edit.saturation * 100.0).round()))));
                v.push(("EDIT ANSI COLOR".into(), Tokens(ansi_tiles, false)));
                if let TokSel::Ansi(i) = token {
                    v.extend(self.color_sliders(&format!("ansi {i}"), cur));
                    v.push(("SUGGESTED COLORS".into(), Tokens(std::mem::take(&mut tray), false)));
                }
                v.push(("".into(), Buttons(vec![("RESET THEME & TERMINAL COLORS".into(), icons::WARNING, Hit::TokReset)])));
                v
            }
                    LOOK_APP_ICON => vec![
                        ("APP ICON".into(), Info("Choose how nus looks while it’s running. The installed icon stays the same.".into())),
                        ("".into(), AppIcons),
                        ("DESIGN AN ICON".into(), Section),
                        ("".into(), Info("Draw your own n and submit it on GitHub for a chance to see it in nus.".into())),
                        ("".into(), Buttons(vec![("ICON KIT & SUBMISSION GUIDE".into(), icons::PENCIL, Hit::IconKit)])),
                    ],
                    LOOK_FONTS => self.fonts_settings(),
                    LOOK_MOTION => vec![
                (
                    "ANIMATION SPEED".into(),
                    Slider(
                        self::Slider::Motion,
                        self.slider_value(self::Slider::Motion),
                        format!("{} · sidebar {} ms", self.motion.name(), (self.motion.travel(crate::anim::base::SIDEBAR) * 1000.0).round()),
                    ),
                ),
                (
                    "REDUCE MOTION".into(),
                    Choice(vec![
                        (format!("FOLLOW OS · {}", if crate::anim::os_reduce_motion() { "ON" } else { "OFF" }), Hit::Reduce(None), self.motion.reduce.is_none()),
                        ("OFF".into(), Hit::Reduce(Some(false)), self.motion.reduce == Some(false)),
                        ("ON".into(), Hit::Reduce(Some(true)), self.motion.reduce == Some(true)),
                    ]),
                ),
            ],
                    LOOK_CURSOR => self.cursor_settings(),
                    _ => unreachable!("look tab index is clamped above"),
                };
                v.extend(rest);
                v
            }
            SEC_SOUND => self.sound_settings(),
            2 => {
                let b = &self.behavior;
                let layouts: Vec<String> = crate::layout_file::saved().into_iter().map(|(n, _)| n).collect();
                let new_tab = key("T", !cfg!(target_os = "macos"));
                let home_host = crate::links::host(&b.home_url);
                vec![
                    (
                        "WINDOW AT LAUNCH".into(),
                        Pics(vec![
                            ("LAST SIZE & PLACE".into(), "where you left it".into(), Pic::WinLast, Hit::WindowStart(WindowStart::Last), b.window_start == WindowStart::Last),
                            ("MAXIMIZED".into(), "fills the screen; the system bar stays".into(), Pic::WinMax, Hit::WindowStart(WindowStart::Maximized), b.window_start == WindowStart::Maximized),
                            ("FULLSCREEN".into(), "the whole screen, nothing else".into(), Pic::WinFull, Hit::WindowStart(WindowStart::Fullscreen), b.window_start == WindowStart::Fullscreen),
                            ("CENTERED".into(), "1440 × 900, in the middle".into(), Pic::WinCentered, Hit::WindowStart(WindowStart::Centered), b.window_start == WindowStart::Centered),
                        ]),
                    ),
                    (
                        "LAUNCH ANIMATION".into(),
                        Pics(vec![
                            ("DRAWS IN".into(), "the nus logo animates before opening".into(), Pic::SplashDraw, Hit::Splash(SplashMode::Draw), b.splash == SplashMode::Draw),
                            ("STILL".into(), "the icon, no motion".into(), Pic::SplashStill, Hit::Splash(SplashMode::Still), b.splash == SplashMode::Still),
                            ("NONE".into(), "straight to your start page".into(), Pic::SplashNone, Hit::Splash(SplashMode::None), b.splash == SplashMode::None),
                        ]),
                    ),
                    (
                        "ANIMATION DURATION".into(),
                        Slider(self::Slider::SplashHold, self.slider_value(self::Slider::SplashHold), format!("{:.1} seconds", b.splash_hold)),
                    ),
                    (
                        "ON QUIT, KEEP".into(),
                        Choice(vec![
                            ("TABS AND WINDOWS".into(), Hit::Remember(true), b.remember),
                            ("NOTHING".into(), Hit::Remember(false), !b.remember),
                        ]),
                    ),
                    ("".into(), Info("Kept tabs and windows come back at launch, and the start page below opens over them. Saved sessions are also in the atlas (the planet button).".into())),
                    (
                        "SESSION PICKER".into(),
                        Choice(vec![
                            ("WHEN I OPEN IT".into(), Hit::Atlas(AtlasMode::Planet), b.atlas == AtlasMode::Planet),
                            ("SHOW AT LAUNCH".into(), Hit::Atlas(AtlasMode::AtLaunch), b.atlas == AtlasMode::AtLaunch),
                            ("KEEP OPEN UNTIL I PICK".into(), Hit::Atlas(AtlasMode::Persistent), b.atlas == AtlasMode::Persistent),
                        ]),
                    ),
                    (
                        "OPEN AT LOGIN".into(),
                        Choice(vec![
                            ("YES".into(), Hit::LoginItem(true), crate::little::login_item_registered()),
                            ("NO".into(), Hit::LoginItem(false), !crate::little::login_item_registered()),
                        ]),
                    ),
                    ("".into(), Info(if self.login_note.is_empty() { "nus starts when you log in · change it any time".into() } else { self.login_note.clone() })),
                    (
                        "TERMINAL OR BROWSER".into(),
                        Pics(vec![
                            ("TERMINAL".into(), "shells first in the prompt palette".into(), Pic::LeadTerminal, Hit::Lead(Lead::Terminal), b.lead == Lead::Terminal),
                            ("BROWSER".into(), "pages first in the prompt palette".into(), Pic::LeadBrowser, Hit::Lead(Lead::Browser), b.lead == Lead::Browser),
                        ]),
                    ),
                    ("".into(), Info("Sets the order of palette suggestions and what an empty prompt opens. Also sets where links from other apps open; you can change that below.".into())),
                    (
                        "START PAGE".into(),
                        Pics(vec![
                            ("PALETTE ONLY".into(), "open the command palette · no extra tab".into(), Pic::StartPrompt, Hit::Then(Then::Palette), b.then == Then::Palette),
                            ("HOME · PROMPT".into(), "one line: type a URL, a command or a folder".into(), Pic::StartPrompt, Hit::Then(Then::Prompt), b.then == Then::Prompt),
                            ("WEBSITE".into(), format!("open {home_host}"), Pic::StartHome, Hit::Then(Then::HomePage), b.then == Then::HomePage),
                            (
                                "CUSTOM LAYOUT".into(),
                                if layouts.is_empty() { "your saved tabs and panes · none saved yet".into() } else if b.then_layout.is_empty() { format!("your saved tabs and panes · {}", layouts[0]) } else { format!("your saved tabs and panes · {}", b.then_layout) },
                                Pic::StartLayout,
                                Hit::Then(Then::Layout),
                                b.then == Then::Layout,
                            ),
                            ("THE LAST PAGE".into(), "reopen your most recent web page".into(), Pic::StartLast, Hit::Then(Then::LastPage), b.then == Then::LastPage),
                        ]),
                    ),
                    ("".into(), Info(format!("{new_tab} and launch open {} now. Change it here, or type new tab home, palette, shell, last, layout or an address at the prompt. A custom layout adds its saved tabs and panes; with no saved page or usable layout, Home opens.", crate::prompt::start_words(b)))),
                    ("HOME ADDRESS".into(), Buttons(vec![("EDIT ADDRESS".into(), icons::PENCIL, Hit::EditHomeUrl)])),
                    ("".into(), Info(b.home_url.clone())),
                    (
                        "SAVED LAYOUT".into(),
                        if layouts.is_empty() {
                            Info("No layouts saved yet. Use Save current layout below to keep these tabs and panes.".into())
                        } else {
                            Choice(layouts.iter().enumerate().map(|(i, name)| (name.caps(), Hit::StartupLayout(i), b.then == Then::Layout && (*name == b.then_layout || (b.then_layout.is_empty() && i == 0)))).collect())
                        },
                    ),
                    (
                        "SAVE CURRENT LAYOUT".into(),
                        Choice(vec![
                            ("SET FROM THIS WINDOW".into(), Hit::SetLaunchTabs, false),
                            (if layouts.iter().any(|n| n == "launch") { "CLEAR".into() } else { "NONE SET".into() }, Hit::ClearLaunchTabs, false),
                        ]),
                    ),
                    ("".into(), Info("Saves these tabs and panes as the layout “launch” and selects Custom layout above.".into())),
                    ("HOME BACKGROUND".into(), Caption),
                    ("".into(), Info("Applies to every Home prompt, including new tabs and startup when Home · Prompt is selected.".into())),
                    (
                        "MINIMAL".into(),
                        Pics(vec![
                            ("PROMPT ONLY".into(), "a clean background for typing".into(), Pic::LookLine, Hit::HomeLook(HomeLook::Line), b.home_look == HomeLook::Line),
                            ("LOGO & PROMPT".into(), "the nus logo and your recent places".into(), Pic::LookPlate, Hit::HomeLook(HomeLook::Plate), b.home_look == HomeLook::Plate),
                        ]),
                    ),
                    (
                        "ART".into(),
                        Art(crate::art::list().into_iter().enumerate().map(|(i, a)| (a.key.clone(), a.name, if a.path.is_none() { match a.key.as_str() {
                            "pond" => "koi swimming behind the prompt".into(),
                            "memphis" => "colorful shapes in motion".into(),
                            "space" => "Earth / Limb · look outward into Darkroom".into(),
                            "sky" => "sun and clouds · location optional".into(),
                            "brain" => "a live view of running processes".into(),
                            _ => a.says,
                        } } else { a.says }, Hit::HomeArt(i), b.home_look == HomeLook::Art && b.home_art == a.key, a.path.is_none())).collect()),
                    ),
                    (
                        "".into(),
                        Actions(vec![
                            ("ADD YOUR OWN".into(), "create artwork in the editor".into(), icons::PLUS, Hit::AddArt),
                            ("ASK FOR ONE".into(), "ask your assistant to create artwork".into(), icons::ASSISTANT, Hit::AskArt),
                            ("OPEN FOLDER".into(), "browse your saved artwork files".into(), icons::FOLDER, Hit::OpenArtFolder),
                        ]),
                    ),
                    ("".into(), Info("Built-in artwork includes editable examples. Your saved changes appear in the preview automatically.".into())),
                    (
                        "YOUR LOCATION".into(),
                        Choice(vec![(
                            match b.place {
                                Some([lat, lon]) => format!("{:.1}° {} · {:.1}° {}", lat.abs(), if lat >= 0.0 { "N" } else { "S" }, lon.abs(), if lon >= 0.0 { "E" } else { "W" }),
                                None => "NOT SET · CHOOSE LOCATION".into()
                            },
                            Hit::PlaceEdit,
                            b.place.is_some(),
                        )]),
                    ),
                    ("".into(), Info("Sky and Space use your chosen location locally for the sun, moon, and stars. Location is never inferred and stays on this machine unless you enable local weather below. Clear it any time.".into())),
                    (
                        "SKY WEATHER".into(),
                        Choice(vec![
                            ("ILLUSTRATED · OFF".into(), Hit::SkyWeather(false), !b.sky_weather),
                            ("USE LOCAL WEATHER".into(), Hit::SkyWeather(true), b.sky_weather),
                        ]),
                    ),
                    ("".into(), Info("Local weather sends your chosen coordinates, rounded to 0.001°, and your IP address to MET Norway. No location is sent while this is off. Updates run in the background while Sky is in use. If a refresh fails, Sky keeps the last cached forecast; before any forecast arrives it uses an illustrated sky. Turning this off clears the cache.".into())),
                    ("".into(), Info("Based on forecast data from MET Norway (api.met.no), under CC BY 4.0 (creativecommons.org/licenses/by/4.0/). Sky adapts the conditions into procedural clouds; it does not reproduce the exact clouds outside.".into())),
                    (
                        key("N", false),
                        Pics(vec![
                            ("PROMPT PALETTE".into(), "start at the prompt and choose a folder".into(), Pic::NewPrompt, Hit::NewWindow(NewWindow::Prompt), b.new_window == NewWindow::Prompt),
                            ("SHELL".into(), "a terminal in the current window’s folder".into(), Pic::NewShell, Hit::NewWindow(NewWindow::Shell), b.new_window == NewWindow::Shell),
                            ("SAME AS LAUNCH".into(), "use the animation and start page above".into(), Pic::NewLaunch, Hit::NewWindow(NewWindow::Launch), b.new_window == NewWindow::Launch),
                        ]),
                    ),
                    ("".into(), Info("Each new window has its own tabs and working folder.".into())),
                    (
                        "LINKS FROM OTHER APPS".into(),
                        Choice(vec![
                            ("LITTLE WINDOW".into(), Hit::Outside(Outside::Little), b.outside == Outside::Little),
                            ("NEW TAB HERE".into(), Hit::Outside(Outside::NewTab), b.outside == Outside::NewTab),
                        ]),
                    ),
                ]
            }
            3 => vec![
                ("SIZE & PLACE".into(), Section),
                ("WIDTH".into(), Slider(self::Slider::SidebarWidth, self.slider_value(self::Slider::SidebarWidth), format!("{} px · you can also drag the sidebar's edge", self.sidebar_rules.width as u32))),
                ("SIDE OF THE WINDOW".into(), Choice(vec![
                    ("LEFT".into(), Hit::Side(Side::Left), self.sidebar_rules.side == Side::Left),
                    ("RIGHT".into(), Hit::Side(Side::Right), self.sidebar_rules.side == Side::Right),
                ])),
                ("SIZE".into(), Choice(vec![
                    ("FULL · ICONS AND TITLES".into(), Hit::Compact(false), !self.sidebar_rules.compact),
                    ("COMPACT · ICONS ONLY".into(), Hit::Compact(true), self.sidebar_rules.compact),
                ])),
                ("TAB ROWS".into(), Choice(vec![
                    ("ADAPTIVE · LOCATION AND ACTIVITY".into(), Hit::TabState(true), self.behavior.tab_state),
                    ("ONE LINE".into(), Hit::TabState(false), !self.behavior.tab_state),
                ])),
                ("".into(), Info("Adaptive rows show the folder, branch or site below the title. When space runs short, the rows tighten to one line and keep activity indicators visible. More space brings the details back.".into())),
                ("ASSISTANTS IN TAB ROWS".into(), Choice(vec![
                    ("STATUS, QUESTION & ANSWERS".into(), Hit::Ledger(true), self.behavior.ledger),
                    ("A DOT".into(), Hit::Ledger(false), !self.behavior.ledger),
                ])),
                ("".into(), Info("Claude, Codex and other assistants show what they are doing under their tab: working, waiting for you with the question, or done. Answer a permission here or in the terminal; both stay in step. Settings · Assistants connects their hooks for the full picture.".into())),
                ("WHEN IT'S NARROW, SHOW".into(), Choice(vec![
                    ("TAB-TYPE ICONS".into(), Hit::SmallTabs(crate::sidebar::SmallTabs::Icons), self.sidebar_rules.small_tabs == crate::sidebar::SmallTabs::Icons),
                    ("SITE ICONS".into(), Hit::SmallTabs(crate::sidebar::SmallTabs::Favicons), self.sidebar_rules.small_tabs == crate::sidebar::SmallTabs::Favicons),
                    ("PAGE THUMBNAILS".into(), Hit::SmallTabs(crate::sidebar::SmallTabs::Preview), self.sidebar_rules.small_tabs == crate::sidebar::SmallTabs::Preview),
                ])),
                ("".into(), Info("Below about 105 px wide, and in compact size, titles give way to these. Hover a tab to read its title.".into())),
                ("TOP OF THE SIDEBAR".into(), Section),
                ("STYLE".into(), Choice(vec![
                    ("TITLE BAR".into(), Hit::HdrStyle(HeaderStyle::Bar), self.header.style == HeaderStyle::Bar),
                    ("WINDOW RAIL".into(), Hit::HdrStyle(HeaderStyle::Rail), self.header.style == HeaderStyle::Rail),
                ])),
                ("WINDOW NAME".into(), Choice(vec![
                    ("SMALL CAPITALS".into(), Hit::HdrMasthead(false), !self.header.masthead),
                    ("LARGE SERIF".into(), Hit::HdrMasthead(true), self.header.masthead),
                ])),
                ("NAME BESIDE THE WINDOW SQUARE".into(), Choice(vec![("SHOW".into(), Hit::HdrName(true), self.header.show_name), ("HIDE".into(), Hit::HdrName(false), !self.header.show_name)])),
                ("FOLDER, TAB & PORT COUNTS".into(), Choice(vec![("SHOW".into(), Hit::HdrDateline(true), self.header.dateline), ("HIDE".into(), Hit::HdrDateline(false), !self.header.dateline)])),
                ("WINDOW RAIL".into(), Choice(vec![("ALWAYS VISIBLE".into(), Hit::HdrRailHover(false), !self.header.rail_hover), ("ONLY ON HOVER".into(), Hit::HdrRailHover(true), self.header.rail_hover)])),
                ("NEW TAB BUTTON".into(), Section),
                ("+ IN THE TOP ROW".into(), Choice(vec![("SHOW".into(), Hit::HdrButton(true), self.header.header_button), ("HIDE".into(), Hit::HdrButton(false), !self.header.header_button)])),
                ("“NEW TAB” AFTER THE LAST TAB".into(), Choice(vec![("SHOW".into(), Hit::HdrNextRow(true), self.header.next_row), ("HIDE".into(), Hit::HdrNextRow(false), !self.header.next_row)])),
                ("ARROW FOR OTHER TAB TYPES".into(), Choice(vec![("SHOW".into(), Hit::HdrCaret(true), self.header.kinds_caret), ("HIDE".into(), Hit::HdrCaret(false), !self.header.kinds_caret)])),
                ("FLASH WHEN PRESSED".into(), Choice(vec![("ON".into(), Hit::HdrFlash(true), self.header.flash), ("OFF".into(), Hit::HdrFlash(false), !self.header.flash)])),
                ("".into(), Info("Either button opens the start page chosen in Start/New Tab. Hold it, or right-click, to pick a different kind of tab.".into())),
                ("PINNED TILES".into(), Section),
                ("TILES SHOW".into(), Choice(vec![
                    ("AN ICON".into(), Hit::PinDisplay(crate::pins::Display::Icon), self.sidebar_rules.pin_display == crate::pins::Display::Icon),
                    ("THE LIVE PAGE".into(), Hit::PinDisplay(crate::pins::Display::Preview), self.sidebar_rules.pin_display == crate::pins::Display::Preview),
                ])),
                ("SHOWING & HIDING".into(), Section),
                (format!("RIGHT NOW · {}", key("S", true)), Choice(vec![
                    ("ALWAYS VISIBLE".into(), Hit::Pin(true), self.sidebar),
                    ("SLIDES IN ON HOVER".into(), Hit::Pin(false), !self.sidebar),
                ])),
                ("HOVER STARTS AT".into(), Choice(vec![
                    ("THE SCREEN EDGE".into(), Hit::HoverFrom(HoverFrom::ScreenEdge), self.sidebar_rules.hover_from == HoverFrom::ScreenEdge),
                    ("THIS WINDOW'S EDGE".into(), Hit::HoverFrom(HoverFrom::InsideWindow), self.sidebar_rules.hover_from == HoverFrom::InsideWindow),
                ])),
                ("WAIT BEFORE HIDING".into(), Slider(self::Slider::Grace, self.slider_value(self::Slider::Grace), format!("{} ms after the pointer leaves", self.sidebar_rules.grace_ms.max(crate::app::SIDEBAR_GRACE_FLOOR_MS)))),
                ("IN FULLSCREEN".into(), Choice(vec![
                    ("SLIDES IN ON HOVER".into(), Hit::Fullscreen(Fullscreen::Hover), self.sidebar_rules.fullscreen == Fullscreen::Hover),
                    ("HIDDEN".into(), Hit::Fullscreen(Fullscreen::Hidden), self.sidebar_rules.fullscreen == Fullscreen::Hidden),
                    ("ALWAYS VISIBLE".into(), Hit::Fullscreen(Fullscreen::Pinned), self.sidebar_rules.fullscreen == Fullscreen::Pinned),
                ])),
                ("FOOTER".into(), Section),
                ("BUTTON ROW HEIGHT".into(), Slider(self::Slider::FooterSize, self.slider_value(self::Slider::FooterSize), format!("{} px · you can also drag the footer's top edge", self.sidebar_rules.footer_row as u32))),
            ],
            4 => vec![
                ("WHERE NEW PAGES OPEN".into(), Section),
                ("A NEW TAB GOES".into(), Choice(vec![
                    ("UNDER THE CURRENT TAB".into(), Hit::NewTabPlace(NewTabPlace::Next), self.behavior.new_tab_place == NewTabPlace::Next),
                    ("AT THE END".into(), Hit::NewTabPlace(NewTabPlace::End), self.behavior.new_tab_place == NewTabPlace::End),
                ])),
                ("A LINK CLICKED ON A PAGE".into(), Choice(vec![
                    ("UNDER IT, AS A STACK".into(), Hit::Links(Links::Stack), self.behavior.links == Links::Stack),
                    ("BESIDE IT".into(), Hit::Links(Links::Split), self.behavior.links == Links::Split),
                    ("IN A NEW TAB".into(), Hit::Links(Links::NewTab), self.behavior.links == Links::NewTab),
                ])),
                ("AN ADDRESS TYPED IN A SHELL".into(), Choice(vec![
                    ("BESIDE THE SHELL".into(), Hit::PromptUrl(PromptUrl::Split), self.behavior.prompt_url == PromptUrl::Split),
                    ("IN A NEW TAB".into(), Hit::PromptUrl(PromptUrl::NewTab), self.behavior.prompt_url == PromptUrl::NewTab),
                ])),
                ("A TAB FROM ANOTHER APP".into(), Choice(vec![
                    ("BEHIND, WITH A NOTICE".into(), Hit::OpenedBy(OpenedBy::Behind), self.behavior.opened_by_others == OpenedBy::Behind),
                    ("IN FRONT".into(), Hit::OpenedBy(OpenedBy::Front), self.behavior.opened_by_others == OpenedBy::Front),
                ])),
                ("".into(), Info("Covers tabs opened by other apps, nus open, assistants and rules. Tabs you open yourself always come to the front.".into())),
                ("A PAGE THAT'S ALREADY OPEN".into(), Choice(vec![
                    ("OFFER TO SWITCH".into(), Hit::Dedupe(true), self.behavior.dedupe),
                    ("OPEN ANOTHER COPY".into(), Hit::Dedupe(false), !self.behavior.dedupe),
                ])),
                ("BACK & FORWARD".into(), Section),
                ("SWIPE OVERLAY".into(), Choice(vec![
                    ("ARROW".into(), Hit::SwipeLook(SwipeLook::Arrow), self.behavior.swipe_look == SwipeLook::Arrow),
                    ("ARROW & WORDS".into(), Hit::SwipeLook(SwipeLook::Card), self.behavior.swipe_look == SwipeLook::Card),
                    ("EDGE BAND".into(), Hit::SwipeLook(SwipeLook::Edge), self.behavior.swipe_look == SwipeLook::Edge),
                    ("NONE".into(), Hit::SwipeLook(SwipeLook::Off), self.behavior.swipe_look == SwipeLook::Off),
                ])),
                ("SWIPE DISTANCE".into(), Choice(vec![
                    ("SHORT".into(), Hit::SwipeReach(120), self.behavior.swipe_reach == 120),
                    ("MEDIUM".into(), Hit::SwipeReach(180), self.behavior.swipe_reach == 180),
                    ("LONG".into(), Hit::SwipeReach(260), self.behavior.swipe_reach == 260),
                ])),
                ("".into(), Info("Two fingers sideways on a page go back or forward. The overlay fills as the swipe nears the distance, then goes signal-colored once it fires, and shows when there's nowhere to go. Back on a tab's first page closes the tab.".into())),
                ("SPLIT PANES".into(), Section),
                ("CORNER BUTTONS".into(), Choice(vec![
                    ("SHOW NEAR THE CORNER".into(), Hit::PaneControls(crate::panes::Controls::Near), self.behavior.pane_controls == crate::panes::Controls::Near),
                    ("NEVER".into(), Hit::PaneControls(crate::panes::Controls::Never), self.behavior.pane_controls == crate::panes::Controls::Never),
                ])),
                ("".into(), Info("Move a pane to its own tab, swap the two sides, show one alone, or close it. They appear when the pointer nears a pane's top corner.".into())),
                ("DIVIDER BETWEEN PANES".into(), Choice(vec![("DRAG TO RESIZE".into(), Hit::PaneDivider(true), self.behavior.pane_divider), ("FIXED".into(), Hit::PaneDivider(false), !self.behavior.pane_divider)])),
                ("IDLE PAGES".into(), Section),
                ("PAUSE A PAGE AFTER".into(), Choice(vec![("NEVER".into(), Hit::SleepAfter(0), self.behavior.sleep_after_min == 0), ("10 MIN".into(), Hit::SleepAfter(10), self.behavior.sleep_after_min == 10), ("30 MIN".into(), Hit::SleepAfter(30), self.behavior.sleep_after_min == 30), ("2 HOURS".into(), Hit::SleepAfter(120), self.behavior.sleep_after_min == 120)])),
                ("CLOSE A PAGE AFTER".into(), Choice(vec![("NEVER".into(), Hit::ArchiveAfter(0), self.behavior.archive_after_h == 0), ("12 HOURS".into(), Hit::ArchiveAfter(12), self.behavior.archive_after_h == 12), ("A DAY".into(), Hit::ArchiveAfter(24), self.behavior.archive_after_h == 24), ("A WEEK".into(), Hit::ArchiveAfter(168), self.behavior.archive_after_h == 168)])),
                ("".into(), Info("A paused page wakes when you select it. A closed page goes to Recently closed. Pinned tabs and terminals are never paused or closed.".into())),
                ("SITES THAT TELL YOU".into(), Section),
                ("".into(), Info(format!("A page tells you on its row: a count from its title or badge, and its notifications, filled in signal until you look. Each site's NOTICES and KEEP LISTENING are in the gear at the end of its address; a site you listen to never pauses ({} at most). Scripts tell you with nus notify <words>.", crate::notices::MAX_LISTENING))),
                ("GITHUB NOTIFICATIONS".into(), Choice(vec![
                    ("ON".into(), Hit::GithubNotices(true), self.behavior.github_notices),
                    ("OFF".into(), Hit::GithubNotices(false), !self.behavior.github_notices),
                ])),
                ("".into(), Info({
                    let status = crate::notices::github::status();
                    let how = "asked with your GitHub sign-in under SYNC · FORGE, as often as GitHub allows; review requests and mentions are to you, the rest is a count on github.com tabs";
                    if self.behavior.github_notices && !status.is_empty() { format!("{status} · {how}") } else { how.to_string() }
                })),
                ("CLOSING & TIDYING".into(), Section),
                ("CLOSING A BUSY SHELL".into(), Choice(vec![
                    ("ASK FIRST".into(), Hit::CloseAsks(true), self.behavior.close_asks),
                    ("CLOSE AT ONCE".into(), Hit::CloseAsks(false), !self.behavior.close_asks),
                ])),
                ("".into(), Info("Closing a tab stops what it was running and everything it started: a dev server takes its node with it. Ask first names the command before it goes. A shell sitting at its prompt closes without asking either way.".into())),
                ("SUGGEST TAB GROUPS".into(), Choice(vec![
                    ("ONLY WHEN I ASK".into(), Hit::TidyEvery(TidyEvery::Off), self.behavior.tidy_every == TidyEvery::Off),
                    ("EVERY HOUR".into(), Hit::TidyEvery(TidyEvery::Hourly), self.behavior.tidy_every == TidyEvery::Hourly),
                    ("ONCE A DAY".into(), Hit::TidyEvery(TidyEvery::Daily), self.behavior.tidy_every == TidyEvery::Daily),
                ])),
                ("".into(), Info("Tidy finds tabs that belong together (same site, same project folder) and offers to stack or close them. Nothing moves without you. Also in the palette: tidy.".into())),
                ("GOOD TO KNOW".into(), Section),
                ("STACKS".into(), Info(format!("Related tabs can nest one level deep. {} jumps to a stack at its last-used tab. Closing a stack asks before closing what's inside.", key("1–9", false)))),
                ("SHELL COLORS".into(), Choice(vec![
                    ("RANDOM".into(), Hit::ShellTint(crate::shell_colors::ShellTint::Random), self.behavior.shell_tint == crate::shell_colors::ShellTint::Random),
                    ("BY FOLDER".into(), Hit::ShellTint(crate::shell_colors::ShellTint::Folder), self.behavior.shell_tint == crate::shell_colors::ShellTint::Folder),
                    ("NONE".into(), Hit::ShellTint(crate::shell_colors::ShellTint::None), self.behavior.shell_tint == crate::shell_colors::ShellTint::None),
                ])),
                ("".into(), Info("Each new shell, and every page opened from it, wears a color from the theme's signal family: rich on paper, tinted on ink. Random picks one no open shell is wearing; by folder gives the same project the same color every time. Change the theme and every shell follows.".into())),
                ("TAB COLORS".into(), Info("Pick a tab's color from its right-click menu, or set them by rule in Rules.".into())),
            ],
            5 => {
                let mut v: Vec<(String, Control)> = vec![(
                    "DEFAULT SHELL".into(),
                    // Shells on this machine and your own; every one (and each
                    // machine) is in the SHELLS list below.
                    Choice(
                        self.shell_order(false)
                            .into_iter()
                            .filter(|&i| i == self.behavior.default_profile || self.shell_group(i) != crate::shells::Group::Machine)
                            .filter_map(|i| self.profiles.get(i).map(|p| (p.name.caps(), Hit::DefaultProfile(i), i == self.behavior.default_profile)))
                            .collect(),
                    ),
                )];
                // Shell integration: what each shell gets.
                v.push(("APPEARANCE".into(), Buttons(vec![("APPLY BLUEPRINT".into(), icons::BRUSH, Hit::ApplyBlueprint)])));
                v.insert(0, ("".into(), Info("prompt marks · cwd · exit codes · new tabs open where you are · jump to prompts · copy a command's output".into())));
                v.insert(1, (
                    "COMMAND LINE".into(),
                    Choice(vec![("HIGHLIGHT".into(), Hit::Highlight(!self.behavior.highlight), self.behavior.highlight), ("PREDICT".into(), Hit::Predict(!self.behavior.predict), self.behavior.predict)]),
                ));
                v.insert(2, ("".into(), Info("At the end of the line, Right or Ctrl+F accepts the visible suggestion; Alt/Option+Right accepts the next token. Tab opens Code; Tab or Enter inserts the selected choice, then Enter runs accepted text. Ctrl+R searches history; Up/Down recalls prefix matches or chooses in Code. Escape closes assistance and keeps your draft.".into())));
                let pl = self.behavior.prompt_lsp;
                v.insert(3, (
                    "PROMPT LSP".into(),
                    Choice(vec![
                        ("QUIET".into(), Hit::PromptLsp(PromptLsp::Quiet), pl == PromptLsp::Quiet),
                        ("MENU".into(), Hit::PromptLsp(PromptLsp::Menu), pl == PromptLsp::Menu),
                        ("OFF".into(), Hit::PromptLsp(PromptLsp::Off), pl == PromptLsp::Off),
                    ]),
                ));
                v.insert(4, ("LANGUAGE SERVERS".into(), Buttons(self.lsp_tool_buttons())));
                v.insert(5, (
                    "EDITOR".into(),
                    Choice(vec![("FORMAT ON SAVE".into(), Hit::FormatOnSave(!self.behavior.format_on_save), self.behavior.format_on_save)]),
                ));
                let fo = self.behavior.fold_over;
                v.insert(6, (
                    "BLOCKS".into(),
                    Choice(vec![
                        ("LAMPS".into(), Hit::Blocks(!self.behavior.blocks), self.behavior.blocks),
                        ("FOLD · NEVER".into(), Hit::FoldOver(0), fo == 0),
                        ("OVER 50".into(), Hit::FoldOver(50), fo == 50),
                        ("OVER 200".into(), Hit::FoldOver(200), fo == 200),
                    ]),
                ));
                let lc = self.behavior.link_click;
                v.insert(7, (
                    "CLICK LINKS".into(),
                    Choice(vec![
                        ("ASK".into(), Hit::LinkClick(LinkClick::Ask), lc == LinkClick::Ask),
                        ("OPEN".into(), Hit::LinkClick(LinkClick::Open), lc == LinkClick::Open),
                        ("HINTS ONLY".into(), Hit::LinkClick(LinkClick::HintsOnly), lc == LinkClick::HintsOnly),
                    ]),
                ));
                v.insert(8, ("".into(), Info("a URL in the shell underlines under the pointer and a click opens it where LINKS says pages go; ASK puts a band on the pane first (D on it stops the asking) · hints mode (ctrl+shift+o) is always there".into())));
                let (jn, jk, co) = (self.behavior.journal, self.behavior.journal_keep, self.behavior.cutoff);
                v.insert(9, (
                    "JOURNAL".into(),
                    Choice(vec![
                        ("REMEMBER".into(), Hit::Journal(true), jn),
                        ("DON'T REMEMBER".into(), Hit::Journal(false), !jn),
                        ("7 DAYS".into(), Hit::JournalKeep(7), jk == 7),
                        ("30 DAYS".into(), Hit::JournalKeep(30), jk == 30),
                        ("90 DAYS".into(), Hit::JournalKeep(90), jk == 90),
                    ]),
                ));
                v.insert(10, ("".into(), Info("one line per finished command, per folder, in profile/journal · nus log, the palette's log rows, and a page per folder read it back".into())));
                v.insert(11, (
                    "CUT OFF".into(),
                    Choice(vec![
                        ("CHIP".into(), Hit::CutOffMode(CutOff::Chip), co == CutOff::Chip),
                        ("RUN AGAIN".into(), Hit::CutOffMode(CutOff::RunAgain), co == CutOff::RunAgain),
                        ("OFF".into(), Hit::CutOffMode(CutOff::Off), co == CutOff::Off),
                    ]),
                ));
                v.insert(12, ("".into(), Info("a command a restart killed comes back as a chip on the restored shell: resume for claude and codex, run again for a server, reconnect for ssh".into())));
                let rk = self.behavior.replay;
                v.insert(13, (
                    "REPLAY".into(),
                    Choice(vec![
                        ("KEEP 7 DAYS".into(), Hit::Replay(ReplayKeep::Days7), rk == ReplayKeep::Days7),
                        ("1 DAY".into(), Hit::Replay(ReplayKeep::Day1), rk == ReplayKeep::Day1),
                        ("OFF".into(), Hit::Replay(ReplayKeep::Off), rk == ReplayKeep::Off),
                    ]),
                ));
                v.insert(14, ("".into(), Info("Recent command history with optional playback and page snapshots. Up to 8 MiB per pane, 32 MiB per window, and 128 MiB of closed sessions. Oldest history rolls off at the selected age or size limit. Shared exports are kept. Ctrl+Shift+H opens history.".into())));
                let ka = self.behavior.keep_alive;
                v.insert(15, (
                    "KEEP ALIVE".into(),
                    Choice(vec![
                        ("ON".into(), Hit::KeepAlive(KeepAlive::On), ka == KeepAlive::On),
                        ("OFF".into(), Hit::KeepAlive(KeepAlive::Off), ka == KeepAlive::Off),
                    ]),
                ));
                v.insert(16, ("".into(), Info(if nus_pty::hold::holder_exe().is_some() { "each shell runs in nus-hold, a small process that outlives the app: quit, crash or update, and a running command is still there when you come back; an idle prompt is let go".into() } else { "nus-hold was not found beside the app, so shells are not held".into() })));
                let sc = self.behavior.shell_colours;
                v.insert(17, (
                    "SHELL COLORS".into(),
                    Choice(vec![
                        ("OFFER".into(), Hit::ShellColours(ShellColours::Chip), sc == ShellColours::Chip),
                        ("ALWAYS".into(), Hit::ShellColours(ShellColours::Always), sc == ShellColours::Always),
                        ("PANE ONLY".into(), Hit::ShellColours(ShellColours::PaneOnly), sc == ShellColours::PaneOnly),
                    ]),
                ));
                v.insert(8, ("".into(), Info("a script that sets the terminal's colors (OSC 10/11, like kitty's set-colors) changes the pane; OFFER puts a chip on it to apply them to the whole look — ink or paper by the background, the accent from the foreground — ALWAYS does it at once · nus theme <name> / nus look from the shell also work".into())));
                let (g, tc) = (self.behavior.grade, self.behavior.truecolour);
                v.insert(9, (
                    "PROGRAM COLORS".into(),
                    Choice(vec![
                        ("AS THEY COME".into(), Hit::Grade(Grade::Off), g == Grade::Off),
                        ("3:1".into(), Hit::Grade(Grade::Large), g == Grade::Large),
                        ("4.5:1 · AA".into(), Hit::Grade(Grade::Aa), g == Grade::Aa),
                        ("7:1 · AAA".into(), Hit::Grade(Grade::Aaa), g == Grade::Aaa),
                    ]),
                ));
                v.insert(10, (
                    "TRUECOLOR".into(),
                    Choice(vec![
                        ("AS SENT".into(), Hit::Truecolour(Truecolour::AsSent), tc == Truecolour::AsSent),
                        ("THE THEME'S SIXTEEN".into(), Hit::Truecolour(Truecolour::Snapped), tc == Truecolour::Snapped),
                    ]),
                ));
                v.insert(11, ("".into(), Info("claude, codex and every TUI bring colors picked against someone else's background; the grade walks any text that can't be read against its paper toward ink until it reads (WCAG), and THE THEME'S SIXTEEN snaps their truecolor to the nearest of ours so they wear the theme · program(p) in rules.luau gives one program its own sixteen, remaps a color it hardcodes, or sets these per program".into())));
                v.insert(9, (
                    "SSH".into(),
                    Choice(vec![("BRING THE INTEGRATION".into(), Hit::SshIntegration(!self.behavior.ssh_integration), self.behavior.ssh_integration)]),
                ));
                v.insert(10, ("".into(), Info("an ssh profile (from ~/.ssh/config, or nus ssh <host>) writes nus's bash and zsh scripts to ~/.cache/nus on the remote over the same connection and execs your shell with them: marks, cwd with the host, exit codes, progress · nothing to install there".into())));
                v.insert(11, (
                    "PLACES".into(),
                    Choice(vec![("LETTER THE EDGE".into(), Hit::Selvedge(!self.behavior.selvedge), self.behavior.selvedge)]),
                ));
                v.insert(12, ("".into(), Info(format!("a shell over ssh, mosh or et, or in WSL, wears its place on the pane's edge like a man page: HOST(SSH) across the top in reverse video, where it is along the bottom · names matching {} are guarded: *** HOST *** GUARDED on red · edit guarded_places in settings.json", if self.behavior.guarded_places.is_empty() { "nothing".to_string() } else { self.behavior.guarded_places.join(", ") }))));
                v.insert(13, (
                    "PROGRESS".into(),
                    Choice({
                        let mut v = vec![("SIDEBAR · CRUMB".into(), Hit::ProgressSidebar(!self.behavior.progress_sidebar), self.behavior.progress_sidebar)];
                        if cfg!(windows) { v.push(("TASKBAR".into(), Hit::ProgressTaskbar(!self.behavior.progress_taskbar), self.behavior.progress_taskbar)); }
                        v
                    }),
                ));
                v.insert(14, ("REMOTE CONTROL".into(), Info(format!("the nus command drives this window: nus ls · open · edit · launch · send-text · focus · theme · look · ports · hatch · block · ask · the port and token are in profile/instance · rules can call nus.run(\"split\")"))));
                v.insert(15, ("".into(), Info(format!("every command is a block: a lamp on its prompt (click to fold), {} walks them, {} folds and unfolds, {} twice selects one, {} filters by command; hover a block for share · run again · copy", key("↑↓", false), key("←→", true), key("A", false), key("/", true)))));
                v.insert(3, (
                    "CLIPBOARD".into(),
                    Choice(vec![
                        ("COPY ON SELECT".into(), Hit::CopyOnSelect(!self.behavior.copy_on_select), self.behavior.copy_on_select),
                        ("MIDDLE CLICK PASTES".into(), Hit::MiddlePaste(!self.behavior.middle_paste), self.behavior.middle_paste),
                    ]),
                ));
                v.insert(4, (
                    "OSC 52".into(),
                    Choice(vec![
                        ("OFF".into(), Hit::Osc52(Osc52::Off), self.behavior.osc52 == Osc52::Off),
                        ("PROGRAMS MAY SET IT".into(), Hit::Osc52(Osc52::Write), self.behavior.osc52 == Osc52::Write),
                        ("SET AND READ".into(), Hit::Osc52(Osc52::ReadWrite), self.behavior.osc52 == Osc52::ReadWrite),
                    ]),
                ));
                v.insert(5, ("".into(), Info("tmux, neovim and ssh sessions put text on your clipboard through OSC 52; reading it back is off unless you say so · copy keeps the selection, paste is bracketed and asks when it's many lines".into())));
                v.insert(6, (
                    "SCROLL".into(),
                    Choice(crate::scrolling::Easing::ALL.iter().map(|&e| (e.name().caps(), Hit::ScrollEasing(e), e == self.behavior.scroll_easing)).collect()),
                ));
                v.insert(7, (
                    "WHEEL".into(),
                    Choice(vec![("1 LINE".into(), Hit::WheelLines(1), self.behavior.wheel_lines == 1), ("3 LINES".into(), Hit::WheelLines(3), self.behavior.wheel_lines == 3), ("5 LINES".into(), Hit::WheelLines(5), self.behavior.wheel_lines == 5), ("8 LINES".into(), Hit::WheelLines(8), self.behavior.wheel_lines == 8)]),
                ));
                v.insert(8, ("".into(), Info("neoscroll's curves: the view moves a line at a time on an eased clock, and more ticks extend the trip; Shift+PgUp/PgDn and Ctrl+Shift+Home/End ride the same curve".into())));
                v.insert(0, (
                    "SHELL INTEGRATION".into(),
                    Choice(vec![("AUTO".into(), Hit::ShellInt(true), self.behavior.shell_integration), ("OFF".into(), Hit::ShellInt(false), !self.behavior.shell_integration)]),
                ));
                // Every shell and machine, with what nus's integration does in each.
                v.push(("SHELLS".into(), ShellList));
                v.push((
                    "AVATAR".into(),
                    Buttons(vec![("CHOOSE A PICTURE".into(), icons::IMAGE, Hit::PickAvatar), ("RELOAD".into(), icons::RELOAD, Hit::ReloadAvatar), ("OPEN PROFILE FOLDER".into(), icons::FOLDER, Hit::OpenProfileDir)]),
                ));
                v.push(("".into(), Info(if self.avatar.is_some() { "profile/avatar.png · shown in the sidebar".into() } else { "choose a picture from anywhere on this machine · it is squared off and kept as profile/avatar.png".into() })));
                v.push(("SCROLLBACK".into(), Choice([2_000u32, 10_000, 50_000, 200_000].iter().map(|&n| (if n >= 1000 { format!("{}K LINES", n / 1000) } else { format!("{n} LINES") }, Hit::Scrollback(n), n == self.behavior.scrollback)).collect())));
                v.push(("ATTENTION".into(), Info("BEL and OSC 133 mark a tab WAITING while it is not active".into())));
                v.push(("ENV".into(), Info("TERM=xterm-256color · COLORTERM=truecolor · TERM_PROGRAM=nus".into())));
                v
            }
            6 => vec![
                (
                    "CLICK TO SOURCE".into(),
                    Choice(vec![("ON".into(), Hit::ClickToSource(true), self.behavior.click_to_source), ("OFF".into(), Hit::ClickToSource(false), !self.behavior.click_to_source)]),
                ),
                ("".into(), Info("alt+shift+click an element on a localhost page and the editor opens at its source: a framework's debug marker (react, svelte, vue), else the served file under the folder the server runs from".into())),
                (
                    "CONTENT BLOCKING".into(),
                    Choice(vec![("ON".into(), Hit::Block(true), self.behavior.block_content), ("OFF".into(), Hit::Block(false), !self.behavior.block_content)]),
                ),
                ("".into(), Info(format!("{} hosts refused · ads, trackers, analytics · add yours to profile/blocklist.txt", crate::browser::blocklist_len()))),
                ("PICTURE IN PICTURE".into(), Control::Caption),
                (crate::pip_policy::Event::LeaveApp.label().to_uppercase(), Choice(vec![("ON".into(), Hit::PipPolicy(crate::pip_policy::Event::LeaveApp,true), self.behavior.pip_policy.get(crate::pip_policy::Event::LeaveApp)), ("OFF".into(), Hit::PipPolicy(crate::pip_policy::Event::LeaveApp,false), !self.behavior.pip_policy.get(crate::pip_policy::Event::LeaveApp))])),
                (crate::pip_policy::Event::LeaveTab.label().to_uppercase(), Choice(vec![("ON".into(), Hit::PipPolicy(crate::pip_policy::Event::LeaveTab,true), self.behavior.pip_policy.get(crate::pip_policy::Event::LeaveTab)), ("OFF".into(), Hit::PipPolicy(crate::pip_policy::Event::LeaveTab,false), !self.behavior.pip_policy.get(crate::pip_policy::Event::LeaveTab))])),
                (crate::pip_policy::Event::FocusApp.label().to_uppercase(), Choice(vec![("ON".into(), Hit::PipPolicy(crate::pip_policy::Event::FocusApp,true), self.behavior.pip_policy.get(crate::pip_policy::Event::FocusApp)), ("OFF".into(), Hit::PipPolicy(crate::pip_policy::Event::FocusApp,false), !self.behavior.pip_policy.get(crate::pip_policy::Event::FocusApp))])),
                (crate::pip_policy::Event::ClickApp.label().to_uppercase(), Choice(vec![("ON".into(), Hit::PipPolicy(crate::pip_policy::Event::ClickApp,true), self.behavior.pip_policy.get(crate::pip_policy::Event::ClickApp)), ("OFF".into(), Hit::PipPolicy(crate::pip_policy::Event::ClickApp,false), !self.behavior.pip_policy.get(crate::pip_policy::Event::ClickApp))])),
                (crate::pip_policy::Event::RestoreWindow.label().to_uppercase(), Choice(vec![("ON".into(), Hit::PipPolicy(crate::pip_policy::Event::RestoreWindow,true), self.behavior.pip_policy.get(crate::pip_policy::Event::RestoreWindow)), ("OFF".into(), Hit::PipPolicy(crate::pip_policy::Event::RestoreWindow,false), !self.behavior.pip_policy.get(crate::pip_policy::Event::RestoreWindow))])),
                (crate::pip_policy::Event::FocusTab.label().to_uppercase(), Choice(vec![("ON".into(), Hit::PipPolicy(crate::pip_policy::Event::FocusTab,true), self.behavior.pip_policy.get(crate::pip_policy::Event::FocusTab)), ("OFF".into(), Hit::PipPolicy(crate::pip_policy::Event::FocusTab,false), !self.behavior.pip_policy.get(crate::pip_policy::Event::FocusTab))])),
                ("".into(), Info("Return controls close PiP only when enabled. Alt-Tab and clicking another app both count as leaving the app; focusing PiP itself keeps it open.".into())),
                ("SKIP INTERVAL".into(), Slider(self::Slider::PipSkip, self.slider_value(self::Slider::PipSkip), format!("{} seconds", self.behavior.pip_skip_seconds.clamp(1,120)))),
                ("".into(), Info("Left / Right and the skip buttons use this interval, including when the page hides its own controls.".into())),
                ("".into(), Info("a video floats out into a small window of its own when you leave its tab; any other pane can be sent out by hand. Hover it for the controls; they fade when the pointer leaves.".into())),
                (
                    "THE BAND".into(),
                    Choice(vec![("ON".into(), Hit::PipBand(true), self.behavior.pip_band), ("OFF".into(), Hit::PipBand(false), !self.behavior.pip_band)]),
                ),
                ("".into(), Info("the signal stripe along the top of the floating window: it says the window is ours, and it is where you take hold to move it".into())),
                (
                    "PROGRESS RULE".into(),
                    Choice(vec![("ON".into(), Hit::PipProgress(true), self.behavior.pip_progress), ("OFF".into(), Hit::PipProgress(false), !self.behavior.pip_progress)]),
                ),
                ("".into(), Info("a hairline of played time along the foot, there whether or not the controls are · off by default: the controls carry the scrubber, and a window at rest stays a picture".into())),
                (
                    "SCROLL".into(),
                    Choice(vec![("SMOOTH".into(), Hit::PageSmooth(true), self.behavior.page_smooth_scroll), ("INSTANT".into(), Hit::PageSmooth(false), !self.behavior.page_smooth_scroll)]),
                ),
                ("".into(), Info("Chromium's own smooth scrolling for wheels and keys; trackpads are pixel-precise either way · takes effect at the next start".into())),
                ("WHEEL SPEED".into(), Choice([50u16, 75, 100, 150, 200].iter().map(|&px| (format!("{px} PX"), Hit::WheelPx(px), px == self.behavior.wheel_px)).collect())),
                ("".into(), Info("how far one notch of the wheel moves a page, and nus's own lists — settings, the reader, the sidebar — which ride TERMINAL · SCROLL's curve · trackpads move as far as your fingers do".into())),
                ("SCROLLBARS".into(), Choice(Scrollbars::ALL.iter().map(|&s| (s.name().caps(), Hit::Scrollbars(s), s == self.behavior.scrollbars)).collect())),
                ("".into(), Info(if cfg!(target_os = "macos") {
                    "for pages and nus's own lists · overlay: thin, gone when still · classic: always up, on a track · hidden: none drawn, applies at once · pages follow System Settings › Appearance › Show scroll bars for overlay or classic".into()
                } else {
                    "for pages and nus's own lists · overlay: thin, gone when still · classic: always up, on a track · hidden: none drawn · hidden applies at once; pages take overlay or classic at the next start".into()
                })),
                (
                    "LOADING BAR".into(),
                    Choice(BarStyle::ALL.iter().map(|&b| (b.name().caps(), Hit::BarStyle(b), b == self.load_bar.style)).collect()),
                ),
                (
                    "STATUS".into(),
                    Choice(vec![
                        ("LAMP".into(), Hit::StatusStyle(Status::Lamp), self.behavior.status == Status::Lamp),
                        ("LAMP + WORD".into(), Hit::StatusStyle(Status::Both), self.behavior.status == Status::Both),
                        ("WORD".into(), Hit::StatusStyle(Status::Word), self.behavior.status == Status::Word),
                        ("NONE".into(), Hit::StatusStyle(Status::None), self.behavior.status == Status::None),
                    ]),
                ),
                ("".into(), Info("the lamp at the end of the tools row: signal while loading, ink when live, Plot corners for local addresses, hollow while asleep".into())),
                (
                    "BAR COLOR".into(),
                    Choice(vec![
                        ("SIGNAL".into(), Hit::BarColor(BarColor::Signal), self.load_bar.color == BarColor::Signal),
                        ("TAB".into(), Hit::BarColor(BarColor::Tab), self.load_bar.color == BarColor::Tab),
                        ("TEXT".into(), Hit::BarColor(BarColor::Ink), self.load_bar.color == BarColor::Ink),
                    ]),
                ),
                (
                    "BAR WEIGHT".into(),
                    Slider(self::Slider::BarThickness, self.slider_value(self::Slider::BarThickness), format!("{}px", self.load_bar.thickness)),
                ),
                (
                    "BAR CHASE".into(),
                    Slider(
                        self::Slider::BarChase,
                        self.slider_value(self::Slider::BarChase),
                        format!("{} · how eagerly it follows real progress", self.load_bar.chase),
                    ),
                ),
                ("PROTECTED VIDEO".into(), Info(if cfg!(target_os = "macos") {
                    "Streaming sites use macOS WebKit. Sign in on the site; playback depends on the service accepting this browser.".into()
                } else {
                    "Protected playback needs a supported DRM module, codecs and acceptance by the streaming service.".into()
                })),
                ("CHROMIUM MODULE".into(), Info(crate::widevine::status())),
                ("".into(), Buttons(vec![("FETCH NOW".into(), icons::DOWNLOAD, Hit::Widevine)])),
                ("".into(), Info(if cfg!(target_os = "macos") {
                    "FETCH NOW asks Chromium to install or update Widevine. An installed module does not guarantee a service will play. This does not change WebKit playback.".into()
                } else {
                    "FETCH NOW asks Chromium to install or update Widevine. An installed module does not guarantee a service will play.".into()
                })),
                (
                    "DEFAULT BROWSER".into(),
                    Buttons(vec![("MAKE DEFAULT".into(), icons::GLOBE, Hit::MakeDefault), ("CHECK AGAIN".into(), icons::GLOBE, Hit::Unregister)]),
                ),
                (
                    "".into(),
                    Info(self.register_note.clone()),
                ),
                ("SEARCH".into(), Info(format!("Words that are not an address search {} · PROMPT · SEARCH ENGINE chooses.", self.behavior.prompt.engine.name()))),
                ("NEW TAB".into(), Info("Uses the start page selected in Start/New Tab: prompt palette, home page, saved layout or last page.".into())),
                ("COOKIES".into(), Info("Website storage is managed by Chromium. Use the site settings beside the address for site-specific controls.".into())),
                ("DOWNLOADS".into(), Buttons(vec![("OPEN DOWNLOADS".into(),icons::DOWNLOAD,Hit::Downloads)])),
                ("FILE NAMING".into(), Choice(vec![
                    ("OFF · ORIGINAL NAMES".into(),Hit::DownloadRename(crate::downloads::Rename::Off),self.behavior.download_rename==crate::downloads::Rename::Off),
                    ("ALL DOWNLOADS".into(),Hit::DownloadRename(crate::downloads::Rename::All),self.behavior.download_rename==crate::downloads::Rename::All),
                    ("SELECTIVE · BETA".into(),Hit::DownloadRename(crate::downloads::Rename::Selective),self.behavior.download_rename==crate::downloads::Rename::Selective),
                ])),
                ("".into(),Info("Off keeps the site's filename. All downloads uses a readable page title and keeps the extension. Selective (beta) renames documents, images and media, preserving technical, versioned and unknown filenames. Existing files are never replaced; duplicates receive a number.".into())),
                ("DOWNLOADS · LOCATION".into(), Info(if self.behavior.download_dir.trim().is_empty() { format!("{} · the system's", crate::browser::default_downloads_dir().display()) } else { crate::browser::downloads_dir().display().to_string() })),
                ("".into(), Buttons(vec![("CHOOSE FOLDER".into(), icons::FOLDER, Hit::DownloadDir(0)), ("OPEN".into(), icons::OPEN_EXTERNAL, Hit::DownloadDir(2)), ("RESET".into(), icons::UNDO, Hit::DownloadDir(1))])),
                ("ASK WHERE TO SAVE".into(), Choice(vec![("EACH TIME".into(), Hit::DownloadAsk(true), self.behavior.download_ask), ("NEVER · STRAIGHT TO THE FOLDER".into(), Hit::DownloadAsk(false), !self.behavior.download_ask)])),
                ("".into(), Info("each time: the system's save dialog, starting in the folder above with the file's name; the download waits until you choose, and cancelling drops it".into())),
                ("WHEN A DOWNLOAD FINISHES".into(), Choice(DownloadDone::ALL.iter().map(|&d| (d.name().caps(), Hit::DownloadDone(d), d == self.behavior.download_done)).collect())),
                ("".into(), Info("notice: a slip at the foot, click to show the file · reveal: its folder opens with it selected · open: the file opens in its program · quiet: nothing, the list keeps it".into())),
                ("DEFAULT ZOOM".into(), Choice([80u16, 90, 100, 110, 125, 150].iter().map(|&z| (format!("{z}%"), Hit::PageZoom(z), z == self.behavior.page_zoom)).collect())),
                ("".into(), Info("what a site gets before you zoom it yourself · the gear beside the address remembers a zoom per site, and its reset goes back to this".into())),
                ("PRIVACY SIGNAL".into(), Choice(vec![("SEND".into(), Hit::PrivacySignal(true), self.behavior.privacy_signal), ("OFF".into(), Hit::PrivacySignal(false), !self.behavior.privacy_signal)])),
                ("".into(), Info("Global Privacy Control (Sec-GPC: 1) and Do Not Track on every request · sites that honour it stop selling what they see; the rest ignore it".into())),
                ("CLEAR".into(), Buttons(vec![("COOKIES · ALL SITES".into(), icons::WARNING, Hit::ClearBrowsing(0)), ("THE CACHE".into(), icons::RELOAD, Hit::ClearBrowsing(1))])),
                ("".into(), Info("cookies: every site signs you out, the containers included · the cache: pages fetch fresh; nothing of yours is touched".into())),
                ("AUTOFILL".into(), Info("Choose a saved sign-in, card or address under a field on a secure page. nus offers a strong password for new accounts and asks before saving. This profile encrypts saved details with its keychain key. Sign-ins stay on the site where you saved them. nus never saves card security codes. Autofill is off in incognito.".into())),
                ("".into(), if crate::passwords::has_passwords_app() && !crate::private::enabled() {
                    Buttons(vec![("OPEN APPLE PASSWORDS".into(), icons::OPEN_EXTERNAL, Hit::OpenPasswords)])
                } else {
                    Info("The list shows sign-ins saved in this profile.".into())
                }),
                ("".into(), Info("payments: Google Pay opens its own window · Apple Pay is Safari's, so on a Mac a card field offers the page in Safari".into())),
                ("".into(), Buttons(vec![("FORGET SAVED PASSWORDS".into(), icons::WARNING, Hit::ForgetPasswords), ("FORGET CARDS AND ADDRESSES".into(), icons::WARNING, Hit::ForgetWallet)])),
                ("ENGINE".into(), Info(format!("Chromium {}", crate::chromium_version()))),
            ],
            SEC_PORTS => ports_files::ports(&self.behavior),
            8 => {
                let b = &self.behavior;
                let hk = self.hotkey.as_ref().map(|k| k.status.clone()).unwrap_or_else(|| "not registered".into());
                vec![
                    ("".into(), Info("A terminal that drops down over any app with one shortcut, and a list of the work running in your shells. Pick a job to jump to its terminal; open it in nus without restarting it.".into())),
                    ("OPENING IT".into(), Section),
                    ("SHORTCUT".into(), Choice({
                        let mut offered = crate::hotkey::Chord::offered().to_vec();
                        if !offered.contains(&b.hatch_hotkey) { offered.push(b.hatch_hotkey); }
                        offered.into_iter().map(|c| (c.label().into(), Hit::HatchHotkey(c), b.hatch_hotkey == c && !self.hotkey_recording)).collect()
                    })),
                    ("".into(), Help(if hk.is_empty() { format!("{} opens it from any app.", b.hatch_hotkey.label()) } else { format!("{hk} · {} still works inside nus.", b.hatch_hotkey.label()) })),
                    ("OR YOUR OWN".into(), Choice(vec![(if self.hotkey_recording { "PRESS A SHORTCUT… · ESC CANCELS".into() } else { "RECORD A SHORTCUT".into() }, Hit::HatchRecord, self.hotkey_recording)])),
                    ("OPENS ON".into(), Choice(vec![
                        ("THE SCREEN WITH THE POINTER".into(), Hit::HatchMonitor(HatchMonitor::Pointer), b.hatch_monitor == HatchMonitor::Pointer),
                        ("NUS'S SCREEN".into(), Hit::HatchMonitor(HatchMonitor::Foreground), b.hatch_monitor == HatchMonitor::Foreground),
                        ("THE MAIN SCREEN".into(), Hit::HatchMonitor(HatchMonitor::Primary), b.hatch_monitor == HatchMonitor::Primary),
                    ])),
                    ("ON EVERY DESKTOP".into(), Choice(vec![
                        ("ONE HATCH, SHARED".into(), Hit::HatchSpaces(HatchSpaces::One), b.hatch_spaces == HatchSpaces::One),
                        ("ONE PER DESKTOP".into(), Hit::HatchSpaces(HatchSpaces::Follow), b.hatch_spaces == HatchSpaces::Follow),
                    ])),
                    ("HOW IT LOOKS".into(), Section),
                    ("SHAPE".into(), Choice(vec![
                        (if cfg!(target_os = "macos") { "DROPS FROM THE TOP" } else { "SLIDES IN FROM THE SIDE" }.into(), Hit::HatchLook(HatchLook::Sheet), b.hatch_look == HatchLook::Sheet),
                        ("FLOATING CARD".into(), Hit::HatchLook(HatchLook::Card), b.hatch_look == HatchLook::Card),
                    ])),
                    ("HEIGHT".into(), Choice(vec![
                        ("30%".into(), Hit::HatchSize(30), b.hatch_size == 30),
                        ("40%".into(), Hit::HatchSize(40), b.hatch_size == 40),
                        ("50%".into(), Hit::HatchSize(50), b.hatch_size == 50),
                        ("60%".into(), Hit::HatchSize(60), b.hatch_size == 60),
                    ])),
                    ("".into(), Info("You can also drag its lower edge. On a Mac with a camera notch, the top sheet opens just below it.".into())),
                    ("DIM THE SCREEN BEHIND THE HATCH".into(), Choice(vec![("YES".into(), Hit::HatchDim(true), b.hatch_dim), ("NO".into(), Hit::HatchDim(false), !b.hatch_dim)])),
                    ("BEHAVIOR".into(), Section),
                    ("HIDE WHEN I CLICK AWAY".into(), Choice(vec![("YES".into(), Hit::HatchAutohide(true), b.hatch_autohide), ("NO".into(), Hit::HatchAutohide(false), !b.hatch_autohide)])),
                    ("".into(), Info(format!("{} pins it open. Escape always goes to the terminal, never closes the hatch.", key("↑", true)))),
                    ("WORK STATUS BY THE NOTCH".into(), Choice(vec![("SHOW".into(), Hit::HatchStatus(true), b.hatch_status), ("HIDE".into(), Hit::HatchStatus(false), !b.hatch_status)])),
                    ("NOTICE WHEN WORK FINISHES".into(), Choice(vec![("YES".into(), Hit::HatchNotify(true), b.hatch_notify), ("NO".into(), Hit::HatchNotify(false), !b.hatch_notify)])),
                    ("".into(), Info("A short notice by the top edge that doesn't take focus. Click it to open that session.".into())),
                    ("KEEP RUNNING WHEN WINDOWS CLOSE".into(), Choice(vec![("YES".into(), Hit::HatchBackground(true), b.hatch_background), ("NO".into(), Hit::HatchBackground(false), !b.hatch_background)])),
                    ("".into(), Info(format!("With this on, closing the last window keeps your shells and the hatch alive. Quit from the {} to exit fully.", tray_word()))),
                    ("".into(), Info(format!("Shortcuts: {} moves the tab you're on into the hatch · {} moves the hatch's tab into this window.", key("↑", true), key("↓", true)))),
                ]
            }
            SEC_ASSISTANTS => self.assistants_settings(),
            SEC_PROMPT => self.prompt_settings(),
            SEC_SAVED => self.saved_settings(),
            10 => {
                // What the rules do right now: three shells, a stack child, a page.
                let theme = if self.theme.mode == nus_render::Mode::Ink { "light text" } else { "dark text" };
                let mk = |kind: &str, index: usize, host: &str, parent: Option<&surface::Overrides>| {
                    let shell_color = if kind == "terminal" && self.behavior.shell_tint != crate::shell_colors::ShellTint::None { self.shell_color(Some((index * 4 % crate::shell_colors::SLOTS) as u8)) } else { None };
                    self.rules.new_tab(&surface::TabCtx { kind, index, profile: "powershell", space: &self.space_name, space_signal: self.surface.signal, theme, host, parent, tab_colours: &self.tab_colours, shell_color })
                };
                let a = mk("terminal", 0, "", None);
                let b = mk("terminal", 1, "", None);
                let bc = mk("page", 1, "docs.rs", Some(&b));
                let c = mk("terminal", 2, "", None);
                let d = mk("page", 3, "github.com", None);
                let preview = vec![
                    (a.bg, a.signal, "1  powershell".to_string(), false),
                    (b.bg, b.signal, "2  powershell".to_string(), false),
                    (bc.bg, bc.signal, "docs.rs".to_string(), true),
                    (c.bg, c.signal, "3  wsl · ubuntu".to_string(), false),
                    (d.bg, d.signal, "4  github".to_string(), false),
                ];
                let try4 = mk("terminal", 3, "", None);
                vec![
                ("FILE".into(), Info(self.rules.path.to_string_lossy().to_string())),
                ("STATUS".into(), Info(self.rules.status.clone())),
                ("START FROM".into(), Choice(surface::STARTERS.iter().enumerate().map(|(k, (n, _))| (n.caps(), Hit::Starter(k), false)).collect())),
                ("".into(), Info("a starter replaces new_tab and new_space; on_page and on_event are kept".into())),
                ("NOW".into(), Tabs(preview)),
                ("TRY".into(), Info("new_tab { kind = \"terminal\", index = 4 } →".into())),
                ("EXAMPLE COLORS".into(), Tabs(vec![(try4.bg, try4.signal, "Next terminal tab".into(), false)])),
                ("HOOKS".into(), Info("new_tab · new_space · on_page · on_event   helpers: hue · mix · hsl · family".into())),
                (
                    "".into(),
                    Buttons(vec![
                        ("RELOAD".into(), icons::RELOAD, Hit::ReloadRules),
                        ("OPEN IN EDITOR".into(), icons::OPEN_EXTERNAL, Hit::OpenRules),
                        ("RESET TO DEFAULT".into(), icons::WARNING, Hit::ResetRules),
                    ]),
                ),
            ]
            }
            13 => {
                let device = crate::me::device();
                let (name, face, since, days) = match &self.me {
                    Some(me) => (
                        me.name.clone(),
                        match &me.face { crate::me::Face::Initial => "the initial".to_string(), crate::me::Face::Emoji(_) => "emoji".to_string(), crate::me::Face::Picture => "profile/avatar.png".to_string() },
                        me.created.clone(),
                        me.day_word(),
                    ),
                    None => (crate::me::os_user(), "the initial".to_string(), "not yet".to_string(), "not set up".to_string()),
                };
                let mut v: Vec<(String, Control)> = vec![
                    ("".into(), ProfileOrbit),
                    ("".into(), Info("Everything nus keeps is one folder on this device; there is no account. Click anything on the map to change it: your face, this device's name, the folder, your key, where it syncs.".into())),
                ];
                if self.me.is_none() {
                    v.push(("".into(), Buttons(vec![("SET UP THE PROFILE".into(), icons::USER, Hit::MeCard)])));
                }
                v.extend(vec![
                    ("YOU".into(), Section),
                    ("NAME".into(), Choice(vec![(name.caps(), Hit::MeEdit(0), true)])),
                    ("FACE".into(), Buttons(vec![("CHOOSE A PICTURE".into(), icons::IMAGE, Hit::PickAvatar), ("INITIAL OR EMOJI".into(), icons::USER, Hit::MeEdit(1))])),
                    ("".into(), Info(format!("Now: {face}. A picture is squared off from the middle and kept as profile/avatar.png; it's your avatar in the footer."))),
                    ("DEVICE".into(), Choice(vec![(device.caps(), Hit::MeEdit(2), true)])),
                    ("SINCE".into(), Info(format!("{since} · {days}"))),
                    ("THE FOLDER".into(), Section),
                    ("BRING THINGS IN".into(), Buttons(vec![("FROM BROWSERS, TERMINALS & EDITORS".into(), icons::DOWNLOAD, Hit::MeWalk(2))])),
                    ("KEEP IT IN STEP".into(), Buttons(vec![("HOW IT LIVES".into(), icons::BROADCAST, Hit::MeWalk(0)), ("SYNC SETTINGS".into(), icons::SLIDERS, Hit::Section(SEC_SYNC))])),
                    ("".into(), Buttons(vec![("OPEN THE PROFILE FOLDER".into(), icons::FOLDER, Hit::MeFolder), ("START OVER".into(), icons::WARNING, Hit::MeForget)])),
                ]);
                v
            }
            12 => {
                let b = &self.behavior;
                let has_key = crate::syncui::key().is_some();
                let notes = crate::syncui::notes_enabled();
                let ready = has_key && (!b.sync_folder.is_empty() || !b.sync_git.is_empty());
                let connected=!b.sync_folder.is_empty()||!b.sync_git.is_empty();
                let account = crate::forge::load();
                let account_action = git_account_action(account.is_some(), crate::forge::client_id().is_some());
                let mut rows=vec![
                    ("STATUS".into(), Info(self.sync_status_with(account.as_ref()))),
                    ("PROFILE SYNC".into(), Buttons({
                        let mut actions=vec![(if connected {"MANAGE".into()}else{"CREATE OR JOIN".into()},icons::USER,Hit::MeWalk(0))];
                        if ready {actions.push(("SYNC NOW".into(),icons::RELOAD,Hit::SyncNow));}
                        if connected {actions.push(("THIS DEVICE ONLY".into(),icons::EYE_SLASH,Hit::SyncTool(SyncTool::Local)));}
                        actions
                    })),
                    ("".into(),Info("Sync keeps encrypted copies of your profile, appearance, layouts and folders. You can connect a folder, a private repository or both.".into())),
                    ("DESTINATIONS".into(),Section),
                    ("FOLDER".into(),Buttons({
                        let mut actions=vec![("CHOOSE FOLDER".into(),icons::FOLDER,Hit::SyncEdit(0))];
                        if !b.sync_folder.is_empty(){actions.push(("DISCONNECT".into(),icons::CLOSE,Hit::SyncTool(SyncTool::DisconnectFolder)));}
                        actions
                    })),
                    ("PRIVATE GIT".into(),Buttons({
                        let mut actions=vec![(account_action.to_ascii_uppercase(),icons::GITHUB,Hit::SyncEdit(1)),("GIT REMOTE".into(),icons::NETWORK,Hit::SyncTool(SyncTool::Remote))];
                        if !b.sync_git.is_empty(){actions.push(("DISCONNECT".into(),icons::CLOSE,Hit::SyncTool(SyncTool::DisconnectGit)));}
                        actions
                    })),
                ];
                if let Some(f)=account{
                    rows.push(("".into(),Buttons(vec![(format!("SIGN OUT · {}",f.word()),icons::CLOSE,Hit::ForgeForget)])));
                    rows.push(("GIT IN YOUR SHELLS".into(),Choice(vec![("USE SIGN-IN".into(),Hit::ForgeGit(true),b.forge_git),("OFF".into(),Hit::ForgeGit(false),!b.forge_git)])));
                    rows.push(("".into(),Info("Optional. This updates the Git credential helper for this host in your global Git configuration.".into())));
                }
                if has_key{
                    rows.push(("DEVICES & RECOVERY".into(),Section));
                    if ready{rows.push(("PAIRING".into(),Buttons(vec![("ADD A DEVICE".into(),icons::BROADCAST,Hit::SyncTool(SyncTool::Offer)),("SHOW DEVICES".into(),icons::USER,Hit::SyncTool(SyncTool::Devices))])));}
                    let mut tools=vec![("RECOVERY WORDS".into(),icons::SHIELD,Hit::SyncKey)];
                    if ready{tools.push(("REPLACE KEY".into(),icons::RELOAD,Hit::SyncTool(SyncTool::Rotate)));}
                    tools.push(("FORGET".into(),icons::CLOSE,Hit::SyncForget));
                    rows.push(("ENCRYPTION".into(),Buttons(tools)));
                    rows.push(("REVIEW".into(), Buttons(vec![("SAVED VERSIONS".into(),icons::RELOAD,Hit::SyncTool(SyncTool::Versions))])));
                }
                rows.extend(vec![
                    ("WHAT TRAVELS".into(),Section),
                    ("PERSONAL DATA & RULES".into(),Choice(vec![("ON".into(),Hit::SyncPersonal(true),b.sync_personal),("OFF".into(),Hit::SyncPersonal(false),!b.sync_personal)])),
                    ("".into(),Info("Includes assistant memory, saved reading, legacy notes, site preferences, port labels and executable rules. Enable only for a profile you trust.".into())),
                    ("OPEN TABS".into(),Choice(vec![("ON".into(),Hit::SyncSession(true),b.sync_session),("OFF".into(),Hit::SyncSession(false),!b.sync_session)])),
                    ("".into(),Info("Cookies, passwords, downloads and running shells stay here. Turning a category off leaves existing copies in place.".into())),
                ]);
                if has_key {
                    rows.push(("PERSONAL NOTES & HISTORY".into(),Choice(vec![("ON".into(),Hit::SyncNotes(true),notes),("OFF".into(),Hit::SyncNotes(false),!notes)])));
                    rows.push(("".into(),Info("Includes saved revisions, sources and trash. Enable on each device. Drafts and project notes stay local.".into())));
                }
                rows.push(("CHECK FOR CHANGES".into(),Choice(vec![
                    ("MANUAL".into(),Hit::SyncEvery(0),b.sync_every_min==0),
                    ("5 MIN".into(),Hit::SyncEvery(5),b.sync_every_min==5),
                    ("10 MIN".into(),Hit::SyncEvery(10),b.sync_every_min==10),
                    ("30 MIN".into(),Hit::SyncEvery(30),b.sync_every_min==30)])));
                if b.sync_every_min>0{
                    rows.push(("".into(),Info("Edits are grouped for a few seconds. NUS also checks when you return and at the interval above.".into())));
                    rows.push(("SYNC WHEN QUITTING".into(),Choice(vec![("ON".into(),Hit::SyncAtQuit(true),b.sync_at_quit),("OFF".into(),Hit::SyncAtQuit(false),!b.sync_at_quit)])));
                }
                rows.extend(vec![
                    ("LOCAL RECOVERY".into(),Section),
                    ("AUTOMATIC SNAPSHOTS".into(),Choice(vec![("ON".into(),Hit::SyncSnapshots(true),b.sync_snapshots),("OFF".into(),Hit::SyncSnapshots(false),!b.sync_snapshots)])),
                    ("".into(),Info("Keep up to ten encrypted versions on this device. NUS checks for changes every 15 minutes while running.".into())),
                    ("SNAPSHOTS".into(),Buttons(vec![("SAVE SNAPSHOT".into(),icons::HISTORY,Hit::SyncTool(SyncTool::Snapshot)),("BROWSE".into(),icons::FOLDER,Hit::SyncTool(SyncTool::Snapshots))])),
                    ("PORTABLE BACKUP".into(),Buttons(vec![("EXPORT".into(),icons::DOWNLOAD,Hit::SyncTool(SyncTool::Export)),("RESTORE AS COPY".into(),icons::HISTORY,Hit::SyncTool(SyncTool::Import))])),
                    ("".into(),Info("Includes profile, appearance, folders, reading, memory and saved personal Notes. Store the separate backup words away from the file.".into())),
                    ("YOUR PHONE".into(), Section),
                    ("PHONE PAGE".into(), Choice(vec![("ON".into(), Hit::Phone(true), b.phone), ("OFF".into(), Hit::Phone(false), !b.phone)])),
                    ("".into(), match crate::phone::current() {
                        Some(p) if b.phone => Buttons(vec![(format!("COPY LINK · {}", p.url()), icons::COPY, Hit::CopyPhoneUrl)]),
                        _ => Info("A private page for your phone, on this network only: what ran or failed while you were away, what's listening, and a line to ask. The link carries a secret token.".into()),
                    }),
                    ("".into(), match crate::phone::current() {
                        Some(p) if b.phone => Info(format!("Your phone will ask once whether to trust this page. Its fingerprint should be sha-256 {}.", p.fingerprint.to_lowercase())),
                        _ => Info("".into()),
                    }),
                ]);
                rows
            }
            11 => {
                let mac = cfg!(target_os = "macos");
                let mod_ = |shift: bool| -> Vec<String> {
                    let mut v = vec![if mac { "⌘".to_string() } else { "Ctrl".to_string() }];
                    if shift {
                        v.push(if mac { "⇧".to_string() } else { "Shift".to_string() });
                    }
                    v
                };
                let chord = |k: &str, shift: bool| -> Vec<String> { let mut v = mod_(shift); v.push(k.to_string()); v };
                vec![
                    ("".into(), Info("These shortcuts control nus. Other keys are passed to the active page or terminal.".into())),
                    ("NEW TAB".into(), Keys(chord("T", !mac), "the start page selected in Start/New Tab".into())),
                    ("NEW WINDOW".into(), Keys(chord("N", false), "the new window behavior selected in Start/New Tab".into())),
                    ("GO".into(), Keys(chord("K", true), "the palette: commands, tabs, places".into())),
                    ("URL".into(), Keys(chord("L", true), "a page, by address".into())),
                    ("CLOSE".into(), Keys(chord("W", true), "the tab; the stack folds first".into())),
                    ("REOPEN CLOSED".into(), Keys(chord("Z", true), "the last one closed".into())),
                    ("SPLIT".into(), Keys(chord("D", true), "a second pane beside this one".into())),
                    ("SIDEBAR".into(), Keys(chord("S", true), "shown, hidden, pinned".into())),
                    ("DEVTOOLS".into(), Keys(chord("I", true), "the page's, in a split".into())),
                    ("COPY".into(), Keys(chord("C", true), "the selection, else the last output; on a page, its url".into())),
                    ("FOLD".into(), Keys(chord("-", true), "every stack; again unfolds".into())),
                    ("TIMELINE".into(), Keys(chord("H", true), "this tab at any checkpoint".into())),
                    ("TAB N".into(), Keys(chord("1–9", false), "the stack, at its last-used member".into())),
                    ("MRU".into(), Keys(chord("`", false), "the tab you were on".into())),
                    ("PREV / NEXT".into(), Keys(chord("PgUp / PgDn", false), "the tab beside this one".into())),
                    ("SETTINGS".into(), Keys(chord(",", false), "this".into())),
                    ("FULLSCREEN".into(), Keys(vec!["F11".into()], "the window edge to edge".into())),
                    ("WELCOME".into(), Buttons(vec![("THE TOUR · F1".into(), icons::BOOK, Hit::Welcome)])),
                ]
            }
            _ => {
                let status=crate::updates::status();
                let mut rows=vec![("".into(),UpdateStatus(crate::updates::presentation()))];
                if status.confirming {
                    rows.push(("RESTART REQUIRED".into(),Info(crate::updates::INTERRUPTION_WARNING.into())));
                    rows.push(("".into(),Buttons(vec![("DOWNLOAD & RESTART".into(),icons::RELOAD,Hit::UpdateConfirm),("CANCEL".into(),icons::CLOSE,Hit::UpdateCancel)])));
                } else if !status.busy {
                    let mut actions=vec![];
                    if status.available {actions.push(("REVIEW UPDATE".into(),icons::DOWNLOAD,Hit::UpdateInstall));}
                    actions.push((if status.available {"CHECK AGAIN"} else {"CHECK FOR UPDATES"}.into(),icons::RELOAD,Hit::UpdateCheck));
                    rows.push(("".into(),Buttons(actions)));
                }
                rows.push(("CHECK AUTOMATICALLY".into(),Choice(vec![("ON".into(),Hit::UpdateChecks(true),self.behavior.update_checks),("OFF".into(),Hit::UpdateChecks(false),!self.behavior.update_checks)])));
                rows.push(("".into(),Help(if crate::updates::CURRENT.contains("dev") {"Development builds check only when you choose. Downloads and installation require your click."} else {"Check for new versions. Downloads and installation require your click."}.into())));
                rows.push(("PROFILE & RECOVERY".into(),Disclosure(0,self.update_details[0])));
                if let Some(recovery) = crate::update_install::recovery() {
                    rows.push(("RECOVERY".into(),Info(format!("Return to {} and its saved profile. This version's profile and application will be kept separately. Project files will not be reverted. Running processes may be interrupted.", recovery.previous_version))));
                    if !status.busy { rows.push(("".into(),Buttons(vec![("REVIEW RECOVERY…".into(),icons::RELOAD,Hit::RecoverPrevious)]))); }
                }
                if let Some(place)=crate::install::placement() {
                    let own=crate::install::wants_separate();
                    let others=crate::install::other_profiles().len();
                    rows.push(("PROFILE".into(),Caption));
                    rows.push(("THIS COPY USES".into(),Choice(vec![("SHARED PROFILE".into(),Hit::ProfileSeparate(false),!own),("OWN PROFILE".into(),Hit::ProfileSeparate(true),own)])));
                    let channel = match place.channel_root.file_name().and_then(|n| n.to_str()) {
                        Some("release") => "Stable",
                        Some("preview") => "Preview",
                        _ => "Development",
                    };
                    let mut says = if place.separate {
                        format!("This {channel} copy has its own local profile. In-app updates keep it. ")
                    } else {
                        format!("{channel} updates and reinstalls on this computer keep your name, shells, settings, sessions and sign-ins. Only one copy can use this profile at a time. ")
                    };
                    if own!=place.separate {says.push_str("Your change applies when this copy restarts. ");}
                    says.push_str(&format!("In {}", place.root.display()));
                    if others>0 {says.push_str(&format!(" · {others} other profile{} in this channel", if others==1 {""} else {"s"}));}
                    says.push('.');
                    rows.push(("".into(),Info(says)));
                    if channel == "Preview" && !place.separate {
                        rows.push(("MOVING TO STABLE".into(),Info("To install Stable alongside Preview, run nus channel stable --carry from Preview. This copies missing files once, including your name, shells and settings. Sign-ins and sessions stay here.".into())));
                    }
                    rows.push(("".into(),Buttons(vec![("SHOW PROFILES".into(),icons::FOLDER,Hit::ProfileFolder)])));
                }
                rows.push(("PROFILE COMPATIBILITY".into(),Info(crate::compatibility::summary())));
                rows.push(("SUPPORT & PRIVACY".into(),Disclosure(1,self.update_details[1])));
                rows.extend(vec![
                    ("SUPPORT DETAILS".into(),Info(crate::support::details())),
                    ("".into(),Buttons(vec![("COPY SUPPORT DETAILS".into(),icons::COPY,Hit::CopySupportDetails)])),
                    ("UPDATE PRIVACY".into(),Info("Checks contact GitHub Releases without a profile ID, account, file paths or usage events. GitHub receives normal connection metadata such as your IP address. Downloads and installation require your click.".into())),
                    ("LOCAL STATE".into(),Info(crate::protected_state::status())),
                    ("TELEMETRY".into(),Info("none".into())),
                    ("VERSION".into(),Info(crate::support::version())),
                    ("HELP".into(),Buttons(vec![("REPORT A BUG".into(),icons::BUG,Hit::Report(crate::support::Kind::Bug)),("REQUEST A FEATURE".into(),icons::CHAT,Hit::Report(crate::support::Kind::Feature))])),
                    ("REPORT PRIVACY".into(),Info("GitHub opens an editable draft with your app version and OS. URLs, file paths, logs and other personal details are not attached. Review anything you add before posting publicly.".into())),
                ]);rows
            },
        }
    }

    /// One-line hint under each tile.
    fn tile_hint(&self, k: usize) -> String {
        match k {
            0 => format!("{} · {} · {}", self.preset_name.to_lowercase(), if self.theme.mode == nus_render::Mode::Ink { "light text" } else { "dark text" }, self.surface.shell.name()),
            SEC_SOUND => if self.sound.prefs.enabled { format!("Resonance · {}%", (self.sound.prefs.volume * 100.0).round()) } else { "Agent sounds off".into() },
            2 => format!("start page: {}", match self.behavior.then {
                Then::Palette => "command palette", Then::Prompt => "home prompt", Then::HomePage => "home page", Then::Layout => "custom layout",
                Then::LastPage => "the last page", Then::Restore => "saved session", Then::Shell => "shell",
            }),
            3 => format!("{:?} · {:?}", self.sidebar_rules.side, self.sidebar_rules.fullscreen).to_lowercase(),
            4 => format!("links → {:?}", self.behavior.links).to_lowercase(),
            5 => self.profiles.get(self.behavior.default_profile).map(|p| p.name.clone()).unwrap_or_default(),
            6 => format!("{} bar · google", self.load_bar.style.name()),
            SEC_PORTS => format!("{} · {} s", self.behavior.ports_grouping.name(), self.behavior.ports_poll.max(1)),
            SEC_VIEWERS => {
                let p = &self.behavior.viewers;
                if p.enabled {
                    let count = crate::file_viewer::Kind::ALL.into_iter().filter(|&k| p.allows(k)).count();
                    format!("{count} of {} formats", crate::file_viewer::Kind::ALL.len())
                } else {
                    "source only".into()
                }
            }
            8 => format!("{:?} · {}", self.behavior.hatch_look, self.behavior.hatch_hotkey.label()).to_lowercase(),
            9 => "claude · codex · ollama".into(),
            10 => self.rules.status.clone(),
            11 => "chords · the shell keeps its own".into(),
            12 => if self.sync_ready() { "on".into() } else { "off · no key or carrier".into() },
            13 => match &self.me { Some(me) => format!("{} · {}", me.name.to_lowercase(), me.day_word()), None => "not set up · local, no account".into() },
            SEC_PROMPT => "presets · sources · layout".into(),
            SEC_SAVED => format!("{} saved · visibility · behavior", self.behavior.prompt.saved.len()),
            SEC_EXPERIMENTS => "small things, each a switch".into(),
            _ => "github releases".into(),
        }
    }

    /// The tile grid: icon, name, a one-line state; 44px+ targets.
    fn draw_tiles(&mut self, scene: &mut Scene, r: Rect, scroll: f32) {
        let t = self.theme.clone();
        let ink = t.ink;
        let label = self.label();
        let strong = self.label_strong();
        let dim = Style { color: t.dim, ..label };
        let pad = self.px(18.0);
        scene.layer(Some(r));
        let mut y = r.y + self.px(28.0) - scroll;
        let wm = Style { font: self.f.wordmark, px: self.px(34.0), color: ink, tracking: 0.0 };
        self.fonts.draw(scene, wm, r.x + pad, y + self.px(30.0), "settings");
        y += self.px(58.0);
        let cols = if r.w / self.scale < 390.0 { 1 } else if r.w / self.scale < 590.0 { 2 } else { 3 };
        let gap = self.px(12.0);
        let tw = ((r.w - 2.0 * pad - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let th = self.px(96.0);
        let isz = self.px(22.0);
        let mut slot = 0usize;
        let mut gy = y;
        for (gname, range) in GROUPS.iter().filter(|(g, _)| *g != "EXPERIMENTS" || self.behavior.eggs.found) {
            // A group caption, then its tiles on a fresh row.
            if slot % cols != 0 {
                slot += cols - slot % cols;
            }
            let row0 = slot / cols;
            let cy = y + row0 as f32 * (th + gap) + gy - y;
            self.fonts.draw(scene, dim, r.x + pad, cy + self.px(10.0), gname);
            gy += self.px(22.0);
            for k in range.clone() {
                let (name, icon) = &SECTIONS[k];
                let col = slot % cols;
                let row = slot / cols;
                slot += 1;
                let tile = Rect::new(r.x + pad + col as f32 * (tw + gap), y + row as f32 * (th + gap) + (gy - y), tw, th);
                self.settings_scroll_max=(tile.bottom()+scroll-r.bottom()+self.px(24.0)).max(self.settings_scroll_max);
                if tile.bottom() < r.y || tile.y > r.bottom() { continue; }
            scene.outline(tile, self.px(m::HAIRLINE), ink);
            self.fonts.draw_icon(scene, *icon, isz, tile.x + self.px(16.0), tile.y + self.px(16.0), ink);
            let base = tile.y + self.px(16.0) + isz + self.px(22.0);
            let name = self.fit(strong, *name, tw - self.px(32.0));
            self.fonts.draw(scene, strong, tile.x + self.px(16.0), base, &name);
            let hint = self.fit(dim, self.tile_hint(k), tw - self.px(32.0));
            self.fonts.draw(scene, dim, tile.x + self.px(16.0), base + self.px(18.0), &hint);
            self.settings_hits.push((tile.intersect(&r), Hit::Tile(k)));
            }
        }
    }

    pub(crate) fn draw_settings(&mut self, scene: &mut Scene, p: &mut SettingsPane) {
        let t = self.theme.clone();
        let ink = t.ink;
        let label = self.label();
        let strong = self.label_strong();
        let ui = self.ui();
        let dim = Style { color: t.dim, ..label };
        let mut r = p.rect;
        let prior_focus=self.settings_focus.and_then(|i|self.settings_hits.get(i)).map(|(_,hit)|*hit);
        self.settings_hits.clear();
        let preview_text = if r.w >= self.px(510.0) { "HOLD TO PREVIEW · SPACE" } else { "HOLD TO VIEW" };
        let preview_w = (self.fonts.measure(label, preview_text) + self.px(44.0)).min(r.w * 0.48);
        let preview = Rect::new(r.right() - self.px(12.0) - preview_w, r.y + self.px(8.0), preview_w, self.px(32.0));
        let search = Rect::new(r.x+self.px(12.0),preview.y,(r.w-self.px(34.0)-preview_w).max(1.0),preview.h);
        scene.outline(search,self.px(1.0),t.dim);
        self.fonts.draw_icon(scene,icons::SEARCH,self.px(14.0),search.x+self.px(10.0),search.y+self.px(8.0),ink);
        let hint=self.fit(label,if search.w > self.px(212.0) {format!("Search settings · {}",key("F",false))} else {"Search".into()},search.w-self.px(42.0));
        self.fonts.draw(scene,label,search.x+self.px(32.0),search.y+self.px(21.0),&hint);
        self.settings_hits.push((search,Hit::Search));
        let hot = preview.contains(self.mouse.0, self.mouse.1);
        if hot { scene.rect(preview, t.tint); }
        scene.outline(preview,self.px(1.0),ink);
        self.fonts.draw_icon(scene,icons::EXPAND,self.px(16.0),preview.x+self.px(10.0),preview.y+self.px(8.0),ink);
        let word = self.fit(label,preview_text,preview.w-self.px(38.0));
        self.fonts.draw(scene,label,preview.x+self.px(32.0),preview.y+self.px(21.0),&word);
        self.settings_hits.push((preview,Hit::Preview));
        r.y+=self.px(48.0);r.h-=self.px(48.0);

        // Use a scrolling index when width or height cannot fit the complete
        // navigation. Even the last section must remain reachable.
        let groups = GROUPS.len() - usize::from(!self.behavior.eggs.found);
        let count = GROUPS.iter().take(groups).map(|(_,range)| range.len()).sum::<usize>() as f32;
        let nav_min = count * self.px(m::LABEL_PX + 10.0) + groups as f32 * self.px(24.0) + self.px(34.0);
        let tiles = r.w / self.scale < crate::app::NARROW || r.h < nav_min;
        if tiles && !p.drill {
            self.hotkey_recording = false;
            self.settings_scroll_max = 0.0;
            self.studio.viewport=r.h;
            self.draw_tiles(scene, r, p.scroll);
            if p.scroll > self.settings_scroll_max { p.scroll = self.settings_scroll_max; self.dirty = true; }
            if let Some((r,_))=self.settings_focus.and_then(|i|self.settings_hits.get(i)){scene.outline(*r,self.px(3.0),self.surface.signal);}
            scene.layer(None);
            return;
        }

        // Nav (or, drilled in, a back crumb).
        let nav_w = if tiles { 0.0 } else { self.px(220.0) };
        let mut top = r.y;
        if tiles {
            let bh = self.px(12.0) * 2.0 + self.px(m::LABEL_PX) + self.px(m::HAIRLINE);
            let isz = self.px(14.0);
            let base = r.y + self.px(12.0) + self.px(m::LABEL_PX) - self.px(2.0);
            self.fonts.draw_icon(scene, icons::BACK, isz, r.x + self.px(18.0), base - isz + self.px(2.0), ink);
            self.fonts.draw(scene, label, r.x + self.px(18.0) + isz + self.px(10.0), base, "SETTINGS");
            scene.hline(r.x, r.y + bh - self.px(m::HAIRLINE), r.w, self.px(m::HAIRLINE), ink);
            self.settings_hits.push((Rect::new(r.x, r.y, r.w, bh), Hit::Back));
            top += bh;
        } else {
            scene.vline(r.x + nav_w, r.y, r.h, self.px(m::STRUCTURE), ink);
        }
        // The nav fits the window: rows tighten when it is short.
        let mut sh = self.px(12.0) * 2.0 + self.px(m::LABEL_PX) + self.px(m::HAIRLINE);
        let mut gh = self.px(24.0);
        if !tiles {
            let avail = r.h - self.px(40.0);
            let need = count * sh + groups as f32 * gh + (groups as f32 - 1.0) * self.px(6.0);
            if need > avail {
                gh = self.px(18.0);
                sh = ((avail - groups as f32 * gh - (groups as f32 - 1.0) * self.px(6.0)) / count).max(self.px(m::LABEL_PX) + self.px(10.0));
            }
        }
        let isz = self.px(14.0);
        let (mx, my) = self.mouse;
        let mut y = r.y;
        for (gi, (gname, range)) in GROUPS.iter().enumerate().filter(|(_, (g, _))| !tiles && (*g != "EXPERIMENTS" || self.behavior.eggs.found)) {
            // Group caption: small, dim, no rule of its own.
            if gi > 0 {
                y += self.px(6.0);
            }
            let cap = Style { color: t.dim, px: self.px(10.0), ..label };
            self.fonts.draw(scene, cap, r.x + self.px(18.0), y + gh - self.px(8.0), gname);
            y += gh;
            for i in range.clone() {
            let (name, icon) = &SECTIONS[i];
            let sel = i == p.section;
            let row = Rect::new(r.x, y, nav_w, sh);
            if sel {
                scene.rect(Rect::new(r.x, y, nav_w, sh - self.px(m::HAIRLINE)), ink);
            } else if row.contains(mx, my) {
                scene.rect(Rect::new(r.x, y, nav_w, sh - self.px(m::HAIRLINE)), t.tint);
            }
            let col = if sel { self.on_fill(ink) } else { ink };
            let base = y + (sh - self.px(m::LABEL_PX)) / 2.0 + self.px(m::LABEL_PX) - self.px(2.0);
            self.fonts.draw_icon(scene, *icon, isz, r.x + self.px(18.0), base - isz + self.px(2.0), col);
            self.fonts.draw(scene, Style { color: col, ..label }, r.x + self.px(18.0) + isz + self.px(10.0), base, name);
            scene.hline(r.x, y + sh - self.px(m::HAIRLINE), nav_w, self.px(m::HAIRLINE), ink);
            self.settings_hits.push((row, Hit::Section(i)));
            y += sh;
            }
        }
        if !tiles {
            let cfg = if p.section == SEC_ASSISTANTS && self.assistants.editor.is_some() {
                "Save to keep changes"
            } else {
                "Changes save automatically"
            };
            if self.fonts.measure(dim, cfg) < nav_w - self.px(24.0) {
                self.fonts.draw(scene, dim, r.x + self.px(18.0), r.bottom() - self.px(14.0), cfg);
            }
        }

        // Content, scrolling within its column.
        let startup = p.section == SEC_STARTUP;
        let terminal = p.section == SEC_TERMINAL;
        let studio = p.section==SEC_LOOK;
        let frame = studio && self.look_tab == LOOK_SURFACE;
        let control_label=if studio {Style {color:surface::mix(t.paper,t.ink,0.83),..strong}} else {dim};
        let mut content = Rect::new(r.x + nav_w, top, r.w - nav_w, (r.bottom() - top).max(1.0));
        let pad = self.px(if tiles {18.0} else if studio {32.0} else {40.0});
        let maxw = (content.w - 2.0 * pad).clamp(1.0, self.px(if studio {1080.0} else {840.0}));
        let cx = content.x + if studio { ((content.w-maxw)*0.5).floor() } else { pad };
        if studio {
            scene.layer(Some(content));
            let area=Rect::new(cx,top,maxw,content.h);
            top=self.studio_header(scene,area).min(r.bottom());
            if self.look_tab == LOOK_CURSOR && self.studio.gallery.slot.is_none() {
                top = self.draw_cursor_sample(scene, Rect::new(cx,top,maxw,r.bottom()-top));
            } else {
                self.studio.cursor = Default::default();
            }
            content.y=top;
            content.h=(r.bottom()-top).max(0.0);
        } else {
            self.studio=Default::default();
        }
        if startup {
            content = self.start_header(scene, p, content);
            top = content.y;
        } else if terminal {
            content = self.terminal_header(scene, p, content);
            top = content.y;
        }
        // Read the on-disk catalog once so the shortcut strip and the gallery
        // agree on IDs, even if a theme is being imported while we draw.
        let gallery = (studio && self.look_tab == LOOK_PRESETS && self.studio.gallery.slot.is_none())
            .then(|| self.rows_for(SEC_LOOK));
        if let Some(rows) = gallery.as_ref().filter(|_| content.h >= self.px(228.0)) {
            if let Some(cards) = rows.iter().find_map(|(_, c)| match c {
                Control::Cards(cards) => Some(cards),
                _ => None,
            }) {
                let h = self.px(46.0);
                content.h -= h;
                self.theme_shortcuts(scene, Rect::new(cx, content.bottom(), maxw, h), cards);
            }
        }
        let frame_rows = (frame && self.studio.gallery.slot.is_none()).then(|| self.rows_for(SEC_LOOK));
        let inspector = frame_rows.as_ref().and_then(|rows| {
            self.frame_workspace(scene, Rect::new(cx, top, maxw, content.h), rows)
        });
        let (cx, maxw) = if let Some(panel) = inspector {
            // Give search highlights and the scroll thumb room outside the tracks.
            let margin = self.px(10.0);
            content = Rect::new(panel.x - margin, panel.y, panel.w + 2.0 * margin, panel.h);
            top = panel.y;
            (panel.x, panel.w)
        } else { (cx, maxw) };
        self.studio.viewport=content.h;
        let resizing_frame = self.studio.resizing_frame.take();
        let scroll = p.scroll.max(0.0);
        let content_hit_start = self.settings_hits.len();
        scene.layer(Some(content));
        let mut y = top + self.px(if inspector.is_some() || (studio && self.look_tab == LOOK_PRESETS) { 2.0 } else if studio {18.0} else {28.0}) - scroll;
        let wm = Style { font: self.f.wordmark, px: self.px(34.0), color: ink, tracking: 0.0 };
        if p.section != 14 && !studio && !startup && !terminal {
            self.fonts.draw(scene, wm, cx, y + self.px(30.0), &SECTIONS[p.section].0.to_lowercase());
            y += self.px(58.0);
        }
        let label_w = if tiles { self.px(140.0) } else { self.px(200.0) };
        let rows = if startup {
            y = self.draw_start_fields(scene, content, scroll);
            Vec::new()
        } else if terminal {
            y = self.draw_terminal_fields(scene, content, scroll);
            Vec::new()
        } else if let Some(rows) = frame_rows.or(gallery) {
            rows
        } else if let Some(dark) = self.studio.gallery.slot.filter(|_| studio) {
            y = self.theme_slot_picker(scene, Rect::new(cx, y, maxw, content.h), dark);
            Vec::new()
        } else if studio && self.look_tab == LOOK_CURSOR {
            y = self.draw_cursor_settings(scene, p, Rect::new(cx,y,maxw,content.h));
            Vec::new()
        } else if studio && self.look_tab == LOOK_FONTS {
            y = self.draw_font_studio(scene, p, Rect::new(cx,y,maxw,content.h));
            Vec::new()
        } else {
            self.rows_for(p.section)
        };
        let helped: Vec<bool> = (0..rows.len()).map(|i| matches!(rows.get(i + 1), Some((_, Control::Help(_) | Control::Caption | Control::Section)))).collect();
        let mut collapsed=false;
        let mut after_grid=false;
        for (row_index, (k, control)) in rows.into_iter().enumerate() {
            // Tracked labels transform uppercase words. Connection names, model
            // IDs, variable names and commands must keep their literal spelling
            // for measurement, truncation and rendering.
            let connections = p.section == SEC_ASSISTANTS;
            let literal_title = connections && matches!(&control, Control::Strip(items) if items.iter().any(|(_,h,_)|
                matches!(h, Hit::Workspace(workspace::Hit::Edit(_) | workspace::Hit::UseConnection(_) | workspace::Hit::Session(_)))));
            let control_label = if literal_title { Style { tracking: 0.0, ..control_label } } else { control_label };
            let strong = if connections { Style { tracking: 0.0, ..strong } } else { strong };
            let dim = if connections { Style { tracking: 0.0, ..dim } } else { dim };
            // Keep the catalogue row and its search index. Navigation is pinned above the scroll clip.
            if studio && matches!(&control,Control::Strip(items) if items.iter().any(|(_,h,_)|matches!(h,Hit::LookTab(_)))) { continue; }
            let (cx, maxw, last_cell) = match &control {
                Control::Slider(kind, ..) if frame => self.frame_slider_cell(*kind, cx, maxw),
                _ => (cx, maxw, true),
            };
            let frame_slider = frame && matches!(control, Control::Slider(..));
            let specimens=studio && matches!(&control,Control::Choice(items) if matches!(items.first(),Some((_,Hit::Material(_),_))));
            if inspector.is_some() && specimens {
                if self.settings_target == Some((p.section, self.look_tab, row_index)) {
                    self.settings_target = None;
                    p.scroll = 0.0;
                    self.dirty = true;
                }
                continue;
            }
            if studio && look::header_control(&control).is_some() { continue; }
            if let Control::Disclosure(_,on)=&control {collapsed=!*on;}
            else if collapsed {continue;}
            // A grid ends on its own gap; help under it closes that up.
            if after_grid && matches!(control, Control::Help(_)) { y -= self.px(14.0); }
            after_grid = matches!(control, Control::Pics(_) | Control::Cards(_) | Control::Art(_) | Control::Actions(_) | Control::Tokens(..));
            // Full-width controls: caption above, the control across the column.
            let label_w = if frame { self.px(118.0).max(self.fonts.measure(control_label, &k).ceil() + self.px(14.0)) } else { label_w };
            let stacked = match &control {
                Control::Choice(items) if frame => specimens || self.frame_choices_width(items, false) + label_w > maxw,
                _ => frame_slider || matches!(control, Control::Choice(_) | Control::Buttons(_) | Control::Slider(..) | Control::Keys(..) | Control::Stepper(..))
                    && (tiles || p.section==14 || (studio && (k.is_empty() || maxw<self.px(580.0))) || self.fonts.measure(label, &k) > label_w - self.px(14.0)),
            };
            let full = stacked || matches!(control, Control::AppIcons | Control::Intelligence | Control::DrawerPreview | Control::ProfileOrbit | Control::ShellList | Control::Strip(_) | Control::Cards(_) | Control::Tokens(..) | Control::Art(_) | Control::Pics(_) | Control::Actions(_) | Control::Sources(_))
                || matches!(control, Control::Info(_) | Control::Help(_) | Control::SavedCommand(_) | Control::UpdateStatus(_) | Control::Disclosure(..));
            let k = if frame && matches!(control, Control::Tokens(_, false)) { String::new() } else { k };
            let cap_h = if full && !k.is_empty() && !matches!(control,Control::Disclosure(..)) { self.px(if frame { 21.0 } else { 26.0 }) } else { 0.0 };
            let report_actions = matches!(&control, Control::Actions(items) if items.iter().any(|(_,_,_,h)| matches!(h, Hit::Report(_))));
            let mut card_w = self.px(if report_actions {220.0} else {168.0}).min((maxw - self.px(6.0)).max(self.px(60.0)));
            let samples=matches!(control,Control::Cards(_));
            let card_h = self.px(if samples && maxw < self.px(510.0) {176.0} else if samples {190.0} else {104.0});
            let gap = self.px(if samples {16.0} else {14.0});
            let per_row = if samples {
                let (per,width)=self.studio_samples_grid(maxw);
                card_w=width;
                per
            } else { ((maxw + gap) / (card_w + gap)).floor().max(1.0) as usize };
            let text_w = if full { maxw } else { maxw - label_w };
            let cue = match &control {
                Control::Cue(_, _, note) => Some(self.cue_layout(maxw, note)),
                _ => None,
            };
            let rh = match &control {
                Control::Cue(..) => cue.as_ref().unwrap().height,
                Control::UpdateStatus(view)=>self.update_status_height(view,maxw),
                Control::Disclosure(..)=>self.px(46.0),
                Control::SavedCommand(i) => self.saved_card_height(*i,maxw),
                Control::AppIcons=>self.icon_choices_height(maxw)+cap_h+self.px(18.0),
                Control::DrawerPreview => self.drawer_preview_height() + cap_h,
                Control::ProfileOrbit => self.profile_orbit_height(maxw) + cap_h,
                Control::ShellList => self.shell_list_height() + cap_h,
                Control::Intelligence => cap_h + self.px(124.0),
                Control::Pics(cards) => cap_h + cards.len().div_ceil(per_row) as f32 * (card_h + self.px(50.0) + gap) + self.px(10.0),
                Control::Actions(items) => cap_h + items.len().div_ceil(per_row) as f32 * (self.px(94.0) + gap) + self.px(10.0),
                Control::Choice(items) if specimens =>
                    self.material_strip_height(items,maxw) + self.stacked_frame_height(maxw) + self.px(28.0),
                Control::Choice(items) if frame => self.frame_choices_height(items, text_w),
                Control::Slider(..) if frame => self.px(38.0),
                Control::Slider(kind,..) if studio => self.px(if *kind==Slider::Motion {86.0}else{43.0}),
                Control::Strip(items) => cap_h + self.px(10.0) + wrap_count(&items.iter().map(|(text,_,_)|(self.fonts.measure(strong,text)+self.px(28.0)+1.0).ceil().min(maxw)).collect::<Vec<_>>(),self.px(10.0),maxw) as f32*self.px(44.0),
                Control::Cards(cards) => {
                    let rows = (cards.len() + per_row - 1) / per_row;
                    cap_h + rows as f32 * (card_h + gap) + self.px(14.0)
                }
                Control::Art(cards) => {
                    let rows = (cards.len() + per_row - 1) / per_row;
                    cap_h + rows as f32 * (card_h + self.px(50.0) + gap) + self.px(10.0)
                }
                Control::Tokens(items, true) if frame => {
                    let (cols, _, stride) = self.frame_token_grid(maxw, items.len());
                    cap_h + items.len().div_ceil(cols) as f32 * stride + self.px(6.0)
                }
                Control::Tokens(items, false) if frame => {
                    let (per, _, h, gap) = self.frame_swatches_grid(maxw, items.len());
                    items.len().div_ceil(per) as f32 * (h + gap) + self.px(10.0)
                }
                Control::Tokens(items, big) => {
                    let (tw, th) = if *big { (self.px(84.0), self.px(64.0) + self.px(34.0)) } else { (self.px(34.0), self.px(34.0)) };
                    let tg = if *big { self.px(16.0) } else { self.px(10.0) };
                    let per = ((maxw + tg) / (tw + tg)).floor().max(1.0) as usize;
                    let rows = (items.len().max(1) + per - 1) / per;
                    cap_h + rows as f32 * (th + tg) + self.px(10.0)
                }
                Control::Swatches(_) => self.px(12.0) * 2.0 + self.px(18.0) + self.px(m::HAIRLINE),
                // Prose wraps; a row grows with its lines.
                Control::Info(v) | Control::Help(v) => {
                    let lines = crate::reader::wrap(&self.fonts, ui, v, text_w).len().max(1);
                    self.px(10.0) * 2.0 + self.px(m::UI_PX) + self.px(m::HAIRLINE) + (lines as f32 - 1.0) * self.px(m::UI_PX * 1.5)
                }
                // Chips and buttons wrap when the column is narrow.
                Control::Choice(opts) => {
                    let widths: Vec<f32> = opts.iter().map(|(t, _, _)| self.fonts.measure(label, t) + self.px(20.0)).collect();
                    let lines = wrap_count(&widths, self.px(8.0), text_w);
                    self.px(10.0) * 2.0 + self.px(m::UI_PX) + self.px(m::HAIRLINE) + (lines as f32 - 1.0) * (self.px(m::LABEL_PX) + self.px(20.0))
                }
                Control::Buttons(items) => {
                    let widths: Vec<f32> = items.iter().map(|(t, _, _)| self.fonts.measure(strong, t) + self.px(24.0) + self.px(13.0) + self.px(8.0)).collect();
                    let lines = wrap_count(&widths, self.px(14.0), text_w);
                    self.px(10.0) * 2.0 + self.px(m::UI_PX) + self.px(m::HAIRLINE) + (lines as f32 - 1.0) * (self.px(m::LABEL_PX) + self.px(24.0))
                }
                Control::Tabs(rows) => self.px(8.0) + rows.len() as f32 * self.px(26.0) + self.px(12.0),
                Control::Caption => self.px(50.0),
                Control::Section => self.px(70.0),
                Control::Sources(items) => cap_h + self.px(30.0) + items.len() as f32 * self.px(32.0) + self.px(12.0),
                Control::Keys(keys, note) => {
                    let kw: f32 = (keys.iter().map(|k| self.fonts.measure(strong, k) + self.px(16.0) + self.px(10.0)).sum::<f32>() + self.px(8.0)).max(self.px(236.0));
                    let lines = crate::reader::wrap(&self.fonts, dim, note, if tiles {maxw} else {(maxw - label_w - kw).max(self.px(80.0))}).len().max(1);
                    self.px(10.0) * 2.0 + self.px(m::UI_PX) + self.px(m::HAIRLINE) + (lines as f32 - 1.0) * self.px(m::UI_PX * 1.5) + if tiles {self.px(34.0)} else {0.0}
                }
                _ => self.px(10.0) * 2.0 + self.px(m::UI_PX) + self.px(m::HAIRLINE),
            };
            let rh = rh + if stacked || matches!(control, Control::Info(_) | Control::Help(_)) { cap_h } else { 0.0 };
            // Help sits close under its setting.
            let rh = if matches!(control, Control::Help(_)) { rh - self.px(8.0) } else { rh };
            // Expanding the transparent margin can wrap rows above the
            // active slider. Keep its value and track inside the viewport.
            if frame && matches!(control, Control::Slider(kind, ..) if Some(kind) == resizing_frame) {
                let offset = y - y.clamp(top, (content.bottom() - rh).max(top));
                if offset != 0.0 {
                    p.scroll = (scroll + offset).max(0.0);
                    self.dirty = true;
                }
            }
            if self.settings_target == Some((p.section,self.look_tab,row_index)) {
                p.scroll=(y+scroll-top-self.px(16.0)).max(0.0);
                self.settings_target=None;
                self.settings_highlight=Some((p.section,self.look_tab,row_index,crate::clock::now()));
                self.dirty=true;
            }
            if self.settings_highlight.is_some_and(|(s,t,i,at)|s==p.section && t==self.look_tab && i==row_index && crate::clock::since(at).as_secs_f32()<3.0) {
                scene.rect(Rect::new(cx-self.px(8.0),y,maxw+self.px(16.0),rh),fade(self.surface.signal,0.1));
                scene.vline(cx-self.px(8.0),y,rh,self.px(3.0),self.surface.signal);
                self.dirty=true;
            }
            let control_kind = if matches!(control, Control::Strip(_) | Control::Caption | Control::Section) { 0 } else { 1 };
            let base = y + self.px(10.0) + self.px(m::UI_PX) - self.px(3.0) + if stacked || matches!(control, Control::Info(_) | Control::Help(_)) { cap_h } else { 0.0 } - if matches!(control, Control::Help(_)) { self.px(8.0) } else { 0.0 };
            // Headings: the space ends the part above, then the rule, then
            // the name, close over the part it names.
            if matches!(control, Control::Section) {
                // A rule across the column, then the part's name in ink:
                // the parts of the page read as parts, not one long list.
                scene.rect(Rect::new(cx, y + self.px(30.0), maxw, self.px(m::HAIRLINE)), t.ink);
                let head = Style { color: t.ink, px: self.px(12.0), tracking: self.px(1.4), ..strong };
                self.fonts.draw(scene, head, cx, y + self.px(58.0), &k);
                y += rh;
                continue;
            }
            if matches!(control, Control::Caption) {
                scene.hline(cx, y + self.px(18.0), maxw, self.px(m::HAIRLINE), t.tint);
                let cap = if studio {Style{font:self.f.serif,color:t.ink,px:self.px(21.0),tracking:0.0}} else {Style { color: t.dim, px: self.px(10.0), tracking: self.px(1.2), ..label }};
                let cap = if connections && self.assistants.editor.is_some() { Style { tracking: 0.0, ..cap } } else { cap };
                let heading=if studio {k.to_lowercase()}else{k};
                self.fonts.draw(scene, cap, cx, y + self.px(40.0), &heading);
                y += rh;
                continue;
            }
            if full {
                if !k.is_empty() && !matches!(control,Control::Disclosure(..)) {
                    let space = match &control {
                        Control::Slider(_, _, text) if frame => {
                            let value = text.split(" · ").next().unwrap_or(text);
                            (maxw - self.fonts.measure(label, value) - self.px(8.0)).max(1.0)
                        }
                        _ => maxw,
                    };
                    let heading = self.fit(control_label, &k, space);
                    self.fonts.draw(scene, control_label, cx, y + self.px(12.0), &heading);
                    if frame {
                        let note = match &control {
                            Control::Choice(_) if specimens => "Hover to preview · Click to apply",
                            Control::Tokens(_, true) => "Shared with Colors",
                            _ => "",
                        };
                        let x = cx + maxw - self.fonts.measure(dim, note);
                        if !note.is_empty() && x > cx + self.fonts.measure(control_label, &heading) + self.px(12.0) {
                            self.fonts.draw(scene, dim, x, y + self.px(12.0), note);
                        }
                    }
                }
            } else if cue.is_none() {
                self.fonts.draw(scene, control_label, cx, base, &k);
            }
            // In the studio, unlabelled rows run the full column.
            let vx = if full || (p.section == SEC_LOOK && k.is_empty()) { cx } else { cx + label_w };
            match control {
                Control::UpdateStatus(view)=>self.draw_update_status(scene,Rect::new(cx,y,maxw,rh),&view),
                Control::Disclosure(k,on)=>{
                    let r=Rect::new(cx,y,maxw,rh);
                    if r.contains(mx,my){scene.rect(r,fade(ink,0.04));}
                    let size=self.px(13.0);
                    self.fonts.draw_icon(scene,if on {icons::CARET_DOWN} else {icons::CARET_RIGHT},size,cx,y+self.px(16.0),ink);
                    let words=if k==0 {"PROFILE & RECOVERY"} else {"SUPPORT & PRIVACY"};
                    self.fonts.draw(scene,strong,cx+self.px(22.0),y+self.px(28.0),words);
                    self.settings_hits.push((r,Hit::UpdateDetails(k)));
                }
                Control::SavedCommand(i) => {
                    self.draw_saved_card(scene,Rect::new(cx,y,maxw,rh),i);
                }
                Control::AppIcons => {
                    let area = Rect::new(cx, y + cap_h, maxw, self.icon_choices_height(maxw));
                    self.draw_icon_choices(scene, area);
                    if std::mem::take(&mut self.studio.reveal_icon_menu) {
                        let delta = self.icon_menu_scroll_delta(area, content);
                        if delta != 0.0 {
                            p.scroll = (scroll + delta).max(0.0);
                            self.dirty = true;
                        }
                    }
                }
                Control::DrawerPreview => self.draw_drawer_preview(scene, Rect::new(cx, y+cap_h, maxw, self.drawer_preview_height())),
                Control::ProfileOrbit => self.draw_profile_orbit(scene, Rect::new(cx, y+cap_h, maxw, self.profile_orbit_height(maxw))),
                Control::ShellList => self.draw_shell_list(scene, Rect::new(cx, y+cap_h, maxw, self.shell_list_height())),
                Control::Intelligence => {
                    let w = maxw.min(self.px(520.0));
                    self.draw_intel_ring(scene, Rect::new(cx, y + cap_h, w, self.px(72.0)));
                    let line = self.fit(dim, self.intel_sends(), maxw);
                    self.fonts.draw(scene, dim, cx, y + cap_h + self.px(98.0), &line);
                }
                Control::Caption | Control::Section => {}
                Control::Pics(cards) => {
                    for (i, (name, caption, pic, hit, on)) in cards.into_iter().enumerate() {
                        let card = Rect::new(cx + (i % per_row) as f32 * (card_w + gap), y + cap_h + (i / per_row) as f32 * (card_h + self.px(50.0) + gap), card_w, card_h);
                        let target = Rect::new(card.x, card.y, card.w + self.px(6.0), card.h + self.px(50.0));
                        if target.bottom() > content.y && target.y < content.bottom() {
                            self.draw_pic_card(scene, card, &name, &caption, pic, on, hit);
                            self.settings_hits.push((target, hit));
                        }
                    }
                }
                Control::Actions(items) => {
                    for (i, (name, caption, icon, hit)) in items.into_iter().enumerate() {
                        let x = cx + (i % per_row) as f32 * (card_w + gap);
                        let cy = y + cap_h + (i / per_row) as f32 * (self.px(94.0) + gap);
                        let rest = Rect::new(x, cy + self.px(6.0), card_w, self.px(40.0));
                        // Hover lifts the button off its shadow, as the tiles and cards do.
                        let hot = rest.contains(mx, my) && scene.clip().is_none_or(|clip| clip.contains(mx, my));
                        let dur = self.motion.dur(120.0);
                        let h = self.hovers.entry(hover_key(&format!("action:{hit:?}"), 0)).or_insert_with(|| Hover { alpha: Anim::at(0.0), pulse: Anim::at(1.0), hot: false, since: crate::clock::now() });
                        if hot != h.hot {
                            h.hot = hot;
                            h.alpha.go(if hot { 1.0 } else { 0.0 }, dur);
                        }
                        let a = h.alpha.value();
                        if h.alpha.active() {
                            self.dirty = true;
                        }
                        let lift = self.px(2.0) * a;
                        let off = self.px(3.0) + lift;
                        let button = Rect::new(rest.x - lift, rest.y - lift, rest.w, rest.h);
                        let x = button.x;
                        scene.rect(Rect::new(button.x + off, button.y + off, button.w, button.h), ink);
                        scene.rect(button, t.paper);
                        scene.outline(button, self.px(m::STRUCTURE), ink);
                        self.fonts.draw_icon(scene, icon, self.px(16.0), x + self.px(10.0), button.y + self.px(12.0), ink);
                        let name = self.fit(label, &name, card_w - self.px(42.0));
                        self.fonts.draw(scene, label, x + self.px(34.0), button.y + self.px(24.0), &name);
                        for (line, text) in crate::reader::wrap(&self.fonts, dim, &caption, card_w).into_iter().take(3).enumerate() {
                            self.fonts.draw(scene, dim, rest.x, cy + self.px(63.0 + line as f32 * 12.0), &text);
                        }
                        self.settings_hits.push((rest, hit));
                    }
                }
                Control::Sources(items) => {
                    use crate::settings::workspace::Hit as W;
                    let top_y = y + cap_h;
                    let head = Style { color: t.dim, px: self.px(9.5), tracking: self.px(1.0), ..label };
                    let cols = [maxw * 0.40, maxw * 0.16, maxw * 0.16, maxw * 0.15, maxw * 0.13];
                    let mut xs = [cx; 5];
                    for i in 1..5 { xs[i] = xs[i - 1] + cols[i - 1]; }
                    for (i, h) in ["SOURCE", "BEFORE TYPING", "WHILE TYPING", "HOW MANY", "ORDER"].iter().enumerate() {
                        self.fonts.draw(scene, head, xs[i], top_y + self.px(18.0), h);
                    }
                    scene.hline(cx, top_y + self.px(26.0), maxw, self.px(m::HAIRLINE), ink);
                    let n = items.len();
                    for (k, (src, home, search, count)) in items.into_iter().enumerate() {
                        let ry = top_y + self.px(30.0) + k as f32 * self.px(32.0);
                        let mid = ry + self.px(16.0);
                        let off = !home && !search;
                        self.fonts.draw(scene, Style { color: if off { t.dim } else { ink }, ..ui }, xs[0], mid + self.px(4.0), &self.fit(ui, src.name(), cols[0] - self.px(8.0)));
                        for (col, on, which) in [(1, home, 0u8), (2, search, 1u8)] {
                            let b = Rect::new(xs[col], mid - self.px(8.0), self.px(16.0), self.px(16.0));
                            if on { scene.rect(b, ink); self.fonts.draw_icon(scene, icons::CHECK, self.px(12.0), b.x + self.px(2.0), b.y + self.px(2.0), t.paper); } else { scene.outline(b, self.px(m::HAIRLINE), ink); }
                            self.settings_hits.push((Rect::new(b.x - self.px(6.0), ry, cols[col] - self.px(4.0), self.px(32.0)), Hit::Workspace(W::Source(src, which))));
                        }
                        // − n +
                        let bw = self.px(18.0);
                        let minus = Rect::new(xs[3], mid - self.px(9.0), bw, self.px(18.0));
                        let plus = Rect::new(xs[3] + bw + self.px(22.0), mid - self.px(9.0), bw, self.px(18.0));
                        for (r, word, hit) in [(minus, "−", W::Count(src, -1)), (plus, "+", W::Count(src, 1))] {
                            scene.outline(r, self.px(m::HAIRLINE), ink);
                            let w = self.fonts.measure(ui, word);
                            self.fonts.draw(scene, ui, r.x + (r.w - w) * 0.5, r.y + self.px(13.5), word);
                            self.settings_hits.push((r, Hit::Workspace(hit)));
                        }
                        let num = count.to_string();
                        let w = self.fonts.measure(strong, &num);
                        self.fonts.draw(scene, strong, minus.right() + (self.px(22.0) - w) * 0.5, mid + self.px(4.0), &num);
                        // ↑ ↓
                        for (j, (icon, d)) in [(icons::CARET_DOWN, -1i8), (icons::CARET_DOWN, 1i8)].iter().enumerate() {
                            let r = Rect::new(xs[4] + j as f32 * (bw + self.px(4.0)), mid - self.px(9.0), bw, self.px(18.0));
                            let usable = (*d < 0 && k > 0) || (*d > 0 && k + 1 < n);
                            scene.outline(r, self.px(m::HAIRLINE), if usable { ink } else { t.tint });
                            let word = if *d < 0 { "↑" } else { "↓" };
                            let _ = icon;
                            let w = self.fonts.measure(ui, word);
                            self.fonts.draw(scene, Style { color: if usable { ink } else { t.dim }, ..ui }, r.x + (r.w - w) * 0.5, r.y + self.px(13.5), word);
                            if usable { self.settings_hits.push((r, Hit::Workspace(W::Move(src, *d)))); }
                        }
                        scene.hline(cx, ry + self.px(32.0), maxw, self.px(m::HAIRLINE), t.tint);
                    }
                }
                Control::Stepper(value, minus, plus) => {
                    let bw = self.px(22.0);
                    let r1 = Rect::new(vx, base - self.px(15.0), bw, self.px(20.0));
                    let vw = self.fonts.measure(strong, &value).max(self.px(24.0)) + self.px(16.0);
                    let r2 = Rect::new(r1.right() + vw, r1.y, bw, r1.h);
                    for (r, word, hit) in [(r1, "−", minus), (r2, "+", plus)] {
                        scene.outline(r, self.px(m::HAIRLINE), ink);
                        let w = self.fonts.measure(ui, word);
                        self.fonts.draw(scene, ui, r.x + (r.w - w) * 0.5, r.y + self.px(14.5), word);
                        self.settings_hits.push((r, hit));
                    }
                    let w = self.fonts.measure(strong, &value);
                    self.fonts.draw(scene, strong, r1.right() + (vw - w) * 0.5, base, &value);
                }
                Control::Choice(items) if specimens => {
                    let strip = Rect::new(cx, y + cap_h, maxw, self.material_strip_height(&items,maxw));
                    self.material_strip(scene, strip, &items);
                    let preview = Rect::new(cx, strip.bottom() + self.px(10.0), maxw, self.stacked_frame_height(maxw));
                    if content.intersect(&preview).h > 0.0 {
                        self.draw_frame_preview(scene, preview);
                        scene.layer(Some(content));
                    }
                }
                Control::Choice(items) if frame => {
                    self.draw_frame_choices(scene, Rect::new(vx, y + cap_h, text_w, rh - cap_h), items);
                }
                Control::Slider(kind,v,text) if studio => {
                    self.studio_slider(scene,Rect::new(vx,y+cap_h+self.px(4.0),text_w,rh-cap_h),kind,v,&text);
                    if kind==Slider::Motion {
                        self.studio_motion(scene,Rect::new(vx,y+cap_h+self.px(38.0),text_w,self.px(44.0)));
                    }
                }
                Control::Strip(items) => {
                    // Neobrutal tab strip: outlined chips, the current one filled with a hard shadow.
                    let mut x = cx;
                    let ch = self.px(34.0);
                    let mut sy = y + cap_h + self.px(5.0);
                    for (text, hit, on) in items {
                        let w = (self.fonts.measure(strong, &text) + self.px(28.0) + 1.0).ceil().min(maxw);
                        if x > cx && x+w > cx+maxw {x=cx;sy+=self.px(44.0);}
                        let text=self.fit(strong,&text,(w-self.px(28.0)).max(1.0));
                        let chip = Rect::new(x, sy, w, ch);
                        let hot = chip.contains(self.mouse.0, self.mouse.1);
                        let off = if on { self.px(4.0) } else if hot { self.px(3.0) } else { 0.0 };
                        if off > 0.0 {
                            scene.rect(Rect::new(chip.x + off, chip.y + off, chip.w, chip.h), if on { self.surface.signal } else { ink });
                        }
                        scene.rect(chip, if on { ink } else { t.paper });
                        scene.outline(chip, self.px(m::STRUCTURE), ink);
                        let st = Style { color: if on { self.on_fill(ink) } else { ink }, ..strong };
                        self.fonts.draw(scene, st, x + self.px(14.0), sy + ch / 2.0 + self.px(4.0), &text);
                        self.settings_hits.push((chip, hit));
                        x += w + self.px(10.0);
                    }
                }
                Control::Cards(cards) => {
                    for (n,sample) in cards.into_iter().enumerate() {
                        let x=cx+(n%per_row) as f32*(card_w+gap);
                        let cy=y+cap_h+self.px(7.0)+(n/per_row) as f32*(card_h+gap);
                        let card=Rect::new(x,cy,card_w,card_h);
                        if card.bottom()>=content.y && card.y<content.bottom() {
                            let trial = self.studio.gallery.trial.as_ref().is_some_and(|t| t.name == sample.theme.name);
                            self.workspace_theme_card(scene, card, sample.index, &sample.theme, sample.selected, trial, sample.pinned);
                        }
                    }
                }
                Control::Art(cards) => {
                    let mut x = cx;
                    let mut cy = y + cap_h;
                    let mut n = 0;
                    for (key, name, says, hit, on, builtin) in cards {
                        if n > 0 && n % per_row == 0 {
                            x = cx;
                            cy += card_h + self.px(50.0) + gap;
                        }
                        let card = Rect::new(x, cy, card_w, card_h);
                        if card.bottom() + self.px(50.0) > content.y && card.y < content.bottom() {
                            self.draw_art_card(scene, card, &key, &name, &says, on, builtin, hit);
                            self.settings_hits.push((Rect::new(card.x, card.y, card.w + self.px(6.0), card.h + self.px(50.0)), hit));
                        }
                        x += card_w + gap;
                        n += 1;
                    }
                }
                Control::Tokens(items, true) if frame => {
                    self.draw_frame_tokens(scene, Rect::new(cx, y + cap_h, maxw, rh - cap_h), items);
                }
                Control::Tokens(items, false) if frame => {
                    self.draw_frame_swatches(scene, Rect::new(cx, y, maxw, rh), items);
                }
                Control::Tokens(items, big) => {
                    let (tw, th) = if big { (self.px(84.0), self.px(64.0)) } else { (self.px(34.0), self.px(34.0)) };
                    let tg = if big { self.px(16.0) } else { self.px(10.0) };
                    let per = ((maxw + tg) / (tw + tg)).floor().max(1.0) as usize;
                    let cols=per.min(items.len().max(1));
                    let tw=if big && studio {((maxw+tg)/cols as f32-tg).floor().min(self.px(165.0))} else {tw};
                    let row_h = if big { th + self.px(34.0) + tg } else { th + tg };
                    let mut x = cx;
                    let mut ty = y + cap_h;
                    for (n, (name, color, caption, hit, on)) in items.into_iter().enumerate() {
                        if n > 0 && n % per == 0 {
                            x = cx;
                            ty += row_h;
                        }
                        let tile = Rect::new(x, ty, tw, th);
                        let hk = hover_key(&format!("tok:{hit:?}"), row_index * 256 + n);
                        self.draw_tile(scene, tile, color, on, hk);
                        if color.is_none() {
                            // An empty tile says what it does: add, remove, or none.
                            let icon = match name.as_str() { "ADD" => Some(icons::PLUS), "REMOVE" => Some(icons::MINIMIZE), "NONE" => Some(icons::CLOSE), _ => None };
                            if let Some(icon) = icon {
                                let isz = (th * 0.4).round();
                                self.fonts.draw_icon(scene, icon, isz, tile.x + ((tw - isz) / 2.0).round(), tile.y + ((th - isz) / 2.0).round(), ink);
                            }
                        }
                        if big {
                            let nm = self.fit(label, &name, tw + self.px(8.0));
                            self.fonts.draw(scene, Style { color: ink, ..label }, x, ty + th + self.px(18.0), &nm);
                            let cp = self.fit(dim, &caption, tw + self.px(8.0));
                            self.fonts.draw(scene, dim, x, ty + th + self.px(31.0), &cp);
                        }
                        self.settings_hits.push((Rect::new(tile.x - self.px(2.0), tile.y - self.px(2.0), tile.w + self.px(8.0), tile.h + self.px(8.0) + if big { self.px(30.0) } else { 0.0 }), hit));
                        x += tw + tg;
                    }
                }
                Control::Info(v) => {
                    let mut ly = base;
                    for line in crate::reader::wrap(&self.fonts, ui, &v, text_w) {
                        self.fonts.draw(scene, ui, vx, ly, &line);
                        ly += self.px(m::UI_PX * 1.5);
                    }
                }
                Control::Help(v) => {
                    let st = Style { color: if studio {surface::mix(t.paper,t.ink,0.75)}else{t.dim}, ..ui };
                    let mut ly = base;
                    for line in crate::reader::wrap(&self.fonts, st, &v, text_w) {
                        self.fonts.draw(scene, st, vx, ly, &line);
                        ly += self.px(m::UI_PX * 1.5);
                    }
                }
                Control::Keys(keys, note) => {
                    // Keycaps: outlined, a hard shadow, a + between; the note after.
                    let mut x = vx;
                    let ch = self.px(m::LABEL_PX) + self.px(12.0);
                    let cy = base - self.px(m::LABEL_PX) - self.px(6.0);
                    for (i, k) in keys.iter().enumerate() {
                        if i > 0 {
                            self.fonts.draw(scene, dim, x, base - self.px(1.0), "+");
                            x += self.px(10.0);
                        }
                        let w = self.fonts.measure(strong, k) + self.px(16.0);
                        let cap = Rect::new(x, cy, w, ch);
                        scene.rect(Rect::new(cap.x + self.px(2.0), cap.y + self.px(2.0), cap.w, cap.h), ink);
                        scene.rect(cap, t.paper);
                        scene.outline(cap, self.px(m::HAIRLINE), ink);
                        self.fonts.draw(scene, strong, x + self.px(8.0), base - self.px(1.0), k);
                        x += w + self.px(6.0);
                    }
                    // The notes line up in a column when the caps allow.
                    x = (x + self.px(8.0)).max(vx + self.px(236.0));
                    let mut ly = if tiles {base+self.px(34.0)} else {base};
                    if tiles {x=vx;}
                    for line in crate::reader::wrap(&self.fonts, dim, &note, (cx + maxw - x).max(self.px(80.0))) {
                        self.fonts.draw(scene, dim, x, ly, &line);
                        ly += self.px(m::UI_PX * 1.5);
                    }
                }
                Control::Cue(i, enabled, _) => {
                    self.draw_sound_cue(scene, Rect::new(cx, y, maxw, rh), cue.unwrap(), i, &k, enabled);
                }
                Control::Tabs(rows) => {
                    // A 248px sidebar in miniature, one row per result.
                    let sw = self.px(248.0);
                    let rh_row = self.px(26.0);
                    let x0 = vx;
                    let mut ry = y + self.px(4.0);
                    scene.outline(Rect::new(x0, ry, sw, rh_row * rows.len() as f32), self.px(m::HAIRLINE), t.tint);
                    for (bg, sig, title, child) in rows {
                        let rr = Rect::new(x0, ry, sw, rh_row);
                        if let Some(b) = bg {
                            scene.rect(rr, b);
                        }
                        scene.rect(Rect::new(x0, ry, self.px(2.0), rh_row), sig.unwrap_or(t.dim));
                        let tx = x0 + if child { self.px(26.0) } else { self.px(12.0) };
                        if child {
                            scene.vline(x0 + self.px(14.0), ry, rh_row, self.px(m::HAIRLINE), t.dim);
                        }
                        let st = Style { color: ink, ..label };
                        self.fonts.draw(scene, st, tx, ry + self.px(17.0), &title);
                        ry += rh_row;
                    }
                }
                Control::Choice(opts) => {
                    let mut x = vx;
                    let mut cb = base;
                    for (text, hit, on) in opts {
                        let w = (self.fonts.measure(label, &text) + self.px(20.0)).min(text_w.max(1.0));
                        if x > vx && x + w > cx + maxw {
                            x = vx;
                            cb += self.px(m::LABEL_PX) + self.px(20.0);
                        }
                        let base = cb;
                        let chip = Rect::new(x, base - self.px(m::LABEL_PX) - self.px(6.0), w, self.px(m::LABEL_PX) + self.px(12.0));
                        if on {
                            scene.rect(chip, ink);
                        } else if studio {
                            let hot=self.studio_hover(scene, chip,hover_key(&format!("studio-choice:{hit:?}"),row_index));
                            scene.rect(chip,surface::mix(t.paper,ink,0.06+0.08*hot));
                            scene.outline(chip,self.px(1.0),fade(ink,0.27+0.45*hot));
                        } else {
                            scene.outline(chip, self.px(m::HAIRLINE), ink);
                        }
                        let st = Style { color: if on { self.on_fill(ink) } else { ink }, ..label };
                        let text=self.fit(st,&text,(chip.w-self.px(19.0)).max(1.0));
                        self.fonts.draw(scene, st, x + self.px(10.0), base - self.px(1.0), &text);
                        self.settings_hits.push((chip, hit));
                        x += w + self.px(8.0);
                    }
                }
                Control::Slider(kind, v, text) => {
                    let bw = self.px(200.0).min((text_w - self.px(100.0)).max(self.px(40.0)));
                    let bar = Rect::new(vx, base - self.px(6.0), bw, self.px(2.0));
                    scene.rect(bar, t.tint);
                    scene.rect(Rect::new(vx, bar.y, bw * v, bar.h), self.surface.signal);
                    let knob = self.px(10.0);
                    scene.rect(Rect::new(vx + bw * v - knob / 2.0, bar.y - knob / 2.0 + bar.h / 2.0, knob, knob), ink);
                    self.settings_hits.push((Rect::new(vx - knob, bar.y - self.px(12.0), bw + 2.0 * knob, self.px(26.0)), Hit::Slider(kind, vx, bw)));
                    let ts = self.fit(dim, &text, text_w - bw - self.px(20.0));
                    self.fonts.draw(scene, dim, vx + bw + self.px(20.0), base, &ts);
                }
                Control::Swatches(items) => {
                    let sz = self.px(18.0);
                    let mut x = vx;
                    let sy = y + self.px(12.0);
                    for (c, hit, on) in items {
                        let sw = Rect::new(x, sy, sz, sz);
                        match c {
                            Some(c) => scene.rect(sw, c),
                            None => {
                                scene.outline(sw, self.px(m::HAIRLINE), ink);
                                // "none": a diagonal hairline.
                                scene.push(nus_render::Instance::hazard(sw, sz, t.tint, t.paper, sz * 2.0));
                            }
                        }
                        if on {
                            scene.outline(Rect::new(x - self.px(3.0), sy - self.px(3.0), sz + self.px(6.0), sz + self.px(6.0)), self.px(m::STRUCTURE), ink);
                        }
                        self.settings_hits.push((Rect::new(x - self.px(4.0), sy - self.px(4.0), sz + self.px(8.0), sz + self.px(8.0)), hit));
                        x += sz + self.px(12.0);
                    }
                }
                Control::Buttons(items) => {
                    let mut x = vx;
                    let mut cb = base;
                    for (text, icon, hit) in items {
                        let isz = self.px(13.0);
                        let w = (self.fonts.measure(strong, &text) + self.px(24.0) + isz + self.px(8.0)).min(maxw);
                        if x > vx && x + w > cx + maxw {
                            x = vx;
                            cb += self.px(m::LABEL_PX) + self.px(24.0);
                        }
                        let base = cb;
                        let b = Rect::new(x, base - self.px(m::LABEL_PX) - self.px(8.0), w, self.px(m::LABEL_PX) + self.px(16.0));
                        scene.rect(Rect::new(b.x + self.px(3.0), b.y + self.px(3.0), b.w, b.h), ink);
                        let primary=p.section==14 && (matches!(hit,Hit::UpdateInstall|Hit::UpdateConfirm) || hit==Hit::UpdateCheck && !crate::updates::status().available);
                        let col=if primary {self.on_fill(ink)} else {ink};
                        scene.rect(b, if primary {ink} else {t.paper});
                        scene.outline(b, self.px(m::STRUCTURE), ink);
                        self.fonts.draw_icon(scene, icon, isz, x + self.px(12.0), base - isz + self.px(2.0), col);
                        let text=self.fit(strong,&text,(w-self.px(24.0)-isz-self.px(8.0)).max(1.0));
                        self.fonts.draw(scene, Style{color:col,..strong}, x + self.px(12.0) + isz + self.px(8.0), base, &text);
                        self.settings_hits.push((b, hit));
                        x += w + self.px(14.0);
                    }
                }
            }
            if !frame && !matches!(control_kind, 0) && !helped[row_index] {
                scene.hline(cx, y + rh - self.px(m::HAIRLINE), maxw, self.px(m::HAIRLINE), t.tint);
            }
            if last_cell { y += rh; }
        }
        // Remember the reach so the wheel can clamp.
        self.settings_scroll_max = (y + scroll - content.bottom() + self.px(32.0)).max(0.0);
        if startup {
            if let Some(pos) = self.start_workspace.scroll_to.take() { p.scroll = pos; }
        } else if terminal {
            if let Some(pos) = self.terminal_workspace.scroll_to.take() { p.scroll = pos; }
        }
        if p.scroll > self.settings_scroll_max {
            p.scroll = self.settings_scroll_max;
            self.dirty = true;
        }
        {
            let moving = self.gliding(crate::scrolling::Glider::Settings(self.drawing_tab));
            let reach = self.settings_scroll_max + content.h;
            self.draw_thumb(scene, content, scroll, reach, moving);
        }
        scene.layer(None);
        // Hits above or below the column are unreachable.
        for (hr, _) in self.settings_hits.iter_mut().skip(content_hit_start) {
            *hr = hr.intersect(&content);
        }
        self.settings_hits.retain(|(hr, _)| hr.w > 0.0 && hr.h > 0.0);
        // A preview shortcut may also appear in the inspector. Preserve
        // its exact position so Tab can advance past the second instance.
        let still_focused = self.settings_focus.and_then(|i| self.settings_hits.get(i)).map(|(_, h)| *h) == prior_focus;
        if studio || ((startup || terminal) && !still_focused) {
            self.settings_focus = prior_focus.and_then(|hit| self.settings_hits.iter().position(|(_, h)| {
                match (hit, *h) {
                    (Hit::FrameInspect(..), Hit::FrameInspect(..)) => true,
                    (Hit::Slider(a, ..), Hit::Slider(b, ..)) if startup || frame || matches!(self.look_tab, LOOK_FONTS | LOOK_CURSOR) => a == b,
                    _ => *h == hit,
                }
            }));
        }
        // Scrolling or resizing can hide the recorder without a click.
        if self.hotkey_recording && !self.settings_hits.iter().any(|(_, h)| *h == Hit::HatchRecord) {
            self.hotkey_recording = false;
        }
        if let Some((r,_))=self.settings_focus.and_then(|i|self.settings_hits.get(i)){scene.outline(*r,self.px(3.0),self.surface.signal);}

        // RULES: the file itself, as far as it fits.
        if p.section == RULES {
            y += self.px(16.0);
            let code = Style { font: self.f.ui, px: self.px(11.5), color: ink, tracking: 0.0 };
            let lh = self.px(11.5 * 1.55);
            let src = self.rules.source.clone();
            let clip = Rect::new(cx, y, maxw, (r.bottom() - y - self.px(20.0)).max(0.0)).intersect(&content);
            scene.layer(Some(clip));
            let mut ly = y + self.px(12.0);
            for (n, line) in src.lines().enumerate() {
                if ly > clip.bottom() {
                    break;
                }
                self.fonts.draw(scene, Style { color: t.dim, ..code }, cx, ly, &format!("{:>3}", n + 1));
                let mut x = cx + self.px(36.0);
                let limit = cx + maxw;
                for (kind, tok) in luau_tokens(line) {
                    let color = match kind {
                        Tok::Comment => t.dim,
                        Tok::Keyword => crate::theme_edit::from_rgb(t.ansi[12]),
                        Tok::Str => crate::theme_edit::from_rgb(t.ansi[10]),
                        Tok::Num => crate::theme_edit::from_rgb(t.ansi[13]),
                        Tok::Name => crate::theme_edit::from_rgb(t.ansi[11]),
                        Tok::Plain => ink,
                    };
                    if x >= limit {
                        break;
                    }
                    x += self.fonts.draw(scene, Style { color, ..code }, x, ly, &tok);
                }
                ly += lh;
            }
            scene.layer(None);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tok {
    Comment,
    Keyword,
    Str,
    Num,
    Name,
    Plain,
}

/// A small Luau tokenizer for the RULES listing: comments, strings,
/// numbers, keywords, the name after `function`.
fn luau_tokens(line: &str) -> Vec<(Tok, String)> {
    const KW: [&str; 16] = ["function", "end", "if", "then", "else", "elseif", "return", "local", "and", "or", "not", "nil", "true", "false", "for", "in"];
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut after_function = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            out.push((Tok::Comment, chars[i..].iter().collect()));
            break;
        }
        if c == '"' || c == '\'' {
            let q = c;
            let mut j = i + 1;
            while j < chars.len() && chars[j] != q {
                j += 1;
            }
            let end = (j + 1).min(chars.len());
            out.push((Tok::Str, chars[i..end].iter().collect()));
            i = end;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                j += 1;
            }
            out.push((Tok::Num, chars[i..j].iter().collect()));
            i = j;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            let kind = if KW.contains(&word.as_str()) {
                Tok::Keyword
            } else if after_function {
                Tok::Name
            } else {
                Tok::Plain
            };
            after_function = word == "function";
            out.push((kind, word));
            i = j;
            continue;
        }
        let mut j = i;
        while j < chars.len() && !(chars[j].is_alphanumeric() || chars[j] == '_' || chars[j] == '"' || chars[j] == '\'' || (chars[j] == '-' && chars.get(j + 1) == Some(&'-'))) {
            j += 1;
        }
        if j == i {
            j = i + 1;
        }
        if !chars[i..j].iter().all(|c| c.is_whitespace()) {
            after_function = false;
        }
        out.push((Tok::Plain, chars[i..j].iter().collect()));
        i = j;
    }
    out
}

#[path = "settings_ports_files.rs"]
mod ports_files;

#[path = "settings_catalog.rs"]
mod catalog;

#[path = "settings_search.rs"]
mod search;

fn default_pip_skip() -> u16 { 10 }

#[test]
fn sync_account_action_distinguishes_signed_in_and_unconfigured_builds() {
    assert_eq!(git_account_action(false, true), "Sign in");
    assert_eq!(git_account_action(false, false), "Git account");
    for browser_sign_in in [true, false] {
        assert_eq!(git_account_action(true, browser_sign_in), "Change account");
    }
}

#[cfg(test)]
mod sky_view_identity_tests {
    use super::*;
    #[test]
    fn preview_identity_is_stable_and_separate_from_home_panes() {
        let sky = art_preview_view_id("sky");
        assert_eq!(sky, art_preview_view_id(&String::from("sky")));
        assert_ne!(sky, art_preview_view_id("my-sky"));
        assert_eq!(sky >> 63, 1);
    }
}

#[cfg(test)]
mod sky_weather_preferences_tests {
    use super::*;
    #[test]
    fn weather_requires_explicit_consent_even_with_a_saved_place() {
        let previous: Behavior = serde_json::from_value(serde_json::json!({"place":[10.0,20.0]})).unwrap();
        assert!(!previous.sky_weather);
        assert!(!Behavior::default().sky_weather);
        let enabled: Behavior = serde_json::from_value(serde_json::json!({"sky_weather":true,"place":[10.0,20.0]})).unwrap();
        assert!(enabled.sky_weather);
        let saved = serde_json::to_value(enabled).unwrap();
        assert_eq!(saved["sky_weather"], true);
        assert_eq!(saved["place"], serde_json::json!([10.0,20.0]));
    }
}

#[cfg(test)]
mod pip_preferences_tests {
    use super::*;
    #[test]
    fn partial_behavior_keeps_explicit_values_and_initializes_missing_fields() {
        let value:Behavior=serde_json::from_value(serde_json::json!({"pip_skip_seconds":17,"hatch_background":false})).unwrap();
        assert_eq!(value.pip_skip_seconds,17);assert!(!value.hatch_background);assert_eq!(value.links,Behavior::default().links);
        let empty:Behavior=serde_json::from_str("{}").unwrap();assert_eq!(empty.pip_skip_seconds,10);
        assert!(serde_json::from_str::<Behavior>(r#"{"pip_skip_seconds":{}}"#).is_err());
        assert!(serde_json::from_str::<Behavior>(r#"{"pip_skip_seconds":[]}"#).is_err());
    }
}

#[cfg(test)]
mod caret_preferences_tests {
    use super::*;

    #[test]
    fn new_profiles_blink_with_a_quiet_glow() {
        let prefs = CursorPrefs::default();
        assert_eq!(prefs.blink, Blink::AfterIdle);
        assert_eq!(prefs.period, 1200);
        assert_eq!(prefs.shape, CursorShapePref::Shell);
        assert_eq!(prefs.glow, 0.55);
        assert_eq!(prefs.hdr_gain, 1.5);
    }

    #[test]
    fn saved_carets_gain_light_defaults_without_overwriting_explicit_choices() {
        let old = serde_json::json!({
            "shape": "Underline", "blink": "Never", "period": 720,
            "color": "Signal", "motion": "Glide", "weight": 3.0,
            "hollow_unfocused": false, "hide_while_typing": false, "smear": 0.4
        });
        let prefs: CursorPrefs = serde_json::from_value(old).unwrap();
        assert_eq!(prefs.blink, Blink::Never);
        assert_eq!(prefs.period, 1440);
        assert_eq!(prefs.cadence_version, 1);
        assert_eq!(prefs.shape, CursorShapePref::Underline);
        assert_eq!(prefs.glow, 0.55);
        assert_eq!(prefs.hdr_gain, 1.5);
        let mut updated = serde_json::to_value(prefs).unwrap();
        updated["glow"] = serde_json::json!(0.0);
        updated["hdr_gain"] = serde_json::json!(1.0);
        let explicit: CursorPrefs = serde_json::from_value(updated).unwrap();
        assert_eq!(explicit.glow, 0.0);
        assert_eq!(explicit.hdr_gain, 1.0);
        assert_eq!(explicit.period, 1440);
    }

    #[test]
    fn current_cycle_roundtrips_without_migrating_twice() {
        let encoded = serde_json::to_string(&CursorPrefs::default()).unwrap();
        let prefs: CursorPrefs = serde_json::from_str(&encoded).unwrap();
        assert_eq!(prefs.period, 1200);
        assert_eq!(prefs.cadence_version, 1);
    }
}

fn default_swipe_reach() -> u16 {
    180
}

impl App {
    fn update_status_height(&self, view:&crate::updates::Presentation, width:f32) -> f32 {
        let title=Style{font:self.f.serif,px:self.px(30.0),color:self.theme.ink,tracking:0.0};
        let lines=crate::reader::wrap(&self.fonts,title,&view.title,width).len().max(1);
        let detail=if view.detail.is_empty(){0}else{crate::reader::wrap(&self.fonts,self.ui(),&view.detail,width).len().max(1)};
        let version=crate::reader::wrap(&self.fonts,self.ui(),&format!("Running {}",crate::updates::CURRENT),width).len().max(1);
        let checked=crate::reader::wrap(&self.fonts,self.label(),&view.checked,width).len().max(1);
        self.px(66.0+checked as f32*12.0+lines as f32*32.0+(detail+version) as f32*m::UI_PX*1.5)
    }
    fn draw_update_status(&mut self, scene:&mut Scene, rect:Rect, view:&crate::updates::Presentation) {
        let ink=self.theme.ink;
        let label=self.label();let ui=self.ui();
        self.fonts.draw(scene,Style{color:self.theme.dim,..label},rect.x,rect.y+self.px(16.0),if crate::updates::CURRENT.contains("dev") {"DEVELOPMENT BUILD"} else if crate::updates::CURRENT.contains("-rc.") {"RELEASE CANDIDATE · PREVIEW CHANNEL"} else if crate::updates::CURRENT.contains('-') {"PREVIEW CHANNEL"} else {"STABLE CHANNEL"});
        let title=Style{font:self.f.serif,px:self.px(30.0),color:ink,tracking:0.0};
        let mut y=rect.y+self.px(52.0);
        for line in crate::reader::wrap(&self.fonts,title,&view.title,rect.w){self.fonts.draw(scene,title,rect.x,y,&line);y+=self.px(32.0);}
        for line in crate::reader::wrap(&self.fonts,ui,&format!("Running {}",crate::updates::CURRENT),rect.w){self.fonts.draw(scene,ui,rect.x,y,&line);y+=self.px(m::UI_PX*1.5);}
        for line in crate::reader::wrap(&self.fonts,ui,&view.detail,rect.w).into_iter().filter(|s|!s.is_empty()){self.fonts.draw(scene,Style{color:self.theme.dim,..ui},rect.x,y,&line);y+=self.px(m::UI_PX*1.5);}
        for line in crate::reader::wrap(&self.fonts,label,&view.checked,rect.w){self.fonts.draw(scene,Style{color:self.theme.dim,..label},rect.x,y+self.px(12.0),&line);y+=self.px(12.0);}
    }
}
