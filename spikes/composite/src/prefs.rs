//! Preferences on disk: profile/settings.json. Saved after every change
//! from the settings tab; loaded at launch. (v1: ~/.config/nus, and
//! init.luau can set the same fields.)

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
static REVISION: AtomicU64 = AtomicU64::new(0);

use crate::anim::{LoadBar, Motion};
use crate::app::App;
use crate::settings::Behavior;
use crate::surface::{SidebarRules, Surface};

/// The shape of settings.json this nus writes. A file from an older nus
/// has a lower number (0 before there was one) and is brought up in
/// `migrate`; one from a newer nus is read for what this build knows
/// (store.rs) and the rest is kept through the save.
pub const SCHEMA: u32 = 3;

/// Keys the last load had to leave out, for a word to the user once.
static SALVAGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[derive(Serialize, Deserialize, Default)]
pub struct Prefs {
    #[serde(default)]
    pub schema: u32,
    pub surface: Option<Surface>,
    pub sidebar: Option<SidebarRules>,
    pub motion: Option<Motion>,
    pub load_bar: Option<LoadBar>,
    pub behavior: Option<Behavior>,
    pub sidebar_pinned: Option<bool>,
    pub pinned_tabs: Option<Vec<crate::pins::Pin>>,
    pub sound: Option<crate::sound::SoundPrefs>,
    pub window_rect: Option<(i32, i32, u32, u32)>,
    pub theme: Option<crate::theme_edit::ThemeEdit>,
    pub system_themes: Option<crate::appearance::SystemThemes>,
    pub cursor: Option<crate::settings::CursorPrefs>,
    pub header: Option<crate::settings::HeaderPrefs>,
    pub window_name: Option<String>,
    pub tab_colours: Option<String>,
    pub theme_mode: Option<String>,
    pub preset_name: Option<String>,
}

fn path() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile").join("settings.json")
}

/// Only a genuinely absent settings file gets the new-profile appearance.
/// Empty, damaged, inaccessible or partially saved files still use the
/// existing reader and its legacy defaults. Do not rewrite a profile on load.
fn read_preferences(path: &std::path::Path) -> crate::store::Read<Prefs> {
    if std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) {
        return crate::store::Read {
            value: Prefs::fresh(),
            dropped: Vec::new(),
        };
    }
    let mut read = crate::store::read_json::<Prefs>(path);
    // Only devices that were already syncing had the pre-category policy.
    if let Some(b) = &mut read.value.behavior {
        if b.sync_folder.is_empty() && b.sync_git.is_empty() && b.sync_personal {
            let explicit = std::fs::read(path).ok()
                .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
                .is_some_and(|v| v.pointer("/behavior/sync_personal").is_some());
            if !explicit { b.sync_personal = false; }
        }
    }
    read
}

impl Prefs {
    /// Seed the same complete look the gallery applies. Deserialization keeps
    /// its historical defaults for all existing or partially recovered files.
    fn fresh() -> Self {
        let theme = crate::themes::terminus();
        let visual = theme.visual.as_ref().expect("Terminus has an authored style");
        let mut behavior = Behavior {
            follow_os_theme: false,
            shell_tint: crate::shell_colors::ShellTint::None,
            ..Default::default()
        };
        visual.apply_behavior_visuals(&mut behavior);
        let mut cursor = crate::settings::CursorPrefs { color: theme.cursor, ..Default::default() };
        visual.apply_cursor(&mut cursor);
        Self {
            schema: SCHEMA,
            behavior: Some(behavior),
            cursor: Some(cursor),
            motion: Some(Motion { register: visual.motion, ..Default::default() }),
            header: Some(crate::settings::HeaderPrefs { masthead: visual.masthead, ..Default::default() }),
            theme: Some(theme.palette()),
            surface: Some(theme.surface),
            load_bar: Some(LoadBar { style: theme.bar, color: theme.bar_color, ..Default::default() }),
            tab_colours: Some(theme.tab_colours),
            preset_name: Some(theme.name),
            ..Default::default()
        }
    }

