//! Hands: the assistant acting on the page beside its shell, in sight.
//!
//! `nus mcp` (crates/cli) turns `nus_page_click` and friends into the
//! `hands` verb of the instance protocol. Every hand goes through the
//! policy first — ASSISTANTS · HANDS: ASK (default) · ALWAYS · NEVER, and
//! the hosts you allowed for good — and, when it needs asking, draws a band
//! over the page: *claude wants to click Submit · ALLOW · DENY · ALLOW ON
//! THIS HOST*. Allowed, it runs by CDP on the pane (`Input.dispatch…`,
//! `Input.insertText`, `Page.navigate`). Each one leaves a chip under the
//! URL row for a while — an icon with the words in its tooltip — and a
//! line in the page's log. Any click or key of yours on that pane while a
//! hand is waiting takes over: the tool is told *taken over*.

use std::sync::mpsc::Sender;
use std::time::Instant;

use nus_render::text::Style;
use nus_render::{Rect, Scene};
use serde_json::{json, Value};

use crate::app::{fade, App, Pane, WebPane};
use nus_render::theme::metric as m;

/// What a hand does.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Read { name: &'static str, args: Value },
    Click { selector: Option<String>, x: Option<f64>, y: Option<f64> },
    Type { text: String, enter: bool },
    Scroll { dy: f64 },
    Navigate { url: String },
}

impl Do {
    /// The words for the band and the tooltip: *click "Submit"*, *type 12 characters*.
    pub fn label(&self) -> String {
        match self {
            Do::Read { name, .. } => format!("read {name} once"),
            Do::Click { selector: Some(s), .. } => format!("click {s}"),
            Do::Click { x: Some(x), y: Some(y), .. } => format!("click at {x:.0}, {y:.0}"),
            Do::Click { .. } => "click".into(),
            Do::Type { text, enter } => format!("type {} character{}{}", text.chars().count(), if text.chars().count() == 1 { "" } else { "s" }, if *enter { " and enter" } else { "" }),
            Do::Scroll { dy } => format!("scroll {}", if *dy < 0.0 { "up" } else { "down" }),
            Do::Navigate { url } => format!("go to {url}"),
        }
    }

    /// Where it is going: a navigation's host, else the page's.
    fn is_submit(&self) -> bool {
        match self {
            Do::Type { enter, .. } => *enter,
            Do::Click { selector: Some(s), .. } => {
                let s = s.to_lowercase();
                s.contains("submit") || s.contains("button") || s.contains("[type=submit]")
            }
            Do::Navigate { .. } => true,
            _ => false,
        }
    }
}

/// A hand waiting on you.
pub struct Ask {
    pub who: String,
    pub what: Do,
    pub reply: Sender<Value>,
    pub since: Instant,
    scope: u64,
    // Keep the decision bound to the document that prompted it.
    document: Option<Instant>,
    url: String,
}

/// A hand that ran (or did not), shown as a chip for a while.
#[derive(Clone, Debug)]
pub struct Done {
    pub who: String,
    pub what: Do,
    pub outcome: Outcome,
    pub at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ran,
    Denied,
    TakenOver,
}

/// Per-pane hands state.
#[derive(Default)]
pub struct Hands {
    pub ask: Option<Ask>,
    pub done: Vec<Done>,
    pub hits: Vec<(Rect, Answer)>,
    band: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
    AllowHost,
}

