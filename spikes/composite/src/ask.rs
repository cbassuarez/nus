//! One-shot questions, explicit context review, and handoff to a separate task.
//! A panel belongs to one terminal. Submission snapshots outlive focus changes.
//! Local providers, saved commands and compatible endpoints share one path.
mod beside;
mod picker;
mod request;
pub(crate) use request::exchange;
use beside::{Delivery, Destination, Preview};

use crate::app::{IconMotion, Caps, App, Pane, TermPane};
use nus_render::theme::metric as m;
use nus_render::{Rect, Scene, Style};
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;

pub const PANEL_W: f32 = 340.0;

/// How long a RUN stays armed on an answer the web had a hand in.
const ARM_FOR: std::time::Duration = std::time::Duration::from_secs(6);

/// Does this RUN need a second press? Answers the web had a hand in are
/// armed by the first press and run by the second, so a command a page
/// talked the assistant into proposing cannot be run by one stray click.
/// Nothing here runs on its own: a RUN is always a press, never a reply.
pub fn needs_a_second_press(web: bool, armed: Option<(usize, usize, Instant)>, ti: usize, bi: usize) -> bool {
    if !web {
        return false;
    }
    !armed.is_some_and(|(a, b, at)| a == ti && b == bi && crate::clock::since(at) < ARM_FOR)
}

/// May this block be given its own Enter? Only a single line. Anything
/// longer is pasted for reading, because the newlines inside it would
/// otherwise run every line in turn from one press.
pub fn may_run_on_its_own(text: &str) -> bool {
    !text.trim_end().contains('\n')
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Prose(String),
    Code { lang: String, text: String },
}

#[derive(Clone, Debug)]
pub struct Turn {
    pub q: String,
    pub blocks: Vec<Block>,
    pub error: Option<String>,
    /// The answer was built with page or tab context: a stranger's words
    /// were in the prompt. RUN asks twice on these.
    pub web: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AskHit {
    ReviewSecrets,
    Stop,
    Send,
    Review,
    Work,
    Terminal,
    Confirm,
    Back,
    OpenWork,
    Connections,
    Field,
    Close,
    Insert(usize, usize),
    Run(usize, usize),
    Copy(usize, usize),
    /// A context chip: toggles what goes along.
    Ctx(crate::askctx::Ctx),
    /// A skill chip: its prompt, sent with its context.
    Skill(usize),
    /// REMEMBER on a turn: the answer's first line goes to memory.
    Remember(usize),
    Backend,
    SelectBackend(usize),
    CancelBackend,
}

struct RedactionReview { prompt:String, preview:String, backend:Backend, cwd:String, findings:usize }
pub(crate) struct Submission {
    destination: Destination,
    review: bool,
    cwd: String,
    question: String,
    context: crate::askctx::Gathered,
    page: Option<crate::askctx::PageRequest>,
    skill: Option<String>,
}

pub struct Ask {
    chooser: Option<picker::Chooser>,
    preview: Option<Preview>,
    redaction_review: Option<RedactionReview>,
    pub input: String,
    input_edit: InputEdit,
    pub focus: bool,
    pub turns: Vec<Turn>,
    pending: Option<request::Pending>,
    pub scroll: f32,
    pub hits: Vec<(Rect, AskHit)>,
    pub rect: Rect,
    /// Copied block, for the moment's CHIP feedback.
    pub copied: Option<(usize, usize, Instant)>,
    /// A RUN on a web-touched answer, waiting for the second press:
    /// `(turn, block, when)`. It lapses on its own after a few seconds.
    pub armed: Option<(usize, usize, Instant)>,
    /// What goes along with a question.
    pub ctx: Vec<crate::askctx::Ctx>,
    /// Owned by the originating terminal, even while focus moves elsewhere.
    pub(crate) gathering: Option<Submission>,
    /// Turns that went to memory.
    pub remembered: Vec<usize>,
    /// This ask wants an art: the reply's ```luau block lands in profile/art.
    pub art: bool,
    /// Words as they come, while the answer is still being written.
    pub stream: Option<Receiver<String>>,
    pub partial: String,
}

impl Ask {
    pub fn new() -> Ask {
        Ask::with_ctx(vec![crate::askctx::Ctx::Shell, crate::askctx::Ctx::Block])
    }

    /// A panel with the settings' default chips.
    pub fn from_keys(keys: &[String]) -> Ask {
        let ctx: Vec<crate::askctx::Ctx> = crate::askctx::Ctx::ALL.iter().copied().filter(|c| !c.needs_consent() && keys.iter().any(|k| k == c.key())).collect();
        Ask::with_ctx(ctx)
    }

    pub fn with_ctx(ctx: Vec<crate::askctx::Ctx>) -> Ask {
        Ask { chooser:None, preview:None, redaction_review:None, input: String::new(), input_edit: InputEdit::default(), focus: true, turns: Vec::new(), pending: None, scroll: 0.0, hits: Vec::new(), rect: Rect::new(0.0, 0.0, 0.0, 0.0), copied: None, armed: None, ctx, gathering: None, remembered: Vec::new(), art: false, stream: None, partial: String::new() }
    }

    /// Start the next draft at its end, without retaining prior turns in undo.
    pub(crate) fn reset_input_cursor(&mut self) {
        self.input_edit = InputEdit::default();
    }

    fn wheel_at(&mut self, x: f32, y: f32, dy: f32) -> bool {
        if !self.rect.contains(x, y) { return false; }
        self.scroll = (self.scroll - dy).max(0.0);
        true
    }

    fn accepts_text(&self) -> bool {
        self.focus && self.preview.is_none() && self.chooser.is_none() && self.gathering.is_none()
    }

    fn commit_text(&mut self, text: &str) {
        use winit::keyboard::{Key, ModifiersState, NativeKeyCode, PhysicalKey};
        if !self.accepts_text() || text.is_empty() || text.chars().any(char::is_control) { return; }
        let event = crate::app::KeyIn {
            physical_key: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
            logical_key: Key::Character(text.into()),
            text: Some(text.into()),
            state: winit::event::ElementState::Pressed,
            repeat: false,
        };
        self.input_edit.typing = false;
        self.input_edit.edit(&mut self.input, &event, ModifiersState::empty());
        self.input_edit.typing = false;
    }
}

/// Marked text belongs to a particular focused pane, outside the draft. It
/// must not become part of a prompt until the input method commits it.
pub(crate) struct Composition {
    pane: String,
    marked: String,
}

/// Geometry and undo live on the terminal's draft, never on the window.
#[derive(Default)]
struct InputEdit {
    cursor: crate::field::Cursor,
    undo: Vec<(String, crate::field::Cursor)>,
    redo: Vec<(String, crate::field::Cursor)>,
    typing: bool,
    clicked: Option<(Instant, usize, u8)>,
    dragging: bool,
    offset: f32,
    origin: f32,
    stops: Vec<f32>,
}

impl InputEdit {
    fn edit(&mut self, line: &mut String, key: &crate::app::KeyIn, mods: winit::keyboard::ModifiersState) -> bool {
        use winit::keyboard::Key;
        let command = crate::field::command(mods);
        let chord = |letter: &str| command && matches!(&key.logical_key, Key::Character(c) if c.eq_ignore_ascii_case(letter));
        let undo = chord("z") && !mods.shift_key();
        let redo = (chord("z") && mods.shift_key()) || (!cfg!(target_os = "macos") && chord("y"));
        self.dragging = false;
        self.clicked = None;
        if undo || redo {
            let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
            if let Some((text, cur)) = from.pop() {
                to.push((std::mem::replace(line, text), std::mem::replace(&mut self.cursor, cur)));
            }
            self.typing = false;
            return true;
        }
        let before = (line.clone(), self.cursor);
        let took = crate::field::edit_at_with(line, &mut self.cursor, key, mods, 4000, crate::field::Words::Url);
        if took.changed() && *line != before.0 {
            // Group consecutive characters into one undo step per word.
            let typing = !command && key.text.as_deref().is_some_and(|s| !s.is_empty() && s.chars().all(char::is_alphanumeric));
            if !typing || !self.typing {
                if self.undo.len() >= 48 { self.undo.remove(0); }
                self.undo.push(before);
            }
            self.redo.clear();
            self.typing = typing;
        } else {
            self.typing = false;
        }
        took.taken()
    }

    fn display<'a>(&self, line: &'a str, marked: &str) -> (std::borrow::Cow<'a, str>, usize, Option<usize>) {
        let at = self.cursor.at(line);
        if marked.is_empty() { return (std::borrow::Cow::Borrowed(line), at, None); }
        let (a, b) = self.cursor.range(line).unwrap_or((at, at));
        let mut shown = line.to_owned();
        shown.replace_range(crate::field::byte_at(line, a)..crate::field::byte_at(line, b), marked);
        (std::borrow::Cow::Owned(shown), a + marked.chars().count(), Some(a))
    }

    // Use the same shaped glyph advances to scroll, draw and hit-test.
    fn layout(&mut self, stops: Vec<f32>, at: usize, x: f32, room: f32) -> f32 {
        self.stops = stops;
        let width = self.stops.last().copied().unwrap_or(0.0);
        let caret = self.stops.get(at).copied().unwrap_or(width);
        let room = room.max(0.0);
        self.offset = self.offset.min(caret).min((width - room).max(0.0)).max(caret - room);
        self.origin = x - self.offset;
        self.origin + caret
    }

