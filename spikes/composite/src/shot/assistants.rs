//! Native assertions for tests/assistants. The runner uses an isolated profile
//! with synthetic shell output, a local command receiver and a disposable repo.
use super::*;
use crate::ask::AskHit;
use crate::managed::Phase;
use serde_json::json;

fn fixture() -> std::path::PathBuf {
    assert!(crate::background_check::enabled());
    std::env::var_os("NUS_ASSISTANT_FIXTURE")
        .expect("Run with scripts/run-background.py")
        .into()
}

impl App {
    pub(super) fn assistant_ready(&mut self, step: &str) -> bool {
        let project = fixture();
        match step {
            "running" => {
                let ask = self.ask_term().unwrap().ask.as_ref().unwrap();
                ask.hits.iter().any(|(_, hit)| *hit == AskHit::Stop)
                    && project.parent().unwrap().join("waiting").exists()
            }
            "stopped" => {
                let ask = self.ask_term().unwrap().ask.as_ref().unwrap();
                ask.turns.last().is_some_and(|t| {
                    t.blocks.is_empty()
                        && t.error
                            .as_deref()
                            .is_some_and(|e| e.contains("Stopped locally"))
                })
            }
            "endpoint" => {
                let a = self.ask_term().unwrap().ask.as_ref().unwrap();
                if let Some(turn) = a.turns.last() {
                    assert!(turn.error.is_none(), "{:?}", turn.error);
                    return turn.blocks.iter().any(|b|matches!(b, crate::ask::Block::Prose(text) if text.contains("Endpoint confirmed.")));
                }
                false
            }
            "snapshot" => self
                .ask_term()
                .and_then(|t| t.ask.as_ref())
                .is_some_and(|a| a.hits.iter().any(|(_, h)| *h == AskHit::Confirm)),
            "delivered" => project.parent().unwrap().join("observed.json").exists(),
            "withheld" => self
                .ask_term()
                .and_then(|t| t.ask.as_ref())
                .is_some_and(|a| {
                    a.turns
                        .last()
                        .and_then(|t| t.error.as_ref())
                        .is_some_and(|s| s.contains("Nothing sent"))
                        && a.input == "check"
                }),
            "shared" => {
                let r = self
                    .shot
                    .as_mut()
                    .unwrap()
                    .assistant_reply
                    .as_ref()
                    .expect("read first");
                match r.try_recv() {
                    Ok(v) => {
                        assert_eq!(v["ok"], true, "{v}");
                        let body = v["result"]["text"].as_str().unwrap();
                        assert!(body.contains("cobalt kestrel") && !body.contains("orchid draft"));
                        true
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => false,
                    _ => panic!("read cancelled"),
                }
            }
            "checkout" => {
                let task = self.managed.as_ref().expect("No managed task");
                assert_ne!(task.phase, Phase::Failed, "{} {}", task.message, task.log);
                if task.phase != Phase::Checking
                    || !project.parent().unwrap().join("checkout-ready").is_file()
                {
                    return false;
                }
                let port = task.port.unwrap();
                self.fixture_browser(format!("http://127.0.0.1:{port}/checkout"));
                true
            }
            "ready" | "applied" | "undone" => {
                let t = self.managed.as_ref().expect("No managed task");
                assert_ne!(t.phase, Phase::Failed, "{} {}", t.message, t.log);
                let target = match step {
                    "ready" => Phase::Ready,
                    "applied" => Phase::Applied,
                    _ => Phase::Undone,
                };
                if t.phase != target {
                    return false;
                }
                let value = std::fs::read_to_string(project.join("fee.txt")).unwrap();
                assert_eq!(value.trim(), if step == "applied" { "0" } else { "8" });
                assert_eq!(
                    std::fs::read_to_string(project.join("mine.txt")).unwrap(),
                    "untouched"
                );
                if step == "ready" {
                    assert!(t.diff.contains("fee.txt") && t.diff.contains("+0"));
                    assert!(t.port.is_some());
                    assert!(self.managed_item().unwrap().unread);
                }
                true
            }
            _ => panic!("unknown assistant wait"),
        }
    }

    fn fixture_browser(&mut self, url: String) {
        let Pane::Term(term) = &self.tabs[self.active].left else {
            panic!("no terminal")
        };
        let uid = term.pane_uid.clone();
        let value = self
            .remote(
                "page",
                &json!({"_mcp":true,"pane":uid,"what":"open","url":url}),
            )
            .unwrap();
        assert_eq!(value["background"], true);
        assert_eq!(value["tab"], 3);
        let Some(Pane::Web(web)) = self.tabs.get(2).map(|t| &t.left) else {
            panic!("no page")
        };
        assert_eq!(web.container, crate::containers::ASSISTANT);
    }

    fn hit_assistant(&mut self, target: AskHit) {
        let ask = self.ask_term().unwrap().ask.as_ref().unwrap();
        let r = ask
            .hits
            .iter()
            .find(|(_, h)| *h == target)
            .unwrap_or_else(|| panic!("missing {target:?} in {:?}", ask.hits))
            .0;
        assert!(self.ask_click(r.x + r.w / 2., r.y + r.h / 2.));
    }

    pub(super) fn assistant_step(&mut self, step: &str) {
        let project = fixture();
        let folder = project.parent().unwrap();
        let evidence = folder.join("observed.json");
        assert!(
            !folder.join("other.json").exists(),
            "wrong assistant received the request"
        );
        match step {
            "browser" => self.fixture_browser(std::env::var("NUS_TEST_ENDPOINT").unwrap()),
            "unchecked" => {
                assert!(self.assistants.pending.is_none());
                assert!(self.assistants.checked_at.is_none());
                assert!(self.assistants.entries.iter().all(|e| !e.checked));
            }
            "checked" => {
                assert!(self.assistants.pending.is_none());
                assert!(self.assistants.checked_at.is_some());
            }
            "stop" => self.hit_assistant(AskHit::Stop),
            "picker" => self.hit_assistant(AskHit::Backend),
            "pick-first" => self.hit_assistant(AskHit::SelectBackend(1)),
            "cli" => self.hit_assistant(AskHit::Terminal),
            "page" => self.hit_assistant(AskHit::Ctx(crate::askctx::Ctx::Page)),
            "review" => self.hit_assistant(AskHit::Review),
            "copy" => self.hit_assistant(AskHit::Work),
            "send" => self.hit_assistant(AskHit::Send),
            "back" => self.hit_assistant(AskHit::Back),
            "confirm" => self.hit_assistant(AskHit::Confirm),
            "inspect" => self.hit_assistant(AskHit::OpenWork),
            "prepare" => {
                let term = self.ask_term().unwrap();
                term.cwd = Some(project.display().to_string());
                term.ask.as_mut().unwrap().input = "check".into();
            }
            "detach" => {
                self.hit_assistant(AskHit::Send);
                self.shot_step("pane totab right");
            }
            "leave" => {
                self.hit_assistant(AskHit::Send);
                self.activate(0);
                self.behavior.ask_backend = "declared:Other".into();
            }
            "no-send" => assert!(!evidence.exists(), "unexpected delivery"),
            "off" => {
                let a = self.ask_term().unwrap().ask.as_ref().unwrap();
                assert!(!a.ctx.iter().any(|c| c.needs_consent()));
            }
            "sent" | "article" | "right" => {
                let v: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(&evidence).unwrap()).unwrap();
                assert_eq!(v["question"], true);
                assert_eq!(v["page_marker"], step == "article");
                assert_eq!(v["page_title"], step == "article");
                assert_eq!(v["draft_included"], false);
                if step == "right" {
                    assert_eq!(v["right_marker"], true);
                    assert_eq!(v["left_marker"], false);
                }
            }
            "remote-busy" => {
                self.ask_term().unwrap().ask.as_mut().unwrap().input = "my unsent question".into();
                assert!(self.remote("ask", &json!({"q":"replace"})).is_err());
                assert_eq!(
                    self.ask_term().unwrap().ask.as_ref().unwrap().input,
                    "my unsent question"
                );
            }
            "remote-away" => {
                let id = self.ask_term().unwrap().pane_uid.clone();
                self.activate(0);
                assert!(self.remote("ask", &json!({"q":"replace"})).is_err());
                self.remote("ask", &json!({"q":"check","pane":id})).unwrap();
            }
            "read" | "old-read" | "hands" => {
                let (reply, rx) = std::sync::mpsc::channel();
                let (cmd, args) = if step == "read" {
                    (
                        "page",
                        json!({"_mcp":true,"what":"text","tab":self.active+1}),
                    )
                } else if step == "old-read" {
                    (
                        "page",
                        json!({"who":"the assistant","what":"text","tab":self.active+1}),
                    )
                } else {
                    ("hands", json!({"what":"type","text":"unexpected"}))
                };
                self.remote_request(crate::remote::Request {
                    cmd: cmd.into(),
                    args,
                    reply,
                    origin: crate::remote::Origin::Cli,
                });
                assert!(
                    rx.try_recv().is_err(),
                    "request granted or rejected without waiting"
                );
                self.shot.as_mut().unwrap().assistant_reply = Some(rx);
            }
            "share" => {
                let web = self
                    .web_pane_ref(self.active, self.tabs[self.active].focus_right)
                    .unwrap();
                let r = web
                    .hands
                    .hits
                    .iter()
                    .find(|(_, a)| *a == crate::hands::Answer::Allow)
                    .unwrap()
                    .0;
                assert!(self.hands_click(r.x + r.w / 2., r.y + r.h / 2.));
            }
            "taken" => {
                let answer = self
                    .shot
                    .as_ref()
                    .unwrap()
                    .assistant_reply
                    .as_ref()
                    .unwrap()
                    .try_recv()
                    .unwrap();
                assert_eq!(answer["ok"], false, "{answer}");
                assert!(answer.to_string().contains("taken over"), "{answer}");
            }
            "apply" | "undo" | "output" | "changes" => {
                use crate::hatch::{Hit, ReviewAction as A};
                let target = self.managed_target().unwrap();
                self.hatch_click(Hit::Review(
                    target,
                    match step {
                        "apply" => A::Apply,
                        "undo" => A::Undo,
                        "changes" => A::Changes,
                        _ => A::Output,
                    },
                ));
            }
            _ => panic!("unknown assistant case {step}"),
        }
    }
}
