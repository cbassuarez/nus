//! Little nus: a link from another app opens here, in a small floating
//! window with the current frame and one page — keep it (Ctrl+Shift+O) and it
//! becomes a tab in the main window; Esc and it is gone. Also the single-
//! instance handoff that makes that possible, and default-browser
//! registration (Windows; the others are noted).

use std::io::{BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use nus_render::text::icons;
use nus_render::theme::metric as m;
use nus_render::{Rect, Scene, Style, Target, Theme};
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::Window;

use crate::app::{Caps, App, KeyIn, Pane, WebPane};

// ── Single instance ──────────────────────────────────────────────────────
// The first instance listens on a loopback port written to
// profile/instance; a second one hands its URLs over and exits. v1 moves
// this to a named pipe / unix socket; all requests use authenticated JSON lines.

pub enum Claim {
    /// We are the instance: URLs from later launches arrive here; the
    /// port other processes reach us on.
    Primary(Receiver<Inbound>, u16, Sender<Inbound>),
}

fn instance_file() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_default().join("profile").join("instance")
}

/// What the instance port delivers: a URL to open (or "raise"), or a
/// remote-control request with its reply channel.
pub enum Inbound {
    Url(String),
    Request(crate::remote::Request),
}

/// Claim the instance, handing `urls` to a running one if there is one.
pub fn handoff(urls: &[String]) -> bool {
    if let Ok(instance) = std::fs::read_to_string(instance_file()) {
        let mut lines = instance.lines();
        let port = lines.next().unwrap_or("").parse::<u16>().unwrap_or(0);
        let token = lines.next().unwrap_or("");
        if !token.is_empty() {
            let addr = std::net::SocketAddr::from(([127,0,0,1],port));
            if let Ok(mut s) = TcpStream::connect_timeout(&addr, crate::security::IO_TIMEOUT) {
                let _ = s.set_read_timeout(Some(crate::security::IO_TIMEOUT));
                let _ = s.set_write_timeout(Some(crate::security::IO_TIMEOUT));
                let request = serde_json::json!({"token":token,"cmd":"__handoff","args":urls,"protocol":nus_compat::CLI_PROTOCOL});
                if writeln!(s, "{request}").is_ok() {
                    if let Ok(Some(reply)) = crate::security::line(&mut BufReader::new(s), 4096, Instant::now()+crate::security::IO_TIMEOUT) {
                        if serde_json::from_str::<serde_json::Value>(&reply).ok().is_some_and(|v| v["ok"] == true) { return true; }
                    }
                }
            }
        }
    }
    false
}

/// Called only while holding the profile lifetime lock.
pub fn claim(urls: &[String]) -> Claim {
    let token = crate::remote::new_token();
    let (rx, port, tx) = listen(urls, token.clone());
    if port != 0 {
        let _ = std::fs::create_dir_all(instance_file().parent().unwrap());
        // The port on the first line, the token on the second; the CLI reads both.
        if let Err(e) = crate::security::write_secret(&instance_file(), format!("{port}\n{token}\n").as_bytes()) {
            tracing::error!("Could not publish owner-only instance credentials: {e}");
        }
    }
    Claim::Primary(rx, port, tx)
}

/// Listen on loopback for authenticated launch handoff and remote-control
/// requests (JSON lines carrying the token); `urls` are queued first.
pub fn listen(urls: &[String], token: String) -> (Receiver<Inbound>, u16, Sender<Inbound>) {
    let (tx, rx) = channel();
    let tx_out = tx.clone();
    for u in urls {
        let _ = tx.send(Inbound::Url(u.clone()));
    }
    let mut port = 0;
    match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => {
            port = l.local_addr().map(|a| a.port()).unwrap_or(0);
            std::thread::spawn(move || {
                for conn in l.incoming().flatten() {
                    let Some(permit) = crate::security::Connection::acquire() else { continue };
                    let tx = tx.clone();
                    let token = token.clone();
                    std::thread::spawn(move || {
                        let _permit = permit;
                        let _ = conn.set_read_timeout(Some(crate::security::IO_TIMEOUT));
                        let _ = conn.set_write_timeout(Some(crate::security::IO_TIMEOUT));
                        use std::io::Write as _;
                        let mut w = match conn.try_clone() {
                            Ok(w) => w,
                            Err(_) => return,
                        };
                        let mut r = BufReader::new(conn);
                        for _ in 0..256 {
                            let Ok(Some(line)) = crate::security::line(&mut r, crate::security::MAX_REQUEST, Instant::now()+crate::security::IO_TIMEOUT) else { break };
                            if line.starts_with('{') {
                                let v: serde_json::Value = match serde_json::from_str(&line) {
                                    Ok(v) => v,
                                    Err(e) => {
                                        let _ = writeln!(w, "{}", serde_json::json!({ "ok": false, "error": format!("bad json: {e}") }));
                                        continue;
                                    }
                                };
                                if !crate::security::token_matches(&token, v.get("token").and_then(|t| t.as_str()).unwrap_or("")) {
                                    let _ = writeln!(w, "{}", serde_json::json!({ "ok": false, "error": "bad token" }));
                                    break;
                                }
                                if !nus_compat::protocol_matches(v.get("protocol"), nus_compat::CLI_PROTOCOL) {
                                    let _ = writeln!(w, "{}", serde_json::json!({"ok":false,"error":"CLI_PROTOCOL_MISMATCH: use the CLI bundled with this nus", "protocol":nus_compat::CLI_PROTOCOL}));
                                    break;
                                }
                                let cmd = v.get("cmd").and_then(|c| c.as_str()).unwrap_or("").to_string();
                                let args = v.get("args").cloned().unwrap_or(serde_json::Value::Null);
                                // Both a hand and a one-time MCP read need a human decision.
                                let read = cmd == "page" && (args["_mcp"] == true || args["who"].is_string()) && args["what"] != "open";
                                let patience = if cmd == "hands" || read { 180 } else { 10 };
                                if cmd == "__handoff" {
                                    let Some(urls) = args.as_array().filter(|a| a.len() <= 128) else { break };
                                    if urls.iter().any(|u| !u.as_str().is_some_and(|u| u.starts_with("file://") || crate::app::strict_url(u).is_some())) { break; }
                                    if urls.is_empty() { let _ = tx.send(Inbound::Url("raise".into())); }
                                    for u in urls { let _ = tx.send(Inbound::Url(u.as_str().unwrap().into())); }
                                    let _ = writeln!(w, "{{\"ok\":true}}");
                                    break;
                                }
                                let (reply_tx, reply_rx) = channel();
                                if tx.send(Inbound::Request(crate::remote::Request { cmd, args, reply: reply_tx, origin: crate::remote::Origin::Cli })).is_err() {
                                    break;
                                }
                                // A hand may wait on the user; the rest answers within seconds.
                                match reply_rx.recv_timeout(std::time::Duration::from_secs(patience)) {
                                    Ok(answer) => {
                                        let _ = writeln!(w, "{answer}");
                                    }
                                    Err(_) => {
                                        let _ = writeln!(w, "{}", serde_json::json!({ "ok": false, "error": "no answer" }));
                                    }
                                }
                                continue;
                            }
                            // Launch handoff uses authenticated JSON too.
                            break;
                        }
                    });
                }
            });
        }
        Err(e) => tracing::warn!("single instance: {e}"),
    }
    (rx, port, tx_out)
}