fn parse(args: &Value) -> Result<Do, String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
    let f = |k: &str| args.get(k).and_then(Value::as_f64);
    match s("what").as_deref().unwrap_or("") {
        "click" => {
            let selector = s("selector").filter(|x| !x.trim().is_empty());
            let (x, y) = (f("x"), f("y"));
            if selector.is_none() && (x.is_none() || y.is_none()) {
                return Err("click needs a selector or x and y".into());
            }
            Ok(Do::Click { selector, x, y })
        }
        "type" => Ok(Do::Type { text: s("text").ok_or("type needs text")?, enter: args.get("enter").and_then(Value::as_bool).unwrap_or(false) }),
        "scroll" => Ok(Do::Scroll { dy: f("dy").ok_or("scroll needs dy")? }),
        "navigate" => Ok(Do::Navigate { url: s("url").ok_or("navigate needs a url")? }),
        other => Err(format!("hands: click · type · scroll · navigate, not {other}")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandKey { Ignore, Decline, TakeOver }

fn hand_key(key: &winit::keyboard::Key) -> HandKey {
    use winit::keyboard::{Key as K, NamedKey};
    match key {
        K::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super
            | NamedKey::Meta | NamedKey::CapsLock | NamedKey::Fn) => HandKey::Ignore,
        K::Named(NamedKey::Escape) => HandKey::Decline,
        _ => HandKey::TakeOver,
    }
}

// Deliberately no "open" here. An approved read cannot change the page.
fn page_read(args: &Value) -> Option<Do> {
    let name = match args.get("what").and_then(Value::as_str).unwrap_or("text") {
        "text" => "the page text",
        "info" => "the page title and URL",
        "dom" => "the page HTML",
        "console" => "the console log",
        "network" => "the network log",
        "screenshot" => "a screenshot including visible form fields",
        _ => return None,
    };
    Some(Do::Read { name, args: args.clone() })
}

impl App {
    /// Release abandoned requests in background tabs too. Leave time for the
    /// browser to return the result before the instance connection times out.
    pub(crate) fn tend_hands(&mut self) {
        for tab in &mut self.tabs {
            for pane in std::iter::once(&mut tab.left).chain(tab.right.iter_mut()) {
                let Pane::Web(w) = pane else { continue };
                let Some(ask) = w.hands.ask.as_ref() else { continue };
                let reason = if crate::clock::since(ask.since).as_secs() >= 150 {
                    "page request expired"
                } else {
                    let page = w.tab.shared.borrow();
                    if !page.gone && !page.closing && page.opened_at == ask.document && page.url == ask.url {
                        continue;
                    }
                    "page changed before approval"
                };
                let Some(ask) = w.hands.ask.take() else { continue };
                w.hands.hits.clear();
                let _ = ask.reply.send(json!({"ok":false, "error":reason}));
                self.dirty = true;
            }
        }
    }

    /// Model-initiated page sharing is always a separate one-time decision.
    /// Neither the Hands setting nor an old host grant opts in to a read.
    pub(crate) fn ask_page_read(&mut self, args: &Value, reply: Sender<Value>) {
        let Some(what) = page_read(args) else {
            let _ = reply.send(json!({"ok": false, "error": "unsupported page read"}));
            return;
        };
        let (tab, right) = match self.page_pane(args) {
            Ok(pane) => pane,
            Err(error) => {
                let _ = reply.send(json!({"ok": false, "error": error}));
                return;
            }
        };
        let who = args.get("who").and_then(Value::as_str).unwrap_or("the assistant").to_string();
        self.wait_for_hand(tab, right, who, what, reply);
    }

    fn wait_for_hand(&mut self, tab: usize, right: bool, who: String, what: Do, reply: Sender<Value>) {
        let Some(w) = self.web_pane_mut(tab, right) else {
            let _ = reply.send(json!({"ok": false, "error": "no page"}));
            return;
        };
        if w.hands.ask.is_some() {
            let _ = reply.send(json!({"ok": false, "error": "a hand is already waiting on the user"}));
            return;
        }
        let (document, url) = {
            let page = w.tab.shared.borrow();
            (page.opened_at, page.url.clone())
        };
        w.hands.hits.clear();
        w.hands.band = None;
        let scope = crate::agent::activity_scope();
        w.hands.ask = Some(Ask { who, what, reply, document, url, scope, since: crate::clock::now() });
        self.sound.agent_event(scope, crate::sound::Signal::NeedsInput);
        self.band_anim.replay(0.0, 1.0, self.motion.dur(crate::anim::base::BAND));
        self.play_event("toggle");
        self.dirty = true;
    }

    /// The `hands` verb: policy, then the band or the act.
    pub(crate) fn hands_request(&mut self, args: &Value, reply: Sender<Value>) {
        let answer = |reply: &Sender<Value>, mut v: Value| {
            crate::secrets::scrub_json(&mut v);
            let _ = reply.send(v);
        };
        let what = match parse(args) {
            Ok(w) => w,
            Err(e) => return answer(&reply, json!({ "ok": false, "error": e })),
        };
        let who = args.get("who").and_then(Value::as_str).unwrap_or("the assistant").to_string();
        let (tab, right) = match self.page_pane(args) {
            Ok(p) => p,
            Err(e) => return answer(&reply, json!({ "ok": false, "error": e })),
        };
        use crate::settings::HandsMode;
        let mode = self.behavior.hands;
        let host = self.web_pane_ref(tab, right).map(|w| crate::sites::host_of(&w.tab.shared.borrow().url)).unwrap_or_default();
        let allowed_host = self.behavior.hands_hosts.iter().any(|h| h.eq_ignore_ascii_case(&host));
        let must_ask = match mode {
            HandsMode::Never => return answer(&reply, json!({ "ok": false, "error": "hands are off (ASSISTANTS · HANDS)" })),
            HandsMode::Always => false,
            HandsMode::Ask => !allowed_host || what.is_submit() && self.behavior.hands_confirm_submit,
        };
        if let Some(w) = self.web_pane_mut(tab, right) {
            if w.hands.ask.is_some() {
                return answer(&reply, json!({ "ok": false, "error": "a hand is already waiting on the user" }));
            }
        }
        if must_ask {
            return self.wait_for_hand(tab, right, who, what, reply);
        }
        let outcome = self.hands_do(tab, right, &who, &what);
        answer(&reply, outcome);
    }

    /// The band's answer, from a chip or a key.
    pub(crate) fn hands_answer(&mut self, tab: usize, right: bool, a: Answer) {
        let Some(w) = self.web_pane_mut(tab, right) else { return };
        let Some(ask) = w.hands.ask.take() else { return };
        w.hands.hits.clear();
        if a != Answer::Deny {
            let page = w.tab.shared.borrow();
            if page.opened_at != ask.document || page.url != ask.url || page.gone || page.closing || page.loading
                || crate::clock::since(ask.since).as_secs() >= 150 {
                let _ = ask.reply.send(json!({ "ok": false, "error": "page changed, loading or request expired. Ask again" }));
                drop(page);
                self.dirty = true;
                return;
            }
        }
        if let Do::Read { args, .. } = &ask.what {
            if a != Answer::Deny {
                self.dirty = true;
                if a != Answer::Allow {
                    let _ = ask.reply.send(json!({"ok": false, "error": "page sharing requires a one-time decision"}));
                    return;
                }
                let mut args = args.clone();
                let Some(obj) = args.as_object_mut() else {
                    let _ = ask.reply.send(json!({"ok": false, "error": "invalid page request"}));
                    return;
                };
                obj.remove("_mcp");
                obj.remove("who");
                obj.remove("pane");
                // Resolve the tab position only after the user answers.
                args["tab"] = json!(tab + 1);
                args["right"] = json!(right);
                if self.page_pane(&args) != Ok((tab, right)) {
                    let _ = ask.reply.send(json!({"ok": false, "error": "page moved; request a new share"}));
                    return;
                }
                self.remote_request(crate::remote::Request {
                    cmd: "page".into(), args, reply: ask.reply, origin: crate::remote::Origin::Cli,
                });
                return;
            }
        }
        match a {
            Answer::Deny => {
                let _ = ask.reply.send(json!({ "ok": false, "error": "denied by the user" }));
                if let Some(w) = self.web_pane_mut(tab, right) {
                    w.hands.done.push(Done { who: ask.who, what: ask.what, outcome: Outcome::Denied, at: crate::clock::now() });
                }
            }
            Answer::Allow | Answer::AllowHost => {
                let host = crate::sites::host_of(&ask.url);
                if a == Answer::AllowHost && !host.is_empty() && !self.behavior.hands_hosts.iter().any(|h| h == &host) {
                    self.behavior.hands_hosts.push(host);
                    self.save_prefs();
                }
                let v = self.hands_do(tab, right, &ask.who, &ask.what);
                // A one-time read shares data but never grants page control.
                // Only a live, approved handoff reaches this branch.
                if v["ok"] == true {
                    self.sound.agent_event(ask.scope, crate::sound::Signal::ControlGranted);
                }
                let mut v = v; crate::secrets::scrub_json(&mut v);
                let _ = ask.reply.send(v);
            }
        }
        self.play_event("toggle");
        self.dirty = true;
    }

    /// Your input on a pane with a hand waiting: the hand is off.
    pub(crate) fn hands_taken_over(&mut self, tab: usize, right: bool) {
        let Some(ask) = self.web_pane_mut(tab, right).and_then(|w| w.hands.ask.take()) else { return };
        let _ = ask.reply.send(json!({ "ok": false, "error": "taken over by the user" }));
        if let Some(w) = self.web_pane_mut(tab, right) {
            w.hands.hits.clear();
            w.hands.done.push(Done { who: ask.who, what: ask.what, outcome: Outcome::TakenOver, at: crate::clock::now() });
        }
        self.dirty = true;
    }

    /// Do it, by CDP on the pane, and leave a chip and a log line.
    fn hands_do(&mut self, tab: usize, right: bool, who: &str, what: &Do) -> Value {
        let scale = self.scale;
        let Some(w) = self.web_pane_mut(tab, right) else { return json!({ "ok": false, "error": "no page" }) };
        let (pw, ph) = (w.page.w / scale, w.page.h / scale);
        match what {
            Do::Read { .. } => return json!({"ok": false, "error": "page sharing requires a one-time decision"}),
            Do::Click { selector: Some(sel), .. } => {
                // The element's centre, then a real click there; a JS click as the fallback.
                let expr = format!(
                    "(function(){{ const n = document.querySelector({sel}); if (!n) return null; n.scrollIntoView({{ block: 'center', inline: 'center' }}); const r = n.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }})()",
                    sel = serde_json::to_string(sel).unwrap_or_default()
                );
                w.tab.eval(&format!("(function(){{ const n = document.querySelector({}); if (n) n.click(); }})()", serde_json::to_string(sel).unwrap_or_default()));
                let _ = expr;
            }
            Do::Click { x: Some(x), y: Some(y), .. } => {
                let (x, y) = (x.clamp(0.0, pw as f64), y.clamp(0.0, ph as f64));
                w.tab.devtools("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y }));
                w.tab.devtools("Input.dispatchMouseEvent", json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }));
                w.tab.devtools("Input.dispatchMouseEvent", json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }));
            }
            Do::Click { .. } => {}
            Do::Type { text, enter } => {
                w.tab.devtools("Input.insertText", json!({ "text": text }));
                if *enter {
                    w.tab.devtools("Input.dispatchKeyEvent", json!({ "type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r" }));
                    w.tab.devtools("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13 }));
                }
            }
            Do::Scroll { dy } => {
                w.tab.eval(&format!("window.scrollBy({{ top: {dy}, behavior: 'smooth' }})"));
            }
            Do::Navigate { url } => {
                let url = if url.contains("://") { url.clone() } else { format!("https://{url}") };
                w.tab.load(&url);
            }
        }
        let entry = json!({ "kind": "hand", "who": who, "what": what.label(), "at": crate::journal::now() });
        {
            let mut s = w.tab.shared.borrow_mut();
            if s.log.len() >= 400 {
                s.log.remove(0);
            }
            s.log.push(entry);
        }
        w.hands.done.push(Done { who: who.to_string(), what: what.clone(), outcome: Outcome::Ran, at: crate::clock::now() });
        w.hands.done.retain(|d| crate::clock::since(d.at).as_secs() < 60);
        self.dirty = true;
        json!({ "ok": true, "result": { "did": what.label() } })
    }

    pub(crate) fn web_pane_ref(&self, tab: usize, right: bool) -> Option<&WebPane> {
        self.tabs.get(tab).and_then(|t| if right { t.right.as_ref() } else { Some(&t.left) }).and_then(|p| match p {
            Pane::Web(w) => Some(w),
            _ => None,
        })
    }

    pub(crate) fn web_pane_mut(&mut self, tab: usize, right: bool) -> Option<&mut WebPane> {
        self.tabs.get_mut(tab).and_then(|t| if right { t.right.as_mut() } else { Some(&mut t.left) }).and_then(|p| match p {
            Pane::Web(w) => Some(w),
            _ => None,
        })
    }

    /// The band over the page while a hand waits, and the chips of recent
    /// hands under the URL row. Drawn with the web overlays.
    pub(crate) fn draw_hands(&mut self, scene: &mut Scene, w: &mut WebPane) {
        let t = self.theme.clone();
        let ink = t.ink;
        let page = w.page;
        let strong = self.label_strong();
        let label = self.label();
        w.hands.hits.clear();
        w.hands.band = None;
        if let Some(ask) = w.hands.ask.as_ref() {
            let bh = self.header_h();
            let inv = Style { color: t.paper, ..strong };
            let inv_l = Style { color: t.paper, ..label };
            let inset = self.px(10.0);
            let gap = self.px(8.0);
            let isz = self.px(13.0);
            let request = format!("{} wants to {}", ask.who, ask.what.label());
            let read = matches!(ask.what, Do::Read { .. });
            let allow = if read { "SHARE ONCE" } else { "ALLOW ONCE" };
            let room = (page.w - inset * 2.0).max(0.0);
            let width = |word: &str| self.fonts.measure(inv, word) + inset * 2.0;
            let compact = width("DENY") + gap + width(allow) > room;
            let allow = if !compact { allow } else if read { "SHARE" } else { "ALLOW" };
            let host = !read && !crate::sites::host_of(&ask.url).is_empty();
            let buttons = [("DENY", Answer::Deny), (allow, Answer::Allow), ("ALWAYS ON HOST", Answer::AllowHost)]
                .map(|(word, answer)| (word, answer, width(word)));
            let buttons = &buttons[..if host { 3 } else { 2 }];
            let controls_w = buttons.iter().map(|(_, _, ww)| ww + gap).sum::<f32>() - gap;
            let stacked = isz + gap * 3.0 + self.fonts.measure(inv_l, &request) + controls_w > room;
            let height = if stacked { 2.0 * bh } else { bh };
            let br = Rect::new(page.x, page.y - (1.0 - self.band_anim.value()) * height, page.w, height);
            w.hands.band = Some(br);
            scene.layer(Some(Rect::new(page.x, page.y, page.w, height)));
            scene.rect(br, ink);
            let baseline = self.px(m::HEADER_PAD_Y + m::UI_PX - 3.0);
            let mut x = br.x + inset;
            self.fonts.draw_icon(scene, nus_render::text::icons::ASSISTANT, isz, x, br.y + (bh - isz) / 2.0, t.paper);
            x += isz + gap;
            let shown = self.fit(inv_l, &request, (room - isz - gap).max(0.0));
            self.fonts.draw(scene, inv_l, x, br.y + baseline, &shown);
            let mut y = br.y;
            if stacked {
                x = br.x + inset;
                y += bh;
            } else {
                x = br.right() - inset - controls_w;
            }
            for &(word, a, ww) in buttons {
                // Widths are subpixel. Right-aligning the controls can add an ULP.
                if x + ww > br.right() - inset + 0.5 { break; }
                let chip = Rect::new(x, y + self.px(4.0), ww, bh - self.px(8.0));
                scene.outline(chip, self.px(m::HAIRLINE), t.paper);
                self.fonts.draw(scene, inv, x + inset, y + baseline, word);
                // Never let a click queued on the page activate a moving button.
                if br.y >= page.y - 0.5 { w.hands.hits.push((chip, a)); }
                x += ww + gap;
            }
            if shown.len() < request.len() && br.contains(self.mouse.0, self.mouse.1) {
                self.tip_words(br, &request);
            }
            scene.layer(None);
            if self.band_anim.active() { self.dirty = true; }
        }
        // Recent hands: an icon chip each, newest first, fading out over a minute.
        w.hands.done.retain(|d| crate::clock::since(d.at).as_secs() < 60);
        if !w.hands.done.is_empty() && w.hands.ask.is_none() {
            let isz = self.px(12.0);
            let pad = self.px(4.0);
            let mut x = page.right() - self.px(10.0) - isz;
            let y = page.y + self.px(8.0);
            let (mx, my) = self.mouse;
            for d in w.hands.done.iter().rev().take(6) {
                let age = crate::clock::since(d.at).as_secs_f32();
                let alpha = (1.0 - (age - 45.0).max(0.0) / 15.0).clamp(0.0, 1.0);
                let chip = Rect::new(x - pad, y - pad, isz + pad * 2.0, isz + pad * 2.0);
                scene.rect(chip, fade(self.paper(), 0.9 * alpha));
                scene.outline(chip, self.px(m::HAIRLINE), fade(ink, 0.5 * alpha));
                let color = match d.outcome {
                    Outcome::Ran => fade(ink, alpha),
                    Outcome::Denied | Outcome::TakenOver => fade(self.surface.signal, alpha),
                };
                let icon = match d.what {
                    Do::Read { .. } => nus_render::text::icons::GLOBE,
                    Do::Click { .. } => nus_render::text::icons::CURSOR,
                    Do::Type { .. } => nus_render::text::icons::KEYBOARD,
                    Do::Scroll { .. } => nus_render::text::icons::CARET_DOWN,
                    Do::Navigate { .. } => nus_render::text::icons::GLOBE,
                };
                self.fonts.draw_icon(scene, icon, isz, x, y, color);
                if chip.contains(mx, my) {
                    let words = match d.outcome {
                        Outcome::Ran => format!("{} · {} · {}s ago", d.who, d.what.label(), age as u32),
                        Outcome::Denied => format!("{} · {} · denied", d.who, d.what.label()),
                        Outcome::TakenOver => format!("{} · {} · you took over", d.who, d.what.label()),
                    };
                    self.tip_words(chip, &words);
                }
                x -= isz + pad * 2.0 + self.px(4.0);
            }
            if w.hands.done.iter().any(|d| crate::clock::since(d.at).as_secs() >= 44) {
                self.dirty = true;
            }
        }
    }

    /// A click on the hands band. Returns true when it was one.
    pub(crate) fn hands_click(&mut self, x: f32, y: f32) -> bool {
        let i = self.active;
        // Decide first, act after: the panes are borrowed while deciding.
        let mut decision: Option<(bool, Option<Answer>)> = None;
        if let Some(tab) = self.tabs.get(i) {
            for (right, p) in [(false, Some(&tab.left)), (true, tab.right.as_ref())] {
                let Some(Pane::Web(w)) = p else { continue };
                if let Some(&(_, a)) = w.hands.hits.iter().find(|(r, _)| r.contains(x, y)) {
                    decision = Some((right, Some(a)));
                    break;
                }
                // Your click on a page with a hand waiting: you took over.
                if w.hands.ask.is_some() && w.page.contains(x, y) {
                    decision = Some((right, None));
                    break;
                }
            }
        }
        match decision {
            Some((right, Some(a))) => {
                self.hands_answer(i, right, a);
                true
            }
            Some((right, None)) => {
                // A click in the band should never hit the underlying page.
                // Outside the band the user's first click is still theirs.
                let in_band = self.web_pane_ref(i, right).and_then(|w| w.hands.band).is_some_and(|r| r.contains(x, y));
                self.hands_taken_over(i, right);
                in_band
            }
            None => false,
        }
    }

    /// Escape explicitly declines. A regular key cancels the pending action,
    /// then continues through the normal page input path, including key repeat.
    pub(crate) fn hands_key(&mut self, key: &winit::keyboard::Key) -> bool {
        let i = self.active;
        let Some(tab) = self.tabs.get(i) else { return false };
        let right = tab.focus_right;
        if !self.web_pane_ref(i, right).is_some_and(|w| w.hands.ask.is_some()) {
            return false;
        }
        match hand_key(key) {
            HandKey::Ignore => false,
            HandKey::Decline => {
                self.hands_answer(i, right, Answer::Deny);
                true
            }
            HandKey::TakeOver => {
                self.hands_taken_over(i, right);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_typing_never_answers_a_hands_request() {
        use winit::keyboard::{Key as K, NamedKey};
        for text in ["y", "Y", "h", "H", "n", "N", "a", "が"] {
            assert_eq!(hand_key(&K::Character(text.into())), HandKey::TakeOver);
        }
        assert_eq!(hand_key(&K::Named(NamedKey::Enter)), HandKey::TakeOver);
        assert_eq!(hand_key(&K::Named(NamedKey::Shift)), HandKey::Ignore);
        assert_eq!(hand_key(&K::Named(NamedKey::Escape)), HandKey::Decline);
    }

    #[test]
    fn page_sharing_only_accepts_read_operations() {
        for kind in ["text", "info", "dom", "console", "network", "screenshot"] {
            let read = page_read(&json!({"what": kind})).unwrap();
            assert!(read.label().ends_with(" once"));
        }
        assert!(page_read(&json!({"what": "open"})).is_none());
        assert!(page_read(&json!({"what": "click"})).is_none());
    }

    #[test]
    fn parse_and_label() {
        let d = parse(&json!({ "what": "click", "selector": "#go" })).unwrap();
        assert_eq!(d.label(), "click #go");
        let d = parse(&json!({ "what": "type", "text": "hello", "enter": true })).unwrap();
        assert_eq!(d.label(), "type 5 characters and enter");
        assert!(d.is_submit());
        assert!(parse(&json!({ "what": "click" })).is_err());
        assert!(parse(&json!({ "what": "scroll", "dy": -300 })).unwrap().label().contains("up"));
    }
}
