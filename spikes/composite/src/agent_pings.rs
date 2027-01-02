//! Local CLI jobs share Hatch's UI thread. No command lines are sent to NUS.
//! The socket can ask and poll. Only the drawer can grant the window.
use crate::hatch_work::{Item, Status, Target};
use crate::sound::{Signal, Sound};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

const CAP: usize = 32;
const LEASE: Duration = Duration::from_secs(30);

// Disjoint from the even turn scopes in agent.rs.
fn job_scope(id: u64) -> u64 {
    (id << 1) | 1
}

#[derive(Clone, Copy, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Message,
    Waiting,
    Allowed,
    Running,
    Exited,
    Denied,
    Expired,
}
impl State {
    fn active(self) -> bool {
        matches!(self, Self::Waiting | Self::Allowed | Self::Running)
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Ping {
    pub id: u64,
    pub agent: String,
    pub message: String,
    pub state: State,
    pub code: Option<i32>,
}
impl Ping {
    pub fn work(&self, names: bool) -> Item {
        use State::*;
        let (label, status) = match self.state {
            Waiting => ("Window request", Status::NeedsInput),
            Allowed => ("Using window", Status::Running),
            Running => ("Running", Status::Running),
            Message => ("Message", Status::Attention),
            Exited if self.code != Some(0) => ("Failed", Status::Failed),
            Exited => ("Finished", Status::Finished),
            Expired => ("Expired", Status::Finished),
            Denied => ("Declined", Status::Finished),
        };
        Item {
            // Native window ids are non-null. This target opens the drawer.
            target: Target {
                window: 0,
                tab: self.id,
                right: false,
            },
            title: if names {
                self.agent.clone()
            } else {
                "Agent".into()
            },
            command: if names {
                format!("{label} · {}", self.message)
            } else {
                label.into()
            },
            space: "Agents".into(),
            cwd: String::new(),
            status,
            exit: self.code,
            progress: None,
            unread: matches!(self.state, Waiting | Message | Exited),
        }
    }
}
// Local authenticated callers supply a private session identifier. Never
// serialize it into the drawer, history, hooks or the list response.
#[derive(Clone, PartialEq, Eq)]
struct Scope {
    agent: String,
    session: String,
}
const SESSION_IDLE: Duration = Duration::from_secs(30 * 60);
struct Entry {
    scope: Option<Scope>,
    ping: Ping,
    token: String,
    until: Instant,
    alive: Instant,
}

#[derive(Default)]
struct Queue {
    entries: Vec<Entry>,
    grants: Vec<(Scope, Instant)>,
    next: u64,
}

fn label(v: &Value, max: usize) -> Result<String, String> {
    let text = v.as_str().unwrap_or("").trim();
    if text.is_empty()
        || text.chars().count() > max
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return Err(format!("expected a single line of 1 to {max} characters"));
    }
    Ok(text.into())
}

impl Queue {
    fn scope(&self, id: u64) -> Option<&Scope> {
        self.entries
            .iter()
            .find(|e| e.ping.id == id)
            .and_then(|e| e.scope.as_ref())
    }
    fn granted(&self, id: u64) -> bool {
        self.scope(id)
            .is_some_and(|s| self.grants.iter().any(|(g, _)| g == s))
    }
    fn grant_row(&self, id: u64) -> bool {
        self.granted(id)
            && self
                .entries
                .iter()
                .find(|e| {
                    e.scope.as_ref() == self.scope(id)
                        && matches!(e.ping.state, State::Allowed | State::Exited)
                })
                .is_some_and(|e| e.ping.id == id)
    }
    fn revoke(&mut self, id: u64) -> bool {
        let Some(s) = self.scope(id).cloned() else {
            return false;
        };
        let old = self.grants.len();
        self.grants.retain(|(g, _)| *g != s);
        old != self.grants.len()
    }
    fn allow_session(&mut self, id: u64, now: Instant) -> bool {
        let Some(scope) = self.scope(id).cloned() else {
            return false;
        };
        if !self.decide(id, true, now) {
            return false;
        }
        self.revoke(id);
        if self.grants.len() == CAP {
            self.grants.remove(0);
        }
        self.grants.push((scope, now + SESSION_IDLE));
        true
    }
    fn expire(&mut self, now: Instant) {
        self.grants.retain(|(_, until)| now < *until);
        for e in &mut self.entries {
            if e.ping.state.active()
                && (now >= e.alive || (e.ping.state == State::Waiting && now >= e.until))
            {
                if e.ping.state == State::Allowed {
                    self.grants.retain(|(g, _)| Some(g) != e.scope.as_ref());
                }
                e.ping.state = State::Expired;
            }
        }
    }
    fn can_allow(&self) -> bool {
        !self.entries.iter().any(|e| e.ping.state == State::Allowed)
    }
    fn decide(&mut self, id: u64, allow: bool, now: Instant) -> bool {
        self.expire(now);
        if allow && !self.can_allow() {
            return false;
        }
        let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.ping.id == id && e.ping.state == State::Waiting)
        else {
            return false;
        };
        e.ping.state = if allow { State::Allowed } else { State::Denied };
        true
    }
    fn handle(&mut self, args: &Value, now: Instant) -> Result<Value, String> {
        self.expire(now);
        let action = args["action"].as_str().unwrap_or("");
        match action {
            "session" => Ok(json!({"session":crate::remote::new_token()})),
            "end" => {
                let session = args["session"].as_str().ok_or("missing session")?;
                self.grants.retain(|(g, _)| g.session != session);
                Ok(json!({"ended":true}))
            }
            "send" | "run" | "request" => {
                let agent = label(&args["agent"], 48)?;
                let message = label(&args["message"], 240)?;
                let scope = if action == "request" {
                    args["session"]
                        .as_str()
                        .filter(|s| {
                            (32..=80).contains(&s.len())
                                && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
                        })
                        .map(|s| Scope {
                            session: s.to_owned(),
                            agent: agent.clone(),
                        })
                } else {
                    None
                };
                let timeout = match args.get("timeout") {
                    None => 120,
                    Some(v) => v
                        .as_u64()
                        .filter(|s| (1..=3600).contains(s))
                        .ok_or("invalid timeout")?,
                };
                if self.entries.len() == CAP {
                    let i = self
                        .entries
                        .iter()
                        .rposition(|e| !e.ping.state.active() && !self.grant_row(e.ping.id))
                        .ok_or("too many active pings")?;
                    self.entries.remove(i);
                }
                let (state, reply) = match action {
                    "run" => (State::Running, "running"),
                    "request" => (State::Waiting, "waiting"),
                    _ => (State::Message, "sent"),
                };
                self.next += 1;
                let id = self.next;
                let ping = Ping {
                    id,
                    agent,
                    message,
                    state,
                    code: None,
                };
                let token = crate::remote::new_token();
                let result = json!({"state":reply,"id":id,"token":token});
                self.entries.insert(
                    0,
                    Entry {
                        ping,
                        scope,
                        token,
                        until: now + Duration::from_secs(timeout),
                        alive: now + LEASE,
                    },
                );
                Ok(result)
            }
            "list" => Ok(json!({"pings":self.entries.iter().map(|e| &e.ping).collect::<Vec<_>>()})),
            "poll" | "cancel" | "exit" => {
                let id = args["id"].as_u64().ok_or("missing id")?;
                let token = args["token"].as_str().ok_or("missing token")?;
                let free = self.can_allow();
                let e = self
                    .entries
                    .iter_mut()
                    .find(|e| e.ping.id == id && crate::security::token_matches(&e.token, token))
                    .ok_or("unknown ping")?;
                match action {
                    "cancel" if e.ping.state.active() => {
                        if e.ping.state == State::Allowed {
                            self.grants.retain(|(g, _)| Some(g) != e.scope.as_ref());
                        }
                        e.ping.state = State::Expired;
                    }
                    "exit" => {
                        if !matches!(e.ping.state, State::Running | State::Allowed) {
                            return Err("job is not running".into());
                        }
                        e.ping.code = Some(
                            args["code"]
                                .as_u64()
                                .filter(|c| *c <= 255)
                                .ok_or("invalid exit status")? as i32,
                        );
                        e.ping.state = State::Exited;
                    }
                    "poll" => {
                        e.alive = now + LEASE;
                        if let Some((_, until)) = self
                            .grants
                            .iter_mut()
                            .find(|(g, _)| Some(g) == e.scope.as_ref())
                        {
                            if free && e.ping.state == State::Waiting {
                                e.ping.state = State::Allowed;
                            }
                            if e.ping.state == State::Allowed {
                                *until = now + SESSION_IDLE;
                            }
                        }
                    }
                    _ => (),
                }
                Ok(json!({"id":id,"state":e.ping.state}))
            }
            _ => Err("unknown ping action".into()),
        }
    }

