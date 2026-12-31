//! One explicitly configured assistant task per copy. The worker owns Git,
//! pipes and cleanup. The UI never waits on an agent or changes tabs here.
//!
//! A worktree separates edits, not permissions. Both shell commands must be
//! trusted by the person configuring them. The original receives only the
//! reviewed patch and never runs a model or check command.
mod change;
mod runner;
pub(crate) use runner::terminate as terminate_group;
#[cfg(all(test, unix))]
mod tests;

use change::Checkout;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc,
};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Preparing,
    Running,
    Checking,
    Ready,
    Applying,
    Applied,
    Undoing,
    Undone,
    Failed,
    Stopped,
    Discarded,
}

enum Action {
    Apply,
    Undo,
    Discard,
}

enum Event {
    Copy(PathBuf, u16),
    Phase(Phase, String),
    Log(String),
    Diff(String, Vec<PathBuf>),
}

pub struct Task {
    pub phase: Phase,
    pub message: String,
    pub log: String,
    pub diff: String,
    affected: Vec<PathBuf>,
    pub copy: Option<PathBuf>,
    pub port: Option<u16>,
    pub cwd: String,
    pub check: String,
    stop: Arc<AtomicBool>,
    events: Receiver<Event>,
    actions: Sender<Action>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Task {
    #[cfg(test)]
    pub fn start(cwd: String, prompt: String, command: String, acp: bool, check: String) -> Self {
        Self::start_with_model(cwd, prompt, command, acp, check, String::new())
    }

    pub fn start_with_model(
        cwd: String,
        prompt: String,
        command: String,
        acp: bool,
        check: String,
        model: String,
    ) -> Self {
        let (tx, events) = mpsc::channel();
        let (actions, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            tx,
            model,
            stop: stop.clone(),
        };
        let mut task = Self {
            phase: Phase::Preparing,
            message: "Preparing a separate checkout from HEAD…".into(),
            log: String::new(),
            diff: String::new(),
            affected: Vec::new(),
            copy: None,
            port: None,
            cwd: cwd.clone(),
            check: check.clone(),
            stop,
            events,
            actions,
            thread: None,
        };
        let start = std::thread::Builder::new()
            .name("nus-managed".into())
            .spawn(move || worker.work(rx, cwd, prompt, command, acp, check));
        match start {
            Ok(thread) => task.thread = Some(thread),
            Err(e) => {
                task.phase = Phase::Failed;
                task.message = format!("Could not start assistant worker. {e}");
            }
        }
        task
    }

    /// Files to check for open editor buffers, including newly added paths.
    pub fn affected_paths(&self) -> &[PathBuf] {
        &self.affected
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.events.try_recv() {
                Ok(Event::Copy(path, port)) => {
                    self.copy = Some(path);
                    self.port = Some(port);
                }
                Ok(Event::Phase(phase, message)) => {
                    // Stop can race the last check. Its already queued Ready
                    // must not offer Apply or notify while we remove the copy.
                    if self.stop.load(Ordering::Acquire)
                        && matches!(phase, Phase::Running | Phase::Checking | Phase::Ready)
                    {
                        continue;
                    }
                    self.phase = phase;
                    self.message = message;
                    if matches!(phase, Phase::Applied | Phase::Stopped) {
                        self.copy = None;
                    }
                }
                Ok(Event::Diff(diff, paths)) => {
                    self.diff = diff;
                    self.affected = paths;
                }
                Ok(Event::Log(text)) => {
                    if !self.log.is_empty() {
                        self.log.push('\n');
                    }
                    self.log.push_str(&text);
                }
                Err(mpsc::TryRecvError::Disconnected)
                    if !matches!(
                        self.phase,
                        Phase::Failed | Phase::Stopped | Phase::Discarded | Phase::Undone
                    ) =>
                {
                    self.phase = Phase::Failed;
                    self.message =
                        "Assistant worker disconnected. Check the project before retrying.".into();
                    return true;
                }
                Err(_) => return changed,
            }
            changed = true;
        }
    }

    pub fn stop(&mut self) {
        if matches!(
            self.phase,
            Phase::Preparing | Phase::Running | Phase::Checking
        ) {
            self.stop.store(true, Ordering::Release);
            self.message = "Stopping assistant…".into();
            // The worker may already be waiting for review.
            let _ = self.actions.send(Action::Discard);
        }
    }

    pub fn apply(&mut self) {
        if self.phase == Phase::Ready
            && !self.stop.load(Ordering::Acquire)
            && self.actions.send(Action::Apply).is_ok()
        {
            self.phase = Phase::Applying;
            self.message = "Checking that both copies still match the review…".into();
        }
    }

