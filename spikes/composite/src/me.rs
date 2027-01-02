//! You, on this machine. A name, a face (the initial in the signal, an
//! emoji, or profile/avatar.png), the day it began, and this device's
//! name for sync. `profile/me.json` — a file in a folder, and that is the
//! whole account: no server behind it, nothing counted, nothing sent.
//!
//! The card rises from the avatar in the footer. The first time it walks
//! you through creating a profile, joining one, or staying local. A join
//! asks for the device name and restores the profile. After that it is the
//! profile at a glance: the face, the name, a day-count badge, the rows,
//! and MORE for the full page under settings.
//!
//! How it lives, three ways: here, a folder on this machine and nothing
//! leaves; carried by a folder your OS already syncs; or carried by a
//! private repo on a forge — GitHub signed into from the card or with a
//! token, Forgejo, Gitea or GitLab with a token.
//! The last two share a key you copy; only ciphertext goes anywhere.

pub(crate) mod emoji_picker;

#[path = "sync_panel.rs"]
pub(crate) mod sync_panel;
use sync_panel::{Page, Tool};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use nus_render::text::{icons, Style};
use nus_render::theme::metric as m;
use nus_render::{Rect, Scene, Theme};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key as WKey, NamedKey};

use crate::anim::{base, Anim};
use crate::app::{fade, hover_key, App, Caps};

// ── The file ─────────────────────────────────────────────────────────────

/// What stands in for you in the footer.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Face {
    /// The initial of the name, in the signal.
    #[default]
    Initial,
    /// An emoji (or any short string).
    Emoji(String),
    /// profile/avatar.png.
    Picture,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Me {
    pub name: String,
    #[serde(default)]
    pub face: Face,
    /// YYYY-MM-DD, the day the profile began.
    pub created: String,
}

fn profile_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile")
}

fn me_path() -> PathBuf {
    profile_dir().join("me.json")
}

/// The fine print's version. Raise it when the privacy notes or the terms
/// change in a way people should see again; the walk then asks once more.
pub const TERMS_VERSION: u32 = 1;

fn agreed_path() -> PathBuf {
    profile_dir().join("agreed")
}

/// Whether this profile has agreed to the current fine print.
pub fn agreed() -> bool {
    std::fs::read_to_string(agreed_path()).ok().and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<u32>().ok())).is_some_and(|v| v >= TERMS_VERSION)
}

fn agree() -> std::io::Result<()> {
    crate::store::write_atomic(&agreed_path(), format!("{TERMS_VERSION} {}\n", today()).as_bytes())
}

/// The fine print, as shipped: the repository's own documents, compiled in,
/// so what you agree to is exactly what the source says.
const PRIVACY: &str = include_str!("../../../docs/PRIVACY_AND_DIAGNOSTICS.md");
const LICENSE: &str = include_str!("../../../LICENSE");
const NOTICE: &str = include_str!("../../../NOTICE");

/// Plain lines from Markdown: headings, emphasis, code marks and table
/// rules dropped; a table row read as its cells.
fn plain(md: &str) -> Vec<String> {
    // Source lines are hard-wrapped; a paragraph is read back as one line
    // so it wraps to the card. Headings, list items and table rows stand alone.
    let mut out: Vec<String> = Vec::new();
    let mut para = String::new();
    let flush = |para: &mut String, out: &mut Vec<String>| {
        if !para.is_empty() {
            out.push(std::mem::take(para));
        }
    };
    for line in md.lines() {
        let t = line.trim();
        let clean = |s: &str| s.replace("**", "").replace('`', "");
        if t.is_empty() {
            flush(&mut para, &mut out);
            out.push(String::new());
        } else if t.starts_with('|') {
            flush(&mut para, &mut out);
            if !t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                out.push(clean(&t.trim_matches('|').split('|').map(str::trim).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(" — ")));
            }
        } else if t.starts_with('#') {
            flush(&mut para, &mut out);
            out.push(clean(t.trim_start_matches('#').trim()).to_uppercase());
        } else if t.starts_with("- ") || t.starts_with("* ") {
            flush(&mut para, &mut out);
            para = format!("· {}", clean(&t[2..]));
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(&clean(t));
        }
    }
    flush(&mut para, &mut out);
    out.dedup_by(|a, b| a.is_empty() && b.is_empty());
    out
}

/// The three documents, with a line on top that says what each is.
pub(crate) fn fine_print(tab: u8) -> (&'static str, Vec<String>) {
    match tab {
        0 => ("nus has no account and sends no usage data. Your profile stays on this machine unless you turn on sync, which encrypts it first. The full notes follow.", plain(PRIVACY)),
        1 => ("nus is free software under the MIT License. These are its terms: use it, change it, share it; it comes with no warranty.", plain(LICENSE)),
        _ => ("nus is built with work by others, each under its own license:", plain(NOTICE)),
    }
}

fn device_path() -> PathBuf {
    profile_dir().join("sync").join("device")
}

impl Me {
    /// The profile, or as much of it as this nus can read (store.rs): a
    /// face from a newer nus costs the face, not the name.
    pub fn load() -> Option<Me> {
        if !me_path().is_file() {
            return None;
        }
        crate::store::read_json::<Option<Me>>(&me_path()).value
    }

    pub fn save(&self) -> std::io::Result<()> {
        crate::store::write_json(&me_path(), self)
    }

    pub fn forget() {
        let _ = std::fs::remove_file(me_path());
    }

    /// Days since `created`, today counting as day 1.
    pub fn days(&self) -> u64 {
        let then = parse_date(&self.created).unwrap_or_else(today_days);
        (today_days() - then).max(0) as u64 + 1
    }

    /// The badge's word: "day 1", then "12 days".
    pub fn day_word(&self) -> String {
        match self.days() {
            1 => "day 1".into(),
            n => format!("{n} days"),
        }
    }

    pub fn initial(&self) -> String {
        initial_for(&self.name)
    }
}

/// This device's name for sync: profile/sync/device, else the hostname.
/// It is the one thing about you that must not sync.
pub fn device() -> String {
    std::fs::read_to_string(device_path()).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(nus_sync::device_name)
}

fn set_device(name: &str) -> std::io::Result<()> {
    crate::store::write_atomic(&device_path(), name.trim().as_bytes())
}

/// The OS's name for you, as a first guess.
pub fn os_user() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "you".into())
}

// Civil dates without a crate: days since 1970-01-01 (Howard Hinnant).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn today_days() -> i64 {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    secs.div_euclid(86_400)
}

pub fn today() -> String {
    let (y, m, d) = civil_from_days(today_days());
    format!("{y:04}-{m:02}-{d:02}")
}

fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.trim().split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    (1..=12).contains(&m).then(|| days_from_civil(y, m, d.clamp(1, 31)))
}

/// When this profile really began, for someone who was here before the
/// card: the oldest of the profile's own files, else today.
pub fn first_seen() -> String {
    let mut oldest: Option<i64> = None;
    for f in ["onboarded", "settings.json", "rules.luau", "session.json"] {
        if let Ok(md) = std::fs::metadata(profile_dir().join(f)) {
            let at = md.created().or_else(|_| md.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| (d.as_secs() as i64).div_euclid(86_400));
            if let Some(a) = at {
                oldest = Some(oldest.map_or(a, |o: i64| o.min(a)));
            }
        }
    }
    let (y, m, d) = civil_from_days(oldest.unwrap_or_else(today_days));
    format!("{y:04}-{m:02}-{d:02}")
}

// ── The card ─────────────────────────────────────────────────────────────

/// The steps of the first walk, and of an edit (which returns to the view).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Hello,
    Name,
    Face,
    Device,
    /// How the profile lives: here, a folder you sync, a private repo.
    Sync,
    /// The folder your OS carries.
    Folder,
    /// Which forge, and how to sign in.
    Forge,
    /// A token, pasted.
    ForgeToken,
    /// The worker's phase: a code to enter, verifying, making, done.
    ForgeWait,
    /// The key: made here, or joined with the word from another device.
    Key,
    Import,
    ImportSources,
    ImportReview,
    /// Privacy, terms and licenses: read, then agreed to, once.
    Terms,
    Done,
}

/// What the user wants to do, independent of where the files live.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Intent {
    Create,
    Join,
    Local,
    /// An existing profile or a direct destination shortcut from Settings.
    #[default]
    Manage,
}

impl Intent {
    fn first_step(self, existing: bool) -> Step {
        match self {
            Self::Local if existing => Step::Done,
            _ if existing => Step::Sync,
            Self::Join => Step::Device,
            _ => Step::Name,
        }
    }
}

/// The three ways the profile can live.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Way {
    #[default]
    Here,
    Folder,
    Forge,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CardHit {
    ImportOpen,
    ImportSource(usize),
    ImportPick,
    ImportApply,
    MercuryDone,
    Next,
    Back,
    NotNow,
    Close,
    More,
    Face(u8),
    Emoji(usize),
    EmojiGroup(usize),
    EmojiPage(bool),
    CancelEmoji,
    /// Browse for a picture for the face.
    PickPicture,
    SetupSync,
    Intent(Intent),
    Edit(Step),
    Folder,
    Badge,
    /// Local, a folder, Git, or an iCloud Drive folder.
    Way(u8),
    /// One of the forges.
    ForgeKind(u8),
    /// GitHub, from the card (the device flow).
    ForgeSignIn,
    /// Any forge, with a token.
    ForgeToken,
    /// The page the device code goes on, in a tab.
    OpenCodePage,
    CopyCode,
    ForgeNewRepo,
    ForgeGrant,
    Sync(Tool),
    /// Undo the forge: the token and the repo's name forgotten.
    ForgeForget,
    /// A sign-in this machine already has (forge::found_here), by index.
    ForgeFound(u8),
    /// The fine print's tabs: 0 privacy, 1 terms, 2 licenses.
    TermsTab(u8),
    /// Agree to the fine print and finish the first walk.
    Agree,
}

pub struct MeCard {
    pub import: crate::import_flow::Flow,
    pub mercury_reveal: Option<crate::mercury::Reveal>,
    pub mercury_art: Option<(nus_render::Color, std::sync::Arc<wgpu::BindGroup>)>,
    pub open: bool,
    /// None: the view. Some: a step of the walk, or an edit of one field.
    pub step: Option<Step>,
    /// True while a single field is being edited from the view.
    pub editing: bool,
    pub input: String,
    cursor: crate::field::Cursor,
    // The input's visible box and its (possibly scrolled) text origin.
    pub(crate) field: Option<(Rect, f32, Style)>,
    selecting: bool,
    composing: String,
    ime: bool,
    draft_device: Option<String>,
    draft_emoji: String,
    pub(crate) picker: Option<emoji_picker::Picker>,
    draft_folder: Option<String>,
    icloud_draft: Option<String>,
    icloud_error: String,
    pub icloud: bool,
    pub intent: Intent,
    /// A joined profile without an identity needs a name only after receipt.
    needs_identity: bool,
    draft_git: Option<String>,
    pub(crate) staged_avatar: Option<tempfile::TempPath>,
    /// Tab may focus a new photo without opening a system dialog.
    pub(crate) photo_focus: bool,
    /// The face picked during the walk (the input holds the emoji).
    pub face: Face,
    pub rise: Anim,
    pub rect: Rect,
    pub hits: Vec<(Rect, CardHit)>,
    /// The way picked, the forge picked, the key's mode (0 make, 1 join).
    pub way: Way,
    pub forge: crate::forge::Kind,
    /// Primary action on GitHub's repository access error.
    forge_focus: CardHit,
    pub sync_page: Page,
    /// The forge worker, while it runs; the word the key was made as.
    pub flow: Option<crate::forge::Flow>,
    /// The look for sign-ins already here, for the forge on screen.
    pub found: Option<crate::forge::Probe>,
    /// The host typed for a forge that is not GitHub.
    pub host: String,
    /// The first walk, on a fresh install: the big card in the middle, no
    /// way out but through, and Welcome after it.
    pub first: bool,
    /// The first walk just finished: the card falls away as Welcome opens.
    pub leaving: bool,
    pub terms_tab: u8,
    /// The fine print's scroll, and how far it can go (physical px).
    pub terms_scroll: f32,
    pub terms_reach: f32,
    /// Set once the fall has begun (the frame it started on).
    pub leave_from: Option<std::time::Instant>,
    /// The masthead number is being pressed, since when (skyview.rs: the sky it was made under).
    pub badge_held: Option<std::time::Instant>,
    /// Keep pending transitions from accepting clicks on old geometry.
    pub shown: Option<Option<Step>>,
    pub frame: Option<(Rect, Rect, std::time::Instant)>,
    pub rail: Option<(f32, f32, std::time::Instant)>,
    pub checked: Option<(usize, std::time::Instant)>,
}

impl Default for MeCard {
    fn default() -> Self {
        MeCard {
            badge_held: None,
            import: Default::default(),
            mercury_reveal: None,
            mercury_art: None,
            open: false,
            step: None,
            editing: false,
            input: String::new(),
            cursor: Default::default(),
            field: None,
            selecting: false,
            composing: String::new(),
            ime: false,
            draft_device: None,
            draft_emoji: String::new(),
            picker: None,
            draft_folder: None,
            icloud_draft: None,
            icloud_error: String::new(),
            icloud: false,
            intent: Intent::Manage,
            needs_identity: false,
            draft_git: None,
            staged_avatar: None,
            photo_focus: false,
            face: Face::Initial,
            rise: Anim::at(0.0),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            hits: Vec::new(),
            way: Way::Here,
            forge: crate::forge::Kind::GitHub,
            forge_focus: CardHit::Next,
            sync_page: Page::Setup,
            flow: None,
            found: None,
            host: String::new(),
            first: false,
            leaving: false,
            shown: None,
            frame: None,
            rail: None,
            checked: None,
            terms_tab: 0,
            terms_scroll: 0.0,
            terms_reach: 0.0,
            leave_from: None,
        }
    }
}

fn initial_for(name: &str) -> String {
    name.trim().graphemes(true).next().map(str::to_uppercase).unwrap_or_else(|| "?".into())
}

impl MeCard {
    pub(crate) fn seed(&mut self, value: String) {
        self.input = value;
        if let Some(picker) = &mut self.picker {
            picker.search(&self.input);
            self.hits.clear();
        }
        self.cursor.select_all(&self.input);
        self.composing.clear();
        self.field = None;
        self.selecting = false;
        self.photo_focus = false;
        self.forge_focus = CardHit::Next;
    }

    fn cycle_access_actions(&mut self, back: bool) {
        use CardHit::{Back, ForgeGrant, ForgeNewRepo, Next};
        let actions: &[CardHit] = if self.intent == Intent::Create {
            &[Next, ForgeNewRepo, ForgeGrant, Back]
        } else {
            &[Next, ForgeGrant, Back]
        };
        let at = actions.iter().position(|h| *h == self.forge_focus).unwrap_or(0);
        let delta = if back { actions.len() - 1 } else { 1 };
        self.forge_focus = actions[(at + delta) % actions.len()];
    }

    fn choose_local(&mut self) {
        self.intent = Intent::Local;
        self.way = Way::Here;
        if self.icloud { std::mem::swap(&mut self.draft_folder, &mut self.icloud_draft); }
        self.icloud = false;
        self.icloud_error.clear();
        self.needs_identity = false;
        self.sync_page = Page::Setup;
    }