/// URLs on the command line (anything that parses as http(s) or a bare host).
/// URLs and files from the command line: `composite <url>` opens a little
/// window, `composite <file>` opens the editor (as `file://…`).
pub fn urls_from_args() -> Vec<String> {
    std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .filter_map(|a| {
            let p = std::path::Path::new(&a);
            if p.is_file() {
                let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
                let abs = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
                return Some(format!("file://{abs}"));
            }
            crate::app::strict_url(&a).or_else(|| if a.starts_with("http") { Some(a.clone()) } else { None })
        })
        .collect()
}

// ── The little window ────────────────────────────────────────────────────

pub struct Little {
    pub window: Arc<Window>,
    pub target: Target,
    pub scene: Scene,
    pub pane: WebPane,
    pub focused: bool,
    pub last_frame: Instant,
    pub mods: winit::keyboard::ModifiersState,
    pub(crate) clear: nus_render::Color,
    layout: LittleLayout,
    pub menu: crate::page_menu::LittleMenu,
    clicks: crate::clicks::Counter,
    /// Only buttons whose press reached Chromium can drag or release there.
    buttons: u32,
    /// Repeats and releases belong to the target that got the press.
    page_keys: std::collections::HashSet<PhysicalKey>,
    hovering: bool,
    /// The two actions shown in the request bar.
    prompt: Option<(Rect, Rect)>,
    /// The particular beforeunload question visible to the user and when it appeared.
    leave_shown: Option<(String, Instant)>,
}

pub const LITTLE_W: f64 = 560.0;
pub const LITTLE_H: f64 = 720.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct LittleLayout {
    scale: f32,
    header: Rect,
    page: Rect,
    keep: Rect,
    close: Rect,
}

impl LittleLayout {
    fn new(size: (u32, u32), scale: f32, surface: &crate::surface::Surface) -> Self {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (top, right, bottom, left) = surface.frame_insets(surface.frame_extent(surface.material, scale));
        let header = Rect::new(left, top, (w - left - right).max(1.0), (34.0 * scale).round());
        let page = Rect::new(left, header.bottom(), header.w, (h - header.bottom() - bottom).max(1.0));
        let button = |end: f32, width: f32| {
            let width = (width * scale).round();
            Rect::new(end - width, top, width, header.h)
        };
        let close = button(header.right(), 30.0);
        let keep = button(close.x, 38.0);
        Self { scale, header, page, keep, close }
    }
}

fn page_point(page: Rect, scale: f32, (x, y): (f32, f32)) -> (i32, i32) {
    (((x - page.x) / scale).floor() as i32, ((y - page.y) / scale).floor() as i32)
}

/// Pair releases with page presses. In particular, dragging the header
/// and letting go over a link must not send that link a mouse-up.
fn page_button(buttons: &mut u32, button: MouseButton, pressed: bool) -> Option<cef::MouseButtonType> {
    use cef::sys::cef_event_flags_t as Flags;
    let (button, flag) = match button {
        MouseButton::Left => (cef::MouseButtonType::LEFT, Flags::CEF_EVENTFLAG_LEFT_MOUSE_BUTTON),
        MouseButton::Right => (cef::MouseButtonType::RIGHT, Flags::CEF_EVENTFLAG_RIGHT_MOUSE_BUTTON),
        MouseButton::Middle => (cef::MouseButtonType::MIDDLE, Flags::CEF_EVENTFLAG_MIDDLE_MOUSE_BUTTON),
        _ => return None,
    };
    let bit = flag.0 as u32;
    if pressed {
        *buttons |= bit;
    } else if *buttons & bit != 0 {
        *buttons &= !bit;
    } else {
        return None;
    }
    Some(button)
}