    /// The file, whole or salvaged (store.rs), brought up to this schema.
    pub fn load() -> Prefs {
        let read = read_preferences(&path());
        if !read.dropped.is_empty() {
            *SALVAGED.lock().unwrap() = read.dropped;
        }
        let mut p = read.value;
        migrate(&mut p);
        if crate::private::enabled() { crate::private::constrain(&mut p); }
        p
    }
}

/// Older files, brought up. Each step is idempotent; the number only
/// says which steps have run.
fn migrate(p: &mut Prefs) {
    if p.schema < 1 {
        // Two start pages the page no longer offers, from before it had
        // these four (also applied late in apply_prefs, for the window).
        if let Some(b) = p.behavior.as_mut() {
            match b.then {
                crate::settings::Then::Shell => {
                    b.then = crate::settings::Then::Prompt;
                    b.lead = crate::settings::Lead::Terminal;
                }
                crate::settings::Then::Restore => {
                    b.then = crate::settings::Then::Prompt;
                    b.remember = true;
                    if b.atlas == crate::settings::AtlasMode::Planet {
                        b.atlas = crate::settings::AtlasMode::AtLaunch;
                    }
                }
                _ => {}
            }
        }
    }
    // 2: white paper; a surface base of the old paper swatch means "none".
    if p.schema < 2 {
        if let Some(s) = p.surface.as_mut() {
            if s.base.is_some_and(|b| (b[0] - 0.957).abs() < 0.01 && (b[1] - 0.945).abs() < 0.01 && (b[2] - 0.918).abs() < 0.01) {
                s.base = None;
                s.tint = 0.0;
            }
        }
    }
    // Any schema: a home page that is not an address (`home`, saved by the
    // prompt's old unchecked `home …`) made launch and every New Tab open a
    // broken page. Home, the prompt, opens instead, until an address is set.
    if let Some(b) = p.behavior.as_mut() {
        if crate::links::home_address(&b.home_url).is_none() {
            tracing::warn!("settings: home page {:?} is not an address; New Tab opens Home", b.home_url);
            if b.then == crate::settings::Then::HomePage {
                b.then = crate::settings::Then::Prompt;
            }
            b.home_url = crate::settings::Behavior::default().home_url;
        }
    }
    p.schema = SCHEMA;
}

/// The settings Chromium takes on its command line, stored where the
/// browser process reads them before it starts (browser.rs): smooth
/// scrolling and the scrollbars. Called from main, before CEF.
pub fn apply_start_switches() {
    use std::sync::atomic::Ordering::Relaxed;
    let p = Prefs::load();
    let b = p.behavior.unwrap_or_default();
    crate::browser::SMOOTH_SCROLL.store(b.page_smooth_scroll, Relaxed);
    crate::browser::SCROLLBARS.store(b.scrollbars as u8, Relaxed);
}

impl App {
    pub(crate) fn import_settings(&mut self, source: &std::path::Path) -> std::io::Result<()> {
        let bytes = std::fs::read(source)?;
        let mut prefs: Prefs = serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
        if prefs.schema > SCHEMA {
            return Err(std::io::Error::other("These settings require a newer nus version; nothing was imported"));
        }
        migrate(&mut prefs);
        // Commit before changing live state. The ordinary save merges only
        // changed fields, so applying first would reset its comparison baseline.
        crate::store::write_json(&path(), &prefs)?;
        // Resolve a legacy Automatic choice against the imported profile
        // only after the settings themselves have been accepted.
        crate::mercury::observe_installation(source.parent());
        self.apply_prefs(prefs);
        self.refresh_icon();
        self.rebuild_theme();
        self.pointer_reset = true;
        self.hatch_settings_changed();
        self.save_prefs();
        self.layout();
        self.dirty = true;
        Ok(())
    }

