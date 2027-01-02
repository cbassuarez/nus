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


/// A running exchange may already have taken its snapshot. Drain it before
/// saving the final session, sharing one timeout across every window and the
/// final exchange. Even on timeout the caller still saves local changes.
pub(crate) fn drain_for_quit(windows: &mut [App]) -> Instant {
    use std::time::Duration;
    let deadline = Instant::now() + Duration::from_secs(8);
    for app in windows {
        if !finish_exchange(app.sync.rx.take(), deadline) { return deadline; }
    }
    // A closed window can leave a worker without a receiver. Its reservation
    // is released only once it has written the receipt.
    while WRITING.load(std::sync::atomic::Ordering::Acquire) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            tracing::warn!("Timed out waiting for profile writes at quit");
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(10)));
    }
    deadline
}

fn finish_exchange(rx: Option<Receiver<nus_sync::Report>>, deadline: Instant) -> bool {
    let Some(rx) = rx else { return true };
    match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(report) => {
            if !report.errors.is_empty() { tracing::warn!("Sync reported errors at quit"); }
            true
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            tracing::warn!("Sync worker stopped before reporting at quit");
            true
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            tracing::warn!("Timed out waiting for sync at quit");
            false
        }
    }
}

pub struct SyncState {
    pub rx: Option<Receiver<nus_sync::Report>>,
    pub last: Option<(Instant, nus_sync::Report)>,
    pub running_since: Option<Instant>,
    pub snapshot: Option<Receiver<Result<(),String>>>,
    pub last_snapshot: Option<Instant>,
    pub schedule: super::sync_watch::Schedule,
    pub panel: crate::me::sync_panel::Panel,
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
        SyncState { snapshot:None,last_snapshot:None,schedule: Default::default(), panel: Default::default(), rx: None, last: None, running_since: None, last_auto: None, job: None, forge: None, pair_cancel: None }
    }
}

pub(crate) fn profile_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile")
}

#[path="sync_receipt.rs"]
mod receipt;
pub(crate) use receipt::{SetupRollback,begin_transfer,pending_transfer};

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
    if key_path().try_exists().map_err(|e| e.to_string())? {
        let existing = key().ok_or("Unlock the existing sync key before joining.")?;
        if nus_sync::decode_key(word.trim()) != Some(existing) {
            return Err("This device already belongs to another profile. Disconnect and forget that key before joining.".into());
        }
        return Ok(());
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
    nus_sync::cancel_preference(&profile_dir()).map_err(|e|e.to_string())?;
    if let Some(k) = key() {
        crate::notes_history::set_enabled(&profile_dir(), &k, false)?;
    }
    match std::fs::remove_file(key_path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not forget the sync key: {e}")),
    }
}

pub(crate) fn stored_destinations_match(folder: &str, git: &str) -> bool {
    let Ok(bytes) = std::fs::read(profile_dir().join("settings.json")) else {return false};
    let Ok(b) = serde_json::from_slice::<serde_json::Value>(&bytes) else {return false};
    let b = &b["behavior"];
    b.is_object() && b["sync_folder"].as_str().unwrap_or_default().trim() == folder
        && b["sync_git"].as_str().unwrap_or_default().trim() == git
}

pub(crate) fn validate_folder(path: &std::path::Path) -> Result<(),String> {
    if !path.is_absolute() || !path.is_dir() {
        return Err("Choose an existing folder using its full path.".into());
    }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let profile = profile_dir().canonicalize().map_err(|e| e.to_string())?;
    if path.starts_with(&profile) || profile.starts_with(&path) {
        return Err("Choose a dedicated folder outside your NUS profile.".into());
    }
    Ok(())
}

impl App {
    pub(crate) fn sign_out_sync(&mut self) -> Result<(),String> {
        let guard=try_profile_write()?;
        self.refresh_shared_prefs();
        if let Some(f)=crate::forge::load() {
            if self.behavior.sync_git==f.clone_url {
                self.save_destinations(&guard,None,Some(String::new()))?;
            }
            if self.behavior.forge_git { crate::forge::set_git_uses(&f.host,false)?; }
        }
        crate::forge::forget()?;
        self.behavior.forge_git=false;
        self.save_prefs();
        Ok(())
    }

    /// One transaction for all windows, the profile card, the settings page and CLI.
    /// A transport switch never races a running worker or implicitly publishes.
    pub(crate) fn sync_destinations(&mut self, folder: Option<String>, git: Option<String>) -> Result<(), String> {
        if crate::private::enabled() { return Err("Sync is unavailable in private windows.".into()); }
        let guard = try_profile_write()?;
        self.save_destinations(&guard, folder, git)
    }

