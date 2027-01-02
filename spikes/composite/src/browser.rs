//! CEF glue: windowless browser whose accelerated paints land in a wgpu
//! texture the compositor binds as a layer. Input is forwarded from winit.

use std::cell::RefCell;
use std::rc::Rc as StdRc;
use std::sync::Arc;

use cef::rc::Rc;
use cef::*;

/// Find in page as Chromium reports it. Each new search gets a larger
/// identifier from Chromium; an answer for an older one (still arriving
/// while the query changes) is dropped, so the count always belongs to
/// the query shown. Answers come in instalments until `last`.
#[derive(Clone, Debug, Default)]
pub struct FindState {
    /// The query and case the page was last asked.
    pub query: String,
    pub case: bool,
    /// The newest identifier seen; answers at or below `floor` are stale.
    pub newest: i32,
    pub floor: i32,
    pub count: i32,
    pub active: i32,
    /// Chromium has finished counting.
    pub last: bool,
    /// Where the current match is, in view coordinates (DIP).
    pub rect: Option<(i32, i32, i32, i32)>,
    /// When the page was asked, and whether it has answered since.
    pub asked: Option<std::time::Instant>,
    pub answered: bool,
    /// The page navigated since it was asked: its count is not this page's.
    pub changed: bool,
}

/// What the app reads each frame.
#[derive(Default)]
pub struct Shared {
    /// Only the source pane draws the PiP return control. Chromium's
    /// surrounding page stays live. WebKit moves its view into PiP.
    pub pip_source: bool,
    /// Download provenance (Finish Work, finish_work.rs). The user's own
    /// input into this page, as nus forwarded it: a page cannot make these.
    /// The watch reads it too: only a page you are waiting on is hung.
    pub gesture_at: Option<std::time::Instant>,
    /// The last main-frame navigation Chromium marked as a user gesture.
    pub nav_gesture_at: Option<std::time::Instant>,
    /// nus itself started a download for the user (Save image, and so on).
    pub nus_download_at: Option<std::time::Instant>,
    pub sleep_safe: bool,
    pub suspended: bool,
    /// The first load has finished (redirects before it are one page).
    pub settled: bool,
    /// Stable tab ID in this window. Sleep and restore discard the browser
    /// and its history, and with them permission to close on Back.
    pub opener_tab: Option<u64>,
    /// Chromium's back state can lag a main-frame address change. Protect
    /// that interval without counting redirects, replaceState, or Back as
    /// permanent evidence of another entry.
    pub address_changed: Option<std::time::Instant>,
    pub restore_scroll: Option<(f64,f64)>,
    pub capture_guard: bool,
    pub scroll_position: (f64,f64),
    pub viewer: crate::file_viewer::Shared,
    pub edit_source: Option<std::path::PathBuf>,
    pub save_reading: bool,
    /// ADD TO NOTE from the page's menu: the page's address and the words
    /// selected when the menu opened (notes_ui.rs).
    pub note_capture: Option<(String, String)>,
    /// Latest imported paint, bound for the quad pipeline.
    pub bind: Option<Arc<wgpu::BindGroup>>,
    pub paint_size: (u32, u32),
    pub title: String,
    pub url: String,
    pub loading: bool,
    /// Restored pages skip their initial ready sound, independent of app ticks.
    pub(crate) load_cue: crate::page_load_cue::PageLoadCue,
    pub(crate) navigation_at: Option<std::time::Instant>,
    pub requested_url: String,
    pub(crate) failed_url: Option<String>,
    /// 0..1 from on_loading_progress_change.
    pub progress: f64,
    /// Bumped on every accelerated paint; the app redraws when it changes.
    pub paints: u64,
    /// The page's dominant <video>, reported by the injected tracker.
    pub video: Option<Video>,
    /// Something in any reported frame (video or audio) is playing.
    pub media_playing: bool,
    /// Per-document-world reports: an empty iframe must not erase a player
    /// elsewhere, and transport must run in the selected player's world.
    pub(crate) video_frames: VideoFrames,
    pub next_msg: i32,
    /// Defaults last overridden for this Chromium target, for precise resets.
    pub(crate) web_fonts: Option<StdRc<crate::web_fonts::WebFonts>>,
    /// CDP target id of this page (for the DevTools frontend URL).
    pub target_id: Option<String>,
    pub target_msg: i32,
    /// Logical size CEF should render at; app sets it, view_rect reads it.
    pub size: (f32, f32),
    /// macOS: a size asked for before the first frame, applied after it.
    /// Shared-texture frames come from a capturer sized when the page is
    /// shown, and CEF holds every later resize until a frame arrives at the
    /// new size; resized before its first frame, a page never gets one and
    /// stays in its birth size, shrunk to fit.
    pub held_size: Option<(f32, f32)>,
    pub scale: f32,
    /// Page zoom is re-rasterized by Chromium at each intermediate size.
    /// Never animate the previously painted page texture.
    pub zoom_motion: Option<crate::anim::Anim>,
    /// Where the browser pane sits in the window (physical px), for
    /// screen_point → popup placement.
    pub origin: (f32, f32),
    pub window_pos: (i32, i32),
    /// A page asked for a new window (target=_blank, window.open); the app
    /// opens it as a tab in this tab's stack.
    pub popup: Option<String>,
    /// Links opened with the browser's own modifiers: ⌘/Ctrl-click or a
    /// middle click (a tab behind this one, `false`), Shift-click (a new
    /// window, `true`).
    pub link_open: Vec<(String, bool)>,
    /// The link under the pointer (Chromium's status message), for peeks.
    pub hover_url: String,
    pub created: Created,
    /// Results of CDP calls made with `devtools`, by message id; the app
    /// drains the ones it asked for.
    pub replies: Vec<(i32, serde_json::Value)>,
    /// Every <video> and <audio> on the page with a source, as the report
    /// last saw them (webui's strip icon, the page menu).
    pub media: Vec<Media>,
    /// A frame of this document gave a video MediaKeys (EME), so its pixels
    /// may be decrypted DRM video: screenshots and replay stills refuse it.
    /// Held until the next document; a player that drops its keys may
    /// still have frames on screen. Seen only where the video report runs:
    /// the page and its same-site frames, not cross-site ones.
    pub protected_video: bool,
    /// A right-click's menu, waiting for the app to draw it (page_menu.rs).
    pub menu: Option<MenuRequest>,
    /// Pages the menu asked to open: (url, beside).
    pub opens: Vec<(String, bool)>,
    /// A word for a toast the menu earned ("copied · …").
    pub said: Option<(String, String)>,
    /// What the page said and fetched: console calls, exceptions, requests
    /// and responses, as `{ "kind", "at", … }`, newest last, capped.
    pub log: Vec<serde_json::Value>,
    /// The page's favicon, straight-alpha BGRA, once downloaded.
    pub favicon: Option<Favicon>,
    pub favicon_url: String,
    /// Downloads belong to one document, including a reload at the same URL.
    pub(crate) favicon_epoch: u64,
    pub(crate) native_icon_document: Option<(String, String)>,
    /// Find in page, as Chromium has answered it (find.rs reads it).
    pub find: FindState,
    /// A permission the page asked for, waiting on the band.
    pub permission: Option<PermissionAsk>,
    /// A <select> (or other popup widget): where it is and its texture.
    pub select: SelectPopup,
    /// The page nus shows in place of this site (interstitial.rs): a load
    /// error, a crash, a dangerous site, a `nus://` page.
    pub interstitial: Option<crate::interstitial::Page>,
    /// Write `interstitial` over the next main-frame document that loads.
    pub(crate) inject: bool,
    /// The renderer is gone or the site was refused: the app loads a blank
    /// document to write the page over.
    pub(crate) blank: bool,
    /// Commands the page's transcript sent back, for the app to run.
    pub interstitial_acts: Vec<String>,
    /// Drawn by nus over the live page: hung, waking, mic/camera, file.
    pub overlay: Option<crate::interstitial::Page>,
    /// The renderer stopped answering; wait or stop through this.
    pub hung: Option<UnresponsiveProcessCallback>,
    /// The watch on a shown page: a trivial question it hasn't answered
    /// yet (message id, asked at), and when it last answered one.
    pub(crate) ping: Option<(i32, std::time::Instant)>,
    pub(crate) answered: Option<std::time::Instant>,
    /// You chose to stop the hung page (when): its crash reads as that.
    pub(crate) stopping: Option<std::time::Instant>,
    /// An address asked for before that renderer was gone, to load after.
    pub(crate) after_stop: Option<String>,
    /// The `Page.crash` that stop sent: Chromium can refuse it.
    pub(crate) stop_msg: Option<i32>,
    /// When this document committed: how long a page was open when it ended.
    pub(crate) opened_at: Option<std::time::Instant>,
    /// From asking for the page to its document loaded.
    pub(crate) loaded_in: Option<std::time::Duration>,
    /// How long the page has not answered, as its hung transcript says.
    pub(crate) hung_secs: u64,
    /// How this page's renderer ended, kept so its page can say more as
    /// other pages' ends come in.
    pub(crate) ended: Option<EndedAt>,
    /// A refused local port to watch for this page: host, port, last try.
    pub(crate) port_watch: Option<(String, u16, std::time::Instant)>,
    /// The page's facts changed: write it over the error document again.
    pub(crate) rewrite: bool,
    /// A `nus://crash`-style command, run once the blank page is there.
    pub(crate) debug: Option<crate::interstitial::Internal>,
    /// Asking the network whether it wants a sign-in (a captive portal).
    pub(crate) portal: Option<Arc<std::sync::Mutex<Option<Option<String>>>>>,
    /// The page's own question (alert, confirm, prompt, leave-page) or a
    /// site's sign-in, waiting on the overlay's answer.
    pub(crate) dialog: Option<Dialog>,
    /// An address for another app (mailto:, zoommtg:, …) the page tried to
    /// open: not a page nus can show, so the app offers to hand it on.
    pub external: Option<String>,
    /// Set by the client's container for both top-level pages and popups.
    pub(crate) allow_form_helpers: bool,
    /// Makes the page for a window this page opens (`window.open`,
    /// `target=_blank`): its own client, so Chromium can keep the two
    /// joined (`window.opener`, `postMessage`, the popup closing itself).
    pub(crate) popup_factory: Option<StdRc<dyn Fn() -> (Client, SharedRef)>>,
    /// Windows this page opened, waiting for a tab of their own.
    pub(crate) opened: Vec<SharedRef>,
    /// This page's browser, when Chromium made it (a popup) rather than nus.
    pub(crate) adopted: Option<Browser>,
    /// Chromium closed this page on its own account: the page closed
    /// itself, or you chose to leave it. The app takes its pane away.
    pub gone: bool,
    /// nus is closing or sleeping this page itself; its close is expected.
    pub(crate) letting_go: bool,
    /// Asked to close as part of closing tabs, and waiting on Chromium to
    /// finish (unload handlers): it goes with its batch, quietly, when it's gone.
    pub closing: bool,
    /// The page has shown a document of its own (not only a download).
    pub(crate) committed: bool,
    /// A paint has arrived since the main document committed: the page
    /// shows something of its own (a woken page is shown from then).
    pub(crate) painted_committed: bool,
    /// Start and most recent poll of this uninterrupted presentation.
    /// Background loads can commit while external frames are paused.
    pub(crate) presentation: Option<(std::time::Instant, std::time::Instant)>,
    /// Only this transcript may be dismissed by a late view paint. A
    /// renderer crash or a failed load may have replaced it in the meantime.
    pub(crate) missing_frame: Option<String>,
    /// Made by Chromium for a popup, waiting for its browser.
    pub(crate) created_by_chromium: bool,
    /// The page called `window.print()`: there is no print dialog for a
    /// page drawn offscreen, so it is saved as a PDF instead.
    pub(crate) print_asked: bool,
    /// Wheel the page had no room for since nus last looked (overscroll.rs).
    pub(crate) overscroll: f32,
    /// Sideways wheel events the page had no room for, since nus last looked.
    pub(crate) overscroll_side: u32,
    /// This document's overscroll script is listening (overscroll.rs).
    pub(crate) overscroll_ready: bool,
    /// The page's JavaScript worlds by id, and the site each belongs to,
    /// as Chromium reports them: where a password report came from.
    pub(crate) contexts: std::collections::HashMap<i64, String>,
    /// Password forms sent and found, for the app (passwords.rs).
    pub(crate) passwords: Vec<crate::passwords::Report>,
    pub(crate) print_msg: Option<i32>,
    /// Where that PDF went, or why it didn't.
    pub print_saved: Option<Result<std::path::PathBuf, String>>,
    /// The page asked to go fullscreen (true) or to come back (false).
    pub page_fullscreen: Option<bool>,
    /// The page, shown by the system's WebKit for its protected video
    /// (webkit.rs); the Chromium page underneath is about:blank meanwhile.
    pub native: Option<crate::webkit::NativePage>,
    /// The cookie read that comes before it: (message id, the address).
    pub native_ask: Option<(i32, String, std::time::Instant)>,
    /// The host you took back from WebKit: stays in Chromium until you leave it.
    pub native_declined: String,
    /// WebKit just took the page over (the app says so once).
    pub native_began: bool,
    /// WebKit's page as its own tracker reports it (webkit.rs polls it):
    /// the Chromium fields above describe the about:blank underneath.
    pub native_video: Option<Video>,
    pub(crate) native_media_document: Option<String>,
    pub native_playing: bool,
    pub(crate) native_control_error: Option<String>,
    pub(crate) native_media_diagnostic: Option<String>,
    pub native_sleep_safe: bool,
    /// Its only navigation became a download, now finished: the tab has
    /// nothing to show.
    pub download_only: bool,
    /// …and that download is still going.
    pub(crate) download_waiting: bool,
    /// What the page has said: notifications to you, its badge (notices.rs).
    pub notices: crate::notices::PageNotices,
}

/// What a `Kind::Dialog` overlay answers.
pub(crate) enum Dialog {
    Js(JsdialogCallback),
    /// A site answered 401: the sign-in it wants, for this origin.
    Basic(String),
}

/// Sign-ins you gave, by origin (`https://host:port`), as the header sent
/// with every request to that origin and no other. Read on Chromium's IO
/// thread, so it lives here and not in `Shared`. Memory only: a sign-in
/// lasts as long as nus runs, as the browser's own would.
static SIGNINS: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

pub fn origin_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.origin().ascii_serialization())
}

fn signin_for(url: &str) -> Option<String> {
    let origin = origin_of(url)?;
    SIGNINS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&origin).cloned()
}

fn remember_signin(origin: String, header: Option<String>) {
    let mut map = SIGNINS.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(Default::default);
    match header {
        Some(h) => { map.insert(origin, h); }
        None => { map.remove(&origin); }
    }
}

/// `user:pass` as HTTP Basic sends it.
fn basic(user: &str, pass: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = format!("{user}:{pass}").into_bytes();
    let mut out = String::from("Basic ");
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() { out.push(T[(n >> (18 - 6 * k) & 63) as usize] as char); } else { out.push('='); }
        }
    }
    out
}

/// Schemes a tab shows itself; any other address belongs to another app.
pub fn web_scheme(url: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "file" | "data" | "blob" | "about" | "chrome" | "chrome-error" | "devtools" | "javascript" | "filesystem" | "nus" | "chrome-extension")
}

impl Shared {
    /// Error pages remain operable even when Chromium has no live renderer.
    /// The index is a navigable HTML document, not an error transcript.
    pub(crate) fn transcript(&self) -> Option<&crate::interstitial::Page> {
        self.overlay.as_ref().or_else(|| self.interstitial.as_ref()
            .filter(|p| p.kind != crate::interstitial::Kind::Index))
    }

    /// The first watch after activation, or a break in the event loop,
    /// grants a full visible deadline and asks Chromium for a fresh view.
    fn present(&mut self, shown: bool, now: std::time::Instant) -> bool {
        if !shown || self.suspended || self.native.is_some() || self.native_ask.is_some() {
            self.presentation = None;
            return false;
        }
        if let Some((_, last)) = &mut self.presentation {
            if now.saturating_duration_since(*last) < std::time::Duration::from_secs(2) {
                *last = now;
                return false;
            }
        }
        self.presentation = Some((now, now));
        if let Some((_, at)) = &mut self.ping { *at = now; }
        true
    }

    pub(crate) fn waking(&self) -> bool {
        self.overlay.as_ref().is_some_and(|p| p.kind == crate::interstitial::Kind::Sleep && p.acts.is_empty())
    }

    /// A popup, progress change or title update is not a document frame.
    /// A late frame should uncover the live document without reloading it.
    fn view_painted(&mut self) {
        if !self.committed { return; }
        self.painted_committed = true;
        if let Some(token) = self.missing_frame.take() {
            if self.interstitial.as_ref().is_some_and(|p| p.token == token) {
                self.interstitial = None;
            }
        }
    }

    /// Give a slow response and the first paint separate budgets. Background
    /// time belongs to the network trace, never to the presentation timeout.
    fn check_navigation_deadline(&mut self, now: std::time::Instant) {
        let Some((shown_at, _)) = self.presentation else { return };
        if self.suspended || self.native.is_some() || self.native_ask.is_some()
            || self.download_waiting || self.download_only || self.dialog.is_some()
            || self.interstitial.is_some() || (self.overlay.is_some() && !self.waking())
            || self.painted_committed { return; }
        let Some(mut at) = self.navigation_at else { return };
        if let Some(commit) = self.opened_at.filter(|_| self.committed) { at = at.max(commit); }
        let waited = now.saturating_duration_since(at.max(shown_at));
        if waited < std::time::Duration::from_secs(30) { return; }
        self.paints += 1;
        if !self.committed {
            self.overlay = Some(crate::interstitial::Page::slow(&self.url, waited));
            return;
        }
        // Keep loading and receiving frames. Only an explicit Retry should
        // navigate, since the page may already hold unsaved state.
        self.overlay = None;
        let page = crate::interstitial::Page::browser_failed(&self.url, "The document loaded but no frame was displayed. If this repeats, restart nus and check the graphics driver.");
        self.missing_frame = Some(page.token.clone());
        self.interstitial = Some(page);
    }

    /// A load Chromium dropped (a 204, Stay on this page, Stop): nothing came
    /// of it, so the page you had is still the page and nothing is late.
    fn aborted(&mut self, failed: &str, current: &str) {
        // A newer load took its place: that one's deadline and address stand.
        if failed != self.requested_url && failed != self.url { return; }
        self.navigation_at = None;
        if self.overlay.as_ref().is_some_and(|o| o.kind == crate::interstitial::Kind::Slow) { self.overlay = None; }
        let shown = !current.is_empty() && current != "about:blank" && !current.starts_with("chrome-error:");
        if shown && !self.committed {
            self.address(current);
            self.requested_url = current.into();
            self.committed = true;
            self.painted_committed = true;
        }
        self.paints += 1;
    }

    /// What nus saw of this page, for the trace when it stops answering.
    fn seen(&self) -> crate::interstitial::Seen {
        // The document's answer, timed by Chromium: request to headers.
        let server = self.log.iter().rev().find(|e| e["kind"] == "response" && e["type"] == "Document").and_then(|res| {
            let status = res["status"].as_i64().filter(|s| *s > 0)?;
            let ms = res["ttfb"].as_f64().filter(|ms| *ms >= 0.0)?;
            Some((status, std::time::Duration::from_secs_f64(ms / 1000.0)))
        });
        crate::interstitial::Seen { server, loaded: self.loaded_in }
    }

    /// The page stopped answering for `secs`: say so over it.
    fn raise_hung(&mut self, secs: u64) {
        let url = self.url.clone();
        tracing::warn!("watch: {url} has not answered for {secs} s");
        self.hung_secs = secs;
        self.overlay = Some(crate::interstitial::Page::hung(&url, secs, &self.seen()));
        self.paints += 1;
    }

    fn reset_favicon(&mut self) {
        self.favicon_epoch = self.favicon_epoch.wrapping_add(1);
        self.favicon = None;
        self.favicon_url.clear();
        self.native_icon_document = None;
    }

    fn request_favicon(&mut self, url: &str) -> Option<u64> {
        if self.favicon_url == url { return None; }
        self.favicon_url = url.into();
        Some(self.favicon_epoch)
    }

    fn native_favicon(&mut self, icon: &crate::webkit::PageIcon) -> Option<u64> {
        // A delayed answer from a previous address must not supply its icon.
        if self.loading || icon.page != self.url { return None; }
        let document = (origin_of(&icon.page)?, icon.document.clone());
        if self.native_icon_document.as_ref() != Some(&document) {
            self.reset_favicon();
            self.native_icon_document = Some(document);
        }
        self.request_favicon(&icon.url)
    }

    fn favicon_current(&self, epoch: u64, icon: &str) -> bool {
        self.favicon_epoch == epoch && self.favicon_url == icon
            && self.native.as_ref().is_none_or(|n| !n.loading() && n.url() == self.url)
    }

    fn address(&mut self, url: &str) {
        // The blank Chromium document is only a host while WebKit owns
        // this navigation. Its late callbacks must not replace that address.
        if self.native.is_some() || self.native_ask.is_some() { return; }
        // Chrome's error document is an implementation detail, not the destination.
        if url.starts_with("chrome-error:") || self.failed_url.as_deref().is_some_and(|failed|failed!=url) {return;}
        // The blank document an interstitial is written over.
        if url == "about:blank" && (self.interstitial.is_some() || self.overlay.is_some()) {return;}
        if origin_of(url)!=origin_of(&self.url) {self.reset_favicon();self.notices.badge=None;}
        if self.url!=url {self.zoom_motion=None;}
        self.url=url.into();self.paints+=1;
    }
    pub fn redirect(&mut self,from:&str,to:&str){
        if self.url==from {
            if self.failed_url.is_some(){self.failed_url=Some(to.into());}
            self.address(to);
        }
    }
    fn failed(&mut self, url: &str, authoritative: bool) {
        if self.native.is_some() || self.native_ask.is_some() { return; }
        // A late CEF error/display callback can name the pre-redirect URL.
        // CDP unreachableUrl is authoritative for the committed error document.
        let destination = if !authoritative && url==self.requested_url && self.url!=self.requested_url {self.url.clone()} else {url.into()};
        self.failed_url=Some(destination.clone());
        self.address(&destination);
        self.loading=false;self.progress=1.0;
    }
    fn navigation(&mut self,url:&str) {
        if self.native.is_some() || self.native_ask.is_some() { return; }
        if url == "about:blank" && (self.interstitial.is_some() || self.overlay.is_some()) {return;}
        // Anywhere else: the interstitial is over.
        self.interstitial=None;self.inject=false;
        if self.overlay.as_ref().is_some_and(|o|o.kind!=crate::interstitial::Kind::Sleep) {self.overlay=None;}
        self.failed_url=None;
        self.navigation_at=Some(crate::clock::now());
        self.committed=false;self.painted_committed=false;self.missing_frame=None;
        self.ping=None;self.answered=None;
        self.ended=None;
        self.port_watch=None;self.loaded_in=None;self.opened_at=None;
        self.address(url);self.requested_url=url.into();self.loading=true;self.progress=0.0;
        self.load_cue.observe(true, crate::clock::now());
    }
    /// Chromium is taking the main frame somewhere. Its own retry of a page
    /// that failed (the error page reloads itself while the network may come
    /// back) keeps nus's page up, so its commands keep working meanwhile;
    /// the page goes when a document arrives (`arrived`).
    fn browse(&mut self,url:&str,gesture:bool) {
        if gesture { self.load_cue.user_navigation(); }
        let retry=!gesture&&self.interstitial.as_ref().is_some_and(|p|p.url==url&&matches!(p.kind,crate::interstitial::Kind::Unreachable|crate::interstitial::Kind::Portal));
        if retry {self.navigation_at=Some(crate::clock::now());return;}
        self.navigation(url);
    }
    /// A document of the site's own committed: nus's page in its place is over.
    fn arrived(&mut self,url:&str) {
        if url.is_empty()||url=="about:blank"||url.starts_with("chrome-error:") {return;}
        if self.interstitial.as_ref().is_some_and(|p|matches!(p.kind,crate::interstitial::Kind::Unreachable|crate::interstitial::Kind::Portal)) {
            self.interstitial=None;self.inject=false;self.failed_url=None;self.port_watch=None;self.paints+=1;
        }
    }
    /// A load while a page you stopped is still going. Chromium loses it
    /// when that renderer goes, and its crash would cover the new page, so
    /// it waits until the renderer is gone.
    fn hold_until_stopped(&mut self,url:&str)->bool {
        if self.stopping.is_none() {return false;}
        self.after_stop=Some(url.into());
        true
    }
    /// The held load, once the stopped renderer is gone, or once it has had
    /// long enough to go: a renderer that never ends doesn't hold it forever.
    fn resume_after_stop(&mut self,now:std::time::Instant)->Option<String> {
        const GRACE:std::time::Duration=std::time::Duration::from_secs(5);
        self.after_stop.as_ref()?;
        if self.stopping.is_some_and(|at|now.saturating_duration_since(at)<GRACE) {return None;}
        self.stopping=None;
        self.after_stop.take()
    }
}

