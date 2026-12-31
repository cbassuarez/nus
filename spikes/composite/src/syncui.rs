//! Sync in the app: the key lives in profile/sync/key, the carriers come
//! from the settings, and an exchange runs on a worker every few minutes,
//! on demand (the palette, `nus sync now`), and once at quit. After a
//! pull the prefs, rules and folders reload so what arrived shows.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

use crate::app::App;

// Windows share a profile, but each has its own App. Reserve the write
// before dispatch so a simultaneous import cannot race a queued pull.
// The reservation travels to the worker and is released even on unwind.
static WRITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) struct ProfileWrite(());
impl Drop for ProfileWrite {
    fn drop(&mut self) {
        WRITING.store(false, std::sync::atomic::Ordering::Release);
    }
}

pub(crate) fn try_profile_write() -> Result<ProfileWrite, &'static str> {
    use std::sync::atomic::Ordering;
    WRITING.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map(|_| ProfileWrite(()))
        .map_err(|_| "A profile update is in progress. Try again when it finishes.")
}

fn due(start: Instant, last: Option<Instant>, every: u64, now: Instant) -> bool {
    every > 0 && match last {
        None => now.saturating_duration_since(start).as_secs() >= 30,
        Some(t) => now.saturating_duration_since(t).as_secs() >= every,
    }
}


pub struct SyncState {
    pub rx: Option<Receiver<nus_sync::Report>>,
    pub last: Option<(Instant, nus_sync::Report)>,
    pub running_since: Option<Instant>,
    pub last_auto: Option<Instant>,
    /// A `nus sync` job on a worker (synccli.rs).
    pub job: Option<crate::synccli::Job>,
    /// A forge sign-in started from `nus sync forge`.
    pub forge: Option<crate::forge::Flow>,
    /// Stops a pairing job (`nus sync pair` interrupted).
    pub pair_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Default for SyncState {
    fn default() -> Self {
        SyncState { rx: None, last: None, running_since: None, last_auto: None, job: None, forge: None, pair_cancel: None }
    }
}

fn profile_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile")
}

fn key_path() -> PathBuf {
    profile_dir().join("sync").join("key")
}

/// The key on this device, if one has been made or joined.
pub fn key() -> Option<[u8; nus_sync::KEY_LEN]> {
    let word = crate::protected_state::read_text(&key_path()).ok()?;
    nus_sync::decode_key(word.trim())
}

/// Make a key (or keep the one there) and return the word to copy.
pub fn make_key() -> Result<String, String> {
    let _guard = try_profile_write()?;
    if let Some(k) = key() {
        return Ok(nus_sync::encode_key(&k));
    }
    if key_path().try_exists().map_err(|e| e.to_string())? {
        return Err("Could not read the existing sync key. It was left in place.".into());
    }
    let word = nus_sync::encode_key(&nus_sync::new_key());
    save_key(&word)?;
    Ok(word)
}

pub fn write_key(word: &str) -> Result<(), String> {
    let _guard = try_profile_write()?;
    save_key(word)
}

pub(crate) fn finish_pairing(word: &str, expected: Option<[u8; nus_sync::KEY_LEN]>) -> Result<(), String> {
    let _guard = try_profile_write()?;
    if key() != expected {
        return Err("The sync key changed during pairing. Start pairing again.".into());
    }
    save_key(word)
}

// Rotation already owns the profile writer reservation. Retiring old
// copies requires both a readable replacement and a durable directory entry.
pub(crate) fn save_key(word: &str) -> Result<(), String> {
    let value = nus_sync::decode_key(word.trim()).ok_or("Invalid sync key")?;
    let p = key_path();
    crate::protected_state::write(&p, word.trim().as_bytes())
        .map_err(|e| format!("Could not save the sync key: {e}"))?;
    #[cfg(unix)]
    std::fs::File::open(p.parent().unwrap()).and_then(|dir| dir.sync_all())
        .map_err(|e| format!("Could not confirm the sync key on disk: {e}"))?;
    if key() != Some(value) {
        return Err("Could not verify the saved sync key.".into());
    }
    Ok(())
}

pub fn notes_enabled() -> bool {
    key().is_some_and(|k| crate::notes_history::enabled(&profile_dir(), &k))
}

pub fn set_notes_enabled(enabled: bool) -> Result<(), String> {
    let _guard = try_profile_write()?;
    let k = key().ok_or("Create or join a sync key first.")?;
    crate::notes_history::set_enabled(&profile_dir(), &k, enabled)
}

