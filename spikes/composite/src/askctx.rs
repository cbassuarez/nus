//! What the assistant sees. Chips above the field — shell · block · page ·
//! tabs · editor · memory — selected controls use the ink fill.
//! Only shell + block are on by default. Browser excerpts and tab lists
//! are selected individually for each submission. Skills are rules (`skills = { … }`): a saved
//! prompt with its own context, a chip and a palette row. Memory is
//! `profile/memory.md`, appended by REMEMBER on a turn, read into every
//! prompt when on.

use std::time::Instant;

use nus_render::text::Style;
use nus_render::{Rect, Scene};

use crate::app::{fade, App, Pane};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctx {
    Shell,
    Block,
    Page,
    Tabs,
    Editor,
    Memory,
}

impl Ctx {
    pub const ALL: [Ctx; 6] = [Ctx::Shell, Ctx::Block, Ctx::Page, Ctx::Tabs, Ctx::Editor, Ctx::Memory];
    pub(crate) fn needs_consent(self) -> bool {
        matches!(self, Self::Page | Self::Tabs)
    }
    pub fn icon(self) -> (&'static str, &'static str) {
        use nus_render::text::icons as i;
        match self {
            Ctx::Shell => i::TERMINAL,
            Ctx::Block => i::HASH,
            Ctx::Page => i::GLOBE,
            Ctx::Tabs => i::SQUARES,
            Ctx::Editor => i::CODE,
            Ctx::Memory => i::BOOK,
        }
    }
    pub fn words(self) -> &'static str {
        match self {
            Ctx::Shell => "this shell · cwd and the last command",
            Ctx::Block => "the focused block · command and output",
            Ctx::Page => "Page · review a snapshot once before sharing",
            Ctx::Tabs => "Tabs · review titles and URLs once before sharing",
            Ctx::Editor => "the editor · the open file",
            Ctx::Memory => "memory · profile/memory.md",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Ctx::Shell => "shell",
            Ctx::Block => "block",
            Ctx::Page => "page",
            Ctx::Tabs => "tabs",
            Ctx::Editor => "editor",
            Ctx::Memory => "memory",
        }
    }
}

/// A skill from rules.luau: a prompt with its own context and a chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub prompt: String,
    pub context: Vec<Ctx>,
}

/// The gathered context, ready to write into a prompt.
#[derive(Default, Debug)]
pub struct Gathered {
    pub shell: Option<(String, String, String)>, // profile, cwd, os
    pub block: Option<(String, String, Option<i32>)>,
    pub page: Option<(String, String, String)>, // title, url, text
    pub tabs: Vec<(String, String)>,
    pub editor: Option<(String, String)>, // path, text
    pub memory: Option<String>,
}

impl Gathered {
    /// Did anything nus did not author go into this prompt? Page text and
    /// tab titles come off the web, where a page can write whatever it
    /// likes — including a line addressed to the assistant. An answer built
    /// on that is an answer a stranger had a hand in.
    ///
    /// Shell output is not counted, though a hostile repository or a curl
    /// can reach it too: almost every question carries a block, so marking
    /// those would mark everything and mean nothing.
    pub fn from_the_web(&self) -> bool {
        self.page.is_some() || !self.tabs.is_empty()
    }