/// A renderer's end, as one page keeps it: how, when, whose, and the last
/// other end its page was made with.
#[derive(Clone, Debug)]
pub(crate) struct EndedAt {
    pub(crate) base: crate::interstitial::Ended,
    pub(crate) at: std::time::Instant,
    pub(crate) browser: i32,
    pub(crate) url: String,
    pub(crate) gen: u64,
}

/// Renderers that ended this session: when, whose browser, its address.
static ENDINGS: std::sync::Mutex<Vec<(std::time::Instant, i32, String)>> = std::sync::Mutex::new(Vec::new());
static ENDINGS_SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Ends this close together were one process going.
const TOGETHER: std::time::Duration = std::time::Duration::from_secs(2);

fn record_ending(at: std::time::Instant, browser: i32, url: &str) {
    let mut list = ENDINGS.lock().unwrap_or_else(|e| e.into_inner());
    list.push((at, browser, url.to_string()));
    let excess = list.len().saturating_sub(64);
    list.drain(..excess);
    ENDINGS_SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// An end beside the others: the pages that went with it, and this site's
/// earlier ends.
pub(crate) fn with_neighbors(base: &crate::interstitial::Ended, at: std::time::Instant, me: i32, url: &str) -> crate::interstitial::Ended {
    let list = ENDINGS.lock().unwrap_or_else(|e| e.into_inner());
    let host = crate::interstitial::host(url);
    let near = |t: std::time::Instant| t.max(at).saturating_duration_since(t.min(at)) < TOGETHER;
    let mut e = base.clone();
    e.shared = list.iter().filter(|(t, id, _)| *id != me && near(*t))
        .map(|(_, _, u)| u.split_once("://").map_or(u.as_str(), |(_, r)| r).trim_end_matches('/').to_string()).collect();
    e.before = list.iter().filter(|(t, _, u)| *t < at && !near(*t) && crate::interstitial::host(u) == host)
        .map(|(t, _, _)| crate::clock::since(*t)).collect();
    e
}

/// Whether something now listens on a local port. Local only: no DNS.
fn port_answers(host: &str, port: u16) -> bool {
    use std::net::ToSocketAddrs;
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    (bare, port).to_socket_addrs().map(|mut addrs| addrs.any(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_millis(150)).is_ok())).unwrap_or(false)
}

wrap_load_handler! {
    pub struct LoadBuilder { shared: SharedRef }
    impl LoadHandler {
        fn on_loading_state_change(&self,_browser:Option<&mut Browser>,is_loading: ::std::os::raw::c_int,_back: ::std::os::raw::c_int,_forward: ::std::os::raw::c_int) {
            let mut s=self.shared.borrow_mut();
            if s.native.is_some() || s.native_ask.is_some() { return; }
            let loading=is_loading!=0;
            s.loading=loading;
            s.load_cue.observe(loading,crate::clock::now());
            if !s.loading {s.progress=1.0;s.settled=true;}
            s.paints+=1;
        }
        fn on_load_error(&self,browser:Option<&mut Browser>,frame:Option<&mut Frame>,error_code:Errorcode,_error_text:Option<&CefString>,failed_url:Option<&CefString>) {
            let Some(frame)=frame.filter(|f|f.is_main()!=0) else {return};
            let Some(url)=failed_url else {return};
            // Aborted navigations include downloads, 204s, Stay on this page,
            // and requests superseded by another URL: none of them an error.
            if cef::sys::cef_errorcode_t::from(error_code)==cef::sys::cef_errorcode_t::ERR_ABORTED {
                let current=CefString::from(&frame.url()).to_string();
                self.shared.borrow_mut().aborted(&url.to_string(),&current);
                return;
            }
            let code=cef::sys::cef_errorcode_t::from(error_code) as i32;
            let can_back=browser.is_some_and(|b|b.can_go_back()!=0);
            let mut s=self.shared.borrow_mut();
            if s.native.is_some() || s.native_ask.is_some() { return; }
            s.failed(&url.to_string(),false);
            // In place of Chromium's error document: nus's transcript.
            let dest=s.failed_url.clone().unwrap_or_else(||url.to_string());
            let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d|d.as_secs() as i64).unwrap_or(0);
            // The site wants a sign-in (a 401 Chromium had no answer to):
            // ask for it, over the page, instead of calling it unreachable.
            if code==-338 && s.dialog.is_none() {
                if let Some(origin)=origin_of(&dest) {
                    let rejected=signin_for(&dest).is_some();
                    remember_signin(origin.clone(),None);
                    let host=crate::interstitial::host(&dest);
                    let mut p=crate::interstitial::Page::signin(&dest,&host,"",false);
                    if rejected {p.log.insert(1,"  that username and password weren't accepted".into());}
                    s.overlay=Some(p);s.dialog=Some(Dialog::Basic(origin));s.paints+=1;
                    return;
                }
            }
            let mut page=crate::interstitial::for_error(&dest,code,can_back,now,crate::interstitial::built());
            if let Some(at)=s.navigation_at.take() {page.took_to_fail(crate::clock::since(at));}
            // The server did answer, with an error status and no body.
            if code==-379 {
                if let Some(status)=s.log.iter().rev().find(|e|e["kind"]=="response"&&e["url"]==dest.as_str()).and_then(|e|e["status"].as_i64()).filter(|st|*st>0) {
                    page.failed_as(format!("HTTP {status} with an empty page"));
                }
            }
            if s.overlay.as_ref().is_some_and(|o|o.kind==crate::interstitial::Kind::Slow) {s.overlay=None;}
            // Tried again and failed the same way: the same page, its commands
            // and its watch, with the try counted.
            match s.interstitial.as_mut().filter(|old|old.same_failure(&page)) {
                Some(old) => old.tried_again(&page),
                None => s.interstitial=Some(page),
            }
            s.inject=true;
            if crate::interstitial::portal_suspect(code) {
                let slot=Arc::new(std::sync::Mutex::new(None));
                s.portal=Some(slot.clone());
                std::thread::spawn(move||{
                    let found=crate::interstitial::probe_portal();
                    *slot.lock().unwrap_or_else(|e|e.into_inner())=Some(found);
                    crate::browser_runtime::wake();
                });
            }
        }
        fn on_load_start(&self,browser:Option<&mut Browser>,frame:Option<&mut Frame>,_transition_type:TransitionType) {
            // A document of its own: this tab is more than a download.
            if let Some(frame)=frame.filter(|f|f.is_main()!=0) {
                let url=CefString::from(&frame.url()).to_string();
                let mut s=self.shared.borrow_mut();
                s.arrived(&url);
                s.committed=true;
                s.opened_at=Some(crate::clock::now());
                // The previous JS world is gone. Do not send its unpin or
                // transport commands to a fresh document reusing this tab.
                if s.pip_source && s.native.is_none() {
                    s.pip_source = false;
                    s.forget_media(None);
                }
                // It answered after all: the page that said it was slow goes.
                if s.overlay.as_ref().is_some_and(|o|o.kind==crate::interstitial::Kind::Slow) {s.overlay=None;}
                // A new document: its overscroll script says when it listens.
                s.overscroll_ready=false;
                // A new document: whatever played DRM video is gone with the old one.
                s.protected_video=false;
                // CEF's blank backing document is not the native page's document.
                if s.native.is_none() && s.native_ask.is_none() { s.reset_favicon(); }
                drop(s);
                if let Some(browser) = browser {
                    crate::web_fonts::sync(browser, &self.shared, Some(&url));
                }
            }
        }
        fn on_load_end(&self,_browser:Option<&mut Browser>,frame:Option<&mut Frame>,_status: ::std::os::raw::c_int) {
            let Some(frame)=frame.filter(|f|f.is_main()!=0) else {return};
            let mut s=self.shared.borrow_mut();
            if let Some(debug)=s.debug.take() {
                drop(s);
                run_debug(frame,&debug);
                return;
            }
            let url=CefString::from(&frame.url()).to_string();
            if s.interstitial.is_none() && !url.starts_with("chrome-error:") && url!="about:blank" {
                if let Some(at)=s.navigation_at {s.loaded_in=Some(crate::clock::since(at));}
            }
            // CEF names an error document by the address that failed.
            let ours=url.starts_with("chrome-error:") || url=="about:blank" || s.failed_url.as_deref()==Some(url.as_str()) || s.interstitial.as_ref().is_some_and(|p|p.url==url);
            if !s.inject || !ours {return;}
            if let Some(page)=s.interstitial.as_mut() {
                let script=page.script();
                if let Some(r)=page.route.as_mut() {r.settled=true;}
                s.inject=false;s.paints+=1;
                drop(s);
                frame.execute_java_script(Some(&script.as_str().into()),Some(&url.as_str().into()),0);
            }
        }
    }
}

/// A permission prompt or a media-access request, one at a time.
pub struct PermissionAsk {
    pub origin: String,
    /// What was asked, in words.
    pub what: String,
    pub kind: AskKind,
}

pub enum AskKind {
    Prompt(PermissionPromptCallback),
    Media(MediaAccessCallback, u32),
    /// `Notification.requestPermission()` from nus's own Notification
    /// (notices.rs): the answer is the site's mode, not a Chromium grant.
    Notices,
}

#[derive(Default)]
pub struct SelectPopup {
    pub shown: bool,
    /// Logical px, relative to the view.
    pub rect: (i32, i32, i32, i32),
    pub bind: Option<Arc<wgpu::BindGroup>>,
}

/// A download, as the footer shows it. Downloads outlive tabs, so they
/// live in one list for the process.
pub use crate::downloads::Download;

pub static DOWNLOADS: std::sync::Mutex<Vec<Download>> = std::sync::Mutex::new(Vec::new());

/// Content blocking: on/off and the hosts to refuse. Built-in list plus
/// profile/blocklist.txt (one host per line; `||host^` lines work too).
pub static BLOCKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Chromium's smooth scrolling, read once at start from the prefs.
pub static SMOOTH_SCROLL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// BROWSER · SCROLLBARS: 0 overlay, 1 classic, 2 hidden. Overlay and classic
/// are read once, when Chromium starts; hidden is set on each page, live.
pub static SCROLLBARS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// BROWSER · PRIVACY SIGNAL: Sec-GPC and DNT on every request.
pub static PRIVACY_SIGNAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Requests refused by content blocking, per browser identifier. Counted
/// on Chromium's IO thread, so it lives here rather than in `Shared`,
/// which belongs to the UI thread.
static BLOCKED: std::sync::Mutex<Option<std::collections::HashMap<i32, u32>>> = std::sync::Mutex::new(None);
static BLOCKLIST: std::sync::OnceLock<std::sync::RwLock<std::collections::HashSet<String>>> = std::sync::OnceLock::new();

const BUILTIN_BLOCKLIST: &[&str] = &[
    "doubleclick.net", "googlesyndication.com", "googleadservices.com", "google-analytics.com", "googletagmanager.com", "googletagservices.com",
    "adservice.google.com", "pagead2.googlesyndication.com", "facebook.net", "connect.facebook.net", "ads.linkedin.com", "px.ads.linkedin.com",
    "adnxs.com", "adsrvr.org", "taboola.com", "outbrain.com", "criteo.com", "criteo.net", "scorecardresearch.com", "quantserve.com",
    "hotjar.com", "mouseflow.com", "fullstory.com", "clarity.ms", "bat.bing.com", "amazon-adsystem.com", "moatads.com", "pubmatic.com",
    "rubiconproject.com", "openx.net", "casalemedia.com", "bidswitch.net", "chartbeat.com", "newrelic.com", "nr-data.net", "segment.io",
    "mixpanel.com", "optimizely.com", "sentry.io", "bugsnag.com", "yieldmo.com", "sharethrough.com", "media.net", "zedo.com", "adform.net",
];

fn blocklist() -> &'static std::sync::RwLock<std::collections::HashSet<String>> {
    BLOCKLIST.get_or_init(|| {
        let mut set: std::collections::HashSet<String> = BUILTIN_BLOCKLIST.iter().map(|s| s.to_string()).collect();
        let path = std::env::current_dir().unwrap_or_default().join("profile").join("blocklist.txt");
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with('!') || l.starts_with('#') {
                    continue;
                }
                let host = l.trim_start_matches("||").split(['^', '/', '$']).next().unwrap_or("").trim();
                if !host.is_empty() && !host.contains('*') {
                    set.insert(host.to_lowercase());
                }
            }
        }
        std::sync::RwLock::new(set)
    })
}

/// Would this request be refused on `page`? Its host, or any parent
/// domain, on the list counts — but only from someone else's page. The
/// list names trackers by their domain; on that domain's own site the
/// same host serves the page's styles, scripts and images, and refusing
/// them leaves a blank or unstyled page.
pub fn blocked(url: &str, page: &str) -> bool {
    if !BLOCKING.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    refused(&blocklist().read().unwrap(), &host_of_url(url), &host_of_url(page))
}

fn host_of_url(url: &str) -> String {
    url.split("//").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").split('@').next_back().unwrap_or("").split(':').next().unwrap_or("").to_lowercase()
}

/// The list entry `host` falls under, if any.
fn listed<'a>(list: &std::collections::HashSet<String>, host: &'a str) -> Option<&'a str> {
    let mut h = host;
    loop {
        if h.is_empty() {
            return None;
        }
        if list.contains(h) {
            return Some(h);
        }
        h = &h[h.find('.')? + 1..];
    }
}

fn refused(list: &std::collections::HashSet<String>, host: &str, page: &str) -> bool {
    let Some(entry) = listed(list, host) else { return false };
    // First party: the page itself is under the same entry.
    !(page == entry || page.ends_with(&format!(".{entry}")))
}

#[cfg(test)]
mod print_tests {
    #[test]
    fn devtools_base64_decodes() {
        assert_eq!(super::decode64("JVBERi0xLjQ="), b"%PDF-1.4");
        assert_eq!(super::decode64("YTpi"), b"a:b");
    }
}

#[cfg(test)]
mod signin_tests {
    use super::{basic, origin_of};

    #[test]
    fn a_sign_in_is_basic_and_bound_to_its_origin() {
        // RFC 7617's own example.
        assert_eq!(basic("Aladdin", "open sesame"), "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
        assert_eq!(basic("a", "b"), "Basic YTpi");
        assert_eq!(origin_of("http://127.0.0.1:47920/auth?x=1"), Some("http://127.0.0.1:47920".into()));
        assert_eq!(origin_of("https://intranet.example/a"), Some("https://intranet.example".into()));
        // Another port, another scheme: another origin, no header.
        assert_ne!(origin_of("http://127.0.0.1:47921/"), origin_of("http://127.0.0.1:47920/"));
        assert_ne!(origin_of("https://intranet.example/"), origin_of("http://intranet.example/"));
        assert_eq!(origin_of("mailto:a@b.c"), None);
    }
}

#[cfg(test)]
mod blocking_tests {
    use super::refused;

    #[test]
    fn a_listed_domain_is_refused_only_on_other_sites() {
        let list: std::collections::HashSet<String> = ["newrelic.com", "doubleclick.net", "sentry.io"].iter().map(|s| s.to_string()).collect();
        // Someone else's page pulling in the tracker: refused.
        assert!(refused(&list, "js-agent.newrelic.com", "www.nytimes.com"));
        assert!(refused(&list, "ad.doubleclick.net", "news.example"));
        assert!(refused(&list, "o123.ingest.sentry.io", "github.com"));
        // The listed company's own site: its own hosts load.
        assert!(!refused(&list, "newrelic.com", "newrelic.com"));
        assert!(!refused(&list, "static.newrelic.com", "www.newrelic.com"));
        assert!(!refused(&list, "sentry.io", "sentry.io"));
        // But not someone else's tracker on it.
        assert!(refused(&list, "ad.doubleclick.net", "newrelic.com"));
        // Unlisted, and look-alike names that only end the same way.
        assert!(!refused(&list, "cdn.example.com", "www.nytimes.com"));
        assert!(refused(&list, "newrelic.com", "notnewrelic.com"));
        assert!(!refused(&list, "notnewrelic.com", "a.com"));
    }
}

pub fn blocklist_len() -> usize {
    blocklist().read().unwrap().len()
}

/// Where downloads go: ~/Downloads, else the profile.
/// BROWSER · DOWNLOADS · LOCATION, when one was chosen; else the system's.
static DOWNLOAD_DIR: std::sync::RwLock<Option<std::path::PathBuf>> = std::sync::RwLock::new(None);
/// BROWSER · DOWNLOADS · ASK WHERE TO SAVE.
pub static DOWNLOAD_ASK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The folder downloads go to: the chosen one when it is a folder that
/// exists (or can be made), else ~/Downloads, else profile/downloads.
pub fn downloads_dir() -> std::path::PathBuf {
    if std::env::var_os("NUS_SHOT").is_some() {
        if crate::private::enabled() {
            if let Some(dir) = std::env::var_os("NUS_SHOT_DIR") { return std::path::PathBuf::from(dir).join("downloads"); }
        }
        return std::env::current_dir().unwrap_or_default().join("profile/downloads");
    }
    if crate::private::enabled() {
        if let Some(dir) = crate::private::downloads_dir() { return dir.to_path_buf(); }
    }
    if let Some(dir) = DOWNLOAD_DIR.read().ok().and_then(|d| d.clone()) {
        if dir.is_dir() || std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    default_downloads_dir()
}

/// Where downloads go when nothing was chosen.
pub fn default_downloads_dir() -> std::path::PathBuf {
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).map(std::path::PathBuf::from);
    match home {
        Ok(h) if crate::private::enabled() || h.join("Downloads").is_dir() => h.join("Downloads"),
        _ => std::env::current_dir().unwrap_or_default().join("profile").join("downloads"),
    }
}

/// The setting, applied: empty means the default.
pub fn set_downloads_dir(dir: &str) {
    let dir = dir.trim();
    if let Ok(mut d) = DOWNLOAD_DIR.write() {
        *d = if dir.is_empty() { None } else { Some(crate::links::expand_home(dir)) };
    }
}

/// A download waiting on the save dialog: where it would go, and the
/// callback that starts it once a place is chosen (downloads.rs asks).
pub struct SaveAsk {
    pub key: u64,
    pub suggested: std::path::PathBuf,
    pub callback: BeforeDownloadCallback,
}

thread_local! {
    /// Downloads that want a save dialog, for the app's tick (they arrive
    /// on the UI thread, which is the app's).
    pub static SAVE_ASKS: std::cell::RefCell<Vec<SaveAsk>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Favicon {
    pub url: String,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
    /// The icon's colour, averaged over what it covers: how it reads on a
    /// surface (a black mark vanishes on a dark theme's sidebar).
    pub tone: [f32; 4],
}

/// The average sRGB colour of a premultiplied BGRA image, weighted by
/// coverage; transparent pixels count for nothing.
pub fn favicon_tone(bgra: &[u8]) -> [f32; 4] {
    let (mut r, mut g, mut b, mut a) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for px in bgra.chunks_exact(4) {
        // Premultiplied: the channels already carry the coverage.
        b += px[0] as f64;
        g += px[1] as f64;
        r += px[2] as f64;
        a += px[3] as f64;
    }
    if a < 1.0 {
        return [0.5, 0.5, 0.5, 0.0];
    }
    [(r / a) as f32, (g / a) as f32, (b / a) as f32, 1.0]
}

/// Instant with a Default, so Shared can derive it.
pub struct Created(pub std::time::Instant);
impl Default for Created {
    fn default() -> Self {
        Created(crate::clock::now())
    }
}
impl Created {
    pub fn elapsed(&self) -> std::time::Duration {
        self.0.elapsed()
    }
}

/// A media element on the page. `blob` sources (MediaSource players)
/// cannot be saved: there is no file behind them.
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub kind: String,
    pub src: String,
    pub w: u32,
    pub h: u32,
    pub blob: bool,
}

/// What the page's right-click menu should hold, from the click's context.
pub struct MenuRequest {
    /// View coordinates (CSS px).
    pub x: f32,
    pub y: f32,
    /// (command id, label, enabled); an empty label is a separator.
    pub items: Vec<(i32, String, bool)>,
    pub callback: RunContextMenuCallback,
}

// The menu's own commands; CEF's builtins (back, copy, …) keep their ids.
pub const CMD_SAVE_MEDIA: i32 = 26500 + 1;
pub const CMD_COPY_MEDIA: i32 = 26500 + 2;
pub const CMD_OPEN_MEDIA: i32 = 26500 + 3;
pub const CMD_OPEN_LINK: i32 = 26500 + 4;
pub const CMD_OPEN_LINK_BESIDE: i32 = 26500 + 5;
pub const CMD_COPY_LINK: i32 = 26500 + 6;
pub const CMD_COPY_PAGE: i32 = 26500 + 7;
pub const CMD_PIP: i32 = 26500 + 8;
pub const CMD_NOTHING: i32 = 26500 + 9;

/// A video's state in CSS px relative to the viewport.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Video {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub vw: f32,
    pub vh: f32,
    /// Intrinsic stream dimensions, independent of the page's CSS layout.
    pub video_width: f64,
    pub video_height: f64,
    /// Visible fraction of the intrinsic picture (CSS can crop the source).
    pub picture: [f32; 4],
    pub paused: bool,
    pub ended: bool,
    pub muted: bool,
    /// Eligible for automatic PiP; silent previews stay on their page.
    pub audible: bool,
    pub t: f64,
    pub dur: f64,
}

/// What the page's tracker (assets/video.js) says: from Chromium's
/// binding, or fetched from WebKit's page (webkit.rs).
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub video: Option<Video>,
    pub media: Vec<Media>,
    /// Said by the top document (frames report too).
    pub top: bool,
    pub sleep_safe: bool,
    pub scroll: (f64, f64),
    /// Any <video> or <audio> on the page is playing.
    pub playing: bool,
    /// This frame has attached MediaKeys to a video.
    pub drm: bool,
    /// A bounded transport error code, never arbitrary page-provided prose.
    pub control_error: Option<String>,
    /// Media error/state and observed EME access outcomes only; no URLs,
    /// configuration, license bytes or arbitrary site error messages.
    pub media_diagnostic: Option<String>,
}

fn media_diagnostic(value: Option<&serde_json::Value>) -> Option<String> {
    let d=value.filter(|v|v.is_object())?;
    let state=|key: &str,max: u64| d.get(key).and_then(|v|v.as_u64()).filter(|n|*n<=max).unwrap_or(0);
    let error=match state("mediaError",4) {1=>"aborted",2=>"network failure",3=>"decode failure",4=>"source unsupported",_=>"none"};
    let mut text=format!("media error: {error}; ready: {}; network: {}",state("readyState",4),state("networkState",3));
    if let Some(eme)=d.get("eme").and_then(|v|v.as_array()) {
        for e in eme.iter().take(8) {
            let Some(key)=e.get("keySystem").and_then(|v|v.as_str()).filter(|s|!s.is_empty() && s.len()<=80 && s.bytes().all(|b|b.is_ascii_alphanumeric() || matches!(b,b'.'|b'-'))) else {continue};
            let Some(status)=e.get("status").and_then(|v|v.as_str()).filter(|s|matches!(*s,"requested"|"granted"|"denied")) else {continue};
            text.push_str(&format!("; EME access {key}: {status}"));
            if let Some(name)=e.get("error").and_then(|v|v.as_str()).filter(|s|matches!(*s,"NotSupportedError"|"SecurityError"|"NotAllowedError"|"InvalidStateError"|"TypeError"|"AbortError"|"QuotaExceededError")) {
                text.push_str(&format!(" ({name})"));
            }
        }
    }
    Some(text)
}