    pub(crate) fn save_destinations(&mut self, _guard:&ProfileWrite, folder:Option<String>,git:Option<String>) -> Result<(),String>{
        if crate::private::enabled() { return Err("Sync is unavailable in private windows.".into()); }
        self.refresh_shared_prefs();
        let old = (self.behavior.sync_folder.clone(), self.behavior.sync_git.clone());
        let next = (folder.as_deref().unwrap_or(&old.0).trim().to_string(),
                    git.as_deref().unwrap_or(&old.1).trim().to_string());
        if !next.0.is_empty() && folder.is_some() {
            validate_folder(std::path::Path::new(&next.0))?;
        }
        if git.is_some() && !next.1.is_empty() {
            nus_sync::validate_git_remote(&next.1).map_err(|e| e.to_string())?;
        }
        let retained = (!old.0.is_empty() && old.0==next.0) || (!old.1.is_empty() && old.1==next.1);
        self.behavior.sync_folder = next.0.clone();
        self.behavior.sync_git = next.1.clone();
        self.save_prefs();
        if !stored_destinations_match(&next.0, &next.1) {
            (self.behavior.sync_folder, self.behavior.sync_git) = old;
            return Err("Could not verify saved sync settings. Check that the profile is writable.".into());
        }
        if !retained {
            nus_sync::cancel_preference(&profile_dir()).map_err(|e|e.to_string())?;
            receipt::clear()?;
        }
        self.sync.last = None;
        self.sync.last_auto = None;
        self.sync.schedule = Default::default();
        Ok(())
    }

    pub(crate) fn keep_here(&mut self) -> Result<(), String> {
        self.sync_destinations(Some(String::new()), Some(String::new()))?;
        if let Some(flow) = self.sync.forge.take() { flow.cancel(); }
        if let Some(cancel) = self.sync.pair_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }

    /// The carriers the settings name, if any.
    pub(crate) fn sync_carriers(&self) -> (Option<PathBuf>, Option<String>) {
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
        if let Err(e) = self.try_sync_now() {
            self.notice_problem("Could not start sync", e);
        }
    }