    pub(crate) fn apply_prefs(&mut self, mut p: Prefs) {
        self.studio.gallery.clear_trial();
        let has_system_choices = p.system_themes.is_some();
        self.system_themes = p.system_themes.take().unwrap_or_default();
        if let Some(t) = &mut p.theme {
            let old_ink = p.theme_mode.as_deref().map(|m| m == "ink").unwrap_or(self.theme.mode == nus_render::Mode::Ink);
            t.source_ink.get_or_insert(old_ink);
        }
        crate::downloads::init();
        if !crate::private::enabled() { if let Some(pins)=p.pinned_tabs {self.apply_pins(pins);} }
        crate::browser::BLOCKING.store(p.behavior.as_ref().map(|b| b.block_content).unwrap_or(true), std::sync::atomic::Ordering::Relaxed);
        crate::browser::SMOOTH_SCROLL.store(p.behavior.as_ref().map(|b| b.page_smooth_scroll).unwrap_or(true), std::sync::atomic::Ordering::Relaxed);
        if let Some(b) = p.behavior.as_mut() { b.prompt.migrate_default_sources(); }
        if let Some(b) = p.behavior.as_ref() {
            self.apply_behavior_statics(b);
        }
        if let Some(s) = p.surface {
            self.surface = s;
        }
        if let Some(s) = p.sidebar {
            self.sidebar_rules = s;
            self.sync_live_folders();
        }
        if let Some(m) = p.motion {
            self.motion = m;
        }
        if let Some(l) = p.load_bar {
            self.load_bar = l;
        }
        if let Some(b) = p.behavior {
            if self.incoming_fonts_differ(&b) {
                self.discard_font_history();
            }
            self.behavior = b;
            // Two start pages the page no longer offers, from before it
            // had these four. A shell at launch is the prompt with a
            // terminal lead; a restored session is ON QUIT, KEEP — so
            // keep what each was for, and let the picker tell the truth.
            match self.behavior.then {
                crate::settings::Then::Shell => {
                    self.behavior.then = crate::settings::Then::Prompt;
                    self.behavior.lead = crate::settings::Lead::Terminal;
                }
                crate::settings::Then::Restore => {
                    self.behavior.then = crate::settings::Then::Prompt;
                    self.behavior.remember = true;
                    // The session waits in the atlas now, so show it.
                    if self.behavior.atlas == crate::settings::AtlasMode::Planet {
                        self.behavior.atlas = crate::settings::AtlasMode::AtLaunch;
                    }
                }
                _ => {}
            }
        }
        crate::downloads::set_rename(self.behavior.download_rename);
        // The default shell by name, in this window's list.
        self.resolve_default_shell();
        // NUS_SHELL=<profile name> picks the shell new tabs run (a test hook).
        if let Ok(name) = std::env::var("NUS_SHELL") {
            if let Some(i) = self.profiles.iter().position(|p| p.name.eq_ignore_ascii_case(&name)) {
                self.behavior.default_profile = i;
            }
        }
        if let Some(p) = p.sidebar_pinned {
            self.sidebar = p;
        }
        self.sound.apply_prefs(p.sound.unwrap_or_default());
        self.window_rect = p.window_rect;
        if let Some(t) = p.theme {
            self.theme_edit = t;
        }
        if let Some(c) = p.cursor {
            self.cursor = c;
        }
        if let Some(h) = p.header {
            self.header = h;
        }
        if let Some(t) = p.tab_colours {
            self.tab_colours = t;
        }
        if self.ordinal == 0 {
            self.window_named = p.window_name;
        }
        if let Some(name) = p.preset_name { self.preset_name = name; }
        if !self.behavior.follow_os_theme && std::env::var_os("NUS_MODE").is_none() {
            if let Some(mode) = p.theme_mode {
                self.set_mode(if mode == "paper" { nus_render::Mode::Paper } else { nus_render::Mode::Ink });
            }
        }
        self.rebuild_theme();
        if has_system_choices && self.behavior.follow_os_theme && std::env::var_os("NUS_MODE").is_none() {
            self.remember_appearance();
            if let Some(os) = self.window.theme() {
                let chosen = self.system_themes.choice(os == winit::window::Theme::Dark);
                self.install_theme(&chosen);
            }
        }
        self.apply_fonts();
        self.apply_web_fonts();
        *self.prefs_baseline.borrow_mut() = self.prefs_snapshot();
        self.prefs_revision.set(REVISION.load(Ordering::Relaxed));
        // A file this nus could not read whole: say what was set aside,
        // once, and where the original is.
        let dropped = std::mem::take(&mut *SALVAGED.lock().unwrap());
        if !dropped.is_empty() {
            let shown: Vec<&str> = dropped.iter().map(|s| s.as_str()).take(4).collect();
            self.notice_problem("Some Settings Not Read", format!("{} kept as {} · the original is settings.unread", if dropped.len() > 4 { format!("{} and {} more", shown.join(", "), dropped.len() - 4) } else { shown.join(", ") }, "the default"));
        }
    }

