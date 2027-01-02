//! Poll lightweight metadata away from the render loop. The on-disk profile
//! is the durable source of pending writes. Startup always reconciles it.
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Schedule {
    next: Option<Instant>,
    rx: Option<Receiver<u64>>,
    seen: Option<u64>,
    pending: Option<Instant>,
    retry: Option<Instant>,
    failures: u32,
}

fn signature(profile: &Path, folder: &str) -> u64 {
    let mut entries = Vec::new();
    let mut add = |p: std::path::PathBuf| {
        let stamp = fs::metadata(&p).ok().map(|m| (m.len(), m.modified().ok()));
        entries.push((p, stamp));
    };
    for rel in nus_sync::ALWAYS {
        add(profile.join(rel));
    }
    for dir in nus_sync::DIRS {
        let path = profile.join(dir);
        add(path.clone());
        // The library and Notes may have very large immutable object trees.
        // Observe top-level saves only. Full reconciliation covers descendants.
        if *dir != "library" {
            if let Ok(rd) = fs::read_dir(path) {
                for item in rd.flatten().take(2048) {
                    add(item.path());
                }
            }
        }
    }
    if !folder.is_empty() {
        add(folder.into());
        if let Ok(rd) = fs::read_dir(folder) {
            for item in rd.flatten().take(256) {
                let name = item.file_name();
                if name.len() == 16 {
                    add(item.path().join("manifest.enc"));
                }
            }
        }
    }
    entries.sort_unstable();
    let mut h = DefaultHasher::new();
    entries.hash(&mut h);
    h.finish()
}

impl Schedule {
    pub fn tick(&mut self, now: Instant, folder: &str) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(value) => {
                    self.rx = None;
                    if self.seen.replace(value).is_some_and(|v| v != value) {
                        self.pending = Some(now + Duration::from_secs(2));
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
                Err(_) => return,
            }
        }
        if self.next.is_some_and(|t| now < t) {
            return;
        }
        self.next = Some(now + Duration::from_secs(2));
        let (tx, rx) = mpsc::channel();
        let folder = folder.to_owned();
        if std::thread::Builder::new()
            .name("sync changes".into())
            .spawn(move || {
                let _ = tx.send(signature(&crate::syncui::profile_dir(), &folder));
            })
            .is_ok()
        {
            self.rx = Some(rx)
        }
    }
    pub fn resumed(&mut self, now: Instant, last: Option<Instant>) {
        if last.is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_secs(30)) {
            self.pending = Some(now + Duration::from_secs(1));
            self.retry = None;
        }
    }
    pub fn ready(&self, now: Instant, periodic: bool) -> bool {
        if let Some(deadline) = self.retry {
            return now >= deadline;
        }
        periodic || self.pending.is_some_and(|t| now >= t)
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some() && self.retry.is_none()
    }
    pub fn started(&mut self) {
        self.pending = None;
        self.retry = None;
    }
    pub fn succeeded(&mut self) {
        self.failures = 0;
        self.retry = None;
    }
    pub fn failed(&mut self, now: Instant) {
        self.retry = Some(now + Duration::from_secs((15u64 << self.failures.min(5)).min(300)));
        self.failures = self.failures.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retries_are_bounded_and_focus_does_not_flood_git() {
        let mut timer = Schedule::default();
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        timer.resumed(at(10), Some(t));
        assert!(!timer.ready(at(11), false));
        timer.resumed(at(32), Some(t));
        assert!(timer.ready(at(33), false));
        timer.started();
        timer.failed(at(34));
        assert!(!timer.ready(at(36), true));
        assert!(timer.ready(at(49), false));
        timer.started();
        timer.succeeded();
        assert!(!timer.ready(at(50), false));
    }
    #[test]
    fn local_edits_and_peer_publication_change_signature() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        let folder = p.join("shared");
        let dest = folder.to_str().unwrap();
        let start = signature(p, dest);
        fs::write(p.join("settings.json"), "{}").unwrap();
        let edit = signature(p, dest);
        assert_ne!(start, edit);
        fs::create_dir_all(folder.join("abcd0123456789ab")).unwrap();
        let initial = signature(p, dest);
        fs::write(folder.join("abcd0123456789ab/manifest.enc"), "new").unwrap();
        assert_ne!(initial, signature(p, dest));
    }
}