pub(crate) fn control_error_message(code: &str) -> Option<&'static str> {
    match code {
        "play-blocked" => Some("Start playback on the page, then try again"),
        "play-failed" => Some("The player could not start playback"),
        "seek-failed" => Some("The player could not seek to that position"),
        "volume-failed" => Some("The player could not change its volume"),
        "unavailable" => Some("This video is no longer available"),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct VideoFrames {
    reports: std::collections::BTreeMap<i64, Report>,
    selected: Option<i64>,
}

impl Shared {
    pub(crate) fn refresh_media(&mut self) {
        // PiP pins one JS world as well as one element. Missing video in
        // that world means a missing picture, never a switch to an ad.
        let selected = if self.pip_source {
            self.video_frames.selected
        } else {
            self.video_frames.reports.iter().filter_map(|(&id, r)| r.video.as_ref().map(|v| (id,v)))
            .max_by(|(a,av),(b,bv)| {
                (!av.paused && !av.ended).cmp(&(!bv.paused && !bv.ended))
                    .then_with(|| (av.w*av.h).total_cmp(&(bv.w*bv.h)))
                    .then_with(|| (Some(*a)==self.video_frames.selected).cmp(&(Some(*b)==self.video_frames.selected)))
                    .then_with(|| b.cmp(a))
            }).map(|(id,_)| id)
        };
        let video = selected.and_then(|id| self.video_frames.reports.get(&id)).and_then(|r| r.video.clone());
        let playing = self.video_frames.reports.values().any(|r| r.playing);
        let mut media = Vec::new();
        for item in self.video_frames.reports.values().flat_map(|r| &r.media) {
            if !media.iter().any(|m: &Media| m.kind==item.kind && m.src==item.src) { media.push(item.clone()); }
        }
        if self.video!=video || self.media!=media || self.media_playing!=playing { self.paints+=1; }
        self.video_frames.selected=selected; self.video=video; self.media=media; self.media_playing=playing;
    }

    fn record_media(&mut self, context: i64, report: Report) {
        if !self.video_frames.reports.contains_key(&context) && self.video_frames.reports.len()>=256 { return; }
        if report.drm { self.protected_video=true; }
        if report.top { self.sleep_safe=report.sleep_safe; self.scroll_position=report.scroll; }
        if let Some(code)=report.control_error.as_deref() {
            if self.video_frames.reports.get(&context).and_then(|r| r.control_error.as_deref())!=Some(code) {
                if let Some(message)=control_error_message(code) { self.said=Some(("VIDEO".into(),message.into())); }
            }
        }
        self.video_frames.reports.insert(context,report);
        self.refresh_media();
    }

    fn forget_media(&mut self, context: Option<i64>) {
        if context.is_none() || self.video_frames.selected == context {
            self.video_frames.selected = None;
        }
        if let Some(id)=context { self.video_frames.reports.remove(&id); }
        else { self.video_frames.reports.clear(); self.sleep_safe=false; }
        self.refresh_media();
    }
}

pub fn read_report(payload: &str) -> Report {
    let report = serde_json::from_str::<serde_json::Value>(payload).unwrap_or(serde_json::Value::Null);
    let media: Vec<Media> = report
        .get("media")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    Some(Media {
                        kind: m.get("k")?.as_str()?.to_string(),
                        src: m.get("src")?.as_str()?.to_string(),
                        w: m.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                        h: m.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                        blob: m.get("blob").and_then(|x| x.as_bool()).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let video = report.get("v").cloned().and_then(|p| {
        let f = |k: &str| p.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
        let b = |k: &str| p.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
        if !p.is_object() || !(f("w")>0.0 && f("h")>0.0 && f("vw")>0.0 && f("vh")>0.0) {
            return None;
        }
        Some(Video {
            x: f("x") as f32,
            y: f("y") as f32,
            w: f("w") as f32,
            h: f("h") as f32,
            vw: f("vw") as f32,
            vh: f("vh") as f32,
            video_width: f("videoWidth"),
            video_height: f("videoHeight"),
            picture: [f("dx") as f32,f("dy") as f32,p.get("dw").and_then(|v|v.as_f64()).unwrap_or(1.0) as f32,p.get("dh").and_then(|v|v.as_f64()).unwrap_or(1.0) as f32],
            paused: b("paused"),
            ended: b("ended"),
            muted: b("muted"),
            audible: b("audible"),
            t: f("t"),
            dur: f("dur"),
        })
    });
    let flag = |k: &str| report.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    Report {
        playing: flag("playing") || video.as_ref().is_some_and(|v| !v.paused && !v.ended),
        drm: flag("drm"),
        control_error: report.get("controlError").and_then(|v|v.as_str()).filter(|s|control_error_message(s).is_some()).map(str::to_string),
        media_diagnostic: media_diagnostic(report.get("diagnostic")),
        video,
        media,
        top: flag("top"),
        sleep_safe: flag("sleepSafe"),
        scroll: (report.get("scrollX").and_then(|v| v.as_f64()).unwrap_or(0.0), report.get("scrollY").and_then(|v| v.as_f64()).unwrap_or(0.0)),
    }
}

#[cfg(test)]
mod report_tests {
    use super::{read_report, Report, Shared};

    #[test]
    fn overlays_take_precedence_over_native_errors_and_index() {
        use crate::interstitial::{Page, Kind};
        let mut s = Shared { interstitial: Some(Page::index()), ..Default::default() };
        assert!(s.transcript().is_none());
        s.overlay = Some(Page::permission("https://example.test", "camera"));
        assert_eq!(s.transcript().unwrap().kind, Kind::Permission);
        s.interstitial = Some(Page::unreachable("https://example.test", "ERR_FAILED", false));
        assert_eq!(s.transcript().unwrap().kind, Kind::Permission);
        s.overlay = None;
        assert_eq!(s.transcript().unwrap().kind, Kind::Unreachable);
    }

    #[test]
    fn the_tracker_report_says_what_plays_where() {
        let r = read_report(r#"{"v":{"x":0,"y":0,"w":640,"h":360,"vw":1280,"vh":720,"videoWidth":1920,"videoHeight":1080,"paused":false,"ended":false,"muted":true,"t":12.5,"dur":3600},"media":[{"k":"video","src":"blob:x","w":1920,"h":1080,"blob":true}],"playing":false,"top":true,"scrollX":0,"scrollY":40,"sleepSafe":false}"#);
        assert!(r.top);
        // A playing video counts even where the page-wide flag says otherwise.
        assert!(r.playing);
        assert!(!r.sleep_safe);
        assert_eq!(r.scroll, (0.0, 40.0));
        let v = r.video.unwrap();
        assert_eq!((v.video_width, v.video_height, v.t, v.dur, v.muted), (1920.0, 1080.0, 12.5, 3600.0, true));
        assert_eq!(r.media.len(), 1);
        // Sound alone is playing too.
        let audio = read_report(r#"{"v":null,"media":[],"playing":true,"top":false,"sleepSafe":true}"#);
        assert!(audio.playing && audio.video.is_none() && !audio.top && audio.sleep_safe);
        // Nothing said yet: nothing plays, and it is not known to be safe to sleep.
        assert_eq!(read_report(""), Report::default());
    }

    fn frame(top: bool, width: u32, paused: bool, src: &str) -> Report {
        read_report(&serde_json::json!({"top":top,"v":{"x":10,"y":20,"w":width,"h":180,"vw":1280,"vh":720,"paused":paused},
            "media":[{"k":"video","src":src}],"sleepSafe":false}).to_string())
    }

    #[test]
    fn frames_keep_the_selected_video_and_route_commands_to_its_world() {
        let mut s=Shared::default();
        s.record_media(10,frame(true,960,true,"main"));
        s.record_media(20,frame(false,320,false,"child"));
        assert_eq!(s.video_frames.selected,Some(20));
        assert!(s.media_playing);
        assert_eq!(s.media.len(),2);
        s.record_media(30,Report::default());
        assert_eq!(s.video_frames.selected,Some(20),"an empty sibling cannot erase the player");
        s.record_media(10,frame(true,960,true,"main"));
        assert_eq!(s.video_frames.selected,Some(20),"a paused top-page player cannot steal the controls");
        let params=super::media_evaluation("__nus.toggle()",s.video_frames.selected.unwrap());
        assert_eq!(params["contextId"],20);
        assert_eq!(params["userGesture"],true);
        assert_eq!(params["expression"],"window.__nus && (__nus.toggle())");
        s.forget_media(Some(20));
        assert_eq!(s.video_frames.selected,Some(10));
        assert!(!s.media_playing);
        assert_eq!(s.media.len(),1);
        s.forget_media(None);
        assert!(s.video.is_none() && s.media.is_empty() && !s.sleep_safe);
    }

    #[test]
    fn pinned_frame_survives_a_competing_player_and_cannot_be_replaced_after_removal() {
        let mut s = Shared::default();
        s.record_media(20, frame(false, 320, false, "source"));
        s.pip_source = true;
        s.record_media(20, frame(false, 320, true, "source"));
        s.record_media(10, frame(true, 960, false, "other"));
        assert_eq!(s.video_frames.selected, Some(20));
        assert!(s.video.as_ref().unwrap().paused);
        s.record_media(20, Report::default());
        assert!(s.video.is_none());
        s.record_media(20, frame(false, 320, true, "source"));
        assert!(s.video.is_some());
        s.forget_media(Some(20));
        s.record_media(20, frame(false, 320, true, "replacement"));
        assert!(s.video.is_none() && s.video_frames.selected.is_none());
        s.pip_source = false;
        s.refresh_media();
        assert_eq!(s.video_frames.selected, Some(10));
    }

    #[test]
    fn equal_frame_candidates_are_stable_and_audio_survives_video_updates() {
        let mut s=Shared::default();
        s.record_media(20,frame(false,320,true,"same"));
        s.record_media(10,frame(true,320,true,"same"));
        assert_eq!(s.video_frames.selected,Some(20),"equal players keep the current selection");
        assert_eq!(s.media.len(),1,"a parent scanning a child must not duplicate its media");
        s.record_media(30,read_report(r#"{"playing":true,"v":null,"media":[{"k":"audio","src":"song"}]}"#));
        s.record_media(10,frame(true,320,true,"same"));
        assert!(s.media_playing);
        s.forget_media(Some(30));
        assert!(!s.media_playing);
    }

    #[test]
    fn transport_errors_are_allowlisted_and_reported_once_per_transition() {
        let mut s=Shared::default();
        let failed=r#"{"controlError":"play-blocked","drm":true}"#;
        s.record_media(10,read_report(failed));
        assert!(s.said.take().is_some());
        s.record_media(10,read_report(failed));
        assert!(s.said.is_none());
        s.record_media(10,Report::default());
        assert!(s.protected_video,"a clear report cannot release the document DRM guard");
        s.record_media(10,read_report(failed));
        assert!(s.said.take().is_some());
        assert!(read_report(r#"{"controlError":"untrusted page text"}"#).control_error.is_none());
        for payload in [r#"{"v":true}"#,r#"{"v":{"w":0,"h":10,"vw":10,"vh":10}}"#] {
            assert!(read_report(payload).video.is_none());
        }
    }

    #[test]
    fn media_diagnostics_keep_only_bounded_codes_and_access_outcomes() {
        let r=read_report(r#"{"diagnostic":{"mediaError":4,"readyState":0,"networkState":3,"url":"secret","eme":[{"keySystem":"com.apple.fps","status":"granted"},{"keySystem":"com.widevine.alpha","status":"denied","error":"NotSupportedError","message":"secret license"},{"keySystem":"https://secret","status":"denied"}]}}"#);
        let d=r.media_diagnostic.unwrap();
        assert!(d.contains("source unsupported") && d.contains("network: 3"));
        assert!(d.contains("EME access com.apple.fps: granted"));
        assert!(d.contains("com.widevine.alpha: denied (NotSupportedError)"));
        assert!(!d.contains("secret"));
        assert!(read_report(r#"{"diagnostic":null}"#).media_diagnostic.is_none());
    }
}

fn debug_port(value: Option<&str>, private: bool) -> Option<u16> {
    if private { return None; }
    value.and_then(|s| s.parse::<u16>().ok()).filter(|p| *p >= 1024)
}
fn external_debug_port() -> Option<u16> {
    debug_port(std::env::var("NUS_REMOTE_DEBUGGING_PORT").ok().as_deref(), crate::private::enabled())
}

fn media_evaluation(expr: &str, context: i64) -> serde_json::Value {
    serde_json::json!({"expression":format!("window.__nus && ({expr})"),"contextId":context,"userGesture":true})
}

#[cfg(test)]
mod debugging_tests {
    #[test] fn external_debugging_requires_a_valid_explicit_port_and_is_never_private() {
        for value in [None, Some(""), Some("0"), Some("80"), Some("65536"), Some("localhost:9229")] {assert_eq!(super::debug_port(value, false),None);}
        assert_eq!(super::debug_port(Some("9229"), false),Some(9229));
        assert_eq!(super::debug_port(Some("9229"), true),None);
    }
}

wrap_life_span_handler! {
    struct NativeDevToolsLife { _unit: () }
    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser { LIVE_BROWSERS.with(|v| v.borrow_mut().insert(b.identifier())); }
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser { LIVE_BROWSERS.with(|v| v.borrow_mut().remove(&b.identifier())); }
        }
    }
}
wrap_client! {
    struct NativeDevToolsClient { life: LifeSpanHandler }
    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(self.life.clone()) }
    }
}

pub type SharedRef = StdRc<RefCell<Shared>>;

/// Injected into every document: `window.print()` asks nus, which saves
/// the page as a PDF (a page drawn offscreen has no print dialog).
const PRINT_JS: &str = "(()=>{try{const p=function(){try{nusPrint('')}catch(e){}};Object.defineProperty(window,'print',{value:p,writable:true,configurable:true})}catch(e){}})()";

/// Base64 as DevTools sends binary.
fn decode64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c { b'A'..=b'Z' => Some(c - b'A'), b'a'..=b'z' => Some(c - b'a' + 26), b'0'..=b'9' => Some(c - b'0' + 52), b'+' => Some(62), b'/' => Some(63), _ => None };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for v in s.bytes().filter_map(val) {
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// `<title>.pdf` in the downloads folder, never over a file already there.
fn save_pdf(title: &str, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    if !bytes.starts_with(b"%PDF") {
        return Err("the PDF came back empty".into());
    }
    let dir = downloads_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem: String = title.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { ' ' } else { c }).collect::<String>().trim().chars().take(80).collect();
    let stem = if stem.is_empty() { "page".to_string() } else { stem };
    let mut path = dir.join(format!("{stem}.pdf"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{stem} ({n}).pdf"));
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Injected into every document: tracks the largest playing <video>, reports
/// it through the `nusVideo` binding, and exposes transport on `__nus`.
pub const VIDEO_JS: &str = include_str!("../assets/video.js");

/// What a page shows where it paints no background: opaque white, as in
/// Chrome. It has to be set on every browser. For an off-screen browser CEF
/// reads only the browser's own colour, and its default (alpha 0) turns on
/// transparent painting, so the global `background_color` never applies.
/// A page that sets no background would show the theme's PAGE colour
/// through it.
pub const PAGE_CANVAS: u32 = 0xFFFF_FFFF;

#[derive(Clone)]
pub struct AppHandler;

wrap_app! {
    pub struct AppBuilder {
        handler: AppHandler,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefStringUtf16>,
            command_line: Option<&mut CommandLine>,
        ) {
            // Chromium deliberately launches some service roles unsandboxed.
            // Only sanitize the browser's user switches; preserve child policy.
            if _process_type.is_some_and(|p| !p.to_string().is_empty()) { return; }
            let Some(cl) = command_line else { return };
            for flag in ["no-sandbox","disable-gpu-sandbox","disable-seccomp-filter-sandbox","disable-namespace-sandbox","single-process","in-process-gpu","disable-site-isolation-trials"] {
                // A debug build's scripted checks keep the one CEF set from
                // its own settings (browser_runtime::test_unsandboxed).
                if flag == "no-sandbox" && crate::browser_runtime::test_unsandboxed() { continue; }
                cl.remove_switch(Some(&flag.into()));
            }
            cl.append_switch(Some(&"site-per-process".into()));
            cl.append_switch(Some(&"no-startup-window".into()));
            // Chromium's first run is Chrome's, not ours. Without initial
            // preferences, Linux defaults to requiring a EULA dialog an
            // embedded engine cannot show, and quits with code 28
            // (EULA_REFUSED) on every fresh profile.
            cl.append_switch(Some(&"no-first-run".into()));
            // Disposable HTTP cache; cookies and site storage stay.
            cl.append_switch_with_value(Some(&"disk-cache-size".into()), Some(&"67108864".into()));
            cl.append_switch(Some(&"noerrdialogs".into()));
            cl.append_switch(Some(&"hide-crash-restore-bubble".into()));
            // Production uses the OS keychain. Only explicitly isolated
            // screenshot fixtures may bypass it to avoid credential dialogs.
            cl.remove_switch(Some(&"use-mock-keychain".into()));
            if cfg!(target_os="macos") && std::env::var_os("NUS_SHOT").is_some()
                && std::env::var_os("NUS_SHOT_DIR").is_some() && std::env::var_os("NUS_TEST_REAL_KEYCHAIN").is_none() {
                cl.append_switch(Some(&"use-mock-keychain".into()));
            }
            if !crate::browser::SMOOTH_SCROLL.load(std::sync::atomic::Ordering::Relaxed) {
                cl.append_switch(Some(&"disable-smooth-scrolling".into()));
            }
            // BROWSER · SCROLLBARS. Overlay is a Chromium feature on Windows
            // and Linux (macOS follows the system); the feature list is
            // merged, never replaced, in case CEF put its own there first.
            match crate::browser::SCROLLBARS.load(std::sync::atomic::Ordering::Relaxed) {
                0 => {
                    let had = if cl.has_switch(Some(&"enable-features".into())) != 0 { CefString::from(&cl.switch_value(Some(&"enable-features".into()))).to_string() } else { String::new() };
                    let all = if had.is_empty() { "OverlayScrollbar".to_string() } else { format!("{had},OverlayScrollbar") };
                    cl.append_switch_with_value(Some(&"enable-features".into()), Some(&all.as_str().into()));
                }
                // Hidden is per page, so it can change live (hide_scrollbars).
                _ => {}
            }
            // Back and forward rebuild the page rather than restoring it from
            // the back-forward cache: a page restored into a windowless view
            // comes back without painting, so the page it replaced stayed on
            // screen until a reload. Merged, like enable-features.
            let had = if cl.has_switch(Some(&"disable-features".into())) != 0 { CefString::from(&cl.switch_value(Some(&"disable-features".into()))).to_string() } else { String::new() };
            let all = if had.is_empty() { "BackForwardCache".to_string() } else { format!("{had},BackForwardCache") };
            cl.append_switch_with_value(Some(&"disable-features".into()), Some(&all.as_str().into()));
            if std::env::var_os("NUS_AUTOPLAY").is_some() {
                cl.append_switch_with_value(Some(&"autoplay-policy".into()), Some(&"no-user-gesture-required".into()));
            }
            // Native DevTools uses CEF's in-process connection. Exposing CDP
            // over TCP is a deliberate developer opt-in, never incognito.
            cl.remove_switch(Some(&"remote-debugging-port".into()));
            cl.remove_switch(Some(&"remote-debugging-pipe".into()));
            cl.remove_switch(Some(&"remote-allow-origins".into()));
            if let Some(port) = external_debug_port() {
                cl.append_switch_with_value(Some(&"remote-debugging-address".into()), Some(&"127.0.0.1".into()));
                cl.append_switch_with_value(Some(&"remote-debugging-port".into()), Some(&port.to_string().as_str().into()));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(BpHandler::new(()))
        }
    }
}

wrap_browser_process_handler! {
    pub struct BpHandler {
        _unit: (),
    }

    impl BrowserProcessHandler {
        fn on_schedule_message_pump_work(&self, delay_ms: i64) { crate::browser_runtime::schedule(delay_ms); }
        fn on_before_child_process_launch(&self, command_line: Option<&mut CommandLine>) {
            let Some(cl) = command_line else { return };
            cl.append_switch(Some(&"disable-session-crashed-bubble".into()));
        }
    }
}

fn software_frame_size(w: i32, h: i32, limit: u32) -> Option<(u32, u32, usize)> {
    let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    if w == 0 || h == 0 || w > limit || h > limit { return None; }
    let length = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    (length <= isize::MAX as usize).then_some((w, h, length))
}

#[derive(Clone)]
pub struct SoftwareFrame {
    texture: wgpu::Texture,
    bind: Arc<wgpu::BindGroup>,
}

#[derive(Clone)]
pub struct Osr {
    pub shared: SharedRef,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub software: StdRc<RefCell<[Option<SoftwareFrame>; 2]>>,
    pub bind_texture: StdRc<dyn Fn(&wgpu::Texture) -> Arc<wgpu::BindGroup>>,
}

wrap_render_handler! {
    pub struct RenderBuilder {
        osr: Osr,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let s = self.osr.shared.borrow();
                rect.x = 0;
                rect.y = 0;
                rect.width = (s.size.0.max(1.0)) as i32;
                rect.height = (s.size.1.max(1.0)) as i32;
            }
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> ::std::os::raw::c_int {
            let Some(info) = info else { return 0 };
            let s = self.osr.shared.borrow();
            info.device_scale_factor = s.scale;
            info.depth = 24;
            info.depth_per_component = 8;
            let r = Rect { x: 0, y: 0, width: s.size.0 as i32, height: s.size.1 as i32 };
            info.rect = Rect { ..r };
            info.available_rect = r;
            1
        }

        fn screen_point(
            &self,
            _browser: Option<&mut Browser>,
            view_x: ::std::os::raw::c_int,
            view_y: ::std::os::raw::c_int,
            screen_x: Option<&mut ::std::os::raw::c_int>,
            screen_y: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let s = self.osr.shared.borrow();
            let scale = s.scale;
            if let Some(x) = screen_x {
                *x = s.window_pos.0 + (s.origin.0 / scale) as i32 + view_x;
            }
            if let Some(y) = screen_y {
                *y = s.window_pos.1 + (s.origin.1 / scale) as i32 + view_y;
            }
            1
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: ::std::os::raw::c_int) {
            let mut s = self.osr.shared.borrow_mut();
            s.select.shown = show != 0;
            if show == 0 {
                s.select.bind = None;
            }
            s.paints += 1;
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let Some(r) = rect {
                let mut s = self.osr.shared.borrow_mut();
                s.select.rect = (r.x, r.y, r.width, r.height);
            }
        }

        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            if self.osr.shared.borrow().suspended { return; }
            let Some(info) = info else { return };
            let popup = type_ != PaintElementType::default();
            use cef::osr_texture_import::shared_texture_handle::SharedTextureHandle;
            let handle = SharedTextureHandle::new(info);
            let import = crate::perf::scope("page_import");
            // SAFETY: inside CEF's own callback, with its current frame, on
            // the device and queue the compositor draws with. The import
            // copies the frame and waits, so the texture outlives the call.
            let imported = unsafe { handle.import_texture(&self.osr.device, &self.osr.queue) };
            drop(import);
            match imported {
                Ok(texture) => {
                    let bind = (self.osr.bind_texture)(&texture);
                    let mut s = self.osr.shared.borrow_mut();
                    if popup {
                        // A <select> dropdown or similar widget, composited over the page.
                        s.select.bind = Some(bind);
                    } else {
                        if s.bind.is_none() {
                            tracing::info!("first paint +{}ms", s.created.elapsed().as_millis());
                        }
                        s.bind = Some(bind);
                        s.view_painted();
                        let size = (texture.width(), texture.height());
                        if s.paint_size != size { tracing::info!("page paint {}x{} for view {:?} at {}x", size.0, size.1, s.size, s.scale); }
                        s.paint_size = size;
                    }
                    s.paints += 1;
                }
                Err(e) => tracing::warn!("texture import: {e:?}"),
            }
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty: Option<&[Rect]>,
            buffer: *const u8,
            w: ::std::os::raw::c_int,
            h: ::std::os::raw::c_int,
        ) {
            if self.osr.shared.borrow().suspended || buffer.is_null() { return; }
            let Some((width, height, length)) = software_frame_size(w, h, self.osr.device.limits().max_texture_dimension_2d) else { return };
            let popup = type_ != PaintElementType::VIEW;
            let mut textures = self.osr.software.borrow_mut();
            let slot = &mut textures[usize::from(popup)];
            if slot.as_ref().is_none_or(|frame| frame.texture.width() != width || frame.texture.height() != height) {
                let texture = self.osr.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("CEF BGRA frame"),
                    size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                    mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let bind = (self.osr.bind_texture)(&texture);
                *slot = Some(SoftwareFrame { texture, bind });
            }
            let frame = slot.as_ref().unwrap();
            let texture = &frame.texture;
            // CEF owns width*height*4 BGRA bytes for this callback. write_texture
            // copies them now; no borrowed Chromium memory escapes the callback.
            let pixels = unsafe { std::slice::from_raw_parts(buffer, length) };
            self.osr.queue.write_texture(
                texture.as_image_copy(), pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
                texture.size(),
            );
            let bind = frame.bind.clone();
            let mut s = self.osr.shared.borrow_mut();
            if popup { s.select.bind = Some(bind); }
            else {
                s.bind = Some(bind);
                s.paint_size = (width, height);
                s.view_painted();
            }
            s.paints += 1;
            crate::browser_runtime::wake();
        }
    }
}

#[derive(Clone)]
pub struct Display {
    pub shared: SharedRef,
}

wrap_display_handler! {
    pub struct DisplayBuilder {
        d: Display,
    }

    impl DisplayHandler {
        /// The page went fullscreen (a video's button, the Fullscreen API)
        /// or came back: the app gives it the whole screen, or takes it back.
        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: ::std::os::raw::c_int) {
            let mut s = self.d.shared.borrow_mut();
            s.page_fullscreen = Some(fullscreen != 0);
            s.paints += 1;
        }
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(t) = title {
                let mut s = self.d.shared.borrow_mut();
                if s.native.is_none() && s.native_ask.is_none() { s.title = t.to_string(); }
            }
        }

        fn on_status_message(&self, _browser: Option<&mut Browser>, value: Option<&CefString>) {
            self.d.shared.borrow_mut().hover_url = value.map(|v| v.to_string()).unwrap_or_default();
        }

        fn on_address_change(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            let main = frame.map(|f| f.is_main() != 0).unwrap_or(true);
            if let (true, Some(u)) = (main, url) {
                let mut s = self.d.shared.borrow_mut();
                tracing::info!("address {} +{}ms", u, s.created.elapsed().as_millis());
                let u = u.to_string();
                if s.settled && u != s.url && !u.starts_with("about:") {
                    s.address_changed = Some(crate::clock::now());
                }
                if u != s.url && !s.find.query.is_empty() {
                    s.find.changed = true;
                    s.find.count = 0;
                    s.find.active = 0;
                    s.find.rect = None;
                }
                s.address(&u);
            }
            // A new page is on its way: draw it as soon as it paints, even
            // when it arrives in a fresh process the frame clock has not met.
            if main {
                if let Some(h) = browser.and_then(|b| b.host()) {
                    h.invalidate(PaintElementType::VIEW);
                    h.send_external_begin_frame();
                }
                self.d.shared.borrow_mut().paints += 1;
            }
        }

        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            if { let s = self.d.shared.borrow(); s.native.is_some() || s.native_ask.is_some() } { return; }
            let Some(list) = icon_urls else { return };
            let raw: *const cef::sys::_cef_string_list_t = (&*list).into();
            let Some(raw) = (unsafe { raw.as_ref() }) else { return };
            let raw = raw as *const _ as *mut cef::sys::_cef_string_list_t;
            let mut first = None;
            unsafe {
                let n = cef::sys::cef_string_list_size(raw);
                for i in 0..n {
                    let mut v = std::mem::zeroed();
                    if cef::sys::cef_string_list_value(raw, i, &mut v) > 0 {
                        let s = CefString::from(std::ptr::from_ref(&v)).to_string();
                        // Prefer a raster icon; SVG favicons don't rasterize here.
                        if first.is_none() || (!s.ends_with(".svg") && first.as_deref().is_some_and(|f: &str| f.ends_with(".svg"))) {
                            first = Some(s);
                        }
                    }
                }
            }
            let Some(url) = first else { return };
            if let Some(h) = browser.and_then(|b| b.host()) {
                download_favicon(&h, &self.d.shared, &url, None);
            }
        }

        fn on_loading_progress_change(&self, browser: Option<&mut Browser>, progress: f64) {
            let mut s = self.d.shared.borrow_mut();
            if s.native.is_some() || s.native_ask.is_some() { return; }
            if progress >= 1.0 && s.loading {
                if !crate::private::enabled() { tracing::info!("loaded {} +{}ms", s.url, s.created.elapsed().as_millis()); }
            }
            s.progress = progress.clamp(0.0,1.0);
            s.paints += 1;
            let restore = if progress >= 1.0 { s.restore_scroll.take() } else { None };
            drop(s);
            if let Some((x,y)) = restore.filter(|(x,y)| x.is_finite() && y.is_finite()) {
                if let Some(frame) = browser.and_then(|b|b.main_frame()) {
                    frame.execute_java_script(Some(&format!("scrollTo({x},{y})").as_str().into()), None, 0);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct FaviconSink {
    pub shared: SharedRef,
    pub url: String,
    pub epoch: u64,
}

fn download_favicon(host: &BrowserHost, shared: &SharedRef, url: &str, requested_epoch: Option<u64>) {
    let epoch = requested_epoch.or_else(|| shared.borrow_mut().request_favicon(url));
    let Some(epoch) = epoch else { return };
    let mut cb = FaviconBuilder::new(FaviconSink { shared: shared.clone(), url: url.into(), epoch });
    // Chromium's favicon request uses this browser's context/cache. No
    // separate client, identity service, persistent logo files, or cookies.
    host.download_image(Some(&url.into()), 1, 64, 0, Some(&mut cb));
}

wrap_download_image_callback! {
    pub struct FaviconBuilder {
        f: FaviconSink,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _image_url: Option<&CefString>, http_status_code: ::std::os::raw::c_int, image: Option<&mut Image>) {
            if !self.f.shared.borrow().favicon_current(self.f.epoch, &self.f.url) { return; }
            let Some(img) = image else { return };
            if http_status_code >= 400 || img.is_empty() != 0 {
                return;
            }
            let (mut w, mut h) = (0i32, 0i32);
            let Some(bin) = img.as_bitmap(1.0, ColorType::BGRA_8888, AlphaType::POSTMULTIPLIED, Some(&mut w), Some(&mut h)) else { return };
            let mut bytes = vec![0u8; bin.size()];
            let n = bin.data(Some(&mut bytes), 0);
            bytes.truncate(n);
            if w <= 0 || h <= 0 || bytes.len() < (w * h * 4) as usize {
                return;
            }
            let tone = favicon_tone(&bytes);
            self.f.shared.borrow_mut().favicon = Some(Favicon { url: self.f.url.clone(), w: w as u32, h: h as u32, bgra: bytes, tone });
        }
    }
}

#[derive(Clone)]
pub struct Observer {
    pub shared: SharedRef,
}

wrap_dev_tools_message_observer! {
    pub struct ObserverBuilder {
        o: Observer,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message_id: ::std::os::raw::c_int, success: ::std::os::raw::c_int, result: Option<&[u8]>) {
            tracing::debug!("cdp result id={message_id} ok={success} {}", result.map(|r| String::from_utf8_lossy(r).chars().take(160).collect::<String>()).unwrap_or_default());
            {
                // The page's print, as a PDF: written straight to disk here,
                // since a PDF is usually larger than a reply may be kept.
                let mut s = self.o.shared.borrow_mut();
                if s.print_msg == Some(message_id) {
                    s.print_msg = None;
                    let title = s.title.clone();
                    let outcome = if success == 0 {
                        Err("the page couldn't be turned into a PDF".to_string())
                    } else {
                        result.and_then(|r| serde_json::from_slice::<serde_json::Value>(r).ok())
                            .and_then(|v| v.get("data").and_then(|d| d.as_str()).map(decode64))
                            .ok_or_else(|| "the PDF didn't arrive".to_string())
                            .and_then(|bytes| save_pdf(&title, &bytes))
                    };
                    s.print_saved = Some(outcome);
                    s.paints += 1;
                    return;
                }
            }
            {
                let mut s = self.o.shared.borrow_mut();
                if s.stop_msg == Some(message_id) {
                    s.stop_msg = None;
                    // "Target crashed" once it has gone is the answer it worked.
                    if success == 0 && s.stopping.is_some() {
                        let why = result.and_then(|r| serde_json::from_slice::<serde_json::Value>(r).ok()).and_then(|v| v["message"].as_str().map(String::from)).unwrap_or_default();
                        tracing::warn!("stop: Chromium didn't crash the renderer: {why}");
                        // Say so on the page that isn't responding, rather than claim it stopped.
                        s.stopping = None;
                        s.interstitial = None;
                        let (url, secs, seen) = (s.url.clone(), s.hung_secs, s.seen());
                        let mut page = crate::interstitial::Page::hung(&url, secs, &seen);
                        page.notes.push(crate::interstitial::Note { label: "Termination refused".into(), lines: vec![if why.is_empty() { "Chromium did not terminate the renderer".into() } else { format!("Chromium: {why}") }] });
                        s.overlay = Some(page);
                        s.paints += 1;
                    }
                    return;
                }
            }
            {
                // The watch's question, answered: the page is alive.
                let mut s = self.o.shared.borrow_mut();
                if s.ping.is_some_and(|(id, _)| id == message_id) {
                    // Any answer, a failed evaluation included (no context
                    // between documents), means the renderer is taking
                    // messages: a stuck one sends none.
                    s.ping = None;
                    s.answered = Some(crate::clock::now());
                    if s.hung.is_none() && s.overlay.as_ref().is_some_and(|o| o.kind == crate::interstitial::Kind::Hung) {
                        s.overlay = None;
                        s.paints += 1;
                    }
                    return;
                }
            }
            if success == 0 {
                return;
            }
            let Some(result) = result else { return };
            if result.len() > 1024 * 1024 {
                let mut s=self.o.shared.borrow_mut();
                if s.replies.len()>=16 {s.replies.remove(0);}
                s.replies.push((message_id,serde_json::json!({"exceptionDetails":{"text":"Result exceeds nus’s 1 MiB inspection limit. Request a smaller section."}})));
                return;
            }
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(result) {
                if let Some(id) = v.pointer("/targetInfo/targetId").and_then(|t| t.as_str()) {
                    self.o.shared.borrow_mut().target_id = Some(id.to_string());
                }
                let mut s = self.o.shared.borrow_mut();
                if s.replies.len() >= 16 {
                    s.replies.remove(0);
                }
                s.replies.push((message_id, v));
            }
        }

        fn on_dev_tools_event(&self, _browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
            let Some(method) = method else { return };
            let method = method.to_string();
            let Some(params) = params else { return };
            // Inspectors retain a bounded diagnostic sample, not arbitrarily
            // large console objects or page-generated payloads.
            if params.len() > 256 * 1024 { return; }
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(params) else { return };
            // Chrome error documents report the attempted destination here even
            // when CEF's display callback retains the original redirect URL.
            if method=="Page.frameNavigated" && v.pointer("/frame/parentId").is_none() {
                if let Some(failed)=v.pointer("/frame/unreachableUrl").and_then(|v|v.as_str()).filter(|s|!s.is_empty()) {
                    self.o.shared.borrow_mut().failed(failed,true);
                } else if let Some(address)=v.pointer("/frame/url").and_then(|v|v.as_str()) {
                    self.o.shared.borrow_mut().address(address);
                }
            }
            // The page's console and network, kept for eyes (`nus mcp`) and the block beside.
            let entry = match method.as_str() {
                "Runtime.consoleAPICalled" => {
                    let args: Vec<String> = v.get("args").and_then(|a| a.as_array()).map(|a| a.iter().map(|x| x.get("value").map(|val| match val { serde_json::Value::String(s) => s.clone(), other => other.to_string() }).or_else(|| x.get("description").and_then(|d| d.as_str()).map(String::from)).unwrap_or_default()).collect()).unwrap_or_default();
                    Some(serde_json::json!({ "kind": "console", "level": v.get("type").and_then(|t| t.as_str()).unwrap_or("log"), "text": args.join(" "), "at": v.get("timestamp") }))
                }
                "Runtime.exceptionThrown" => Some(serde_json::json!({ "kind": "console", "level": "error", "text": v.pointer("/exceptionDetails/exception/description").or_else(|| v.pointer("/exceptionDetails/text")).and_then(|t| t.as_str()).unwrap_or("exception"), "at": v.get("timestamp") })),
                "Network.requestWillBeSent" => Some(serde_json::json!({ "kind": "request", "id": v.get("requestId"), "method": v.pointer("/request/method"), "url": v.pointer("/request/url"), "type": v.get("type"), "at": v.get("timestamp") })),
                "Network.responseReceived" => Some(serde_json::json!({ "kind": "response", "id": v.get("requestId"), "status": v.pointer("/response/status"), "url": v.pointer("/response/url"), "mime": v.pointer("/response/mimeType"), "type": v.get("type"), "at": v.get("timestamp"), "ttfb": v.pointer("/response/timing/receiveHeadersEnd") })),
                "Network.loadingFailed" => Some(serde_json::json!({ "kind": "response", "id": v.get("requestId"), "status": 0, "error": v.get("errorText"), "type": v.get("type"), "at": v.get("timestamp") })),
                _ => None,
            };
            if let Some(mut e) = entry {
                for key in ["text","url","id"] {
                    if let Some(serde_json::Value::String(text))=e.get_mut(key) {
                        if text.len()>4096 {let mut end=4096;while !text.is_char_boundary(end){end-=1;}text.truncate(end);text.push_str("…");}
                    }
                }
                let mut s = self.o.shared.borrow_mut();
                if s.log.len() >= 400 {
                    s.log.remove(0);
                }
                s.log.push(e);
                return;
            }
            match method.as_str() {
                "Runtime.executionContextCreated" => {
                    let c = v.get("context");
                    let default = c.and_then(|c| c.pointer("/auxData/isDefault")).and_then(|d| d.as_bool()).unwrap_or(false);
                    if let (true, Some(id), Some(origin)) = (default, c.and_then(|c| c.get("id")).and_then(|i| i.as_i64()), c.and_then(|c| c.get("origin")).and_then(|o| o.as_str())) {
                        let mut s = self.o.shared.borrow_mut();
                        if s.contexts.len() < 256 { s.contexts.insert(id, origin.to_string()); }
                    }
                    return;
                }
                "Runtime.executionContextDestroyed" => {
                    if let Some(id) = v.get("executionContextId").and_then(|i| i.as_i64()) {
                        let mut s=self.o.shared.borrow_mut(); s.contexts.remove(&id); s.forget_media(Some(id));
                    }
                    return;
                }
                "Runtime.executionContextsCleared" => {
                    let mut s=self.o.shared.borrow_mut(); s.contexts.clear(); s.forget_media(None);
                    return;
                }
                _ => {}
            }
            if method != "Runtime.bindingCalled" {
                return;
            }
            // A command from an interstitial: only with the token that page
            // was written with, which no site can read.
            if v.get("name").and_then(|n| n.as_str()) == Some("nusInterstitial") {
                let Some(sent) = v.get("payload").and_then(|p| p.as_str()).and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok()) else { return };
                let mut s = self.o.shared.borrow_mut();
                let ok = s.interstitial.as_ref().is_some_and(|p| sent.get("token").and_then(|t| t.as_str()) == Some(p.token.as_str()));
                if let (true, Some(verb)) = (ok, sent.get("verb").and_then(|t| t.as_str())) {
                    s.interstitial_acts.push(verb.to_string());
                    s.paints += 1;
                    crate::browser_runtime::wake();
                }
                return;
            }
            // A password form: the site is the context Chromium names, not the page's say.
            if v.get("name").and_then(|n| n.as_str()) == Some("nusPassword") {
                if crate::private::enabled() { return; }
                let Some(context) = v.get("executionContextId").and_then(|i| i.as_i64()) else { return };
                let payload = v.get("payload").and_then(|p| p.as_str()).filter(|p| p.len() < 8192).and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok());
                let mut s = self.o.shared.borrow_mut();
                let Some(origin) = s.contexts.get(&context).cloned() else { return };
                let text = |k: &str| payload.as_ref().and_then(|p| p.get(k)).and_then(|x| x.as_str()).unwrap_or("").to_string();
                let report = match text("kind").as_str() {
                    "sent" if !text("pass").is_empty() => crate::passwords::Report::Sent { origin, user: text("user"), pass: text("pass") },
                    "away" => crate::passwords::Report::Away { context },
                    "focus" => {
                        let Some(p) = payload.as_ref() else { return };
                        let num = |x: Option<&serde_json::Value>| x.and_then(|n| n.as_f64()).filter(|n| n.is_finite()).unwrap_or(0.0) as f32;
                        let rect = p.get("rect").and_then(|r| r.as_array()).filter(|r| r.len() == 4);
                        let Some(rect) = rect.map(|r| [num(r.first()), num(r.get(1)), num(r.get(2)), num(r.get(3))]) else { return };
                        let kinds = p.get("kinds").and_then(|k| k.as_array()).map(|k| k.iter().take(32).filter_map(|x| x.as_str()).map(|x| x.chars().take(32).collect()).collect()).unwrap_or_default();
                        let Some(token) = p.get("token").and_then(|n| n.as_i64()).filter(|n| *n > 0) else { return };
                        crate::passwords::Report::Focus { origin, context, token, field: text("field"), kinds, rect, dpr: num(p.get("dpr")).clamp(0.25, 8.0), value: text("value").chars().take(64).collect() }
                    }
                    "filled" => {
                        let fields = payload.as_ref().and_then(|p| p.get("fields")).and_then(|f| f.as_object())
                            .map(|f| f.iter().take(32).filter_map(|(k, v)| Some((k.chars().take(32).collect(), v.as_str()?.chars().take(256).collect()))).collect())
                            .unwrap_or_default();
                        crate::passwords::Report::Filled { origin, fields }
                    }
                    _ => return,
                };
                if s.passwords.len() < 64 { s.passwords.push(report); }
                s.paints += 1;
                crate::browser_runtime::wake();
                return;
            }
            if v.get("name").and_then(|n| n.as_str()) == Some("nusOverscroll") {
                if v.get("payload").and_then(|p| p.as_str()) == Some("r") {
                    self.o.shared.borrow_mut().overscroll_ready = true;
                    return;
                }
                if v.get("payload").and_then(|p| p.as_str()).is_some_and(|p| p.starts_with('x')) {
                    self.o.shared.borrow_mut().overscroll_side += 1;
                    crate::browser_runtime::wake();
                    return;
                }
                let dy = v.get("payload").and_then(|p| p.as_str()).and_then(|p| p.parse::<f32>().ok()).filter(|d| d.is_finite()).unwrap_or(0.0);
                if dy != 0.0 {
                    let mut s = self.o.shared.borrow_mut();
                    s.overscroll += dy.clamp(-2000.0, 2000.0);
                    s.paints += 1;
                    crate::browser_runtime::wake();
                }
                return;
            }
            // The page's Notification, badge or permission question
            // (notices.rs): only from the top document's own site.
            if v.get("name").and_then(|n| n.as_str()) == Some("nusNotify") {
                let Some(context) = v.get("executionContextId").and_then(|i| i.as_i64()) else { return };
                let Some(p) = v.get("payload").and_then(|p| p.as_str()).filter(|p| p.len() < 4096).and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok()) else { return };
                let mut s = self.o.shared.borrow_mut();
                let Some(origin) = s.contexts.get(&context).cloned() else { return };
                if origin_of(&s.url).as_deref() != Some(origin.as_str()) { return; }
                let mode = crate::notices::mode_for(&s.url);
                let text = |k: &str| p.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                match text("k").as_str() {
                    "hi" => { if s.notices.tell.len() < 16 { s.notices.tell.push(context); } }
                    "n" if mode == crate::notices::Mode::Show => {
                        let n = crate::notices::Notice::new(&text("title"), &text("body"), &text("tag"));
                        if !n.line().is_empty() { s.notices.receive(n); }
                    }
                    "b" => {
                        let n = p.get("n").and_then(|n| n.as_i64()).unwrap_or(0);
                        s.notices.badge = Some(if n < 0 { crate::notices::Count::Dot } else { crate::notices::Count::N(n.min(99_999) as u32) });
                    }
                    "ask" if mode == crate::notices::Mode::Ask && s.permission.is_none() => {
                        s.permission = Some(PermissionAsk { origin, what: "notifications".into(), kind: AskKind::Notices });
                    }
                    _ => return,
                }
                s.paints += 1;
                crate::browser_runtime::wake();
                return;
            }
            if v.get("name").and_then(|n| n.as_str()) == Some("nusPrint") {
                let mut s = self.o.shared.borrow_mut();
                s.print_asked = true;
                s.paints += 1;
                crate::browser_runtime::wake();
                return;
            }
            if v.get("name").and_then(|n| n.as_str()) != Some("nusVideo") {
                return;
            }
            let payload = v.get("payload").and_then(|p| p.as_str()).unwrap_or("null");
            let Some(context)=v.get("executionContextId").and_then(|id|id.as_i64()) else {return};
            let report = read_report(payload);
            let mut s = self.o.shared.borrow_mut();
            // Ignore messages from a destroyed world instead of reviving its
            // player after navigation. Only tracked default worlds control media.
            if !s.contexts.contains_key(&context) {return;}
            s.record_media(context,report);
        }
    }
}

/// The page's right-click: nus draws the menu itself (page_menu.rs) and
/// CEF runs whatever was picked. The entries are Chromium's, in nus's
/// words: media first, then the link, then the page.
wrap_context_menu_handler! {
    pub struct MenuBuilder {
        display: Display,
    }

    impl ContextMenuHandler {
        fn run_context_menu(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, _model: Option<&mut MenuModel>, callback: Option<&mut RunContextMenuCallback>) -> ::std::os::raw::c_int {
            let (Some(p), Some(cb)) = (params, callback) else { return 0 };
            let s = |c: CefStringUserfree| CefString::from(&c).to_string();
            let media_type = p.media_type();
            let src = s(p.source_url());
            let link = s(p.link_url());
            let editable = p.is_editable() != 0;
            let selected = !s(p.selection_text()).is_empty();
            let mut items: Vec<(i32, String, bool)> = Vec::new();
            let sep = |items: &mut Vec<(i32, String, bool)>| {
                if items.last().is_some_and(|i| !i.1.is_empty()) {
                    items.push((0, String::new(), false));
                }
            };
            let blob = src.starts_with("blob:") || src.starts_with("mediasource:");
            if media_type == ContextMenuMediaType::VIDEO || media_type == ContextMenuMediaType::AUDIO {
                let what = if media_type == ContextMenuMediaType::VIDEO { "VIDEO" } else { "AUDIO" };
                if blob || src.is_empty() {
                    items.push((CMD_NOTHING, "THIS PLAYER STREAMS · NOTHING TO SAVE".into(), false));
                } else {
                    items.push((CMD_SAVE_MEDIA, format!("SAVE {what}"), true));
                    items.push((CMD_COPY_MEDIA, format!("COPY {what} ADDRESS"), true));
                    items.push((CMD_OPEN_MEDIA, format!("OPEN {what} IN A NEW TAB"), true));
                }
                if media_type == ContextMenuMediaType::VIDEO {
                    items.push((CMD_PIP, "PICTURE IN PICTURE".into(), true));
                }
            } else if media_type == ContextMenuMediaType::IMAGE && !src.is_empty() {
                items.push((CMD_SAVE_MEDIA, "SAVE IMAGE".into(), true));
                items.push((CMD_COPY_MEDIA, "COPY IMAGE ADDRESS".into(), true));
                items.push((CMD_OPEN_MEDIA, "OPEN IMAGE IN A NEW TAB".into(), true));
            }
            if !link.is_empty() {
                sep(&mut items);
                items.push((CMD_OPEN_LINK, "OPEN LINK IN A NEW TAB".into(), true));
                items.push((CMD_OPEN_LINK_BESIDE, "OPEN LINK BESIDE".into(), true));
                items.push((CMD_COPY_LINK, "COPY LINK ADDRESS".into(), true));
            }
            if editable {
                sep(&mut items);
                items.push((110, "UNDO".into(), true));
                items.push((112, "CUT".into(), true));
                items.push((113, "COPY".into(), true));
                items.push((114, "PASTE".into(), true));
                items.push((117, "SELECT ALL".into(), true));
            } else if selected {
                sep(&mut items);
                items.push((113, "COPY".into(), true));
            }
            sep(&mut items);
            items.push((100, "BACK".into(), true));
            items.push((101, "FORWARD".into(), true));
            items.push((102, "RELOAD".into(), true));
            sep(&mut items);
            items.push((CMD_COPY_PAGE, "COPY PAGE ADDRESS".into(), true));
            items.push((132, "VIEW SOURCE".into(), true));
            if url::Url::parse(&s(p.page_url())).ok().and_then(|u|u.to_file_path().ok()).is_some_and(|p|crate::file_viewer::Kind::of(&p).is_some()) {
                items.push((29001,"EDIT SOURCE".into(),true));
            }
            if !crate::private::enabled(){items.push((29002,"SAVE TO READING LIST".into(),true));}
            if !crate::private::enabled(){items.push((29003,if selected {"ADD SELECTION TO A NOTE…".into()} else {"ADD THIS PAGE TO A NOTE…".into()},true));}

            let mut sh = self.display.shared.borrow_mut();
            if let Some(old) = sh.menu.take() {
                old.callback.cancel();
            }
            sh.menu = Some(MenuRequest { x: p.xcoord() as f32, y: p.ycoord() as f32, items, callback: cb.clone() });
            sh.paints += 1;
            1
        }

        fn on_context_menu_command(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, params: Option<&mut ContextMenuParams>, command_id: ::std::os::raw::c_int, _event_flags: EventFlags) -> ::std::os::raw::c_int {
            let Some(p) = params else { return 0 };
            let s = |c: CefStringUserfree| CefString::from(&c).to_string();
            let src = s(p.source_url());
            let link = s(p.link_url());
            let page = s(p.page_url());
            let copy = |text: &str| {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(text.to_string());
                }
            };
            let mut sh = self.display.shared.borrow_mut();
            match command_id {
                CMD_SAVE_MEDIA => {
                    sh.nus_download_at = Some(crate::clock::now());
                    if let Some(h) = browser.and_then(|b| b.host()) {
                        h.start_download(Some(&src.as_str().into()));
                    }
                }
                CMD_COPY_MEDIA => { copy(&src); sh.said = Some(("Copied".into(), src.to_string())); }
                CMD_OPEN_MEDIA => sh.opens.push((src, false)),
                CMD_OPEN_LINK => sh.opens.push((link, false)),
                CMD_OPEN_LINK_BESIDE => sh.opens.push((link, true)),
                CMD_COPY_LINK => { copy(&link); sh.said = Some(("Copied".into(), link.to_string())); }
                CMD_COPY_PAGE => { copy(&page); sh.said = Some(("Copied".into(), page.to_string())); }
                CMD_PIP => sh.said = Some(("PIP".into(), String::new())),
                29001 => sh.edit_source=url::Url::parse(&page).ok().and_then(|u|u.to_file_path().ok()).filter(|p|crate::file_viewer::Kind::of(p).is_some()),
                29002 => sh.save_reading=true,
                29003 => sh.note_capture = Some((page.clone(), s(p.selection_text()))),
                CMD_NOTHING => {}
                _ => return 0,
            }
            sh.paints += 1;
            1
        }
    }
}

wrap_life_span_handler! {
    pub struct LifeBuilder {
        d: Display,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                LIVE_BROWSERS.with(|v| { v.borrow_mut().insert(b.identifier()); });
                // A popup Chromium made: the app adopts it into a tab.
                if let Ok(mut s) = self.d.shared.try_borrow_mut() {
                    if s.adopted.is_none() && s.created_by_chromium { s.adopted = Some(b.clone()); s.paints += 1; }
                }
            }
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                LIVE_BROWSERS.with(|v| { v.borrow_mut().remove(&b.identifier()); });
                if let Some(counts) = BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { counts.remove(&b.identifier()); }
            }
            if let Ok(mut s) = self.d.shared.try_borrow_mut() {
                if !s.letting_go && !s.suspended { s.gone = true; s.paints += 1; }
            }
        }

        // Popups would be separate native windows; hand the URL to the app instead.
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let _ = browser;
            // A link opened the browser's usual ways: ⌘/Ctrl or middle click
            // for a tab behind this one, Shift for a new window. The app opens
            // it; the page isn't joined to this one, as in Chrome.
            {
                use cef::sys::cef_window_open_disposition_t as Wod;
                let how = Wod::from(_target_disposition);
                if matches!(how, Wod::CEF_WOD_NEW_BACKGROUND_TAB | Wod::CEF_WOD_NEW_WINDOW) {
                    if let Some(url) = target_url {
                        self.d.shared.borrow_mut().link_open.push((url.to_string(), how == Wod::CEF_WOD_NEW_WINDOW));
                    }
                    return 1;
                }
            }
            let factory = self.d.shared.borrow().popup_factory.clone();
            // A real window, joined to its opener: sign-in and payment popups
            // talk back through `window.opener` and close themselves.
            if let (Some(factory), Some(client_out), Some(info)) = (factory, _client, _window_info) {
                let (client, child) = factory();
                {
                    let mut c = child.borrow_mut();
                    c.created_by_chromium = true;
                    if let Some(url) = target_url { c.url = url.to_string(); c.requested_url = url.to_string(); c.loading = true; }
                }
                *client_out = Some(client);
                info.windowless_rendering_enabled = 1;
                info.shared_texture_enabled = 1;
                info.external_begin_frame_enabled = 1;
                if let Some(settings) = _settings {
                    settings.windowless_frame_rate = 60;
                    settings.background_color = PAGE_CANVAS;
                }
                self.d.shared.borrow_mut().opened.push(child);
                return 0;
            }
            if let Some(url) = target_url {
                self.d.shared.borrow_mut().popup = Some(url.to_string());
            }
            1
        }
    }
}

