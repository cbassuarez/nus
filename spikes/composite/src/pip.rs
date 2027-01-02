//! Picture-in-picture: our own always-on-top window showing a tab's texture
//! cropped to its video, with eased moves/resizes and transport that acts
//! on the element through the DevTools channel.
//!
//! A page WebKit shows for its protected video (webkit.rs) has no texture
//! to lend — the DRM won't have it — so its view comes into the window
//! instead, under the same controls, which reach its video through
//! WebKit's own script: the window, the keys, the policies and the
//! transport are the same for both.
//!
//! The controls sit **over the picture**, the shape every other browser
//! uses, so nobody has to learn ours: a scrim, the tab's name and the way
//! back at the top, the transport in the middle, the scrubber along the
//! foot. They come up while the pointer is on the window (and stay up
//! while the video is paused, so a stopped window says how to start it)
//! and fade a beat after it leaves. Every one of them has a key too, and
//! the keys work whether or not the controls are showing.
//!
//! Two furnishings are named and can be turned off (BROWSER · PICTURE IN
//! PICTURE): **the band**, the signal stripe along the top that says the
//! window is ours and gives you somewhere to take hold, on by default;
//! and the **progress rule**, a hairline of played time along the foot
//! that is there whether or not the controls are, off by default — the
//! scrubber already tells you, and a window at rest should be a picture.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nus_render::theme::metric as m;
use nus_render::{Rect, Scene, Target};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::Window;

use crate::app::App;
use crate::browser::{Shared, SharedRef, Video};

#[path="pip_geometry.rs"] mod geometry;
#[path="pip_native.rs"] pub(crate) mod native;

// Swept skip marks: the value sits below the arrowhead, with its baseline
// at y=20 alongside the opposite tail. The two marks are exact mirrors.
const SKIP_BACK: (&str, &str) = ("pip-swept-back", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M20 20v-7a4 4 0 0 0-4-4H4M9 14 4 9l5-5"/></svg>"#);
const SKIP_FORWARD: (&str, &str) = ("pip-swept-forward", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20v-7a4 4 0 0 1 4-4h12M15 14l5-5-5-5"/></svg>"#);

/// Logical-pixel rectangle on the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Tab indices, ids and split sides can all change when a pane moves. Keep
/// the document's identity without keeping its browser or GPU surface alive.
pub(crate) struct PipSource {
    page: Weak<RefCell<Shared>>,
    opened_at: Option<Instant>,
    native: bool,
    native_document: Option<String>,
}

/// Keep the document (not a moving tab index) while WebKit animates its view
/// out of a fullscreen window. Only an app departure should discard the Space.
pub(crate) struct PipRequest {
    source: PipSource,
    trigger: PipTrigger,
    waiting_since: Option<Instant>,
}

#[derive(Clone, Copy)]
pub(crate) struct ReadyPip {
    pub tab: usize,
    pub right: bool,
    pub exit_fullscreen: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PipTrigger {
    Manual,
    LeaveTab,
    LeaveApp { fullscreen: bool },
}

impl PipTrigger {
    fn applies(self, policy: &crate::pip_policy::Policy, source_active: bool, regained_focus: bool) -> bool {
        match self {
            Self::Manual => true,
            Self::LeaveTab => policy.leave_tab && !source_active,
            Self::LeaveApp { .. } => policy.leave_app && source_active && !regained_focus,
        }
    }
}

impl PipRequest {
    fn locate(&self, app: &App, regained_focus: bool) -> Option<(usize, bool)> {
        let at = self.source.locate(app)?;
        self.trigger.applies(&app.behavior.pip_policy, at.0 == app.active, regained_focus).then_some(at)
    }
}

fn eligible_video(v: &Video, fullscreen: bool) -> bool {
    !v.paused && !v.ended && (v.audible || fullscreen)
}

impl PipSource {
    fn new(page: &SharedRef) -> Self {
        let s = page.borrow();
        Self {
            page: Rc::downgrade(page),
            opened_at: s.opened_at,
            native: s.native.is_some(),
            native_document: s.native_media_document.clone(),
        }
    }

    fn current(&self) -> Option<SharedRef> {
        let page = self.page.upgrade()?;
        let same = {
            let s = page.borrow();
            // A pending navigation clears opened_at. Only a new commit
            // replaces the document. WebKit's backing CEF page is blank.
            match (self.native, s.native.is_some()) {
                (true, true) => self.native_document.as_ref().zip(s.native_media_document.as_ref())
                    .is_none_or(|(was, now)| was == now),
                (false, false) => !s.gone && !s.letting_go && s.ended.is_none()
                    && (s.opened_at.is_none() || s.opened_at == self.opened_at),
                _ => false,
            }
        };
        same.then_some(page)
    }

    pub(crate) fn locate(&self, app: &App) -> Option<(usize, bool)> {
        let page = self.current()?;
        (0..app.tabs.len()).find_map(|tab| {
            [false, true].into_iter().find(|&right| {
                app.web_tab(tab, right).is_some_and(|t| Rc::ptr_eq(&t.shared, &page))
            }).map(|right| (tab, right))
        })
    }
}

/// The same viewport intersection determines both liveness and sampled pixels.
fn visible_crop(v: &Video) -> Option<[f32; 4]> {
    if ![v.x, v.y, v.w, v.h, v.vw, v.vh].into_iter().all(f32::is_finite) { return None; }
    let x = v.x.max(0.0);
    let y = v.y.max(0.0);
    let w = (v.x + v.w).min(v.vw) - x;
    let h = (v.y + v.h).min(v.vh) - y;
    (w > 0.0 && h > 0.0).then_some([x, y, w, h])
}

fn source_expired(missing_since: &mut Option<Instant>, visible: bool, now: Instant) -> bool {
    if visible {
        *missing_since = None;
        return false;
    }
    now.saturating_duration_since(*missing_since.get_or_insert(now)) >= Duration::from_millis(900)
}

pub struct Pip {
    pub window: Arc<Window>,
    pub target: Target,
    pub scene: Scene,
    pub(crate) source: PipSource,
    missing_since: Option<Instant>,
    /// Cached location for rendering, refreshed from the source.
    pub tab: usize,
    pub tab_id: u64,
    pub right: bool,
    pub focused: bool,
    pub cur: LRect,
    /// Authoritative stream ratio; native pixel rounding must not change it.
    pub aspect: f64,
    pub last_frame: Instant,
    pub opening: Option<Instant>,
    pub first_frame_ms: Option<f64>,
    pub dragging: bool,
    /// Left button is down (a drag starts once the cursor moves).
    pub pressed: bool,
    /// Desktop work area (logical) for snapping.
    pub area: LRect,
    /// The pointer inside this window, in the scene's own pixels.
    pub pos: (f32, f32),
    /// The pointer is over the window.
    pub inside: bool,
    /// When it left, for the fade out.
    pub left_at: Option<Instant>,
    /// The controls as last drawn: where each one is.
    pub hits: Vec<(Rect, Hit)>,
    /// What the press landed on, so a press on a control never drags the
    /// window out from under it.
    pub press_hit: Option<Hit>,
    /// Dragging the scrubber.
    pub scrubbing: bool,
    pub key_focus: Option<Hit>,
    pub mods: winit::keyboard::ModifiersState,
    track: Option<Rect>,
    gesture: Option<(LRect, (f64, f64), (i8, i8))>,
    press_origin: (f64, f64),
    area_checked: Instant,
}

/// One control on the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Play or pause, whichever it is not.
    Play,
    /// Ten seconds back, ten on.
    Back,
    Forward,
    Mute,
    /// Back to the tab it came from.
    ToTab,
    Close,
    Smaller,
    Larger,
    /// Pin it over this tab's shell instead (pip_dock.rs).
    Dock,
    /// The scrubber: seek to where it was pressed, and follow the drag.
    Track,
}

/// Expanded touch targets may overlap. Prefer the nearest control's center
/// instead of letting the first item steal the neighboring control's edge.
fn control_at(hits: &[(Rect, Hit)], x: f32, y: f32) -> Option<Hit> {
    hits.iter().filter(|(r, _)| r.contains(x, y)).min_by(|(a, _), (b, _)| {
        let distance = |r: &Rect| (x - r.x - r.w * 0.5).powi(2) + (y - r.y - r.h * 0.5).powi(2);
        distance(a).total_cmp(&distance(b))
    }).map(|(_, hit)| *hit)
}

fn toggles_playback(key: &WKey) -> bool {
    match key {
        WKey::Named(NamedKey::Space) => true,
        WKey::Character(c) => c.eq_ignore_ascii_case("k") || c.eq_ignore_ascii_case("m"),
        _ => false,
    }
}

fn control_order(hits: &[(Rect, Hit)]) -> Vec<Hit> {
    [Hit::Play, Hit::Back, Hit::Forward, Hit::Mute, Hit::Track, Hit::Smaller,
        Hit::Larger, Hit::Dock, Hit::ToTab, Hit::Close].into_iter()
        .filter(|hit| hits.iter().any(|(_, drawn)| drawn == hit)).collect()
}

/// How long the controls stay up after the pointer leaves, and how long
/// they take to go.
const LINGER: Duration = Duration::from_millis(1200);
const FADE: Duration = Duration::from_millis(220);

const MARGIN: f64 = 24.0;

/// Seconds as a player writes them: m:ss, or h:mm:ss past the hour.
fn clock(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "--:--".into();
    }
    let s = secs as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}


impl Pip {
    fn new(window: Arc<Window>, target: Target, source: PipSource, tab: usize, right: bool, area: LRect, start: LRect) -> Pip {
        Pip {
            window,
            target,
            scene: Scene::new(),
            source,
            missing_since: None,
            tab,
            tab_id: 0,
            right,
            focused: false,
            cur: start,
            aspect: start.w / start.h,
            last_frame: crate::clock::now() - Duration::from_millis(17),
            opening: Some(Instant::now()),
            first_frame_ms: None,
            dragging: false,
            pressed: false,
            area,
            pos: (0.0, 0.0),
            inside: false,
            left_at: Some(crate::clock::now()),
            hits: Vec::new(),
            press_hit: None,
            scrubbing: false,
            key_focus: None,
            mods: winit::keyboard::ModifiersState::empty(),
            track: None,
            gesture: None,
            press_origin: (0.0, 0.0),
            area_checked: crate::clock::now(),
        }
    }

    /// How present the controls are: all the way while the pointer is on
    /// the window or the video is stopped, then a beat, then gone.
    pub fn controls_alpha(&self, paused: bool, reduced: bool) -> f32 {
        if self.inside || self.dragging || self.scrubbing || self.key_focus.is_some() || paused {
            return 1.0;
        }
        let Some(left) = self.left_at else { return 0.0 };
        let since = crate::clock::since(left);
        if since < LINGER {
            return 1.0;
        }
        if reduced {
            return 0.0;
        }
        let t = (since - LINGER).as_secs_f32() / FADE.as_secs_f32();
        (1.0 - t).clamp(0.0, 1.0)
    }

    /// The control under `pos`, if any.
    pub fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        control_at(&self.hits, x, y)
    }

    /// Where along the scrubber `x` falls, 0..1.
    pub fn track_fraction(&self, x: f32) -> f32 {
        let Some(r) = self.track else { return 0.0 };
        ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0)
    }

    /// Where a `w`×`h` window should land: the nearest corner to `near`.
    pub fn snap_target(&self, w: f64, h: f64, near: (f64, f64)) -> LRect {
        let a = self.area;
        let left = a.x + MARGIN;
        let right = a.x + a.w - w - MARGIN;
        let top = a.y + MARGIN;
        let bottom = a.y + a.h - h - MARGIN;
        let x = if near.0 < a.x + a.w / 2.0 { left } else { right };
        let y = if near.1 < a.y + a.h / 2.0 { top } else { bottom };
        geometry::fit(LRect { x, y, w, h }, a, MARGIN)
    }

    fn apply_rect(&mut self, rect: LRect) {
        let rect=geometry::fit(LRect{h:rect.w/self.aspect,..rect},self.area,16.0);
        let old=self.cur;
        self.cur=rect;
        if (old.x-rect.x).abs()>=0.25 || (old.y-rect.y).abs()>=0.25 {
            self.window.set_outer_position(LogicalPosition::new(rect.x,rect.y));
        }
        if (old.w-rect.w).abs()>=0.25 || (old.h-rect.h).abs()>=0.25 {
            let _=self.window.request_inner_size(LogicalSize::new(rect.w,rect.h));
        }
        self.window.request_redraw();
    }

    fn constrain_native_size(&mut self, w: u32, h: u32) {
        if self.pressed || w==0 || h==0 {return;}
        let scale=self.window.scale_factor();
        let (width,height)=(w as f64/scale,h as f64/scale);
        // Both dimensions round independently to physical pixels. Keep
        // exact logical geometry without chasing subpixel differences.
        if (w as f64-h as f64*self.aspect).abs()>(1.0+self.aspect)*0.5+0.01
            || (self.cur.w*scale-w as f64).abs()>1.0 || (self.cur.h*scale-h as f64).abs()>1.0 {
            let corrected=geometry::native_resize(self.cur,width,height,self.aspect,self.area);
            self.cur.w=width;self.cur.h=height;
            self.apply_rect(corrected);
        }
    }

    fn edge_at(&self,x:f32,y:f32)->(i8,i8) {
        let s=self.window.scale_factor()as f32;let d=7.0*s;
        let (w,h)=(self.target.size.0 as f32,self.target.size.1 as f32);
        (if x<d {-1} else if x>w-d {1}else{0},if y<d {-1}else if y>h-d {1}else{0})
    }


}

