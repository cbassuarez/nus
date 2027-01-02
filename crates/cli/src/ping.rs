//! Send only a label to nus. The invoking shell keeps the command and its I/O.
use serde_json::{json, Value};
use std::process::{Command, ExitCode, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const HELP: &str = "usage: nus ping [--agent NAME] [--timeout SECS] <action>
  send MESSAGE               post an update in nus
  run LABEL -- COMMAND ...   run now and report the result
  request REASON -- COMMAND ...   run only after approval
  request REASON             ask only, then release approval immediately
  list | status [--json]     show recent pings
  session -- COMMAND ...     group requests from this process and its children
  end                        revoke session access for this thread or group

Quote labels and reasons that contain spaces. Names can contain up to
48 characters and messages up to 240. Timeout applies to approval
only (1–3600 seconds, default 120). A standalone request is informational.
It cannot reserve one-time permission for a later command. Session access
applies to the same agent in a Codex thread or a ping session group.
It expires on revocation, group exit, NUS quit, or 30 minutes idle.";

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
type Failure = (u8, &'static str);
const INVALID: Failure = (1, "unexpected reply from nus");
const TIMEOUT: Failure = (124, "request expired");
const DENIED: Failure = (1, "request denied");
const STOPPED: Failure = (130, "interrupted");

struct Job<'a> {
    action: &'a str,
    agent: &'a str,
    message: &'a str,
    timeout: u64,
    argv: &'a [String],
}

impl Job<'_> {
    fn body(&self) -> Value {
        json!({"action":self.action,"agent":self.agent,"message":self.message,"timeout":self.timeout})
    }
}

fn parse(mut args: &[String]) -> Option<Job<'_>> {
    let mut agent = "Agent";
    let mut timeout = 120;
    while let [key, value, rest @ ..] = args {
        match key.as_str() {
            "--agent" => agent = value.trim(),
            "--timeout" => timeout = value.parse().ok()?,
            _ => break,
        }
        args = rest;
    }
    let [action, message, tail @ ..] = args else {
        return None;
    };
    let argv = match (action.as_str(), tail) {
        ("send" | "request", []) => tail,
        ("request" | "run", [sep, argv @ ..])
            if sep == "--" && argv.first().is_some_and(|s| !s.is_empty()) =>
        {
            argv
        }
        _ => return None,
    };
    let message = message.trim();
    if !(1..=3600).contains(&timeout)
        || !(1..=48).contains(&agent.chars().count())
        || !(1..=240).contains(&message.chars().count())
        || agent.chars().chain(message.chars()).any(char::is_control)
    {
        return None;
    }
    Some(Job {
        action,
        agent,
        message,
        timeout,
        argv,
    })
}

fn rpc(body: Value) -> Result<Value, Failure> {
    super::call("ping", body)
        .map_err(|_| (1, "ping failed. Check that a compatible nus is running"))
}

struct Ticket {
    id: u64,
    token: String,
}

