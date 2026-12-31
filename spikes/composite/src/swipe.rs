//! Back and forward, by hand. Two fingers sideways on a page (a wheel
//! that is mostly sideways) draws an arrow at the page's edge that
//! grows with the swipe; past the threshold it is back (fingers going
//! right) or forward, once, and the arrow fills. The mouse's own back
//! and forward buttons and Alt+←/→ take the same road (`navigate`).
//!
//! A swipe moves as the fingers do: the page is asked once per gesture
//! whether it has room sideways, and from its answer on (or straight away,
//! when it has no script to answer with) the rest goes to the swipe
//! without waiting. Fingers lifted short of the distance let it go, so the
//! glide after cannot fire it; once fired, the rest of the gesture and a
//! short cooldown are spent, so one swipe is one navigation.
//!
//! Back on a page with nowhere to go closes a tab that was opened onto
//! that page — a link's new tab, a popup, one from the prompt, a new tab
//! (its page or the Home it shows) — and returns to its opener. A page
//! that may have history goes back first. A tab whose history was lost
//! to sleep or a restart stays.

use std::time::{Duration, Instant};

use nus_render::{Rect, Scene};

use crate::app::{fade, App, Closed, Pane, Tab, WebPane};
use crate::settings::SwipeLook;

/// How long after the last movement the overlay lingers.
const LINGER: Duration = Duration::from_millis(320);

/// Movement further apart than this is a new gesture.
pub const GAP: Duration = Duration::from_millis(250);

/// How long sideways wheel waits for the page's word that it had no room
/// for it; unclaimed, it was the page's. Generous: a page that keeps the
/// wheel never answers, so waiting costs nothing, while a busy renderer
/// can take well over 200 ms to answer and its swipe must not vanish.
pub const HOLD: Duration = Duration::from_millis(1500);

/// After a swipe fires, sideways wheel is spent for at least this long,
/// gaps in a glide or not: one swipe, one navigation.
const COOLDOWN: Duration = Duration::from_millis(450);

/// A wheel gesture starting this soon after fingers lifted is the glide
/// (momentum), not new fingers.
pub const MOMENTUM_GAP: Duration = Duration::from_millis(80);

/// The longest a trackpad glide lasts after the fingers lift.
const GLIDE_MAX: Duration = Duration::from_secs(5);

/// How quickly the drawn swipe follows the fingers (per second).
const FOLLOW: f32 = 28.0;

/// What a swipe that far would do, read when it moves (the tabs are not
/// to hand while the page draws).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    Back,
    Forward,
    /// Back on a tab's first page: the tab closes.
    CloseTab,
    /// No page that way.
    Nowhere,
}

impl Dest {
    fn words(self, back: bool) -> &'static str {
        match self {
            Dest::Back => "BACK",
            Dest::Forward => "FORWARD",
            Dest::CloseTab => "CLOSE TAB",
            Dest::Nowhere if back => "NOTHING BACK",
            Dest::Nowhere => "NOTHING FORWARD",
        }
    }
}

/// A sideways swipe on a page: how far (logical px, + = back), when it
/// last moved, whether it has fired (the rest of the gesture is spent),
/// and where it goes.
#[derive(Clone, Copy, Debug)]
pub struct Swipe {
    pub far: f32,
    pub at: Instant,
    pub fired: bool,
    pub dest: Dest,
    /// When it fired: the cooldown runs from here.
    pub fired_at: Option<Instant>,
    /// Fingers lifted short of the distance: the rest is spent and the
    /// mark eases away.
    pub released: bool,
    /// The drawn progress (0..1), easing toward the swipe's.
    pub shown: f32,
    pub drawn: Option<Instant>,
}

impl Swipe {
    /// Still one gesture: moving, or cooling down after it fired.
    fn live(&self) -> bool {
        crate::clock::since(&self.at) < GAP || self.fired_at.is_some_and(|t| crate::clock::since(&t) < COOLDOWN)
    }
}