impl App {
    /// Resolve again before rendering or routing an event. A pane can be
    /// between tabs mid-move, and player layout can vanish for a few reports.
    pub(crate) fn refresh_pip_source(&mut self) -> Option<(usize, bool)> {
        let p = self.pip.as_ref()?;
        let at = p.source.locate(self);
        if at.is_none() && p.source.current().is_none() {
            self.retire_pip();
            return None;
        }
        let visible = at.and_then(|(tab, right)| self.pane_video(tab, right))
            .is_some_and(|v| p.source.native || visible_crop(&v).is_some());
        let p = self.pip.as_mut()?;
        if source_expired(&mut p.missing_since, visible, crate::clock::now()) {
            self.retire_pip();
            return None;
        }
        let (tab, right) = at?;
        p.tab = tab;
        p.tab_id = self.tabs[tab].id;
        p.right = right;
        Some((tab, right))
    }

    /// Reconcile the source and wait for a genuine departure before auto-opening.
    pub(crate) fn tend_pip_focus(&mut self) {
        self.refresh_pip_source();
        self.mark_pip_source();
        let minimized=self.window.is_minimized().unwrap_or(false);
        if self.pip_was_minimized && !minimized && self.behavior.pip_policy.restore_window {self.close_pip();}
        if !self.pip_was_minimized && minimized && self.behavior.pip_policy.leave_app {
            self.pip_away_pending=Some(crate::clock::now());
        }
        self.pip_was_minimized=minimized;
        // A fullscreen WKWebView owns a separate key window. winit saw the
        // blur when WebKit took over and sees no second blur on Cmd-Tab.
        #[cfg(target_os = "macos")]
        {
            let fullscreen = self.window_focused && (self.fullscreen || self.is_page_fullscreen())
                || [false, true].into_iter().any(|right| {
                    self.web_tab(self.active, right).is_some_and(|t| {
                        t.shared.borrow().native.as_ref().is_some_and(|n| n.owns_fullscreen_key_window())
                    })
                });
            let active = fullscreen && native::app_active();
            if self.pip_fullscreen_active && !active && self.behavior.pip_policy.leave_app {
                self.pip_away_pending.get_or_insert_with(crate::clock::now);
            }
            self.pip_fullscreen_active = active;
        }
        let Some(since)=self.pip_away_pending else{return;};
        let elapsed=crate::clock::since(since).as_secs_f32();
        // Focus moves through native child windows too. Let it settle, and let
        // a late media report arrive after Alt-Tab before giving up.
        if elapsed<0.18{return;}
        let child_focused=self.pip.as_ref().is_some_and(|p|p.window.has_focus())
            ||self.hatch.as_ref().is_some_and(|p|p.window.has_focus())
            ||self.little.as_ref().is_some_and(|p|p.window.has_focus())
            ||self.menu_drawer.window.as_ref().is_some_and(|p|p.window.has_focus());
        if !self.behavior.pip_policy.leave_app || child_focused || self.pip.is_some() || self.pip_request.is_some() {
            self.pip_away_pending=None;return;
        }
        let departed = minimized || native::left_app(self.window_focused);
        self.resolve_pip_departure(departed, elapsed);
    }