impl Ticket {
    fn new(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_u64()?,
            token: v["token"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))?
                .to_owned(),
        })
    }

    fn body(&self, action: &str) -> Value {
        json!({"action":action,"id":self.id,"token":self.token})
    }

    fn decision(&self, reply: &Value, elapsed: Duration, limit: Duration) -> Result<bool, Failure> {
        if INTERRUPTED.load(Ordering::Relaxed) {
            return Err(STOPPED);
        }
        if elapsed >= limit {
            return Err(TIMEOUT);
        }
        if reply
            .get("id")
            .is_some_and(|id| id.as_u64() != Some(self.id))
            || reply
                .get("token")
                .is_some_and(|token| token.as_str() != Some(self.token.as_str()))
        {
            return Err(INVALID);
        }
        match reply["state"].as_str() {
            Some("allowed") => Ok(true),
            Some("waiting") => Ok(false),
            Some("denied") => Err(DENIED),
            Some("expired") => Err(TIMEOUT),
            _ => Err(INVALID),
        }
    }

    fn wait(&self, started: Instant, limit: Duration) -> Result<(), Failure> {
        loop {
            if INTERRUPTED.load(Ordering::Relaxed) {
                return Err(STOPPED);
            }
            if started.elapsed() >= limit {
                return Err(TIMEOUT);
            }
            let reply = rpc(self.body("poll"))?;
            if self.decision(&reply, started.elapsed(), limit)? {
                return Ok(());
            }
            std::thread::sleep(
                Duration::from_millis(200).min(limit.saturating_sub(started.elapsed())),
            );
        }
    }

    fn execute(&self, argv: &[String]) -> Result<u8, Failure> {
        if INTERRUPTED.load(Ordering::Relaxed) {
            return Err(STOPPED);
        }
        let Some((program, args)) = argv.split_first() else {
            return Ok(0);
        };
        let mut child = Command::new(program).args(args).spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                (127, "command not found")
            } else {
                (126, "could not start command")
            }
        })?;
        // Ctrl-C goes to the foreground group, including the child. Reap it
        // and report its real status even if the menu disappears meanwhile.
        let mut last = Instant::now();
        loop {
            if let Some(status) = child
                .try_wait()
                .map_err(|_| (1, "could not wait for command"))?
            {
                return Ok(exit_code(status));
            }
            if last.elapsed() >= Duration::from_secs(10) {
                let _ = rpc(self.body("poll"));
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn exit_code(status: ExitStatus) -> u8 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return (128 + signal) as u8;
    }
    status.code().unwrap_or(1) as u8
}

fn scope() -> Option<String> {
    std::env::var("NUS_PING_SESSION")
        .or_else(|_| std::env::var("CODEX_THREAD_ID"))
        .ok()
        .filter(|s| {
            (32..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        })
}

fn session(argv: &[String]) -> Result<u8, Failure> {
    let reply = rpc(json!({"action":"session"}))?;
    let key = reply["session"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(INVALID)?;
    // A terminal interrupt reaches the group. Let the parent retire the grant.
    ctrlc::set_handler(|| {}).map_err(|_| (1, "could not install interrupt handler"))?;
    let status = Command::new(&argv[0])
        .args(&argv[1..])
        .env("NUS_PING_SESSION", key)
        .status();
    if rpc(json!({"action":"end","session":key})).is_err() {
        eprintln!("nus ping: could not end the session. Check the drawer.");
    }
    status
        .map(exit_code)
        .map_err(|_| (126, "could not run session command"))
}

fn submit(job: Job<'_>) -> Result<u8, Failure> {
    if job.action != "send" {
        ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::Relaxed))
            .map_err(|_| (1, "could not install interrupt handler"))?;
    }
    let started = Instant::now();
    let mut body = job.body();
    if job.action == "request" {
        body["session"] = json!(scope());
    }
    let reply = rpc(body)?;
    let ticket = Ticket::new(&reply).ok_or((
        1,
        "invalid job ticket. Update and restart the running nus app",
    ))?;
    let result = match (job.action, reply["state"].as_str()) {
        ("send", Some("sent")) => return Ok(0),
        ("run", Some("running")) => Ok(()),
        ("request", Some("waiting")) => ticket.wait(started, Duration::from_secs(job.timeout)),
        _ => Err(INVALID),
    };
    if let Err(e) = result {
        if e != DENIED {
            let _ = rpc(ticket.body("cancel"));
        }
        return Err(e);
    }
    let outcome = ticket.execute(job.argv);
    let mut body = ticket.body("exit");
    body["code"] = json!(outcome.unwrap_or_else(|(code, _)| code));
    if rpc(body).is_err() {
        eprintln!("nus ping: could not report the result");
    } else if job.argv.is_empty() && outcome.is_ok() {
        println!("Approved. No command ran. Approval released.");
    }
    outcome
}