    pub(crate) fn can_revisit_sync(&self) -> bool {
        // An unfinished local setup can be edited. Do not replay a remote
        // sign-in, or an import, when reviewing terms on an existing profile.
        self.first && self.draft_device.is_some() && self.intent == Intent::Local
    }

    fn destinations(&self) -> &'static [u8] {
        match (cfg!(target_os = "macos"), self.intent == Intent::Manage) {
            (true, true) => &[3, 2, 1, 0],
            (true, false) => &[3, 2, 1],
            (false, true) => &[2, 1, 0],
            (false, false) => &[2, 1],
        }
    }

    pub(crate) fn destination(&self) -> u8 {
        match self.way {
            Way::Folder if self.icloud => 3,
            Way::Folder => 1,
            Way::Forge => 2,
            Way::Here => 0,
        }
    }

    fn choices(&self) -> Vec<CardHit> {
        if self.step == Some(Step::Hello) {
            [Intent::Create, Intent::Join, Intent::Local].into_iter().map(CardHit::Intent).collect()
        } else {
            self.destinations().iter().copied().map(CardHit::Way).collect()
        }
    }

    pub(crate) fn chosen(&self, hit: CardHit) -> bool {
        match hit {
            CardHit::Intent(intent) => intent == self.intent,
            CardHit::Way(i) => i == self.destination(),
            _ => false,
        }
    }

    pub(crate) fn choice_info(&self, hit: CardHit) -> (&'static str, &str, (&'static str, &'static str)) {
        let join = self.intent == Intent::Join;
        match hit {
            CardHit::Intent(Intent::Create) if self.first => ("Create a profile", "Pick a name and avatar, then choose where to sync.", icons::PLUS),
            CardHit::Intent(Intent::Create) => ("Set up sync", "Share this profile with your other devices.", icons::PLUS),
            CardHit::Intent(Intent::Join) => ("Join an existing profile", "Use your other device or your recovery words.", icons::LINK),
            CardHit::Intent(Intent::Local) => ("Stay local", "Keep your profile here. Turn on sync later in Settings.", icons::DESKTOP),
            CardHit::Way(3) if !self.icloud_error.is_empty() => ("iCloud Drive", &self.icloud_error, icons::WARNING),
            CardHit::Way(3) => ("iCloud Drive", if join { "Open the same nus folder as your other Mac." } else { "Use a dedicated nus folder in iCloud Drive." }, icons::BROADCAST),
            CardHit::Way(2) => ("GitHub or other Git", if join { "Connect to the same private repository." } else { "Use a private repository for your encrypted profile." }, icons::GITHUB),
            CardHit::Way(1) => ("Choose a folder", if join { "Select the exact folder used on your other device." } else { "Use a shared drive, another cloud service or a local folder." }, icons::FOLDER_SIMPLE),
            CardHit::Way(0) => ("This device only", "Disconnect storage. Keep your key and remote copies.", icons::EYE_SLASH),
            _ => unreachable!("not a profile choice"),
        }
    }

    fn choose_destination(&mut self, index: u8) {
        if !self.destinations().contains(&index) { return; }
        self.icloud_error.clear();
        let icloud = index == 3;
        if self.icloud != icloud {
            std::mem::swap(&mut self.draft_folder, &mut self.icloud_draft);
        }
        self.icloud = icloud;
        self.way = match index { 1 | 3 => Way::Folder, 2 => Way::Forge, _ => Way::Here };
    }

    fn stages(&self) -> (&'static [&'static str], usize) {
        const ALL: &[&str] = &["Start", "Your name", "Avatar", "Device", "Sync", "Import", "Privacy & terms"];
        const JOIN: &[&str] = &["Start", "Device", "Sync", "Import", "Privacy & terms"];
        const LOCAL: &[&str] = &["Start", "Your name", "Avatar", "Device", "Import", "Privacy & terms"];
        const ADD_NAME: &[&str] = &["Start", "Device", "Sync", "Your name", "Avatar", "Import", "Privacy & terms"];
        let stages = match self.intent {
            Intent::Local => LOCAL,
            Intent::Join if self.needs_identity => ADD_NAME,
            Intent::Join => JOIN,
            _ => ALL,
        };
        let active = match self.step {
            Some(Step::Hello) | None => "Start",
            Some(Step::Name) => "Your name",
            Some(Step::Face) => "Avatar",
            Some(Step::Device) => "Device",
            Some(Step::Sync | Step::Folder | Step::Forge | Step::ForgeToken | Step::ForgeWait | Step::Key) => "Sync",
            Some(Step::Import | Step::ImportSources | Step::ImportReview) => "Import",
            Some(Step::Terms | Step::Done) => "Privacy & terms",
        };
        (stages, stages.iter().position(|name| *name == active).unwrap_or(0))
    }

    pub(crate) fn typing(&self) -> bool {
        match self.step {
            Some(Step::Name | Step::Device | Step::Folder | Step::ForgeToken) => true,
            Some(Step::Face) => self.picker.is_some(),
            Some(Step::Forge) => self.forge != crate::forge::Kind::GitHub,
            Some(Step::Key) => self.sync_page.typing(),
            _ => false,
        }
    }

    fn valid(&self) -> bool {
        match self.step {
            Some(Step::Name | Step::Device | Step::Folder | Step::ForgeToken) => !self.input.trim().is_empty(),
            Some(Step::Face) if matches!(self.face, Face::Emoji(_)) => self.photo_focus || !self.input.trim().is_empty(),
            Some(Step::Key) if self.sync_page.typing() => !self.input.trim().is_empty(),
            _ => true,
        }
    }

    fn display_input(&self) -> String {
        if self.step == Some(Step::ForgeToken) || (self.step == Some(Step::Key) && self.sync_page.secret()) {
            "•".repeat(self.input.chars().count())
        } else {
            self.input.clone()
        }
    }

    fn choose_emoji(&mut self, value: String) {
        self.face = Face::Emoji(value.clone());
        self.draft_emoji = value.clone();
        self.seed(value);
    }

    fn edit(&mut self, ev: &crate::app::KeyIn, mods: winit::keyboard::ModifiersState) -> bool {
        if !self.typing() { return false; }
        let room = match self.step {
            Some(Step::Name | Step::Device) => 40,
            Some(Step::Face) => 64,
            Some(Step::Folder) => 4096,
            _ => 512,
        };
        let took = crate::field::edit_at(&mut self.input, &mut self.cursor, ev, mods, room);
        if took.changed() {
            if let Some(picker) = self.picker.as_mut() {
                picker.search(&self.input);
                self.hits.clear();
            }
        }
        took.taken()
    }
}

impl App {
    pub(crate) fn me_ime(&mut self, text: &str, commit: bool) {
        let c = &mut self.me_card;
        if !c.typing() || self.splash.is_some() { return; }
        if commit {
            c.composing.clear();
            if !text.is_empty() {
                let ev = crate::app::KeyIn {
                    physical_key: winit::keyboard::PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
                    logical_key: WKey::Character(text.into()), text: Some(text.into()),
                    state: ElementState::Pressed, repeat: false,
                };
                c.edit(&ev, winit::keyboard::ModifiersState::empty());
            }
        } else {
            c.composing = text.to_string();
        }
        self.dirty = true;
    }

    fn me_ime_enabled(&mut self, on: bool) {
        if self.me_card.ime != on {
            self.me_card.ime = on;
            self.window.set_ime_allowed(on);
            if !on { self.me_card.composing.clear(); }
        }
    }

    fn discard_avatar_preview(&mut self) {
        if self.me_card.step == Some(Step::Face) { self.avatar_pick = None; }
        if self.me_card.staged_avatar.take().is_some() { self.load_avatar(); }
    }

    /// The footer's avatar opens either the profile or the setup card.
    pub(crate) fn open_me_card(&mut self) {
        if self.sync.panel.committing(self.me_card.sync_page){return;}
        self.sync.panel.clear();
        self.discard_avatar_preview();
        let c = &mut self.me_card;
        c.open = true;
        c.picker = None;
        c.editing = false;
        c.seed(String::new());
        c.hits.clear();
        c.draft_device = None;
        c.draft_folder = None;
        c.icloud_draft = None;
        c.icloud_error.clear();
        c.icloud = false;
        c.intent = if self.me.is_some() { Intent::Manage } else { Intent::Create };
        c.needs_identity = false;
        c.draft_git = None;
        c.found=None;
        c.draft_emoji.clear();
        c.face = self.me.as_ref().map_or_else(Face::default, |m| m.face.clone());
        c.way = Way::Here;
        c.sync_page = Page::Setup;
        c.terms_scroll = 0.0;
        c.terms_tab = 0;
        self.pending_name.clear();
        c.step = if self.me.is_none() { Some(Step::Hello) } else { None };
        c.rise.replay(0.0, 1.0, self.motion.dur(base::PALETTE) * 1.6);
        self.palette = None;
        self.dirty = true;
    }

    /// A fresh install: the walk in the big card, before Welcome. A profile
    /// that exists but hasn't agreed to the fine print starts there.
    pub(crate) fn open_first_walk(&mut self) {
        self.open_me_card();
        let c = &mut self.me_card;
        c.first = true;
        c.leaving = false;
        c.step = Some(if self.me.is_none() { Step::Hello } else { Step::Terms });
        self.resume_first_sync();
    }

    /// The first walk is done: the card falls away and Welcome takes its
    /// place. Onboarding is complete from here.
    fn finish_first_walk(&mut self) {
        self.pointer_reset = true;
        self.me_ime_enabled(false);
        let c = &mut self.me_card;
        c.first = false;
        c.leaving = true;
        c.open = false;
        c.hits.clear();
        // The fall starts on the first frame that draws it: opening Welcome
        // can hold that frame back longer than the fall itself lasts.
        c.rise = Anim::at(1.0);
        c.leave_from = None;
        if let Some(f) = c.flow.take() {
            f.cancel();
        }
        // The untouched prompt the window was born with gives way.
        let birth = self.tabs.len() == 1 && matches!(&self.tabs[0].left, crate::app::Pane::Home(h) if h.input.is_empty() && !h.library);
        if birth {
            self.replace_birth(crate::app::Pane::Hints(crate::app::HintsPane { rect: Rect::new(0.0, 0.0, 1.0, 1.0), scroll: 0.0 }));
        } else {
            self.open_welcome();
        }
        self.save_hints();
        crate::install::complete();
        self.play_event("onboarding.tick");
        self.dirty = true;
    }

    /// For the shot driver: finish the first walk as someone clicking through
    /// would, with the defaults (the OS user's name, the initial, kept here).
    pub(crate) fn finish_first_walk_now(&mut self) {
        if self.me.is_none() {
            self.pending_name = os_user();
            self.me_finish();
        }
        agree().expect("write agreement to the shot profile");
        self.finish_first_walk();
    }