/// `nus://crash` and friends, done to the page in this frame for real.
fn run_debug(frame: &Frame, what: &crate::interstitial::Internal) {
    use crate::interstitial::Internal;
    let js = match what {
        // A renderer crash the ordinary way: a bad pointer in the page's own
        // process is not something script can do, so CDP does it.
        Internal::Crash => "",
        // V8 aborts the renderer once the heap limit is hit.
        Internal::Oom => "setTimeout(()=>{const a=[];for(;;)a.push(new Array(1e7).fill(1))},0)",
        Internal::Hang => "setTimeout(()=>{for(;;){}},0)",
        Internal::BlockDownload => "(()=>{const a=document.createElement('a');a.href=URL.createObjectURL(new Blob(['MZ'],{type:'application/octet-stream'}));a.download='invoice.pdf.exe';document.documentElement.appendChild(a);a.click();a.remove()})()",
        Internal::Show(_) => return,
    };
    if js.is_empty() {
        if let Some(host) = frame.browser().and_then(|b| b.host()) {
            let msg = serde_json::json!({ "id": 1_900_000_001, "method": "Page.crash", "params": {} }).to_string();
            host.send_dev_tools_message(Some(msg.as_bytes()));
        }
        return;
    }
    frame.execute_java_script(Some(&js.into()), Some(&CefString::from(&frame.url())), 0);
}