/// Resolve only live sidebar tabs. An explicit opener wins over MRU and
/// its disappearance is not permission to close to an unrelated tab.
fn return_tab(opener: Option<u64>, mut candidates: impl Iterator<Item = (usize, u64)>) -> Option<usize> {
    candidates.find(|&(_, id)| opener.is_none_or(|target| id == target)).map(|(i, _)| i)
}

/// Consume a pending distance at most once. Chromium can have answered by
/// the time a slow frame lets us poll again. Expire only unanswered input.
/// Once cancelled or expired, a later reply has no distance to act on.
fn poll_swipe(
    pending: &mut Option<(f32, Instant)>,
    now: Instant,
    blocked: bool,
    answered: bool,
) -> Option<f32> {
    let (sx, at) = (*pending)?;
    let elapsed = now.saturating_duration_since(at);
    if blocked {
        *pending = None;
    } else if answered {
        *pending = None;
        tracing::debug!("sideways wheel {sx:.0} released by the page after {} ms", elapsed.as_millis());
        return Some(sx);
    } else if elapsed >= HOLD {
        *pending = None;
        tracing::debug!("sideways wheel {sx:.0} kept by the page (no answer after {} ms)", elapsed.as_millis());
    }
    None
}

impl App {
    fn back_target(&self, i: usize, require_opener: bool) -> Option<usize> {
        let tab = self.tabs.get(i)?;
        let opener = match &tab.left {
            Pane::Web(w) => w.tab.shared.borrow().opener_tab,
            _ => None,
        };
        let candidates = self.mru.iter().copied().chain(0..self.tabs.len()).filter_map(|j| {
            let t = self.tabs.get(j)?;
            (i != j && !t.hatch && t.peek.is_none()).then_some((j, t.id))
        });
        // If the opener disappears during an asynchronous close the page
        // has already gone, so choose another visible tab.
        return_tab(opener, candidates.clone()).or_else(|| {
            if require_opener { None } else { return_tab(None, candidates) }
        })
    }

    pub(crate) fn closes_on_back(&self, tab: &Tab, right: bool) -> bool {
        if right || tab.right.is_some() || tab.held_right.is_some() || tab.pinned || tab.hatch || tab.peek.is_some() {
            return false;
        }
        let linked = matches!(&tab.left, Pane::Web(w) if w.tab.shared.borrow().opener_tab.is_some());
        (linked || tab.closes_on_back) && self.back_target(self.active, true).is_some()
    }

    /// A swipe is a request to leave this page only. Chromium completes
    /// asynchronously via take_away_gone_pages, possibly after a Leave
    /// dialog. A cancelled request leaves the page and selection intact.
    fn request_back_close(&mut self) {
        let i = self.active;
        if self.settings_view.is_some() { return; }
        if let Pane::Web(w) = &self.tabs[i].left {
            {
                let s = w.tab.shared.borrow();
                if s.closing || s.gone || s.dialog.is_some() { return; }
            }
            if !w.tab.ask_to_close() { return; }
        }
        self.finish_page_close(i);
    }

    /// A lone page closed, synchronously or via Chromium. Never expand
    /// the target to the selection or stack. Resolve the opener now since
    /// the user can move, close, or switch tabs while the page unloads.
    pub(crate) fn finish_page_close(&mut self, i: usize) {
        let target = self.back_target(i, false);
        let active = self.active == i;
        self.anchor_release(i);
        if let Some(next) = target {
            let tab = self.tabs.remove(i);
            self.tile_forget(tab.id);
            if let Pane::Web(w) = &tab.left {
                self.closed.push(Closed::Web(w.tab.shared.borrow().url.clone()));
            }
            for child in self.tabs.iter_mut().filter(|t| t.parent == Some(tab.id)) {
                child.parent = tab.parent;
            }
            self.tab_removed(i);
            if active {
                self.activate_without_pip(if next > i { next - 1 } else { next });
            } else if self.active > i {
                self.active -= 1;
            }
            self.play_event("tab.close");
        } else {
            let tab = &mut self.tabs[i];
            tab.left = Pane::Home(crate::home::HomePane::new());
            tab.closes_on_back = false;
        }
        self.layout();
        self.dirty = true;
    }