    fn resolve_pip_departure(&mut self, departed: bool, elapsed: f32) {
        let fullscreen = self.fullscreen || self.fullscreen_side(self.active).is_some();
        if !departed {
            // The destination can be unknown until the Spaces slide finishes.
            // A timeout only cancels the attempt. It never counts as a switch.
            if !fullscreen || elapsed >= 1.5 { self.pip_away_pending = None; }
            return;
        }
        if let Some(right) = self.playing_video(self.active) {
            self.queue_pip(self.active, right, PipTrigger::LeaveApp { fullscreen });
            self.pip_away_pending = None;
        } else if elapsed >= 3.0 { self.pip_away_pending = None; }
    }

    /// Background replay supplies the OS decision without activating a real
    /// window or switching Spaces. All media and fullscreen state is live.
    pub(crate) fn check_fullscreen_departure(&mut self, departed: bool) {
        assert!(crate::background_check::enabled() && self.is_page_fullscreen());
        assert!(self.pip_request.is_none() && self.pip.is_none());
        self.pip_away_pending = Some(crate::clock::now());
        self.resolve_pip_departure(false, 0.2);
        assert!(self.pip_away_pending.is_some() && self.pip_request.is_none());
        self.resolve_pip_departure(departed, if departed { 0.55 } else { 1.6 });
        assert!(self.pip_away_pending.is_none());
        assert_eq!(self.pip_request.is_some(), departed);
    }

    /// WebKit's pages (webkit.rs): what their trackers say, and a page that
    /// asked for picture in picture gets nus's; then the PiP source's page
    /// into the window and every other one home. Every tick, so each way
    /// PiP ends — closed, returned, replaced, its tab gone — brings the
    /// page back.
    fn tend_webkit(&mut self) -> Option<(usize, bool)> {
        let mut asked = None;
        for (k, tab) in self.tabs.iter().enumerate() {
            for (right, p) in std::iter::once((false, &tab.left)).chain(tab.right.as_ref().map(|p| (true, p))) {
                if let crate::app::Pane::Web(w) = p {
                    if w.tab.tend_native_media() {
                        asked = Some((k, right));
                    }
                }
            }
        }
        if let Some((tab, right)) = asked {
            self.request_pip(tab, right);
        }
        let at = self.refresh_pip_source();
        let target = at.and(self.pip.as_ref()).map(|p| (p.tab_id, p.right, p.window.clone()));
        self.place_webkit_pip(target);
        at
    }

    /// The WebKit page of (tab id, right pane) into `target`'s window, any
    /// other WebKit page back to its pane. A page that can't come (WebKit's
    /// own fullscreen has it) closes the window rather than leave it empty.
    fn place_webkit_pip(&mut self, target: Option<(u64, bool, Arc<Window>)>) {
        let (mut moved, mut refused) = (false, false);
        for tab in &self.tabs {
            for (right, p) in std::iter::once((false, &tab.left)).chain(tab.right.as_ref().map(|p| (true, p))) {
                let crate::app::Pane::Web(w) = p else { continue };
                let s = w.tab.shared.borrow();
                let Some(n) = &s.native else { continue };
                match &target {
                    Some((id, r, window)) if *id == tab.id && *r == right => {
                        if !n.in_pip() {
                            if n.enter_pip(window) {
                                moved = true;
                            } else {
                                refused = true;
                            }
                        }
                        n.fit_pip();
                    }
                    _ if n.in_pip() => {
                        n.leave_pip();
                        moved = true;
                    }
                    _ => {}
                }
            }
        }
        if refused {
            tracing::info!("WebKit's page can't come into picture in picture; closing it");
            self.pip = None;
            self.mark_pip_source();
        }
        if moved {
            self.dirty = true;
        }
    }

    /// Whether the PiP source is a page WebKit shows (webkit.rs).
    fn pip_native(&self) -> bool {
        self.pip.as_ref().and_then(|p| self.web_tab(p.tab, p.right)).is_some_and(|t| t.shared.borrow().native.is_some())
    }

    pub fn request_pip(&mut self, tab: usize, right: bool) {
        self.queue_pip(tab, right, PipTrigger::Manual);
    }

    pub(crate) fn request_tab_departure_pip(&mut self, tab: usize, right: bool) {
        self.queue_pip(tab, right, PipTrigger::LeaveTab);
    }

    fn queue_pip(&mut self, tab: usize, right: bool, trigger: PipTrigger) {
        if self.pip_request.is_none() || trigger == PipTrigger::Manual {
            self.pip_request = self.web_tab(tab, right).filter(|t| t.video().is_some())
                .map(|t| PipRequest {
                    source: PipSource::new(&t.shared), trigger, waiting_since: None,
                });
        }
    }

    /// Reclaiming the main window after a WebKit fullscreen exit isn't a
    /// return to the old tab. Keep its independent leave-tab request alive.
    pub(crate) fn cancel_departure_on_focus(&mut self) {
        self.pip_away_pending = None;
        if self.pip_request.as_ref().is_some_and(|r| r.locate(self, true).is_none()) {
            self.pip_request = None;
        }
        if self.behavior.pip_policy.focus_app { self.retire_pip(); }
    }

    /// Never transfer a view while WebKit still owns it in another window.
    /// Recheck the source, policy and playback after that asynchronous exit.
    pub(crate) fn take_ready_pip(&mut self) -> Option<ReadyPip> {
        let mut request = self.pip_request.take()?;
        #[cfg(target_os = "macos")]
        let regained_focus = request.waiting_since.is_some() && native::app_active()
            && !self.window.is_minimized().unwrap_or(false);
        #[cfg(not(target_os = "macos"))]
        let regained_focus = false;
        let (tab, right) = request.locate(self, regained_focus)?;
        if request.waiting_since.is_some_and(|start| crate::clock::since(start) >= Duration::from_secs(3)) {
            return None;
        }
        let ready = {
            let shared = self.web_tab(tab, right)?.shared.borrow();
            shared.native.as_ref().is_none_or(|n| {
                if n.ready_for_pip() { return true; }
                // Tab changes already ended the presentation in activate_impl.
                if request.waiting_since.is_none() && request.trigger != PipTrigger::LeaveTab {
                    n.leave_fullscreen();
                }
                false
            })
        };
        let video = self.pane_video(tab, right);
        if !ready || (request.waiting_since.is_some() && video.is_none()) {
            request.waiting_since.get_or_insert_with(crate::clock::now);
            self.pip_request = Some(request);
            return None;
        }
        let video = video?;
        if request.trigger != PipTrigger::Manual && (video.paused || video.ended) { return None; }
        let exit_fullscreen = matches!(request.trigger, PipTrigger::LeaveApp { fullscreen: true });
        Some(ReadyPip { tab, right, exit_fullscreen })
    }

    /// Keep the native window and GPU surface warm when changing the source.
    pub fn retarget_pip(&mut self, tab: usize, right: bool) -> bool {
        let started=Instant::now();
        let Some(t) = self.web_tab(tab, right) else { return false };
        let source = PipSource::new(&t.shared);
        let Some(p)=self.pip.as_mut() else {return false;};
        p.source = source;
        p.missing_since = None;
        p.opening=Some(started);p.first_frame_ms=None;
        p.tab=tab; p.tab_id=self.tabs[tab].id; p.right=right;
        p.track=None; p.hits.clear(); p.key_focus=None; p.scrubbing=false;
        p.pressed=false; p.dragging=false; p.gesture=None; p.press_hit=None;
        p.left_at=Some(crate::clock::now());
        p.last_frame=crate::clock::now()-Duration::from_millis(17);
        self.mark_pip_source();
        if let Some(t)=self.web_tab(tab,right) {t.prepare_pip();}
        self.pip_frame();
        true
    }