/// The certificate this window is serving to the phone right now, matched
/// by its exact bytes at the phone's own address.
fn phone_certificate(url: &str, ssl_info: Option<&mut Sslinfo>) -> bool {
    let Some(phone) = crate::phone::current() else { return false };
    let Ok(url) = url::Url::parse(url) else { return false };
    let host = url.host_str().unwrap_or_default();
    let ours = url.port() == Some(phone.port)
        && (host == phone.host || host == "127.0.0.1" || host == "localhost" || host == "[::1]");
    if !ours {
        return false;
    }
    let Some(der) = ssl_info.and_then(|i| i.x509_certificate()).and_then(|c| c.derencoded()) else { return false };
    let mut bytes = vec![0u8; der.size()];
    if der.data(Some(&mut bytes), 0) != bytes.len() {
        return false;
    }
    crate::phone::is_session_certificate(&phone, &bytes)
}

pub type BrowserSlot = StdRc<RefCell<Option<Browser>>>;

#[derive(Clone)]
pub struct Capture {
    pub slot: BrowserSlot,
}

wrap_life_span_handler! {
    pub struct CaptureBuilder {
        c: Capture,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                *self.c.slot.borrow_mut() = Some(b.clone());
            }
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            *self.c.slot.borrow_mut() = None;
        }
    }
}

/// The DevTools frontend for a page, in a windowless browser of our own.
pub type DevToolsView = BrowserTab;

wrap_find_handler! {
    pub struct FindBuilder {
        display: Display,
    }

    impl FindHandler {
        fn on_find_result(&self, _browser: Option<&mut Browser>, identifier: ::std::os::raw::c_int, count: ::std::os::raw::c_int, selection_rect: Option<&Rect>, active_match_ordinal: ::std::os::raw::c_int, final_update: ::std::os::raw::c_int) {
            tracing::debug!(identifier, count, active_match_ordinal, final_update, "find result");
            let mut s = self.display.shared.borrow_mut();
            let f = &mut s.find;
            // An answer for a search the query has moved past.
            if identifier <= f.floor || identifier < f.newest {
                return;
            }
            f.newest = identifier;
            f.count = count.max(0);
            if active_match_ordinal > 0 {
                f.active = active_match_ordinal;
            }
            f.last = final_update != 0;
            if let Some(r) = selection_rect.filter(|r| r.width > 0 && r.height > 0) {
                f.rect = Some((r.x, r.y, r.width, r.height));
            }
            f.answered = true;
            s.paints += 1;
        }
    }
}

/// How the user started a download, if they did: nus asked for it, or the
/// user's own click or key reached this page (or a navigation Chromium
/// marked as their gesture) just before it began. Anything else (a timer,
/// a service worker, a background fetch) gets None and can never keep the
/// machine awake. Pages have no say in this.
fn download_origin(s: &Shared) -> Option<crate::finish_work::Origin> {
    let recent = |t: Option<std::time::Instant>, secs: u64| t.is_some_and(|t| crate::clock::since(t) < std::time::Duration::from_secs(secs));
    if recent(s.nus_download_at, 10) {
        Some(crate::finish_work::Origin::NusAction)
    } else if recent(s.gesture_at, 5) || recent(s.nav_gesture_at, 5) {
        Some(crate::finish_work::Origin::BrowserGesture)
    } else {
        None
    }
}

wrap_download_handler! {
    pub struct DownloadBuilder {
        display: Display,
        container: String,
    }

    impl DownloadHandler {
        // The wrapper's default is 0: every download refused. Allow them all;
        // on_before_download picks the path.
        fn can_download(&self, _browser: Option<&mut Browser>, _url: Option<&CefString>, _request_method: Option<&CefString>) -> ::std::os::raw::c_int {
            1
        }

        fn on_before_download(&self, _browser: Option<&mut Browser>, download_item: Option<&mut DownloadItem>, suggested_name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> ::std::os::raw::c_int {
            let Some(item) = download_item else { return 0 };
            let Some(cb)=callback else {return 0;};
            let original=suggested_name.map(|s|s.to_string()).filter(|s|!s.is_empty()).unwrap_or_else(||"download".into());
            let from=CefString::from(&item.url()).to_string();
            if let Some(why)=crate::interstitial::dangerous_file(&original).filter(|_|!crate::interstitial::allowed(&format!("file:{from}"))) {
                // Not continuing the callback cancels it: nothing is written.
                let mut s=self.display.shared.borrow_mut();
                s.overlay=Some(crate::interstitial::Page::file(&from,&original,why));
                s.paints+=1;
                return 1;
            }
            // A tab that never showed a page of its own (a link opened in a
            // new tab that turned out to be a file): nothing to keep it for.
            // It stays until the file is done: closing the page now would
            // cancel the download it started.
            {let mut s=self.display.shared.borrow_mut();if !s.committed && s.url.starts_with("http") {s.download_waiting=true;}}
            let title=self.display.shared.borrow().title.clone();
            let origin=download_origin(&self.display.shared.borrow());
            let name=crate::downloads::filename(&original,&title,crate::downloads::rename_mode());
            let dir=downloads_dir();if std::fs::create_dir_all(&dir).is_err(){return 0;}
            let path={
                let mut rows=DOWNLOADS.lock().unwrap();
                let path=crate::downloads::available_path(&dir,&name,&rows);
                let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                let key=(now.as_micros() as u64).max(rows.iter().map(|d|d.key).max().unwrap_or(0)+1);
                rows.push(Download{key,id:item.id(),name:path.file_name().unwrap().to_string_lossy().into(),original:crate::downloads::safe_name(&original),path:path.to_string_lossy().into(),url:CefString::from(&item.url()).to_string(),container:self.container.clone(),source_url:_browser.and_then(|b|b.main_frame()).map(|f|CefString::from(&f.url()).to_string()).unwrap_or_default(),title,total:item.total_bytes(),started:now.as_secs(),live:true,origin,..Default::default()});
                crate::downloads::save(&rows);path
            };
            crate::downloads::changed();
            // ASK WHERE TO SAVE: the download waits for the dialog (the
            // app's tick opens it and continues the callback); the row is
            // there already, so the list shows it waiting.
            if DOWNLOAD_ASK.load(std::sync::atomic::Ordering::Relaxed) && std::env::var_os("NUS_SHOT").is_none() {
                let key = DOWNLOADS.lock().unwrap().iter().find(|d| d.live && d.id == item.id()).map(|d| d.key).unwrap_or(0);
                SAVE_ASKS.with(|q| q.borrow_mut().push(SaveAsk { key, suggested: path, callback: cb.clone() }));
                self.display.shared.borrow_mut().paints += 1;
                return 1;
            }
            cb.cont(Some(&path.to_string_lossy().as_ref().into()),0);
            self.display.shared.borrow_mut().paints += 1;
            1
        }

        fn on_download_updated(&self, _browser: Option<&mut Browser>, download_item: Option<&mut DownloadItem>, callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = download_item else { return };
            let id = item.id();
            let mut list = DOWNLOADS.lock().unwrap();
            if let Some(d) = list.iter_mut().find(|d| d.live && d.id == id) {
                let before=(d.done,d.cancelled,d.interrupted,d.paused);
                d.received = item.received_bytes();
                d.total = item.total_bytes();
                d.done = item.is_complete() != 0;
                d.cancelled = item.is_canceled() != 0;
                d.interrupted = item.is_interrupted() != 0;
                d.paused = item.is_paused() != 0;
                d.speed = item.current_speed();
                crate::downloads::track(d.key,callback,d.active());
                let p = CefString::from(&item.full_path()).to_string();
                if !p.is_empty() {
                    d.name = std::path::Path::new(&p).file_name().unwrap_or_default().to_string_lossy().into();
                    d.path = p;
                }
                let finished = d.done || d.cancelled || d.interrupted;
                if before!=(d.done,d.cancelled,d.interrupted,d.paused){crate::downloads::save(&list);}
                crate::downloads::changed();
                if finished {
                    let mut s=self.display.shared.borrow_mut();
                    if s.download_waiting && !s.committed {s.download_waiting=false;s.download_only=true;}
                }
            }
            self.display.shared.borrow_mut().paints += 1;
        }
    }
}

/// The permission types, in words for the band.
fn permission_words(mask: u32) -> String {
    let names: &[(u32, &str)] = &[
        (PermissionRequestTypes::CAMERA_STREAM.get_raw() as u32, "camera"),
        (PermissionRequestTypes::MIC_STREAM.get_raw() as u32, "microphone"),
        (PermissionRequestTypes::GEOLOCATION.get_raw() as u32, "location"),
        (PermissionRequestTypes::NOTIFICATIONS.get_raw() as u32, "notifications"),
        (PermissionRequestTypes::CLIPBOARD.get_raw() as u32, "the clipboard"),
        (PermissionRequestTypes::MIDI_SYSEX.get_raw() as u32, "midi"),
        (PermissionRequestTypes::MULTIPLE_DOWNLOADS.get_raw() as u32, "multiple downloads"),
        (PermissionRequestTypes::POINTER_LOCK.get_raw() as u32, "pointer lock"),
        (PermissionRequestTypes::KEYBOARD_LOCK.get_raw() as u32, "keyboard lock"),
        (PermissionRequestTypes::IDLE_DETECTION.get_raw() as u32, "idle detection"),
        (PermissionRequestTypes::LOCAL_FONTS.get_raw() as u32, "your fonts"),
        (PermissionRequestTypes::DISK_QUOTA.get_raw() as u32, "more storage"),
    ];
    let mut out: Vec<&str> = names.iter().filter(|(bit, _)| mask & *bit != 0).map(|(_, n)| *n).collect();
    if out.is_empty() {
        out.push("a permission");
    }
    out.join(" and ")
}

wrap_permission_handler! {
    pub struct PermissionBuilder {
        display: Display,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, requesting_origin: Option<&CefString>, requested_permissions: u32, callback: Option<&mut MediaAccessCallback>) -> ::std::os::raw::c_int {
            self.display.shared.borrow_mut().capture_guard=true;
            let Some(cb) = callback else { return 0 };
            let origin = requesting_origin.map(|s| s.to_string()).unwrap_or_default();
            let video = requested_permissions & MediaAccessPermissionTypes::DEVICE_VIDEO_CAPTURE.get_raw() as u32 != 0;
            let audio = requested_permissions & MediaAccessPermissionTypes::DEVICE_AUDIO_CAPTURE.get_raw() as u32 != 0;
            let what = match (video, audio) { (true, true) => "camera and microphone", (true, false) => "camera", (false, true) => "microphone", _ => "screen capture" }.to_string();
            // Asking you is pointless when macOS will refuse nus anyway.
            if let Some(denied) = crate::interstitial::os_denied(audio, video) {
                cb.cont(0);
                let mut s = self.display.shared.borrow_mut();
                let url = s.url.clone();
                s.overlay = Some(crate::interstitial::Page::permission(&url, denied));
                s.paints += 1;
                return 1;
            }
            if let Some(allow) = crate::sites::remembered(&origin, &what) {
                cb.cont(if allow { requested_permissions } else { 0 });
                return 1;
            }
            let mut s = self.display.shared.borrow_mut();
            s.permission = Some(PermissionAsk { origin, what, kind: AskKind::Media(cb.clone(), requested_permissions) });
            s.paints += 1;
            1
        }

        fn on_show_permission_prompt(&self, _browser: Option<&mut Browser>, _prompt_id: u64, requesting_origin: Option<&CefString>, requested_permissions: u32, callback: Option<&mut PermissionPromptCallback>) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            let origin = requesting_origin.map(|s| s.to_string()).unwrap_or_default();
            let what = permission_words(requested_permissions);
            if let Some(allow) = crate::sites::remembered(&origin, &what) {
                cb.cont(if allow { PermissionRequestResult::ACCEPT } else { PermissionRequestResult::DENY });
                return 1;
            }
            let mut s = self.display.shared.borrow_mut();
            s.permission = Some(PermissionAsk { origin, what, kind: AskKind::Prompt(cb.clone()) });
            s.paints += 1;
            1
        }

        fn on_dismiss_permission_prompt(&self, _browser: Option<&mut Browser>, _prompt_id: u64, _result: PermissionRequestResult) {
            let mut s = self.display.shared.borrow_mut();
            s.permission = None;
            s.paints += 1;
        }
    }
}

wrap_resource_request_handler! {
    pub struct BlockBuilder {
        navigation: bool,
        viewer: crate::file_viewer::Shared,
    }

    impl ResourceRequestHandler {
        fn on_resource_redirect(&self,browser:Option<&mut Browser>,frame:Option<&mut Frame>,request:Option<&mut Request>,_response:Option<&mut Response>,new_url:Option<&mut CefString>) {
            if !self.navigation || !frame.is_some_and(|f|f.is_main()!=0){return;}
            if let (Some(browser),Some(request),Some(url))=(browser,request,new_url) {
                // Resource callbacks run on CEF's IO thread. Deliver through the UI loop.
                crate::browser_runtime::redirect(browser.identifier(),CefString::from(&request.url()).to_string(),url.to_string());
            }
        }
        fn resource_handler(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, request: Option<&mut Request>) -> Option<ResourceHandler> {
            if !self.navigation || !frame.is_some_and(|f|f.is_main()!=0) {return None;}
            let url=CefString::from(&request?.url()).to_string();
            let config=self.viewer.read().ok()?.clone();
            let bytes=crate::file_viewer::load(&url,&config)?;
            Some(DocumentResource::new(Arc::new(bytes),Arc::new(std::sync::Mutex::new(0))))
        }
        fn on_before_resource_load(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, request: Option<&mut Request>, _callback: Option<&mut Callback>) -> ReturnValue {
            let Some(req) = request else { return ReturnValue::CONTINUE };
            // BROWSER · PRIVACY SIGNAL: Global Privacy Control and Do Not
            // Track on every request, navigations included.
            if PRIVACY_SIGNAL.load(std::sync::atomic::Ordering::Relaxed) {
                req.set_header_by_name(Some(&"Sec-GPC".into()), Some(&"1".into()), 1);
                req.set_header_by_name(Some(&"DNT".into()), Some(&"1".into()), 1);
            }
            // A sign-in you gave this origin goes with each of its requests.
            if let Some(h) = signin_for(&CefString::from(&req.url()).to_string()) {
                req.set_header_by_name(Some(&"Authorization".into()), Some(&h.as_str().into()), 1);
            }
            // Never block the navigation itself, only what the page pulls in.
            if self.navigation {
                return ReturnValue::CONTINUE;
            }
            let Some(browser) = browser else { return ReturnValue::CONTINUE };
            let page = browser.main_frame().map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
            if !crate::sites::prefs(&crate::sites::host_of(&page)).blocking {
                return ReturnValue::CONTINUE;
            }
            let url = CefString::from(&req.url()).to_string();
            if blocked(&url, &page) {
                let mut counts = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
                *counts.get_or_insert_with(Default::default).entry(browser.identifier()).or_default() += 1;
                return ReturnValue::CANCEL;
            }
            ReturnValue::CONTINUE
        }

        fn cookie_access_filter(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>) -> Option<CookieAccessFilter> {
            let page = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
            if crate::sites::prefs(&crate::sites::host_of(&page)).cookies {
                return None;
            }
            Some(NoCookies::new())
        }
    }
}

// The site's cookies are off: none sent, none kept.
wrap_cookie_access_filter! {
    pub struct NoCookies;

    impl CookieAccessFilter {
        fn can_send_cookie(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>, _cookie: Option<&Cookie>) -> ::std::os::raw::c_int {
            0
        }
        fn can_save_cookie(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>, _response: Option<&mut Response>, _cookie: Option<&Cookie>) -> ::std::os::raw::c_int {
            0
        }
    }
}