impl Little {
    fn native(&self) -> bool {
        let s = self.pane.tab.shared.borrow();
        s.native.is_some() || s.native_ask.is_some()
    }

    fn leave_page(&mut self) {
        if std::mem::take(&mut self.hovering) {
            self.pane.tab.mouse_move(-1, -1, crate::app::cef_mods(self.mods), true);
        }
    }

    fn reset_input(&mut self) {
        self.menu.close();
        self.buttons = 0;
        self.page_keys.clear();
        self.clicks = Default::default();
        self.mods = Default::default();
        self.pane.wheel_carry = (0.0, 0.0);
        self.leave_page();
    }

    fn on_permission_band(&self, pos: (f32, f32)) -> bool {
        !self.pane.perm_hits.is_empty() && self.pane.page.contains(pos.0, pos.1)
            && pos.1 < self.pane.page.y + (m::PANE_HEADER * self.window.scale_factor() as f32).round()
    }

    pub(crate) fn document_blocked(&self) -> bool {
        self.menu.is_open() || self.request().is_some()
    }

    fn request(&self) -> Option<&'static str> {
        let s = self.pane.tab.shared.borrow();
        if s.dialog.is_some() { Some("THE PAGE ASKS FOR A REPLY") }
        else if s.external.is_some() { Some("OPEN ANOTHER APP?") }
        else if s.print_asked { Some("PRINT THIS PAGE?") }
        else if s.transcript().is_some() { Some("PAGE NEEDS ATTENTION") }
        else if self.prompt.is_some() && s.permission.is_some() { Some("PERMISSION REQUEST") }
        else { None }
    }

    /// Only Chromium's leave/reload question has a Stay action. A site's
    /// confirm or sign-in still needs the full window to accept it.
    fn leave_action(&self) -> Option<(&'static str, String)> {
        let s = self.pane.tab.shared.borrow();
        s.dialog.as_ref()?;
        let page = s.overlay.as_ref()?;
        if !page.acts.iter().any(|a| a.verb == "stay") { return None; }
        let action = if page.acts.iter().any(|a| a.verb == "reload") { "RELOAD" } else { "LEAVE" };
        Some((action, page.token.clone()))
    }

    fn confirm_leave(&mut self) {
        // Match the main window's hold and reject a stale button press.
        let Some((_, token)) = self.leave_action() else { return };
        let Some((shown, at)) = &self.leave_shown else { return };
        if token != *shown || crate::clock::since(*at) < crate::page_dialog::HOLD { return; }
        self.leave_shown = None;
        self.prompt = None;
        self.pane.tab.answer_dialog(true, &[]);
    }

    fn dismiss_request(&mut self) -> bool {
        self.leave_shown = None;
        self.prompt = None;
        let mut s = self.pane.tab.shared.borrow_mut();
        if s.dialog.is_some() {
            drop(s);
            self.pane.tab.answer_dialog(false, &[]);
        } else if s.external.take().is_none() && !std::mem::take(&mut s.print_asked) {
            if s.permission.is_none() || s.transcript().is_some() { return false; }
            drop(s);
            self.pane.tab.answer_permission(false);
        }
        true
    }
}

impl App {
    /// A URL handed in from outside: open it little, or raise the window.
    pub fn open_little(&mut self, url: &str) {
        if url == "raise" {
            crate::background_check::focus(&self.window);
            return;
        }
        // A requested URL is more important than a decorative introduction.
        if self.splash.is_some() { self.finish_arrival(); self.splash = None; }
        if let Some(p) = url.strip_prefix("file://") {
            // A proper file URL (percent-encoded, file:///C:/… on Windows),
            // or the bare form an older launch wrote.
            let path = url::Url::parse(url).ok().and_then(|u| u.to_file_path().ok()).unwrap_or_else(|| std::path::PathBuf::from(p));
            self.open_from_system(&path);
            crate::background_check::focus(&self.window);
            return;
        }
        if self.behavior.outside == crate::settings::Outside::NewTab {
            self.open_url_by_other(url);
            crate::background_check::focus(&self.window);
            return;
        }
        // Reuse the little window if it is up; else ask the host for one.
        if let Some(l) = self.little.as_mut() {
            if l.request().is_some() {
                // Do not navigate away from a question the user has yet to answer.
                return self.open_url_by_other(url);
            }
            l.reset_input();
            l.prompt = None;
            l.pane.tab.load(url);
            l.pane.tab.focus(!l.native());
            crate::background_check::restore(&l.window);
            crate::background_check::focus(&l.window);
            return;
        }
        if self.little_request.is_some() {
            // Do not overwrite an earlier URL whose window is still being made.
            self.open_url_by_other(url);
        } else {
            self.little_request = Some(url.to_string());
        }
    }

    /// A file the system handed nus: a PDF in Chromium's viewer, the kinds
    /// nus reads in its viewers (FILE VIEWERS), anything else in the editor.
    fn open_from_system(&mut self, path: &std::path::Path) {
        if crate::default_browser::files::Doc::of(path) == Some(crate::default_browser::files::Doc::Pdf) && !crate::private::enabled() {
            if let Ok(url) = path.canonicalize().map_err(|_| ()).and_then(|p| url::Url::from_file_path(p)) {
                self.open_url(url.as_str(), true);
                return;
            }
        }
        if !self.open_document(path, false) {
            self.open_file(path, false);
        }
    }