    /// Called by the host with the freshly created window.
    pub fn attach_pip(&mut self, window: Arc<Window>, tab: usize, right: bool, previous: Option<LRect>) {
        let started=Instant::now();
        let Some(t) = self.web_tab(tab, right) else {window.set_visible(false);return;};
        let source = PipSource::new(&t.shared);
        native::configure(&window);
        let area=native::work_area(&self.window);
        let aspect = self.pane_video(tab, right).and_then(|v| geometry::stream_aspect(v.video_width,v.video_height)).unwrap_or(16.0 / 9.0);
        let w = 480.0;
        let h = w / aspect;
        let start=previous.unwrap_or(LRect{x:area.x+area.w-w-MARGIN,y:area.y+area.h-h-MARGIN,w,h});
        let to=geometry::with_aspect(start,aspect,area);
        window.set_outer_position(LogicalPosition::new(to.x,to.y));
        let _=window.request_inner_size(LogicalSize::new(to.w,to.h));
        let Ok(target)=self.gpu.target(window.clone()) else {window.set_visible(false);return;};
        let mut pip=Pip::new(window,target,source,tab,right,area,to);
        pip.opening=Some(started);
        pip.tab_id=self.tabs[tab].id;
        self.pip=Some(pip);
        self.mark_pip_source();
        if let Some(t)=self.web_tab(tab,right) {t.prepare_pip();}
        self.pip_frame();
        if let Some(p)=&self.pip {native::show(&p.window);}
    }

    /// Mark which page the picture comes from (and only that one).
    pub(crate) fn mark_pip_source(&mut self) {
        let source = self.pip.as_ref().map(|p| p.source.page.as_ptr());
        for t in &self.tabs {
            for pane in std::iter::once(&t.left).chain(t.right.as_ref()) {
                if let crate::app::Pane::Web(w) = pane {
                    let mine = source == Some(Rc::as_ptr(&w.tab.shared));
                    let Ok(mut s) = w.tab.shared.try_borrow_mut() else { continue };
                    if s.pip_source == mine { continue; }
                    s.pip_source = mine;
                    drop(s);
                    // Release the old player in its own world before another
                    // frame can win the page's ordinary media selection.
                    w.tab.media(if mine { "__nus.pin(true)" } else { "__nus.pin(false)" });
                    if !mine { w.tab.shared.borrow_mut().refresh_media(); }
                    self.dirty = true;
                }
            }
        }
    }

    pub fn close_pip(&mut self) {
        self.pip_away_pending = None;
        self.pip_request = None;
        self.retire_pip();
    }

    fn retire_pip(&mut self) {
        self.place_webkit_pip(None);
        self.pip = None;
        self.mark_pip_source();
    }

    pub(crate) fn pane_video(&self, tab: usize, right: bool) -> Option<Video> {
        self.web_tab(tab, right).and_then(|t| t.video())
    }

    fn web_tab(&self, tab: usize, right: bool) -> Option<&crate::browser::BrowserTab> {
        let t = self.tabs.get(tab)?;
        let pane = if right { t.right.as_ref()? } else { &t.left };
        match pane {
            crate::app::Pane::Web(w) => Some(&w.tab),
            _ => None,
        }
    }

    fn fullscreen_side(&self, tab: usize) -> Option<bool> {
        if tab == self.active && self.is_page_fullscreen() {
            return Some(self.tabs.get(tab)?.focus_right);
        }
        [false, true].into_iter().find(|&right| {
            self.web_tab(tab, right).is_some_and(|t| {
                t.shared.borrow().native.as_ref().is_some_and(|n| n.fullscreen())
            })
        })
    }

    /// Muted previews stay put. Explicit element fullscreen identifies the
    /// player even when muted and excludes the hidden half of a split.
    pub fn playing_video(&self, tab: usize) -> Option<bool> {
        let focused = self.tabs.get(tab)?.focus_right;
        let owner = self.fullscreen_side(tab);
        for right in [focused, !focused] {
            if owner.is_some_and(|side| side != right) { continue; }
            if let Some(v) = self.pane_video(tab, right) {
                if eligible_video(&v, owner.is_some()) {
                    return Some(right);
                }
            }
        }
        None
    }

    /// Per-frame: draw the cropped video, ease the window, retire PiP when
    /// the tab is gone.
    pub fn pip_frame(&mut self) {
        let Some((tab, right)) = self.tend_webkit() else { return };
        let Some(pip) = self.pip.as_mut() else { return };
        // Native resize callbacks can be coalesced (or omitted during a
        // programmatic change). Render against the actual drawable size.
        let size=pip.window.inner_size();
        pip.constrain_native_size(size.width,size.height);
        let size=pip.window.inner_size();
        if size.width>0 && size.height>0 && (size.width,size.height)!=pip.target.size {pip.target.resize(&self.gpu.device,size.width,size.height);}
        if crate::clock::since(pip.area_checked)>Duration::from_millis(350) {
            pip.area_checked=crate::clock::now();
            let area=native::work_area(&pip.window);
            if area!=pip.area {pip.area=area;pip.apply_rect(geometry::fit(pip.cur,area,16.0));}
        }
        if crate::clock::since(pip.last_frame) < Duration::from_millis(16) {
            return;
        }
        pip.last_frame = crate::clock::now();
        let Some(t) = self.web_tab(tab, right) else { return };
        // WebKit's page is in the window itself, under the drawing: there is
        // no picture to draw for it, only the controls over it.
        let native = t.shared.borrow().native.is_some();
        let bind = if native { None } else { t.shared.borrow().bind.clone() };
        let video = t.video();
        let pip = self.pip.as_mut().unwrap();
        if let Some(aspect)=video.as_ref().and_then(|v|geometry::stream_aspect(v.video_width,v.video_height)) {
            if (aspect-pip.aspect).abs()>f64::EPSILON*aspect {
                pip.aspect=aspect;
                // A resize begun for the old source must not restore its ratio.
                pip.gesture=None;pip.pressed=false;pip.dragging=false;
                pip.apply_rect(geometry::with_aspect(pip.cur,aspect,pip.area));
                let size=pip.window.inner_size();
                if size.width>0 && size.height>0 {pip.target.resize(&self.gpu.device,size.width,size.height);}
            }
        }
        let theme = self.theme.clone();
        let scale = pip.window.scale_factor() as f32;
        let (w, h) = (pip.target.size.0 as f32, pip.target.size.1 as f32);
        // The scene comes out while we draw, so the whole of App is free
        // to be asked for fonts, metrics and the theme.
        let mut scene = std::mem::replace(&mut pip.scene, Scene::new());
        scene.clear();
        scene.layer(None);
        let band = if self.behavior.pip_band { (4.0 * scale).round() } else { 0.0 };
        // Decorations overlay the stream; subtracting the band would squeeze it.
        let picture = Rect::new(0.0, 0.0, w, h);
        let picture_ready=video.as_ref().is_some_and(|v| native || bind.is_some() && visible_crop(v).is_some());
        if let (Some(bind), Some(v)) = (bind, video.clone()) {
            scene.rect(picture,[0.0,0.0,0.0,1.0]);
            // Missing page pixels (object-fit:cover or an offscreen edge)
            // remain blank in their original position, never stretched.
            if let Some([x, y, cw, ch]) = visible_crop(&v) {
                let [dx,dy,dw,dh]=v.picture;
                let dest=Rect::new((dx+(x-v.x)/v.w*dw)*w,(dy+(y-v.y)/v.h*dh)*h,cw/v.w*dw*w,ch/v.h*dh*h);
                scene.texture_uv(dest,[x/v.vw,y/v.vh,(x+cw)/v.vw,(y+ch)/v.vh],bind,None);
            }
            scene.layer(None);
        }
        // The progress rule: played time along the foot, there
        // whether or not the controls are. Off by default.
        if let Some(v) = video.as_ref().filter(|v| self.behavior.pip_progress && v.dur > 0.0) {
            let p = (v.t / v.dur).clamp(0.0, 1.0) as f32;
            let t = (2.0 * scale).round();
            scene.rect(Rect::new(0.0, h - t, w * p, t), self.surface.signal);
        }
        // The controls, over the picture.
        let reduced = self.motion.reduced();
        let alpha = {
            let pip = self.pip.as_ref().unwrap();
            pip.controls_alpha(video.as_ref().is_some_and(|v| v.paused), reduced)
        };
        // Keep the geometry current even after the controls fade. AppKit can
        // deliver pointer entry and a press before the next redraw; that first
        // press must hit the control, not start dragging the window.
        let hits = self.draw_pip_controls(&mut scene, picture, scale, alpha, video.as_ref());
        let pip = self.pip.as_mut().unwrap();
        pip.hits = hits;
        if pip.key_focus.is_some_and(|hit| !pip.hits.iter().any(|(_, drawn)| *drawn == hit)) {
            pip.key_focus = None;
        }
        // PiP uses a simple optional top stripe, never the main window's
        // decorative corner brackets around the picture.
        if band > 0.0 {
            scene.rect(Rect::new(0.0, 0.0, w, band), self.surface.signal);
        }
        if pip.focused {
            let t = (m::FLOATING * scale).round();
            scene.push(nus_render::Instance::stroke(Rect::new(0.0, 0.0, w, h), 0.0, t, theme.ink, None, 0.0));
        }
        scene.finish();
        pip.scene = scene;
        // Clear through to WebKit's page beneath; the paper otherwise.
        let clear = if native { [0.0; 4] } else { theme.paper };
        let pip = self.pip.as_mut().unwrap();
        pip.window.pre_present_notify();
        let Pip { target, scene, .. } = pip;
        crate::app::upload_glyphs(&mut self.fonts, &self.gpu, &mut self.dirty);
        let presented=self.gpu.render(target, scene, clear);
        if presented && picture_ready {
            let p=self.pip.as_mut().unwrap();
            if let Some(started)=p.opening.take() {
                let ms=started.elapsed().as_secs_f64()*1000.0;p.first_frame_ms=Some(ms);
                tracing::info!(tab=p.tab_id,milliseconds=ms,"PiP first picture presented");
            }
        }
        // While the controls are fading, keep the frames coming.
        if alpha > 0.0 && alpha < 1.0 {
            self.pip.as_ref().unwrap().window.request_redraw();
        }
    }