    /// BACK & FORWARD · SWIPE DISTANCE, in logical px.
    pub(crate) fn swipe_reach(&self) -> f32 {
        (self.behavior.swipe_reach as f32).clamp(80.0, 400.0)
    }

    /// Where back or forward would go on the active tab's page.
    fn swipe_dest(&self, right: bool, back: bool) -> Dest {
        let Some(tab) = self.tabs.get(self.active) else { return Dest::Nowhere };
        let pane = if right { tab.right.as_ref() } else { Some(&tab.left) };
        let Some(Pane::Web(w)) = pane else { return Dest::Nowhere };
        match back {
            true if w.tab.may_go_back() => Dest::Back,
            true if self.closes_on_back(tab, right) => Dest::CloseTab,
            false if w.tab.can_go_forward() => Dest::Forward,
            _ => Dest::Nowhere,
        }
    }

    /// Sideways wheel the page had no room for becomes the swipe; the rest
    /// was scrolled by the page and is forgotten.
    pub(crate) fn tend_swipe(&mut self) {
        let now = crate::clock::now();
        let mut steps = Vec::new();
        let blocked = self.settings_view.is_some() || self.palette.is_some();
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        for (right, p) in std::iter::once((false, &mut tab.left)).chain(tab.right.as_mut().map(|p| (true, p))) {
            let Pane::Web(w) = p else { continue };
            let free = std::mem::take(&mut w.tab.shared.borrow_mut().overscroll_side);
            let blocked = blocked || w.tab.shared.borrow().dialog.is_some();
            if let Some(sx) = poll_swipe(&mut w.swipe_pending, now, blocked, free > 0) {
                w.swipe_free = Some(now);
                steps.push((right, sx));
            }
        }
        for (right, sx) in steps {
            self.swipe_step(right, sx);
        }
    }

    /// Gate gesture input before it queues for the renderer. A long swipe
    /// may finish while Chromium is still answering. Its queued distance
    /// counts, but nothing from the glide after it can be added.
    pub(crate) fn accept_swipe_input(&mut self) -> bool {
        let now = crate::clock::now();
        // Closing a child swaps out its WebPane, including its fired
        // marker. Spend the rest of this gesture at window scope too.
        if self.swipe_closed.is_some_and(|t| now.duration_since(t) < COOLDOWN) {
            self.swipe_closed = Some(now);
            return false;
        }
        !self.wheel_lifted.is_some_and(|t| now.duration_since(t) < GLIDE_MAX)
    }