fn list(as_json: bool) -> Result<u8, Failure> {
    let reply = rpc(json!({"action":"list"}))?;
    let mut rows = Vec::new();
    for ping in reply["pings"].as_array().ok_or(INVALID)? {
        let id = ping["id"].as_u64().ok_or(INVALID)?;
        let state = ping["state"].as_str().ok_or(INVALID)?;
        let agent = ping["agent"].as_str().ok_or(INVALID)?;
        let message = ping["message"].as_str().ok_or(INVALID)?;
        let code = ping["code"].as_i64();
        if as_json {
            rows.push(json!({"id":id,"state":state,"agent":agent,"message":message,"code":code}));
        } else {
            let suffix = code.map(|c| format!(" ({c})")).unwrap_or_default();
            println!("{id}\t{state}{suffix}\t{agent}\t{message}");
        }
    }
    if as_json {
        println!("{}", json!({"pings":rows}));
    }
    Ok(0)
}

pub fn run(args: &[String]) -> ExitCode {
    let result = match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("session") if args.len() > 2 && args[1] == "--" => session(&args[2..]),
        Some("end") if args.len() == 1 => scope()
            .ok_or((1, "no active session"))
            .and_then(|s| rpc(json!({"action":"end","session":s})).map(|_| 0)),
        Some("status" | "list") if args.len() == 1 || args[1..] == ["--json"] => {
            list(args.len() == 2)
        }
        _ => parse(args).ok_or((2, HELP)).and_then(submit),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err((code, message)) => {
            eprintln!("nus ping: {message}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn command_stays_local_with_its_original_arguments() {
        let words = args(&[
            "--agent",
            "Builder",
            "--timeout",
            "60",
            "request",
            "Run tests",
            "--",
            "test program",
            "--json",
            "--",
            "",
            "a b",
            "$private",
        ]);
        let job = parse(&words).unwrap();
        assert_eq!(job.argv, &words[7..]);
        assert_eq!(
            job.body(),
            json!({"agent":"Builder","timeout":60,"action":"request","message":"Run tests"})
        );
        let standalone = args(&["request", "Ready?"]);
        assert!(parse(&standalone).unwrap().argv.is_empty());
    }

    #[test]
    fn malformed_input_cannot_turn_into_another_action() {
        for words in [
            args(&["request", "Ask", "--"]),
            args(&["send", "label", "--", "command"]),
            args(&["run", "label"]),
            args(&["run", "label", "command"]),
            args(&["request", " ", "--", "command"]),
            args(&["--timeout", "0", "request", "label"]),
            args(&["--timeout", "3601", "request", "label"]),
            args(&["--agent", &"a".repeat(49), "send", "label"]),
            args(&["send", &"a".repeat(241)]),
        ] {
            assert!(parse(&words).is_none());
        }
    }

    #[test]
    fn only_a_matching_live_approval_allows_execution() {
        assert!(Ticket::new(&json!({"id":1,"token":""})).is_none());
        assert!(Ticket::new(&json!({"id":1,"token":"[!SECRET!]"})).is_none());
        assert!(Ticket::new(&json!({"id":1,"token":"z".repeat(64)})).is_none());
        assert!(Ticket::new(&json!({"token":"af".repeat(32)})).is_none());
        let ticket = Ticket::new(&json!({"id":1,"token":"af".repeat(32)})).unwrap();
        let limit = Duration::from_secs(1);
        let check = |v| ticket.decision(&v, Duration::ZERO, limit);
        assert_eq!(check(json!({"state":"waiting"})), Ok(false));
        assert_eq!(check(json!({"state":"allowed"})), Ok(true));
        assert_eq!(check(json!({"state":"denied"})), Err(DENIED));
        assert_eq!(check(json!({"state":"expired"})), Err(TIMEOUT));
        assert_eq!(check(json!({"state":"running"})), Err(INVALID));
        assert_eq!(check(json!({"state":"allowed","id":2})), Err(INVALID));
        assert_eq!(
            check(json!({"state":"allowed","token":"other"})),
            Err(INVALID)
        );
        assert_eq!(
            ticket.decision(&json!({"state":"allowed"}), limit, limit),
            Err(TIMEOUT)
        );
    }
}