    pub fn undo(&mut self) {
        if self.phase == Phase::Applied && self.actions.send(Action::Undo).is_ok() {
            self.phase = Phase::Undoing;
            self.message = "Checking for newer edits…".into();
        }
    }

    pub fn discard(&mut self) {
        if matches!(
            self.phase,
            Phase::Preparing | Phase::Running | Phase::Checking | Phase::Applying | Phase::Undoing
        ) {
            return;
        }
        let _ = self.actions.send(Action::Discard);
        self.phase = Phase::Discarded;
        self.message = "Review closed.".into();
        self.copy = None;
    }
}

/// Only on process exit. Normal window closure never waits on a subprocess.
/// Signal all copies first so the deadline is shared across every window.
pub(crate) fn shutdown<'a>(tasks: impl Iterator<Item = &'a mut Task>) {
    let threads: Vec<_> = tasks
        .filter_map(|task| {
            task.stop.store(true, Ordering::Release);
            let _ = task.actions.send(Action::Discard);
            task.thread.take()
        })
        .collect();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(750);
    while threads.iter().any(|thread| !thread.is_finished()) && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Dropping the action sender also releases a worker waiting for review.
    }
}

struct Worker {
    model: String,
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    fn update(&self, phase: Phase, message: impl Into<String>) {
        let _ = self.tx.send(Event::Phase(phase, message.into()));
    }

    fn log(&self, text: &str) {
        if !text.trim().is_empty() {
            let _ = self
                .tx
                .send(Event::Log(crate::secrets::scrub(text.trim()).text));
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn work(
        self,
        rx: Receiver<Action>,
        cwd: String,
        prompt: String,
        command: String,
        acp: bool,
        check: String,
    ) {
        let mut copy = None;
        let result: Result<()> = (|| {
            if command.trim().is_empty() || prompt.trim().is_empty() {
                return Err("Choose an assistant command and give it a task.".into());
            }
            if check.trim().is_empty() {
                return Err("Add a check command to this connection before starting work.".into());
            }
            if self.stopped() {
                return Ok(());
            }
            let repo = copy.insert(Checkout::new(&cwd, self.stop.clone())?);
            if self.stopped() {
                return Ok(());
            }
            let port = std::net::TcpListener::bind(("127.0.0.1", 0))
                .and_then(|s| s.local_addr())
                .map_err(|e| format!("Could not select a test port. {e}"))?
                .port();
            // A check may opt into a real browser without borrowing a profile.
            let browser = tempfile::Builder::new()
                .prefix("nus-task-browser-")
                .tempdir()
                .map_err(|e| e.to_string())?;
            let _ = self.tx.send(Event::Copy(repo.cwd.clone(), port));
            self.update(Phase::Running, "Working in the copy…");
            let prompt = crate::secrets::scrub(&prompt).text;
            runner::shell(
                &self,
                &repo.cwd,
                browser.path(),
                port,
                &command,
                Some(&prompt),
                acp,
            )?;
            let proposed = repo.snapshot()?;
            if proposed.patch.is_empty() {
                return Err("No file changes to review. See the assistant output.".into());
            }
            let _ = self.tx.send(Event::Diff(
                proposed.patch.clone(),
                proposed
                    .paths
                    .iter()
                    .map(|name| repo.original.join(name))
                    .collect(),
            ));
            self.update(Phase::Checking, "Running the configured check in the copy…");
            runner::shell(&self, &repo.cwd, browser.path(), port, &check, None, false)?;
            repo.verify(&proposed)?;
            if self.stopped() {
                return Ok(());
            }
            self.update(
                Phase::Ready,
                format!(
                    "Check passed · {} changed file{}. Review before applying.",
                    proposed.paths.len(),
                    if proposed.paths.len() == 1 { "" } else { "s" }
                ),
            );
            if !matches!(rx.recv(), Ok(Action::Apply)) || self.stopped() {
                return Ok(());
            }
            repo.install(&proposed, false)?;
            repo.release();
            self.update(
                Phase::Applied,
                "Applied to your working files. Changes are unstaged.",
            );
            if matches!(rx.recv(), Ok(Action::Undo)) {
                repo.install(&proposed, true)?;
                self.update(Phase::Undone, "Undid the reviewed changes.");
            }
            Ok(())
        })();
        if self.stopped() {
            drop(copy);
            self.update(
                Phase::Stopped,
                "Stopped. The original files were left alone.",
            );
        } else if let Err(error) = result {
            self.update(Phase::Failed, crate::secrets::scrub(&error).text);
            // Keep failed work available until explicit discard or window close.
            let _ = rx.recv();
        }
    }
}