    fn index(&self, x: f32) -> usize {
        self.stops.windows(2).take_while(|ab| (ab[0] + ab[1]) * 0.5 < x - self.origin).count()
    }

    fn click(&mut self, line: &str, x: f32, extend: bool) {
        let at = self.index(x);
        let now = crate::clock::now();
        let n = match self.clicked {
            Some((time, prev, n)) if !extend && at == prev && now.saturating_duration_since(time).as_millis() < 450 => n % 3 + 1,
            _ => 1,
        };
        self.clicked = Some((now, at, n));
        self.dragging = n == 1;
        self.typing = false;
        match n {
            2 => self.cursor.select_word_by(line, at, crate::field::Words::Url),
            3 => self.cursor.select_all(line),
            _ => self.cursor.move_to(line, at, extend),
        }
    }
}

/// A backend: its name and how to run a prompt through it.
#[derive(Clone, Debug, PartialEq)]
pub struct Backend {
    pub name: String,
    pub how: String,
    program: Option<std::path::PathBuf>,
    model: String,
    connection: Option<crate::connections::Connection>,
}

fn on_path(bin: &str) -> bool { crate::assistants::resolve(bin, "").is_some() }

fn copilot_installed() -> bool {
    if on_path("copilot") {
        return true;
    }
    let base = std::env::var("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_default();
    base.join("GitHub CLI").join("copilot").exists()
}

/// Assistants you declare, ahead of the ones found on PATH: one object
/// per line of `profile/assistants.json`'s array — `{"name": "local",
/// "command": "llm -m qwen"}` — the prompt on its stdin, the answer on
/// its stdout. A local model, a wrapper, a script: anything that reads
/// and writes text. The name shows in the panel's head.
pub fn declared() -> Vec<Backend> {
    crate::connections::asks().into_iter().map(|c| Backend {
        name: c.id(), how: if c.url.is_empty() { c.command.clone() } else { c.url.clone() },
        model: c.model.clone(), program: None, connection: Some(c),
    }).collect()
}

impl Backend {
    fn automatic(&self) -> bool {
        self.connection.as_ref().is_none_or(|c| c.legacy)
    }

    fn display(&self) -> String {
        let name = self.connection.as_ref().map_or(self.name.as_str(), |c| &c.name);
        if self.model.is_empty() { name.to_owned() } else { format!("{name} · {}", self.model) }
    }
}

/// Honor an explicit backend selection. Only the automatic choice may use
/// the first discovered backend; missing selections must fail visibly.
pub fn chosen(name: &str) -> Option<Backend> {
    choose(name, backends())
}

fn choose(name: &str, all: Vec<Backend>) -> Option<Backend> {
    if name.is_empty() { all.into_iter().find(Backend::automatic) } else { all.into_iter().find(|b| b.name == name) }
}

pub fn is_local(b: &Backend) -> bool {
    if let Some(c) = &b.connection { return c.local(); }
    if b.name != "ollama" || b.model.contains("cloud") { return false; }
    std::env::var("OLLAMA_HOST").map(|host| {
        let url = if host.contains("://") {host} else {format!("http://{host}")};
        url::Url::parse(&url).ok().and_then(|u| u.host().map(|h| match h {
            url::Host::Domain(d) => d == "localhost",
            url::Host::Ipv4(ip) => ip.is_loopback(),
            url::Host::Ipv6(ip) => ip.is_loopback(),
        })).unwrap_or(false)
    }).unwrap_or(true)
}

/// One question, answered whole, with no context but the machine's: what
/// the phone's page asks. The backend is the settings' choice.
pub fn answer(q: &str) -> Result<String, String> {
    let name = crate::prefs::Prefs::load().behavior.map(|b| b.ask_backend).unwrap_or_default();
    let backend = chosen(&name).ok_or_else(|| "no assistant on this machine".to_string())?;
    let prompt = format!("You are the assistant inside nus, a terminal that is also a browser, answering from a phone: short, plain, at most one fenced code block.
Question: {q}
");
    run(&backend, &prompt, None, None)
}

/// The backends this machine has, best first.
pub fn backends() -> Vec<Backend> {
    let config = crate::prefs::Prefs::load().behavior.map(|b|b.assistants).unwrap_or_default();
    backends_for(&config)
}

// Resolve a command and its model together. Neither a page reply nor a
// subsequent redaction review should re-read the user's provider settings.
fn backends_for(config: &crate::assistants::Config) -> Vec<Backend> {
    use crate::assistants::{resolve, BINS};
    let mut v = declared();
    if let Ok(cmd) = std::env::var("NUS_ASK_CMD") {
        v.push(Backend { connection: None, name: "custom".into(), how: cmd, program: None, model: String::new() });
    }
    let provider = |i: usize, how: String| {
        let p = &config.providers[i];
        Some(Backend {
            connection: None, name: BINS[i].into(), how, program: Some(resolve(BINS[i], &p.executable)?), model: p.model.clone(),
        })
    };
    v.extend(provider(0, "claude -p --output-format text".into()));
    v.extend(provider(1, "codex exec -".into()));
    if let Some(gh) = resolve("gh", "").filter(|_| copilot_installed()) {
        v.push(Backend { connection: None, name: "copilot".into(), how: "gh copilot -p".into(), program: Some(gh), model: String::new() });
    }
    let model = &config.providers[2].model;
    v.extend(provider(2, format!("ollama run {}", if model.is_empty() {"<choose model>"} else {model})));
    if let Some(curl) = resolve("curl", "").filter(|_| std::env::var("ANTHROPIC_API_KEY").is_ok_and(|k| !k.is_empty())) {
        v.push(Backend { connection: None, name: "anthropic api".into(), how: "curl · claude-sonnet-5".into(), program: Some(curl), model: "claude-sonnet-5".into() });
    }
    v
}

fn no_window(c: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
}

/// Run one prompt through a backend, blocking; called on a worker thread.
/// With `stream`, each line of the answer is sent as it arrives.
fn run(backend: &Backend, prompt: &str, stream: Option<std::sync::mpsc::Sender<String>>, cwd: Option<&str>) -> Result<String, String> {
    run_reviewed(backend,prompt,stream,cwd,false,&std::sync::atomic::AtomicBool::new(false))
}
fn run_reviewed(backend: &Backend, prompt: &str, stream: Option<std::sync::mpsc::Sender<String>>, cwd: Option<&str>,allow_original:bool,stop:&std::sync::atomic::AtomicBool) -> Result<String, String> {
    // A final boundary shared by every provider, including custom commands
    // and the direct API. Scan complete payloads before bytes leave nus.
    let sanitized=if allow_original {crate::secrets::Scrubbed{text:prompt.into(),findings:0}}else{crate::secrets::scrub(prompt)};
    let prompt=sanitized.text.as_str();
    let program = || backend.program.as_deref().ok_or_else(|| format!("{} is unavailable. Check Assistants settings.", backend.name));
    if let Some(c) = backend.connection.as_ref().filter(|c| c.kind == crate::connections::Kind::Endpoint) {
        return crate::connections::complete(c, prompt, stop);
    }
    let mut c = match backend.name.as_str() {
        n if n.starts_with("declared:") => {
            let mut c = if cfg!(windows) { nus_compat::command("cmd") } else { nus_compat::command("sh") };
            c.args(if cfg!(windows) { vec!["/C", &backend.how] } else { vec!["-c", &backend.how] });
            c
        }
        "custom" => {
            let mut c = if cfg!(windows) { nus_compat::command("cmd") } else { nus_compat::command("sh") };
            c.args(if cfg!(windows) { vec!["/C", &backend.how] } else { vec!["-c", &backend.how] });
            c
        }
        "claude" => {
            let mut c = nus_compat::command(program()?);
            c.args(["-p", "--output-format", "text", "--tools", "", "--disallowedTools", "mcp__*"]);
            if !backend.model.is_empty() {c.args(["--model", &backend.model]);}
            c
        }
        "codex" => {
            let mut c = nus_compat::command(program()?);
            c.args(["exec", "--sandbox", "read-only", "--skip-git-repo-check", "-"]);
            if !backend.model.is_empty() {c.args(["--model", &backend.model]);}
            c
        }
        "copilot" => {
            let mut c = nus_compat::command(program()?);
            c.args(["copilot", "-p", prompt]);
            c
        }
        "ollama" => {
            if backend.model.is_empty() {return Err("Choose an Ollama model in Assistants settings.".into());}
            let mut c = nus_compat::command(program()?);
            c.args(["run", &backend.model]);
            c
        }
        "anthropic api" => {
            let key = std::env::var("ANTHROPIC_API_KEY").unwrap_or_default();
            let body = serde_json::json!({
                "model": backend.model,
                "max_tokens": 700,
                "messages": [{ "role": "user", "content": prompt }]
            })
            .to_string();
            let mut c = nus_compat::command(program()?);
            // The credential and payload travel through a pipe, never argv or a file.
            c.args(["--disable", "--silent", "--show-error", "--max-time", "110", "--proto", "=https", "--config", "-"]);
            let quote=|s:&str| serde_json::to_string(s).unwrap();
            let config=format!("url = \"https://api.anthropic.com/v1/messages\"\nheader = \"content-type: application/json\"\nheader = \"anthropic-version: 2023-06-01\"\nheader = {}\ndata-binary = {}\n",quote(&format!("x-api-key: {key}")),quote(&body));
            let text = exchange(&mut c, &config, None, stop, true)?;
            let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| crate::surface::first_line(text.trim()))?;
            if let Some(e) = v.get("error") {
                return Err(e.get("message").and_then(|m| m.as_str()).unwrap_or("api error").to_string());
            }
            let answer: String = v.get("content").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n")).unwrap_or_default();
            return Ok(answer);
        }
        _ => return Err("no backend".into()),
    };
    if let Some(cwd) = cwd.filter(|p| std::path::Path::new(p).is_dir()) { c.current_dir(cwd); }
    let text = exchange(&mut c, prompt, stream, stop, false)?;
    Ok(text.trim().to_owned())
}

/// Prose wrapped paragraph by paragraph: a newline in the text is a
/// paragraph break, never a glyph.
fn wrap_paragraphs(fonts: &nus_render::FontSystem, style: Style, text: &str, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for (i, para) in text.split('\n').enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        out.extend(crate::reader::wrap(fonts, style, para, width));
    }
    out
}