    /// The prompt's context section: what's there, in a fixed order.
    pub fn render(&self) -> String {
        self.render_filtered(true)
    }
    pub fn render_original(&self)->String{self.render_filtered(false)}
    fn render_filtered(&self,redact:bool)->String {
        let mut s = String::new();
        if let Some((profile, cwd, os)) = &self.shell {
            s.push_str(&format!("The shell is {profile} on {os}; the working directory is {cwd}.\n"));
        }
        if let Some((cmd, out, exit)) = &self.block {
            let out=if redact{crate::secrets::scrub(out).text}else{out.clone()};
            let tail: Vec<&str> = out.lines().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
            s.push_str(&format!("\nThe command in focus was:\n{}\n", cmd.trim()));
            if let Some(e) = exit {
                s.push_str(&format!("It exited with {e}.\n"));
            }
            s.push_str(&format!("Its output ended with:\n{}\n", tail.join("\n")));
        }
        if let Some((title, url, text)) = &self.page {
            let text=if redact{crate::secrets::scrub(text).text}else{text.clone()};
            let text: String = text.chars().take(6000).collect();
            s.push_str(&format!("\nThe page beside the shell is \"{title}\" ({url}). Its text:\n{text}\n"));
        }
        if !self.tabs.is_empty() {
            s.push_str("\nThe open tabs:\n");
            for (t, u) in &self.tabs {
                s.push_str(&format!("- {t} — {u}\n"));
            }
        }
        if let Some((path, text)) = &self.editor {
            let text=if redact{crate::secrets::scrub(text).text}else{text.clone()};
            let text: String = text.chars().take(8000).collect();
            s.push_str(&format!("\nThe file open in the editor is {path}:\n{text}\n"));
        }
        if let Some(m) = &self.memory {
            if !m.trim().is_empty() {
                s.push_str(&format!("\nThings to remember about this user:\n{m}\n"));
            }
        }
        s
    }
}

fn memory_path() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile").join("memory.md")
}

pub fn read_memory() -> String {
    crate::protected_state::read_text(&memory_path()).unwrap_or_default()
}

pub fn remember(line: &str) -> std::io::Result<()> {
    crate::protected_state::update(&memory_path(), |bytes| {
        let mut text = std::str::from_utf8(bytes)
            .map_err(|_| std::io::Error::other("Memory contains invalid text"))?.to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("- {}\n", line.trim()));
        Ok(text.into_bytes())
    })
}

impl App {
    /// Gather everything the lit chips ask for, except the page (async).
    pub(crate) fn gather_context(&self, on: &[Ctx]) -> Gathered {
        let right = self.tabs.get(self.active).is_some_and(|tab| tab.focus_right && tab.right.is_some());
        self.gather_at(self.active, right, on)
    }