wrap_request_handler! {
    pub struct RequestBuilder {
        display: Display,
        viewer: crate::file_viewer::Shared,
    }

    impl RequestHandler {
        fn on_before_browse(&self,_browser:Option<&mut Browser>,frame:Option<&mut Frame>,request:Option<&mut Request>,_gesture: ::std::os::raw::c_int,_redirect: ::std::os::raw::c_int)->::std::os::raw::c_int {
            if _gesture != 0 { self.display.shared.borrow_mut().nav_gesture_at = Some(crate::clock::now()); }
            // An address for another app: the page stays; the app asks first.
            if let Some(url)=request.as_ref().map(|r|CefString::from(&r.url()).to_string()) {
                if !web_scheme(&url) {
                    if _gesture != 0 || frame.as_ref().is_some_and(|f|f.is_main()!=0) {
                        let mut s=self.display.shared.borrow_mut();
                        s.external=Some(url);s.paints+=1;
                    }
                    return 1;
                }
            }
            if frame.is_some_and(|f|f.is_main()!=0) {if let Some(request)=request {let url=CefString::from(&request.url()).to_string();if !url.starts_with("chrome-error:"){
                if crate::interstitial::dangerous(&url) {
                    let can_back=_browser.is_some_and(|b|b.can_go_back()!=0);
                    let mut s=self.display.shared.borrow_mut();
                    s.interstitial=Some(crate::interstitial::Page::malware(&url,"profile/dangerous.txt",can_back));
                    s.inject=true;s.blank=true;s.url=url;s.loading=false;s.paints+=1;
                    return 1;
                }
                // A new page starts over: its questions are counted afresh.
                if let Some(b)=_browser.as_ref() {crate::page_dialog::reset(b.identifier());}
                self.display.shared.borrow_mut().browse(&url,_gesture!=0);
            }}}
            0
        }
        fn resource_request_handler(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>, _request: Option<&mut Request>, is_navigation: ::std::os::raw::c_int, _is_download: ::std::os::raw::c_int, _request_initiator: Option<&CefString>, _disable_default_handling: Option<&mut ::std::os::raw::c_int>) -> Option<ResourceRequestHandler> {
            // Chromium's IO thread: nothing here may touch `Display`, whose
            // `Rc<RefCell>` belongs to the UI thread.
            Some(BlockBuilder::new(is_navigation != 0,self.viewer.clone()))
        }

        fn on_render_process_terminated(&self,_browser:Option<&mut Browser>,status:TerminationStatus,error_code: ::std::os::raw::c_int,error_string:Option<&CefString>) {
            let status=cef::sys::cef_termination_status_t::from(status);
            if let Some(at)=self.display.shared.borrow().stopping {tracing::info!("stop: renderer ended ({status:?}) {}ms after stop",crate::clock::since(at).as_millis());}
            let me=_browser.as_ref().map(|b|b.identifier()).unwrap_or(0);
            let mut s=self.display.shared.borrow_mut();
            s.hung=None;
            if s.overlay.as_ref().is_some_and(|o|matches!(o.kind,crate::interstitial::Kind::Hung|crate::interstitial::Kind::Slow)) {s.overlay=None;}
            let url=s.url.clone();
            let oom=status==cef::sys::cef_termination_status_t::TS_PROCESS_OOM;
            let yours=s.stopping.take().is_some();
            let name=error_string.map(|e|e.to_string()).unwrap_or_default();
            let base=crate::interstitial::Ended {
                oom, yours,
                killed: status==cef::sys::cef_termination_status_t::TS_PROCESS_WAS_KILLED && !yours,
                code: (!oom && !yours).then(||crate::interstitial::exit_words(&name,error_code)).flatten(),
                open: s.opened_at.map(crate::clock::since),
                ..Default::default()
            };
            let at=crate::clock::now();
            record_ending(at,me,&url);
            s.interstitial=Some(crate::interstitial::Page::crashed(&url,&with_neighbors(&base,at,me,&url)));
            s.ended=Some(EndedAt{base,at,browser:me,url,gen:ENDINGS_SEEN.load(std::sync::atomic::Ordering::Relaxed)});
            s.ping=None;
            s.inject=false;s.blank=false;s.loading=false;s.navigation_at=None;s.paints+=1;
            crate::browser_runtime::wake();
        }
        fn on_render_process_unresponsive(&self,_browser:Option<&mut Browser>,callback:Option<&mut UnresponsiveProcessCallback>)->::std::os::raw::c_int {
            let Some(cb)=callback else {return 0};
            let mut s=self.display.shared.borrow_mut();
            s.hung=Some(cb.clone());
            s.raise_hung(15);
            crate::browser_runtime::wake();
            1
        }
        fn on_render_process_responsive(&self,_browser:Option<&mut Browser>) {
            let mut s=self.display.shared.borrow_mut();
            s.hung=None;
            if s.overlay.as_ref().is_some_and(|o|o.kind==crate::interstitial::Kind::Hung) {s.overlay=None;}
            s.paints+=1;
        }

        /// One certificate is trusted without asking: the one this window is
        /// serving to the phone right now, matched by its exact bytes. The
        /// phone has to decide for itself, but nus knows its own key, so
        /// opening the phone's page in a tab here is not a lesson in clicking
        /// through warnings. Every other certificate error is Chromium's to
        /// show, including anything at the same address after the phone stops.
        fn on_certificate_error(&self, _browser: Option<&mut Browser>, _cert_error: Errorcode, request_url: Option<&CefString>, ssl_info: Option<&mut Sslinfo>, callback: Option<&mut Callback>) -> ::std::os::raw::c_int {
            let Some(c) = callback else { return 0 };
            let url = request_url.map(CefString::to_string).unwrap_or_default();
            // The phone's own certificate, or a host you went ahead to from
            // the transcript this session: through. Everything else fails as
            // a load error, so nus's page shows rather than Chrome's.
            if phone_certificate(&url, ssl_info) || crate::interstitial::allowed(&format!("cert:{}", crate::interstitial::host(&url))) {
                c.cont();
            } else {
                c.cancel();
            }
            1
        }
    }
}

wrap_client! {
    pub struct ClientBuilder {
        render: RenderHandler,
        display: DisplayHandler,
        load: LoadHandler,
        life: LifeSpanHandler,
        find: FindHandler,
        download: DownloadHandler,
        permission: PermissionHandler,
        request: RequestHandler,
        menu: ContextMenuHandler,
        dialog: JsdialogHandler,
    }

    impl Client {
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.dialog.clone())
        }
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }
        fn load_handler(&self) -> Option<LoadHandler> {Some(self.load.clone())}
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life.clone())
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(self.find.clone())
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(self.download.clone())
        }
        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(self.permission.clone())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.request.clone())
        }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(self.menu.clone())
        }
    }
}

wrap_jsdialog_handler! {
    pub struct DialogBuilder {
        d: Display,
    }

    impl JsdialogHandler {
        fn on_jsdialog(&self, browser: Option<&mut Browser>, origin_url: Option<&CefString>, dialog_type: JsdialogType, message_text: Option<&CefString>, default_prompt_text: Option<&CefString>, callback: Option<&mut JsdialogCallback>, suppress_message: Option<&mut ::std::os::raw::c_int>) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            // A page told to stop asking: Chromium drops the question (and
            // counts it against the page), the way its own dialogs do.
            if let Some(b) = browser.as_ref() {
                if !crate::page_dialog::may_ask(b.identifier()) {
                    if let Some(s) = suppress_message { *s = 1; }
                    return 0;
                }
            }
            // Who asks is the asking frame's own origin, from Chromium; never
            // the top page's, so an iframe can't borrow its name.
            let url = origin_url.map(|u| u.to_string()).filter(|u| !u.is_empty()).unwrap_or_else(|| "this page".into());
            let message = message_text.map(|m| m.to_string()).unwrap_or_default();
            let message = if message.chars().count() > 300 { format!("{}…", message.chars().take(300).collect::<String>()) } else { message };
            let page = match cef::sys::cef_jsdialog_type_t::from(dialog_type) {
                cef::sys::cef_jsdialog_type_t::JSDIALOGTYPE_CONFIRM => crate::interstitial::Page::confirm(&url, &message),
                cef::sys::cef_jsdialog_type_t::JSDIALOGTYPE_PROMPT => crate::interstitial::Page::prompt(&url, &message, &default_prompt_text.map(|d| d.to_string()).unwrap_or_default()),
                _ => crate::interstitial::Page::alert(&url, &message),
            };
            let mut s = self.d.shared.borrow_mut();
            // One question at a time; a second while one is up is refused.
            if s.dialog.is_some() { return 0; }
            s.dialog = Some(Dialog::Js(cb.clone()));
            s.overlay = Some(page);
            s.paints += 1;
            1
        }
        fn on_before_unload_dialog(&self, browser: Option<&mut Browser>, _message_text: Option<&CefString>, is_reload: ::std::os::raw::c_int, callback: Option<&mut JsdialogCallback>) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            // Told to stop asking: leaving goes ahead without the question.
            if browser.as_ref().is_some_and(|b| !crate::page_dialog::may_ask(b.identifier())) {
                cb.cont(1, None);
                return 1;
            }
            let mut s = self.d.shared.borrow_mut();
            if s.dialog.is_some() { return 0; }
            let url = s.url.clone();
            s.dialog = Some(Dialog::Js(cb.clone()));
            s.overlay = Some(crate::interstitial::Page::leave(&url, is_reload != 0));
            s.paints += 1;
            1
        }
        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            let mut s = self.d.shared.borrow_mut();
            s.dialog = None;
            if s.overlay.as_ref().is_some_and(|o| o.kind == crate::interstitial::Kind::Dialog) { s.overlay = None; s.paints += 1; }
        }
    }
}

/// The handlers a page's browser answers to, all bound to its `Shared`.
fn make_client(shared: &SharedRef, device: wgpu::Device, queue: wgpu::Queue, bind_texture: StdRc<dyn Fn(&wgpu::Texture) -> Arc<wgpu::BindGroup>>, container: &str) -> Client {
    shared.borrow_mut().allow_form_helpers = !crate::private::enabled() && container != crate::containers::ASSISTANT;
    let osr = Osr { shared: shared.clone(), device, queue, software: Default::default(), bind_texture };
    ClientBuilder::new(
        RenderBuilder::new(osr),
        DisplayBuilder::new(Display { shared: shared.clone() }),
        LoadBuilder::new(shared.clone()),
        LifeBuilder::new(Display { shared: shared.clone() }),
        FindBuilder::new(Display { shared: shared.clone() }),
        DownloadBuilder::new(Display { shared: shared.clone() }, container.to_string()),
        PermissionBuilder::new(Display { shared: shared.clone() }),
        RequestBuilder::new(Display { shared: shared.clone() }, shared.borrow().viewer.clone()),
        MenuBuilder::new(Display { shared: shared.clone() }),
        DialogBuilder::new(Display { shared: shared.clone() }),
    )
}

/// Makes the page (and its client) for a window a page opens. The new
/// page can open windows of its own the same way.
fn popup_factory(device: wgpu::Device, queue: wgpu::Queue, bind_texture: StdRc<dyn Fn(&wgpu::Texture) -> Arc<wgpu::BindGroup>>, container: String) -> StdRc<dyn Fn() -> (Client, SharedRef)> {
    StdRc::new(move || {
        let shared: SharedRef = StdRc::new(RefCell::new(Shared { size: (100.0, 100.0), scale: 1.0, ..Default::default() }));
        let client = make_client(&shared, device.clone(), queue.clone(), bind_texture.clone(), &container);
        shared.borrow_mut().popup_factory = Some(popup_factory(device.clone(), queue.clone(), bind_texture.clone(), container.clone()));
        (client, shared)
    })
}

thread_local! { static LIVE_BROWSERS: RefCell<std::collections::HashSet<i32>> = RefCell::new(Default::default()); }
pub fn live_count() -> usize { LIVE_BROWSERS.with(|b| b.borrow().len()) }

pub struct BrowserTab {
    pub browser: Option<Browser>,
    pub shared: SharedRef,
    _observer: Option<Registration>,
}

impl Drop for BrowserTab {
    fn drop(&mut self) {
        self._observer.take();
        let menu = self.shared.borrow_mut().menu.take();
        if let Some(menu) = menu { menu.callback.cancel(); }
        // Releasing the Rust wrapper does not close a CEF browser. Without
        // this, closed/sleeping tabs keep renderers, timers and GPU surfaces.
        if let Ok(mut s) = self.shared.try_borrow_mut() { s.letting_go = true; s.native = None; }
        if let Some(host) = self.browser.as_ref().and_then(|b|b.host()) { host.close_dev_tools(); host.close_browser(1); }
    }
}