    /// The overlay: a scrim, the name and the way back at the top, the
    /// transport in the middle, the scrubber along the foot. Everything
    /// is drawn in the window's own pixels, so it is returned as hit
    /// rectangles in those same pixels.
    fn draw_pip_controls(&mut self, scene: &mut Scene, r: Rect, scale: f32, alpha: f32, v: Option<&Video>) -> Vec<(Rect, Hit)> {
        use nus_render::text::{icons, Style};
        let mut hits: Vec<(Rect, Hit)> = Vec::new();
        let px = |n: f32| (n * scale).round();
        let a = |c: nus_render::Color, k: f32| crate::app::fade(c, k * alpha);
        // A video is a video whatever the app's theme is: the marks are
        // white and the scrim is black, the way every player does it, so
        // they read over a bright picture as well as a dark one.
        let paper: nus_render::Color = [1.0, 1.0, 1.0, 1.0];
        scene.rect(r, a([0.0, 0.0, 0.0, 1.0], 0.5));
        let (mx, my) = self.pip.as_ref().map(|p| p.pos).unwrap_or((-1.0, -1.0));
        let narrow = r.w < px(320.0);
        let seekable=v.is_some_and(|v|v.dur.is_finite()&&v.dur>0.0);

        // Hover lights and slightly enlarges the mark itself, never a panel
        // over the picture. Keyboard focus retains its explicit outline.
        let mark = |app: &mut App, scene: &mut Scene, icon: (&'static str, &'static str), size: f32, cx: f32, cy: f32, hit: Hit, hits: &mut Vec<(Rect, Hit)>| {
            let b = Rect::new(cx - size / 2.0, cy - size / 2.0, size, size);
            let reach = crate::touch::grown(b, px(10.0));
            let focused=app.pip.as_ref().is_some_and(|p|p.key_focus==Some(hit));
            let hot = reach.contains(mx, my) || focused;
            if focused {scene.push(nus_render::Instance::stroke(reach,0.0,px(1.0),a(paper,0.9),None,0.0));}
            let color = a(paper, if hot { 1.0 } else { 0.86 });
            let zoom = if hot { 1.18 } else { 1.0 };
            let paint_icon = |app: &mut App, scene: &mut Scene, side: f32| {
                // Reuse the resting atlas entry: hovering needs no SVG
                // rasterization, new texture, or intermediate blur surface.
                if let Some(g) = app.fonts.icon(icon, side) {
                    let w = g.width as f32 * zoom;
                    let h = g.height as f32 * zoom;
                    let x = cx - w / 2.0;
                    let y = cy - h / 2.0;
                    if hot {
                        // Dense, fading rings make a broad halo rather than
                        // merely thickening the stroke. Draw the sharp mark last.
                        const DIRECTIONS: [(f32, f32); 16] = [
                            (1.0,0.0),(0.924,0.383),(0.707,0.707),(0.383,0.924),
                            (0.0,1.0),(-0.383,0.924),(-0.707,0.707),(-0.924,0.383),
                            (-1.0,0.0),(-0.924,-0.383),(-0.707,-0.707),(-0.383,-0.924),
                            (0.0,-1.0),(0.383,-0.924),(0.707,-0.707),(0.924,-0.383),
                        ];
                        for (radius, opacity) in [(5.5, 0.045), (3.0, 0.075), (1.25, 0.10)] {
                            for (dx, dy) in DIRECTIONS {
                                scene.push(nus_render::Instance::glyph(x + dx * radius * scale, y + dy * radius * scale, w, h, g.uv, a(paper, opacity)));
                            }
                        }
                    }
                    scene.push(nus_render::Instance::glyph(x, y, w, h, g.uv, color));
                }
            };
            if matches!(hit, Hit::Back | Hit::Forward) {
                // Give the arrow and its value room within the existing hit
                // target; transport centres and pointer/focus bounds stay put.
                let side = (size * 4.0 / 3.0).round();
                paint_icon(app, scene, side);
                let side = side * zoom;
                let x = cx - side / 2.0;
                let y = cy - side / 2.0;
                let amount = app.behavior.pip_skip_seconds.clamp(1, 120).to_string();
                let mut value = Style { font: app.f.ui, px: side / 3.0, color, tracking: 0.0 };
                let width = app.fonts.measure(value, &amount);
                // Keep three-digit intervals clear of the opposite tail.
                let available = side * 13.0 / 24.0;
                if width > available { value.px *= available / width; }
                let width = app.fonts.measure(value, &amount);
                let tx = if hit == Hit::Back { x + side * 4.0 / 24.0 } else { x + side * 20.0 / 24.0 - width };
                app.fonts.draw(scene, value, tx.round(), y + side * 20.0 / 24.0, &amount);
            } else {
                paint_icon(app, scene, size);
            }
            hits.push((reach, hit));
        };

        // Top: what it is on the left, the way out on the right.
        let top = r.y + px(16.0);
        let isz = px(15.0);
        let label = Style { font: self.f.ui, px: px(11.0), color: a(paper, 0.8), tracking: 0.0 };
        let title = self.pip.as_ref().and_then(|p| self.tabs.get(p.tab)).map(|tab| tab.title()).unwrap_or_default();
        let name_w = r.w - px(174.0);
        if !narrow && name_w > px(40.0) {
            let fit = self.fit(label, &title, name_w);
            self.fonts.draw(scene, label, r.x + px(14.0), top + px(4.0), &fit);
        }
        let mut rx = r.right() - px(14.0) - isz;
        mark(self, scene, icons::CLOSE, isz, rx + isz / 2.0, top, Hit::Close, &mut hits);
        rx -= isz + px(16.0);
        mark(self, scene, icons::TO_TAB, isz, rx + isz / 2.0, top, Hit::ToTab, &mut hits);

        rx -= isz + px(20.0);
        mark(self,scene,icons::PLUS,isz,rx+isz/2.0,top,Hit::Larger,&mut hits);
        rx -= isz + px(16.0);
        mark(self,scene,icons::MINUS,isz,rx+isz/2.0,top,Hit::Smaller,&mut hits);
        // Protected video can't be drawn over a shell: no pinning it there.
        if !narrow && !self.pip_native() {
            rx -= isz + px(20.0);
            mark(self,scene,icons::TERMINAL,isz,rx+isz/2.0,top,Hit::Dock,&mut hits);
        }

        // Middle: skip back, play or pause, skip forward.
        let paused = v.map(|v| v.paused).unwrap_or(true);
        let cy = r.y + r.h / 2.0;
        let big = px(if narrow { 26.0 } else { 34.0 });
        let small = px(if narrow { 17.0 } else { 21.0 });
        let gap = px(if narrow { 34.0 } else { 46.0 });
        let cx = r.x + r.w / 2.0;
        mark(self, scene, if paused { icons::PLAY_FILL } else { icons::PAUSE_FILL }, big, cx, cy, Hit::Play, &mut hits);
        mark(self, scene, SKIP_BACK, small, cx - gap, cy, Hit::Back, &mut hits);
        mark(self, scene, SKIP_FORWARD, small, cx + gap, cy, Hit::Forward, &mut hits);

        // Foot: elapsed, the scrubber, the run time, and the speaker.
        let foot = r.bottom() - px(18.0);
        let msz = px(14.0);
        let mut x0 = r.x + px(14.0);
        let mut x1 = r.right() - px(14.0) - msz;
        mark(self, scene, if v.map(|v| v.muted).unwrap_or(false) { icons::SPEAKER_OFF } else { icons::SPEAKER }, msz, x1 + msz / 2.0, foot, Hit::Mute, &mut hits);
        x1 -= px(14.0);
        let time = Style { font: self.f.ui, px: px(10.0), color: a(paper, 0.78), tracking: 0.0 };
        if !seekable {
            if let Some(p)=self.pip.as_mut(){p.track=None;}return hits;
        }
        if !narrow {
            if let Some(v) = v {
                let (l, r2) = (clock(v.t), clock(v.dur));
                self.fonts.draw(scene, time, x0, foot + px(3.5), &l);
                x0 += self.fonts.measure(time, &l) + px(10.0);
                let rw = self.fonts.measure(time, &r2);
                x1 -= rw + px(10.0);
                self.fonts.draw(scene, time, x1 + px(10.0), foot + px(3.5), &r2);
            }
        }
        // The track: a hairline, the played part in the signal, a head.
        let tw = (x1 - x0).max(px(30.0));
        let th = px(3.0);
        let track = Rect::new(x0, foot - th / 2.0, tw, th);
        scene.rect(track, a(paper, 0.3));
        let played = v.filter(|v| v.dur > 0.0).map(|v| (v.t / v.dur).clamp(0.0, 1.0) as f32).unwrap_or(0.0);
        scene.rect(Rect::new(track.x, track.y, tw * played, th), a(self.surface.signal, 1.0));
        let head = px(9.0);
        scene.rect(Rect::new(track.x + tw * played - head / 2.0, foot - head / 2.0, head, head), a(paper, 1.0));
        let seekable=v.is_some_and(|v|v.dur.is_finite() && v.dur>0.0);
        if let Some(p)=self.pip.as_mut(){p.track=seekable.then_some(track);}
        if seekable {hits.push((Rect::new(track.x,foot-px(10.0),track.w,px(20.0)),Hit::Track));}
        // A visible grip makes the border resize affordance discoverable.
        for d in [4.0,8.0,12.0] {scene.rect(Rect::new(r.right()-px(d),r.bottom()-px(3.0),px(2.0),px(2.0)),a(paper,0.7));}
        hits
    }