    /// The behaviour the browser glue reads without an `App` in hand:
    /// downloads, the privacy signal, the default zoom. Once at load and
    /// again whenever one of them changes.
    pub(crate) fn apply_behavior_statics(&self, b: &Behavior) {
        crate::app_icon::select(b.app_icon);
        use std::sync::atomic::Ordering::Relaxed;
        crate::browser::set_downloads_dir(&b.download_dir);
        crate::browser::DOWNLOAD_ASK.store(b.download_ask, Relaxed);
        crate::browser::PRIVACY_SIGNAL.store(b.privacy_signal, Relaxed);
        crate::sites::DEFAULT_ZOOM.store(b.page_zoom.clamp(25, 500) as u32, Relaxed);
    }

    fn prefs_snapshot(&self) -> serde_json::Value {
        let p = Prefs {
            schema: SCHEMA,
            surface: Some(self.surface.clone()),
            sidebar: Some(self.sidebar_rules.clone()),
            motion: Some(self.motion.clone()),
            load_bar: Some(self.load_bar.clone()),
            behavior: Some(self.behavior.clone()),
            sidebar_pinned: Some(self.sidebar),
            pinned_tabs: Some(self.pins.items.clone()),
            sound: Some(self.sound.prefs.clone()),
            window_rect: self.window_rect,
            theme: Some(self.theme_edit.clone()),
            system_themes: Some(self.system_themes.clone()),
            cursor: Some(self.cursor.clone()),
            header: Some(self.header.clone()),
            tab_colours: Some(self.tab_colours.clone()),
            theme_mode: Some(if self.theme_edit.source_mode(self.theme.mode) == nus_render::Mode::Ink { "ink" } else { "paper" }.into()),
            preset_name: Some(self.preset_name.clone()),
            window_name: if self.ordinal == 0 { self.window_named.clone() } else { None },
        };
        serde_json::to_value(p).unwrap_or_default()
    }