    pub fn attach_little(&mut self, window: Arc<Window>, url: &str) {
        let Ok(target) = self.gpu.target(window.clone()) else { return };
        let Some(pane) = self.new_web_pane(url) else { return };
        window.set_ime_allowed(true);
        self.little_pos = (-1.0, -1.0);
        let layout = LittleLayout::new(target.size, window.scale_factor() as f32, &self.surface);
        let mut l = Little {
            layout,
            clear: [0.0; 4],
            window,
            target,
            scene: Scene::new(),
            pane,
            focused: true,
            last_frame: crate::clock::now(),
            mods: Default::default(),
            clicks: Default::default(),
            menu: Default::default(),
            buttons: 0,
            page_keys: Default::default(),
            hovering: false,
            prompt: None,
            leave_shown: None,
        };
        crate::background_check::show(&l.window);
        crate::background_check::focus(&l.window);
        Self::little_layout(&mut l, layout);
        l.pane.tab.focus(!l.native());
        self.little = Some(l);
    }

    fn little_layout(l: &mut Little, layout: LittleLayout) {
        l.layout = layout;
        l.menu.close();
        l.prompt = None;
        let LittleLayout { page, scale, .. } = layout;
        l.pane.rect = page;
        l.pane.page = page;
        {
            let mut s = l.pane.tab.shared.borrow_mut();
            s.origin = (page.x, page.y);
            if let Ok(p) = l.window.outer_position() {
                s.window_pos = (p.x, p.y);
            }
        }
        l.pane.tab.set_scale(scale);
        l.pane.tab.resized((page.w / scale).floor().max(1.0), (page.h / scale).floor().max(1.0));
    }

    /// A popup is already a live Chromium document. Preserve its opener
    /// (sign-ins depend on this) and give it a tab in the main window.
    fn little_links(&mut self, l: &Little) {
        let mut s = l.pane.tab.shared.borrow_mut();
        if s.opened.is_empty() && s.popup.is_none() && s.link_open.is_empty() && s.opens.is_empty() { return; }
        let (ready, pending): (Vec<_>, Vec<_>) =
            std::mem::take(&mut s.opened).into_iter().partition(|c| c.borrow().adopted.is_some());
        s.opened = pending;
        let links = std::mem::take(&mut s.link_open);
        let popup = s.popup.take();
        let opens = std::mem::take(&mut s.opens);
        drop(s);
        for (url, window) in links {
            if window {
                self.new_window_urls.push(url);
                self.new_window_request = true;
            } else {
                self.open_url_behind_in(&url, &l.pane.container);
            }
        }
        for child in ready {
            let viewer = child.borrow().viewer.clone();
            if let Ok(mut config) = viewer.write() { *config = self.viewer_config(); }
            if let Some(tab) = crate::browser::BrowserTab::adopt(child) {
                let pane = self.pane_for(tab, &l.pane.container);
                self.show_little_tab(pane);
            }
        }
        for url in popup.into_iter().chain(opens.into_iter().map(|(url, _)| url)) {
            if let Some(pane) = self.new_web_pane_in(&url, &l.pane.container) {
                self.show_little_tab(pane);
            }
        }
    }

    /// Draw the current frame, title, controls and live page.
    pub fn little_frame(&mut self) {
        let Some(mut l) = self.little.take() else { return };
        if crate::clock::since(l.last_frame).as_millis() < 16 {
            self.little = Some(l);
            return;
        }
        l.last_frame = crate::clock::now();
        self.little_links(&l);
        let gone = { let s = l.pane.tab.shared.borrow(); s.gone || s.download_only };
        if gone { return; }
        // A live Look change can move the page without an OS resize event.
        let scale = l.window.scale_factor() as f32;
        let layout = LittleLayout::new(l.target.size, scale, &self.surface);
        if layout != l.layout { Self::little_layout(&mut l, layout); }
        // WebKit creates a real subview. It must be attached to this
        // window, not whichever main window happened to pump last.
        crate::webkit::set_host(&l.window);
        l.pane.tab.tend_native();
        crate::webkit::set_host(&self.window);
        l.pane.tab.begin_frame();
        // Helpers for labels, popups and the frame use the drawing window's scale.
        let saved = std::mem::replace(&mut self.scale, scale);
        self.paint_little(&mut l);
        self.scale = saved;
        crate::app::upload_glyphs(&mut self.fonts, &self.gpu, &mut self.dirty);
        l.window.pre_present_notify();
        self.gpu.render(&mut l.target, &l.scene, l.clear);
        self.little = Some(l);
    }

