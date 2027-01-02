//! Pane controls. A lone shell offers its splits (another shell, in the
//! same folder, or a page) the same way. For a split tab: nothing is drawn until the pointer
//! nears a pane's top-right corner; then five glyphs bloom out of it, one
//! after another, on a proximity field (closer is clearer) — MOVE (drag
//! onto a sidebar row to make it that tab's other pane, or onto NEW TAB),
//! SWAP, SOLO (this pane alone, the other parked), TO A TAB, CLOSE — and
//! fade as the pointer leaves. Never persistent. The rule between the
//! panes lights in the signal as the pointer nears it and drags to
//! resize. TABS · PANE CONTROLS: NEAR, or NEVER.

use crate::app::{Caps, App, Pane, SideHit};
use crate::director::Op;
use nus_render::text::icons;
use nus_render::theme::metric as m;
use nus_render::{Rect, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Controls {
    /// Bloom as the pointer nears the corner.
    #[default]
    Near,
    Never,
}

/// How far from the corner the field reaches, logical px.
pub const REACH: f32 = 150.0;

/// A smooth step, 1 at the corner and 0 at the reach.
fn field(d: f32, reach: f32) -> f32 {
    let t = (d / reach).clamp(0.0, 1.0);
    let t = 1.0 - t;
    t * t * (3.0 - 2.0 * t)
}

/// Distance from a point to a rect (0 inside).
fn dist(r: Rect, x: f32, y: f32) -> f32 {
    let dx = (r.x - x).max(0.0).max(x - r.right());
    let dy = (r.y - y).max(0.0).max(y - r.bottom());
    (dx * dx + dy * dy).sqrt()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaneHit {
    Swap,
    Solo(bool),
    ToTab(bool),
    Close(bool),
    /// The move handle: press and drag onto a sidebar row.
    Move(bool),
    /// A lone pane: a shell beside it, or a page.
    SplitShell,
    SplitPage,
    /// This pane kept beside every tab (anchor.rs); the anchor let go; closed.
    Anchor(bool),
    Unanchor,
    CloseAnchor,
}

impl PaneHit {
    /// What it does, for its tooltip.
    fn tip(self, solo: bool) -> String {
        let side = |r: bool| if r { "right" } else { "left" };
        match self {
            PaneHit::Move(_) => "Move · drag onto a tab in the sidebar, or onto NEW TAB".into(),
            PaneHit::Swap => "Swap sides".into(),
            PaneHit::Solo(r) => if solo { "Show both panes".into() } else { format!("Only the {} pane · the other waits", side(r)) },
            PaneHit::ToTab(r) => format!("The {} pane into a tab of its own", side(r)),
            PaneHit::Close(r) => format!("Close the {} pane · what runs there stops", side(r)),
            PaneHit::SplitShell => "Split · a shell beside this one, in the same folder".into(),
            PaneHit::SplitPage => "Split · a page beside this one".into(),
            PaneHit::Anchor(_) => "Anchor · keep this pane beside every tab".into(),
            PaneHit::Unanchor => "Let go · back into a tab of its own".into(),
            PaneHit::CloseAnchor => "Close the anchored pane · what runs there stops".into(),
        }
    }
}

/// Minimum width of either side of a split, logical px.
pub const MIN_SIDE: f32 = 240.0;

impl App {
    /// The width of the right pane for tab `i`, from its own setting or
    /// the metric, kept inside the content.
    pub(crate) fn split_width(&self, i: usize, content_w: f32) -> f32 {
        let want = self.tabs.get(i).and_then(|t| t.split_w).map(|w| self.px(w)).unwrap_or(self.px(m::SPLIT));
        let min = self.px(MIN_SIDE);
        want.clamp(min, (content_w - min - self.px(m::STRUCTURE)).max(min))
    }

    /// The rule between a split tab's panes, as a grab zone.
    pub(crate) fn split_divider_at(&self, x: f32, y: f32) -> bool {
        if !self.behavior.pane_divider || self.tiling_shown() || self.peeking().is_some() {
            return false;
        }
        let Some(tab) = self.tabs.get(self.active) else { return false };
        let Some(r) = tab.right.as_ref() else { return false };
        if tab.solo || self.width_class() == crate::app::Width::Narrow {
            return false;
        }
        let rr = r.rect();
        let rule_x = rr.x - self.px(m::STRUCTURE);
        (x - rule_x).abs() <= self.px(6.0) && y >= rr.y && y <= rr.bottom()
    }

    /// Follow a divider drag: the right pane's width, remembered per tab.
    pub(crate) fn split_drag_to(&mut self, x: f32) {
        let c = self.content_rect();
        let scale = self.scale.max(0.1);
        let i = self.active;
        let w = ((c.right() - x) / scale).clamp(MIN_SIDE, (c.w / scale - MIN_SIDE).max(MIN_SIDE));
        if let Some(t) = self.tabs.get_mut(i) {
            t.split_w = Some(w);
        }
        self.layout();
        self.resize_due = Some(crate::clock::now() + std::time::Duration::from_millis(60));
    }

    pub(crate) fn swap_panes(&mut self) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        self.direct(Op::Swap { tab });
    }

    /// One pane alone in the tab; the other waits off screen. Again undoes.
    pub(crate) fn solo_pane(&mut self, right: bool) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let solo = !(t.solo && t.focus_right == right);
        let right = if solo { right } else { t.focus_right };
        self.direct(Op::Solo { tab: t.id, solo, right });
    }

    /// Close one pane of a split: the other keeps the tab.
    pub(crate) fn close_pane(&mut self, right: bool) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        self.direct(Op::Kill { tab, right });
    }

    /// A pane of the active tab leaves into a tab of its own, right after.
    pub(crate) fn detach_pane(&mut self, right: bool) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        self.direct(Op::ToTab { tab, right });
    }

    /// Take a pane out of tab `i`; the other pane keeps the tab. None
    /// when the tab isn't split (a lone pane stays where it is).
    pub(crate) fn take_pane(&mut self, i: usize, right: bool) -> Option<Pane> {
        let tab = self.tabs.get_mut(i)?;
        let r = tab.right.take()?;
        tab.focus_right = false;
        tab.solo = false;
        if right {
            Some(r)
        } else {
            Some(std::mem::replace(&mut tab.left, r))
        }
    }

    /// Insert a tab at `at`, keeping the indexes that point past it right.
    pub(crate) fn insert_tab_at(&mut self, at: usize, tab: crate::app::Tab) {
        let had = !self.tabs.is_empty();
        let at = at.min(self.tabs.len());
        self.tabs.insert(at, tab);
        for t in self.mru.iter_mut() {
            if *t >= at {
                *t += 1;
            }
        }
        self.selected = self.selected.iter().map(|&t| if t >= at { t + 1 } else { t }).collect();
        if let Some(p) = self.pip.as_mut() {
            if p.tab >= at {
                p.tab += 1;
            }
        }
        if had && self.active >= at {
            self.active += 1;
        }
    }

    /// Drop a dragged pane onto tab `target`: it becomes that tab's other
    /// pane when there's room. Same tab, or a full one: nothing moves.
    pub(crate) fn move_pane_to(&mut self, from: usize, right: bool, target: usize) {
        let (Some(f), Some(t)) = (self.tabs.get(from).map(|t| t.id), self.tabs.get(target).map(|t| t.id)) else { return };
        self.direct(Op::Join { from: f, right, to: t, side_right: true });
    }

    /// The corner's field: 0 far away, 1 at the cluster.
    fn corner_field(&self, r: Rect, n: f32) -> f32 {
        let (mx, my) = self.mouse;
        if !self.window_focused || !r.contains(mx, my) && dist(r, mx, my) > self.px(REACH) {
            return 0.0;
        }
        let cell = self.px(22.0);
        let cy = r.y + self.px(36.0) + self.px(4.0);
        let bar = Rect::new(r.right() - self.px(6.0) - n * cell, cy, n * cell, cell);
        field(dist(bar, mx, my), self.px(REACH))
    }

    /// The glyphs at a pane's top-right, on the field; hits into
    /// `self.pane_hits` once they're legible.
    pub(crate) fn draw_pane_controls(&mut self, scene: &mut Scene, r: Rect, right: bool, split: bool) {
        if self.behavior.pane_controls == Controls::Never || self.focus {
            return;
        }
        // Alone, a pane offers its two splits: a shell (a terminal's
        // multiplexing, with the cursor) and a page. Split, the five below.
        let lone_shell = !split && !crate::private::enabled() && self.tabs.get(self.active).is_some_and(|t| matches!(t.left, Pane::Term(_)));
        use crate::app::IconMotion as Mo;
        let items: Vec<((&'static str, &'static str), PaneHit, Mo)> = if split && self.anchor_lent_here() {
            // The anchor on the right: let go, or close. Beside it, the
            // tab's own pane can take its place or close.
            if right {
                vec![(icons::ANCHOR, PaneHit::Unanchor, Mo::Bob), (icons::CLOSE, PaneHit::CloseAnchor, Mo::Spin(90.0))]
            } else {
                vec![(icons::ANCHOR, PaneHit::Anchor(false), Mo::Bob), (icons::CLOSE, PaneHit::Close(false), Mo::Spin(90.0))]
            }
        } else if split {
            vec![
                (icons::ARROWS_OUT, PaneHit::Move(right), Mo::Still),
                (icons::SWAP, PaneHit::Swap, Mo::Spin(180.0)),
                (icons::SOLO, PaneHit::Solo(right), Mo::Pop),
                (icons::TO_TAB, PaneHit::ToTab(right), Mo::Bob),
                (icons::ANCHOR, PaneHit::Anchor(right), Mo::Bob),
                (icons::CLOSE, PaneHit::Close(right), Mo::Spin(90.0)),
            ]
        } else if lone_shell {
            vec![(icons::TERMINAL, PaneHit::SplitShell, Mo::Pop), (icons::GLOBE, PaneHit::SplitPage, Mo::Pop), (icons::ANCHOR, PaneHit::Anchor(false), Mo::Bob)]
        } else {
            // A lone page's corner is the site's own; it stays clear.
            return;
        };
        let n = items.len() as f32;
        let k = if self.pane_drag.is_some() && split { 1.0 } else { self.corner_field(r, n) };
        if k <= 0.02 {
            return;
        }
        let t = self.theme.clone();
        let ink = t.ink;
        let isz = self.px(12.0);
        let cell = self.px(22.0);
        let cy = r.y + self.px(36.0) + self.px(4.0);
        let cx0 = r.right() - self.px(6.0) - n * cell;
        // A soft paper wash under the glyphs so they read over anything,
        // no box; it fades with the field.
        let wash = Rect::new(cx0 - self.px(4.0), cy - self.px(2.0), n * cell + self.px(8.0), cell + self.px(4.0));
        scene.push(nus_render::Instance::rounded(wash, self.px(6.0), crate::app::fade(self.paper(), 0.82 * k)));
        let solo = self.tabs.get(self.active).is_some_and(|t| t.solo);
        let last = items.len().saturating_sub(1);
        for (i, (icon, hit, motion)) in items.into_iter().enumerate() {
            // Each glyph blooms a beat after the one nearer the corner: the
            // field is a little further along for the ones at the far end.
            let stagger = 1.0 - (last - i) as f32 * 0.12;
            let ki = ((k - (1.0 - stagger)) / stagger).clamp(0.0, 1.0);
            if ki <= 0.01 {
                continue;
            }
            let rise = (1.0 - ki) * self.px(6.0);
            let c = Rect::new(cx0 + i as f32 * cell, cy, cell, cell);
            let on = matches!(hit, PaneHit::Solo(_)) && solo || hit == PaneHit::Unanchor;
            let color = crate::app::fade(if on { self.surface.signal } else { ink }, ki);
            self.icon_button(scene, icon, isz, c.x + (cell - isz) / 2.0, c.y + (cell - isz) / 2.0 + rise, color, c, crate::app::hover_key("pane", i + if right { 10 } else { 0 }), motion);
            if ki > 0.5 {
                self.pane_hits.push((c, hit));
                self.offer_tip(crate::app::hover_key("pane-tip", i + if right { 10 } else { 0 } + if split { 0 } else { 20 }), c, hit.tip(solo));
            }
        }
    }

    /// The rule between the panes: hairline ink, and the signal swelling
    /// under it as the pointer nears (or drags it).
    pub(crate) fn draw_split_rule(&mut self, scene: &mut Scene, rr: Rect) {
        let t = self.theme.clone();
        let rule = self.px(m::STRUCTURE);
        let x = rr.x - rule;
        scene.vline(x, rr.y, rr.h, rule, t.ink);
        if !self.behavior.pane_divider || self.focus {
            return;
        }
        let (mx, my) = self.mouse;
        let near = if self.split_drag { 1.0 } else if my >= rr.y && my <= rr.bottom() { field((mx - x).abs(), self.px(28.0)) } else { 0.0 };
        if near > 0.02 {
            let w = rule + self.px(2.0) * near;
            scene.rect(Rect::new(x - (w - rule) / 2.0, rr.y, w, rr.h), crate::app::fade(self.surface.signal, near));
        }
    }

    /// Is the pointer anywhere a pane control might change? (Redraw then.)
    pub(crate) fn near_pane_controls(&self, x: f32, y: f32) -> bool {
        let Some(tab) = self.tabs.get(self.active) else { return false };
        let reach = self.px(REACH) + self.px(40.0);
        let corner = |p: Rect| Rect::new(p.right() - self.px(130.0), p.y, self.px(130.0), self.px(70.0));
        let Some(r) = tab.right.as_ref() else { return matches!(tab.left, Pane::Term(_)) && dist(corner(tab.left.rect()), x, y) < reach };
        let rr = r.rect();
        let lr = tab.left.rect();
        let corner = |p: Rect| Rect::new(p.right() - self.px(130.0), p.y, self.px(130.0), self.px(70.0));
        dist(corner(lr), x, y) < reach || dist(corner(rr), x, y) < reach || (x - rr.x).abs() < self.px(40.0)
    }

    /// A click on the cluster; the move handle arms a drag. Returns true
    /// when taken.
    pub(crate) fn pane_click(&mut self, x: f32, y: f32) -> bool {
        let Some(&(_, hit)) = self.pane_hits.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match hit {
            PaneHit::Swap => self.swap_panes(),
            PaneHit::Solo(r) => self.solo_pane(r),
            PaneHit::ToTab(r) => self.detach_pane(r),
            PaneHit::Close(r) => self.close_pane(r),
            PaneHit::Anchor(r) => self.anchor_pane(r),
            PaneHit::Unanchor => self.unanchor(),
            PaneHit::CloseAnchor => self.close_anchor(),
            PaneHit::Move(r) => {
                self.pane_drag = Some((self.active, r, x, y));
                self.sidebar_hover = true;
            }
            PaneHit::SplitShell => {
                if let Some(tab) = self.tabs.get(self.active).map(|t| t.id) {
                    self.direct(Op::SplitShell { tab });
                    self.layout();
                }
            }
            PaneHit::SplitPage => {
                if let Some(tab) = self.tabs.get(self.active).map(|t| t.id) {
                    self.direct(Op::Split { tab });
                    self.layout();
                }
            }
        }
        self.dirty = true;
        true
    }

    /// The outline and the drop share the part of a tab the user can see.
    fn pane_row_target(&self, x: f32, y: f32) -> Option<(usize, Rect)> {
        if !self.sidebar_visible() || !self.showing_tab_rows() {
            return None;
        }
        let sb = self.list_rect();
        if !sb.contains(x, y) {
            return None;
        }
        let g = self.sidebar_geometry();
        g.rows.iter().find_map(|&(i, ry, rh)| {
            let cell = g.clip(sb, ry, rh)?;
            (cell.contains(x, y) && self.row_visible(i)).then_some((i, cell))
        })
    }

    /// Release with a pane in hand: onto a row, the NEW TAB row, or nowhere.
    pub(crate) fn pane_drop(&mut self, x: f32, y: f32) {
        let Some((from, right, x0, y0)) = self.pane_drag.take() else { return };
        if (x - x0).abs() + (y - y0).abs() < self.px(6.0) {
            return; // a click on the handle, not a drag
        }
        let what = crate::pane_mode::Dragging::Pane { tab: from, right };
        if let Some(dest) = self.dropped_outside() {
            // Out of the window: the pane becomes a tab and goes there.
            self.activate(from);
            if let Some(t) = self.tabs.get_mut(from) {
                t.focus_right = right && t.right.is_some();
            }
            self.send_focused(dest);
        } else if let Some(d) = self.drop_at(x, y, what) {
            self.apply_drop(what, d);
        } else if self.sidebar_visible() && self.sidebar_rect().contains(x, y) {
            if let Some((i, _)) = self.pane_row_target(x, y) {
                self.move_pane_to(from, right, i);
            } else if self.side_hits.iter().any(|(r, h)| *h == SideHit::NewShell && r.contains(x, y)) {
                self.activate(from);
                self.detach_pane(right);
            }
        }
        self.dirty = true;
    }

    /// The ghost while dragging a pane, and the row it would land on.
    pub(crate) fn draw_pane_drag(&mut self, scene: &mut Scene) {
        let Some((from, right, x0, y0)) = self.pane_drag else { return };
        let (mx, my) = self.mouse;
        if (mx - x0).abs() + (my - y0).abs() < self.px(6.0) {
            return;
        }
        self.draw_drop(scene, crate::pane_mode::Dragging::Pane { tab: from, right });
        let t = self.theme.clone();
        let ink = t.ink;
        let title = self.tabs.get(from).map(|tab| {
            let p = if right { tab.right.as_ref().unwrap_or(&tab.left) } else { &tab.left };
            match p {
                Pane::Term(t) => t.title.clone(),
                Pane::Web(w) => w.tab.shared.borrow().title.clone(),
                Pane::Settings(_) => "settings".into(),
                Pane::Hints(_) => "welcome".into(),
                Pane::Home(_) => "home".into(),
                Pane::Editor(e) => e.title(),
                Pane::Ports(_) => "ports".into(),
            Pane::Downloads(_) => "downloads".into(),
            }
        }).unwrap_or_default();
        let strong = self.label_strong();
        let text = self.fit(strong, title.caps(), self.px(200.0));
        let w = self.fonts.measure(strong, &text) + self.px(24.0);
        let ghost = Rect::new(mx + self.px(12.0), my - self.px(12.0), w, self.px(26.0));
        scene.layer(None);
        scene.rect(Rect::new(ghost.x + self.px(3.0), ghost.y + self.px(3.0), ghost.w, ghost.h), crate::app::fade(ink, 0.5));
        scene.rect(ghost, self.paper());
        scene.outline(ghost, self.px(m::STRUCTURE), ink);
        self.fonts.draw(scene, strong, ghost.x + self.px(12.0), ghost.y + self.px(17.0), &text);
        // The row under the pointer takes a signal outline when it has room.
        if let Some((i, cell)) = self.pane_row_target(mx, my) {
            let room = i != from && self.tabs[i].right.is_none();
            let inset = self.px(2.0).min(cell.h / 4.0);
            let r = Rect::new(cell.x + self.px(4.0), cell.y + inset, cell.w - self.px(8.0), cell.h - 2.0 * inset);
            scene.layer(Some(cell));
            scene.outline(r, self.px(m::STRUCTURE), if room { self.surface.signal } else { t.dim });
            scene.layer(None);
        }
        self.dirty = true;
    }
}