    /// A sideways wheel step `sx` (logical px) on the page: the gesture
    /// grows, and past the distance it fires once.
    pub(crate) fn swipe_step(&mut self, right: bool, sx: f32) {
        let now = crate::clock::now();
        let reach = self.swipe_reach();
        let prev = {
            let Some(tab) = self.tabs.get(self.active) else { return };
            let pane = if right { tab.right.as_ref() } else { Some(&tab.left) };
            let Some(Pane::Web(w)) = pane else { return };
            w.swipe.filter(Swipe::live)
        };
        if let Some(s) = prev.filter(|s| s.fired || s.released) {
            if let Some(tab) = self.tabs.get_mut(self.active) {
                let pane = if right { tab.right.as_mut() } else { Some(&mut tab.left) };
                if let Some(Pane::Web(w)) = pane {
                    w.swipe = Some(Swipe { at: now, ..s });
                }
            }
            return;
        }
        let far = prev.map_or(sx, |s| s.far + sx);
        let back = far > 0.0;
        let dest = self.swipe_dest(right, back);
        let fire = far.abs() >= reach;
        let far = if fire { far.signum() * reach } else { far };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let pane = if right { tab.right.as_mut() } else { Some(&mut tab.left) };
            if let Some(Pane::Web(w)) = pane {
                let (shown, drawn) = prev.map_or((0.0, None), |s| (s.shown, s.drawn));
                w.swipe = Some(Swipe { far, at: now, fired: fire, dest, fired_at: fire.then_some(now), released: false, shown, drawn });
            }
        }
        self.dirty = true;
        if fire {
            tracing::info!("swipe fired: {dest:?} (far {far:.0} of {reach:.0})");
        }
        if fire && dest != Dest::Nowhere {
            if dest == Dest::CloseTab { self.swipe_closed = Some(now); }
            self.navigate(right, back);
        }
    }

    /// The trackpad's own word on a wheel gesture: new fingers start one
    /// (the glide after a lift does not), and lifted fingers let the page
    /// spring back and let go of a swipe short of its distance.
    pub(crate) fn wheel_phase(&mut self, phase: winit::event::TouchPhase) {
        use winit::event::TouchPhase;
        let now = crate::clock::now();
        let reach = self.swipe_reach();
        let glide = self.wheel_lifted.is_some_and(|t| now.duration_since(t) < MOMENTUM_GAP);
        let lifted = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        match phase {
            TouchPhase::Started if glide => return,
            TouchPhase::Started => self.wheel_lifted = None,
            _ if lifted => self.wheel_lifted = Some(now),
            _ => return,
        }
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        for p in std::iter::once(&mut tab.left).chain(tab.right.as_mut()) {
            let Pane::Web(w) = p else { continue };
            if lifted {
                w.bounce.let_go();
                // A quick flick can end before the page reports overscroll.
                // Keep only complete gestures until its answer or timeout.
                if phase == TouchPhase::Ended && w.swipe_pending.is_some_and(|(sx, _)| sx.abs() >= reach) {
                    continue;
                }
                match w.swipe.as_mut() {
                    Some(s) if s.fired => {}
                    Some(s) => s.released = true,
                    None => w.swipe = Some(Swipe { far: 0.0, at: now, fired: false, dest: Dest::Nowhere, fired_at: None, released: true, shown: 0.0, drawn: None }),
                }
                w.swipe_pending = None;
            } else {
                w.bounce.touch();
                w.swipe_pending = None;
                w.swipe_free = None;
                w.tab.shared.borrow_mut().overscroll_side = 0;
                if w.swipe.is_some_and(|s| !s.fired_at.is_some_and(|t| now.duration_since(t) < COOLDOWN)) {
                    w.swipe = None;
                }
            }
        }
        self.dirty = true;
    }

    /// Back or forward on the active tab's page (the right pane when
    /// `right`). See the module note for the tab that closes.
    pub(crate) fn navigate(&mut self, right: bool, back: bool) {
        let i = self.active;
        let Some(tab) = self.tabs.get(i) else { return };
        let pane = if right { tab.right.as_ref() } else { Some(&tab.left) };
        // Home opened as a new tab: back closes it, as a new tab's page does.
        if matches!(pane, Some(Pane::Home(_))) {
            if back && self.closes_on_back(tab, right) {
                self.request_back_close();
                self.dirty = true;
            }
            return;
        }
        let Some(Pane::Web(w)) = pane else { return };
        if back {
            if w.tab.may_go_back() {
                w.tab.back();
            } else if self.closes_on_back(tab, right) {
                self.request_back_close();
            }
        } else if w.tab.can_go_forward() {
            w.tab.forward();
        }
        self.dirty = true;
    }

    /// The swipe, over the page, in the look SWIPE OVERLAY picks: how far
    /// it has come, whether it fired, and what it does — dim when there is
    /// nowhere to go. Gone soon after the fingers stop.
    pub(crate) fn draw_swipe(&mut self, scene: &mut Scene, w: &mut WebPane) {
        let Some(sw) = w.swipe else { return };
        let idle = crate::clock::since(&sw.at);
        if idle > LINGER {
            // Kept, undrawn, while it cools down: a late glide cannot fire again.
            if !sw.fired_at.is_some_and(|t| crate::clock::since(&t) < COOLDOWN) {
                w.swipe = None;
            }
            return;
        }
        let look = self.behavior.swipe_look;
        if look == SwipeLook::Off {
            return;
        }
        let ink = self.theme.ink;
        let paper = self.paper();
        let signal = self.surface.signal;
        // What reads on the signal: paper or ink (Blueprint's signal is white).
        let on_signal = self.on_fill(signal);
        let dim = self.theme.dim;
        let reach = self.swipe_reach();
        // Drawn progress eases toward the swipe's, so bursts of wheel read
        // as one movement; let go, it eases back to nothing.
        let target = if sw.released { 0.0 } else { (sw.far.abs() / reach).clamp(0.0, 1.0) };
        let now = crate::clock::now();
        let dt = sw.drawn.map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f32()).min(0.1);
        let mut shown = sw.shown + (target - sw.shown) * (1.0 - (-FOLLOW * dt).exp());
        if (target - shown).abs() < 0.002 || self.motion.reduced() {
            shown = target;
        }
        if let Some(s) = w.swipe.as_mut() {
            s.shown = shown;
            s.drawn = Some(now);
        }
        let progress = shown;
        let fired = sw.fired;
        let live = sw.dest != Dest::Nowhere;
        let fade_out = 1.0 - (idle.as_secs_f32() / LINGER.as_secs_f32()).clamp(0.0, 1.0);
        let a = if fired { fade_out } else { progress * fade_out.max(0.35) };
        if a <= 0.01 {
            return;
        }
        let back = sw.far > 0.0;
        let lit = fired && live;
        let page = w.page;
        let icon = if sw.dest == Dest::CloseTab { nus_render::text::icons::CLOSE } else if back { nus_render::text::icons::BACK } else { nus_render::text::icons::FORWARD };
        let isz = self.px(16.0);
        let mark = if live { ink } else { dim };
        scene.layer(Some(page));
        match look {
            SwipeLook::Arrow | SwipeLook::Off => {
                let d = self.px(36.0);
                let inset = self.px(12.0) + self.px(24.0) * progress;
                let x = if back { page.x + inset } else { page.right() - inset - d };
                let y = page.y + (page.h - d) * 0.5;
                let r = Rect::new(x.round(), y.round(), d, d);
                // A hard shadow, the disc, a ring for the distance, the arrow.
                scene.push(nus_render::Instance::rounded(Rect::new(r.x + self.px(2.0), r.y + self.px(2.0), d, d), d / 2.0, fade(ink, 0.5 * a)));
                scene.push(nus_render::Instance::rounded(r, d / 2.0, fade(if lit { signal } else { paper }, a)));
                scene.push(nus_render::Instance::stroke(r, d / 2.0, self.px(1.5), fade(mark, a), None, 0.0));
                if !fired && live {
                    // The distance, as a bar under the disc.
                    scene.rect(Rect::new(r.x, r.bottom() + self.px(6.0), d * progress, self.px(2.0)), fade(signal, a));
                }
                self.fonts.draw_icon(scene, icon, isz, r.x + ((d - isz) / 2.0).round(), r.y + ((d - isz) / 2.0).round(), fade(if lit { on_signal } else { mark }, a));
            }
            SwipeLook::Card => {
                let st = nus_render::Style { color: fade(if lit { on_signal } else { mark }, a), ..self.label_strong() };
                let words = sw.dest.words(back);
                let tw = self.fonts.measure(st, words);
                let pad = self.px(12.0);
                let (cw, ch) = (pad * 2.0 + isz + self.px(8.0) + tw, self.px(38.0));
                let inset = self.px(12.0) + self.px(24.0) * progress;
                let x = if back { page.x + inset } else { page.right() - inset - cw };
                let y = page.y + (page.h - ch) * 0.5;
                let r = Rect::new(x.round(), y.round(), cw.round(), ch);
                scene.rect(Rect::new(r.x + self.px(2.0), r.y + self.px(2.0), r.w, r.h), fade(ink, 0.5 * a));
                scene.rect(r, fade(if lit { signal } else { paper }, a));
                scene.outline(r, self.px(1.5), fade(mark, a));
                if !fired && live {
                    // The distance, filling the card's foot.
                    scene.rect(Rect::new(r.x, r.bottom() - self.px(3.0), r.w * progress, self.px(3.0)), fade(signal, a));
                }
                let iy = r.y + ((ch - isz) / 2.0).round();
                self.fonts.draw_icon(scene, icon, isz, r.x + pad, iy, st.color);
                self.fonts.draw(scene, st, r.x + pad + isz + self.px(8.0), r.y + ch / 2.0 + st.px * 0.36, words);
            }
            SwipeLook::Edge => {
                // A band down the edge the fingers pull from, as wide as
                // the swipe has come; signal once it fires.
                let bw = (self.px(4.0) + self.px(28.0) * progress).round();
                let x = if back { page.x } else { page.right() - bw };
                let band = Rect::new(x, page.y, bw, page.h);
                let color = if lit { signal } else if live { ink } else { dim };
                scene.rect(band, fade(color, a * if lit { 0.9 } else { 0.18 + 0.4 * progress }));
                scene.rect(Rect::new(if back { band.right() - self.px(2.0) } else { band.x }, page.y, self.px(2.0), page.h), fade(color, a));
                let ix = if back { band.right() + self.px(8.0) } else { band.x - self.px(8.0) - isz };
                self.fonts.draw_icon(scene, icon, isz, ix.round(), (page.y + (page.h - isz) / 2.0).round(), fade(mark, a));
            }
        }
        scene.layer(None);
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::{poll_swipe, return_tab, Duration, Instant, HOLD};

    #[test]
    fn a_busy_frame_consumes_a_waiting_page_reply_only_once() {
        let start = Instant::now();
        let mut pending = Some((900.0, start));
        let late = start + HOLD + Duration::from_millis(100);
        assert_eq!(poll_swipe(&mut pending, late, false, true), Some(900.0));
        assert_eq!(poll_swipe(&mut pending, late, false, true), None);
    }

    #[test]
    fn a_reply_cannot_reactivate_cancelled_or_expired_input() {
        let start = Instant::now();
        let mut pending = Some((-900.0, start));
        assert_eq!(poll_swipe(&mut pending, start, false, false), None);
        assert!(pending.is_some());
        assert_eq!(poll_swipe(&mut pending, start + HOLD, false, false), None);
        assert_eq!(poll_swipe(&mut pending, start + HOLD, false, true), None);
        pending = Some((-900.0, start));
        assert_eq!(poll_swipe(&mut pending, start, true, true), None);
        assert_eq!(poll_swipe(&mut pending, start, false, true), None);
    }

    #[test]
    fn back_uses_the_opener_even_after_a_switch_or_reorder() {
        let before = [(3, 88), (0, 12), (1, 42)];
        let after = [(1, 88), (2, 42), (0, 12)];
        assert_eq!(return_tab(Some(42), before.into_iter()), Some(1));
        assert_eq!(return_tab(Some(42), after.into_iter()), Some(2));
    }

    #[test]
    fn a_missing_opener_never_turns_into_an_unrelated_tab() {
        let remaining = [(2, 88), (1, 12)];
        assert_eq!(return_tab(Some(42), remaining.into_iter()), None);
        assert_eq!(return_tab(None, remaining.into_iter()), Some(2));
        assert_eq!(return_tab(None, std::iter::empty()), None);
    }
}