    fn paint_little(&mut self, l: &mut Little) {
        let LittleLayout { scale, header, keep, close, .. } = l.layout;
        let head = header.h;
        let t: Theme = self.theme.clone();
        let ink = t.ink;
        let frame = self.window_frame(&l.target, self.surface.material, header.y, false);
        l.scene.clear();
        frame.ground(&mut l.scene);
        l.clear = frame.clear;
        l.prompt = None;
        let mut request = l.request();
        let (title, url, bind, painted) = {
            let s = l.pane.tab.shared.borrow();
            if let Some(n) = &s.native {
                n.place(l.pane.page, l.pane.page);
                n.show(request.is_none());
            }
            (s.title.clone(), s.url.clone(), s.bind.clone(), s.paint_size)
        };
        let label = self.label();
        let base = header.y + head / 2.0 + label.px / 2.0 - self.px(2.0);
        let isz = self.px(16.0);
        let mut x = header.x + self.px(14.0);
        self.fonts.draw_icon(&mut l.scene, icons::GLOBE, isz, x, base - isz + 2.0 * scale, ink);
        x += isz + 8.0 * scale;
        let shown = if title.is_empty() { url } else { title };
        let maxw = keep.x - 14.0 * scale - x;
        let text = self.fit(label, shown.caps(), maxw.max(0.0));
        self.fonts.draw(&mut l.scene, label, x, base, &text);
        // Keep: arrow-square-in. Close: x.
        self.fonts.draw_icon(&mut l.scene, icons::OPEN_EXTERNAL, isz, keep.x + 8.0 * scale, base - isz + 2.0 * scale, ink);
        self.fonts.draw_icon(&mut l.scene, icons::CLOSE, isz, close.x + 7.0 * scale, base - isz + 2.0 * scale, ink);
        let rule = self.px(m::HAIRLINE);
        l.scene.hline(header.x, header.bottom() - rule, header.w, rule, ink);
        // Page.
        l.scene.rect(l.pane.page, t.page);
        if let Some(b) = bind {
            l.scene.texture(l.pane.painted_rect(painted), b, Some(l.pane.page));
            l.scene.layer(None);
        }
        if request.is_none() && !l.native() {
            self.draw_page_popups(&mut l.scene, &mut l.pane);
            // A long origin must not put Deny outside the window or leave
            // a partial, clickable permission prompt behind the banner.
            if l.pane.perm_hits.iter().any(|(chip, _)| chip.right() > l.pane.page.right()) {
                l.pane.perm_hits.clear();
                request = Some("PERMISSION REQUEST");
            }
        }
        let leave = l.leave_action();
        if leave.is_none() { l.leave_shown = None; }
        if let Some(text) = request {
            l.menu.close();
            l.buttons = 0;
            let page = l.pane.page;
            let bar = Rect::new(page.x, page.y, page.w, head);
            l.scene.rect(bar, ink);
            let style = Style { color: t.paper, ..label };
            let by = bar.y + base - header.y;
            let (text, primary, dismiss) = if let Some((action, token)) = leave {
                if l.leave_shown.as_ref().is_none_or(|(shown, _)| *shown != token) {
                    l.leave_shown = Some((token, crate::clock::now()));
                }
                ("UNSAVED CHANGES MAY BE LOST", action, "STAY")
            } else {
                let s = l.pane.tab.shared.borrow();
                let dismiss = if s.dialog.is_none() && s.external.is_none() && !s.print_asked && s.permission.is_none() { "CLOSE" } else { "DISMISS" };
                (text, "OPEN IN NUS", dismiss)
            };
            let mut right = bar.right() - 8.0 * scale;
            let mut button = |word: &str| {
                let width = self.fonts.measure(style, word) + 18.0 * scale;
                let hit = Rect::new(right - width, bar.y + 4.0 * scale, width, head - 8.0 * scale);
                l.scene.outline(hit, scale, t.paper);
                self.fonts.draw(&mut l.scene, style, hit.x + 9.0 * scale, by, word);
                right = hit.x - 8.0 * scale;
                hit
            };
            let cancel = button(dismiss);
            let accept = button(primary);
            if let Some((_, at)) = &l.leave_shown {
                let ready = crate::clock::since(*at).as_secs_f32() / crate::page_dialog::HOLD.as_secs_f32();
                if ready < 1.0 { l.scene.hline(accept.x, accept.bottom() - 3.0 * scale, accept.w * ready, scale, t.paper); }
            }
            l.prompt = Some((accept, cancel));
            let x = bar.x + self.px(12.0);
            let shown = self.fit(style, text, (right - x).max(0.0));
            self.fonts.draw(&mut l.scene, style, x, by, &shown);
        } else if l.pane.perm_hits.is_empty() {
            self.draw_little_menu(l);
        } else {
            l.menu.close();
        }
        // The page reaches the bottom of this window. Keep its texture under
        // the curved stroke, including when the window is inactive.
        l.scene.layer(None);
        frame.edge(self, &mut l.scene);
        l.scene.finish();
    }

    /// Keep: the page becomes a tab in the main window.
    pub fn keep_little(&mut self) {
        let Some(mut l) = self.little.take() else { return };
        if l.leave_action().is_some() { l.dismiss_request(); }
        l.reset_input();
        let moved = l.pane.tab.shared.borrow_mut().native.as_mut().is_none_or(|n| n.rehome(&self.window));
        if !moved {
            self.little = Some(l);
            return;
        }
        self.show_little_tab(l.pane);
    }

    fn show_little_tab(&mut self, pane: WebPane) {
        if let Ok(p) = self.window.outer_position() {
            pane.tab.shared.borrow_mut().window_pos = (p.x, p.y);
        }
        let tab = self.make_tab(Pane::Web(pane), None);
        let at = self.add_tab(tab);
        self.activate(at);
        self.hatch_state.main_hidden = false;
        crate::background_check::show(&self.window);
        crate::background_check::restore(&self.window);
        crate::background_check::focus(&self.window);
        self.dirty = true;
    }

    pub fn close_little(&mut self) {
        let Some(l) = self.little.as_mut() else { return };
        if l.leave_action().is_some() { return; }
        l.reset_input();
        if l.pane.tab.shared.borrow().dialog.is_some() { l.dismiss_request(); }
        // Keep the live browser for an asynchronous leave question. On
        // approval little_frame sees gone, and on Stay the next close can retry.
        let gone = l.pane.tab.shared.borrow().gone;
        if gone || l.native() || l.pane.tab.ask_to_close() { self.little = None; }
    }

    // Events from the little window.

    pub fn little_resized(&mut self, w: u32, h: u32) {
        let Some(mut l) = self.little.take() else { return };
        l.target.resize(&self.gpu.device, w, h);
        let layout = LittleLayout::new(l.target.size, l.window.scale_factor() as f32, &self.surface);
        Self::little_layout(&mut l, layout);
        self.little = Some(l);
    }