/// Markdown into blocks: fenced code, and the prose between.
pub fn parse(md: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut prose = String::new();
    let mut code: Option<(String, String)> = None;
    for line in md.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("```") {
            match code.take() {
                Some((lang, text)) => out.push(Block::Code { lang, text: text.trim_end().to_string() }),
                None => {
                    if !prose.trim().is_empty() {
                        out.push(Block::Prose(prose.trim().to_string()));
                    }
                    prose.clear();
                    code = Some((rest.trim().to_string(), String::new()));
                }
            }
            continue;
        }
        match code.as_mut() {
            Some((_, text)) => {
                text.push_str(line);
                text.push('\n');
            }
            None => {
                let l = t.trim_start_matches(['#', '*', '-', ' ']).trim();
                if l.is_empty() {
                    if !prose.ends_with('\n') && !prose.is_empty() {
                        prose.push('\n');
                    }
                } else {
                    if !prose.is_empty() && !prose.ends_with('\n') {
                        prose.push(' ');
                    }
                    prose.push_str(l);
                }
            }
        }
    }
    if let Some((lang, text)) = code.take() {
        out.push(Block::Code { lang, text: text.trim_end().to_string() });
    }
    if !prose.trim().is_empty() {
        out.push(Block::Prose(prose.trim().to_string()));
    }
    // Inline code alone on a line reads as a command too.
    out.into_iter()
        .map(|b| match b {
            Block::Prose(p) if p.starts_with('`') && p.ends_with('`') && p.len() > 2 && !p[1..p.len() - 1].contains('`') => Block::Code { lang: String::new(), text: p[1..p.len() - 1].to_string() },
            b => b,
        })
        .collect()
}