    // --- PiP window events -------------------------------------------------

    pub fn pip_focus(&mut self, focused: bool) {
        if let Some(p) = self.pip.as_mut() {
            p.focused = focused;
            if !focused {p.pressed=false;p.dragging=false;p.gesture=None;p.scrubbing=false;p.press_hit=None;p.key_focus=None;p.mods=winit::keyboard::ModifiersState::empty();}
        }
    }

    pub fn pip_resized(&mut self, w: u32, h: u32) {
        if let Some(p) = self.pip.as_mut() {
            if w==0 || h==0 {return;}
            p.target.resize(&self.gpu.device, w, h);
            p.constrain_native_size(w,h);
        }
    }

    pub fn pip_key(&mut self, ev: &crate::app::KeyIn) {
        if ev.state != ElementState::Pressed {
            return;
        }
        let Some((tab, right)) = self.refresh_pip_source() else { return };
        let Some(pip) = self.pip.as_ref() else { return };
        if !pip.focused {
            return;
        }
        // App/system chords do not also operate the video beneath them.
        if pip.mods.control_key() || pip.mods.super_key() || pip.mods.alt_key() { return; }
        if ev.logical_key==WKey::Named(NamedKey::Tab) {
            let order=control_order(&pip.hits);
            if order.is_empty() { return; }
            let back=pip.mods.shift_key();let n=order.len();
            let next=pip.key_focus.and_then(|h|order.iter().position(|v|*v==h)).map(|i|if back {(i+n-1)%n}else{(i+1)%n}).unwrap_or(if back{n-1}else{0});
            let p=self.pip.as_mut().unwrap();p.key_focus=Some(order[next]);p.window.request_redraw();return;
        }
        if pip.key_focus == Some(Hit::Track) {
            match &ev.logical_key {
                WKey::Named(NamedKey::ArrowLeft | NamedKey::ArrowDown) => { self.pip_act(Hit::Back); return; }
                WKey::Named(NamedKey::ArrowRight | NamedKey::ArrowUp) => { self.pip_act(Hit::Forward); return; }
                WKey::Named(NamedKey::Home) => { self.pip_seek_to(0.0); return; }
                WKey::Named(NamedKey::End) => { self.pip_seek_to(1.0); return; }
                _ => {}
            }
        }
        if ev.logical_key==WKey::Named(NamedKey::Enter) || ev.logical_key==WKey::Named(NamedKey::Space) {
            if let Some(hit)=pip.key_focus {if !ev.repeat {self.pip_act(hit);}return;}
        }
        if ev.repeat && toggles_playback(&ev.logical_key) { return; }
        let back=format!("__nus.skip(-{})",self.behavior.pip_skip_seconds.clamp(1,120));
        let forward=format!("__nus.skip({})",self.behavior.pip_skip_seconds.clamp(1,120));
        let cmd = match &ev.logical_key {
            WKey::Named(NamedKey::ArrowLeft) => back.as_str(),
            WKey::Named(NamedKey::ArrowRight) => forward.as_str(),
            WKey::Named(NamedKey::ArrowUp) => "__nus.vol(0.1)",
            WKey::Named(NamedKey::ArrowDown) => "__nus.vol(-0.1)",
            WKey::Named(NamedKey::Space) => "__nus.toggle()",
            WKey::Named(NamedKey::Escape) => {
                self.return_from_pip();
                return;
            }
            WKey::Character(c) => match c.to_lowercase().as_str() {
                "k" => "__nus.toggle()",
                "j" => back.as_str(),
                "l" => forward.as_str(),
                "," => "__nus.step(-1)",
                "." => "__nus.step(1)",
                "m" => "__nus.mute()",
                "+" | "=" => {self.pip_zoom(1.12);return;},
                "-" => {self.pip_zoom(1.0/1.12);return;},
                _ => return,
            },
            _ => return,
        };
        if let Some(t) = self.web_tab(tab, right) {
            t.media(cmd);
        }
    }

    pub fn pip_mouse(&mut self, button: MouseButton, state: ElementState) {
        if button!=MouseButton::Left {return;}
        let Some(p)=self.pip.as_mut() else {return;};
        match state {
            ElementState::Pressed=>{
                crate::background_check::focus(&p.window);p.focused=true;p.key_focus=None;
                let scale=p.window.scale_factor();
                let (x,y)=p.pos;let edge=p.edge_at(x,y);
                let pos=p.window.outer_position().map(|p|(p.x as f64/scale,p.y as f64/scale)).unwrap_or((p.cur.x,p.cur.y));
                p.press_origin=(pos.0+x as f64/scale,pos.1+y as f64/scale);
                p.area=native::work_area(&p.window);
                if let Some(hit)=p.hit_at(x,y) {
                    p.press_hit=Some(hit);
                    if hit==Hit::Track {p.scrubbing=true;let f=p.track_fraction(x);self.pip_seek_to(f);}
                } else if edge!=(0,0) {
                    if crate::hatch_native::wayland(){use winit::window::ResizeDirection as D;let direction=match edge{(-1,-1)=>D::NorthWest,(1,-1)=>D::NorthEast,(-1,1)=>D::SouthWest,(1,1)=>D::SouthEast,(-1,0)=>D::West,(1,0)=>D::East,(0,-1)=>D::North,_=>D::South};let _=p.window.drag_resize_window(direction);return;}
                    p.gesture=Some((p.cur,p.press_origin,edge));p.pressed=true;
                } else {p.pressed=true;}
            }
            ElementState::Released=>{
                let dragged=p.dragging;
                p.pressed=false;p.dragging=false;p.gesture=None;
                // Let go over one of the main window's shells: pinned there.
                if dragged && self.refresh_pip_source().is_some() && self.pip_dropped() {return;}
                let Some(p)=self.pip.as_mut() else {return;};
                if let Some(hit)=p.press_hit.take() {
                    let scrubbed=std::mem::take(&mut p.scrubbing);
                    if !scrubbed && p.hit_at(p.pos.0,p.pos.1)==Some(hit) {self.pip_act(hit);}
                } else {p.apply_rect(geometry::fit(p.cur,p.area,16.0));}
            }
        }
    }