    pub fn little_moved(&mut self, x: i32, y: i32) {
        if let Some(l) = self.little.as_mut() {
            l.pane.tab.shared.borrow_mut().window_pos = (x, y);
        }
    }

    pub fn little_focus(&mut self, f: bool) {
        if let Some(l) = self.little.as_mut() {
            l.focused = f;
            if !f { l.reset_input(); }
            l.pane.tab.focus(f && !l.native());
        }
    }

    pub fn little_modifiers(&mut self, m: winit::keyboard::ModifiersState) {
        if let Some(l) = self.little.as_mut() {
            l.mods = m;
        }
    }

    pub fn little_ime(&mut self, text: &str) {
        use cef::ImplBrowserHost;
        let Some(l) = self.little.as_ref() else { return };
        if text.is_empty() || !l.focused || l.menu.is_open() || l.native() || l.request().is_some() { return; }
        if let Some(host) = l.pane.tab.host() {
            // CEF requires a range pointer even for the current selection.
            // A null pointer drops the commit in the C API wrapper.
            let selection = cef::Range { from: u32::MAX, to: u32::MAX };
            host.ime_commit_text(Some(&text.into()), Some(&selection), 0);
        }
    }

    pub fn little_key(&mut self, ev: &KeyIn) {
        use crate::application_menu::Command;
        let Some(l) = self.little.as_mut() else { return };
        let pressed = ev.state == ElementState::Pressed;
        // Esc/Enter can dismiss a prompt on keydown. Its keyup must not
        // also clear a draft or submit the page that has just reappeared.
        let page_key = if pressed {
            !ev.repeat || l.page_keys.contains(&ev.physical_key)
        } else {
            l.page_keys.remove(&ev.physical_key)
        };
        if l.menu.key(ev, l.mods) { return; }
        let command = crate::field::command(l.mods) && !l.mods.alt_key();
        let shift = l.mods.shift_key();
        if pressed {
            if ev.logical_key == WKey::Named(NamedKey::Escape) && !l.pane.tab.shared.borrow().select.shown {
                if ev.repeat || l.request().is_some() && l.dismiss_request() { return; }
                if l.pane.tab.shared.borrow().permission.is_some() {
                    l.pane.tab.answer_permission(false);
                    return;
                }
                return self.close_little();
            }
            if command && (cfg!(target_os = "macos") || shift) && ev.physical_key == PhysicalKey::Code(KeyCode::KeyO) {
                return self.keep_little();
            }
            if command && ev.physical_key == PhysicalKey::Code(KeyCode::KeyW) {
                return self.close_little();
            }
            if ev.logical_key == WKey::Named(NamedKey::Enter) && l.leave_action().is_some() {
                if !ev.repeat {
                    if command { l.confirm_leave(); } else { l.dismiss_request(); }
                }
                return;
            }
            if l.request().is_some() { return; }
            let f5 = ev.logical_key == WKey::Named(NamedKey::F5);
            if f5 || command && ev.physical_key == PhysicalKey::Code(KeyCode::KeyR) {
                return self.little_command(if shift || f5 && command { Command::HardReload } else { Command::Reload });
            }
            if let Some(step) = crate::zoom::shortcut(ev, l.mods) {
                return self.little_command(match step { 1 => Command::ZoomIn, -1 => Command::ZoomOut, _ => Command::ZoomReset });
            }
            if l.mods.alt_key() && !l.mods.control_key() && !l.mods.super_key() {
                match ev.physical_key {
                    PhysicalKey::Code(KeyCode::ArrowLeft) => return l.pane.tab.back(),
                    PhysicalKey::Code(KeyCode::ArrowRight) => return l.pane.tab.forward(),
                    _ => {}
                }
            }
        }
        if page_key && !l.native() && l.request().is_none() {
            if pressed { l.page_keys.insert(ev.physical_key); }
            crate::app::forward_key(&l.pane.tab, ev, l.mods);
        }
    }

    pub fn little_mouse(&mut self, button: MouseButton, state: ElementState, pos: (f32, f32)) {
        let Some(l) = self.little.as_mut() else { return };
        let pressed = state == ElementState::Pressed;
        let (x, y) = pos;
        if l.menu.mouse(button, state, pos) {
            if !pressed { let _ = page_button(&mut l.buttons, button, false); }
            return;
        }
        if pressed && button == MouseButton::Left && y >= 0.0 && y < l.pane.rect.y {
            if l.layout.keep.contains(x, y) {
                return self.keep_little();
            }
            if l.layout.close.contains(x, y) {
                return self.close_little();
            }
            let _ = l.window.drag_window();
            return;
        }
        if let Some((accept, cancel)) = l.prompt {
            if pressed && button == MouseButton::Left {
                if accept.contains(x, y) {
                    if l.leave_shown.is_some() { return l.confirm_leave(); }
                    return self.keep_little();
                }
                if cancel.contains(x, y) && !l.dismiss_request() { return self.close_little(); }
            }
            return;
        }
        if l.native() || l.request().is_some() { return; }
        let scale = l.window.scale_factor() as f32;
        if pressed {
            if !l.pane.page.contains(x, y) { return; }
            if l.on_permission_band(pos) {
                if button == MouseButton::Left { l.pane.permission_click(x, y); }
                return;
            }
            if button == MouseButton::Back { return l.pane.tab.back(); }
            if button == MouseButton::Forward { return l.pane.tab.forward(); }
        }
        let Some(b) = page_button(&mut l.buttons, button, pressed) else { return };
        if pressed { l.pane.tab.focus(true); }
        let (lx, ly) = page_point(l.pane.page, scale, pos);
        let n = l.clicks.count(crate::clicks::id(button), pressed, x, y, 4.0 * scale, crate::window_resize::double_click_interval());
        l.pane.tab.mouse_click(lx, ly, crate::app::cef_mods(l.mods) | l.buttons, b, !pressed, n);
        if l.buttons == 0 && !l.pane.page.contains(x, y) { l.leave_page(); }
    }