    pub(crate) fn gather_at(&self, active: usize, right: bool, on: &[Ctx]) -> Gathered {
        let mut g = Gathered::default();
        let os = if cfg!(windows) { "Windows 11" } else if cfg!(target_os = "macos") { "macOS" } else { "Linux" };
        let Some(tab) = self.tabs.get(active) else { return g };
        let source = if right { tab.right.as_ref() } else { Some(&tab.left) };
        if let Some(Pane::Term(t)) = source {
            if on.contains(&Ctx::Shell) {
                let profile = self.profiles.get(t.profile).map(|p| p.name.clone()).unwrap_or_else(|| "shell".into());
                g.shell = Some((profile, t.cwd.clone().unwrap_or_default(), os.into()));
            }
            if on.contains(&Ctx::Block) {
                let blocks = t.blocks();
                let b = t.block_sel.and_then(|s| blocks.iter().find(|b| b.start == s)).or(blocks.last());
                if let Some(b) = b {
                    g.block = Some((b.cmd.clone(), t.block_output_text(b.start), b.exit));
                }
            }
        }
        if on.contains(&Ctx::Tabs) {
            g.tabs = self
                .tabs
                .iter()
                .filter(|t| t.peek.is_none())
                .map(|t| {
                    let url = match &t.left {
                        Pane::Web(w) => w.tab.shared.borrow().url.clone(),
                        Pane::Term(t) => t.cwd.clone().unwrap_or_default(),
                        Pane::Editor(e) => e.buf().and_then(|b| b.path.as_ref()).map(|p| p.display().to_string()).unwrap_or_default(),
                        _ => String::new(),
                    };
                    (t.title(), url)
                })
                .collect();
        }
        if on.contains(&Ctx::Editor) {
            for p in std::iter::once(&tab.left).chain(tab.right.as_ref()) {
                if let Pane::Editor(e) = p {
                    if let Some(b) = e.buf() {
                        // A note sends what you selected in it, else all of
                        // it, named by its title rather than a sealed path.
                        g.editor = Some(match &b.note {
                            Some(v) if b.selection().is_some() => (format!("note · {} · the selected passage", v.title), b.selected_text()),
                            Some(v) => (format!("note · {}", v.title), b.text.to_string()),
                            None => (b.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "untitled".into()), b.text.to_string()),
                        });
                    }
                }
            }
        }
        if on.contains(&Ctx::Memory) {
            g.memory = Some(read_memory());
        }
        g
    }

    pub(crate) fn request_page_text(&self) -> Option<PageRequest> {
        let tab = self.tabs.get(self.active)?;
        let (_, Some(Pane::Web(w))) = tab.panes() else { return None };
        let state = w.tab.shared.borrow();
        let mut request = PageRequest {
            source: std::rc::Rc::downgrade(&w.tab.shared),
            document: state.opened_at,
            title: state.title.clone(),
            url: state.url.clone(),
            began: crate::clock::now(),
            id: None,
        };
        let readable = state.native.is_none() && !state.gone && !state.closing && !state.loading;
        drop(state);
        if readable {
            request.id = Some(w.tab.eval_reply(crate::reader::EXTRACT_JS));
        }
        Some(request)
    }

    /// The chips row above the field: the context icons, then the skills.
    /// Returns the row's height and the hits it made.
    pub(crate) fn draw_ask_chips(&mut self, scene: &mut Scene, ctx: &[Ctx], x0: f32, y: f32, w: f32) -> (f32, Vec<(Rect, crate::ask::AskHit)>) {
        let mut hits = Vec::new();
        let t = self.theme.clone();
        let ink = t.ink;
        let (mx, my) = self.mouse;
        let gap = self.px(4.);
        let h = self.px(23.);
        let cols = if w < self.px(211.) { 2 } else { 3 };
        let column = ((w + gap) / cols as f32 - gap).max(1.);
        let label = Style {tracking: 0., ..self.label()};
        let isz = self.px(12.);
        let labels = ["Shell", "Output", "Page", "Tabs", "Editor", "Memory"];
        for (i, (c, word)) in Ctx::ALL.into_iter().zip(labels).enumerate() {
            let on = ctx.contains(&c);
            let left = x0 + (i % cols) as f32 * (column + gap);
            let top = y + (i / cols) as f32 * (h + gap);
            let hit = Rect::new(left, top, column, h);
            let hot = hit.contains(mx, my);
            if on || hot {
                scene.rect(hit, if on { ink } else { t.tint });
            }
            let color = if on { self.paper() } else { ink };
            scene.outline(hit, self.px(1.), if on || hot { ink } else { fade(ink, 0.28) });
            let icon = column >= self.px(72.);
            let name = self.fit_as_is(label, word, (column-self.px(if icon { 26. } else { 6. })).max(0.));
            let text_w = self.fonts.measure_as_is(label, &name);
            let extra = if icon { isz+self.px(6.) } else { 0. };
            let start = (left+(column-text_w-extra)/2.).round();
            if icon {
                self.fonts.draw_icon(scene,c.icon(),isz,start,(top+(h-isz)/2.).round(),color);
            }
            self.fonts.draw_as_is(scene, Style { color, ..label }, start+extra, top+h/2.+self.px(4.), &name);
            if hot {
                scene.hline(hit.x,hit.bottom()-self.px(2.),column,self.px(2.),self.surface.signal);
                self.tip_words(hit, c.words());
            }
            hits.push((hit, crate::ask::AskHit::Ctx(c)));
        }
        let rows = Ctx::ALL.len() / cols;
        let used = (h + gap) * rows as f32;
        let skills = self.skills.clone();
        if !skills.is_empty() {
            let y = y + used;
            let mut x = x0 + self.px(3.);
            let gap = self.px(15.);
            let label = self.label();
            for (i, sk) in skills.iter().enumerate() {
                let word = sk.name.to_uppercase();
                let ww = self.fonts.measure(label, &word);
                if x + ww > x0 + w {
                    break;
                }
                let hit = Rect::new(x - self.px(4.0), y, ww + self.px(8.0), h);
                let hot = hit.contains(mx, my);
                self.fonts.draw(scene, Style { color: if hot { ink } else { t.dim }, ..label }, x, y + h / 2.0 + self.px(5.0), &word);
                if hot {
                    let words = sk.prompt.chars().take(60).collect::<String>();
                    self.tip_words(hit, &words);
                }
                hits.push((hit, crate::ask::AskHit::Skill(i)));
                x += ww + gap;
            }
        }
        (used + if skills.is_empty() { 0. } else { h }, hits)
    }
}