    pub fn pip_cursor_entered(&mut self) {
        if let Some(p) = self.pip.as_mut() {
            p.inside = true;
            p.left_at = None;
            p.window.request_redraw();
        }
    }

    /// The pointer left: the controls stay a beat, then go.
    pub fn pip_cursor_left(&mut self) {
        if let Some(p) = self.pip.as_mut() {
            p.inside = false;
            p.left_at = Some(crate::clock::now());
            if !p.pressed && !p.scrubbing {p.pos = (-1.0, -1.0);}
            p.window.request_redraw();
        }
    }

    /// `x`/`y` are the window's own pixels, the same the scene is drawn in.
    pub fn pip_cursor_moved(&mut self, x: f64, y: f64) {
        let Some(p) = self.pip.as_mut() else { return };
        p.pos = (x as f32, y as f32);
        p.inside = true;
        p.left_at = None;
        if p.scrubbing {
            let f = p.track_fraction(x as f32);
            self.pip_seek_to(f);
            return;
        }
        let scale=p.window.scale_factor();
        let pos=p.window.outer_position().map(|v|(v.x as f64/scale,v.y as f64/scale)).unwrap_or((p.cur.x,p.cur.y));
        let global=(pos.0+x/scale,pos.1+y/scale);
        if let Some((start,origin,edge))=p.gesture {
            p.apply_rect(geometry::resize(start,(global.0-origin.0,global.1-origin.1),edge,p.area));
            return;
        }
        if p.pressed {
            let delta=(global.0-p.press_origin.0,global.1-p.press_origin.1);
            if p.dragging || delta.0.hypot(delta.1)>3.0 {
                p.dragging=true;
                if crate::hatch_native::wayland() {let _=p.window.drag_window();p.pressed=false;p.dragging=false;return;}
                let next=geometry::fit(LRect{x:p.cur.x+delta.0,y:p.cur.y+delta.1,..p.cur},p.area,16.0);
                p.press_origin=global;p.apply_rect(next);
            }
            return;
        }
        let edge=p.edge_at(x as f32,y as f32);
        let cursor=if p.hit_at(x as f32,y as f32).is_some() {winit::window::CursorIcon::Pointer} else {match edge {(-1,-1)|(1,1)=>winit::window::CursorIcon::NwseResize,(1,-1)|(-1,1)=>winit::window::CursorIcon::NeswResize,(_,0) if edge.0!=0=>winit::window::CursorIcon::EwResize,(0,_) if edge.1!=0=>winit::window::CursorIcon::NsResize,_=>winit::window::CursorIcon::Default}};
        p.window.set_cursor(cursor);
        // The marks light under the pointer, so it has to redraw.
        p.window.request_redraw();
    }

    /// Seek to a fraction of the run time.
    fn pip_seek_to(&mut self, f: f32) {
        if !f.is_finite() { return; }
        let f = f.clamp(0.0, 1.0);
        let Some((tab, right)) = self.refresh_pip_source() else { return };
        if let Some(t) = self.web_tab(tab, right) {
            t.media(&format!("__nus.seekTo({f})"));
        }
        if let Some(p) = self.pip.as_ref() {
            p.window.request_redraw();
        }
    }

    /// What a control does. The keys call the same things.
    fn pip_act(&mut self, hit: Hit) {
        let back=format!("__nus.skip(-{})",self.behavior.pip_skip_seconds.clamp(1,120));
        let forward=format!("__nus.skip({})",self.behavior.pip_skip_seconds.clamp(1,120));
        let cmd = match hit {
            Hit::Play => "__nus.toggle()",
            Hit::Back => back.as_str(),
            Hit::Forward => forward.as_str(),
            Hit::Mute => "__nus.mute()",
            Hit::ToTab => return self.return_from_pip(),
            Hit::Close => return self.close_pip(),
            Hit::Smaller => return self.pip_zoom(1.0/1.12),
            Hit::Larger => return self.pip_zoom(1.12),
            Hit::Dock => { self.dock_from_pip(); return; }
            // Handled on the press, and followed by the drag.
            Hit::Track => return,
        };
        let Some((tab, right)) = self.refresh_pip_source() else { return };
        if let Some(t) = self.web_tab(tab, right) {
            t.media(cmd);
        }
        if let Some(p) = self.pip.as_ref() {
            p.window.request_redraw();
        }
    }

    /// Drag ended by the OS (the window moved): keep `cur` honest.
    pub fn pip_moved(&mut self, x: i32, y: i32) {
        if let Some(p) = self.pip.as_mut() {
            if p.dragging {
                let scale = p.window.scale_factor();
                p.cur.x = x as f64 / scale;
                p.cur.y = y as f64 / scale;
            }
        }
    }

    pub fn pip_wheel(&mut self, delta: MouseScrollDelta) {
        let dy=match delta {MouseScrollDelta::LineDelta(_,y)=>y as f64*0.08,MouseScrollDelta::PixelDelta(p)=>p.y*0.002};
        if dy==0.0 || !dy.is_finite() {return;}
        self.pip_zoom(dy.clamp(-0.5,0.5).exp());
    }

    pub fn pip_pinch(&mut self,delta:f64) {
        if delta==0.0 || !delta.is_finite() {return;}
        self.pip_zoom((1.0+delta).clamp(0.5,2.0));
    }

    fn pip_zoom(&mut self,factor:f64) {
        let Some(p)=self.pip.as_mut() else {return;};
        if p.scrubbing || p.pressed {return;}
        p.area=native::work_area(&p.window);
        p.apply_rect(geometry::zoom(p.cur,factor,p.area,geometry::quadrant_anchor(p.cur,p.area)));
    }

    pub fn pip_scale_changed(&mut self) {
        if let Some(p)=self.pip.as_mut() {
            let scale=p.window.scale_factor();let size=p.window.inner_size();
            let pos=p.window.outer_position().ok();
            let rect=LRect{x:pos.map(|v|v.x as f64/scale).unwrap_or(p.cur.x),y:pos.map(|v|v.y as f64/scale).unwrap_or(p.cur.y),w:size.width as f64/scale,h:size.height as f64/scale};
            p.area=native::work_area(&p.window);p.cur=rect;p.apply_rect(geometry::with_aspect(rect,p.aspect,p.area));
            p.target.resize(&self.gpu.device,size.width.max(1),size.height.max(1));
        }
    }

    pub fn pip_place(&mut self, previous:LRect) {
        if let Some(p)=self.pip.as_mut() {
            let rect=LRect{h:previous.w/p.aspect,..previous};
            p.apply_rect(geometry::fit(rect,p.area,16.0));
        }
    }

    pub(crate) fn pip_notice_hit(&self, x: f32, y: f32) -> bool {
        let Some((index, right)) = self.pip.as_ref().and_then(|p| p.source.locate(self)) else { return false };
        if self.active != index { return false; }
        let tab = &self.tabs[index];
        let pane = if right { tab.right.as_ref() } else { Some(&tab.left) };
        let Some(crate::app::Pane::Web(w)) = pane else { return false };
        w.pip_notice_rect(self.scale).is_some_and(|r| r.contains(x, y))
    }