    pub(crate) fn save_prefs(&self) {
        if crate::private::enabled() { return; }
        let current = self.prefs_snapshot();
        let mut latest = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| current.clone());
        merge_changes(&self.prefs_baseline.borrow(), &current, &mut latest);
        latest["schema"] = serde_json::json!(latest["schema"].as_u64().unwrap_or(0).max(SCHEMA as u64));
        if latest.get("system_themes").is_none_or(serde_json::Value::is_null) { latest["system_themes"] = current["system_themes"].clone(); }
        if latest["theme"].is_object() && latest["theme"].get("source_ink").is_none() { latest["theme"]["source_ink"] = current["theme"]["source_ink"].clone(); }
        // Secondary windows do not own the main window's name or geometry.
        if self.ordinal != 0 {
            if let Ok(p) = std::fs::read(path()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).map_err(std::io::Error::other)) {
                for key in ["window_name", "window_rect"] { latest[key] = p[key].clone(); }
            }
        }
        let destination = path();
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(destination.parent().unwrap())?;
            let temporary = destination.with_extension("json.tmp");
            std::fs::write(&temporary, serde_json::to_vec_pretty(&latest)?)?;
            std::fs::rename(temporary, destination)
        })();
        if let Err(error) = result { tracing::error!("Could not save settings: {error}"); return; }
        *self.prefs_baseline.borrow_mut() = current;
        self.prefs_revision.set(REVISION.fetch_add(1, Ordering::Relaxed) + 1);
    }

    /// All windows see a setting change before their next input frame.
    pub(crate) fn refresh_shared_prefs(&mut self) {
        if self.prefs_revision.get() == REVISION.load(Ordering::Relaxed) { return; }
        let rect = self.window_rect;
        let name = self.window_named.clone();
        let replay = self.behavior.replay;
        let mut prefs = Prefs::load();
        prefs.window_rect = rect;
        prefs.window_name = name;
        self.apply_prefs(prefs);
        if replay != self.behavior.replay {
            self.recorder = self.behavior.replay.days().and_then(crate::replay::Recorder::new);
        }
        self.rebuild_theme();
        self.pointer_reset = true;
        self.hatch_settings_changed();
        self.layout();
        self.dirty = true;
    }
}