pub fn forget_key() -> Result<(), String> {
    let _guard = try_profile_write()?;
    if let Some(k) = key() {
        crate::notes_history::set_enabled(&profile_dir(), &k, false)?;
    }
    match std::fs::remove_file(key_path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not forget the sync key: {e}")),
    }
}

impl App {
    /// The carriers the settings name, if any.
    fn sync_carriers(&self) -> (Option<PathBuf>, Option<String>) {
        let b = &self.behavior;
        let folder = (!b.sync_folder.trim().is_empty()).then(|| PathBuf::from(b.sync_folder.trim()));
        let git = (!b.sync_git.trim().is_empty()).then(|| b.sync_git.trim().to_string());
        (folder, git)
    }

    pub(crate) fn sync_ready(&self) -> bool {
        self.has_carrier() && key().is_some()
    }

    fn has_carrier(&self) -> bool {
        !self.behavior.sync_folder.trim().is_empty() || !self.behavior.sync_git.trim().is_empty()
    }

    /// Run one exchange on a worker; the report comes back through tick.
    pub(crate) fn sync_now(&mut self) {
        if self.sync.rx.is_some() { return; }
        let guard = match try_profile_write() {
            Ok(guard) => guard,
            Err(message) => {
                self.notice_problem("Sync busy", message);
                return;
            }
        };
        let Some(k) = key() else {
            self.notice(nus_render::text::icons::LOCK_KEY, "No Sync Key Yet", "nus sync key");
            return;
        };
        let (folder, git) = self.sync_carriers();
        if folder.is_none() && git.is_none() {
            self.notice(nus_render::text::icons::NETWORK, "No Sync Carrier", "a folder or a git remote in settings");
            return;
        }
        self.library.flush(true);
        let profile = profile_dir();
        let session = self.behavior.sync_session;
        let busy = crate::notes_session::history_busy();
        let (tx, rx) = channel();
        self.sync.rx = Some(rx);
        self.sync.running_since = Some(crate::clock::now());
        if let Err(e) = std::thread::Builder::new()
            .name("sync".into())
            .spawn(move || {
                let device = crate::me::device();
                let mut carriers: Vec<(PathBuf, Box<dyn nus_sync::Carrier>)> = Vec::new();
                if let Some(f) = folder {
                    carriers.push((f.clone(), Box::new(nus_sync::Folder { root: f })));
                }
                if let Some(g) = git {
                    // A forge's repo speaks with its token, as a header.
                    let auth = crate::forge::load().filter(|f| f.clone_url == g).and_then(|_| crate::forge::auth_header());
                    let root = profile.join("sync/git");
                    carriers.push((root.clone(), Box::new(nus_sync::Git::with_auth(&g, &root, auth))));
                }
                let roots: Vec<_> = carriers.iter().map(|(root, c)| (root.clone(), c.as_ref())).collect();
                let rep = crate::notes_history::sync(&profile, &device, &k, session, &roots, &busy);
                drop(guard);
                let _ = tx.send(rep);
            })
        {
            self.sync.rx = None;
            self.sync.running_since = None;
            self.notice_problem("Could Not Start Sync", e.to_string());
        }
        self.dirty = true;
    }