impl BrowserTab {
    /// Single-entry pages can be recreated without losing navigation history.
    /// Complex/dirty/media pages and DevTools keep their live browser.
    /// Requests content blocking refused on this page so far.
    pub fn blocked(&self) -> u32 {
        let Some(id) = self.browser.as_ref().map(|b| b.identifier()) else { return 0 };
        BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|c| c.get(&id).copied()).unwrap_or(0)
    }
    pub fn can_suspend(&self) -> bool {
        let s=self.shared.borrow();
        // WebKit's page says for itself: the Chromium page under it is blank.
        let safe = if s.native.is_some() { s.native_sleep_safe } else { s.sleep_safe };
        self.browser.is_some() && safe && !s.capture_guard && !s.loading && s.permission.is_none()
            && s.dialog.is_none() && !s.closing && !s.gone
            && !self.can_go_back() && !self.can_go_forward() && !self.has_devtools()
    }
    pub fn suspend(&mut self) {
        // WebKit's page goes too; waking loads the address in Chromium, which hands it back.
        self.shared.borrow_mut().native = None;
        self._observer.take();
        self.shared.borrow_mut().letting_go=true;
        if let Some(browser)=self.browser.take() {if let Some(host)=browser.host(){host.close_browser(1);}}
        let mut s=self.shared.borrow_mut();
        if let Some(menu)=s.menu.take(){menu.callback.cancel();}
        s.suspended=true;s.bind=None;s.select.bind=None;s.log=Vec::new();s.replies=Vec::new();
    }

    pub fn create(
        url: &str,
        shared: SharedRef,
        device: wgpu::Device,
        queue: wgpu::Queue,
        bind_texture: StdRc<dyn Fn(&wgpu::Texture) -> Arc<wgpu::BindGroup>>,
    ) -> Option<BrowserTab> {
        Self::create_in(url, shared, device, queue, bind_texture, crate::containers::PERSONAL)
    }

    fn unavailable(url: &str, shared: SharedRef, message: &str) -> BrowserTab {
        {
            let mut s = shared.borrow_mut();
            s.url = url.into(); s.requested_url = url.into(); s.loading = false;
            s.navigation_at = None;
            s.interstitial = Some(crate::interstitial::Page::browser_failed(url, message));
            s.paints += 1;
        }
        BrowserTab { browser: None, shared, _observer: None }
    }

    /// `create`, in a container's request context (its own cookie jar).
    pub fn create_in(
        url: &str,
        shared: SharedRef,
        device: wgpu::Device,
        queue: wgpu::Queue,
        bind_texture: StdRc<dyn Fn(&wgpu::Texture) -> Arc<wgpu::BindGroup>>,
        container: &str,
    ) -> Option<BrowserTab> {
        shared.borrow_mut().navigation(url);
        if !crate::browser_runtime::ensure() {
            return Some(Self::unavailable(url, shared, &crate::browser_runtime::failure()));
        }
        // A `nus://` address: a blank document, and the page (or command) on it.
        let internal = crate::interstitial::internal(url);
        let original_url = internal.as_ref().map(|_| url.to_string());
        let native_url = crate::webkit::protected(url).then(|| url.to_string());
        let url = if internal.is_some() || native_url.is_some() { "about:blank" } else { url };
        if let Some(i) = internal.clone() {
            let mut s = shared.borrow_mut();
            match i {
                crate::interstitial::Internal::Show(page) if page.kind.native() => s.overlay = Some(page),
                crate::interstitial::Internal::Show(page) => { s.interstitial = Some(page); s.inject = true; }
                other => s.debug = Some(other),
            }
        }
        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            // The Windows/Linux importer can return an empty texture when
            // sharing fails. Use Chromium's BGRA frames until that interop has
            // a validated recovery path; GPU page compositing remains enabled.
            shared_texture_enabled: i32::from(cfg!(target_os = "macos") && std::env::var_os("NUS_SOFTWARE_PAINT").is_none()),
            external_begin_frame_enabled: 1,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: 60,
            background_color: PAGE_CANVAS,
            ..Default::default()
        };
        let mut client = make_client(&shared, device.clone(), queue.clone(), bind_texture.clone(), container);
        let factory = popup_factory(device, queue, bind_texture, container.to_string());
        shared.borrow_mut().popup_factory = Some(factory);
        // The container's context: the global one for PERSONAL, else its own
        // cookie jar and cache under profile/containers.
        let Some(mut context) = crate::containers::context(container) else {
            return Some(Self::unavailable(url, shared, "The browser could not open this container's storage. Restart nus and try again."));
        };
        if crate::private::enabled() && !CefString::from(&context.cache_path()).to_string().is_empty() {
            tracing::error!("Refusing a persistent browser context in incognito");
            return Some(Self::unavailable(url, shared, "The browser refused storage that was not private. Close this window and try a new private window."));
        }
        let t0 = crate::clock::now();
        let browser = browser_host_create_browser_sync(
            Some(&window_info),
            Some(&mut client),
            Some(&url.into()),
            Some(&settings),
            None,
            Some(&mut context),
        );
        let Some(browser) = browser else {
            return Some(Self::unavailable(url, shared, "The browser could not create a page process. Restart nus; if this continues, reinstall the complete package."));
        };
        if !crate::private::enabled() { tracing::info!("create_browser_sync {url} took {}ms", crate::clock::since(t0).as_millis()); }
        let tab = BrowserTab::attach(browser, shared);
        if let Some(url) = native_url { tab.native_load(&url); }
        if internal.is_some() {
            if let Some(original) = original_url { tab.shared.borrow_mut().url = original; }
        }
        Some(tab)
    }

    /// A browser (made by nus or by Chromium for a popup), wired up as
    /// every page is: the DevTools channel and the scripts nus injects.
    fn attach(browser: Browser, shared: SharedRef) -> BrowserTab {
        let mut observer = ObserverBuilder::new(Observer { shared: shared.clone() });
        let registration = browser.host().and_then(|h| h.add_dev_tools_message_observer(Some(&mut observer)));
        let tab = BrowserTab { browser: Some(browser), shared, _observer: registration };
        tab.devtools("Runtime.enable", serde_json::json!({}));
        tab.devtools("Page.enable", serde_json::json!({}));
        crate::web_fonts::attach(&tab);
        tab.devtools("Network.enable", serde_json::json!({}));
        tab.devtools("Runtime.addBinding", serde_json::json!({ "name": "nusVideo" }));
        tab.devtools("Runtime.addBinding", serde_json::json!({ "name": "nusInterstitial" }));
        tab.devtools("Runtime.addBinding", serde_json::json!({ "name": "nusPrint" }));
        tab.devtools("Runtime.addBinding", serde_json::json!({ "name": "nusOverscroll" }));
        tab.devtools("Runtime.addBinding", serde_json::json!({ "name": "nusNotify" }));
        tab.devtools("Page.addScriptToEvaluateOnNewDocument", serde_json::json!({ "source": crate::notices::NOTIFY_JS, "runImmediately": true }));
        tab.devtools("Runtime.evaluate", serde_json::json!({ "expression": crate::notices::NOTIFY_JS }));
        if tab.shared.borrow().allow_form_helpers {
            tab.devtools("Runtime.addBinding", serde_json::json!({ "name": "nusPassword" }));
            // Install the form helpers and their consumers together in each page world.
            let source = format!("{};\n{}", crate::passwords::JS, crate::autofill::JS);
            tab.devtools("Page.addScriptToEvaluateOnNewDocument", serde_json::json!({ "source": source, "runImmediately": true }));
            tab.devtools("Runtime.evaluate", serde_json::json!({ "expression": source }));
        }
        tab.devtools("Page.addScriptToEvaluateOnNewDocument", serde_json::json!({ "source": VIDEO_JS, "runImmediately": true }));
        tab.devtools("Page.addScriptToEvaluateOnNewDocument", serde_json::json!({ "source": PRINT_JS }));
        tab.devtools("Runtime.evaluate", serde_json::json!({ "expression": PRINT_JS }));
        tab.devtools("Runtime.evaluate", serde_json::json!({ "expression": VIDEO_JS }));
        tab.devtools("Page.addScriptToEvaluateOnNewDocument", serde_json::json!({ "source": crate::overscroll::JS }));
        tab.devtools("Runtime.evaluate", serde_json::json!({ "expression": crate::overscroll::JS }));
        if SCROLLBARS.load(std::sync::atomic::Ordering::Relaxed) == 2 {
            tab.hide_scrollbars(true);
        }
        let id = tab.devtools("Target.getTargetInfo", serde_json::json!({}));
        tab.shared.borrow_mut().target_msg = id;
        tab
    }

    /// A popup's page, once Chromium has made its browser.
    pub fn adopt(shared: SharedRef) -> Option<BrowserTab> {
        let browser = shared.borrow_mut().adopted.take()?;
        Some(BrowserTab::attach(browser, shared))
    }

    /// Close as a person would: the page's `beforeunload` gets its say.
    /// True when it's closing now; false when the page asked to stay open
    /// until you answer (its leave-page question is up).
    pub fn ask_to_close(&self) -> bool {
        let Some(h) = self.host() else { return true };
        self.shared.borrow_mut().letting_go = false;
        h.try_close_browser() != 0
    }

    pub fn host(&self) -> Option<BrowserHost> {
        self.browser.as_ref().and_then(|b|b.host())
    }

    /// Leave the page's fullscreen, as Esc does in any browser.
    pub fn exit_fullscreen(&self) {
        if let Some(h) = self.host() { h.exit_fullscreen(1); }
    }

    /// Find in page: a new search for `text` (`next` false), or the next
    /// or previous match of the current one. A new search makes every
    /// answer for the old one stale.
    pub fn find(&self, text: &str, case: bool, forward: bool, next: bool) {
        let Some(h) = self.host() else { return };
        {
            let mut s = self.shared.borrow_mut();
            let f = &mut s.find;
            let fresh = !next || f.query != text || f.case != case;
            if fresh {
                f.floor = f.newest;
                f.count = 0;
                f.active = 0;
                f.last = false;
                f.rect = None;
                f.changed = false;
            }
            f.query = text.to_string();
            f.case = case;
            f.asked = Some(std::time::Instant::now());
            f.answered = false;
        }
        h.find(Some(&text.into()), forward as i32, case as i32, next as i32);
        // A new search counts but selects nothing (its active ordinal is
        // 0); asking once more selects the first match and scrolls to it,
        // as a browser's find does while you type.
        if !next {
            h.find(Some(&text.into()), forward as i32, case as i32, 1);
        }
        // Reaching a match can need a frame: opening a closed <details>,
        // scrolling a nested box. An idle page gets none unless asked.
        h.invalidate(PaintElementType::VIEW);
        h.send_external_begin_frame();
    }

    /// Stop finding. `keep` leaves the current match selected, as a
    /// browser's Esc does, so it can be copied.
    pub fn stop_find(&self, keep: bool) {
        if let Some(h) = self.host() {
            h.stop_finding(if keep { 0 } else { 1 });
        }
        let mut s = self.shared.borrow_mut();
        let floor = s.find.newest;
        s.find = FindState { floor, newest: floor, ..FindState::default() };
    }

    /// Answer the page's permission ask.
    pub fn answer_permission(&self, allow: bool) {
        let ask = self.shared.borrow_mut().permission.take();
        if let Some(ask) = ask {
            match ask.kind {
                AskKind::Prompt(cb) => cb.cont(if allow { PermissionRequestResult::ACCEPT } else { PermissionRequestResult::DENY }),
                AskKind::Media(cb, perms) => cb.cont(if allow { perms } else { 0 }),
                AskKind::Notices => {
                    let url = self.shared.borrow().url.clone();
                    let host = crate::sites::host_of(&url);
                    if !host.is_empty() {
                        let mut p = crate::sites::prefs(&host);
                        p.notices = if allow { crate::notices::Mode::Show } else { crate::notices::Mode::Off };
                        crate::sites::set(&host, p.clone());
                        self.eval(&crate::notices::perm_js(p.notices));
                    }
                }
            }
        }
    }

    /// Send a DevTools protocol command; returns its message id.
    /// Fill a saved sign-in into the page world it was asked for.
    pub fn fill_password(&self, context: i64, token: i64, user: &str, pass: Option<&str>) {
        self.devtools("Runtime.evaluate", serde_json::json!({ "expression": crate::passwords::fill_js(user, pass, token), "contextId": context, "silent": true }));
    }

    /// Fill a card, an address or a new password into the form of the
    /// field that asked, in the page world it asked from.
    pub fn fill_form(&self, context: i64, token: i64, values: &std::collections::BTreeMap<String, String>) {
        self.devtools("Runtime.evaluate", serde_json::json!({ "expression": crate::autofill::fill_js(values, token), "contextId": context, "silent": true }));
    }

    /// BROWSER · SCROLLBARS · HIDDEN for this page, live.
    pub fn hide_scrollbars(&self, hidden: bool) {
        self.devtools("Emulation.setScrollbarsHidden", serde_json::json!({ "hidden": hidden }));
    }

    pub fn devtools(&self, method: &str, params: serde_json::Value) -> i32 {
        Self::devtools_on(self.browser.as_ref(), &self.shared, method, params)
    }

    pub(crate) fn devtools_on(browser: Option<&Browser>, shared: &SharedRef, method: &str, params: serde_json::Value) -> i32 {
        let id = {
            let mut s = shared.borrow_mut();
            s.next_msg += 1;
            s.next_msg
        };
        let msg = serde_json::json!({ "id": id, "method": method, "params": params }).to_string();
        if let Some(h) = browser.and_then(|b| b.host()) {
            h.send_dev_tools_message(Some(msg.as_bytes()));
        }
        id
    }

    /// Run JS in the page and keep the value: the id to look for in
    /// `Shared::replies` (`result.result.value`).
    pub fn eval_reply(&self, expr: &str) -> i32 {
        self.devtools("Runtime.evaluate", serde_json::json!({ "expression": expr, "returnByValue": true }))
    }

    /// Take the reply for `id`, if it has arrived.
    pub fn take_reply(&self, id: i32) -> Option<serde_json::Value> {
        let mut s = self.shared.borrow_mut();
        let k = s.replies.iter().position(|(i, _)| *i == id)?;
        Some(s.replies.remove(k).1)
    }

    /// Run JS in the page (fire and forget).
    pub fn eval(&self, expr: &str) {
        self.devtools("Runtime.evaluate", serde_json::json!({ "expression": expr, "userGesture": true }));
    }

    pub fn prepare_pip(&self) {
        self.media("__nus.reveal()");
        if let Some(h)=self.host() {h.invalidate(cef::PaintElementType::VIEW);h.send_external_begin_frame();}
    }

    pub fn video(&self) -> Option<Video> {
        let s = self.shared.borrow();
        if s.native.is_some() { s.native_video.clone() } else { s.video.clone() }
    }

    /// Something on the page is playing: its video, or any <video> or
    /// <audio> the tracker saw, in WebKit's page when it has one.
    pub fn playing(&self) -> bool {
        let s = self.shared.borrow();
        let video = |v: &Option<Video>| v.as_ref().is_some_and(|v| !v.paused && !v.ended);
        if s.native.is_some() { s.native_playing || video(&s.native_video) } else { s.media_playing || video(&s.video) }
    }

    /// Transport for the page's video (`__nus` in assets/video.js): in
    /// WebKit's page when it has one, else Chromium's, as a user gesture.
    pub fn media(&self, expr: &str) {
        if let Some(n) = &self.shared.borrow().native {
            n.eval(expr);
            return;
        }
        let Some(context)=self.shared.borrow().video_frames.selected else {return};
        self.devtools("Runtime.evaluate", media_evaluation(expr,context));
    }

    /// WebKit's page: fetch what its tracker last said (a few times a
    /// second; the answer lands on a later tick) and keep it. True when
    /// the page asked for picture in picture itself.
    pub fn tend_native_media(&self) -> bool {
        let poll = {
            let s = self.shared.borrow();
            let Some(n) = &s.native else { return false };
            n.poll();
            match n.take_report().and_then(|a| crate::webkit::read_poll(&a)) {
                Some(answer) => answer,
                None => return false,
            }
        };
        if let Some(icon) = &poll.icon {
            if let Some(host) = self.host() {
                let epoch = {
                    let mut s = self.shared.borrow_mut();
                    // WebKit can have advanced since the poll was evaluated.
                    let current = s.native.as_ref().is_some_and(|n| !n.loading() && n.url() == icon.page);
                    if current { s.native_favicon(icon) } else { None }
                };
                if let Some(epoch) = epoch { download_favicon(&host, &self.shared, &icon.url, Some(epoch)); }
            }
        }
        let report = read_report(&poll.report);
        let mut s = self.shared.borrow_mut();
        s.native_media_document = poll.document;
        if report.media_diagnostic!=s.native_media_diagnostic {
            if let Some(diagnostic)=&report.media_diagnostic {tracing::debug!(%diagnostic,"native media state");}
            s.native_media_diagnostic=report.media_diagnostic;
        }
        if report.control_error!=s.native_control_error {
            if let Some(message)=report.control_error.as_deref().and_then(control_error_message) {
                s.said=Some(("VIDEO".into(),message.into())); s.paints+=1;
            }
            s.native_control_error=report.control_error;
        }
        s.native_playing = report.playing;
        s.native_sleep_safe = report.sleep_safe;
        s.native_video = report.video;
        poll.pip
    }

    /// Save a file the page is showing, through the page's own session
    /// (cookies and all), into ~/Downloads via the download handler.
    pub fn download(&self, url: &str) {
        self.shared.borrow_mut().nus_download_at = Some(crate::clock::now());
        if let Some(h) = self.host() {
            h.start_download(Some(&url.into()));
        }
    }

    /// Native DevTools talks directly to this browser; no listening socket.
    pub fn open_devtools(&self, _device: wgpu::Device, _bind_texture: StdRc<dyn Fn(&wgpu::Texture) -> Arc<wgpu::BindGroup>>, _scale: f32, _panel: &str) -> Option<DevToolsView> {
        let host = self.host()?;
        let info = WindowInfo {
            window_name: "nus Developer Tools".into(),
            #[cfg(target_os = "macos")]
            hidden: i32::from(std::env::var_os("NUS_SHOT").is_some() && std::env::var_os("NUS_SHOT_DEVTOOLS").is_none()),
            bounds: cef::Rect { x: 100, y: 100, width: 1000, height: 700 },
            runtime_style: RuntimeStyle::CHROME,
            ..Default::default()
        };
        let mut client = NativeDevToolsClient::new(NativeDevToolsLife::new(()));
        host.show_dev_tools(Some(&info), Some(&mut client), Some(&BrowserSettings::default()), None);
        None
    }

    pub fn has_devtools(&self) -> bool { self.host().is_some_and(|h| h.has_dev_tools() != 0) }
    pub fn close_devtools(&self) { if let Some(host) = self.host() { host.close_dev_tools(); } }

    pub fn load(&self, url: &str) {
        self.shared.borrow_mut().load_cue.user_navigation();
        if self.browser.is_none() {
            let mut s = self.shared.borrow_mut();
            s.url = url.into();
            s.interstitial = Some(crate::interstitial::Page::browser_failed(url, &crate::browser_runtime::failure()));
            s.interstitial_acts.push("retry".into());
            return;
        }
        if self.shared.borrow_mut().hold_until_stopped(url) {
            return;
        }
        if self.native_load(url) {
            return;
        }
        if let Some(internal) = crate::interstitial::internal(url) {
            return self.internal(url, internal);
        }
        if let Some(f) = self.browser.as_ref().and_then(|b|b.main_frame()) {
            self.shared.borrow_mut().navigation(url);
            f.load_url(Some(&url.into()));
        }
        self.nudge();
    }

    /// While WebKit shows the page: a protected address goes there too;
    /// any other ends WebKit's turn and goes to Chromium as usual.
    fn native_load(&self, url: &str) -> bool {
        let mut s = self.shared.borrow_mut();
        s.reset_favicon();
        s.native_ask = None;
        s.native_video = None;
        s.native_media_document = None;
        s.native_playing = false;
        s.native_sleep_safe = false;
        s.native_control_error = None;
        s.native_media_diagnostic = None;
        let protected = crate::webkit::protected(url);
        if protected && s.native.is_some() {
            s.native.as_ref().unwrap().load(url);
            s.url = url.to_string();
            s.requested_url = url.to_string();
            s.loading = true;
            s.progress = 0.0;
            return true;
        }
        s.native = None;
        if !protected || host_of_url(url) == s.native_declined { return false; }
        s.navigation(url);
        drop(s);
        // Route the original destination before Chromium can redirect a
        // streaming site to its unsupported-browser page.
        let id = self.devtools("Network.getCookies", serde_json::json!({ "urls": crate::webkit::cookie_urls(url) }));
        self.shared.borrow_mut().native_ask = Some((id, url.to_string(), std::time::Instant::now()));
        if let Some(f) = self.browser.as_ref().and_then(|b| b.main_frame()) {
            f.load_url(Some(&"about:blank".into()));
        }
        true
    }

    /// Hand a protected page to WebKit, once its cookies are read; keep
    /// WebKit's address and title on the tab while it has the page.
    pub fn tend_native(&self) {
        let url = self.shared.borrow().url.clone();
        let host = host_of_url(&url);
        let (has, ask, declined) = {
            let s = self.shared.borrow();
            (s.native.is_some(), s.native_ask.clone(), s.native_declined.clone())
        };
        if has {
            let mut s = self.shared.borrow_mut();
            let Some(n) = s.native.as_ref() else { return };
            n.tend();
            let (u, t, l) = (n.url(), n.title(), n.loading());
            if (l && !s.loading) || (!u.is_empty() && u != "about:blank" && origin_of(&u) != origin_of(&s.url)) {
                s.reset_favicon();
            }
            if !u.is_empty() && u != "about:blank" {
                s.url = u.clone();
                s.requested_url = u;
            }
            if !t.is_empty() {
                s.title = t;
            }
            s.loading = l;
            s.load_cue.observe(l, crate::clock::now());
            s.progress = if l { 0.5 } else { 1.0 };
            return;
        }
        if !declined.is_empty() && host != declined {
            self.shared.borrow_mut().native_declined.clear();
        }
        match ask {
            None if crate::webkit::protected(&url) && host != declined && self.browser.is_some() => {
                let id = self.devtools("Network.getCookies", serde_json::json!({ "urls": crate::webkit::cookie_urls(&url) }));
                self.shared.borrow_mut().native_ask = Some((id, url, std::time::Instant::now()));
            }
            Some((id, asked, started)) => {
                if url != asked || !crate::webkit::protected(&url) {
                    self.shared.borrow_mut().native_ask = None;
                    self.take_reply(id);
                    return;
                }
                let reply = self.take_reply(id);
                if reply.is_none() && started.elapsed() < std::time::Duration::from_secs(5) { return; }
                // WebKit can sign in itself if Chromium's cookie query fails;
                // a lost DevTools reply must not strand a blank loading tab.
                let cookies = reply.as_ref().and_then(|r| r.get("cookies")).and_then(|c| c.as_array()).cloned().unwrap_or_default();
                let cache_path = self.host().and_then(|h| h.request_context())
                    .map(|c| CefString::from(&c.cache_path()).to_string()).unwrap_or_default();
                let Some(page) = crate::webkit::NativePage::new(&asked, &cookies, crate::private::enabled(), &cache_path) else {
                    {
                        let mut s = self.shared.borrow_mut();
                        s.native_ask = None;
                        s.native_declined = host;
                    }
                    self.load(&asked);
                    return;
                };
                if let Some(f) = self.browser.as_ref().and_then(|b| b.main_frame()) {
                    f.load_url(Some(&"about:blank".into()));
                }
                let mut s = self.shared.borrow_mut();
                s.native = Some(page);
                s.native_ask = None;
                s.native_began = true;
            }
            _ => {}
        }
    }

    /// Take the page back from WebKit into Chromium (and keep it there
    /// while you stay on this host).
    pub fn leave_native(&self) {
        let url = {
            let mut s = self.shared.borrow_mut();
            let Some(n) = s.native.take() else { return };
            let url = n.url();
            s.native_declined = host_of_url(&url);
            url
        };
        self.load(&url);
    }

    /// A `nus://` address in a page that is already open.
    fn internal(&self, url: &str, internal: crate::interstitial::Internal) {
        use crate::interstitial::Internal;
        let Some(f) = self.browser.as_ref().and_then(|b| b.main_frame()) else { return };
        match internal {
            Internal::Show(page) if page.kind.native() => { self.shared.borrow_mut().overlay = Some(page); }
            Internal::Show(page) => {
                {
                    let mut s = self.shared.borrow_mut();
                    s.interstitial = Some(page);
                    s.inject = true;
                    s.failed_url = None;
                    s.url = url.into();
                    s.paints += 1;
                }
                f.load_url(Some(&"about:blank".into()));
            }
            other => run_debug(&f, &other),
        }
        self.nudge();
    }

    /// The app's part, each frame: host a page whose renderer is gone,
    /// swap in the Wi-Fi page when the network turned out to want a
    /// sign-in, and hand over what the transcript asked for.
    pub fn tend_interstitial(&self) -> Vec<String> {
        let now = crate::clock::now();
        let resume = self.shared.borrow_mut().resume_after_stop(now);
        if let Some(url) = resume { self.load(&url); }
        {
            // Another page's renderer ended since this one's page was made:
            // it may have gone with this one, or be this site again.
            let mut s = self.shared.borrow_mut();
            let gen = ENDINGS_SEEN.load(std::sync::atomic::Ordering::Relaxed);
            if let Some(e) = s.ended.as_mut().filter(|e| e.gen != gen) {
                e.gen = gen;
                let (base, at, me, url) = (e.base.clone(), e.at, e.browser, e.url.clone());
                if s.interstitial.as_ref().is_some_and(|p| p.url == url && p.command.starts_with("page ")) {
                    s.interstitial = Some(crate::interstitial::Page::crashed(&url, &with_neighbors(&base, at, me, &url)));
                    s.paints += 1;
                }
            }
        }
        // A refused local port being watched: load the page once it answers.
        let due = {
            let mut s = self.shared.borrow_mut();
            s.port_watch.as_mut().filter(|w| now.saturating_duration_since(w.2) >= std::time::Duration::from_secs(1)).map(|w| { w.2 = now; (w.0.clone(), w.1) })
        };
        if let Some((host, port)) = due {
            if port_answers(&host, port) {
                let mut s = self.shared.borrow_mut();
                s.port_watch = None;
                s.interstitial_acts.push("retry".into());
            }
        }
        let rewrite = {
            let mut s = self.shared.borrow_mut();
            std::mem::take(&mut s.rewrite).then(|| s.interstitial.as_ref().map(|p| (p.script(), p.url.clone()))).flatten()
        };
        if let Some((script, url)) = rewrite {
            if let Some(f) = self.browser.as_ref().and_then(|b| b.main_frame()) {
                let shown = CefString::from(&f.url()).to_string();
                if shown.starts_with("chrome-error:") || shown == "about:blank" || shown == url {
                    f.execute_java_script(Some(&script.as_str().into()), Some(&shown.as_str().into()), 0);
                }
            }
        }
        let (blank, portal) = {
            let mut s = self.shared.borrow_mut();
            let blank = std::mem::take(&mut s.blank);
            let portal = s.portal.as_ref().and_then(|p| p.lock().unwrap_or_else(|e| e.into_inner()).take());
            if portal.is_some() { s.portal = None; }
            (blank, portal)
        };
        if blank {
            if let Some(f) = self.browser.as_ref().and_then(|b| b.main_frame()) {
                f.load_url(Some(&"about:blank".into()));
            }
        }
        if let Some(Some(network)) = portal {
            let script = {
                let mut s = self.shared.borrow_mut();
                let Some(url) = s.interstitial.as_ref().filter(|p| matches!(p.kind, crate::interstitial::Kind::Unreachable | crate::interstitial::Kind::Cert)).map(|p| p.url.clone()) else { return std::mem::take(&mut s.interstitial_acts) };
                let page = crate::interstitial::Page::portal(&url, &network);
                let script = page.script();
                s.interstitial = Some(page);
                s.paints += 1;
                script
            };
            if let Some(f) = self.browser.as_ref().and_then(|b| b.main_frame()) {
                f.execute_java_script(Some(&script.as_str().into()), Some(&CefString::from(&f.url())), 0);
            }
        }
        std::mem::take(&mut self.shared.borrow_mut().interstitial_acts)
    }

    /// The overlay's answer to the page's question (or a sign-in): yes or
    /// no, and what was typed. The overlay goes either way.
    pub fn answer_dialog(&self, yes: bool, fields: &[crate::interstitial::Field]) {
        let dialog = {
            let mut s = self.shared.borrow_mut();
            if s.overlay.as_ref().is_some_and(|o| o.kind == crate::interstitial::Kind::Dialog) { s.overlay = None; }
            s.paints += 1;
            s.dialog.take()
        };
        // No borrow held: answering can call straight back into the handlers.
        match dialog {
            Some(Dialog::Js(cb)) => {
                let text = fields.first().map(|f| CefString::from(f.value.as_str()));
                cb.cont(yes as i32, text.as_ref());
            }
            Some(Dialog::Basic(origin)) if yes => {
                let user = fields.first().map(|f| f.value.as_str()).unwrap_or("");
                let pass = fields.get(1).map(|f| f.value.as_str()).unwrap_or("");
                remember_signin(origin, Some(basic(user, pass)));
                self.reload();
            }
            Some(Dialog::Basic(_)) => {
                // No sign-in: the page says why it has nothing to show.
                let can_back = self.can_go_back();
                let mut s = self.shared.borrow_mut();
                let url = s.failed_url.clone().unwrap_or_else(|| s.url.clone());
                s.interstitial = Some(crate::interstitial::Page::unreachable(&url, "ERR_INVALID_AUTH_CREDENTIALS", can_back));
                s.inject = true;
                s.paints += 1;
            }
            None => {}
        }
    }

    /// A load that hasn't answered: keep waiting (asked again in 30 s), or
    /// stop it. Stopped with no page behind it, the tab says what happened.
    pub fn answer_slow(&self, wait: bool) {
        let url = {
            let mut s = self.shared.borrow_mut();
            if s.overlay.as_ref().is_some_and(|o| o.kind == crate::interstitial::Kind::Slow) { s.overlay = None; }
            s.paints += 1;
            if wait {
                if !s.committed { s.navigation_at = Some(crate::clock::now()); }
                return;
            }
            s.url.clone()
        };
        let behind = self.browser.as_ref().and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string())
            .is_some_and(|u| !u.is_empty() && u != "about:blank" && !u.starts_with("chrome-error:"));
        if let Some(b) = &self.browser { b.stop_load(); }
        if !behind {
            let can_back = self.can_go_back();
            let mut s = self.shared.borrow_mut();
            s.interstitial = Some(crate::interstitial::Page::unreachable(&url, "ERR_TIMED_OUT", can_back));
            s.loading = false;
            s.navigation_at = None;
        }
    }

    /// Load this page when its local port answers: a dev server coming back.
    pub fn watch_port(&self, said: Option<String>) {
        let mut s = self.shared.borrow_mut();
        let Some(url) = s.interstitial.as_ref().map(|p| p.url.clone()) else { return };
        let host = crate::interstitial::host(&url);
        s.port_watch = Some((host, crate::interstitial::port_of(&url), crate::clock::now() - std::time::Duration::from_secs(2)));
        if let Some(p) = s.interstitial.as_mut() { p.watching(said); }
        s.rewrite = true;
        s.paints += 1;
    }

    /// The hung renderer: keep waiting, or end it.
    pub fn answer_hung(&self, wait: bool) {
        let cb = {
            let mut s = self.shared.borrow_mut();
            if s.overlay.as_ref().is_some_and(|o| o.kind == crate::interstitial::Kind::Hung) { s.overlay = None; }
            s.paints += 1;
            if wait {
                // Asked again from now: another stretch before it shows.
                if let Some(p) = s.ping.as_mut() { p.1 = crate::clock::now(); }
                if s.navigation_at.is_some() { s.navigation_at = Some(crate::clock::now()); }
            } else {
                s.stopping = Some(crate::clock::now());
                let url = s.url.clone();
                s.interstitial = Some(crate::interstitial::Page::stopping(&url));
                s.loading = false;
                s.navigation_at = None;
            }
            s.hung.take()
        };
        match (cb, wait) {
            (Some(cb), true) => cb.wait(),
            (Some(cb), false) => { tracing::info!("stop: ending the unresponsive renderer"); cb.terminate(); }
            (None, true) => {}
            // The renderer's IO thread still answers when its page is stuck.
            // Chromium refuses while a load is pending, so stop that first.
            (None, false) => {
                if let Some(b) = &self.browser { b.stop_load(); }
                let id = self.devtools("Page.crash", serde_json::json!({}));
                self.shared.borrow_mut().stop_msg = Some(id);
                tracing::info!("stop: asked the stuck renderer to crash");
            }
        }
    }

    /// While shown: ask the page something trivial every few seconds. A
    /// page whose main thread is stuck can't answer. After `HUNG_AFTER`
    /// without one, and a click or a key it has not answered for
    /// `WAITED`, the hung transcript comes up over it. A page you are only
    /// reading is left alone however long it is busy (a collection, a
    /// machine short of memory): as in Chrome, unresponsive means it is not
    /// answering you. Chromium's own hang signal (on input) raises it too.
    pub fn watch(&self, shown: bool) {
        let now = crate::clock::now();
        let resumed = {
            let mut s = self.shared.borrow_mut();
            let resumed = s.present(shown && self.browser.is_some(), now);
            if s.presentation.is_none() { return; }
            s.check_navigation_deadline(now);
            resumed
        };
        // Release the borrow before either CEF call. Paint callbacks may
        // arrive synchronously. A resize here can stall the first macOS frame.
        if resumed {
            if let Some(h) = self.host() {
                h.invalidate(PaintElementType::VIEW);
                h.send_external_begin_frame();
            }
        }
        const EVERY: std::time::Duration = std::time::Duration::from_secs(3);
        const HUNG_AFTER: std::time::Duration = std::time::Duration::from_secs(10);
        const WAITED: std::time::Duration = std::time::Duration::from_secs(5);
        let ask = {
            let mut s = self.shared.borrow_mut();
            if s.interstitial.is_some() || s.suspended { return; }
            // Waiting on it: a click or a key since it last answered.
            let waiting = s.gesture_at.is_some_and(|g| s.answered.is_none_or(|a| g > a) && crate::clock::since(g) >= WAITED);
            match s.ping {
                Some((_, at)) if crate::clock::since(at) >= HUNG_AFTER && s.overlay.is_none() && waiting => {
                    s.raise_hung(crate::clock::since(at).as_secs());
                    false
                }
                Some(_) => false,
                None => s.answered.is_none_or(|a| crate::clock::since(a) >= EVERY),
            }
        };
        if ask {
            let id = self.devtools("Runtime.evaluate", serde_json::json!({ "expression": "1", "returnByValue": true }));
            self.shared.borrow_mut().ping = Some((id, crate::clock::now()));
        }
    }

    pub fn resized(&self, w: f32, h: f32) {
        let host = self.host();
        {
            let mut s = self.shared.borrow_mut();
            if s.size == (w, h) {
                s.held_size = None;
                return;
            }
            if cfg!(target_os = "macos") && host.is_some() && s.bind.is_none() {
                s.held_size = Some((w, h));
                return;
            }
            s.held_size = None;
            s.size = (w, h);
        }
        if let Some(h) = host {
            h.was_resized();
            h.invalidate(cef::PaintElementType::VIEW);
        }
    }

    /// CEF caches screen information separately from its logical view size.
    /// A monitor/DPI change must invalidate it even if the view size is equal.
    pub fn set_scale(&self, scale: f32) {
        let changed = {
            let mut s = self.shared.borrow_mut();
            if s.scale == scale { false } else { s.scale = scale; true }
        };
        if changed {
            if let Some(h) = self.host() {
                h.notify_screen_info_changed();
                h.was_resized();
                h.invalidate(cef::PaintElementType::VIEW);
            }
        }
    }

    pub fn zoom_percent(&self) -> u32 {
        if let Some(n) = &self.shared.borrow().native { return n.zoom_percent(); }
        let pending = self.shared.borrow().zoom_motion.map(|a| a.target() as f64);
        let level = pending.or_else(|| self.host().map(|h| h.zoom_level())).unwrap_or(0.0);
        (1.2_f64.powf(level) * 100.0).round() as u32
    }

    pub fn zoom_to(&self, percent: u32, duration: f32) {
        if let Some(n) = &self.shared.borrow().native { return n.set_zoom(percent); }
        let Some(host) = self.host() else { return };
        let target = crate::sites::zoom_level(percent);
        if duration <= 0.0 {
            self.shared.borrow_mut().zoom_motion = None;
            host.set_zoom_level(target);
        } else {
            let mut motion = crate::anim::Anim::at(host.zoom_level() as f32);
            motion.go(target as f32, duration);
            self.shared.borrow_mut().zoom_motion = Some(motion);
        }
    }

    pub fn tick_zoom(&self, reduced: bool) -> bool {
        let Some(motion) = self.shared.borrow().zoom_motion else { return false };
        let done = reduced || !motion.active();
        // Drop the borrow before entering CEF; callbacks may read Shared.
        if done { self.shared.borrow_mut().zoom_motion = None; }
        if let Some(host) = self.host() {
            host.set_zoom_level(if done { motion.target() } else { motion.value() } as f64);
            host.send_external_begin_frame();
        }
        true
    }

    pub fn begin_frame(&self) {
        let Some(h) = self.host() else { return };
        let held = {
            let mut s = self.shared.borrow_mut();
            if s.bind.is_some() { s.held_size.take() } else { None }
        };
        if let Some((w, hh)) = held {
            self.resized(w, hh);
        }
        h.send_external_begin_frame();
    }

    pub fn mouse_move(&self, x: i32, y: i32, mods: u32, leave: bool) {
        // While the page's question (or a sign-in) stands, the page gets
        // nothing from you: every key, click, wheel and move stops here.
        if self.shared.borrow().dialog.is_some() || self.shared.borrow().native.is_some() { return; }
        if let Some(h) = self.host() {
            let ev = MouseEvent {
                x,
                y,
                modifiers: mods,
            };
            h.send_mouse_move_event(Some(&ev), leave as i32);
        }
    }

    pub fn mouse_click(&self, x: i32, y: i32, mods: u32, button: MouseButtonType, up: bool, count: i32) {
        // While the page's question (or a sign-in) stands, the page gets
        // nothing from you: every key, click, wheel and move stops here.
        if self.shared.borrow().dialog.is_some() || self.shared.borrow().native.is_some() { return; }
        if !up {
            self.shared.borrow_mut().gesture_at = Some(crate::clock::now());
        }
        if let Some(h) = self.host() {
            let ev = MouseEvent {
                x,
                y,
                modifiers: mods,
            };
            h.send_mouse_click_event(Some(&ev), button, up as i32, count);
        }
    }

    pub fn wheel(&self, x: i32, y: i32, mods: u32, dx: i32, dy: i32) {
        // While the page's question (or a sign-in) stands, the page gets
        // nothing from you: every key, click, wheel and move stops here.
        if self.shared.borrow().dialog.is_some() || self.shared.borrow().native.is_some() { return; }
        if let Some(h) = self.host() {
            let ev = MouseEvent {
                x,
                y,
                modifiers: mods,
            };
            h.send_mouse_wheel_event(Some(&ev), dx, dy);
        }
    }

    pub fn key(&self, ev: &KeyEvent) {
        // While the page's question (or a sign-in) stands, the page gets
        // nothing from you: every key, click, wheel and move stops here.
        if self.shared.borrow().dialog.is_some() || self.shared.borrow().native.is_some() { return; }
        self.shared.borrow_mut().gesture_at = Some(crate::clock::now());
        if let Some(h) = self.host() {
            h.send_key_event(Some(ev));
        }
    }

    pub fn focus(&self, on: bool) {
        if let Some(h) = self.host() {
            h.set_focus(on as i32);
        }
    }

    pub fn back(&self) {
        self.shared.borrow_mut().load_cue.user_navigation();
        {
            let mut s = self.shared.borrow_mut();
            if s.native.is_some() { s.reset_favicon(); s.loading = true; return s.native.as_ref().unwrap().back(); }
        }
        if let Some(b)=&self.browser { b.go_back(); }
        self.nudge();
    }

    pub fn forward(&self) {
        self.shared.borrow_mut().load_cue.user_navigation();
        {
            let mut s = self.shared.borrow_mut();
            if s.native.is_some() { s.reset_favicon(); s.loading = true; return s.native.as_ref().unwrap().forward(); }
        }
        if let Some(b)=&self.browser { b.go_forward(); }
        self.nudge();
    }

    pub fn can_go_back(&self) -> bool {
        if let Some(n) = &self.shared.borrow().native { return n.can_go_back(); }
        self.browser.as_ref().is_some_and(|b|b.can_go_back()!=0)
    }

    /// A recent URL change may precede the browser's history update. Once
    /// settled, trust the current position, even after navigating back to
    /// the first entry. A forward entry alone is not back history.
    pub fn may_go_back(&self) -> bool {
        if self.can_go_back() { return true; }
        let s = self.shared.borrow();
        if let Some(native) = &s.native { return native.loading(); }
        s.loading || !s.settled || s.address_changed.is_some_and(|t| crate::clock::since(t) < std::time::Duration::from_millis(250))
    }

    pub fn can_go_forward(&self) -> bool {
        if let Some(n) = &self.shared.borrow().native { return n.can_go_forward(); }
        self.browser.as_ref().is_some_and(|b|b.can_go_forward()!=0)
    }

    /// After a navigation: ask for a paint and a frame straight away, so
    /// the page that comes in (from the cache, or a new process after a
    /// cross-site hop) is drawn without waiting on the next tick.
    pub fn nudge(&self) {
        if let Some(h) = self.host() {
            h.was_resized();
            h.invalidate(cef::PaintElementType::VIEW);
            h.send_external_begin_frame();
        }
    }

    pub fn reload(&self) {
        self.reload_with_cache_policy(false);
    }

    /// A hard reload: the page again, past the cache.
    pub fn reload_ignore_cache(&self) {
        self.reload_with_cache_policy(true);
    }

    fn reload_with_cache_policy(&self, ignore_cache: bool) {
        // WebKit moved the whole view to PiP. The source window now
        // contains only the return button, with no document to reload.
        if self.shared.borrow().native.as_ref().is_some_and(|n| n.in_pip()) { return; }
        self.shared.borrow_mut().load_cue.user_navigation();
        if self.browser.is_none() {
            self.shared.borrow_mut().interstitial_acts.push("retry".into());
            return;
        }
        {
            let mut s = self.shared.borrow_mut();
            let url = s.url.clone();
            if s.hold_until_stopped(&url) { return; }
            if s.native.is_some() {
                s.reset_favicon();
                s.loading = true;
                return s.native.as_ref().unwrap().reload(ignore_cache);
            }
        }
        if let Some(b) = &self.browser {
            if ignore_cache { b.reload_ignore_cache(); } else { b.reload(); }
        }
        self.nudge();
    }

    /// Zoom by `steps` (Chrome-style 0.5 zoom-level steps); 0 resets.
    pub fn zoom(&self, steps: i32) {
        if let Some(h) = self.host() {
            if steps == 0 {
                h.set_zoom_level(0.0);
            } else {
                h.set_zoom_level(h.zoom_level() + steps as f64 * 0.5);
            }
        }
    }
}