    /// The wheel over the fine print.
    pub(crate) fn me_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        if !self.me_card.open { return false; }
        if self.me_card.step != Some(Step::Terms) || !self.me_card.rect.contains(x, y) {
            return true;
        }
        let c = &mut self.me_card;
        c.terms_scroll = (c.terms_scroll - dy).clamp(0.0, c.terms_reach.max(0.0));
        self.dirty = true;
        true
    }

    /// One field from the view (or the settings page).
    pub(crate) fn open_me_card_at(&mut self, step: Step) {
        self.open_me_card();
        let seed = match step {
            Step::Name => self.me.as_ref().map(|m| m.name.clone()).unwrap_or_else(os_user),
            Step::Device => device(),
            Step::Face => match self.me.as_ref().map(|m| &m.face) {
                Some(Face::Emoji(e)) => e.clone(),
                _ => String::new(),
            },
            Step::Folder => self.behavior.sync_folder.clone(),
            _ => String::new(),
        };
        let c = &mut self.me_card;
        c.step = Some(step);
        c.intent = if step == Step::Hello { Intent::Create } else { Intent::Manage };
        if step == Step::Import { c.import = Default::default(); }
        // The sync steps are a walk of their own, never a one-field edit.
        c.editing = self.me.is_some() && matches!(step, Step::Name | Step::Face | Step::Device);
        if step == Step::Face { c.draft_emoji = seed.clone(); }
        c.seed(seed);
        c.face = self.me.as_ref().map(|m| m.face.clone()).unwrap_or_default();
        c.way = match step {
            Step::Folder => Way::Folder,
            Step::Forge | Step::ForgeToken | Step::ForgeWait => Way::Forge,
            _ if !self.behavior.sync_git.is_empty() => Way::Forge,
            _ if !self.behavior.sync_folder.is_empty() => Way::Folder,
            _ => Way::Here,
        };
        c.forge = crate::forge::load().map(|f| f.kind).unwrap_or_default();
        c.host = c.forge.default_host().to_string();
        if let Some(f) = c.flow.take() {
            f.cancel();
        }
    }

    pub(crate) fn close_me_card(&mut self) {
        if self.sync.panel.committing(self.me_card.sync_page){return;}
        self.sync.panel.clear();
        self.discard_avatar_preview();
        self.me_ime_enabled(false);
        self.me_card.seed(String::new());
        self.pointer_reset = true;
        self.me_card.found=None;
        self.me_card.import.picker=None;
        self.me_card.import.pending=None;
        self.me_card.open = false;
        self.me_card.picker = None;
        self.me_card.mercury_reveal = None;
        self.me_card.hits.clear();
        if let Some(f) = self.me_card.flow.take() {
            f.cancel();
        }
        self.dirty = true;
    }

    /// The name the rest of the app uses.
    pub(crate) fn me_name(&self) -> String {
        self.me.as_ref().map(|m| m.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(os_user)
    }

    /// For the shot driver.
    pub(crate) fn me_next_pub(&mut self) {
        self.me_next();
    }
    pub(crate) fn me_back_pub(&mut self) {
        self.me_back();
    }

    /// Enter, or NEXT: commit this step and go on.
    fn me_next(&mut self) {
        if self.me_card.picker.is_some() { return; }
        let Some(step) = self.me_card.step else { return };
        if !self.me_card.valid() || self.avatar_pick.is_some() { return; }
        if step == Step::Face && self.me_card.photo_focus {
            self.me_hit(CardHit::PickPicture);
            return;
        }
        let editing = self.me_card.editing;
        let input = self.me_card.input.trim().to_string();
        match step {
            Step::Hello => {
                let intent = self.me_card.intent;
                if intent == Intent::Join {
                    self.pending_name.clear();
                    self.discard_avatar_preview();
                    self.me_card.face = self.me.as_ref().map(|m| m.face.clone()).unwrap_or_default();
                    self.me_card.draft_emoji.clear();
                }
                let c = &mut self.me_card;
                if intent == Intent::Local {
                    c.choose_local();
                } else if !c.destinations().contains(&c.destination()) {
                    c.choose_destination(c.destinations()[0]);
                }
                let step = intent.first_step(!c.first && self.me.is_some());
                c.step = Some(step);
                c.seed(match step {
                    Step::Device => c.draft_device.clone().unwrap_or_else(device),
                    Step::Name if self.pending_name.is_empty() => os_user(),
                    Step::Name => self.pending_name.clone(),
                    _ => String::new(),
                });
            }
            Step::Name => {
                if editing {
                    if let Some(mut me) = self.me.clone() {
                        me.name = input;
                        if !self.save_profile(me) { return; }
                    }
                    self.me_card.step = None;
                    self.me_card.editing = false;
                } else {
                    self.pending_name = input;
                    self.me_card.step = Some(Step::Face);
                    self.me_card.seed(self.me_card.draft_emoji.clone());
                }
            }
            Step::Face => {
                let face = match &self.me_card.face {
                    Face::Emoji(_) => Face::Emoji(input.clone()),
                    f => f.clone(),
                };
                if editing {
                    if let Some(mut me) = self.me.clone() {
                        me.face = face;
                        if !self.save_profile(me) { return; }
                    }
                    self.me_card.step = None;
                    self.me_card.editing = false;
                } else {
                    self.me_card.face = face;
                    if self.me_card.needs_identity {
                        self.me_finish();
                    } else {
                        self.me_card.step = Some(Step::Device);
                        self.me_card.seed(self.me_card.draft_device.clone().unwrap_or_else(device));
                    }
                }
            }
            Step::Device => {
                if let Err(e) = set_device(&input) {
                    self.notice_problem("Could not save device name", e.to_string());
                    return;
                }
                self.me_card.draft_device = Some(input);
                if editing {
                    self.me_card.step = None;
                    self.me_card.editing = false;
                } else if self.me_card.intent == Intent::Local {
                    self.me_finish();
                } else {
                    self.me_card.step = Some(Step::Sync);
                    self.me_card.seed(String::new());
                }
            }
            Step::Sync => match self.me_card.way {
                Way::Here => match self.keep_here() {
                    Ok(()) => self.me_sync_done(),
                    Err(e) => self.notice_problem("Could not switch to local", e),
                },
                Way::Folder => {
                    let folder = if let Some(path) = &self.me_card.draft_folder {
                        path.clone()
                    } else if self.me_card.icloud {
                        match self.select_icloud() {
                            Ok(path) => path,
                            Err(e) => {
                                self.me_card.icloud_error = e;
                                self.dirty = true;
                                return;
                            }
                        }
                    } else {
                        self.behavior.sync_folder.clone()
                    };
                    self.me_card.step = Some(Step::Folder);
                    self.me_card.icloud_error.clear();
                    self.me_card.seed(folder);
                }
                Way::Forge => {
                    self.me_card.step = Some(Step::Forge);
                    self.me_card.seed(String::new());
                }
            },
            Step::Folder => {
                if input.is_empty() {
                    return;
                }
                // Backing out at the key screen must not enable a carrier.
                self.me_card.draft_folder = Some(input);
                self.me_card.sync_page = if self.me_card.intent == Intent::Join && crate::syncui::key().is_none() {
                    Page::Pair
                } else {
                    Page::Setup
                };
                self.me_card.step = Some(Step::Key);
                self.me_card.seed(String::new());
            }
            Step::Forge => {
                self.me_hit(if self.me_card.forge == crate::forge::Kind::GitHub && crate::forge::client_id().is_some() {
                    CardHit::ForgeSignIn
                } else {
                    CardHit::ForgeToken
                });
            }
            Step::ForgeToken => {
                if input.is_empty() {
                    return;
                }
                let kind = self.me_card.forge;
                let host = self.me_card.host.clone();
                self.me_card.flow = Some(crate::forge::connect_token(kind, &host, &input, self.me_card.intent == Intent::Create));
                self.me_card.step = Some(Step::ForgeWait);
                self.me_card.seed(String::new());
            }
            Step::ForgeWait => {
                use crate::forge::Phase;
                match self.me_card.flow.as_ref().map(|f| f.phase()) {
                    Some(Phase::Code { .. }) => self.me_hit(CardHit::OpenCodePage),
                    Some(Phase::Failed(_)) => {
                        if let Some(flow) = &self.me_card.flow {
                            if flow.github_access().is_some() {
                                match self.me_card.forge_focus {
                                    CardHit::Next => flow.retry_access(),
                                    action => self.me_hit(action),
                                }
                            }
                        }
                    }
                    Some(Phase::Done(f)) => {
                        self.me_card.draft_git = Some(f.clone_url);
                        self.me_card.sync_page = if self.me_card.intent == Intent::Join && crate::syncui::key().is_none() {
                            Page::Pair
                        } else {
                            Page::Setup
                        };
                        self.me_card.step = Some(Step::Key);
                        self.me_card.seed(String::new());
                    }
                    _ => {}
                }
            }
            Step::Key => self.sync_next(),
            Step::Import => {
                self.me_card.import.focus = 0;
                self.me_card.step = Some(if self.me_card.first { Step::Terms } else { Step::Done });
            }
            Step::Terms => {
                if let Err(e) = agree() {
                    self.notice_problem("Could not save agreement", e.to_string());
                    return;
                }
                if self.me_card.first {
                    self.finish_first_walk();
                    return;
                }
                self.me_card.step = Some(Step::Done);
            }
            Step::ImportSources => self.import_hit(CardHit::ImportPick),
            Step::ImportReview => self.import_hit(CardHit::ImportApply),
            Step::Done => {
                self.me_card.step = None;
            }
        }
        self.user_name = self.me_name();
        self.dirty = true;
    }

    /// Publish a new identity on the first transfer. A join never writes a
    /// placeholder identity that could compete with the incoming profile.
    pub(crate) fn prepare_sync_identity(&mut self) -> Result<(), String> {
        if self.me_card.intent != Intent::Create || (self.me.is_some() && self.pending_name.is_empty()) {
            return Ok(());
        }
        if self.pending_name.trim().is_empty() || !self.save_pending_identity() {
            return Err("Could not save your profile. Check the name and try again.".into());
        }
        Ok(())
    }

    /// A cancelled join may have delivered nothing. Reuse the local path and
    /// keep the device label, including one saved before a restart.
    pub(crate) fn me_continue_locally(&mut self) {
        self.sync.panel.clear();
        self.me_card.choose_local();
        if self.me.is_none() && self.me_card.first {
            self.me_card.editing = false;
            self.me_card.draft_device.get_or_insert_with(device);
            self.me_card.step = Some(Step::Name);
            self.me_card.seed(os_user());
        } else {
            self.me_sync_done();
        }
    }

    /// Called after the first exchange has succeeded, or a switch to local.
    pub(crate) fn me_sync_done(&mut self) {
        self.me_card.editing = false;
        if self.me.is_none() && self.me_card.intent == Intent::Join {
            self.me_card.needs_identity = true;
            self.me_card.step = Some(Step::Name);
            self.me_card.seed(os_user());
        } else if self.me_card.first {
            self.begin_import();
        } else {
            self.close_me_card();
        }
    }

    /// Change the in-memory profile only once its new contents are safe.
    pub(crate) fn save_profile(&mut self, me: Me) -> bool {
        if let Some(staged) = self.me_card.staged_avatar.take() {
            if me.face == Face::Picture {
                if let Err(e) = staged.persist(profile_dir().join("avatar.png")) {
                    self.notice_problem("Could not save photo", e.to_string());
                    self.me_card.staged_avatar = Some(e.path);
                    return false;
                }
            } else {
                self.load_avatar();
            }
        }
        if let Err(e) = me.save() {
            self.notice_problem("Could not save profile", e.to_string());
            return false;
        }
        self.me = Some(me);
        self.user_name = self.me_name();
        true
    }

    fn save_pending_identity(&mut self) -> bool {
        let created = self.me.as_ref().map_or_else(first_seen, |me| me.created.clone());
        let me = Me { name: self.pending_name.clone(), face: self.me_card.face.clone(), created };
        if !self.save_profile(me) { return false; }
        self.pending_name.clear();
        true
    }

    fn me_finish(&mut self) {
        if self.save_pending_identity() { self.begin_import(); }
    }

    fn begin_import(&mut self) {
        self.me_card.step = Some(Step::Import);
        self.me_card.import = Default::default();
        self.me_card.seed(String::new());
        self.play_event("onboarding.tick");
    }

    fn me_back(&mut self) {
        if self.sync_back() { return; }
        if self.me_card.picker.is_some() {
            self.me_card.picker_hit(CardHit::CancelEmoji);
            return;
        }
        if self.me_card.step == Some(Step::Face) { self.avatar_pick = None; }
        if self.me_card.editing { self.discard_avatar_preview(); }
        let c = &mut self.me_card;
        c.hits.clear();
        c.import.picker = None;
        c.import.focus = 0;
        c.import.plan = None;
        c.import.message.clear();
        match c.step {
            Some(Step::Name) if !c.editing => self.pending_name = c.input.clone(),
            Some(Step::Device) => c.draft_device = Some(c.input.clone()),
            Some(Step::Folder) => c.draft_folder = Some(c.input.clone()),
            _ => {}
        }
        c.import.pending=None;
        if c.editing {
            c.step = None;
            c.editing = false;
            return;
        }
        if let Some(f) = c.flow.take() {
            f.cancel();
        }
        c.step = match c.step {
            Some(Step::Import) if c.can_revisit_sync() => {
                if let Some(me) = &self.me {
                    self.pending_name = me.name.clone();
                    c.face = me.face.clone();
                }
                Some(Step::Device)
            }
            Some(Step::ImportSources) => Some(Step::Import),
            Some(Step::Terms) => Some(Step::Import),
            Some(Step::ImportReview) => Some(Step::ImportSources),
            Some(Step::Name) if c.needs_identity => Some(Step::Name),
            Some(Step::Name) => Some(Step::Hello),
            Some(Step::Face) => Some(Step::Name),
            Some(Step::Device) if c.intent == Intent::Join => Some(Step::Hello),
            Some(Step::Device) => Some(Step::Face),
            Some(Step::Sync) if self.me.is_some() && !c.first && c.intent != Intent::Manage => Some(Step::Hello),
            Some(Step::Sync) if self.me.is_some() && !c.first => None,
            Some(Step::Sync) => Some(Step::Device),
            Some(Step::Folder) | Some(Step::Forge) => Some(Step::Sync),
            Some(Step::ForgeToken) | Some(Step::ForgeWait) => Some(Step::Forge),
            Some(Step::Key) => Some(if c.way == Way::Forge { Step::Forge } else { Step::Folder }),
            s => s,
        };
        c.seed(match c.step {
            Some(Step::Name) => self.pending_name.clone(),
            Some(Step::Face) => c.draft_emoji.clone(),
            Some(Step::Device) => c.draft_device.clone().unwrap_or_else(device),
            Some(Step::Folder) => c.draft_folder.clone().unwrap_or_else(|| self.behavior.sync_folder.clone()),
            Some(Step::Forge) if c.forge != crate::forge::Kind::GitHub => c.host.clone(),
            _ => String::new(),
        });
    }

    pub(crate) fn me_hit(&mut self, hit: CardHit) {
        if self.me_card.picker.is_some() {
            self.me_card.picker_hit(hit);
            self.dirty = true;
            return;
        }
        if matches!(hit, CardHit::Face(_) | CardHit::PickPicture | CardHit::Emoji(_)) {
            self.me_card.photo_focus = false;
        }
        match hit {
            CardHit::ImportOpen | CardHit::ImportSource(_) | CardHit::ImportPick | CardHit::ImportApply => self.import_hit(hit),
            CardHit::MercuryDone => self.mercury_action(hit),
            CardHit::Next => {
                self.sync.panel.reset_focus();
                self.me_card.forge_focus = CardHit::Next;
                self.me_next();
            }
            CardHit::Back => self.me_back(),
            CardHit::Intent(intent) => {
                if self.me_card.step == Some(Step::Hello) && intent != Intent::Manage {
                    self.me_card.intent = intent;
                }
            }
            CardHit::NotNow if self.me_card.first => {}
            CardHit::NotNow => {
                if self.me_card.step == Some(Step::Sync) {
                    self.me_finish();
                } else {
                    self.close_me_card();
                }
            }
            CardHit::Close if self.me_card.first => {}
            CardHit::Close => self.close_me_card(),
            CardHit::PickPicture => {
                self.pick_avatar();
            }
            CardHit::More => {
                self.close_me_card();
                self.open_settings_at(crate::settings::SEC_PROFILE, None);
            }
            CardHit::Face(0) => self.me_card.face = Face::Initial,
            CardHit::Face(1) if self.avatar_pick.is_none() => self.me_card.open_emoji(),
            CardHit::Face(1) => {}
            CardHit::Face(_) if self.avatar.is_some() => self.me_card.face = Face::Picture,
            CardHit::Face(_) => self.pick_avatar(),
            CardHit::Emoji(_) | CardHit::EmojiGroup(_) | CardHit::EmojiPage(_) | CardHit::CancelEmoji => {}
            CardHit::SetupSync => {
                let active = !self.behavior.sync_folder.is_empty() || !self.behavior.sync_git.is_empty();
                self.open_me_card_at(if active { Step::Sync } else { Step::Hello });
            }
            CardHit::Way(k) => self.me_card.choose_destination(k),
            CardHit::ForgeKind(k) => {
                let kind = crate::forge::Kind::ALL[(k as usize).min(3)];
                self.me_card.found = None;
                self.me_card.forge = kind;
                self.me_card.host = kind.default_host().to_string();
                self.me_card.seed(if kind == crate::forge::Kind::GitHub { String::new() } else { kind.default_host().to_string() });
            }
            CardHit::ForgeSignIn => {
                if let Some(id) = crate::forge::client_id() {
                    self.me_card.flow = Some(crate::forge::connect_device(&id, self.me_card.intent == Intent::Create));
                    self.me_card.found = None;
                    self.me_card.step = Some(Step::ForgeWait);
                    self.me_card.seed(String::new());
                }
            }
            CardHit::ForgeFound(i) => {
                let host = if self.me_card.step == Some(Step::ForgeToken) { self.me_card.host.clone() } else { self.me_card.forge.default_host().to_string() };
                let hit = self.me_card.found.as_ref().filter(|p| p.host == host).and_then(|p| p.result()).and_then(|v| v.get(i as usize).cloned());
                if let Some(f) = hit {
                    self.me_card.flow = Some(crate::forge::connect_token(self.me_card.forge, &host, &f.token, self.me_card.intent == Intent::Create));
                    self.me_card.found = None;
                    self.me_card.step = Some(Step::ForgeWait);
                    self.me_card.seed(String::new());
                }
            }
            CardHit::ForgeToken => {
                let input = self.me_card.input.trim().to_string();
                self.me_card.host = if input.is_empty() { self.me_card.forge.default_host().to_string() } else { input };
                self.me_card.step = Some(Step::ForgeToken);
                self.me_card.seed(String::new());
            }
            CardHit::OpenCodePage => {
                if let Some(crate::forge::Phase::Code { uri, .. }) = self.me_card.flow.as_ref().map(|f| f.phase()) {
                    self.me_github_page(&uri);
                }
            }
            CardHit::ForgeNewRepo if self.me_card.intent == Intent::Create => {
                if let Some(url) = self.me_card.flow.as_ref().and_then(|flow| flow.create_link()) {
                    self.me_github_page(&url);
                }
            }
            CardHit::ForgeNewRepo => {}
            CardHit::ForgeGrant => {
                if let Some(source) = self.me_card.flow.as_ref().and_then(|flow| flow.github_access()) {
                    self.me_github_page(&crate::forge::github_grant_url(source));
                }
            }
            CardHit::CopyCode => {
                if let Some(crate::forge::Phase::Code { user_code, .. }) = self.me_card.flow.as_ref().map(|f| f.phase()) {
                    if arboard::Clipboard::new().and_then(|mut cb| cb.set_text(user_code)).is_ok() {
                        self.toast(icons::COPY, "Copied", "GitHub code", None);
                    } else {
                        self.notice_problem("Could not copy", "Enter the code shown on this screen.".to_string());
                    }
                }
            }
            CardHit::Sync(tool) => self.sync_tool(tool),
            CardHit::ForgeForget => {
                if let Err(e) = self.sign_out_sync() { self.notice_problem("Could not sign out", e); return; }
                self.save_prefs();
                self.me_card.step = Some(Step::Sync);
                self.me_card.way = Way::Here;
            }
            CardHit::Edit(step) => self.open_me_card_at(step),
            CardHit::Folder => {
                let dir = profile_dir();
                let cmd = if cfg!(target_os = "windows") {
                    format!("start \"\" \"{}\"", dir.display())
                } else if cfg!(target_os = "macos") {
                    format!("open \"{}\"", dir.display())
                } else {
                    format!("xdg-open \"{}\"", dir.display())
                };
                self.run_in_shell(&cmd);
            }
            CardHit::Badge => {}
            CardHit::TermsTab(k) => {
                self.me_card.terms_tab = k.min(2);
                self.me_card.terms_scroll = 0.0;
            }
            CardHit::Agree => self.me_next(),
        }
        self.dirty = true;
    }

    /// Keys while the card is up. Returns true when consumed.
    pub(crate) fn me_key(&mut self, ev: &crate::app::KeyIn) -> bool {
        if !self.me_card.open {
            return false;
        }
        if ev.state != ElementState::Pressed {
            return true;
        }
        if (ev.repeat || self.mods.control_key() || self.mods.super_key() || self.mods.alt_key())
            && matches!(ev.logical_key, WKey::Named(NamedKey::Enter | NamedKey::Escape | NamedKey::Tab)) {
            return true;
        }
        if !self.me_card.composing.is_empty() { return true; }
        if self.me_card.picker.is_some() {
            self.me_card.picker_key(ev, self.mods);
            self.dirty = true;
            return true;
        }
        if self.me_card.mercury_reveal.is_some(){
            self.mercury_key(&ev.logical_key);return true;
        }
        if matches!(self.me_card.step,Some(Step::Import|Step::ImportSources|Step::ImportReview)) {
            match &ev.logical_key {
                WKey::Named(NamedKey::Tab) if self.me_card.step==Some(Step::Import)=>{self.me_card.import.focus=usize::from(self.me_card.import.focus==0);self.dirty=true;return true;}
                WKey::Named(NamedKey::Enter) if self.me_card.step==Some(Step::Import)&&self.me_card.import.focus==1=>{self.import_hit(CardHit::ImportOpen);return true;}
                WKey::Named(NamedKey::ArrowRight|NamedKey::ArrowDown|NamedKey::ArrowLeft|NamedKey::ArrowUp|NamedKey::Tab) if self.me_card.step==Some(Step::ImportSources)=>{
                    let len = crate::import_flow::APPS.len();
                    let delta = match ev.logical_key {
                        WKey::Named(NamedKey::ArrowUp) => len - 3,
                        WKey::Named(NamedKey::ArrowDown) => 3,
                        WKey::Named(NamedKey::ArrowLeft) => len - 1,
                        WKey::Named(NamedKey::Tab) if self.mods.shift_key() => len - 1,
                        _ => 1,
                    };
                    self.import_hit(CardHit::ImportSource((self.me_card.import.source + delta) % len));
                    return true;
                }
                WKey::Named(NamedKey::Escape) if self.me_card.step!=Some(Step::Import)=>{self.me_back();self.dirty=true;return true;}
                _=>{}
            }
        }
        if self.me_card.step == Some(Step::Terms) {
            let page = self.me_card.rect.h * 0.4;
            let step = match &ev.logical_key {
                WKey::Named(NamedKey::ArrowDown) => Some(self.px(40.0)),
                WKey::Named(NamedKey::ArrowUp) => Some(-self.px(40.0)),
                WKey::Named(NamedKey::PageDown) | WKey::Named(NamedKey::Space) => Some(page),
                WKey::Named(NamedKey::PageUp) => Some(-page),
                WKey::Named(NamedKey::Tab) => {
                    self.me_card.terms_tab = (self.me_card.terms_tab + if self.mods.shift_key() { 2 } else { 1 }) % 3;
                    self.me_card.terms_scroll = 0.0;
                    Some(0.0)
                }
                _ => None,
            };
            if let Some(d) = step {
                let c = &mut self.me_card;
                c.terms_scroll = (c.terms_scroll + d).clamp(0.0, c.terms_reach.max(0.0));
                self.dirty = true;
                return true;
            }
        }
        let access_actions = self.me_card.step == Some(Step::ForgeWait)
            && self.me_card.flow.as_ref().and_then(|f| f.github_access()).is_some();
        // Keep arrow navigation out of text fields.
        if matches!(self.me_card.step, Some(Step::Hello | Step::Sync)) || access_actions {
            let back = match ev.logical_key {
                WKey::Named(NamedKey::Tab) => Some(self.mods.shift_key()),
                WKey::Named(NamedKey::ArrowLeft | NamedKey::ArrowUp) => Some(true),
                WKey::Named(NamedKey::ArrowRight | NamedKey::ArrowDown) => Some(false),
                _ => None,
            };
            if let Some(back) = back {
                if access_actions {
                    self.me_card.cycle_access_actions(back);
                    self.dirty = true;
                    return true;
                }
                let choices = self.me_card.choices();
                if let Some(index) = choices.iter().position(|hit| self.me_card.chosen(*hit)) {
                    let next = (index + if back { choices.len() - 1 } else { 1 }) % choices.len();
                    self.me_hit(choices[next]);
                }
                return true;
            }
        }
        // Tab cycles choices, leaving arrow keys available inside text fields.
        if matches!(ev.logical_key, WKey::Named(NamedKey::Tab)) {
            let delta = if self.mods.shift_key() { 2 } else { 1 };
            match self.me_card.step {
                Some(Step::Face) => {
                    let index = if self.me_card.photo_focus { 2 } else {
                        match self.me_card.face { Face::Initial => 0, Face::Emoji(_) => 1, Face::Picture => 2 }
                    };
                    let next = (index + delta) % 3;
                    if next == 2 && self.avatar.is_none() {
                        self.me_card.photo_focus = true;
                        self.me_card.field = None;
                        self.dirty = true;
                    } else {
                        self.me_hit(CardHit::Face(next));
                    }
                }
                Some(Step::Key) => self.sync_cycle(delta == 2),
                Some(Step::Forge) => {
                    let kinds = crate::forge::Kind::ALL;
                    let index = kinds.iter().position(|k| *k == self.me_card.forge).unwrap_or(0);
                    let delta = if self.mods.shift_key() { kinds.len() - 1 } else { 1 };
                    self.me_hit(CardHit::ForgeKind(((index + delta) % kinds.len()) as u8));
                }
                _ => {}
            }
            return true;
        }
        if self.me_card.edit(ev, self.mods) {
            self.dirty = true;
            return true;
        }
        match &ev.logical_key {
            WKey::Named(NamedKey::Escape) => {
                if self.me_card.editing || self.me_card.first {
                    self.me_back();
                } else {
                    self.close_me_card();
                }
            }
            WKey::Named(NamedKey::Enter) => {
                if self.me_card.step.is_some() {
                    self.me_next();
                } else {
                    self.close_me_card();
                }
            }
            _ => {}
        }
        self.dirty = true;
        true
    }

    fn me_place_caret(&mut self, x: f32, extend: bool) {
        let Some((_, origin, style)) = self.me_card.field else { return };
        let text = self.me_card.display_input();
        let stops = self.fonts.stops(style, &text);
        let mut at = 0;
        for g in text.graphemes(true) {
            let end = at + g.chars().count();
            if x < origin + (stops[at] + stops[end]) * 0.5 { break; }
            at = end;
        }
        self.me_card.cursor.move_to(&text, at, extend);
        self.last_key = crate::clock::now();
        self.dirty = true;
    }

    pub(crate) fn me_pointer(&mut self, x: f32, y: f32) {
        use winit::window::CursorIcon;
        if let Some(picker) = &mut self.me_card.picker { picker.hovering = true; }
        if self.me_card.selecting { self.me_place_caret(x, true); }
        let cursor = if self.me_card.selecting || self.me_card.field.is_some_and(|(r, _, _)| r.contains(x, y)) {
            CursorIcon::Text
        } else if self.me_card.hits.iter().any(|(r, _)| r.contains(x, y)) {
            CursorIcon::Pointer
        } else { CursorIcon::Default };
        self.window.set_cursor(cursor);
    }

    /// Mouse while the card is up: a hit, or outside closes.
    pub(crate) fn me_mouse(&mut self, button: MouseButton, state: ElementState, x: f32, y: f32) -> bool {
        if !self.me_card.open {
            return false;
        }
        if state != ElementState::Pressed || button != MouseButton::Left {
            self.me_card.badge_held = None;
            self.me_card.selecting = false;
            return true;
        }
        // Never use the previous step's rectangles while a new frame is pending.
        if self.me_card.mercury_reveal.is_none() && self.me_card.shown != Some(self.me_card.step) { return true; }
        if self.me_card.field.is_some_and(|(r, _, _)| r.contains(x, y)) {
            self.me_card.selecting = true;
            self.me_place_caret(x, self.mods.shift_key());
            return true;
        }
        let pad = self.touch_pad();
        let hits = &self.me_card.hits;
        if let Some((_, h)) = hits.iter().find(|(r, _)| r.contains(x, y)).or_else(|| hits.iter().find(|(r, _)| crate::touch::grown(*r, pad).contains(x, y))).copied() {
            if h == CardHit::Badge && self.behavior.eggs.badge {
                self.me_card.badge_held = Some(crate::clock::now());
            }
            self.me_hit(h);
        } else if !self.me_card.rect.contains(x, y) {
            if self.me_card.picker.is_some() { self.me_card.picker_hit(CardHit::CancelEmoji); }
            else if !self.me_card.first { self.close_me_card(); }
        }
        self.dirty = true;
        true
    }

    /// A rest under the pointer, for a tooltip with words of its own.
    fn me_tip(&mut self, key: u64, hit: Rect, words: String) {
        self.offer_tip(key, hit, words);
    }

    // Share the same glyph across the field, picker, profile and Welcome.
    // Cache misses too. Arbitrary pasted sequences cannot grow this forever.
    fn avatar_glyph(&mut self, value: &str) -> Option<std::sync::Arc<wgpu::BindGroup>> {
        if value.is_empty() || value.len() > 128 { return None; }
        if let Some(found) = self.avatar_glyphs.get(value) { return found.clone(); }
        let glyph = self.fonts.color_grapheme(value).map(|(w, h, data)| self.bind_rgba(&data, w, h));
        if self.avatar_glyphs.len() >= 64 { self.avatar_glyphs.clear(); }
        self.avatar_glyphs.insert(value.into(), glyph.clone());
        glyph
    }

    /// The face at `r`: the picture, the emoji, or the initial in the signal.
    pub(crate) fn draw_face(&mut self, scene: &mut Scene, r: Rect, face: &Face, name: &str) {
        let initial = initial_for(name);
        let saved = scene.clip();
        match (face, self.avatar.clone()) {
            (Face::Picture, Some(b)) => {
                scene.texture(r, b, saved);
                scene.layer(saved);
            }
            (Face::Emoji(e), _) if !e.trim().is_empty() => {
                let st = Style { font: self.f.ui, px: (r.h * 0.68).round(), color: self.theme.ink, tracking: 0.0 };
                let e = e.trim().graphemes(true).next().unwrap_or("?");
                if let Some(glyph) = self.avatar_glyph(e) {
                    let side = (r.w.min(r.h) * 0.9).round();
                    let tile = Rect::new(r.x + (r.w-side)*0.5, r.y + (r.h-side)*0.5, side, side);
                    scene.texture(tile, glyph, saved);
                    scene.layer(saved);
                    return;
                }
                let ew = self.fonts.measure(st, e);
                scene.layer(Some(saved.map_or(r, |clip| clip.intersect(&r))));
                self.fonts.draw(scene, st, r.x + ((r.w - ew) / 2.0).max(0.0), r.y + r.h * 0.5 + st.px * 0.36, e);
                scene.layer(saved);
            }
            _ => {
                scene.rect(r, self.surface.signal);
                // The signal can be any colour, white included (Blueprint).
                let st = Style { font: self.f.strong, px: (r.h * 0.5).round(), color: self.on_fill(self.surface.signal), tracking: 0.0 };
                let iw = self.fonts.measure(st, &initial);
                scene.layer(Some(saved.map_or(r, |clip| clip.intersect(&r))));
                self.fonts.draw(scene, st, r.x + (r.w - iw) / 2.0, r.y + r.h * 0.5 + st.px * 0.36, &initial);
                scene.layer(saved);
            }
        }
    }

    // A system browser keeps the pending flow alive behind the modal.
    // If nus owns HTTPS, avoid sending the user back to the blocked tab.
    fn github_copy_link() -> bool {
        !cfg!(target_os = "macos") && crate::default_browser::handles_https()
    }

    fn me_github_page(&mut self, url: &str) {
        if !url.starts_with("https://github.com/") || crate::background_check::enabled() { return; }
        if Self::github_copy_link() {
            if arboard::Clipboard::new().and_then(|mut cb| cb.set_text(url.to_string())).is_ok() {
                self.toast(icons::COPY, "Copied GitHub link", "Open it in another browser, then return here.", None);
            } else {
                self.notice_problem("Open in another browser", url);
            }
            return;
        }
        #[cfg(target_os = "macos")]
        let opened = {
            let mut command = nus_compat::command("/usr/bin/open");
            if crate::default_browser::handles_https() {
                command.args(["-b", "com.apple.Safari"]);
            }
            command.arg(url).spawn().is_ok()
        };
        #[cfg(windows)]
        let opened = {
            use windows_sys::Win32::UI::Shell::ShellExecuteW;
            let wide: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
            unsafe {
                ShellExecuteW(std::ptr::null_mut(), std::ptr::null(), wide.as_ptr(),
                    std::ptr::null(), std::ptr::null(), 1) as isize > 32
            }
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let opened = nus_compat::command("xdg-open").arg(url).spawn().is_ok();
        if !opened { self.notice_problem("Open in another browser", url); }
    }

    fn me_found_any(&self, host: &str) -> bool {
        self.me_card.found.as_ref().filter(|p| p.host == host).and_then(|p| p.result()).is_some_and(|v| !v.is_empty())
    }

    /// Sign-ins this machine already has for `host`, one row each with
    /// CONTINUE AS; a quiet line while nus looks. Returns the y after.
    fn me_found_rows(&mut self, scene: &mut Scene, bx: f32, mut y: f32, bw: f32, host: &str) -> f32 {
        if self.me_card.found.as_ref().is_none_or(|p| p.host != host) {
            self.me_button(scene,bx,y+self.px(14.),"FIND A LOCAL SIGN-IN",false,CardHit::Sync(Tool::FindSignIn));
            return y+self.px(40.);

        }
        let Some(found) = self.me_card.found.as_ref().map(|p| p.result()) else { return y };
        let t = self.theme.clone();
        let strong = self.label_strong();
        let dim = Style { color: t.dim, ..self.label() };
        match found {
            None => {
                let note = self.fit(dim, "Looking for a local sign-in…", bw);
                self.fonts.draw(scene, dim, bx, y + self.px(10.0), &note);
                self.dirty = true;
                y + self.px(24.0)
            }
            Some(v) if v.is_empty() => {
                let note = self.fit(dim, "No local sign-in found.", bw);
                self.fonts.draw(scene, dim, bx, y + self.px(14.0), &note);
                y + self.px(30.0)
            }
            Some(v) => {
                for (i, f) in v.iter().take(2).enumerate() {
                    let row = Rect::new(bx, y, bw, self.px(44.0));
                    scene.outline(row, self.px(m::STRUCTURE), t.ink);
                    let base = row.y + row.h * 0.5 + self.px(4.0);
                    let word = "USE ACCOUNT";
                    let bw2 = self.fonts.measure(strong, word) + self.px(24.0);
                    let source = format!("{} · {}", f.user, f.source);
                    let label = self.fit(strong, &source, (row.w - bw2 - self.px(32.0)).max(0.0));
                    self.fonts.draw(scene, strong, bx + self.px(12.0), base, &label);
                    self.me_button(scene, row.right() - bw2 - self.px(8.0), base, word, false, CardHit::ForgeFound(i as u8));
                    y += row.h + self.px(8.0);
                }
                let note = self.fit(dim, "Saved to the vault only if you choose an account.", bw);
                self.fonts.draw(scene, dim, bx, y + self.px(8.0), &note);
                y + self.px(22.0)
            }
        }
    }

    pub(crate) fn me_button(&mut self, scene: &mut Scene, x: f32, base: f32, word: &str, primary: bool, hit: CardHit) -> f32 {
        let strong = self.label_strong();
        let t = self.theme.clone();
        let w = self.fonts.measure(strong, word) + self.px(24.0);
        let b = Rect::new(x, base - self.px(m::LABEL_PX) - self.px(8.0), w, self.px(m::LABEL_PX) + self.px(16.0));
        if hit == CardHit::Next && (!self.me_card.valid() || self.avatar_pick.is_some()) {
            scene.outline(b, self.px(m::HAIRLINE), t.tint);
            self.fonts.draw(scene, Style { color: t.dim, ..strong }, b.x + self.px(12.0), base, word);
            return w;
        }
        let hot = b.contains(self.mouse.0, self.mouse.1);
        if primary {
            scene.rect(Rect::new(b.x + self.px(3.0), b.y + self.px(3.0), b.w, b.h), t.ink);
            scene.rect(b, if hot { t.ink } else { self.surface.signal });
            scene.outline(b, self.px(m::STRUCTURE), t.ink);
            // Paper or ink, whichever reads on this theme's signal (white in Blueprint).
            let on = self.on_fill(if hot { t.ink } else { self.surface.signal });
            self.fonts.draw(scene, Style { color: on, ..strong }, b.x + self.px(12.0), base, word);
        } else {
            scene.rect(b, if hot { t.tint } else { t.paper });
            scene.outline(b, self.px(m::HAIRLINE), t.ink);
            self.fonts.draw(scene, strong, b.x + self.px(12.0), base, word);
        }
        self.me_card.hits.push((b, hit));
        w
    }

    /// The same cursor drives selection, horizontal scrolling and pointer placement.
    fn me_input(&mut self, scene: &mut Scene, x: f32, y: f32, w: f32, hint: &str) -> f32 {
        let t = self.theme.clone();
        let large = self.me_card.first && self.me_card.rect.h >= self.px(450.0);
        let st = Style { font: self.f.ui, px: self.px(if large { 21.0 } else { 16.0 }), color: t.ink, tracking: 0.0 };
        let r = Rect::new(x, y, w, self.px(if large { 50.0 } else { 40.0 }));
        let base = y + (r.h * 0.5 + st.px * 0.35).round();
        let inset = self.px(11.0);
        let inner = Rect::new(r.x + inset, r.y + self.px(3.0), r.w - 2.0 * inset, r.h - self.px(6.0));
        scene.rect(r, t.paper);
        scene.outline(r, self.px(m::STRUCTURE), t.ink);
        scene.hline(r.x, r.bottom() - self.px(3.0), r.w, self.px(3.0), self.surface.signal);
        let saved = scene.clip();
        scene.layer(Some(saved.map_or(inner, |old| old.intersect(&inner))));
        let c = &self.me_card;
        let mut text = c.display_input();
        let mut at = c.cursor.at(&text);
        let mut range = c.cursor.range(&text);
        if !c.composing.is_empty() {
            let (from, to) = range.unwrap_or((at, at));
            let replacement = if c.step == Some(Step::ForgeToken) || (c.step==Some(Step::Key) && c.sync_page.secret()) { "•".repeat(c.composing.chars().count()) } else { c.composing.clone() };
            text.replace_range(crate::field::byte_at(&text, from)..crate::field::byte_at(&text, to), &replacement);
            at = from + replacement.chars().count();
            range = Some((from, at));
        }
        let avatar = if self.me_card.picker.is_some() && !text.is_ascii() && text.graphemes(true).count() == 1 { self.avatar_glyph(&text) } else { None };
        let size = (st.px * 1.22).round();
        let stops = if avatar.is_some() { Vec::new() } else { self.fonts.stops(st, &text) };
        let width = |i: usize| if avatar.is_some() { if i == 0 { 0.0 } else { size } } else { stops[i] };
        let caret = width(at);
        let x = inner.x - (caret + self.px(8.0) - inner.w).max(0.0);
        if let Some((a, b)) = range {
            scene.rect(Rect::new(x + width(a), base - st.px, width(b) - width(a), st.px * 1.28), fade(t.ink, 0.18));
        }
        self.me_card.field = Some((r, x, st));
        if text.is_empty() {
            let hint = self.fit(st, hint, inner.w);
            self.fonts.draw(scene, Style { color: t.dim, ..st }, x + self.px(3.0), base, &hint);
        } else if let Some(glyph) = avatar {
            let clip = scene.clip();
            scene.texture(Rect::new(x, y + (r.h - size) * 0.5, size, size), glyph, clip);
            scene.layer(clip);
        } else {
            self.fonts.draw(scene, st, x, base, &text);
        }
        if range.is_none() {
            self.draw_line_caret(scene, x + caret, base, st.px, 1.0, self.last_key);
        }
        scene.layer(saved);
        r.bottom()
    }

    fn me_position_ime(&self) {
        if let Some((field, origin, style)) = self.me_card.field.filter(|_| self.me_card.ime) {
            // Keep the system composition popup at the caret, including when
            // a field is scrolled or its contents have been selected.
            let text = self.me_card.display_input();
            let at = self.me_card.cursor.at(&text);
            let x = origin + self.fonts.measure(style, &text[..crate::field::byte_at(&text, at)]);
            self.window.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(x as i32, field.y as i32),
                winit::dpi::PhysicalSize::new(1u32, field.h.max(1.0) as u32),
            );
        }
    }

    // Keep the words legible from frame one. The progress rail alone animates
    // between steps, so typing never races a title or field reveal.
    pub(crate) fn me_title(&mut self, scene: &mut Scene, mut style: Style, x: f32, base: f32, text: &str) -> f32 {
        let room = self.me_card.rect.right() - self.px(14.0) - x;
        let width = self.fonts.measure(style, text);
        if width > room && width > 0.0 {
            style.px = (style.px * room / width).floor().max(self.px(12.0));
        }
        let shown = self.fit(style, text, room);
        self.fonts.draw(scene, style, x, base, &shown)
    }

    pub(crate) fn draw_me_card(&mut self, scene: &mut Scene) {
        if self.me_card.mercury_reveal.is_some(){return;}
        if self.me_card.leaving && self.me_card.leave_from.is_none() {
            self.me_card.leave_from = Some(crate::clock::now());
            self.me_card.rise.replay(1.0, 0.0, self.motion.dur(base::PALETTE) * 3.6);
        }
        if !self.me_card.open && !self.me_card.rise.active() {
            self.me_card.leaving = false;
            self.me_card.leave_from = None;
            return;
        }
        // Arrival snapshots the first frame to reveal under the pen. Snapshot
        // the settled card, not an invisible first frame of its rise.
        let rise = if self.me_card.first && self.arriving() { 1.0 } else { self.me_card.rise.value() };
        if self.me_card.rise.active() {
            self.dirty = true;
        }
        self.me_card.shown = Some(self.me_card.step);
        let (w, h) = (self.target.size.0 as f32, self.target.size.1 as f32);
        let t: Theme = self.theme.clone();
        let ink = t.ink;
        let label = self.label();
        let strong = self.label_strong();
        let ui = self.ui();
        let ui_strong = self.ui_strong();
        let dim = Style { color: t.dim, ..label };
        self.me_ime_enabled(self.me_card.open && self.me_card.typing());
        self.me_card.field = None;
        let compact = h < self.px(480.0);
        let pad = self.px(if w < self.px(440.0) { 14.0 } else { 22.0 });
        let step = self.me_card.step;
        let wide = matches!(step, Some(Step::Hello) | Some(Step::Sync) | Some(Step::Folder) | Some(Step::Forge) | Some(Step::ForgeToken) | Some(Step::ForgeWait) | Some(Step::Key) | Some(Step::Import) | Some(Step::ImportSources) | Some(Step::ImportReview) | Some(Step::Terms));
        // The first walk is a room of its own: bigger, centered, with the
        // steps down its left side so you can see where you are.
        let roomy = self.me_card.first || self.me_card.leaving;
        let rail_w = if roomy && w >= self.px(720.0) && h >= self.px(420.0) { self.px(184.0) } else { 0.0 };
        let margin = self.px(if w < self.px(500.0) || compact { 12.0 } else { 24.0 });
        let cw = self.px(if roomy { 800.0 } else if wide { 480.0 } else { 402.0 }).min(w - 2.0 * margin);
        self.me_card.hits.clear();

        // Height by what's on the card.
        let editing = self.me_card.editing;
        let has_me = self.me.is_some();
        let head_h = self.px(if compact { 56.0 } else { 76.0 });
        let foot_h = self.px(if compact { 48.0 } else { 58.0 });
        let row_h = if step.is_none(){((h-head_h-foot_h-self.px(32.0))/6.0).clamp(self.px(24.0),self.px(40.0))}else{self.px(40.0)};
        let body_h = match step {
            Some(Step::Import) => self.px(if self.me_card.import.message.is_empty(){172.0}else{224.0}),
            Some(Step::ImportSources) => self.px(if self.me_card.import.message.is_empty(){296.0}else{338.0}),
            Some(Step::ImportReview) => self.px(312.0),
            None => row_h * 6.0 + self.px(12.0),
            Some(Step::Hello) => self.px(294.0),
            Some(Step::Name) | Some(Step::Device) => self.px(126.0),
            Some(Step::Face) => self.px(234.0),
            Some(Step::Sync) => self.px(74.0 + 73.0 * self.me_card.destinations().len() as f32),
            Some(Step::Folder) => self.px(186.0),
            Some(Step::Forge) => self.px(if self.me_card.forge == crate::forge::Kind::GitHub { 310.0 } else { 212.0 }),
            Some(Step::ForgeToken) => self.px(300.0),
            Some(Step::ForgeWait) => self.px(222.0),
            Some(Step::Key) => self.px(246.0),
            Some(Step::Terms) => self.px(300.0),
            Some(Step::Done) => self.px(126.0),
        };
        let body_h=if matches!(step,Some(Step::Import|Step::ImportSources|Step::ImportReview)){body_h.min((h-head_h-foot_h-self.px(20.0)).max(self.px(150.0)))}else{body_h};
        let ch = if roomy { self.px(506.0) } else { head_h + body_h + foot_h };
        let top = if roomy && self.window.fullscreen().is_none() { self.window_shell_rect().bottom() } else { 0.0 };
        let ch = ch.min(h - top - self.px(if compact { 14.0 } else { 26.0 }));

        // Where: over the avatar, or the middle.
        let sb = self.sidebar_rect();
        let anchored = !roomy && self.sidebar_visible() && sb.w > self.px(60.0);
        let (cx, cy) = if anchored {
            let x = (sb.x + self.px(8.0)).min(w - cw - self.px(8.0)).max(self.px(8.0));
            let y = (sb.bottom() - self.px(m::FOOT_H) - self.px(10.0) - ch).max(self.px(8.0));
            (x, y)
        } else {
            (((w - cw) / 2.0).round(), (top + (h - top - ch) * 0.5).round())
        };
        let leaving = self.me_card.leaving;
        if leaving && !self.me_card.rise.active() {
            // Gone: Welcome has the room now.
            self.me_card.leaving = false;
            self.me_card.leave_from = None;
            return;
        }
        // Rising, the card lifts a little into place; leaving, it drops out
        // of sight, gathering speed, as Welcome opens behind it.
        let cy = if leaving { cy + (1.0 - rise).powi(2) * (h - cy + self.px(24.0)) } else { cy + (1.0 - rise) * self.px(12.0) };
        let r = Rect::new(cx.round(), cy.round(), cw, ch);
        self.me_card.rect = r;
        // The frame glides to a new step's size and place; the step is laid
        // out where it will end, and shown through the frame as it moves.
        let glide = self.motion.dur(220.0);
        let frame = match self.me_card.frame {
            _ if glide <= 0.0 || leaving || self.me_card.rise.active() => {
                self.me_card.frame = Some((r, r, crate::clock::now()));
                r
            }
            Some((from, to, at)) => {
                let shown_now = {
                    let k = (crate::clock::since(at).as_secs_f32() / glide).clamp(0.0, 1.0);
                    let e = 1.0 - (1.0 - k).powi(3);
                    Rect::new(from.x + (to.x - from.x) * e, from.y + (to.y - from.y) * e, from.w + (to.w - from.w) * e, from.h + (to.h - from.h) * e)
                };
                if to != r {
                    self.me_card.frame = Some((shown_now, r, crate::clock::now()));
                    self.dirty = true;
                    shown_now
                } else {
                    if shown_now != r {
                        self.dirty = true;
                    }
                    shown_now
                }
            }
            None => {
                self.me_card.frame = Some((r, r, crate::clock::now()));
                r
            }
        };
        let gliding = frame != r;

        scene.layer(None);
        let a = if leaving { rise.sqrt() } else { rise };
        if roomy { scene.rect(Rect::new(0.0, 0.0, w, h), fade(t.paper, a * 0.90)); }
        scene.rect(Rect::new(frame.x + self.px(8.0), frame.y + self.px(8.0), frame.w, frame.h), fade(ink, a));
        scene.rect(frame, fade(t.paper, a));
        scene.outline(frame, self.px(m::FLOATING), fade(ink, a));
        if a < 0.999 && !leaving {
            scene.layer(Some(Rect::new(r.x, r.y, r.w, r.h * a.max(0.01))));
        } else if gliding {
            let inner = frame.inset(self.px(m::FLOATING));
            scene.layer(Some(inner));
        }

        if self.me_card.picker.is_some() {
            self.draw_emoji_picker(scene, r, pad);
            self.me_position_ime();
            scene.layer(None);
            return;
        }

        // Head: the face, the name, the device; the badge.
        let fsz = self.px(40.0);
        let fr = Rect::new(r.x + pad, r.y + ((head_h - fsz) / 2.0).round(), fsz, fsz);
        // Never derive a name from another field (in particular a token or key).
        let joining = !has_me && self.me_card.intent == Intent::Join && !self.me_card.needs_identity;
        let preview = if joining && self.me_card.sync_page == Page::Review {
            self.sync.panel.review_identity().map(|(name, face)| (name.to_owned(), face))
        } else { None };
        let name = if let Some((name, _)) = &preview {
            name.clone()
        } else if joining {
            "Join a profile".to_string()
        } else if step == Some(Step::Name) {
            self.me_card.input.trim().to_string()
        } else if !self.pending_name.is_empty() {
            self.pending_name.clone()
        } else {
            self.me_name()
        };
        let face = if matches!(step, Some(Step::Name | Step::Face)) || !has_me || !self.pending_name.is_empty() {
            self.me_card.face.clone()
        } else {
            self.me.as_ref().map_or_else(Face::default, |m| m.face.clone())
        };
        let hello = step == Some(Step::Hello);
        if let Some((_, preview_face)) = preview {
            self.draw_face(scene, fr, &preview_face, &name);
        } else if hello || joining {
            let mark = Style { font: self.f.wordmark, px: self.px(30.0), color: ink, tracking: 0.0 };
            self.fonts.draw(scene, mark, fr.x, fr.y + self.px(29.0), "nus");
        } else {
            self.draw_face(scene, fr, &face, &name);
        }
        let nx = fr.right() + self.px(14.0);
        let base1 = r.y + head_h / 2.0 - self.px(2.0);
        let big = Style { font: self.f.strong, px: self.px(16.0), color: ink, tracking: 0.0 };
        let (stages, at) = self.me_card.stages();
        let progress = format!("STEP {} OF {}", at + 1, stages.len());
        if !hello {
            let available = r.right() - pad - nx - self.px(if has_me && !roomy { 82.0 } else { 0.0 });
            let shown_name = if name.is_empty() { "Your name" } else { &name };
            self.fonts.draw(scene, big, nx, base1, &self.fit(big, shown_name, available));
            let under = if roomy && rail_w == 0.0 {
                format!("{}  /  {}", progress, stages[at].caps())
            } else if step == Some(Step::Device) {
                self.me_card.input.clone()
            } else if let Some(device) = &self.me_card.draft_device {
                device.clone()
            } else if has_me { device() } else { "Local profile".into() };
            self.fonts.draw_as_is(scene, dim, nx, base1 + self.px(18.0), &self.fit_as_is(dim, &under, available));
        } else {
            let label = if has_me { "SYNC" } else { "PROFILE SETUP" };
            self.fonts.draw(scene, dim, r.right() - pad - self.fonts.measure(dim, label), base1 + self.px(6.0), label);
        }
        if let Some(me) = self.me.as_ref().filter(|_| !roomy && !hello) {
            // The masthead number: the day as the issue number — DAY in small
            // caps over an italic numeral, a hairline above and below, no box.
            let days = me.days();
            let word = format!("No. {days}");
            let num = Style { font: self.f.wordmark, px: self.px(18.0), color: ink, tracking: 0.0 };
            let cap = Style { color: t.dim, px: self.px(9.5), tracking: self.px(1.4), ..label };
            let bw = self.fonts.measure(num, &word).max(self.fonts.measure(cap, "DAY")) + self.px(4.0);
            let bh = self.px(38.0);
            let br = Rect::new(r.right() - pad - bw, r.y + ((head_h - bh) / 2.0).round(), bw, bh);
            scene.hline(br.x, br.y, br.w, self.px(m::HAIRLINE), ink);
            scene.hline(br.x, br.bottom() - self.px(m::HAIRLINE), br.w, self.px(m::HAIRLINE), ink);
            let cw = self.fonts.measure(cap, "DAY");
            self.fonts.draw(scene, cap, br.right() - self.px(2.0) - cw, br.y + self.px(13.0), "DAY");
            let nw = self.fonts.measure(num, &word);
            self.fonts.draw(scene, num, br.right() - self.px(2.0) - nw, br.bottom() - self.px(7.0), &word);
            let tip = format!("{} with nus · since {}", me.day_word(), me.created);
            self.me_tip(hover_key("me-badge", 0), br, tip);
            self.me_card.hits.push((br, CardHit::Badge));
            // Held: the sky this build was made under (skyview.rs).
            if let Some(since) = self.me_card.badge_held {
                let held = crate::clock::since(since).as_secs_f32();
                if held > 0.4 {
                    self.draw_build_sky(scene, br, r, ((held - 0.4) / 0.3).min(1.0));
                    self.dirty = true;
                } else {
                    // Wake the frame loop to see the press become a hold.
                    self.dirty = true;
                }
            }
        }
        scene.hline(r.x, r.y + head_h - self.px(m::STRUCTURE), r.w, self.px(m::STRUCTURE), ink);

        // The steps, down the left of the first walk.
        if rail_w > 0.0 {
            let rail = Rect::new(r.x, r.y + head_h, rail_w, r.h - head_h);
            scene.rect(rail, fade(t.tint, 0.6));
            scene.vline(rail.right(), rail.y, rail.h, self.px(m::HAIRLINE), ink);
            // The marker travels to the step; the step just finished has its
            // check drawn in, left to right.
            let travel = self.motion.dur(260.0);
            let marker = match self.me_card.rail {
                Some((_, to, _)) if to != at as f32 => {
                    let shown = self.me_card.rail.map(|(f, to, s)| { let k = if travel > 0.0 { (crate::clock::since(s).as_secs_f32() / travel).clamp(0.0, 1.0) } else { 1.0 }; f + (to - f) * (1.0 - (1.0 - k).powi(3)) }).unwrap_or(at as f32);
                    if (at as f32) > to {
                        self.me_card.checked = Some((at - 1, crate::clock::now()));
                    }
                    self.me_card.rail = Some((shown, at as f32, crate::clock::now()));
                    shown
                }
                Some((from, to, s)) => {
                    let k = if travel > 0.0 { (crate::clock::since(s).as_secs_f32() / travel).clamp(0.0, 1.0) } else { 1.0 };
                    if k < 1.0 {
                        self.dirty = true;
                    }
                    from + (to - from) * (1.0 - (1.0 - k).powi(3))
                }
                None => {
                    self.me_card.rail = Some((at as f32, at as f32, crate::clock::now()));
                    at as f32
                }
            };
            let draw_in = self.motion.dur(220.0);
            let mut ry = rail.y + self.px(22.0);
            for (k, name) in stages.iter().enumerate() {
                let done = k < at;
                let now = k == at;
                let dot = Rect::new(rail.x + pad, ry - self.px(9.0), self.px(10.0), self.px(10.0));
                if done {
                    let reveal = match self.me_card.checked {
                        Some((c, s)) if c == k && draw_in > 0.0 => (crate::clock::since(s).as_secs_f32() / draw_in).clamp(0.0, 1.0),
                        _ => 1.0,
                    };
                    if reveal < 1.0 {
                        self.dirty = true;
                        let saved = scene.clip();
                        scene.layer(Some(Rect::new(dot.x - self.px(1.0), dot.y - self.px(2.0), self.px(13.0) * reveal, self.px(14.0))));
                        self.fonts.draw_icon(scene, icons::CHECK, self.px(11.0), dot.x, dot.y - self.px(0.5), ink);
                        scene.layer(saved);
                    } else {
                        self.fonts.draw_icon(scene, icons::CHECK, self.px(11.0), dot.x, dot.y - self.px(0.5), ink);
                    }
                } else if !now {
                    scene.outline(dot, self.px(m::HAIRLINE), t.dim);
                }
                if k == 0 {
                    // The marker, wherever its travel has it.
                    let my = dot.y + marker * self.px(34.0);
                    scene.rect(Rect::new(dot.x, my, dot.w, dot.h), self.surface.signal);
                }
                let st = Style { color: if now || done { ink } else { t.dim }, ..if now { ui_strong } else { ui } };
                self.fonts.draw(scene, st, dot.right() + self.px(12.0), ry, name);
                ry += self.px(34.0);
            }
            let st = Style { color: t.dim, ..label };
            let word = progress;
            self.fonts.draw(scene, st, rail.x + pad, rail.bottom() - self.px(18.0), &word);
        }

        // Body.
        let bx = r.x + rail_w + pad;
        let bw = r.w - rail_w - 2.0 * pad;
        let large = roomy && r.h >= self.px(450.0);
        let mut y = r.y + head_h + self.px(if large { 26.0 } else { 14.0 });
        let title = Style { font: self.f.serif, px: self.px(if large { 27.0 } else { 21.0 }), color: ink, tracking: 0.0 };
        let note = Style { color: t.dim, ..ui };
        let foot_base = r.bottom() - foot_h / 2.0 + self.px(4.0);
        if roomy {
            scene.hline(r.x + rail_w, r.bottom() - foot_h, r.w - rail_w, self.px(m::HAIRLINE), t.tint);
        }
        match step {
            Some(Step::Import|Step::ImportSources|Step::ImportReview) => self.draw_import_page(scene,bx,y,bw,foot_base),
            None => {
                let me = self.me.clone().unwrap_or(Me { name: os_user(), face: Face::Initial, created: today() });
                let face_word = match &me.face {
                    Face::Initial => "the initial".to_string(),
                    Face::Emoji(e) => e.clone(),
                    Face::Picture => "profile/avatar.png".to_string(),
                };
                let has_folder = !self.behavior.sync_folder.is_empty();
                let has_git = !self.behavior.sync_git.is_empty();
                let sync = if !has_folder && !has_git {
                    "This device only".to_string()
                } else if !self.sync_ready() {
                    "Waiting for a key".to_string()
                } else if self.sync.rx.is_some() {
                    "Syncing…".to_string()
                } else if crate::syncui::pending_transfer().is_some() {
                    "First transfer pending".to_string()
                } else if self.sync.last.as_ref().is_some_and(|(_, r)| !r.errors.is_empty()) {
                    "Could not sync".to_string()
                } else if has_folder && has_git {
                    "Folder + Git".to_string()
                } else if has_git {
                    match crate::forge::load() {
                        Some(f) if f.clone_url == self.behavior.sync_git => f.word(),
                        _ => "Git repository".to_string(),
                    }
                } else {
                    "Sync folder".to_string()
                };
                let rows: Vec<(&str, String, (&'static str, &'static str), CardHit)> = vec![
                    ("NAME", me.name.clone(), icons::TEXT_AA, CardHit::Edit(Step::Name)),
                    ("AVATAR", face_word, icons::SMILEY, CardHit::Edit(Step::Face)),
                    ("DEVICE", device(), icons::DESKTOP, CardHit::Edit(Step::Device)),
                    ("SYNC", sync, icons::BROADCAST, CardHit::SetupSync),
                    ("PRIVATE", "no usage telemetry".into(), icons::EYE_SLASH, CardHit::Folder),
                    ("USED SINCE", me.created.clone(), icons::CALENDAR, CardHit::Badge),
                ];
                let (mx, my) = self.mouse;
                for (k, (what, value, icon, hit)) in rows.into_iter().enumerate() {
                    let rr = Rect::new(r.x, y, r.w, row_h);
                    if rr.contains(mx, my) && k < 4 {
                        scene.rect(rr, t.tint);
                    }
                    let base = y + row_h / 2.0 + self.px(4.0);
                    let isz = self.px(14.0);
                    self.fonts.draw_icon(scene, icon, isz, bx, base - isz + self.px(2.0), if k == 4 { t.dim } else { ink });
                    self.fonts.draw(scene, label, bx + isz + self.px(10.0), base, what);
                    let vx = bx + isz + self.px(10.0) + self.fonts.measure(label,"USED SINCE") + self.px(12.0);
                    let vs = if k == 4 { dim } else { ui };
                    let vw = r.right() - pad - vx - self.px(20.0);
                    if k == 1 && matches!(me.face, Face::Emoji(_)) {
                        let d = self.px(22.0).min(row_h);
                        self.draw_face(scene, Rect::new(vx, rr.y + (row_h - d) * 0.5, d, d), &me.face, &me.name);
                    } else {
                        let vf = self.fit(vs, &value, vw);
                        self.fonts.draw(scene, vs, vx, base, &vf);
                    }
                    if k < 4 {
                        let px = self.px(12.0);
                        self.fonts.draw_icon(scene, if k == 3 { icons::CARET_RIGHT } else { icons::PENCIL }, px, r.right() - pad - px, base - px + self.px(2.0), t.dim);
                    }
                    if k < 4 {
                        scene.hline(bx, y + row_h - self.px(m::HAIRLINE), bw, self.px(m::HAIRLINE), t.tint);
                    }
                    self.me_card.hits.push((rr, hit));
                    y += row_h;
                }
                let mut x = bx;
                x += self.me_button(scene, x, foot_base, "MORE", true, CardHit::More) + self.px(10.0);
                let _ = x;
                let cw2 = self.fonts.measure(strong, "CLOSE") + self.px(24.0);
                self.me_button(scene, r.right() - pad - cw2, foot_base, "CLOSE", false, CardHit::Close);
            }
            Some(Step::Hello | Step::Sync) => {
                let heading = match (hello, has_me, self.me_card.intent) {
                    (true, true, _) => "Sync your profile",
                    (true, false, _) => "Welcome to nus.",
                    (_, _, Intent::Join) => "Where is your profile?",
                    (_, _, Intent::Create) => "Where should nus sync?",
                    _ => "Manage sync",
                };
                let choices = self.me_card.choices();
                let n = choices.len() as f32;
                let end = r.bottom() - foot_h - self.px(if large { 22.0 } else { 12.0 });
                if end - y > self.px(34.0 * n + 44.0) {
                    self.me_title(scene, title, bx, y + title.px, heading);
                    y += title.px + self.px(if large { 20.0 } else { 13.0 });
                }
                let gap = self.px(if large { 10.0 } else { 7.0 });
                let rh = ((end - y - gap * (n - 1.0)) / n).floor().min(self.px(87.0));
                for hit in choices {
                    let (word, detail, icon) = self.me_card.choice_info(hit);
                    let on = self.me_card.chosen(hit);
                    let row = Rect::new(bx, y, bw, rh);
                    let hover = row.contains(self.mouse.0, self.mouse.1);
                    if on {
                        let d = self.px(3.0);
                        scene.rect(Rect::new(bx + d, y + d, bw, rh), ink);
                    }
                    scene.rect(row, t.paper);
                    if on || hover { scene.rect(row, if on { t.tint } else { fade(t.tint, 0.6) }); }
                    scene.outline(row, self.px(if on { m::STRUCTURE } else { m::HAIRLINE }), if on || hover { ink } else { t.dim });
                    let size = self.px(if large { 19.0 } else { 16.0 });
                    let edge = self.px(if large { 17.0 } else { 12.0 });
                    let x = bx + edge * 2.0 + size;
                    let avail = (bw - 4.0 * edge - 2.0 * size).max(self.px(12.0));
                    let cy = (y + rh / 2.0).round();
                    self.fonts.draw_icon(scene, icon, size, bx + edge, cy - size / 2.0, if on { self.surface.signal } else { ink });
                    self.fonts.draw_icon(scene, if on { icons::CHECK_CIRCLE } else { icons::CIRCLE }, size,
                        bx + bw - edge - size, cy - size / 2.0, if on { ink } else { t.dim });
                    let small = Style { color: if on { ink } else { t.dim }, ..label };
                    let lines = crate::reader::wrap(&self.fonts, small, detail, avail);
                    let count = if rh >= self.px(65.0) && lines.len() == 2 { 2 }
                        else if rh >= self.px(46.0) { 1 } else { 0 };
                    let base = cy + self.px(4.0 - 8.0 * count as f32);
                    self.fonts.draw(scene, ui_strong, x, base, &self.fit(ui_strong, word, avail));
                    if count == 1 {
                        self.fonts.draw(scene, small, x, base + self.px(18.0), &self.fit(small, detail, avail));
                    } else if count == 2 {
                        for (i, line) in lines.iter().enumerate() {
                            self.fonts.draw(scene, small, x, base + self.px(18.0 + 15.0 * i as f32), line);
                        }
                    }
                    self.me_card.hits.push((row, hit));
                    y += rh + gap;
                }
                let primary = if !hello && self.me_card.way == Way::Here { "KEEP IT HERE" } else { "NEXT" };
                let width = self.me_button(scene, bx, foot_base, primary, true, CardHit::Next);
                if !hello {
                    self.me_button(scene, bx + width + self.px(10.0), foot_base, "BACK", false, CardHit::Back);
                } else if !roomy {
                    self.me_button(scene, bx + width + self.px(10.0), foot_base, "CANCEL", false, CardHit::Close);
                }
            }
            Some(Step::Name | Step::Device) => {
                let device = step == Some(Step::Device);
                let (heading, placeholder, help) = if device && joining {
                    ("Name this device", "Device name", "Your name and avatar come from the profile you join.")
                } else if device {
                    ("Name this device", "Device name", "This label helps you tell devices apart if you turn on sync.")
                } else if self.me_card.needs_identity {
                    ("Choose a name", "Your name", "Your synced files have no profile name yet. Add one to finish setup.")
                } else {
                    ("What should we call you?", "Your name", "This name appears in your nus profile. A nickname works too.")
                };
                self.me_title(scene, title, bx, y + title.px, heading);
                y += title.px + self.px(if large { 24.0 } else { 12.0 });
                y = self.me_input(scene, bx, y, bw, placeholder);
                let hint = if self.me_card.valid() { help } else if device {
                    "Enter a device name to continue."
                } else { "Enter a name to continue." };
                for line in crate::reader::wrap(&self.fonts, if self.me_card.valid() { note } else { ui_strong }, hint, bw) {
                    self.fonts.draw(scene, if self.me_card.valid() { note } else { ui_strong }, bx, y + self.px(21.0), &line);
                    y += self.px(18.0);
                }
                if large {
                    let count = format!("{} / 40", self.me_card.input.chars().count());
                    self.fonts.draw(scene, dim, bx + bw - self.fonts.measure(dim, &count), y + self.px(22.0), &count);
                }
                let width = self.me_button(scene, bx, foot_base, if editing { "SAVE" } else { "NEXT" }, true, CardHit::Next);
                if device || !self.me_card.needs_identity {
                    self.me_button(scene, bx + width + self.px(10.0), foot_base, if editing { "CANCEL" } else { "BACK" }, false, CardHit::Back);
                }
            }
            Some(Step::Face) => {
                self.me_title(scene, title, bx, y + title.px, "Choose your avatar");
                y += title.px + self.px(if large { 22.0 } else { 12.0 });
                let gap = self.px(10.0);
                let tw = ((bw - 2.0 * gap) / 3.0).floor();
                let th = self.px(if !large { 68.0 } else if r.h < self.px(480.0) { 84.0 } else { 98.0 });
                let picked = if self.me_card.photo_focus { Face::Picture } else { self.me_card.face.clone() };
                for (k, word) in [(0, "Initial"), (1, "Emoji"), (2, "Photo")] {
                    let tr = Rect::new(bx + k as f32 * (tw + gap), y, tw, th);
                    let on = matches!((&picked, k), (Face::Initial, 0) | (Face::Emoji(_), 1) | (Face::Picture, 2));
                    let hot = tr.contains(self.mouse.0, self.mouse.1);
                    if on {
                        scene.rect(Rect::new(tr.x + self.px(3.0), tr.y + self.px(3.0), tw, th), ink);
                    }
                    // Tint is translucent. Give it an opaque base over the shadow.
                    scene.rect(tr, t.paper);
                    if hot || on { scene.rect(tr, t.tint); }
                    scene.outline(tr, self.px(if on { m::STRUCTURE } else { m::HAIRLINE }), if on || hot { ink } else { t.dim });
                    let sz = self.px(if large { 42.0 } else { 28.0 });
                    let fr = Rect::new(tr.x + ((tw - sz) * 0.5).round(), tr.y + ((th - sz - self.px(20.0)) * 0.5).round(), sz, sz);
                    match k {
                        0 => self.draw_face(scene, fr, &Face::Initial, &name),
                        1 => {
                            let emoji = if self.me_card.draft_emoji.is_empty() { "🙂".into() } else { self.me_card.draft_emoji.clone() };
                            self.draw_face(scene, fr, &Face::Emoji(emoji), &name);
                        }
                        _ if self.avatar.is_some() => self.draw_face(scene, fr, &Face::Picture, &name),
                        _ => { self.fonts.draw_icon(scene, icons::IMAGE, sz, fr.x, fr.y, t.dim); }
                    }
                    let st = if on { ui_strong } else { ui };
                    self.fonts.draw(scene, st, tr.x + ((tw - self.fonts.measure(st, word)) * 0.5).round(), tr.bottom() - self.px(10.0), word);
                    self.me_card.hits.push((tr, CardHit::Face(k)));
                }
                y += th + self.px(if large { 22.0 } else { 14.0 });
                match picked {
                    Face::Emoji(_) => {
                        self.me_button(scene, bx, y + self.px(18.0), "CHANGE EMOJI", false, CardHit::Face(1));
                    }
                    Face::Picture if self.me_card.photo_focus => {
                        for line in crate::reader::wrap(&self.fonts, note, "Choose a photo from this device. A square crop will appear here.", bw) {
                            self.fonts.draw(scene, note, bx, y + self.px(16.0), &line);
                            y += self.px(18.0);
                        }
                    }
                    Face::Picture => {
                        self.me_button(scene, bx, y + self.px(18.0), "CHANGE PHOTO", false, CardHit::PickPicture);
                    }
                    Face::Initial => {
                        for line in crate::reader::wrap(&self.fonts, note, "Your initial updates when you change your name.", bw) {
                            self.fonts.draw(scene, note, bx, y + self.px(16.0), &line);
                            y += self.px(18.0);
                        }
                    }
                }
                let primary = if self.me_card.photo_focus { "CHOOSE PHOTO" } else if editing { "SAVE" } else { "NEXT" };
                let width = self.me_button(scene, bx, foot_base, primary, true, CardHit::Next);
                self.me_button(scene, bx + width + self.px(10.0), foot_base, if editing { "CANCEL" } else { "BACK" }, false, CardHit::Back);
            }
            Some(Step::Folder) => {
                let heading = if self.me_card.icloud { "Your iCloud Drive folder" } else { "Choose a sync folder" };
                self.me_title(scene, title, bx, y + title.px, heading);
                y += title.px + self.px(if large { 24.0 } else { 12.0 });
                y = self.me_input(scene, bx, y, bw, "Folder path");
                let detail = match (self.me_card.intent, self.me_card.icloud) {
                    (Intent::Join, true) => "Use the same iCloud Drive folder as your other Mac. Wait for its files to download before you join.",
                    (Intent::Join, false) => "Choose the exact folder synced by your other device. Wait for its files to finish downloading.",
                    (Intent::Create, true) => "Use a dedicated folder in iCloud Drive. Choose this same folder when joining on another Mac.",
                    (Intent::Create, false) => "Choose an empty folder. Your other devices will need access to this same folder.",
                    _ => "Choose a dedicated folder on this machine, a shared drive or a cloud drive.",
                };
                for l in crate::reader::wrap(&self.fonts, note, detail, bw) {
                    self.fonts.draw(scene, note, bx, y + self.px(21.0), &l);
                    y += self.px(18.0);
                }
                let mut x = bx;
                x += self.me_button(scene, x, foot_base, "BROWSE", false, CardHit::Sync(Tool::Browse)) + self.px(10.0);
                x += self.me_button(scene, x, foot_base, "NEXT", true, CardHit::Next) + self.px(10.0);
                self.me_button(scene, x, foot_base, "BACK", false, CardHit::Back);
            }
            Some(Step::Forge) => {
                self.me_title(scene, title, bx, y + title.px, "Choose your Git host");
                y += title.px + self.px(if large { 22.0 } else { 12.0 });
                // Four chips.
                let picked = self.me_card.forge;
                let mut x = bx;
                for (k, kind) in crate::forge::Kind::ALL.iter().enumerate() {
                    let on = *kind == picked;
                    let w = ((bw - self.px(24.0)) / 4.0).floor();
                    let chip = Rect::new(x, y, w, self.px(m::LABEL_PX) + self.px(14.0));
                    if on {
                        scene.rect(chip, ink);
                    } else {
                        scene.outline(chip, self.px(m::HAIRLINE), ink);
                    }
                    self.fonts.draw(scene, Style { color: if on { self.on_fill(ink) } else { ink }, ..label }, x + ((w - self.fonts.measure(label, kind.name())) * 0.5).round(), chip.y + chip.h / 2.0 + self.px(4.0), kind.name());
                    self.me_card.hits.push((chip, CardHit::ForgeKind(k as u8)));
                    x += w + self.px(8.0);
                }
                y += self.px(m::LABEL_PX) + self.px(14.0) + self.px(14.0);
                if picked == crate::forge::Kind::GitHub {
                    y = self.me_found_rows(scene, bx, y, bw, picked.default_host());
                    let signin = crate::forge::client_id().is_some();
                    let repo = crate::forge::REPO;
                    let words = if signin && self.me_card.intent == Intent::Join {
                        format!("Sign in to the GitHub account that holds {repo}. Then pair or enter your recovery words.")
                    } else if signin {
                        format!("Sign in through your browser to connect the private {repo} repository.")
                    } else {
                        format!("Browser sign-in is unavailable in this build. Use a local account, a token for {repo} or a Git remote.")
                    };
                    for l in crate::reader::wrap(&self.fonts, dim, &words, bw) {
                        self.fonts.draw(scene, dim, bx, y + self.px(12.0), &l);
                        y += self.px(15.0);
                    }
                    let mut x = bx;
                    if signin {
                        x += self.me_button(scene, x, foot_base, "SIGN IN", true, CardHit::ForgeSignIn) + self.px(10.0);
                        x += self.me_button(scene, x, foot_base, "TOKEN", false, CardHit::ForgeToken) + self.px(10.0);
                    } else {
                        x += self.me_button(scene, x, foot_base, "USE A TOKEN", true, CardHit::ForgeToken) + self.px(10.0);
                    }
                    x += self.me_button(scene,x,foot_base,"REMOTE",false,CardHit::Sync(Tool::Remote))+self.px(8.);
                    self.me_button(scene, x, foot_base, "BACK", false, CardHit::Back);
                } else {
                    y = self.me_input(scene, bx, y, bw, picked.default_host());
                    let hint = format!("THE INSTANCE · THEN A TOKEN: {}", picked.token_hint()).to_uppercase();
                    for l in crate::reader::wrap(&self.fonts, dim, &hint, bw) {
                        self.fonts.draw(scene, dim, bx, y + self.px(16.0), &l);
                        y += self.px(15.0);
                    }
                    let mut x = bx;
                    x += self.me_button(scene, x, foot_base, "USE A TOKEN", true, CardHit::ForgeToken) + self.px(10.0);
                    x += self.me_button(scene,x,foot_base,"REMOTE",false,CardHit::Sync(Tool::Remote))+self.px(8.);
                    self.me_button(scene, x, foot_base, "BACK", false, CardHit::Back);
                }
            }
            Some(Step::ForgeToken) => {
                let kind = self.me_card.forge;
                let host = self.me_card.host.clone();
                y = self.me_found_rows(scene, bx, y, bw, &host);
                self.me_title(scene, strong, bx, y + self.px(8.0), &format!("{}A {} TOKEN", if self.me_found_any(&host) { "OR " } else { "" }, kind.name().to_uppercase()));
                y += self.px(22.0);
                y = self.me_input(scene, bx, y, bw, "Paste your access token");
                let hint = format!("{}. Your token stays on this device.", kind.token_hint());
                for l in crate::reader::wrap(&self.fonts, dim, &hint, bw) {
                    self.fonts.draw(scene, dim, bx, y + self.px(18.0), &l);
                    y += self.px(15.0);
                }
                let mut x = bx;
                x += self.me_button(scene, x, foot_base, "NEXT", true, CardHit::Next) + self.px(10.0);
                self.me_button(scene, x, foot_base, "BACK", false, CardHit::Back);
            }
            Some(Step::ForgeWait) => {
                use crate::forge::Phase;
                let phase = self.me_card.flow.as_ref().map(|f| f.phase()).unwrap_or(Phase::Failed("nothing running".into()));
                let focus = self.me_card.forge_focus;
                let head = Style { font: self.f.strong, px: self.px(15.0), color: ink, tracking: 0.0 };
                let isz = self.px(22.0);
                match &phase {
                    Phase::Starting => {
                        self.fonts.draw_icon(scene, icons::GITHUB, isz, bx, y, self.surface.signal);
                        self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), "Asking GitHub for a code…");
                        self.dirty = true;
                    }
                    Phase::Code { user_code, uri } => {
                        self.fonts.draw_icon(scene, icons::GITHUB, isz, bx, y, self.surface.signal);
                        self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), "Enter this code on GitHub");
                        y += self.px(36.0);
                        let code = Style { font: self.f.strong, px: self.px(if bw < self.px(340.0) { 19.0 } else { 28.0 }), color: ink, tracking: self.px(2.0) };
                        let cw = self.fonts.measure(code, user_code);
                        let cr = Rect::new(bx, y, cw + self.px(28.0), self.px(44.0));
                        scene.rect(Rect::new(cr.x + self.px(3.0), cr.y + self.px(3.0), cr.w, cr.h), ink);
                        scene.rect(cr, t.paper);
                        scene.outline(cr, self.px(m::STRUCTURE), ink);
                        self.fonts.draw(scene, code, cr.x + self.px(14.0), cr.y + self.px(31.0), user_code);
                        self.me_button(scene, cr.right() + self.px(12.0), cr.y + self.px(29.0), "COPY", false, CardHit::CopyCode);
                        y += self.px(44.0) + self.px(12.0);
                        let url = self.fit(dim, uri.trim_start_matches("https://"), bw);
                        self.fonts.draw(scene, dim, bx, y + self.px(12.0), &url);
                        self.dirty = true;
                    }
                    Phase::Verifying => {
                        self.fonts.draw_icon(scene, icons::LOCK_KEY, isz, bx, y, self.surface.signal);
                        self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), "Signing in…");
                        self.dirty = true;
                    }
                    Phase::Making => {
                        self.fonts.draw_icon(scene, icons::LOCK_KEY, isz, bx, y, self.surface.signal);
                        self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), "Checking private repository access…");
                        self.dirty = true;
                    }
                    Phase::Done(f) => {
                        self.fonts.draw_icon(scene, icons::CHECK, isz, bx, y, self.surface.signal);
                        let account = format!("{} · {}/{}", f.kind.name(), f.user, f.repo);
                        let name = self.fit(head, &account, bw - isz - self.px(12.0));
                        self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), &name);
                        y += self.px(34.0);
                        let next = match self.me_card.intent {
                            Intent::Join => "Repository connected. Pair with your other device or use recovery words to unlock the profile.",
                            Intent::Create => "Repository connected. Review the destination before sending your encrypted profile.",
                            _ => "Repository connected. Review the profile and sync destination next.",
                        };
                        for line in crate::reader::wrap(&self.fonts, ui, next, bw) {
                            self.fonts.draw(scene, ui, bx, y + self.px(12.0), &line);
                            y += self.px(19.0);
                        }
                    }
                    Phase::Failed(e) => {
                        self.fonts.draw_icon(scene, icons::WARNING, isz, bx, y, self.surface.signal);
                        let access = self.me_card.flow.as_ref().and_then(|flow| flow.github_access());
                        let heading = if access.is_some() { "Check repository access" } else { "Sign-in interrupted" };
                        self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), heading);
                        y += self.px(34.0);
                        let mut detail = e.clone();
                        if let Some(source) = access {
                            if self.me_card.intent == Intent::Create {
                                detail.push_str(" If needed, create it as private.");
                            }
                            detail.push_str(match source {
                                crate::forge::Source::App => " Grant the app read and write access to this repository only, then retry.",
                                crate::forge::Source::Token => " Check token permissions or choose Back to change accounts.",
                                crate::forge::Source::OAuth => " Check GitHub permissions or choose Back to change accounts.",
                            });
                        }
                        for l in crate::reader::wrap(&self.fonts, ui, &detail, bw) {
                            self.fonts.draw(scene, ui, bx, y + self.px(12.0), &l);
                            y += self.px(19.0);
                        }
                        if access.is_some() {
                            let mut x = bx;
                            let base = y + self.px(26.);
                            if self.me_card.intent == Intent::Create {
                                x += self.me_button(scene, x, base, if Self::github_copy_link() { "COPY NEW LINK" } else { "NEW REPO" },
                                    focus == CardHit::ForgeNewRepo, CardHit::ForgeNewRepo) + self.px(10.);
                            }
                            self.me_button(scene, x, base, if Self::github_copy_link() { "COPY ACCESS LINK" } else { "MANAGE ACCESS" },
                                focus == CardHit::ForgeGrant, CardHit::ForgeGrant);
                        }
                    }
                }
                let mut x = bx;
                match &phase {
                    Phase::Done(_) => x += self.me_button(scene, x, foot_base, "NEXT", true, CardHit::Next) + self.px(10.0),
                    Phase::Code { .. } => x += self.me_button(scene, x, foot_base, if Self::github_copy_link() { "COPY LINK" } else { "OPEN GITHUB" }, true, CardHit::OpenCodePage) + self.px(10.0),
                    Phase::Failed(_) if self.me_card.flow.as_ref().and_then(|flow| flow.github_access()).is_some() =>
                        x += self.me_button(scene, x, foot_base, "RETRY", focus == CardHit::Next, CardHit::Next) + self.px(10.0),
                    _ => {}
                }
                self.me_button(scene, x, foot_base, "BACK", focus == CardHit::Back, CardHit::Back);
            }
            Some(Step::Key) => self.draw_sync_panel(scene, title, bx, y, bw, foot_base),
            Some(Step::Terms) => {
                self.me_title(scene, title, bx, y + title.px, "Privacy and terms");
                y += title.px + self.px(14.0);
                // Three tabs: privacy, terms, licenses.
                let mut tx = bx;
                for (k, word) in ["PRIVACY", "TERMS", "LICENSES"].iter().enumerate() {
                    let on = self.me_card.terms_tab == k as u8;
                    let tw = self.fonts.measure(label, word) + self.px(22.0);
                    let chip = Rect::new(tx, y, tw, self.px(24.0));
                    if on { scene.rect(chip, ink); } else { scene.outline(chip, self.px(m::HAIRLINE), ink); }
                    self.fonts.draw(scene, Style { color: if on { t.paper } else { ink }, ..label }, tx + self.px(11.0), chip.y + self.px(16.0), word);
                    self.me_card.hits.push((chip, CardHit::TermsTab(k as u8)));
                    tx += tw + self.px(8.0);
                }
                y += self.px(36.0);
                let (lead, mut lines) = fine_print(self.me_card.terms_tab);
                // On a short screen scroll the summary with the document.
                let lead = if foot_base - y < self.px(205.0) {
                    lines.insert(0, lead.to_string());
                    ""
                } else { lead };
                for l in crate::reader::wrap(&self.fonts, ui_strong, lead, bw) {
                    self.fonts.draw(scene, ui_strong, bx, y + self.px(12.0), &l);
                    y += self.px(19.0);
                }
                y += self.px(8.0);
                // The document itself, scrolling in its own box.
                let boxr = Rect::new(bx, y, bw, (foot_base - self.px(34.0) - y).max(self.px(30.0)));
                scene.outline(boxr, self.px(m::HAIRLINE), t.dim);
                let inner = Rect::new(boxr.x + self.px(12.0), boxr.y + self.px(4.0), boxr.w - self.px(24.0), boxr.h - self.px(8.0));
                let body = Style { px: self.px(12.0), ..ui };
                let lh = self.px(17.0);
                let mut wrapped: Vec<String> = Vec::new();
                for line in &lines {
                    if line.is_empty() { wrapped.push(String::new()); continue; }
                    wrapped.extend(crate::reader::wrap(&self.fonts, body, line, inner.w));
                }
                let total = wrapped.len() as f32 * lh + self.px(16.0);
                self.me_card.terms_reach = (total - inner.h).max(0.0);
                self.me_card.terms_scroll = self.me_card.terms_scroll.min(self.me_card.terms_reach);
                let outer = scene.clip();
                scene.layer(Some(outer.map_or(inner, |c| c.intersect(&inner))));
                let mut ly = inner.y + self.px(16.0) - self.me_card.terms_scroll;
                for l in &wrapped {
                    if ly > inner.y - lh && ly < inner.bottom() + lh {
                        self.fonts.draw(scene, body, inner.x, ly, l);
                    }
                    ly += lh;
                }
                scene.layer(outer);
                if self.me_card.terms_reach > 0.0 {
                    let k = self.me_card.terms_scroll / self.me_card.terms_reach;
                    let th = (inner.h * inner.h / total).max(self.px(24.0));
                    scene.rect(Rect::new(boxr.right() - self.px(4.0), inner.y + (inner.h - th) * k, self.px(2.0), th), t.dim);
                }
                let mut x = bx;
                x += self.me_button(scene, x, foot_base, "AGREE AND FINISH", true, CardHit::Agree) + self.px(10.0);
                self.me_button(scene, x, foot_base, "BACK", false, CardHit::Back);
                let st = Style { color: t.dim, ..label };
                let note = "SCROLL TO READ · ALSO IN SETTINGS › PROFILE";
                let nw = self.fonts.measure(st, note);
                if x + self.px(120.0) + nw < r.right() - pad {
                    self.fonts.draw(scene, st, r.right() - pad - nw, foot_base, note);
                }
            }
            Some(Step::Done) => {
                let isz = self.px(22.0);
                self.fonts.draw_icon(scene, icons::HAND_WAVING, isz, bx, y, self.surface.signal);
                let head = Style { font: self.f.strong, px: self.px(15.0), color: ink, tracking: 0.0 };
                self.me_title(scene, head, bx + isz + self.px(12.0), y + self.px(16.0), "Your profile");
                y += self.px(34.0);
                let words = if self.sync_ready() {
                    "Check transfer status and manage connected devices in Settings → Sync."
                } else {
                    "Your profile is on this device. Click your avatar to edit it or open Settings for more options."
                };
                for l in crate::reader::wrap(&self.fonts, ui, words, bw) {
                    self.fonts.draw(scene, ui, bx, y + self.px(12.0), &l);
                    y += self.px(19.0);
                }
                let mut x = bx;
                x += self.me_button(scene, x, foot_base, "DONE", true, CardHit::Next) + self.px(10.0);
                self.me_button(scene, x, foot_base, "MORE", false, CardHit::More);
            }
        }
        self.me_position_ime();
        if large && self.me_card.valid() && matches!(step, Some(Step::Hello | Step::Name | Step::Device | Step::Face | Step::Sync | Step::Folder)) {
            let hint = match step {
                Some(Step::Hello | Step::Sync | Step::Face) => "Tab to choose · Enter to continue",
                _ => "Enter to continue",
            };
            let x = bx + bw - self.fonts.measure(dim, hint);
            let fits = self.me_card.hits.iter().all(|(r, _)| !r.contains(r.x + r.w * 0.5, foot_base) || r.right() + self.px(12.0) < x);
            if fits { self.fonts.draw(scene, dim, x, foot_base, hint); }
        }
        scene.hline(r.x, r.bottom() - foot_h, r.w, self.px(m::HAIRLINE), t.tint);
        scene.layer(None);
        // Hits are only live once the card has risen.
        if a < 0.9 {
            self.me_card.hits.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(logical_key: WKey) -> crate::app::KeyIn {
        crate::app::KeyIn {
            physical_key: winit::keyboard::PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified),
            logical_key, text: None, state: ElementState::Pressed, repeat: false,
        }
    }

    #[test]
    fn github_error_focus_matches_the_available_actions() {
        use CardHit::{Back, ForgeGrant, ForgeNewRepo, Next};
        let mut c = MeCard { intent: Intent::Create, ..Default::default() };
        for action in [ForgeNewRepo, ForgeGrant, Back, Next] {
            c.cycle_access_actions(false);
            assert_eq!(c.forge_focus, action);
        }
        c.intent = Intent::Join;
        for action in [Back, ForgeGrant, Next] {
            c.cycle_access_actions(true);
            assert_eq!(c.forge_focus, action);
        }
        c.cycle_access_actions(false);
        assert_eq!(c.forge_focus, ForgeGrant);
        c.seed(String::new());
        assert_eq!(c.forge_focus, Next);
    }

    #[test]
    fn cancelled_join_uses_local_identity_and_retains_device_label() {
        let mut c = MeCard {
            intent: Intent::Join, way: Way::Folder, icloud: true,
            draft_folder: Some("/cloud".into()), sync_page: Page::Transfer,
            draft_device: Some("Studio".into()), needs_identity: true,
            ..Default::default()
        };
        c.choose_local();
        assert_eq!(c.intent, Intent::Local);
        assert_eq!(c.way, Way::Here);
        assert_eq!(c.intent.first_step(false), Step::Name);
        assert!(!c.needs_identity && !c.icloud && c.draft_folder.is_none());
        assert_eq!(c.draft_device.as_deref(), Some("Studio"));
        assert!(!c.stages().0.contains(&"Sync"));
    }

    #[test]
    fn setup_routes_match_the_progress_rail() {
        assert_eq!(Intent::Join.first_step(false), Step::Device);
        assert_eq!(Intent::Create.first_step(false), Step::Name);
        assert_eq!(Intent::Local.first_step(false), Step::Name);
        assert_eq!(Intent::Create.first_step(true), Step::Sync);
        assert_eq!(Intent::Join.first_step(true), Step::Sync);
        let mut c = MeCard { first: true, intent: Intent::Join, step: Some(Step::Device), ..Default::default() };
        let (join, at) = c.stages();
        assert_eq!(join[at], "Device");
        assert!(!join.contains(&"Your name") && !join.contains(&"Avatar"));
        c.needs_identity = true;
        c.step = Some(Step::Name);
        let (incomplete, at) = c.stages();
        assert_eq!(incomplete[at - 1], "Sync");
        assert_eq!(incomplete[at], "Your name");
        c.intent = Intent::Local;
        assert!(!c.stages().0.contains(&"Sync"));
    }

    #[test]
    fn local_and_cloud_folder_drafts_do_not_cross_destinations() {
        let mut c = MeCard { intent: Intent::Join, step: Some(Step::Sync), ..Default::default() };
        assert!(!c.choices().contains(&CardHit::Way(0)));
        c.choose_destination(1);
        c.draft_folder = Some("/manual".into());
        if cfg!(target_os = "macos") {
            c.choose_destination(3);
            assert!(c.icloud && c.draft_folder.is_none());
            c.draft_folder = Some("/cloud".into());
            c.choose_destination(2);
            c.choose_destination(1);
            assert!(!c.icloud);
            assert_eq!(c.draft_folder.as_deref(), Some("/manual"));
            c.choose_destination(3);
            assert_eq!(c.draft_folder.as_deref(), Some("/cloud"));
        } else {
            assert!(!c.choices().contains(&CardHit::Way(3)));
        }
        c.choose_destination(0);
        assert_eq!(c.way, Way::Folder, "a join must never silently disconnect");
    }

    #[test]
    fn name_starts_selected_and_can_be_edited_in_place() {
        let mut card = MeCard { step: Some(Step::Name), ..Default::default() };
        card.seed("suggestion".into());
        let plain = winit::keyboard::ModifiersState::empty();
        card.edit(&key(WKey::Character("Zo".into())), plain);
        assert_eq!(card.input, "Zo");
        card.edit(&key(WKey::Named(NamedKey::ArrowLeft)), plain);
        card.edit(&key(WKey::Character("é".into())), plain);
        assert_eq!(card.input, "Zéo");
        card.seed("   ".into());
        assert!(!card.valid());
        assert_eq!(initial_for("  élodie"), "É");
    }

    #[test]
    fn picker_handles_compound_emoji_search_and_cancellation() {
        let mut card = MeCard { step: Some(Step::Face), ..Default::default() };
        let plain = winit::keyboard::ModifiersState::empty();
        card.choose_emoji("🙂".into());
        for emoji in ["👩🏾‍💻", "🇨🇦", "👩‍👧‍👧", "🌈"] {
            card.open_emoji();
            for ch in emoji.chars() {
                card.picker_key(&key(WKey::Character(ch.to_string().into())), plain);
            }
            assert_eq!(card.input, emoji);
            card.picker_key(&key(WKey::Named(NamedKey::Enter)), plain);
            assert_eq!(card.face, Face::Emoji(emoji.into()));
            assert!(card.picker.is_none());
        }
        card.open_emoji();
        card.picker_key(&key(WKey::Character("zzzz".into())), plain);
        card.picker_key(&key(WKey::Named(NamedKey::Enter)), plain);
        assert!(card.picker.is_some());
        card.picker_key(&key(WKey::Named(NamedKey::Escape)), plain);
        assert_eq!(card.face, Face::Emoji("🌈".into()));
        assert_eq!(card.input, "🌈");
        card.open_emoji();
        card.picker_key(&key(WKey::Character("MOON".into())), plain);
        card.picker_key(&key(WKey::Named(NamedKey::Enter)), plain);
        assert_eq!(card.face, Face::Emoji("🌙".into()));
    }

    #[test]
    fn civil_dates_round_trip() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2026, 9, 17), (2026, 12, 31), (1999, 3, 1)] {
            let z = days_from_civil(y, m, d);
            assert_eq!(civil_from_days(z), (y, m, d));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(1970, 1, 2), 1);
        assert_eq!(parse_date("2026-09-17"), Some(days_from_civil(2026, 9, 17)));
        assert_eq!(parse_date("nope"), None);
    }

    #[test]
    fn the_badge_counts_from_day_one() {
        let me = Me { name: "seb".into(), face: Face::Initial, created: today() };
        assert_eq!(me.days(), 1);
        assert_eq!(me.day_word(), "day 1");
        let (y, m, d) = civil_from_days(today_days() - 11);
        let me = Me { name: "seb".into(), face: Face::Initial, created: format!("{y:04}-{m:02}-{d:02}") };
        assert_eq!(me.days(), 12);
        assert_eq!(me.day_word(), "12 days");
        assert_eq!(me.initial(), "S");
    }
}