    /// Once a loop: the timer, and a finished exchange.
    pub(crate) fn sync_tick(&mut self) {
        // Check the clock before doing any filesystem or vault work.
        // The primary window owns the automatic timer for this profile.
        let every = u64::from(self.behavior.sync_every_min) * 60;
        if self.sync.rx.is_none() && every > 0 && self.has_carrier()
            && due(self.started, self.sync.last_auto, every, crate::clock::now())
            && self.windows.first().is_none_or(|w| w.ordinal == self.ordinal)
            && !WRITING.load(std::sync::atomic::Ordering::Relaxed)
        {
            self.sync.last_auto = Some(crate::clock::now());
            if key().is_some() { self.sync_now(); }
        }
        // Jobs a terminal started finish here when nobody collects them;
        // collected answers go through `sync job` instead.
        if self.sync.job.as_ref().is_some_and(|j| j.started.elapsed().as_secs() > 600) {
            self.reap_sync_job();
        }
        let Some(rx) = self.sync.rx.as_ref() else { return };
        let rep = match rx.try_recv() {
            Ok(rep) => rep,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => nus_sync::Report {
                errors: vec!["Sync stopped before it finished. Try again.".into()],
                ..Default::default()
            },
        };
        self.sync.rx = None;
        self.sync.running_since = None;
        let pulled = !rep.pulled.is_empty();
        let problem = rep.errors.first().cloned();
        let summary = format!("{} in · {} out{}", rep.pulled.len(), rep.pushed.len(), if rep.kept.is_empty() { String::new() } else { format!(" · {} kept as .lost", rep.kept.len()) });
        if pulled {
            let received = |rel: &str| rep.pulled.iter().any(|(path, _)| path == rel);
            if received("settings.json") {
                self.apply_prefs(crate::prefs::Prefs::load());
                self.rebuild_theme();
            }
            if received("me.json") {
                if let Some(me) = crate::me::Me::load() {
                    self.me = Some(me);
                    self.user_name = self.me_name();
                }
            }
            if received("avatar.png") && self.me_card.staged_avatar.is_none() { self.load_avatar(); }
            if received(nus_sync::SESSION) {
                // Make the received snapshot available for restore without
                // replacing any active windows or their running shells.
                self.last_session = crate::start::Session::load();
            }
            let notes: Vec<_> = rep.pulled.iter().filter(|(path, _)| path.starts_with("notes/"))
                .map(|(path, _)| profile_dir().join(path)).collect();
            if !notes.is_empty() {
                if let Err(e) = crate::notes_session::refresh_synced(notes) {
                    self.notice_problem("Could Not Refresh Notes", e.to_string());
                }
            }
            if received("rules.luau") { self.rules.reload(); }
            if received("folders.json") {
                self.load_folders();
            } else if received("rules.luau") {
                self.refresh_rules_folders();
            }
            if rep.pulled.iter().any(|(path, _)| path.starts_with("library/")) {
                self.library.reload_after_pull();
            }
            self.layout();
        }
        let previous = self.notes_side.conflicts;
        self.refresh_note_conflicts();
        let conflicts = self.notes_side.conflicts;
        if pulled || !rep.errors.is_empty() || conflicts > previous {
            match problem {
                None if conflicts > 0 => self.notice(nus_render::text::icons::PENCIL,
                    "Review Note History", format!("{conflicts} with competing versions · Open Notes → History")),
                Some(e) => self.notice_problem("Could Not Sync", e.to_string()),
                None => self.notice(nus_render::text::icons::NETWORK, "Synced", summary),
            }
        }
        self.sync.last = Some((crate::clock::now(), rep));
        self.dirty = true;
    }

    /// At quit: one last exchange, waited on briefly.
    pub(crate) fn sync_at_quit(&mut self) {
        if !self.behavior.sync_at_quit || !self.sync_ready() {
            return;
        }
        self.sync_now();
        if let Some(rx) = self.sync.rx.take() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(8));
        }
    }

    /// A line for the settings page.
    pub(crate) fn sync_status(&self) -> String {
        let key = key().is_some();
        let (f, g) = self.sync_carriers();
        let mut s = String::new();
        s.push_str(if key { "key on this device" } else { "no key" });
        s.push_str(" · ");
        // A forge's repo by its name, not its url.
        let g = g.map(|g| match crate::forge::load() {
            Some(f) if f.clone_url == g => f.word(),
            _ => format!("git {g}"),
        });
        s.push_str(&match (f, g) {
            (Some(f), Some(g)) => format!("folder {} + {}", f.display(), g),
            (Some(f), None) => format!("folder {}", f.display()),
            (None, Some(g)) => g,
            (None, None) => "no carrier".into(),
        });
        if notes_enabled() { s.push_str(" · personal note history on"); }
        if self.sync.rx.is_some() {
            s.push_str(" · syncing…");
        } else if let Some((at, rep)) = &self.sync.last {
            let ago = crate::clock::since(at).as_secs();
            let when = if ago < 60 { format!("{ago}s ago") } else if ago < 3600 { format!("{}m ago", ago / 60) } else { format!("{}h ago", ago / 3600) };
            if rep.errors.is_empty() {
                s.push_str(&format!(" · last {when}: {} in, {} out", rep.pulled.len(), rep.pushed.len()));
            } else {
                s.push_str(&format!(" · last {when}: {}", rep.errors[0]));
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_sync_observes_initial_delay_and_interval() {
        use std::time::Duration;
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert!(!due(start, None, 600, at(29)));
        assert!(due(start, None, 600, at(30)));
        assert!(!due(start, Some(at(30)), 600, at(629)));
        assert!(due(start, Some(at(30)), 600, at(630)));
        assert!(!due(start, None, 0, at(9000)));
    }

    #[test]
    fn pending_profile_write_excludes_other_windows_until_completion() {
        let guard = try_profile_write().unwrap();
        assert!(try_profile_write().is_err());
        std::thread::spawn(move || drop(guard)).join().unwrap();
        assert!(try_profile_write().is_ok());
    }
}