    pub fn little_cursor(&mut self, pos: (f32, f32)) {
        let Some(l) = self.little.as_mut() else { return };
        if l.menu.motion(pos) || l.native() || l.request().is_some()
            || l.buttons == 0 && (l.on_permission_band(pos) || !l.pane.page.contains(pos.0, pos.1)) {
            return l.leave_page();
        }
        let (x, y) = page_point(l.pane.page, l.window.scale_factor() as f32, pos);
        l.hovering = true;
        l.pane.tab.mouse_move(x, y, crate::app::cef_mods(l.mods) | l.buttons, false);
    }

    pub fn little_cursor_left(&mut self) {
        let Some(l) = self.little.as_mut() else { return };
        self.little_pos = (-1.0, -1.0);
        if l.buttons == 0 { l.leave_page(); }
    }

    pub fn little_wheel(&mut self, delta: MouseScrollDelta, pos: (f32, f32)) {
        let Some(l) = self.little.as_mut() else { return };
        let scale = l.window.scale_factor() as f32;
        if l.menu.wheel(delta, pos, scale) || l.native() || l.request().is_some()
            || l.on_permission_band(pos) || !l.pane.page.contains(pos.0, pos.1) { return; }
        let (dx, dy) = crate::scrolling::page_wheel_units(delta, &mut l.pane.wheel_carry, scale, self.behavior.wheel_px);
        let (x, y) = page_point(l.pane.page, scale, pos);
        l.pane.tab.wheel(x, y, crate::app::cef_mods(l.mods) | l.buttons, dx, dy);
    }
}

#[cfg(test)]
mod little_tests {
    use super::*;

    #[test]
    fn header_buttons_and_page_share_the_applied_frame_insets() {
        use crate::surface::{Material, Shell, Surface};
        let mut surface = Surface {
            shell: Shell::Stroke, shell_width: 4.0, material: Material::Dither,
            dither_spread: 6.0, ..Default::default()
        };
        let a = LittleLayout::new((1120, 1440), 2.0, &surface);
        assert_eq!(a.header, Rect::new(20.0, 20.0, 1080.0, 68.0));
        assert_eq!(a.keep.right(), a.close.x);
        assert_eq!(a.close.right(), a.header.right());
        assert_eq!(a.page, Rect::new(20.0, 88.0, 1080.0, 1332.0));
        assert_eq!(page_point(a.page, a.scale, (140.0, 168.0)), (60, 40));

        surface.material = Material::Plain;
        surface.shell = Shell::Band;
        let b = LittleLayout::new((700, 900), 1.25, &surface);
        assert_eq!(b.header, Rect::new(0.0, 5.0, 700.0, 43.0));
        assert_eq!(b.page, Rect::new(0.0, 48.0, 700.0, 852.0));
        assert_eq!(b.close.right(), b.page.right());
    }

    #[test]
    fn page_input_uses_its_own_origin_and_display_scale() {
        let page = Rect::new(0.0, 76.0, 1120.0, 1364.0);
        assert_eq!(page_point(page, 2.0, (240.0, 120.0)), (120, 22));
        assert_eq!(page_point(page, 2.0, (12.0, 75.5)), (6, -1));
        assert_eq!(page_point(page, 2.0, (1119.0, 1439.0)), (559, 681));
    }

    #[test]
    fn only_page_presses_drag_and_their_releases_are_paired() {
        use MouseButton::*;
        let mut buttons = 0;
        assert!(page_button(&mut buttons, Left, false).is_none());
        assert!(page_button(&mut buttons, Left, true).is_some());
        assert_eq!(buttons, 16);
        assert!(page_button(&mut buttons, Right, true).is_some());
        assert_eq!(buttons, 16 | 64);
        assert!(page_button(&mut buttons, Right, false).is_some());
        assert_eq!(buttons, 16);
        assert!(page_button(&mut buttons, Left, false).is_some());
        assert_eq!(buttons, 0);
        assert!(page_button(&mut buttons, Left, false).is_none());
    }
}

// ── Login item ───────────────────────────────────────────────────────────

fn startup_link() -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(std::path::PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup\nus.lnk"))
}

/// macOS: a per-user LaunchAgent that opens the bundle at login.
fn launch_agent() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join("Library/LaunchAgents/dev.nus.app.login.plist"))
}

/// Linux: an XDG autostart entry.
fn autostart_entry() -> Option<std::path::PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(config.join("autostart/nus.desktop"))
}

/// Where this platform keeps the login entry.
fn login_entry() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "windows") { startup_link() } else if cfg!(target_os = "macos") { launch_agent() } else { autostart_entry() }
}

/// The LaunchAgent for `exe`. It opens the bundle, as Finder would, so the
/// app settles into its own profile; a bare binary (a development build)
/// runs as itself.
fn launch_agent_plist(exe: &str) -> String {
    let args: Vec<String> = match exe.find(".app/Contents/MacOS/") {
        Some(i) => vec!["/usr/bin/open".into(), "-a".into(), exe[..i + 4].to_string()],
        None => vec![exe.to_string()],
    };
    let args: String = args.iter().map(|a| format!("\n        <string>{}</string>", xml(a))).collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>dev.nus.app.login</string>
    <key>ProgramArguments</key>
    <array>{args}
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
</dict>
</plist>
"#)
}