/// A stale window may save its geometry after another window changes a
/// setting. Only apply the fields this window actually changed.
fn merge_changes(before: &serde_json::Value, after: &serde_json::Value, latest: &mut serde_json::Value) {
    if before == after { return; }
    if let (Some(before), Some(after), Some(latest)) = (before.as_object(), after.as_object(), latest.as_object_mut()) {
        for (key, value) in after {
            merge_changes(before.get(key).unwrap_or(&serde_json::Value::Null), value, latest.entry(key).or_insert_with(|| value.clone()));
        }
    } else { *latest = after.clone(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn consent_migration_only_retains_existing_connections_or_explicit_choices() {
        let dir=tempfile::tempdir().unwrap();
        let file=dir.path().join("settings.json");
        for (prefs,expected) in [(json!({}),false),(json!({"sync_git":"https://example.org/repo"}),true),
            (json!({"sync_personal":true}),true),(json!({"sync_folder":"/temp","sync_personal":false}),false)] {
            std::fs::write(&file, json!({"behavior":prefs}).to_string()).unwrap();
            assert_eq!(read_preferences(&file).value.behavior.unwrap().sync_personal,expected);
        }
    }

    #[test]
    fn absent_settings_start_in_terminus_without_writing_a_profile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile/settings.json");
        let read = read_preferences(&path);
        assert!(read.dropped.is_empty());
        assert!(!path.exists());
        assert!(!path.parent().unwrap().exists());
        let p = read.value;
        assert_eq!(p.preset_name.as_deref(), Some("terminus"));
        assert_eq!(p.tab_colours.as_deref(), Some("family"));
        assert_eq!(p.load_bar.as_ref().unwrap().style, crate::anim::BarStyle::Comet);
        assert_eq!(p.motion.unwrap().register, 0.0);
        assert!(p.theme_mode.is_none());
        let b = p.behavior.unwrap();
        assert!(!b.follow_os_theme);
        assert_eq!(b.ui_font, crate::fonts::Family::ArealSemiMono);
        assert_eq!(b.shell_tint, crate::shell_colors::ShellTint::None);
        assert!(b.highlight && b.blocks);
        assert_eq!(b.term_font, crate::fonts::Family::ArealMono);
        assert_eq!(b.term_weight, crate::fonts::Weight::Regular);
        assert_eq!(b.typography.terminal_size, 13.0);
        assert_eq!(b.typography.editor_family, crate::fonts::Family::ArealMono);
        assert_eq!(b.typography.notes_weight, crate::fonts::Weight::Medium);
        let cursor = p.cursor.unwrap();
        assert_eq!(cursor.shape, crate::settings::CursorShapePref::Beam);
        assert_eq!(cursor.motion, crate::settings::CursorMotion::Jump);
        assert_eq!(cursor.blink, crate::settings::Blink::Never);
        let surface = p.surface.unwrap();
        assert_eq!(surface.signal, nus_render::theme::hex(0xffffff));
        assert_eq!(surface.shell, crate::surface::Shell::Aurora);
        assert_eq!(surface.opacity_on, crate::surface::OpacityOn::Chrome);
        assert_eq!(surface.opacity, 0.5610547);
        assert_eq!(surface.stops.len(), 4);
        let palette = p.theme.unwrap();
        assert_eq!(palette.family, crate::theme_edit::Family::Solarized);
        assert_eq!(palette.saturation, 1.3);
        for mode in [nus_render::Mode::Paper, nus_render::Mode::Ink] {
            let rendered = palette.build(mode, surface.signal);
            assert_eq!(rendered.mode, nus_render::Mode::Ink);
            assert_eq!(rendered.paper, nus_render::theme::hex(0));
            assert_eq!(rendered.ink, nus_render::theme::hex(0xf2f4f8));
            assert_eq!(rendered.caret, nus_render::theme::hex(0x83d7ff));
        }
    }

    #[test]
    fn saved_blueprint_and_custom_profiles_do_not_switch_to_terminus() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for name in ["blueprint", "mine-1"] {
            let saved = json!({"preset_name":name, "behavior":{"follow_os_theme":true}});
            std::fs::write(&path, saved.to_string()).unwrap();
            let loaded = read_preferences(&path).value;
            assert_eq!(loaded.preset_name.as_deref(), Some(name));
            assert!(loaded.behavior.unwrap().follow_os_theme);
            assert!(loaded.surface.is_none());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), saved.to_string());
        }
    }

    #[test]
    fn existing_partial_empty_and_damaged_settings_keep_their_previous_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for source in ["{}", "", "  \n", "broken json", r#"{"behavior":{"term_font":"Victor"},"preset_name":"my own"}"#] {
            std::fs::write(&path, source).unwrap();
            let read = read_preferences(&path);
            assert!(read.value.theme.is_none());
            assert!(read.value.surface.is_none());
            assert!(read.value.cursor.is_none());
            if source.contains("Victor") {
                assert_eq!(read.value.preset_name.as_deref(), Some("my own"));
                assert_eq!(read.value.behavior.unwrap().term_font, crate::fonts::Family::Victor);
            } else {
                assert!(read.value.preset_name.is_none());
            }
            assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        }
    }

    #[test]
    fn unreadable_settings_location_is_not_a_new_profile() {
        let dir = tempfile::tempdir().unwrap();
        let read = read_preferences(dir.path());
        assert!(read.value.preset_name.is_none());
        assert!(read.value.theme.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_settings_symlink_does_not_reset_the_appearance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::os::unix::fs::symlink(dir.path().join("unavailable.json"), &path).unwrap();
        assert!(read_preferences(&path).value.preset_name.is_none());
    }

    #[test]
    fn a_stale_window_does_not_undo_settings() {
        let before = json!({"behavior":{"phone":false,"links":"Stack"},"window_rect":[0,0,800,600]});
        let after = json!({"behavior":{"phone":false,"links":"Stack"},"window_rect":[0,0,900,700]});
        let mut latest = json!({"behavior":{"phone":true,"links":"Split"},"window_rect":[0,0,800,600]});
        merge_changes(&before,&after,&mut latest);
        assert_eq!(latest["behavior"],json!({"phone":true,"links":"Split"}));
        assert_eq!(latest["window_rect"],json!([0,0,900,700]));
    }
}