impl App {
    pub(crate) fn ask_open(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|tab| std::iter::once(&tab.left).chain(tab.right.as_ref()).any(|p| matches!(p, Pane::Term(t) if t.ask.is_some())))
    }
    fn review_ask_secrets(&mut self){
        let Some(review)=self.ask_term().and_then(|t|t.ask.as_mut()).and_then(|a|if a.pending.is_none() && a.gathering.is_none(){a.redaction_review.take()}else{None})else{return;};
        let preview:String=review.preview.chars().take(10000).collect();
        let answer=rfd::MessageDialog::new().set_title("Review redacted assistant context")
            .set_description(format!("{} suspected secrets were replaced before sending to {}.\n\nRedacted payload:\n{}\n\nSend the ORIGINAL payload once? This sends the hidden values to this provider. The exception applies only to this payload; future requests remain protected.",review.findings,review.backend.name,preview))
            .set_buttons(rfd::MessageButtons::YesNo).show();
        if answer!=rfd::MessageDialogResult::Yes{if let Some(a)=self.ask_term().and_then(|t|t.ask.as_mut()){a.redaction_review=Some(review);}return;}
        if let Some(a)=self.ask_term().and_then(|t|t.ask.as_mut()){
            a.turns.push(Turn{q:"Resent original context with your one-time approval".into(),blocks:Vec::new(),error:None,web:true});
            a.start_request(review.backend, review.prompt, review.cwd, true);
        }self.dirty=true;
    }
    /// The shell the panel belongs to: the focused terminal.
    pub(crate) fn ask_term(&mut self) -> Option<&mut TermPane> {
        let tab = self.tabs.get_mut(self.active)?;
        match tab.focused() {
            Pane::Term(t) => Some(t),
            _ => None,
        }
    }

    /// Ctrl+Shift+?: open the panel (and focus its field), or close it.
    pub(crate) fn toggle_ask(&mut self) {
        if crate::private::enabled() { self.notice(nus_render::text::icons::EYE_SLASH, "Not In Incognito", "assistants work in regular nus windows"); return; }
        self.close_settings();
        // The header is available while a page or editor has focus too.
        // Use this tab's shell, or make one beside a lone surface.
        let Some(tab) = self.tabs.get(self.active) else { return };
        let shell = if matches!(tab.focused_ref(), Pane::Term(_)) { Some(tab.focus_right && tab.right.is_some()) }
            else if matches!(tab.left, Pane::Term(_)) { Some(false) }
            else if matches!(tab.right, Some(Pane::Term(_))) { Some(true) } else { None };
        if let Some(right) = shell {
            self.tabs[self.active].focus_right = right;
            self.tabs[self.active].solo = false;
        } else if tab.right.is_none() {
            let id = tab.id;
            self.direct(crate::director::Op::SplitShell { tab: id });
        } else {
            self.new_tab(self.behavior.default_profile);
        }
        let keys = self.behavior.ask_ctx.clone();
        let Some(t) = self.ask_term() else { return };
        if t.ask.is_some() {
            t.ask = None;
        } else {
            t.ask = Some(Ask::from_keys(&keys));
        }
        self.play_event("toggle");
        self.layout();
        self.dirty = true;
    }

    /// Never borrow a person's unsent text, browser consent or focus for a CLI request.
    pub(crate) fn ask_from_remote(&mut self, q: &str, uid: Option<&str>) -> Result<(), String> {
        let q = q.trim();
        if q.is_empty() { return Err("Enter a question.".into()); }
        let (index, right) = match uid {
            Some(id) => self.pane_by_uid(id).ok_or("The requesting terminal closed.")?,
            None => (self.active, self.tabs.get(self.active).is_some_and(|t| t.focus_right && t.right.is_some())),
        };
        let tab = self.tabs.get(index).ok_or("No terminal selected.")?;
        let pane = if right { tab.right.as_ref() } else { Some(&tab.left) };
        let Some(Pane::Term(term)) = pane else { return Err("Ask needs a terminal.".into()); };
        if term.ask.as_ref().is_some_and(Ask::in_use) {
            return Err("Ask is busy or has an unsent draft. Finish it first.".into());
        }
        let backend = self.submission_backend()?;
        let cwd = term.cwd.clone().or_else(|| self.workspace.as_ref().map(|p| p.display().to_string())).unwrap_or_else(|| ".".into());
        let keys = &self.behavior.ask_ctx;
        let ctx = [crate::askctx::Ctx::Shell, crate::askctx::Ctx::Block].into_iter()
            .filter(|c| keys.iter().any(|k| k == c.key())).collect::<Vec<_>>();
        let context = self.gather_at(index, right, &ctx);
        let tab = &mut self.tabs[index];
        let pane = if right { tab.right.as_mut() } else { Some(&mut tab.left) };
        let Some(Pane::Term(term)) = pane else { return Err("The terminal closed.".into()); };
        let ask = term.ask.get_or_insert_with(|| {
            let mut a = Ask::from_keys(keys);
            a.focus = false;
            a
        });
        ask.turns.push(Turn { q: q.into(), blocks: vec![], error: None, web: false });
        ask.redaction_review = None;
        ask.gathering = Some(Submission { destination: Destination::Answer(backend), review: false,
            cwd, question: q.into(), context, page: None, skill: None });
        self.layout();
        self.dirty = true;
        Ok(())
    }

    /// Send the field: the prompt gets the shell, OS, cwd and the last
    /// command's tail; a worker runs the backend.
    pub(crate) fn ask_send(&mut self) {
        self.ask_send_with(None);
    }

    /// Send a task of nus's own — the panel shows `shown` as the turn, the
    /// assistant gets `task` in full, with no context gathered. What comes
    /// back is handled like any answer, plus whatever `Ask::art` asks.
    pub(crate) fn ask_send_task(&mut self, shown: &str, task: &str) -> bool {
        let backend = self.submission_backend();
        let cwd = self.assistant_folder();
        let gathered = self.gather_context(&[]);
        let Some(t) = self.ask_term() else { return false };
        if t.ask.is_none() {
            t.ask = Some(Ask::from_keys(&[]));
        }
        let Some(ask) = t.ask.as_mut() else { return false };
        if ask.in_use() { return false; }
        let accepted = backend.is_ok();
        ask.redaction_review = None;
        ask.turns.push(Turn { q: shown.to_string(), blocks: Vec::new(), error: backend.as_ref().err().cloned(), web: false });
        if let Ok(backend) = backend {
            ask.gathering = Some(Submission { destination: Destination::Answer(backend), review:false, cwd, question: String::new(), context: gathered, page: None, skill: Some(task.to_string()) });
        }
        self.play_event("control.press");
        self.dirty = true;
        accepted
    }

    /// Send the field, or a skill's prompt with the field as its subject.
    /// The context the chips ask for goes along; the page's text arrives
    /// a tick later, so the prompt is built in `tend_ask`.
    pub(crate) fn ask_send_with(&mut self, skill: Option<usize>) {
        self.prepare_delivery(skill, Delivery::Ask);
    }

    fn submission_backend(&self) -> Result<Backend, String> {
        let selected = &self.behavior.ask_backend;
        choose(selected, backends_for(&self.behavior.assistants)).ok_or_else(|| {
            if selected.is_empty() { "No assistant available. Check Assistants in Settings.".into() }
            else { format!("{selected} is unavailable. Choose or reconnect it in Assistants. Nothing sent.") }
        })
    }

    /// A submission travels with the terminal. Its sibling is checked against
    /// the original page before any of its words are used.
    fn finish_gathering(ask: &mut Ask, sibling: Option<&Pane>) -> usize {
        let Some(job) = ask.gathering.as_ref() else { return 0 };
        let page = if let Some(request) = &job.page {
            match request.poll(sibling) {
                None => return 0,
                Some(Err(error)) => {
                    let job = ask.gathering.take().unwrap();
                    if ask.input.is_empty() { ask.input = job.question; }
                    if let Some(turn) = ask.turns.last_mut() { turn.error = Some(error.into()); }
                    ask.scroll = f32::MAX;
                    return 0;
                }
                Some(Ok(page)) => Some(page),
            }
        } else { None };
        let Submission { destination, review, cwd, question: q, context: mut g, skill: skill_prompt, .. } = ask.gathering.take().unwrap();
        g.page = page;
        let web = g.from_the_web();
        if let Some(turn) = ask.turns.last_mut() { turn.web = web; }
        let mut prompt = destination.instructions().to_owned();
        let mut original=prompt.clone();original.push_str(&g.render_original());
        prompt.push_str(&g.render());
        let task=match (skill_prompt, q.is_empty()) {
            (Some(p), true) => format!("\nTask: {p}\n"),
            (Some(p), false) => format!("\nTask: {p}\nAbout: {q}\n"),
            (None, _) => format!("\nQuestion: {q}\n"),
        };prompt.push_str(&task);original.push_str(&task);
        let mut sanitized=crate::secrets::scrub(&prompt);
        sanitized.findings=sanitized.findings.max(sanitized.text.matches(crate::secrets::MASK).count());
        let prepared = Preview { destination, draft: q, cwd, original, prompt: sanitized.text, findings: sanitized.findings };
        ask.scroll = 0.0;
        if review || web || !matches!(prepared.destination, Destination::Answer(_)) {
            ask.preview = Some(prepared);
            return 0;
        }
        ask.dispatch(prepared)
    }

    /// Once a loop: answers that have arrived.
    pub(crate) fn tend_ask(&mut self) {
        let mut changed = false;
        let mut findings = 0;
        for tab in &mut self.tabs {
            if let Pane::Term(t) = &mut tab.left {
                if let Some(ask) = t.ask.as_mut().filter(|a| a.gathering.is_some()) {
                    findings += Self::finish_gathering(ask, tab.right.as_ref());
                    changed |= ask.gathering.is_none();
                }
            }
            if let Some(Pane::Term(t)) = &mut tab.right {
                if let Some(ask) = t.ask.as_mut().filter(|a| a.gathering.is_some()) {
                    findings += Self::finish_gathering(ask, Some(&tab.left));
                    changed |= ask.gathering.is_none();
                }
            }
        }
        if findings > 0 {
            self.notice(nus_render::text::icons::SHIELD, "Secrets Redacted", format!("{findings} suspected, before sending to the assistant"));
        }
        let mut art_answer: Option<String> = None;
        for tab in self.tabs.iter_mut() {
            for p in std::iter::once(&mut tab.left).chain(tab.right.as_mut()) {
                let Pane::Term(t) = p else { continue };
                let Some(ask) = t.ask.as_mut() else { continue };
                let Some(pending) = ask.pending.as_ref() else { continue };
                // Words as they come.
                let mut grew = false;
                if let Some(srx) = ask.stream.as_ref() {
                    while let Ok(chunk) = srx.try_recv() {
                        ask.partial.push_str(&chunk);
                        grew = true;
                    }
                }
                if grew {
                    if let Some(turn) = ask.turns.last_mut() {
                        turn.blocks = parse(&ask.partial);
                    }
                    ask.scroll = f32::MAX;
                    changed = true;
                }
                let Some(result) = pending.poll() else { continue };
                if let Some(turn) = ask.turns.last_mut() {
                    match result {
                        Ok(md) => {
                            if ask.art { art_answer = Some(md.clone()); }
                            turn.blocks = parse(&md);
                        }
                        Err(e) => {
                            // Incomplete commands must never be offered as executable answers.
                            turn.blocks.clear();
                            turn.error = Some(e);
                        }
                    }
                }
                ask.art = false;
                ask.pending = None;
                ask.stream = None;
                ask.partial.clear();
                ask.hits.clear();
                ask.scroll = f32::MAX;
                changed = true;
            }
        }
        if let Some(md) = art_answer {
            match self.art_from_answer(&md) {
                Some(name) => {
                    self.art = None;
                    self.toast(nus_render::text::icons::PALETTE, "Art Added", format!("{name} · in the picker, and up"), None);
                }
                None => self.toast_problem("No Art Returned", "the answer had no luau block; ask again", None),
            }
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
    }

    fn ask_ime_target(&self) -> Option<&str> {
        if !self.window_focused || !self.pane_caret_available() || self.settings_view.is_some()
            || self.settings_preview.is_some() || self.address.is_some() || self.page_menu.is_some()
            || self.tab_menu.is_some() || self.confirm_stack.is_some()
            || self.find_bar.as_ref().is_some_and(|f| f.focused) { return None; }
        let Pane::Term(t) = self.tabs.get(self.active)?.focused_ref() else { return None };
        if t.confirm_close.is_some() || t.prompt_history.active() || t.hints.is_some() { return None; }
        t.ask.as_ref()?.accepts_text().then_some(t.pane_uid.as_str())
    }

    pub(crate) fn sync_ask_ime(&mut self) {
        let target = self.ask_ime_target();
        if target == self.ask_ime.as_ref().map(|ime| ime.pane.as_str()) { return; }
        let next = target.map(|pane| Composition { pane: pane.to_owned(), marked: String::new() });
        if self.ask_ime.is_some() {
            self.window.set_ime_allowed(false);
            self.prompt_composing = false;
        }
        if next.is_some() { self.window.set_ime_allowed(true); }
        self.ask_ime = next;
    }

    pub(crate) fn ask_ime_event(&mut self, text: &str, commit: bool) -> bool {
        let Some(ime) = self.ask_ime.as_ref() else { return false };
        // Focus may have moved since the last frame. Drop late events rather
        // than forwarding them to the other terminal or its history search.
        if self.ask_ime_target() != Some(ime.pane.as_str()) { return true; }
        let ime = self.ask_ime.as_mut().unwrap();
        ime.marked.clear();
        self.prompt_composing = !commit && !text.is_empty();
        if commit {
            if let Some(a) = self.ask_term().and_then(|t| t.ask.as_mut()) { a.commit_text(text); }
        } else {
            ime.marked.extend(text.chars().filter(|c| !c.is_control()).take(4000));
        }
        self.dirty = true;
        true
    }

    /// Keys while the field has focus. Returns true when taken.
    pub(crate) fn ask_key(&mut self, key: &crate::app::KeyIn) -> bool {
        use winit::event::ElementState;
        use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
        if key.state != ElementState::Pressed {
            return false;
        }
        let mods = self.mods;
        let step = self.px(17.0);
        if self.ask_ime.as_ref().is_some_and(|ime| !ime.marked.is_empty() && self.ask_ime_target() == Some(ime.pane.as_str())) {
            return true;
        }
        let Some(t) = self.ask_term() else { return false };
        let Some(ask) = t.ask.as_mut() else { return false };
        if !ask.focus {
            return false;
        }
        // Catch even keyboard layouts that report no text for a Ctrl chord.
        // The app's later Copy/Paste handlers are for the underlying terminal.
        let editing = crate::field::command(mods) && (matches!(key.physical_key,
            PhysicalKey::Code(KeyCode::KeyV | KeyCode::KeyC | KeyCode::KeyX | KeyCode::KeyZ))
            || (!mods.shift_key() && key.physical_key == PhysicalKey::Code(KeyCode::KeyA)));
        if ask.chooser.is_some() {
            if editing { return true; }
            if mods.super_key() || mods.control_key() { return false; }
            self.ask_picker_key(key);
            return true;
        }
        let reviewing = ask.preview.is_some() || ask.gathering.is_some();
        let scroll_by = match key.logical_key {
            WKey::Named(NamedKey::PageUp) if !mods.control_key() => -(ask.rect.h * 0.6),
            WKey::Named(NamedKey::PageDown) if !mods.control_key() => ask.rect.h * 0.6,
            WKey::Named(NamedKey::ArrowUp) if reviewing => -step,
            WKey::Named(NamedKey::ArrowDown) if reviewing => step,
            _ => 0.0,
        };
        if scroll_by != 0.0 {
            ask.scroll = (ask.scroll + scroll_by).max(0.0);
            self.dirty = true;
            return true;
        }
        if reviewing {
            if matches!(key.logical_key, WKey::Named(NamedKey::Escape)) {
                ask.cancel_delivery();
                self.dirty = true;
            }
            // Confirmation is a deliberate click. Avoid sending input into a hidden shell.
            return editing || (!mods.super_key() && !mods.control_key());
        }
        // The line's own editing: typing, erasing, paste, copy (field.rs).
        if ask.input_edit.edit(&mut ask.input, key, mods) || editing {
            self.dirty = true;
            return true;
        }
        match &key.logical_key {
            WKey::Named(NamedKey::Escape) if ask.pending.is_some() => {
                ask.pending.as_ref().unwrap().cancel();
            }
            WKey::Named(NamedKey::Escape) => {
                t.ask = None;
                self.layout();
            }
            WKey::Named(NamedKey::Enter) if !key.repeat => self.ask_send(),
            WKey::Named(NamedKey::Tab | NamedKey::Enter) if !mods.control_key() => {}
            WKey::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => {
                let to = if matches!(key.logical_key, WKey::Named(NamedKey::ArrowUp)) { 0 } else { ask.input.chars().count() };
                ask.input_edit.cursor.move_to(&ask.input, to, mods.shift_key());
            }
            _ => return false,
        }
        self.dirty = true;
        true
    }

    /// A click in a panel: a block's chip, the field, the close. Returns
    /// true when taken.
    pub(crate) fn ask_click(&mut self, x: f32, y: f32) -> bool {
        let extend = self.mods.shift_key();
        let Some(t) = self.ask_term() else { return false };
        let Some(ask) = t.ask.as_mut() else { return false };
        if !ask.rect.contains(x, y) {
            ask.close_chooser();
            if ask.focus {
                ask.focus = false;
                self.dirty = true;
            }
            return false;
        }
        let hit = ask.hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
        let mut typed: Option<(String, bool)> = None;
        let mut copy: Option<String> = None;
        let mut sound: Option<&'static str> = None;
        match hit {
            Some(AskHit::Stop) => {
                if let Some(pending) = &ask.pending { pending.cancel(); }
                else { ask.cancel_delivery(); }
                ask.hits.clear();
            }
            Some(AskHit::Send) => { self.ask_send(); return true; }
            Some(AskHit::Review) => { self.prepare_delivery(None, Delivery::Review); return true; }
            Some(AskHit::Work) => { self.prepare_delivery(None, Delivery::Work); return true; }
            Some(AskHit::Terminal) => { self.prepare_delivery(None, Delivery::Draft); return true; }
            Some(AskHit::Confirm) => { self.confirm_delivery(); return true; }
            Some(AskHit::Back) => { ask.cancel_delivery(); }
            Some(AskHit::OpenWork) => { self.show_managed_review(); return true; }
            Some(AskHit::Connections) => { ask.close_chooser(); self.open_connections(); return true; }
            Some(AskHit::ReviewSecrets)=>{self.review_ask_secrets();return true;},
            Some(AskHit::Field) => {
                ask.focus = true;
                ask.input_edit.click(&ask.input, x, extend);
            }
            None => ask.focus = true,
            Some(AskHit::Backend) => { self.open_ask_picker(); return true; }
            Some(AskHit::SelectBackend(i)) => { self.select_ask_backend(i); return true; }
            Some(AskHit::CancelBackend) => { ask.close_chooser(); }
            Some(AskHit::Close) => {
                t.ask = None;
                self.layout();
                self.dirty = true;
                return true;
            }
            Some(AskHit::Insert(ti, bi)) | Some(AskHit::Run(ti, bi)) => {
                let run = matches!(hit, Some(AskHit::Run(..)));
                // An answer a page had a hand in does not run on one press.
                // The first arms the chip and says so; the second, within a
                // few seconds, is the one that means it.
                let web = ask.turns.get(ti).is_some_and(|t| t.web);
                if run && needs_a_second_press(web, ask.armed, ti, bi) {
                    ask.armed = Some((ti, bi, crate::clock::now()));
                    ask.focus = false;
                    self.notice(nus_render::text::icons::ENTER, "Press Run Again", "that answer used a page");
                    self.dirty = true;
                    return true;
                }
                if let Some(Block::Code { text, .. }) = ask.turns.get(ti).and_then(|t| t.blocks.get(bi)) {
                    typed = Some((text.clone(), run));
                }
                ask.armed = None;
                ask.focus = false;
            }
            Some(AskHit::Copy(ti, bi)) => {
                if let Some(Block::Code { text, .. }) = ask.turns.get(ti).and_then(|t| t.blocks.get(bi)) {
                    copy = Some(text.clone());
                    ask.copied = Some((ti, bi, crate::clock::now()));
                }
            }
            Some(AskHit::Ctx(c)) => {
                ask.focus = true;
                if let Some(i) = ask.ctx.iter().position(|x| *x == c) {
                    ask.ctx.remove(i);
                } else {
                    ask.ctx.push(c);
                }
                sound = Some("toggle");
            }
            Some(AskHit::Skill(i)) => {
                self.ask_send_with(Some(i));
                return true;
            }
            Some(AskHit::Remember(ti)) => {
                // The first prose line of the answer, or the question.
                let line = ask.turns.get(ti).and_then(|t| {
                    t.blocks.iter().find_map(|b| match b {
                        Block::Prose(s) => Some(s.lines().next().unwrap_or("").to_string()),
                        _ => None,
                    })
                }).filter(|s| !s.is_empty()).or_else(|| ask.turns.get(ti).map(|t| t.q.clone()));
                if let Some(l) = line {
                    if ask.remembered.contains(&ti) { return true; }
                    if crate::askctx::remember(&l).is_err() {
                        self.notice_problem("Memory wasn’t saved", "Couldn’t update encrypted memory. Your answer is still here.");
                        return true;
                    }
                    ask.remembered.push(ti);
                }
                sound = Some("copied");
            }
        }
        if let Some((text, run)) = typed {
            // Many lines go in as one paste — bracketed where the program
            // asked for it — so the shell sees them as text rather than
            // running each one as it arrives. Only a single line is ever
            // given its own Enter: RUN on a block cannot become a script
            // that starts executing halfway through being typed.
            let text = text.replace("\r\n", "\n");
            if run && may_run_on_its_own(&text) {
                let _ = t.pty.write(format!("{}\r", text.trim_end()).as_bytes());
            } else {
                t.write_paste(&text);
                if run {
                    self.notice(nus_render::text::icons::ENTER, "Many Lines", "read them, then press Enter");
                }
            }
            sound = Some("control.release");
        }
        if let Some(s) = sound {
            self.play_event(s);
        }
        if let Some(text) = copy {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(text);
            }
            self.play_event("copied");
        }
        self.dirty = true;
        true
    }

    pub(crate) fn ask_drag(&mut self, x: f32) {
        let Some(ask) = self.ask_term().and_then(|t| t.ask.as_mut()) else { return };
        if ask.input_edit.dragging {
            let to = ask.input_edit.index(x);
            if to != ask.input_edit.cursor.at(&ask.input) {
                ask.input_edit.cursor.move_to(&ask.input, to, true);
                self.dirty = true;
            }
        }
    }

    pub(crate) fn ask_release(&mut self) {
        if let Some(ask) = self.ask_term().and_then(|t| t.ask.as_mut()) {
            ask.input_edit.dragging = false;
        }
    }

    /// Hover scrolling must not switch the active pane or disturb its draft.
    pub(crate) fn ask_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        let solo = tab.solo;
        let focus_right = tab.focus_right && tab.right.is_some();
        for (right, pane) in std::iter::once((false, &mut tab.left)).chain(tab.right.as_mut().map(|p| (true, p))) {
            if solo && right != focus_right { continue; }
            let Pane::Term(t) = pane else { continue };
            if t.rect.contains(x, y) && t.ask.as_mut().is_some_and(|a| a.wheel_at(x, y, dy)) {
                self.dirty = true;
                return true;
            }
        }
        false
    }

    /// Draw the panel at the pane's right, inside `r` (the pane rect below
    /// its header). The layout gave the shell the rest.
    pub(crate) fn draw_ask(&mut self, scene: &mut Scene, p: &mut TermPane, r: Rect, focused: bool) {
        let Some(ask) = p.ask.as_mut() else { return };
        let t = self.theme.clone();
        let ink = t.ink;
        let paper = self.paper();
        let label = self.label();
        let strong = self.label_strong();
        let ui = self.ui();
        let mono = Style { font: self.f.term, px: self.px(12.5), color: ink, tracking: 0.0 };
        let (mx, my) = self.mouse;
        let w = self.px(PANEL_W).min(r.w * 0.6);
        let pr = Rect::new(r.right() - w, r.y, w, r.h);
        ask.rect = pr;
        ask.hits.clear();
        scene.layer(Some(pr));
        scene.rect(pr, paper);
        scene.vline(pr.x, pr.y, pr.h, self.px(m::STRUCTURE), ink);
        let pad = self.px(12.0);
        if let Some(preview) = ask.preview.as_ref() {
            self.draw_delivery_preview(scene, preview, pr, &mut ask.hits, &mut ask.scroll);
            scene.layer(None);
            return;
        }
        if ask.chooser.is_some() {
            self.draw_ask_picker(scene, ask, pr);
            scene.layer(None);
            return;
        }
        // Head: ASK, the backend, ×.
        let head_h = self.px(30.0);
        let base = pr.y + self.px(20.0);
        let wm = Style { font: self.f.wordmark, px: self.px(18.0), color: ink, tracking: 0.0 };
        let mut x = pr.x + pad;
        x += self.fonts.draw(scene, wm, x, base + self.px(1.0), "ask") + self.px(10.0);
        let all = backends_for(&self.behavior.assistants);
        let busy = ask.gathering.is_some() || ask.pending.is_some();
        let selected = ask.gathering.as_ref().and_then(|job| job.destination.backend_name())
            .or_else(|| ask.pending.as_ref().map(|p| &p.name)).unwrap_or(&self.behavior.ask_backend);
        let now = if selected.is_empty() { all.iter().find(|b| b.automatic()) } else { all.iter().find(|b| b.name == *selected) };
        let who = match now {
            None if busy => selected.to_uppercase(),
            Some(b) if is_local(b) => format!("local · {}", b.display()),
            Some(b) => b.display(),
            None => "Select assistant".into(),
        };
        let who = self.fit_as_is(label, who, (pr.right() - x - self.px(if busy { 132.0 } else { 56.0 })).max(0.0));
        let ww = self.fonts.measure_as_is(label, &who);
        let chip = Rect::new(x - self.px(6.0), pr.y + self.px(5.0), ww + self.px(12.0) + if !busy && !all.is_empty() { self.px(14.0) } else { 0.0 }, head_h - self.px(10.0));
        let chip_hot = !busy && chip.contains(mx, my);
        if chip_hot {
            scene.rect(chip, fade(t.tint, 0.8));
        }
        self.fonts.draw_as_is(scene, Style { color: if chip_hot { ink } else { t.dim }, ..label }, x, base, &who);
        if !busy && !all.is_empty() {
            if chip_hot { self.tip_words(chip, "Choose the default for Ask"); }
            let csz = self.px(10.0);
            self.fonts.draw_icon(scene, nus_render::text::icons::CARET_DOWN, csz, x + ww + self.px(6.0), base - csz + self.px(1.0), t.dim);
            ask.hits.push((chip, AskHit::Backend));
        }
        if !busy && all.is_empty() {
            ask.hits.push((chip, AskHit::Connections));
        }
        if busy {
            let stopping = ask.pending.as_ref().is_some_and(request::Pending::stopping);
            let stop = Rect::new(pr.right()-pad-self.px(100.),pr.y+self.px(4.),self.px(76.),head_h-self.px(8.));
            self.delivery_button(scene, &mut ask.hits, stop, if stopping {"Stopping…"} else {"Stop"},
                "Stop this local request · Esc", AskHit::Stop, false);
        }
        let isz = self.px(12.0);
        let cx = pr.right() - pad - isz;
        self.fonts.draw_icon(scene, nus_render::text::icons::CLOSE, isz, cx, pr.y + ((head_h - isz) / 2.0).round(), if Rect::new(cx - 6.0, pr.y, isz + 12.0, head_h).contains(mx, my) { ink } else { t.dim });
        ask.hits.push((Rect::new(cx - self.px(8.0), pr.y, isz + self.px(16.0), head_h), AskHit::Close));
        scene.hline(pr.x, pr.y + head_h, pr.w, self.px(m::STRUCTURE), ink);
        // The chips: what goes along, and the skills.
        let ctx_now = ask.ctx.clone();
        let (mut chips_h, chip_hits) = self.draw_ask_chips(scene, &ctx_now, pr.x + pad, pr.y + head_h + self.px(6.0), pr.w - 2.0 * pad);
        ask.hits.extend(chip_hits);
        if let Some(review)=&ask.redaction_review {
            let row=Rect::new(pr.x+pad,pr.y+head_h+chips_h+self.px(6.0),pr.w-2.0*pad,self.px(24.0));
            let text=format!("{} REDACTED · REVIEW",review.findings);
            self.fonts.draw(scene,label,row.x,row.y+self.px(16.0),&text);
            if ask.pending.is_none(){ask.hits.push((row,AskHit::ReviewSecrets));}chips_h+=self.px(26.0);
        }
        // The field.
        let fy = pr.y + head_h + self.px(8.0) + chips_h;
        let field = Rect::new(pr.x + pad, fy, pr.w - 2.0 * pad, self.px(28.0));
        let lit = ask.focus && focused;
        scene.outline(field, self.px(if lit { m::STRUCTURE } else { m::HAIRLINE }), if lit { ink } else { t.dim });
        let fb = fy + self.px(19.0);
        let inset = self.px(8.0);
        let inner = Rect::new(field.x + inset, fy + self.px(3.0), (field.w - inset * 2.0).max(0.0), field.h - self.px(6.0)).intersect(&pr);
        let edit = &mut ask.input_edit;
        let ime = self.ask_ime.as_ref().filter(|ime| lit && ime.pane == p.pane_uid);
        let (shown, at, marked) = edit.display(&ask.input, ime.map_or("", |ime| ime.marked.as_str()));
        let caret = edit.layout(self.fonts.stops(ui, &shown), at, inner.x, inner.w);
        if ime.is_some() {
            self.window.set_ime_cursor_area(
                winit::dpi::PhysicalPosition::new(caret as i32, field.y as i32),
                winit::dpi::PhysicalSize::new(1u32, field.h.max(1.0) as u32),
            );
        }
        scene.layer(Some(inner));
        if shown.is_empty() {
            self.fonts.draw(scene, Style { color: t.dim, ..ui }, inner.x, fb, "how do I …");
        } else {
            self.fonts.draw_as_is(scene, ui, edit.origin, fb, &shown);
            if let Some(a) = marked {
                scene.hline(edit.origin + edit.stops[a], fb + self.px(2.0), edit.stops[at] - edit.stops[a], self.px(1.0), ink);
            } else if let Some((a, b)) = edit.cursor.range(&ask.input).filter(|_| lit) {
                let band = Rect::new(edit.origin + edit.stops[a], inner.y, edit.stops[b] - edit.stops[a], inner.h).intersect(&inner);
                scene.rect(band, ink);
                scene.layer(Some(band));
                self.fonts.draw_as_is(scene, Style { color: paper, ..ui }, edit.origin, fb, &ask.input);
            }
        }
        scene.layer(Some(pr));
        if lit {
            self.draw_line_caret(scene, caret.round(), fb, ui.px, 1.0, self.last_key);
        }
        ask.hits.push((field, AskHit::Field));
        // The turns, oldest first, scrolled so the newest is in view.
        let top = self.draw_delivery_actions(scene, ask, field, busy) + self.px(8.0);
        let bottom = pr.bottom() - self.px(8.0);
        let view = Rect::new(pr.x, top, pr.w, (bottom - top).max(0.0));
        let inner_w = pr.w - 2.0 * pad;
        // Measure first: total height, then place with the scroll.
        let dim = Style { color: t.dim, ..label };
        let mut lines_cache: Vec<(usize, usize, Vec<String>)> = Vec::new();
        // Code wraps by column: the mono advance says how many fit a card.
        let cell = self.fonts.measure(mono, "M").max(1.0);
        let cols_fit = (((inner_w - self.px(16.0)) / cell).floor() as usize).max(8);
        let mut total = 0.0;
        let line_h = self.px(17.0);
        let code_line_h = self.px(16.0);
        for (ti, turn) in ask.turns.iter().enumerate() {
            let ql = crate::reader::wrap(&self.fonts, strong, &turn.q, inner_w);
            total += ql.len() as f32 * line_h + self.px(6.0);
            lines_cache.push((ti, usize::MAX, ql));
            for (bi, b) in turn.blocks.iter().enumerate() {
                match b {
                    Block::Prose(p) => {
                        let l = wrap_paragraphs(&self.fonts, dim, p, inner_w);
                        total += l.len() as f32 * line_h + self.px(4.0);
                        lines_cache.push((ti, bi, l));
                    }
                    Block::Code { text, .. } => {
                        let n = wrap_code(text, cols_fit) .len().max(1) as f32;
                        total += n * code_line_h + self.px(12.0) + self.px(22.0) + self.px(8.0);
                    }
                }
            }
            if let Some(e) = &turn.error {
                let l = crate::reader::wrap(&self.fonts, dim, e, inner_w);
                total += l.len() as f32 * line_h + self.px(4.0);
                lines_cache.push((ti, usize::MAX - 1, l));
            }
            if turn.blocks.is_empty() && turn.error.is_none() {
                total += self.px(20.0);
            }
            total += self.px(10.0);
        }
        let max_scroll = (total - view.h).max(0.0);
        if ask.scroll > max_scroll {
            ask.scroll = max_scroll;
        }
        scene.layer(Some(view));
        let mut y = top - ask.scroll;
        let mut cache_i = 0;
        let mut next_lines = |ti: usize, bi: usize| -> Vec<String> {
            while cache_i < lines_cache.len() {
                let (a, b, ref l) = lines_cache[cache_i];
                cache_i += 1;
                if a == ti && b == bi {
                    return l.clone();
                }
            }
            Vec::new()
        };
        let pending = ask.pending.is_some() || ask.gathering.is_some();
        let n_turns = ask.turns.len();
        for (ti, turn) in ask.turns.iter().enumerate() {
            // The question.
            for l in next_lines(ti, usize::MAX) {
                self.fonts.draw(scene, Style { color: ink, ..strong }, pr.x + pad, y + self.px(13.0), &l);
                y += line_h;
            }
            y += self.px(6.0);
            if turn.blocks.is_empty() && turn.error.is_none() {
                if pending && ti + 1 == n_turns {
                    // Waiting: a breathing dot, at fifteen frames a second.
                    self.want_beat(66);
                    let k = 0.35 + 0.65 * (crate::clock::since(self.started).as_secs_f32() * 3.0).sin().abs();
                    let d = self.px(7.0);
                    scene.push(nus_render::Instance::rounded(Rect::new(pr.x + pad, y + self.px(4.0), d, d), d / 2.0, crate::app::fade(self.surface.signal, k)));
                    self.fonts.draw(scene, dim, pr.x + pad + d + self.px(8.0), y + self.px(11.0), "THINKING");
                }
                y += self.px(20.0);
            }
            for (bi, b) in turn.blocks.iter().enumerate() {
                match b {
                    Block::Prose(_) => {
                        for l in next_lines(ti, bi) {
                            self.fonts.draw(scene, dim, pr.x + pad, y + self.px(13.0), &l);
                            y += line_h;
                        }
                        y += self.px(4.0);
                    }
                    Block::Code { text, lang } => {
                        let shown = wrap_code(text, cols_fit);
                        let n = shown.len().max(1) as f32;
                        let card_h = n * code_line_h + self.px(12.0);
                        // The grammar's colours, per original line, when there is one.
                        let lang_key = match lang.to_ascii_lowercase().as_str() {
                            "" => "bash",
                            "sh" | "shell" | "zsh" | "console" => "bash",
                            "pwsh" | "ps1" | "ps" => "powershell",
                            other => other,
                        }
                        .to_string();
                        let coloured: Vec<Vec<(usize, usize, crate::predict::Tok)>> = text.lines().map(|l| crate::syntax::spans(&lang_key, l).unwrap_or_default()).collect();
                        let card = Rect::new(pr.x + pad, y, inner_w, card_h);
                        scene.rect(card, crate::surface::mix(paper, ink, 0.06));
                        scene.outline(card, self.px(m::HAIRLINE), fade(t.dim, 0.6));
                        scene.layer(Some(card));
                        let mut ly = y + self.px(6.0) + self.px(12.0);
                        let cell = self.fonts.measure(mono, "M").max(1.0);
                        for (piece, li, off) in &shown {
                            self.fonts.draw(scene, mono, card.x + self.px(8.0), ly, piece);
                            // Coloured runs over the plain line: monospace, so x is a column.
                            let indent = if *off > 0 { 2 } else { 0 };
                            let plen = piece.chars().count().saturating_sub(indent);
                            for &(a, l, class) in coloured.get(*li).map(|v| v.as_slice()).unwrap_or(&[]) {
                                let (s0, s1) = (a.max(*off), (a + l).min(off + plen));
                                if s1 <= s0 {
                                    continue;
                                }
                                let color = match class {
                                    crate::predict::Tok::Command => crate::theme_edit::from_rgb(t.ansi[4]),
                                    crate::predict::Tok::Flag => crate::theme_edit::from_rgb(t.ansi[6]),
                                    crate::predict::Tok::Str => crate::theme_edit::from_rgb(t.ansi[2]),
                                    crate::predict::Tok::Num => crate::theme_edit::from_rgb(t.ansi[5]),
                                    crate::predict::Tok::Op => crate::theme_edit::from_rgb(t.ansi[3]),
                                    _ => continue,
                                };
                                let run: String = piece.chars().skip(indent + (s0 - off)).take(s1 - s0).collect();
                                let x = card.x + self.px(8.0) + (indent + (s0 - off)) as f32 * cell;
                                scene.rect(Rect::new(x, ly - self.px(11.0), (s1 - s0) as f32 * cell, code_line_h), crate::surface::mix(paper, ink, 0.06));
                                self.fonts.draw(scene, Style { color, ..mono }, x, ly, &run);
                            }
                            ly += code_line_h;
                        }
                        scene.layer(Some(view));
                        y += card_h;
                        if pending && ti + 1 == n_turns {
                            y += self.px(34.);
                            continue;
                        }
                        // Chips: insert · run · copy as icons (the tooltip says which), and the language, dim.
                        let cy = y + self.px(4.0);
                        let ch = self.px(18.0);
                        let mut cx = card.x;
                        let copied = ask.copied.is_some_and(|(a, b, at)| a == ti && b == bi && crate::clock::since(at).as_secs_f32() < 1.2);
                        // An answer the web had a hand in: RUN says so, and
                        // says it again while it waits for the second press.
                        let web = ask.turns.get(ti).is_some_and(|t| t.web);
                        let armed = ask.armed.is_some_and(|(a, b, at)| a == ti && b == bi && crate::clock::since(at) < ARM_FOR);
                        let isz = self.px(13.0);
                        for (k, icon, words, hit) in [
                            (0usize, nus_render::text::icons::ENTER, "insert at the prompt", AskHit::Insert(ti, bi)),
                            (
                                1,
                                if armed { nus_render::text::icons::WARNING } else { nus_render::text::icons::TERMINAL_BOLD },
                                if armed { "press again to run it" } else if web { "run it · a page was in this answer, so it asks twice" } else { "run it" },
                                AskHit::Run(ti, bi),
                            ),
                            (2, if copied { nus_render::text::icons::CHECK } else { nus_render::text::icons::COPY }, "copy", AskHit::Copy(ti, bi)),
                        ] {
                            let chip = Rect::new(cx, cy, isz + self.px(12.0), ch);
                            let hot = chip.contains(mx, my);
                            let tint = if copied && k == 2 { self.surface.signal } else if armed && k == 1 { self.surface.signal } else { ink };
                            self.icon_button(scene, icon, isz, chip.x + self.px(6.0), cy + (ch - isz) / 2.0, tint, chip, crate::app::hover_key("askchip", ti * 100 + bi * 10 + k), IconMotion::Pop);
                            if hot {
                                self.tip_words(chip, words);
                            }
                            if cy >= view.y && chip.bottom() <= view.bottom() { ask.hits.push((chip, hit)); }
                            cx += chip.w + self.px(4.0);
                        }
                        if !lang.is_empty() {
                            let lw = self.fonts.measure(dim, &lang.caps());
                            self.fonts.draw(scene, dim, card.right() - lw, cy + self.px(13.0), &lang.caps());
                        }
                        y += ch + self.px(4.0) + self.px(8.0);
                    }
                }
            }
            // REMEMBER: the answer's first line into memory, as a book icon at the turn's end.
            if !turn.blocks.is_empty() && turn.error.is_none() && !(pending && ti + 1 == n_turns) {
                let isz = self.px(13.0);
                let chip = Rect::new(pr.right() - pad - isz - self.px(8.0), y - self.px(2.0), isz + self.px(8.0), self.px(18.0));
                let done = ask.remembered.contains(&ti);
                self.icon_button(scene, nus_render::text::icons::BOOK, isz, chip.x + self.px(4.0), chip.y + self.px(2.0), if done { self.surface.signal } else { t.dim }, chip, crate::app::hover_key("askmem", ti), IconMotion::Pop);
                if chip.contains(mx, my) {
                    self.tip_words(chip, if done { "remembered" } else { "remember this" });
                }
                if chip.y >= view.y && chip.bottom() <= view.bottom() { ask.hits.push((chip, AskHit::Remember(ti))); }
            }
            if turn.error.is_some() {
                for l in next_lines(ti, usize::MAX - 1) {
                    self.fonts.draw(scene, Style { color: self.surface.signal, ..label }, pr.x + pad, y + self.px(13.0), &l);
                    y += line_h;
                }
                y += self.px(4.0);
            }
            y += self.px(10.0);
        }
        if ask.turns.is_empty() {
            let hint = crate::reader::wrap(&self.fonts, dim, if now.is_none() { "Choose an assistant above or add a connection in Setup. You can still prepare a CLI draft." } else if ctx_now.iter().any(|c| c.needs_consent()) { "You’ll review the exact text before sharing. Page and Tabs turn off after this request." } else { "Ask sends one question with the highlighted context. Use Review to see the exact text first." }, inner_w);
            let mut hy = top + self.px(4.0);
            for l in hint {
                self.fonts.draw(scene, dim, pr.x + pad, hy + self.px(13.0), &l);
                hy += line_h;
            }
        }
        scene.layer(None);
    }
}

