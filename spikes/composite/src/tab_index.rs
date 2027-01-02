//! Index tab rows. Density is a property of the visible list, independent of
//! both the icon rail and the user's choice to turn off tab details.
use super::{App, SideHit, SidebarGeom};
use nus_render::text::icons;
use nus_render::{theme::metric as m, Instance, Rect, Scene, Style};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Metrics {
    pub dense: bool,
    root: f32,
    child: f32,
}

impl Metrics {
    fn fixed(height: f32) -> Self {
        Self {
            dense: false,
            root: height,
            child: height,
        }
    }

    // Decide using unscrolled, fully expanded heights. Neither animation nor
    // the compacted result feeds back into the threshold on the next frame.
    fn fit(scale: f32, roots: usize, children: usize, available: f32) -> Self {
        let root = (47.0 * scale).round();
        let child = (35.0 * scale).round();
        let dense = root * roots as f32 + child * children as f32 > available.max(0.0);
        if dense {
            let h = (33.0 * scale).round();
            Self {
                dense,
                root: h,
                child: h,
            }
        } else {
            Self { dense, root, child }
        }
    }

    pub(super) fn height(self, child: bool) -> f32 {
        if child {
            self.child
        } else {
            self.root
        }
    }
}

/// Zero-based sibling position, with no repeated letters on long branches.
pub(super) fn child_mark(mut index: usize) -> String {
    let mut letters = String::new();
    loop {
        letters.insert(0, (b'a' + (index % 26) as u8) as char);
        if index < 26 {
            return letters;
        }
        index = index / 26 - 1;
    }
}

impl SidebarGeom {
    pub(crate) fn tab_at(&self, list: Rect, x: f32, y: f32) -> Option<usize> {
        if !self.list(list).contains(x, y) {
            return None;
        }
        self.rows
            .iter()
            .find(|&&(_, top, h)| y >= top && y < top + h)
            .map(|r| r.0)
    }

    pub(crate) fn opening(&self, sb: Rect, active: usize) -> Option<Rect> {
        let &(_, y, h) = self.rows.iter().find(|r| r.0 == active)?;
        self.clip(sb, y, h)
    }
}

// Smallest adjustment exposing the activated row. Anchor its top if an
// assistant has more lines than the entire window can hold.
fn reveal(scroll: f32, top: f32, height: f32, window: f32) -> f32 {
    scroll.clamp((top + height - window).min(top), top)
}

// The row clip cuts off the page-facing end, including its stroke at radius zero.
fn tab_shape(row: Rect, right: bool, inset: f32, radius: f32, stroke: f32) -> (Rect, f32) {
    let width = row.w - inset;
    let radius = radius.max(0.0).min(row.h * 0.5).min(width);
    let overhang = radius.max(stroke);
    let x = if right {
        row.x - overhang
    } else {
        row.x + inset
    };
    (Rect::new(x, row.y, width + overhang, row.h), radius)
}

impl App {
    // In the icon rail Notes opens a picker and leaves the tabs in place.
    pub(crate) fn showing_tab_rows(&self) -> bool {
        self.side_page == crate::files::SidePage::Tabs
            || (self.sidebar_icons() && self.side_page == crate::files::SidePage::Notes)
    }