// Immutable response bytes, with a synchronized cursor because CEF may move
// resource callbacks between its worker threads.
wrap_resource_handler! {
    struct DocumentResource { bytes: Arc<Vec<u8>>, cursor: Arc<std::sync::Mutex<usize>>, }
    impl ResourceHandler {
        fn open(&self, _request:Option<&mut Request>, handle:Option<&mut ::std::os::raw::c_int>, _callback:Option<&mut Callback>)->::std::os::raw::c_int {if let Some(h)=handle{*h=1;}1}
        fn response_headers(&self, response:Option<&mut Response>, length:Option<&mut i64>, _redirect:Option<&mut CefString>) {
            if let Some(r)=response{r.set_status(200);r.set_mime_type(Some(&"text/html".into()));r.set_charset(Some(&"utf-8".into()));}
            if let Some(l)=length{*l=self.bytes.len() as i64;}
        }
        fn read(&self,out:*mut u8,count: ::std::os::raw::c_int,read:Option<&mut ::std::os::raw::c_int>,_callback:Option<&mut ResourceReadCallback>)->::std::os::raw::c_int {
            let Some(read)=read else{return 0;};*read=0;if out.is_null()||count<=0{return 0;}
            let Ok(mut at)=self.cursor.lock() else{return 0;};let n=(count as usize).min(self.bytes.len().saturating_sub(*at));
            if n==0{return 0;}unsafe{std::ptr::copy_nonoverlapping(self.bytes.as_ptr().add(*at),out,n);}
            *at+=n;*read=n as i32;1
        }
        fn skip(&self,count:i64,skipped:Option<&mut i64>,_callback:Option<&mut ResourceSkipCallback>)->::std::os::raw::c_int {
            let Some(skipped)=skipped else{return 0;};*skipped=0;if count<0{return 0;}let Ok(mut at)=self.cursor.lock()else{return 0;};let n=(count as usize).min(self.bytes.len().saturating_sub(*at));*at+=n;*skipped=n as i64;i32::from(n>0)
        }
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;
    #[test]
    fn favicon_downloads_belong_to_the_requested_icon_and_document() {
        let mut s = Shared::default();
        s.address("https://first.example/");
        let old = s.request_favicon("https://cdn.example/icon.png").unwrap();
        assert!(s.favicon_current(old, "https://cdn.example/icon.png"));
        assert_eq!(s.request_favicon("https://cdn.example/icon.png"), None, "failed downloads are not retried each tick");
        s.address("https://second.example/");
        assert!(!s.favicon_current(old, "https://cdn.example/icon.png"));
        let current = s.request_favicon("https://cdn.example/icon.png").unwrap();
        assert!(s.favicon_current(current, "https://cdn.example/icon.png"));
        assert!(!s.favicon_current(old, "https://cdn.example/icon.png"), "a shared CDN URL cannot revive the previous site's callback");
        s.reset_favicon();
        s.request_favicon("https://cdn.example/icon.png");
        assert!(!s.favicon_current(current, "https://cdn.example/icon.png"), "a reload also replaces the document");
    }

    #[test]
    fn native_icon_reports_follow_document_identity_and_reject_old_addresses() {
        let mut s = Shared::default();
        s.address("https://stream.example/watch");
        let mut icon = crate::webkit::PageIcon { page: s.url.clone(), document: "1".into(), url: "https://cdn.example/icon.png".into() };
        let first = s.native_favicon(&icon).unwrap();
        assert_eq!(s.native_favicon(&icon), None);
        s.address("https://stream.example/watch#details");
        assert_eq!(s.native_favicon(&icon), None, "the old address cannot choose the icon");
        icon.page = s.url.clone();
        assert_eq!(s.native_favicon(&icon), None, "same-document navigation keeps the one request");
        icon.document = "2".into();
        let next = s.native_favicon(&icon).unwrap();
        assert_ne!(first, next);
        assert!(!s.favicon_current(first, &icon.url));
        s.loading = true;
        icon.document = "3".into();
        assert_eq!(s.native_favicon(&icon), None, "wait for the document to settle");
    }

    #[test]
    fn chromium_callbacks_cannot_replace_a_pending_native_destination() {
        let destination = "https://www.primevideo.com/detail/episode";
        let mut s = Shared::default();
        s.navigation(destination);
        s.native_ask = Some((42, destination.into(), std::time::Instant::now()));
        s.address("about:blank");
        s.failed("https://www.primevideo.com/unsupported", true);
        s.navigation("about:blank");
        assert_eq!(s.url, destination);
        assert_eq!(s.requested_url, destination);
        assert!(s.failed_url.is_none());
        assert!(s.loading);
        s.native_ask = None;
        s.navigation("https://example.com/");
        assert_eq!(s.url, "https://example.com/");
    }
    #[test]
    fn late_original_address_cannot_replace_a_committed_failed_redirect() {
        let mut s=Shared::default();
        s.navigation("https://original.test/");
        s.redirect("https://original.test/","https://failed.test/");
        s.failed("https://original.test/",false);
        s.address("https://original.test/");
        assert_eq!(s.url,"https://failed.test/");
        s.failed("https://final.test/",true);
        s.address("https://original.test/");
        assert_eq!(s.url,"https://final.test/");
        s.navigation("https://recovery.test/");
        s.address("https://recovery.test/ok");
        assert_eq!(s.url,"https://recovery.test/ok");
        assert!(s.failed_url.is_none());
    }
    #[test]
    fn pending_and_error_documents_keep_the_requested_address() {
        let mut s=Shared::default();s.address("https://example.com/");
        s.navigation("http://127.0.0.1:1/missing");
        assert_eq!(s.url,"http://127.0.0.1:1/missing");assert!(s.loading);assert_eq!(s.progress,0.0);
        s.address("chrome-error://chromewebdata/");assert_eq!(s.url,"http://127.0.0.1:1/missing");
        s.address("https://example.org/redirected");assert_eq!(s.url,"https://example.org/redirected");
    }
}

#[cfg(test)]
mod browser_failure_tests {
    use super::*;
    use crate::interstitial::Kind;
    use std::time::{Duration, Instant};

    #[test]
    fn a_load_that_came_to_nothing_leaves_the_page_and_no_deadline() {
        let at = Instant::now();
        let mut s = Shared::default();
        s.navigation("https://page.test/");
        s.committed = true;
        s.painted_committed = true;
        s.navigation("https://page.test/nocontent");
        s.navigation_at = Some(at);
        s.aborted("https://page.test/nocontent", "https://page.test/");
        assert_eq!(s.url, "https://page.test/");
        assert!(s.navigation_at.is_none() && s.committed && s.painted_committed);
        s.present(true, at);
        s.check_navigation_deadline(at + Duration::from_secs(60));
        assert!(s.transcript().is_none());
        // A newer load took over: its deadline and address stand.
        s.navigation("https://page.test/next");
        s.aborted("https://page.test/older", "https://page.test/");
        assert_eq!(s.url, "https://page.test/next");
        assert!(s.navigation_at.is_some());
    }

    #[test]
    fn chromiums_own_retry_keeps_the_page_until_a_document_arrives() {
        let url = "http://localhost:5173/";
        let failed = || Some(crate::interstitial::Page::unreachable(url, "ERR_CONNECTION_REFUSED", false));
        let mut s = Shared::default();
        s.navigation(url);
        s.interstitial = failed();
        s.browse(url, false);
        assert!(s.interstitial.is_some(), "the error page reloading itself keeps nus's page");
        s.arrived("chrome-error://chromewebdata/");
        assert!(s.interstitial.is_some());
        s.arrived(url);
        assert!(s.interstitial.is_none(), "the site's own document arrived");
        s.interstitial = failed();
        s.browse(url, true);
        assert!(s.interstitial.is_none(), "a click is a new load");
        s.interstitial = failed();
        s.browse("http://localhost:3000/", false);
        assert!(s.interstitial.is_none(), "somewhere else is a new load");
    }

    #[test]
    fn pages_that_ended_together_and_before_are_named() {
        let base = crate::interstitial::Ended::default();
        let t0 = crate::clock::now();
        record_ending(t0, 9001, "https://site.test/editor");
        record_ending(t0 + Duration::from_millis(300), 9002, "https://site.test/sheet");
        let e = with_neighbors(&base, t0, 9001, "https://site.test/editor");
        assert_eq!(e.shared, ["site.test/sheet"]);
        assert!(e.before.is_empty());
        record_ending(t0 + Duration::from_secs(600), 9001, "https://site.test/editor");
        let later = with_neighbors(&base, t0 + Duration::from_secs(600), 9001, "https://site.test/editor");
        assert!(later.shared.is_empty());
        assert_eq!(later.before.len(), 2, "both earlier ends of this site");
    }

    #[test]
    fn a_load_while_a_stopped_page_is_still_going_waits_for_it_to_go() {
        let mut s = Shared::default();
        let at = Instant::now();
        assert!(!s.hold_until_stopped("https://page.test/"), "nothing stopped: load now");
        s.stopping = Some(at);
        assert!(s.hold_until_stopped("https://page.test/"));
        assert_eq!(s.resume_after_stop(at + Duration::from_millis(500)), None, "the renderer is still going");
        // on_render_process_terminated takes `stopping`: the load goes next.
        assert!(s.stopping.take().is_some());
        assert_eq!(s.resume_after_stop(at + Duration::from_millis(600)).as_deref(), Some("https://page.test/"));
        assert_eq!(s.resume_after_stop(at + Duration::from_millis(700)), None, "once");
    }

    #[test]
    fn a_stopped_renderer_that_never_goes_holds_a_load_only_briefly() {
        let mut s = Shared::default();
        let at = Instant::now();
        s.stopping = Some(at);
        assert!(s.hold_until_stopped("https://first.test/"));
        assert!(s.hold_until_stopped("https://second.test/"));
        assert_eq!(s.resume_after_stop(at + Duration::from_secs(4)), None);
        assert_eq!(s.resume_after_stop(at + Duration::from_secs(5)).as_deref(), Some("https://second.test/"), "the latest address");
        assert_eq!(s.stopping, None);
        assert!(!s.hold_until_stopped("https://third.test/"));
    }

    #[test]
    fn stopping_with_nothing_held_keeps_its_crash_reading_as_yours() {
        let mut s = Shared::default();
        let at = Instant::now();
        s.stopping = Some(at);
        assert_eq!(s.resume_after_stop(at + Duration::from_secs(60)), None);
        assert_eq!(s.stopping, Some(at));
    }

    #[test]
    fn silent_navigation_gets_a_native_timeout_and_retry_resets_it() {
        let mut s = Shared::default();
        s.navigation("https://silent.test/");
        let at = Instant::now();
        s.navigation_at = Some(at);
        s.present(true, at);
        s.check_navigation_deadline(at + Duration::from_secs(29));
        assert!(s.transcript().is_none());
        // Said, never stopped: the load goes on, and can still arrive.
        s.check_navigation_deadline(at + Duration::from_secs(30));
        assert_eq!(s.transcript().unwrap().kind, Kind::Slow);
        assert!(s.loading && s.interstitial.is_none());
        assert_eq!(s.transcript().unwrap().default_act().unwrap().verb, "wait");
        assert!(s.transcript().unwrap().acts.iter().any(|a| a.verb == "retry"));
        s.navigation("https://working.test/");
        assert!(s.transcript().is_none());
        assert!(s.loading && s.navigation_at.is_some());
        assert!(!s.committed && !s.painted_committed);
    }

    #[test]
    fn missing_pixels_differ_from_slow_subresources() {
        let at = Instant::now();
        let mut s = Shared { url: "https://paint.test/".into(), committed: true,
            navigation_at: Some(at), ..Default::default() };
        s.present(true, at);
        s.check_navigation_deadline(at + Duration::from_secs(31));
        assert_eq!(s.transcript().unwrap().kind, Kind::Crash);
        assert!(s.transcript().unwrap().body.contains("no frame was displayed"));
        s.navigation("https://paint.test/");
        s.navigation_at = Some(at);
        s.committed = true;
        s.painted_committed = true;
        s.check_navigation_deadline(at + Duration::from_secs(120));
        assert!(s.loading && s.transcript().is_none());
    }

    #[test]
    fn background_commit_gets_its_first_frame_after_activation() {
        let at = Instant::now();
        let back = at + Duration::from_secs(90);
        for previously_visible in [false, true] {
            let mut s = Shared { committed: true, navigation_at: Some(at), opened_at: Some(at),
                ..Default::default() };
            if previously_visible { assert!(s.present(true, at)); }
            assert!(!s.present(false, at + Duration::from_secs(1)));
            s.check_navigation_deadline(back);
            assert!(s.transcript().is_none());
            assert!(s.present(true, back), "request a view paint once on activation");
            assert!(!s.present(true, back + Duration::from_millis(50)));
            s.check_navigation_deadline(back + Duration::from_secs(29));
            assert!(s.transcript().is_none());
            assert_eq!(s.navigation_at, Some(at), "preserve the actual network timing");
            s.view_painted();
            s.check_navigation_deadline(back + Duration::from_secs(60));
            assert!(s.painted_committed && s.transcript().is_none());
        }
    }

    #[test]
    fn commit_after_a_slow_response_gets_a_separate_paint_budget() {
        let at = Instant::now();
        let commit = at + Duration::from_secs(29);
        let mut s = Shared { navigation_at: Some(at), opened_at: Some(commit),
            committed: true, loading: true, ..Default::default() };
        s.present(true, at);
        s.check_navigation_deadline(commit + Duration::from_secs(1));
        assert!(s.transcript().is_none());
        s.check_navigation_deadline(commit + Duration::from_secs(30));
        assert_eq!(s.transcript().unwrap().kind, Kind::Crash);
        assert!(s.loading, "waiting for pixels must not stop a live load");
        s.view_painted();
        assert!(s.painted_committed && s.transcript().is_none());
    }

    #[test]
    fn only_the_transient_frame_error_can_be_dismissed_by_a_paint() {
        let at = Instant::now();
        let url = "https://paint.test/";
        for kind in [Kind::Crash, Kind::Cert, Kind::Unreachable] {
            let mut s = Shared { navigation_at: Some(at), committed: true,
                overlay: Some(crate::interstitial::Page::sleep(url, Duration::from_secs(90), true)),
                ..Default::default() };
            s.present(true, at);
            s.check_navigation_deadline(at + Duration::from_secs(30));
            assert!(s.missing_frame.is_some() && s.overlay.is_none());
            s.interstitial = Some(crate::interstitial::Page::sample(kind));
            s.view_painted();
            assert_eq!(s.transcript().unwrap().kind, kind);
        }
        for kind in [Kind::Sleep, Kind::Dialog] {
            let mut s = Shared { navigation_at: Some(at), committed: true,
                overlay: Some(crate::interstitial::Page::sample(kind)), ..Default::default() };
            s.present(true, at);
            s.check_navigation_deadline(at + Duration::from_secs(30));
            assert_eq!(s.transcript().unwrap().kind, kind);
            assert!(s.interstitial.is_none());
        }
    }

    #[test]
    fn resuming_the_event_loop_restarts_the_paint_and_ping_budgets() {
        let at = Instant::now();
        let back = at + Duration::from_secs(90);
        let mut s = Shared { navigation_at: Some(at), committed: true, ..Default::default() };
        s.present(true, at);
        s.ping = Some((123, at));
        assert!(s.present(true, back));
        assert_eq!(s.ping, Some((123, back)));
        s.check_navigation_deadline(back);
        assert!(s.transcript().is_none());
    }

    #[test]
    fn downloads_and_suspended_pages_are_not_navigation_timeouts() {
        for suspended in [false, true] {
            let at = Instant::now();
            let mut s = Shared { suspended, download_waiting: !suspended,
                navigation_at: Some(at), ..Default::default() };
            s.present(true, at);
            s.check_navigation_deadline(at + Duration::from_secs(120));
            assert!(s.transcript().is_none());
        }
    }

    #[test]
    fn failed_creation_keeps_an_operable_native_page_without_a_browser() {
        let shared = StdRc::new(RefCell::new(Shared::default()));
        let tab = BrowserTab::unavailable("https://start.test/", shared, "Sandbox unavailable");
        assert!(tab.browser.is_none());
        assert_eq!(tab.shared.borrow().transcript().unwrap().body, "Sandbox unavailable");
        tab.reload();
        assert_eq!(tab.tend_interstitial(), vec!["retry"]);
    }

    #[test]
    fn software_frames_validate_dimensions_and_byte_count() {
        assert_eq!(software_frame_size(3, 2, 4096), Some((3, 2, 24)));
        for (w, h) in [(0, 1), (1, 0), (-1, 10), (4097, 2), (2, 4097)] {
            assert_eq!(software_frame_size(w, h, 4096), None);
        }
    }
}