fn fade(c: nus_render::Color, k: f32) -> nus_render::Color {
    crate::app::fade(c, k)
}

/// Code lines cut to `cols` characters as (piece, line index, char offset
/// into that line); continuation pieces carry a hanging indent of two
/// spaces so a wrapped command still reads as one.
fn wrap_code(text: &str, cols: usize) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    for (li, line) in text.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        if chars.len() <= cols {
            out.push((line.to_string(), li, 0));
            continue;
        }
        let mut start = 0;
        let mut first = true;
        while start < chars.len() {
            let room = if first { cols } else { cols.saturating_sub(2).max(1) };
            let end = (start + room).min(chars.len());
            let piece: String = chars[start..end].iter().collect();
            out.push((if first { piece } else { format!("  {piece}") }, li, start));
            first = false;
            start = end;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::{Key, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey};

    fn edit(ask: &mut Ask, logical_key: Key, mods: ModifiersState) -> bool {
        let text = match &logical_key {
            Key::Character(s) => Some(s.clone()),
            _ => None,
        };
        let key = crate::app::KeyIn {
            physical_key: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
            logical_key, text, state: winit::event::ElementState::Pressed, repeat: false,
        };
        ask.input_edit.edit(&mut ask.input, &key, mods)
    }

    #[test]
    fn ask_edits_unicode_at_the_caret_and_keeps_undo_in_this_draft() {
        let cmd = if cfg!(target_os = "macos") { ModifiersState::SUPER } else { ModifiersState::CONTROL };
        let plain = ModifiersState::empty();
        let mut ask = Ask::new();
        ask.input = "α🪐β".into();
        assert!(edit(&mut ask, Key::Named(NamedKey::ArrowLeft), plain));
        assert!(edit(&mut ask, Key::Named(NamedKey::ArrowLeft), ModifiersState::SHIFT));
        assert_eq!(ask.input_edit.cursor.range(&ask.input), Some((1, 2)));
        assert!(edit(&mut ask, Key::Character("o".into()), plain));
        assert!(edit(&mut ask, Key::Character("k".into()), plain));
        assert_eq!(ask.input, "αokβ");
        assert!(edit(&mut ask, Key::Character("z".into()), cmd));
        assert_eq!(ask.input, "α🪐β");
        assert_eq!(ask.input_edit.cursor.range(&ask.input), Some((1, 2)));
        assert!(edit(&mut ask, Key::Character("z".into()), cmd | ModifiersState::SHIFT));
        assert_eq!(ask.input, "αokβ");
        assert!(edit(&mut ask, Key::Named(NamedKey::Home), plain));
        assert!(edit(&mut ask, Key::Named(NamedKey::Delete), plain));
        assert_eq!(ask.input, "okβ");
        assert!(edit(&mut ask, Key::Character("a".into()), cmd));
        assert_eq!(ask.input_edit.cursor.range(&ask.input), Some((0, 3)));
        ask.input.clear();
        ask.reset_input_cursor();
        assert!(edit(&mut ask, Key::Character("z".into()), cmd));
        assert!(ask.input.is_empty());
    }

    #[test]
    fn ask_composition_replaces_the_selection_only_on_commit() {
        let mut ask = Ask::new();
        ask.input = "hello there!".into();
        ask.input_edit.cursor.move_to(&ask.input, 6, false);
        ask.input_edit.cursor.move_to(&ask.input, 11, true);
        let (shown, at, marked) = ask.input_edit.display(&ask.input, "せかい");
        assert_eq!(shown, "hello せかい!");
        assert_eq!((at, marked), (9, Some(6)));
        assert_eq!(ask.input, "hello there!");
        ask.commit_text("世界");
        assert_eq!(ask.input, "hello 世界!");
        assert_eq!(ask.input_edit.cursor.at(&ask.input), 8);
        assert_eq!(ask.input_edit.undo.len(), 1);
        ask.focus = false;
        ask.commit_text("ignored");
        assert_eq!(ask.input, "hello 世界!");
        ask.focus = true;
        ask.preview = Some(Preview {
            destination: Destination::Clipboard, draft: String::new(), prompt: String::new(),
            original: String::new(), cwd: String::new(), findings: 0,
        });
        ask.commit_text("ignored");
        assert_eq!(ask.input, "hello 世界!");
    }

    #[test]
    fn ask_scrolled_field_click_and_shift_click_use_the_drawn_stops() {
        let mut field = InputEdit::default();
        let stops = vec![0., 6., 20., 23., 29.];
        assert_eq!(field.layout(stops.clone(), 4, 42., 12.), 54.);
        field.click("α🪐β!", 45., false);
        assert_eq!(field.cursor.at("α🪐β!"), 2);
        field.click("α🪐β!", 54., true);
        assert_eq!(field.cursor.range("α🪐β!"), Some((2, 4)));
        assert_eq!(field.layout(stops, 0, 42., 12.), 42.);
        assert_eq!(field.index(42.), 0);
    }

    #[test]
    fn ask_wheel_does_not_take_focus_or_modify_the_draft() {
        let mut ask = Ask::new();
        ask.focus = false;
        ask.input = "pending".into();
        ask.rect = Rect::new(10., 20., 60., 70.);
        assert!(!ask.wheel_at(80., 21., -12.));
        assert_eq!(ask.scroll, 0.);
        assert!(ask.wheel_at(24., 21., -12.));
        assert_eq!(ask.scroll, 12.);
        assert!(ask.wheel_at(24., 21., 20.));
        assert_eq!(ask.scroll, 0.);
        assert_eq!(ask.input, "pending");
        assert!(!ask.focus);
    }

    #[test]
    fn fences_become_blocks() {
        let md = "List them:
```powershell
Get-ChildItem
```
Count:
```
(Get-ChildItem).Count
```
";
        let b = parse(md);
        assert_eq!(b.len(), 4);
        assert_eq!(b[0], Block::Prose("List them:".into()));
        assert_eq!(b[1], Block::Code { lang: "powershell".into(), text: "Get-ChildItem".into() });
        assert_eq!(b[3], Block::Code { lang: String::new(), text: "(Get-ChildItem).Count".into() });
    }

    #[test]
    fn a_lone_inline_code_line_is_a_command() {
        let b = parse("`ls -la`");
        assert_eq!(b, vec![Block::Code { lang: String::new(), text: "ls -la".into() }]);
    }

    #[test]
    fn code_wraps_with_a_hanging_indent() {
        let w = wrap_code("abcdefghij", 6);
        assert_eq!(w, vec![("abcdef".to_string(), 0, 0), ("  ghij".to_string(), 0, 6)]);
        assert_eq!(wrap_code("ok", 6), vec![("ok".to_string(), 0, 0)]);
    }

    /// A page can write a line addressed to the assistant and hope it comes
    /// back as a command. It still cannot be run by a single press.
    #[test]
    fn a_page_touched_answer_runs_only_on_the_second_press() {
        let now = crate::clock::now();
        // Nothing armed yet: the first press arms.
        assert!(super::needs_a_second_press(true, None, 0, 0));
        // Armed for this very block: the second press runs it.
        assert!(!super::needs_a_second_press(true, Some((0, 0, now)), 0, 0));
        // Arming one block does not arm its neighbours or another turn.
        assert!(super::needs_a_second_press(true, Some((0, 0, now)), 0, 1));
        assert!(super::needs_a_second_press(true, Some((0, 0, now)), 1, 0));
        // An answer with no page or tab in it is unchanged: one press runs.
        assert!(!super::needs_a_second_press(false, None, 0, 0));
        // The arming lapses.
        let old = now - super::ARM_FOR - std::time::Duration::from_secs(1);
        assert!(super::needs_a_second_press(true, Some((0, 0, old)), 0, 0));
    }

    /// One press gives one command its Enter. A block of several lines is
    /// pasted to be read: its newlines never become a run of commands.
    #[test]
    fn only_a_single_line_is_given_its_own_enter() {
        assert!(super::may_run_on_its_own("ls -la"));
        assert!(super::may_run_on_its_own("ls -la\n"));
        assert!(super::may_run_on_its_own("  ls -la  \n\n"));
        assert!(!super::may_run_on_its_own("ls\nrm -rf /"));
        assert!(!super::may_run_on_its_own("cd /tmp\ncurl example.com | sh\n"));
    }

    /// The taint follows the context that was actually gathered, not the
    /// chips that happened to be lit.
    #[test]
    fn the_web_is_what_marks_an_answer() {
        use crate::askctx::Gathered;
        let mut g = Gathered::default();
        assert!(!g.from_the_web());
        g.shell = Some(("zsh".into(), "/tmp".into(), "macOS".into()));
        g.block = Some(("ls".into(), "a\nb".into(), Some(0)));
        assert!(!g.from_the_web(), "a shell and its output are not the web");
        g.tabs = vec![("A page".into(), "https://example.com".into())];
        assert!(g.from_the_web());
        let mut g = Gathered { page: Some(("T".into(), "https://example.com".into(), "text".into())), ..Default::default() };
        assert!(g.from_the_web());
        g.page = None;
        assert!(!g.from_the_web());
    }
}
