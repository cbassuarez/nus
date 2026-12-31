//! Lifetime of one Ask request. The UI owns the cancellation handle, and a
//! worker owns the child and all of its pipes until completion or Stop.
use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

const MAX: usize = 4 * 1024 * 1024;
const STOPPED: &str = "Stopped locally. The provider may already have received the question.";

pub(super) struct Pending {
    pub(super) name: String,
    result: Receiver<Result<String, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Pending {
    pub(super) fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }
    pub(super) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    pub(super) fn poll(&self) -> Option<Result<String, String>> {
        match self.result.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            _ if self.stopping() => Some(Err(STOPPED.into())),
            Err(_) => Some(Err("The assistant went away.".into())),
            Ok(value) => Some(value),
        }
    }
}

impl Ask {
    pub(super) fn start_request(
        &mut self,
        backend: Backend,
        prompt: String,
        cwd: String,
        original: bool,
    ) {
        let (tx, result) = channel();
        let (chunks, stream) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = stop.clone();
        let name = backend.name.clone();
        std::thread::spawn(move || {
            let response = run_reviewed(
                &backend,
                &prompt,
                Some(chunks),
                Some(&cwd),
                original,
                &worker,
            );
            let _ = tx.send(response);
            crate::browser_runtime::wake();
        });
        self.pending = Some(Pending { name, result, stop });
        self.stream = Some(stream);
        self.partial.clear();
        self.scroll = f32::MAX;
    }
}

/// Commands can retain pipes in helpers or block on stdin. Never wait for
/// a reader or writer on the thread that enforces the deadline. Reap only
/// after both readers finish so the group cannot be reused during Stop.
pub(crate) fn exchange(
    cmd: &mut Command,
    input: &str,
    stream: Option<std::sync::mpsc::Sender<String>>,
    stop: &AtomicBool,
    http: bool,
) -> Result<String, String> {
    if stop.load(Ordering::Acquire) {
        return Err(STOPPED.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    no_window(cmd);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start the assistant request. {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let payload = input.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(payload.as_bytes()));
    let errors = std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = stderr.by_ref().take(8192).read_to_end(&mut data);
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        data
    });
    let output = std::thread::spawn(move || -> Result<String, String> {
        // HTTP includes a newline and three status digits after the body.
        let limit = MAX + if http { 4 } else { 0 };
        let mut reader = BufReader::new(stdout.take((limit + 1) as u64));
        let mut data = Vec::new();
        loop {
            let start = data.len();
            let n = reader
                .read_until(b'\n', &mut data)
                .map_err(|_| "Could not read the answer.")?;
            if n == 0 {
                break;
            }
            if data.len() > limit {
                return Err("The answer exceeded 4 MB.".into());
            }
            if let Some(tx) = &stream {
                let _ = tx.send(String::from_utf8_lossy(&data[start..]).into_owned());
            }
        }
        if http {
            String::from_utf8(data).map_err(|_| "Invalid text in the response.".into())
        } else {
            Ok(String::from_utf8_lossy(&data).into_owned())
        }
    });
    let start = Instant::now();
    let mut reader = Some(output);
    let mut data = None;
    let status = loop {
        if stop.load(Ordering::Acquire) || start.elapsed() >= Duration::from_secs(90) {
            crate::managed::terminate_group(&mut child);
            return Err(if stop.load(Ordering::Acquire) {
                STOPPED
            } else {
                "No answer in 90 seconds. Check the connection."
            }
            .into());
        }
        if reader
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            match reader
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Could not read the answer.".into()))
            {
                Ok(text) => data = Some(text),
                Err(e) => {
                    crate::managed::terminate_group(&mut child);
                    return Err(e);
                }
            }
        }
        if data.is_some() && errors.is_finished() && writer.is_finished() {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => (),
                Err(e) => {
                    crate::managed::terminate_group(&mut child);
                    return Err(e.to_string());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    if !status.success() {
        if http {
            return Err(
                "Endpoint unavailable, timed out or response over 4 MB. Check the server address."
                    .into(),
            );
        }
        let stderr = errors.join().unwrap_or_default();
        let message = crate::surface::first_line(String::from_utf8_lossy(&stderr).trim());
        return Err(if message.is_empty() {
            format!("Assistant exited with {status}")
        } else {
            crate::secrets::scrub(&message).text
        });
    }
    if http && !matches!(writer.join(), Ok(Ok(()))) {
        return Err("Couldn’t send the request.".into());
    }
    let text = data.unwrap_or_default();
    if text.trim().is_empty() {
        return Err("The assistant returned no answer. Check its connection in Assistants.".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn stop_works_while_a_helper_holds_pipes_and_input_is_full() {
        let stop = Arc::new(AtomicBool::new(false));
        let worker = stop.clone();
        let (tx, rx) = channel();
        let handle = std::thread::spawn(move || {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", "echo waiting; sleep 15 & wait"]);
            exchange(&mut cmd, &"x".repeat(200_000), Some(tx), &worker, false)
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(4)).unwrap(),
            "waiting\n"
        );
        let now = Instant::now();
        stop.store(true, Ordering::Release);
        assert_eq!(handle.join().unwrap().unwrap_err(), STOPPED);
        assert!(now.elapsed() < Duration::from_secs(3));
    }
    #[test]
    fn cancellation_wins_over_a_queued_reply() {
        let (tx, rx) = channel();
        let p = Pending {
            name: "test".into(),
            result: rx,
            stop: Arc::new(AtomicBool::new(false)),
        };
        tx.send(Ok("late".into())).unwrap();
        p.cancel();
        assert_eq!(p.poll(), Some(Err(STOPPED.into())));
    }
}