#[cfg(all(test, target_os = "macos"))]
mod login_tests {
    #[test]
    fn launch_agent_opens_the_bundle_and_is_a_valid_plist() {
        let plist = super::launch_agent_plist("/Applications/nus & co.app/Contents/MacOS/nus");
        assert!(plist.contains("<string>/Applications/nus &amp; co.app</string>"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.plist");
        std::fs::write(&path, &plist).unwrap();
        assert!(nus_compat::command("plutil").arg("-lint").arg(&path).status().unwrap().success());
    }
}

pub fn login_item_registered() -> bool {
    login_entry().is_some_and(|p| p.exists())
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Start nus when you log in: a Startup shortcut (Windows), a LaunchAgent
/// (macOS) or an autostart entry (Linux). Off removes it; nothing else changes.
pub fn login_item(on: bool) -> Result<(), String> {
    let Some(entry) = login_entry() else { return Err("Couldn't find your user folder.".into()) };
    if !on {
        if cfg!(target_os = "macos") {
            let _ = nus_compat::command("launchctl").arg("unload").arg(&entry).output();
        }
        return match std::fs::remove_file(&entry) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(dir) = entry.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    if cfg!(target_os = "macos") {
        let plist = launch_agent_plist(&exe.to_string_lossy());
        return std::fs::write(&entry, plist).map_err(|e| e.to_string());
    }
    if !cfg!(target_os = "windows") {
        let desktop = format!("[Desktop Entry]\nType=Application\nName=nus\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n", exe.display());
        return std::fs::write(&entry, desktop).map_err(|e| e.to_string());
    }
    let link = entry;
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.Save()",
        link.display(),
        exe.display(),
        exe.parent().map(|p| p.display().to_string()).unwrap_or_default()
    );
    let out = nus_compat::command("powershell").args(["-NoProfile", "-Command", &script]).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

// ── Default browser ──────────────────────────────────────────────────────

/// Whether nus is registered as a browser choice (Windows: HKCU keys).
pub fn registered() -> bool {
    if !cfg!(target_os = "windows") {
        return false;
    }
    nus_compat::command("reg")
        .args(["query", r"HKCU\Software\RegisteredApplications", "/v", "nus"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Register nus with Windows as a browser (user scope, reversible), then
/// open Settings → Default apps so the user can pick it. Other OSes need
/// an app bundle / .desktop file (v1).
pub fn register() -> Result<(), String> {
    if !cfg!(target_os = "windows") {
        return Err("registration needs an app bundle (macOS) or .desktop file (Linux) — v1".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().to_string();
    let cmd = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    let steps: Vec<Vec<String>> = vec![
        vec![r"HKCU\Software\Classes\nusURL".into(), "/ve".into(), "/d".into(), "nus URL".into()],
        vec![r"HKCU\Software\Classes\nusURL".into(), "/v".into(), "URL Protocol".into(), "/d".into(), "".into()],
        vec![r"HKCU\Software\Classes\nusURL\DefaultIcon".into(), "/ve".into(), "/d".into(), icon.clone()],
        vec![r"HKCU\Software\Classes\nusURL\shell\open\command".into(), "/ve".into(), "/d".into(), cmd.clone()],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus".into(), "/ve".into(), "/d".into(), "nus".into()],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\DefaultIcon".into(), "/ve".into(), "/d".into(), icon],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\shell\open\command".into(), "/ve".into(), "/d".into(), format!("\"{exe}\"")],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\Capabilities".into(), "/v".into(), "ApplicationName".into(), "/d".into(), "nus".into()],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\Capabilities".into(), "/v".into(), "ApplicationDescription".into(), "/d".into(), "terminal and browser".into()],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\Capabilities\URLAssociations".into(), "/v".into(), "http".into(), "/d".into(), "nusURL".into()],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\Capabilities\URLAssociations".into(), "/v".into(), "https".into(), "/d".into(), "nusURL".into()],
        vec![r"HKCU\Software\Clients\StartMenuInternet\nus\Capabilities\FileAssociations".into(), "/v".into(), ".html".into(), "/d".into(), "nusURL".into()],
        vec![r"HKCU\Software\RegisteredApplications".into(), "/v".into(), "nus".into(), "/d".into(), r"Software\Clients\StartMenuInternet\nus\Capabilities".into()],
    ];
    for s in steps {
        let mut args = vec!["add".to_string(), s[0].clone()];
        args.extend(s[1..].iter().cloned());
        args.push("/f".into());
        let out = nus_compat::command("reg").args(&args).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    }
    let _ = nus_compat::command("cmd").args(["/c", "start", "", "ms-settings:defaultapps"]).spawn();
    Ok(())
}

pub fn unregister() -> Result<(), String> {
    if !cfg!(target_os = "windows") {
        return Ok(());
    }
    for (key, value) in [
        (r"HKCU\Software\RegisteredApplications", Some("nus")),
        (r"HKCU\Software\Clients\StartMenuInternet\nus", None),
        (r"HKCU\Software\Classes\nusURL", None),
    ] {
        let mut args = vec!["delete", key];
        if let Some(v) = value {
            args.extend(["/v", v]);
        }
        args.push("/f");
        let _ = nus_compat::command("reg").args(&args).output();
    }
    Ok(())
}