#[allow(dead_code)]
fn _unused(_: Instant) {}

/// A CDP message ID is scoped to a browser. A matching number in another
/// split or on a replacement document does not identify our source.
pub(crate) struct PageRequest {
    source: std::rc::Weak<std::cell::RefCell<crate::browser::Shared>>,
    document: Option<Instant>,
    title: String,
    url: String,
    began: Instant,
    id: Option<i32>,
}

impl PageRequest {
    pub(crate) fn poll(&self, sibling: Option<&Pane>) -> Option<Result<(String, String, String), &'static str>> {
        let Some(Pane::Web(w)) = sibling else {
            return Some(Err("The page is no longer beside this shell. Nothing sent."));
        };
        let Some(id) = self.id else {
            return Some(Err("Page unavailable. Wait for it to load or deselect Page and retry. Nothing sent."));
        };
        if !self.source.upgrade().is_some_and(|s| std::rc::Rc::ptr_eq(&s, &w.tab.shared)) {
            return Some(Err("The page was replaced. Nothing sent."));
        }
        let state = w.tab.shared.borrow();
        if state.opened_at != self.document || state.url != self.url || state.gone || state.closing
            || state.loading || state.native.is_some() {
            return Some(Err("The page changed. Review it and ask again. Nothing sent."));
        }
        drop(state);
        if let Some(reply) = w.tab.take_reply(id) {
            return Some(page_text(&reply)
                .map(|text| (self.title.clone(), self.url.clone(), text))
                .ok_or("No readable page text. Deselect Page and retry. Nothing sent."));
        }
        (crate::clock::since(self.began).as_millis() >= 1500)
            .then_some(Err("Page text timed out. Retry or deselect Page. Nothing sent."))
    }
}

fn page_text(reply: &serde_json::Value) -> Option<String> {
    if reply.get("exceptionDetails").is_some() { return None; }
    // CEF's DevTools observer has already removed the outer CDP envelope.
    let json = reply.pointer("/result/value")?.as_str()?;
    let article = crate::reader::Article::parse(json)?;
    use crate::reader::Block;
    let text = article.blocks.into_iter().filter_map(|block| match block {
        Block::Heading(_, s) | Block::Para(s) | Block::Pre(s) | Block::Item(s) | Block::Quote(s) => Some(s),
        _ => None,
    }).collect::<Vec<_>>().join("\n");
    (!text.trim().is_empty()).then_some(text)
}

#[test]
fn page_context_uses_the_cef_reply_body_and_rejects_unreadable_results() {
    use serde_json::json;
    let article = json!({"blocks":[{"t":"h","x":"A"},{"t":"p","x":"B"}]}).to_string();
    let reply = json!({"result":{"type":"string","value":article}});
    assert_eq!(page_text(&reply).as_deref(), Some("A\nB"));
    assert!(page_text(&json!({"exceptionDetails":{},"result":{"value":article}})).is_none());
    assert!(page_text(&json!({"result":{"value":"{}"}})).is_none());
    assert!(page_text(&json!({"result":{"value":"{\"blocks\":[]}"}})).is_none());
}