    // Observe committed transitions at dispatch. A job can finish between
    // two drawer redraws, and a heartbeat can activate a previous grant.
    fn dispatch(&mut self, args: &Value, now: Instant) -> Result<(Value, Option<(u64, Signal)>), String> {
        let action = args["action"].as_str().unwrap_or("");
        let waiting = action == "poll" && self.entries.iter().any(|e| {
            e.ping.state == State::Waiting && Some(e.ping.id) == args["id"].as_u64()
        });
        let reply = self.handle(args, now)?;
        let cue = reply["id"].as_u64().and_then(|id| {
            let signal = match action {
                "request" if !self.granted(id) => Signal::NeedsInput,
                "poll" if waiting && reply["state"] == "allowed" => Signal::ControlGranted,
                "exit" if args["code"].as_u64().is_some_and(|code| code != 0) => Signal::JobFailed,
                _ => return None,
            };
            Some((job_scope(id), signal))
        });
        Ok((reply, cue))
    }
}
thread_local! {static QUEUE:RefCell<Queue>=RefCell::new(Queue::default());}
pub fn handle(args: &Value, sound: &mut Sound) -> Result<Value, String> {
    let (reply, cue) = QUEUE.with_borrow_mut(|q| q.dispatch(args, Instant::now()))?;
    if let Some((scope, signal)) = cue {
        sound.agent_event(scope, signal);
    }
    Ok(reply)
}
pub fn snapshot() -> Vec<Ping> {
    QUEUE.with_borrow_mut(|q| {
        q.expire(Instant::now());
        q.entries.iter().map(|e| e.ping.clone()).collect()
    })
}
pub fn has_session(id: u64) -> bool {
    QUEUE.with_borrow(|q| q.scope(id).is_some())
}
pub fn session_allowed(id: u64) -> bool {
    QUEUE.with_borrow(|q| q.grant_row(id))
}
pub fn allow(id: u64, session: bool, sound: &mut Sound) {
    let granted = QUEUE.with_borrow_mut(|q| {
        let now = Instant::now();
        if session { q.allow_session(id, now) } else { q.decide(id, true, now) }
    });
    if granted {
        sound.agent_event(job_scope(id), Signal::ControlGranted);
    }
}
pub fn revoke_session(id: u64) -> bool {
    QUEUE.with_borrow_mut(|q| q.revoke(id))
}
pub fn can_allow() -> bool {
    QUEUE.with_borrow(|q| q.can_allow())
}
pub fn decline(id: u64) -> bool {
    QUEUE.with_borrow_mut(|q| q.decide(id, false, Instant::now()))
}
pub fn dismiss(id: u64) -> bool {
    QUEUE.with_borrow_mut(|q| {
        if q.grant_row(id) {
            return false;
        }
        let before = q.entries.len();
        q.entries
            .retain(|e| e.ping.id != id || e.ping.state.active());
        before != q.entries.len()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ask(q: &mut Queue, now: Instant) -> Value {
        q.handle(
            &json!({"action":"request","agent":"Tester","message":"Test focus","timeout":12}),
            now,
        )
        .unwrap()
    }
    #[test]
    fn sound_follows_requests_and_transitions_once() {
        let mut q = Queue::default();
        let now = Instant::now();
        let request = json!({"action":"request","agent":"A","session":crate::remote::new_token(),"message":"Window"});
        let (mut first, cue) = q.dispatch(&request, now).unwrap();
        assert_eq!(cue, Some((job_scope(1), Signal::NeedsInput)));
        first["action"] = json!("poll");
        assert_eq!(q.dispatch(&first, now).unwrap().1, None);
        assert!(q.allow_session(1, now));
        assert_eq!(q.dispatch(&first, now).unwrap().1, None);
        first["action"] = json!("exit");
        first["code"] = json!(7);
        assert_eq!(q.dispatch(&first, now).unwrap().1, Some((job_scope(1), Signal::JobFailed)));
        assert!(q.dispatch(&first, now).is_err());
        // A session already authorized needs no answer. Its first poll
        // actually starts control, later ones only renew the lease.
        let (mut next, cue) = q.dispatch(&request, now).unwrap();
        assert_eq!(cue, None);
        next["action"] = json!("poll");
        assert_eq!(q.dispatch(&next, now).unwrap().1, Some((job_scope(2), Signal::ControlGranted)));
        assert_eq!(q.dispatch(&next, now).unwrap().1, None);
        next["action"] = json!("exit");
        next["code"] = json!(0);
        assert_eq!(q.dispatch(&next, now).unwrap().1, None);
        for action in ["list", "send", "run"] {
            let args = json!({"action":action, "agent":"A", "message":"Testing"});
            assert_eq!(q.dispatch(&args, now).unwrap().1, None);
        }
    }
    #[test]
    fn hatch_details_and_notices_follow_the_live_request() {
        let mut q = Queue::default();
        ask(&mut q, Instant::now());
        let ping = &mut q.entries[0].ping;
        let notice = ping.work(true);
        assert_eq!(notice.detail(), "Window request · Test focus");
        let hidden = ping.work(false);
        assert_eq!(hidden.detail(), "Window request");
        assert_eq!(notice.current_notice(std::slice::from_ref(&hidden)), Some(&hidden));
        assert!(notice.current_notice(&[]).is_none());
        ping.state = State::Denied;
        let declined = ping.work(true);
        assert_eq!(declined.detail(), "Declined · Test focus");
        assert!(notice.current_notice(&[declined]).is_none());
    }
    #[test]
    fn approvals_are_exclusive_local_and_bound_to_the_request() {
        let mut q = Queue::default();
        let now = Instant::now();
        let mut a = ask(&mut q, now);
        let b = ask(&mut q, now);
        let list = q.handle(&json!({"action":"list"}), now).unwrap();
        assert!(!list.to_string().contains("token"));
        a["action"] = json!("allow");
        assert!(q.handle(&a, now).is_err());
        a["action"] = json!("exit");
        a["code"] = json!(7);
        assert!(q.handle(&a, now).is_err());
        assert!(q.decide(1, true, now));
        assert!(!q.decide(2, true, now));
        let mut fake = a.clone();
        fake["token"] = b["token"].clone();
        assert!(q.handle(&fake, now).is_err());
        assert_eq!(q.handle(&a, now).unwrap()["state"], "exited");
        assert!(q.handle(&a, now).is_err());
        assert_eq!(q.entries[1].ping.work(false).status, Status::Failed);
        assert!(q.decide(2, false, now));
        assert!(!q.decide(2, true, now));
    }
    #[test]
    fn abandoned_jobs_release_the_window_and_late_clicks_do_nothing() {
        let mut q = Queue::default();
        let t = Instant::now();
        ask(&mut q, t);
        ask(&mut q, t);
        assert!(q.decide(1, true, t));
        assert!(!q.decide(2, true, t + Duration::from_secs(12)));
        assert_eq!(q.entries[0].ping.state, State::Expired);
        q.expire(t + LEASE);
        assert!(q.can_allow());
        assert!(!q.decide(1, true, t + LEASE));
    }
    #[test]
    fn session_access_is_exclusive_scoped_revocable_and_expires() {
        let mut q = Queue::default();
        let now = Instant::now();
        let session = crate::remote::new_token();
        let request = json!({"action":"request","agent":"A","session":session,"message":"Window"});
        let mut first = q.handle(&request, now).unwrap();
        assert!(q.allow_session(1, now));
        let mut second = q.handle(&request, now).unwrap();
        second["action"] = json!("poll");
        assert_eq!(q.handle(&second, now).unwrap()["state"], "waiting");
        first["action"] = json!("exit");
        first["code"] = json!(0);
        q.handle(&first, now).unwrap();
        for (who, key) in [("A", crate::remote::new_token()), ("B", session.clone())] {
            let mut other = q
                .handle(
                    &json!({"agent":who,"session":key,"action":"request","message":"Window"}),
                    now,
                )
                .unwrap();
            other["action"] = json!("poll");
            assert_eq!(q.handle(&other, now).unwrap()["state"], "waiting");
        }
        assert!(!q
            .handle(&json!({"action":"list"}), now)
            .unwrap()
            .to_string()
            .contains(&session));
        assert_eq!(q.handle(&second, now).unwrap()["state"], "allowed");
        assert!(q.revoke(2));
        assert!(!q.granted(1));
        second["action"] = json!("exit");
        second["code"] = json!(0);
        q.handle(&second, now).unwrap();
        q.handle(&request, now).unwrap();
        assert!(q.allow_session(5, now));
        q.expire(now + SESSION_IDLE);
        assert!(!q.granted(5));
    }
    #[test]
    fn bounded_history_never_evicts_live_jobs() {
        let mut q = Queue::default();
        let t = Instant::now();
        for _ in 0..CAP {
            ask(&mut q, t);
        }
        assert!(q
            .handle(&json!({"action":"send","agent":"A","message":"hello"}), t)
            .is_err());
        assert!(q.decide(2, false, t));
        ask(&mut q, t);
        assert_eq!(q.entries.len(), CAP);
        assert_eq!(q.entries.last().unwrap().ping.id, 1);
    }
}

// Exercise both shipped endpoints with the same private instance protocol.
// No connection to a user's real NUS process or foreground window is needed.
#[cfg(all(test, unix))]
#[test]
#[ignore = "requires NUS_CHECK_CLI pointing to the built CLI and a loopback socket"]
fn ping_cli_roundtrip() {
    use crate::little::Inbound;
    use std::process::Command;
    let cli = std::env::var_os("NUS_CHECK_CLI").expect("build nus-cli");
    let root = tempfile::tempdir().unwrap();
    let token = crate::remote::new_token();
    let (rx, port, _tx) = crate::little::listen(&[], token.clone());
    assert_ne!(port, 0);
    let instance = root.path().join("instance");
    crate::security::write_secret(&instance, format!("{port}\n{token}\n").as_bytes()).unwrap();
    let marker = root.path().join("child-ran");
    let mut queue = Queue::default();
    for (allow, expected) in [(false, 1), (true, 7)] {
        let mut child = Command::new(&cli)
            .env("NUS_INSTANCE", &instance)
            .args([
                "ping",
                "--agent",
                "Tests",
                "--timeout",
                "5",
                "request",
                "test window",
                "--",
                "/bin/sh",
                "-c",
                "echo ran > \"$1\" && exit 7",
                "check",
            ])
            .arg(&marker)
            .spawn()
            .unwrap();
        let started = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(10));
            let Ok(Inbound::Request(req)) = rx.recv_timeout(Duration::from_millis(50)) else {
                continue;
            };
            assert_eq!(req.cmd, "ping");
            assert!(req.origin.allows(&req.cmd));
            assert!(!req.args.to_string().contains("child-ran"));
            let answer = queue.handle(&req.args, Instant::now()).unwrap();
            if req.args["action"] == "poll" && answer["state"] == "waiting" {
                assert!(!marker.exists());
                assert!(queue.decide(answer["id"].as_u64().unwrap(), allow, Instant::now()));
            }
            req.reply.send(req.success(answer)).unwrap();
        }
        assert_eq!(child.wait().unwrap().code(), Some(expected));
        assert_eq!(marker.exists(), allow);
    }
    assert_eq!(queue.entries[0].ping.code, Some(7));
    assert_eq!(queue.entries[1].ping.state, State::Denied);
}