    pub(crate) fn sidebar_geometry(&self) -> SidebarGeom {
        let sb = self.list_rect();
        let icons = self.sidebar_icons();
        let pinned: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.pinned && !t.hatch && !self.pins.owns(t.id))
            .map(|(i, _)| i)
            .collect();
        let pinned_h = if pinned.is_empty() {
            0.0
        } else if icons {
            self.compact_pin_h() * pinned.len() as f32
        } else {
            self.header_h()
        };
        let top = sb.y + self.side_header_h() + self.pins_height() + pinned_h;
        let foot_y = sb.bottom() - self.sidebar_footer_h();
        let tail = if icons {
            0.0
        } else {
            self.folders_reach()
                + if self.header.next_row {
                    self.px(m::ROW_H)
                } else {
                    0.0
                }
        };
        let mut rows = Vec::with_capacity(self.tabs.len());
        let mut roots = 0;
        let mut extra = 0.0;
        for (i, tab) in self.tabs.iter().enumerate() {
            if tab.pinned || tab.peek.is_some() || tab.hatch || !self.row_visible(i) {
                continue;
            }
            roots += usize::from(tab.parent.is_none());
            let ledger = self.ledger_h(tab);
            extra += ledger;
            rows.push((i, 0.0, ledger));
        }
        let metrics = if icons {
            Metrics::fixed(self.compact_pin_h())
        } else if !self.tab_state_on() {
            Metrics::fixed(self.px(m::ROW_H))
        } else {
            Metrics::fit(
                self.scale,
                roots,
                rows.len() - roots,
                foot_y - top - tail - extra,
            )
        };
        let mut reach = 0.0;
        for (i, y, h) in &mut rows {
            let tab = &self.tabs[*i];
            *y = top + reach - self.sidebar_scroll;
            *h += metrics.height(tab.parent.is_some());
            if let Some(a) = self
                .row_anims
                .get(&tab.id)
                .filter(|a| a.active() && a.target() == 1.0)
            {
                *h = (*h * a.value()).round();
            }
            reach += *h;
        }
        let next_y = top + reach - self.sidebar_scroll;
        SidebarGeom {
            pinned,
            pinned_h,
            rows,
            foot_y,
            next_y,
            top,
            reach: reach + tail,
            metrics,
        }
    }

    /// Reveal on activation and reflow. Scrolling by hand does not change the
    /// unscrolled anchor, so an intentional scroll away stays where it was.
    pub(crate) fn visible_sidebar(&mut self) -> SidebarGeom {
        let mut g = self.sidebar_geometry();
        let mut scroll = self.sidebar_scroll.clamp(0.0, g.scroll_max());
        let window = (g.foot_y - g.top).max(0.0);
        if let Some(&(_, y, h)) = g.rows.iter().find(|r| r.0 == self.active) {
            let top = (y - g.top + self.sidebar_scroll).round();
            let anchor = (self.tabs[self.active].id, top, h, window);
            if self.sidebar_anchor != Some(anchor) && window > 0.0 {
                self.sidebar_anchor = Some(anchor);
                scroll = reveal(scroll, top, h, window).clamp(0.0, g.scroll_max());
                self.glide_stop(crate::scrolling::Glider::Sidebar);
            }
        } else {
            self.sidebar_anchor = None;
        }
        let delta = self.sidebar_scroll - scroll;
        if delta != 0.0 {
            self.sidebar_scroll = scroll;
            g.next_y += delta;
            for row in &mut g.rows {
                row.1 += delta;
            }
        }
        g
    }

    /// Mix the list tint into the paper itself. Blending a tint over thin
    /// paper would make the list more opaque than the rest of the sidebar.
    pub(super) fn draw_index_ground(&self, scene: &mut Scene, g: &SidebarGeom, sb: Rect) {
        let list = g.list(sb);
        if list.h <= 0.0 {
            return;
        }
        let paper = self.paper();
        let rail = crate::surface::mix(paper, self.theme.ink, 0.045);
        self.chrome_ground(scene, list, rail);
    }

    /// Both sidebar layouts clip the full tab to the visible part of its row.
    pub(crate) fn draw_index_outline(&self, scene: &mut Scene, row: Rect) {
        let stroke = self.px(1.0);
        let inset = self.px(5.0);
        if row.h < 2.0 * stroke || row.w <= inset {
            return;
        }
        let right = self.sidebar_right();
        let (outside, radius) = tab_shape(
            row,
            right,
            inset,
            self.px(self.surface.shell_radius),
            stroke,
        );
        let paper = self.paper();
        if self.ground_alpha(true) >= 1.0 {
            scene.push(Instance::rounded(outside, radius, paper));
        } else {
            // Translucent paper must replace the rail. Fit rectangular grounds
            // under the curved stroke so the corners retain the rail tint.
            let arc = radius.ceil();
            let mut body = outside;
            body.w -= arc;
            if !right {
                body.x += arc;
            }
            self.chrome_ground(scene, body, paper);
            for i in 0..arc as u32 {
                let dx = radius - i as f32 - 0.5;
                let dy = (radius - (radius * radius - dx * dx).sqrt()).round();
                let x = if right {
                    outside.right() - 1.0 - i as f32
                } else {
                    outside.x + i as f32
                };
                self.chrome_ground(
                    scene,
                    Rect::new(x, row.y + dy, 1.0, row.h - 2.0 * dy),
                    paper,
                );
            }
        }
        scene.push(Instance::stroke(
            outside,
            radius,
            stroke,
            self.theme.ink,
            None,
            0.0,
        ));
    }

    pub(super) fn draw_sidebar_rule(
        &self,
        scene: &mut Scene,
        x: f32,
        bounds: Rect,
        opening: Option<Rect>,
    ) {
        let width = self.px(m::STRUCTURE);
        scene.layer(None);
        if let Some(r) = opening.filter(|_| self.settings_view.is_none()) {
            let edge = self.px(1.0).min(r.h * 0.5);
            scene.vline(x, bounds.y, r.y + edge - bounds.y, width, self.theme.ink);
            scene.vline(
                x,
                r.bottom() - edge,
                bounds.bottom() - r.bottom() + edge,
                width,
                self.theme.ink,
            );
            // This strip is outside the sliding sheet, over its shadow.
            self.chrome_ground(
                scene,
                Rect::new(x, r.y + edge, width, r.h - 2.0 * edge),
                self.paper(),
            );
        } else {
            scene.vline(x, bounds.y, bounds.h, width, self.theme.ink);
        }
    }

    pub(super) fn draw_index_label(
        &mut self,
        scene: &mut Scene,
        row: Rect,
        label: &str,
        depth: usize,
        active: bool,
        signal: nus_render::Color,
    ) -> f32 {
        let cy = row.y + (row.h * 0.5).round();
        let short = label.rsplit('·').next().unwrap_or(label);
        let style = if active {
            self.label_strong()
        } else {
            self.label()
        };
        let width = self
            .px(22.0)
            .max(self.fonts.measure(style, short) + self.px(5.0));
        let indent = if depth == 0 {
            0.0
        } else {
            self.px(22.0 + (depth - 1) as f32 * 10.0)
        };
        let mut x = row.x + self.px(11.0);
        if row.w < self.px(132.0) {
            return x;
        }
        let indent = indent.min((row.w - self.px(168.0)).max(0.0));
        if indent > self.px(12.0) {
            let branch = x + self.px(10.0);
            let stroke = self.px(1.0);
            let c = if active {
                signal
            } else {
                super::fade(self.theme.ink, 0.22)
            };
            scene.vline(branch, row.y + stroke, cy - row.y, stroke, c);
            scene.hline(branch, cy, indent - self.px(12.0), stroke, c);
        }
        x += indent;
        let fg = if active {
            let fill = crate::surface::mix(
                signal,
                self.theme.ink,
                (1.0 - self.tint_anim.value()) * 0.25,
            );
            let h = self.px(19.0);
            scene.rect(Rect::new(x, cy - (h / 2.0).round(), width, h), fill);
            self.on_fill(fill)
        } else {
            self.theme.dim
        };
        let tx = x + ((width - self.fonts.measure(style, short)) * 0.5).round();
        self.fonts.draw(
            scene,
            Style { color: fg, ..style },
            tx,
            cy + self.px(4.0),
            short,
        );
        x + width + self.px(8.0)
    }

    /// Keep both slots stable. Hover changes the close glyph's visibility,
    /// never the caret's action or the width available to the title.
    pub(super) fn draw_index_controls(
        &mut self,
        scene: &mut Scene,
        i: usize,
        row: Rect,
        clip: Rect,
        close: bool,
        expanded: Option<bool>,
    ) -> f32 {
        let width = self.px(if row.w < self.px(156.0) { 21.0 } else { 26.0 });
        let mut right = row.right() - self.px(if self.sidebar_right() { 6.0 } else { 4.0 });
        for action in [Some(SideHit::Close(i)), expanded.map(|_| SideHit::Fold(i))]
            .into_iter()
            .flatten()
        {
            let r = Rect::new(right - width, row.y, width, row.h);
            right = r.x;
            if matches!(action, SideHit::Close(_)) && !close {
                continue;
            }
            let hit = r.intersect(&clip);
            if hit.h <= 0.0 {
                continue;
            }
            let hot = hit.contains(self.mouse.0, self.mouse.1);
            let icon = match action {
                SideHit::Close(_) => icons::CLOSE,
                _ if expanded == Some(true) => icons::CARET_DOWN,
                _ => icons::CARET_RIGHT,
            };
            let size = self.px(13.0);
            let x = r.x + ((width - size) * 0.5).round();
            let y = r.y + ((row.h - size) * 0.5).round();
            if hot {
                scene.push(Instance::rounded(
                    Rect::new(
                        x - self.px(4.0),
                        y - self.px(4.0),
                        size + self.px(8.0),
                        size + self.px(8.0),
                    ),
                    self.px(4.0),
                    self.theme.tint,
                ));
            }
            self.fonts.draw_icon(
                scene,
                icon,
                size,
                x,
                y,
                if hot { self.theme.ink } else { self.theme.dim },
            );
            self.side_hits.push((hit, action));
        }
        right - self.px(4.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_corners_follow_the_frame_and_keep_the_page_edge_open() {
        let row = Rect::new(100.0, 30.0, 48.0, 33.0);
        for (setting, expected) in [(0.0, 0.0), (8.0, 8.0), (24.0, 16.5)] {
            let (left, lr) = tab_shape(row, false, 5.0, setting, 1.0);
            let (right, rr) = tab_shape(row, true, 5.0, setting, 1.0);
            assert_eq!((lr, rr), (expected, expected));
            assert_eq!(left.x, row.x + 5.0);
            assert_eq!(right.right(), row.right() - 5.0);
            assert!(left.right() - row.right() >= expected.max(1.0));
            assert!(row.x - right.x >= expected.max(1.0));
        }
    }

    #[test]
    fn child_labels_stay_distinct_on_long_branches() {
        for (position, label) in [
            (0, "a"),
            (25, "z"),
            (26, "aa"),
            (27, "ab"),
            (51, "az"),
            (52, "ba"),
            (701, "zz"),
            (702, "aaa"),
        ] {
            assert_eq!(child_mark(position), label);
        }
    }

    #[test]
    fn dense_only_after_the_last_available_pixel() {
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            let need = (47.0 * scale).round() * 7.0 + (35.0 * scale).round() * 2.0;
            let normal = Metrics::fit(scale, 7, 2, need);
            assert!(!normal.dense);
            let dense = Metrics::fit(scale, 7, 2, need - 1.0);
            assert!(dense.dense);
            assert_eq!(dense.root, (33.0 * scale).round());
            assert_eq!(dense.root, dense.child);
            assert!(!Metrics::fit(scale, 7, 0, need - 1.0).dense);
        }
    }

    #[test]
    fn reveal_the_active_row_without_recentering_or_losing_the_top() {
        assert_eq!(reveal(120.0, 140.0, 33.0, 100.0), 120.0);
        assert_eq!(reveal(120.0, 88.0, 33.0, 100.0), 88.0);
        assert_eq!(reveal(0.0, 330.0, 33.0, 100.0), 263.0);
        assert_eq!(reveal(0.0, 66.0, 135.0, 100.0), 66.0);
    }
}