    /// Bring the video's tab back and close PiP.
    pub fn return_from_pip(&mut self) {
        let Some((tab, right)) = self.refresh_pip_source() else { return };
        self.close_pip();
        self.tabs[tab].focus_right = right;
        self.hatch_state.main_hidden=false;
        crate::background_check::show(&self.window);crate::background_check::restore(&self.window);
        crate::background_check::focus(&self.window);
        self.activate_without_pip(tab);
    }
}

impl Hit {
    fn label(self)-> &'static str {match self {
        Self::Play=>"Play or pause",Self::Back=>"Back ten seconds",Self::Forward=>"Forward ten seconds",Self::Mute=>"Mute or unmute",Self::ToTab=>"Return to tab",Self::Close=>"Close picture in picture",Self::Smaller=>"Make smaller",Self::Larger=>"Make larger",Self::Dock=>"Pin to this tab's shell",Self::Track=>"Playback position",
    }}
}
impl App {
    pub(crate) fn pip_access_tree(&self)->accesskit::TreeUpdate {
        use accesskit::{Action,Node,NodeId,Role,TreeInfo,TreeId,TreeUpdate};
        let mut nodes=Vec::new();let mut children=Vec::new();let mut focus=NodeId(1);
        if let Some(p)=&self.pip {
            for hit in control_order(&p.hits) {
                let id=NodeId(10+hit as u64);let mut n=Node::new(if hit==Hit::Track {Role::Slider}else{Role::Button});n.set_label(match hit {Hit::Back=>format!("Back {} seconds",self.behavior.pip_skip_seconds.clamp(1,120)),Hit::Forward=>format!("Forward {} seconds",self.behavior.pip_skip_seconds.clamp(1,120)),_=>hit.label().into()});n.add_action(Action::Focus);
                if hit==Hit::Track {n.add_action(Action::Increment);n.add_action(Action::Decrement);n.add_action(Action::SetValue);n.set_min_numeric_value(0.0);n.set_max_numeric_value(100.0);if let Some(v)=p.source.locate(self).and_then(|(tab,right)|self.pane_video(tab,right)){n.set_numeric_value((v.t/v.dur*100.0).clamp(0.0,100.0));}}
                else {n.add_action(Action::Click);}
                if let Some((r,_))=p.hits.iter().find(|(_,h)|*h==hit){n.set_bounds(accesskit::Rect{x0:r.x as f64,y0:r.y as f64,x1:r.right()as f64,y1:r.bottom()as f64});}
                if p.key_focus==Some(hit){focus=id;}children.push(id);nodes.push((id,n));
            }
        }
        let mut root=Node::new(Role::Window);root.set_label("Picture in picture");root.set_children(children);nodes.push((NodeId(1),root));
        TreeUpdate{nodes,tree:Some(TreeInfo::new(NodeId(1))),tree_id:TreeId::ROOT,focus}
    }
    pub(crate) fn pip_access_action(&mut self,req:accesskit::ActionRequest) {
        use accesskit::{Action,ActionData};
        let Some(hit)=[Hit::Play,Hit::Back,Hit::Forward,Hit::Mute,Hit::Smaller,Hit::Larger,Hit::Dock,Hit::ToTab,Hit::Close,Hit::Track].into_iter().find(|h|10+*h as u64==req.target_node.0) else {return;};
        if !self.pip.as_ref().is_some_and(|p| p.hits.iter().any(|(_, drawn)| *drawn == hit)) { return; }
        match req.action {
            Action::Click=>self.pip_act(hit),
            Action::Focus=>{if let Some(p)=&mut self.pip {p.key_focus=Some(hit);crate::background_check::focus(&p.window);p.window.request_redraw();}},
            Action::Increment if hit==Hit::Track=>self.pip_act(Hit::Forward),
            Action::Decrement if hit==Hit::Track=>self.pip_act(Hit::Back),
            Action::SetValue if hit==Hit::Track=>{if let Some(ActionData::NumericValue(v))=req.data{if v.is_finite(){self.pip_seek_to((v/100.0).clamp(0.0,1.0)as f32);}}},
            _=>{}
        }
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;

    #[test]
    fn pending_fullscreen_transfers_follow_the_original_departure() {
        let mut policy = crate::pip_policy::Policy::default();
        let app = PipTrigger::LeaveApp { fullscreen: true };
        assert!(app.applies(&policy, true, false));
        assert!(!app.applies(&policy, true, true));
        assert!(!app.applies(&policy, false, false));
        assert!(PipTrigger::LeaveTab.applies(&policy, false, true));
        assert!(!PipTrigger::LeaveTab.applies(&policy, true, false));
        policy.leave_tab = false;
        assert!(!PipTrigger::LeaveTab.applies(&policy, false, false));
        assert!(PipTrigger::Manual.applies(&policy, true, true));
    }

    #[test]
    fn fullscreen_can_float_muted_movies_but_never_paused_or_ended_video() {
        let mut video = Video { paused: false, ended: false, audible: false, muted: true, ..Video::default() };
        assert!(!eligible_video(&video, false));
        assert!(eligible_video(&video, true));
        video.paused = true;
        assert!(!eligible_video(&video, true));
        video.paused = false;
        video.ended = true;
        assert!(!eligible_video(&video, true));
    }

    #[test]
    fn source_tracks_a_document_without_keeping_its_browser_alive() {
        let page = SharedRef::default();
        let at = Instant::now();
        page.borrow_mut().opened_at = Some(at);
        let source = PipSource::new(&page);
        assert!(Rc::ptr_eq(&page, &source.current().unwrap()));
        page.borrow_mut().opened_at = None;
        assert!(source.current().is_some(), "requesting a page is not a commit");
        page.borrow_mut().opened_at = Some(at + Duration::from_millis(1));
        assert!(source.current().is_none());
        let next = PipSource::new(&page);
        drop(page);
        assert!(next.current().is_none());
    }

    #[test]
    fn crop_and_grace_period_require_a_continuous_loss_of_picture() {
        let mut video = Video { x: -99.0, y: 10.0, w: 100.0, h: 50.0,
            vw: 320.0, vh: 40.0, ..Video::default() };
        assert_eq!(visible_crop(&video), Some([0.0, 10.0, 1.0, 30.0]));
        video.x = -100.0;
        assert_eq!(visible_crop(&video), None);
        video.x = 320.0;
        assert_eq!(visible_crop(&video), None);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut missing = None;
        assert!(!source_expired(&mut missing, false, start));
        assert!(!source_expired(&mut missing, true, at(870)));
        assert!(!source_expired(&mut missing, false, at(900)));
        assert!(!source_expired(&mut missing, false, at(1799)));
        assert!(source_expired(&mut missing, false, at(1800)));
    }

    #[test]
    fn overlapping_targets_choose_the_nearest_control() {
        let mut hits = vec![
            (Rect::new(0.0, 0.0, 35.0, 35.0), Hit::Close),
            (Rect::new(31.0, 0.0, 35.0, 35.0), Hit::ToTab),
        ];
        assert_eq!(control_at(&hits, 34.0, 17.0), Some(Hit::ToTab));
        hits.reverse();
        assert_eq!(control_at(&hits, 32.0, 17.0), Some(Hit::Close));
        assert_eq!(control_at(&hits, 100.0, 17.0), None);
    }

    #[test]
    fn keyboard_and_accessibility_skip_controls_that_do_not_exist() {
        let r = Rect::new(0.0, 0.0, 20.0, 20.0);
        let native_narrow = [(r, Hit::Close), (r, Hit::Play), (r, Hit::Mute), (r, Hit::ToTab)];
        assert_eq!(control_order(&native_narrow), vec![Hit::Play, Hit::Mute, Hit::ToTab, Hit::Close]);
        let seekable = [(r, Hit::Track), (r, Hit::Mute), (r, Hit::Play)];
        assert_eq!(control_order(&seekable), vec![Hit::Play, Hit::Mute, Hit::Track]);
        assert!(control_order(&[]).is_empty());
    }

    #[test]
    fn held_toggle_keys_are_distinct_from_repeatable_transport() {
        for key in [WKey::Named(NamedKey::Space), WKey::Character("k".into()), WKey::Character("M".into())] {
            assert!(toggles_playback(&key));
        }
        for key in [WKey::Named(NamedKey::ArrowRight), WKey::Character("j".into()), WKey::Character(".".into())] {
            assert!(!toggles_playback(&key));
        }
    }
}