    pub(crate) fn try_sync_now(&mut self) -> Result<(), String> {
        if self.sync.rx.is_some() { return Err("Sync is already running.".into()); }
        if crate::private::enabled() { return Err("Sync is unavailable in private windows.".into()); }
        let guard = try_profile_write()?;
        self.refresh_shared_prefs();
        let spec = self.spec();
        if !self.has_carrier() { return Err("This device is local. Connect a destination in Profile → Sync.".into()); }
        if !stored_destinations_match(spec.folder.as_ref().and_then(|f| f.to_str()).unwrap_or_default(),
            spec.git.as_deref().unwrap_or_default()) {
            return Err("Your sync destinations changed. Review them before syncing.".into());
        }
        let k = key().ok_or("Unlock the saved key or pair with your other device in Profile → Sync.")?;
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
                let (carriers,errors) = spec.available(&profile);
                let roots: Vec<_> = carriers.iter().map(|(root, c)| (root.clone(), c.as_ref())).collect();
                let mut rep = match nus_sync::enrollment::device_id(&profile) {
                    Ok(device) if !roots.is_empty() => crate::notes_history::sync(&profile, &device, &k, session, &roots, &busy),
                    Ok(_) => nus_sync::Report::default(),
                    Err(e) => {
                        tracing::warn!("Could not load the local sync device ID: {e}");
                        nus_sync::Report {
                            errors: vec!["Couldn’t open this device’s sync ID. Check that the local profile folder is writable, then retry.".into()],
                            ..Default::default()
                        }
                    },
                };
                rep.errors.extend(errors);
                // The window may already be closing. Finish the receipt under
                // the same reservation so a later setup cannot lose its marker.
                if let Err(e) = receipt::record(&profile, &rep) {
                    rep.errors.push(e);
                }
                drop(guard);
                let _ = tx.send(rep);
            })
        {
            self.sync.rx = None;
            self.sync.running_since = None;
            return Err(e.to_string());
        }
        self.sync.last_auto = Some(crate::clock::now());
        self.sync.schedule.started();
        self.dirty = true;
        Ok(())
    }

    /// Once a loop: the timer, and a finished exchange.
    pub(crate) fn sync_tick(&mut self) {
        self.sync_panel_tick();
        if !crate::private::enabled() && self.windows.first().is_none_or(|w| w.ordinal == self.ordinal) {
            let every = u64::from(self.behavior.sync_every_min) * 60;
            let now = crate::clock::now();
            if every > 0 && self.has_carrier() {
                self.sync.schedule.tick(now, &self.behavior.sync_folder);
                if self.sync.rx.is_none() && self.sync.job.is_none()
                    && (!self.me_card.open || (self.me_card.step==Some(crate::me::Step::Key)
                        && self.me_card.sync_page==crate::me::sync_panel::Page::Transfer))
                    && !WRITING.load(std::sync::atomic::Ordering::Relaxed)
                    && self.sync.schedule.ready(now, due(self.started, self.sync.last_auto, every, now))
                {
                    if let Err(e) = self.try_sync_now() {
                        self.sync.last_auto = Some(now);
                        self.sync.schedule.failed(now);
                        self.sync.last = Some((now,nus_sync::Report{errors:vec![e],..Default::default()}));
                    }
                }
            }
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
        if rep.errors.is_empty() {
            self.dismiss_sync_error();
        }
        let pulled = !rep.pulled.is_empty();
        let problem = rep.errors.first().cloned();
        let summary = format!("{} in · {} out{}", rep.pulled.len(), rep.pushed.len(), if rep.kept.is_empty() { String::new() } else { format!(" · {} saved in Sync → Saved versions", rep.kept.len()) });
        if pulled {
            let received = |rel: &str| rep.pulled.iter().any(|(path, _)| path == rel);
            if received("mercury.json") {
                crate::mercury::observe_installation(None);
            }
            if received("settings.json") {
                self.apply_prefs(crate::prefs::Prefs::load());
                self.rebuild_theme();
            }
            if received("mercury.json") || received("settings.json") {
                self.refresh_icon();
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
        let setting_up=self.me_card.open && self.me_card.step==Some(crate::me::Step::Key) &&
            self.me_card.sync_page==crate::me::sync_panel::Page::Transfer;
        if setting_up {
            self.transfer_result(&rep);
        } else if pulled || !rep.errors.is_empty() || conflicts > previous {
            match problem {
                None if conflicts > 0 => self.notice(nus_render::text::icons::PENCIL,
                    "Review Note History", format!("{conflicts} with competing versions · Open Notes → History")),
                Some(e) => self.notice_problem("Could Not Sync", e.to_string()),
                None => self.notice(nus_render::text::icons::NETWORK, "Synced", summary),
            }
        }
        if rep.errors.is_empty() { self.sync.schedule.succeeded(); }
        else { self.sync.schedule.failed(crate::clock::now()); }
        self.sync.last = Some((crate::clock::now(), rep));
        self.dirty = true;
    }

    /// Publish the final saves with the time left after draining older workers.
    pub(crate) fn sync_at_quit(&mut self, deadline: Instant) {
        if Instant::now() >= deadline || crate::private::enabled() { return; }
        self.refresh_shared_prefs();
        if !self.behavior.sync_at_quit || self.behavior.sync_every_min == 0 || !self.sync_ready() {
            return;
        }
        if Instant::now() >= deadline { return; }
        if let Err(e) = self.try_sync_now() {
            tracing::warn!("Could not start final sync: {e}");
            return;
        }
        finish_exchange(self.sync.rx.take(), deadline);
    }

    /// A line for the settings page.
    pub(crate) fn sync_status(&self) -> String {
        self.sync_status_with(crate::forge::load().as_ref())
    }

    pub(crate) fn sync_status_with(&self, account: Option<&crate::forge::Forge>) -> String {
        if !self.has_carrier() { return "This device only · no sync destination".into(); }
        let key = key().is_some();
        let (f, g) = self.sync_carriers();
        let mut s = String::new();
        s.push_str(if key { "Encrypted" } else { "Waiting for a key" });
        s.push_str(" · ");
        // A forge's repo by its name, not its url.
        let g = g.map(|g| match account {
            Some(f) if f.clone_url == g => f.word(),
            _ if nus_sync::validate_git_remote(&g).is_ok() => format!("git {g}"),
            _ => "Git · check repository address".into(),
        });
        let folder = f.as_deref().map(crate::me::sync_panel::folder_label);
        s.push_str(&match (folder, g) {
            (Some(f), Some(g)) => format!("{f} + {g}"),
            (Some(f), None) => f,
            (None, Some(g)) => g,
            (None, None) => "no carrier".into(),
        });
        if pending_transfer().is_some() { s.push_str(" · first transfer pending"); }
        if notes_enabled() { s.push_str(" · personal note history on"); }
        if self.sync.rx.is_some() {
            s.push_str(" · syncing…");
        } else if self.sync.schedule.pending() {
            s.push_str(" · changes pending");
        } else if let Some((at, rep)) = &self.sync.last {
            let ago = crate::clock::since(at).as_secs();
            let when = if ago < 60 { format!("{ago}s ago") } else if ago < 3600 { format!("{}m ago", ago / 60) } else { format!("{}h ago", ago / 3600) };
            if rep.errors.is_empty() {
                s.push_str(&format!(" · last {when}: {} in, {} out", rep.pulled.len(), rep.pushed.len()));
            } else {
                s.push_str(&format!(" · last {when}: {}", rep.errors[0]));
            }
        }
        if self.sync.last.as_ref().is_none_or(|(_,r)| r.pulled.is_empty() && r.pushed.is_empty()) && self.sync.rx.is_none() {
            if let Some(summary)=receipt::last_success() {s.push_str(&format!(" · {summary}"));}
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
    fn quit_accepts_a_completed_transfer_but_never_renews_an_expired_budget() {
        let deadline = Instant::now();
        let (tx, rx) = channel();
        assert!(!finish_exchange(Some(rx), deadline));
        drop(tx);
        let (tx, rx) = channel();
        tx.send(nus_sync::Report::default()).unwrap();
        assert!(finish_exchange(Some(rx), deadline));
        assert!(finish_exchange(None, deadline));
    }

    #[test]
    fn pending_profile_write_excludes_other_windows_until_completion() {
        let guard = try_profile_write().unwrap();
        assert!(try_profile_write().is_err());
        std::thread::spawn(move || drop(guard)).join().unwrap();
        assert!(try_profile_write().is_ok());
    }
}
