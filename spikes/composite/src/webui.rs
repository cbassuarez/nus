//! The page's chrome that isn't the page: the permission band, <select> popups composited over the page, the downloads list in
//! the footer, sleeping and archiving of idle tabs, and history for the
//! address palette.

use std::time::Instant;

use nus_render::text::Style;
use nus_render::{Rect, Scene};

use crate::app::{Caps, hover_key, App, IconMotion, Pane, WebPane};
use nus_render::theme::metric as m;

impl WebPane {
    // During resize keep the last paint at its actual size, including overscroll.
    pub(crate) fn painted_rect(&self, painted: (u32, u32)) -> Rect {
        let (w, h) = (painted.0 as f32, painted.1 as f32);
        let page = self.page;
        let snapped = w == 0.0 || h == 0.0 || ((w - page.w).abs() <= 1.0 && (h - page.h).abs() <= 1.0);
        let (w, h) = if snapped { (page.w, page.h) } else { (w, h) };
        Rect::new(page.x, page.y - self.bounce_y, w, h)
    }

    /// Paint and hit testing must use the same bounds. WebKit lends the
    /// entire view, so its return button is centered in the vacant pane.
    pub(crate) fn pip_notice_rect(&self, scale: f32) -> Option<Rect> {
        if self.reader.is_some() || self.still.is_some() { return None; }
        let s = self.tab.shared.borrow();
        if !s.pip_source { return None; }
        let area = if let Some(native) = &s.native {
            if !native.in_pip() { return None; }
            self.page
        } else {
            let v = s.video.as_ref()?;
            let drawn = self.painted_rect(s.paint_size);
            video_rect(self.page, drawn, v)?
        };
        let w = area.w.min(232.0 * scale);
        let h = area.h.min(44.0 * scale);
        if w < 36.0 * scale || h < 28.0 * scale { return None; }
        Some(Rect::new(area.x + (area.w - w) * 0.5, area.y + (area.h - h) * 0.5, w, h))
    }
}

fn video_rect(page: Rect, drawn: Rect, v: &crate::browser::Video) -> Option<Rect> {
    if !(v.vw > 0.0 && v.vh > 0.0 && v.w > 0.0 && v.h > 0.0) { return None; }
    let (sx, sy) = (drawn.w / v.vw, drawn.h / v.vh);
    let rect = Rect::new(drawn.x + v.x * sx, drawn.y + v.y * sy, v.w * sx, v.h * sy);
    if ![rect.x, rect.y, rect.w, rect.h].into_iter().all(f32::is_finite) { return None; }
    let visible = rect.intersect(&page).intersect(&drawn);
    (visible.w > 0.0 && visible.h > 0.0).then_some(visible)
}

impl App {
    pub(crate) fn draw_pip_notice(&mut self, scene: &mut Scene, button: Rect) {
        scene.layer(Some(button));
        let ink = self.theme.ink;
        scene.rect(button, self.theme.page);
        scene.outline(button, self.px(m::STRUCTURE), ink);
        let icon = self.px(18.0);
        let style = self.ui_strong();
        let text = self.fit_as_is(style, "Return video to page", (button.w - self.px(48.0)).max(0.0));
        let width = self.fonts.measure_as_is(style, &text);
        let x = button.x + (button.w - width - icon - self.px(8.0)) * 0.5;
        let cy = button.y + button.h * 0.5;
        self.fonts.draw_icon(scene, nus_render::text::icons::PIP, icon, x, cy - icon * 0.5, ink);
        self.fonts.draw_as_is(scene, style, x + icon + self.px(8.0), cy + style.px * 0.35, &text);
        scene.layer(None);
    }

    /// Ctrl+Shift+F: find in whichever pane has focus.
    pub(crate) fn search_open(&mut self) {
        self.open_find();
    }

    /// The permission band, the select popup and the site panel, over a
    /// page.
    pub(crate) fn draw_web_overlays(&mut self, scene: &mut Scene, w: &mut WebPane) {
        self.draw_swipe(scene, w);
        self.draw_overlay(scene, w);
        self.draw_site_panel(scene, w);
        self.draw_page_popups(scene, w);
        self.draw_hands(scene, w);
        self.draw_dedupe_band(scene, w);
    }

    /// Browser widgets shared by the main and Little windows.
    pub(crate) fn draw_page_popups(&mut self, scene: &mut Scene, w: &mut WebPane) {
        let t = self.theme.clone();
        let ink = t.ink;
        let label = self.label();
        let strong = self.label_strong();
        let page = w.page;
        // <select> and friends: the popup widget's texture at its rect.
        let (select_bind, select_rect, shown) = {
            let s = w.tab.shared.borrow();
            (s.select.bind.clone(), s.select.rect, s.select.shown)
        };
        if shown {
            if let Some(b) = select_bind {
                let sc = self.scale;
                let r = Rect::new(page.x + select_rect.0 as f32 * sc, page.y + select_rect.1 as f32 * sc, select_rect.2 as f32 * sc, select_rect.3 as f32 * sc);
                scene.texture(r, b, Some(page));
                scene.layer(None);
            }
        }
        // Permission band: "<origin> asks for camera · ALLOW · DENY".
        w.perm_hits.clear();
        let ask = {
            let s = w.tab.shared.borrow();
            s.permission.as_ref().map(|a| (a.origin.clone(), a.what.clone()))
        };
        if let Some((origin, what)) = ask {
            let bh = self.header_h();
            let br = Rect::new(page.x, page.y, page.w, bh);
            scene.rect(br, ink);
            let inv = Style { color: t.paper, ..strong };
            let inv_l = Style { color: t.paper, ..label };
            let by = br.y + self.px(m::HEADER_PAD_Y) + self.px(m::UI_PX) - self.px(3.0);
            let host = crate::sites::permission_origin(&origin).unwrap_or(origin).caps();
            let mut x = br.x + self.px(m::HEADER_PAD_X);
            x += self.fonts.draw(scene, inv, x, by, &host) + self.px(10.0);
            x += self.fonts.draw(scene, inv_l, x, by, &format!("ASKS FOR {}", what.caps())) + self.px(18.0);
            for (word, allow) in [("ALLOW", true), ("DENY", false)] {
                let ww = self.fonts.measure(inv, word) + self.px(20.0);
                let chip = Rect::new(x, br.y + self.px(6.0), ww, bh - self.px(12.0));
                scene.outline(chip, self.px(m::HAIRLINE), t.paper);
                if allow {
                    scene.rect(Rect::new(chip.x + self.px(1.0), chip.y + self.px(1.0), chip.w - self.px(2.0), chip.h - self.px(2.0)), self.surface.signal);
                }
                self.fonts.draw(scene, inv, x + self.px(10.0), by, word);
                w.perm_hits.push((chip, allow));
                x += ww + self.px(8.0);
            }
        }
    }

    fn draw_dedupe_band(&mut self, scene: &mut Scene, w: &mut WebPane) {
        let t = self.theme.clone();
        let ink = t.ink;
        let strong = self.label_strong();
        let page = w.page;
        // Dedupe band: this page is open in another tab. Two icon chips.
        w.dedupe_hits.clear();
        if let Some((here, _)) = w.dedupe {
            let bh = self.header_h();
            let br = Rect::new(page.x, page.y, page.w, bh);
            scene.rect(br, crate::surface::mix(t.paper, ink, 0.08));
            scene.hline(br.x, br.bottom() - self.px(m::HAIRLINE), br.w, self.px(m::HAIRLINE), ink);
            let by = br.y + self.px(m::HEADER_PAD_Y) + self.px(m::UI_PX) - self.px(3.0);
            let mut x = br.x + self.px(m::HEADER_PAD_X);
            let label_there = &w.dedupe_label;
            x += self.fonts.draw(scene, strong, x, by, &format!("ALREADY OPEN IN {label_there}")) + self.px(18.0);
            let isz = self.px(14.0);
            let (mx, my) = self.mouse;
            for (k, icon, words, switch) in [(0usize, nus_render::text::icons::TO_TAB, "switch there, close this one", true), (1, nus_render::text::icons::CLOSE, "keep both", false)] {
                let hit = Rect::new(x - self.px(6.0), br.y + self.px(4.0), isz + self.px(12.0), bh - self.px(8.0));
                let hot = hit.contains(mx, my);
                self.icon_button(scene, icon, isz, x, br.y + (bh - isz) / 2.0, if switch { self.surface.signal } else { ink }, hit, crate::app::hover_key("dedupe", here * 10 + k), crate::app::IconMotion::Pop);
                if hot {
                    self.tip_words(hit, words);
                }
                w.dedupe_hits.push((hit, switch));
                x += isz + self.px(18.0);
            }
        }
    }

    /// A click on a dedupe band's chip. Returns true when it was one.
    pub(crate) fn dedupe_click(&mut self, x: f32, y: f32) -> bool {
        let active = self.active;
        let Some(tab) = self.tabs.get(active) else { return false };
        let mut act: Option<crate::app::Action> = None;
        for p in std::iter::once(&tab.left).chain(tab.right.as_ref()) {
            let Pane::Web(w) = p else { continue };
            let Some((here, there)) = w.dedupe else { continue };
            if let Some((_, switch)) = w.dedupe_hits.iter().find(|(r, _)| r.contains(x, y)) {
                act = Some(if *switch { crate::app::Action::DedupeSwitch(here, there) } else { crate::app::Action::DedupeKeep(tab.id) });
            }
        }
        match act {
            Some(a) => {
                self.run(a);
                true
            }
            None => false,
        }
    }

    /// A click on a permission band's chip. Returns true when it was one.
    pub(crate) fn web_band_click(&mut self, x: f32, y: f32) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        for p in std::iter::once(&mut tab.left).chain(tab.right.as_mut()) {
            let Pane::Web(w) = p else { continue };
            if w.permission_click(x, y) {
                self.play_event("toggle");
                self.dirty = true;
                return true;
            }
        }
        false
    }
}

impl WebPane {
    pub(crate) fn permission_click(&mut self, x: f32, y: f32) -> bool {
        let Some(&(_, allow)) = self.perm_hits.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        self.perm_hits.clear();
        // Notifications are nus's own, kept as the site's mode
        // (answer_permission), not as a Chromium grant.
        if let Some(ask) = self.tab.shared.borrow().permission.as_ref().filter(|a| !matches!(a.kind, crate::browser::AskKind::Notices)) {
            for word in ask.what.split(" and ") {
                crate::sites::remember(&ask.origin, word.trim(), allow);
            }
        }
        self.tab.answer_permission(allow);
        true
    }
}

impl App {
    /// Playing, or showing elsewhere: a tab whose page plays video or
    /// sound (as Chromium's tracker reports it, or WebKit's for a protected
    /// service) or whose video is up in picture in picture or pinned to a
    /// shell is working, however long it is since you looked at it.
    pub(crate) fn tab_working(&self, i: usize) -> bool {
        let Some(tab) = self.tabs.get(i) else { return false };
        if self.pip.as_ref().is_some_and(|p| p.tab_id == tab.id) || self.docked.as_ref().is_some_and(|d| d.src_tab == tab.id) {
            return true;
        }
        // A site you listen to (notices.rs) keeps its page, so it can tell you.
        std::iter::once(&tab.left).chain(tab.right.as_ref()).any(|p| matches!(p, Pane::Web(w) if w.asleep.is_none() && (w.tab.playing() || crate::notices::listening(&w.tab.shared.borrow().url))))
    }

    /// Idle tabs: sleep pages after a while (blank them, keep the URL),
    /// archive them into "recently closed" after longer. Never the active
    /// tab, never a pinned one, never a shell, never one that is working:
    /// its idle time starts when the video or sound stops.
    pub(crate) fn tend_idle_tabs(&mut self) {
        if crate::clock::since(self.last_tend).as_secs() < 5 {
            return;
        }
        self.tend_idle_tabs_at(crate::clock::now());
    }

    pub(crate) fn tend_idle_tabs_at(&mut self, now: Instant) {
        self.last_tend = crate::clock::now();
        let sleep_after = self.behavior.sleep_after_min;
        let media_window = self.pip.is_some() || self.little.is_some() || self.docked.is_some();
        let archive_after = self.behavior.archive_after_h;
        let mut archive = Vec::new();
        let kept: Vec<String> = self.folders.iter().filter(|f| f.kind == crate::folders::Kind::Plain).flat_map(|f| f.items.iter().map(|i| i.url.clone())).collect();
        let working: Vec<bool> = (0..self.tabs.len()).map(|i| self.tab_working(i)).collect();
        let tiles = self.tiling.as_ref().map(|t| t.ids()).unwrap_or_default();
        let parents: std::collections::HashSet<_> = self.tabs.iter().filter_map(|t| t.parent).collect();
        let peek_source = self.tabs.get(self.active).and_then(|t| t.peek);
        let opener = match self.tabs.get(self.active).map(|t| t.focused_ref()) {
            Some(Pane::Web(w)) => w.tab.shared.borrow().opener_tab,
            _ => None,
        };
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            // A long reading session must not count as idle time on switching away.
            if i == self.active || working[i] || tiles.contains(&tab.id) || tab.peek.is_some() || peek_source == Some(tab.id) || tab.pinned {
                tab.last_active = self.last_tend;
                continue;
            }
            let Pane::Web(w) = &mut tab.left else { continue };
            let idle_min = now.saturating_duration_since(tab.last_active).as_secs_f32() / 60.0;
            let close = archive_after > 0 && idle_min >= archive_after as f32 * 60.0
                && tab.right.is_none() && tab.held_right.is_none() && !parents.contains(&tab.id) && opener != Some(tab.id);
            let sleep = sleep_after > 0 && idle_min >= sleep_after as f32 && w.asleep.is_none() && !media_window;
            if !close && !sleep { continue; }

            // Recently closed stores only a URL. Never bypass the draft, history
            // and media checks just because the longer deadline has elapsed.
            // An already sleeping page passed those checks before suspension.
            if w.asleep.is_none() && (w.hands.ask.is_some() || w.reader.is_some() || w.devtools.is_some() || !w.tab.can_suspend()) {
                continue;
            }
            let url = w.asleep.clone().unwrap_or_else(|| w.tab.shared.borrow().url.clone());
            if url.is_empty() || url.starts_with("about:") || kept.contains(&url) { continue; }
            if close {
                archive.push((i, url));
            } else {
                w.asleep = Some(url);
                w.slept = Some(self.last_tend);
                w.tab.suspend();
            }
        }
        if !archive.is_empty() {
            for (i, url) in archive.into_iter().rev() {
                self.tabs.remove(i);
                self.closed.push(crate::app::Closed::Web(url));
                self.tab_removed(i);
                if i < self.active { self.active -= 1; }
            }
            self.layout();
            self.dirty = true;
        }
    }

    /// A pointer that rests on a sleeping tab's row means a click is
    /// coming: its page starts waking now, so the renderer and the first
    /// bytes are on their way before the tab is shown.
    pub(crate) fn prewake(&mut self) {
        const REST: std::time::Duration = std::time::Duration::from_millis(120);
        let Some(i) = self.hover_row else {
            self.hover_wake = None;
            return;
        };
        match self.hover_wake {
            Some((j, at)) if j == i => {
                let asleep = self.tabs.get(i).is_some_and(|t| std::iter::once(&t.left).chain(t.right.as_ref()).any(|p| matches!(p, Pane::Web(w) if w.asleep.is_some())));
                if asleep && crate::clock::since(at) >= REST {
                    self.wake_tab(i);
                    self.dirty = true;
                }
            }
            _ => self.hover_wake = Some((i, crate::clock::now())),
        }
    }

    /// A sleeping page wakes when it's shown.
    pub(crate) fn wake_tab(&mut self, i: usize) {
        if let Some(tab) = self.tabs.get_mut(i) {
            tab.last_active = crate::clock::now();
            // Waking starts the page's history over: back must not take
            // an empty history for a tab's first page and close it.
            if matches!(&tab.left, Pane::Web(w) if w.asleep.is_some()) {
                tab.closes_on_back = false;
            }
            for p in std::iter::once(&mut tab.left).chain(tab.right.as_mut()) {
                if let Pane::Web(w) = p {
                    if let Some(url) = w.asleep.as_ref() {
                        let old=w.tab.shared.borrow();
                        let (x,y)=old.scroll_position;
                        // Until it paints: how long it slept, and that it's waking.
                        let waking=crate::interstitial::Page::sleep(url,w.slept.map(crate::clock::since).unwrap_or_default(),true);
                        let fresh=std::rc::Rc::new(std::cell::RefCell::new(crate::browser::Shared {
                            scale:old.scale,size:old.size,viewer:old.viewer.clone(),restore_scroll:Some((x,y)),overlay:Some(waking),
                            // Back still returns a child page to its original tab.
                            opener_tab:old.opener_tab,..Default::default()
                        }));
                        drop(old);
                        if let Some(tab)=crate::browser::BrowserTab::create_in(url,fresh,self.device.clone(),self.gpu.queue.clone(),self.bind_texture.clone(),&w.container) {
                            w.tab=tab;w.asleep=None;w.seen_paints=0;w.woke=Some(crate::clock::now());
                        }
                    }
                }
            }
        }
    }

    /// History rows for the palette: pages visited, most and most recently first.
    pub(crate) fn history_rows(&self, q: &str, new_tab: bool, limit: usize) -> Vec<crate::app::PaletteRow> {
        let q = q.trim().to_lowercase();
        // Kept pages are listed as kept, ahead of history (keep_find.rs).
        let kept = self.kept_addresses();
        let mut hits: Vec<(&crate::start::Recent, &str, &str)> = self
            .recent
            .iter()
            .filter_map(|r| match &r.item {
                crate::start::Saved::Page { url, title } => Some((r, url.as_str(), title.as_str())),
                _ => None,
            })
            .filter(|(_, url, title)| q.is_empty() || url.to_lowercase().contains(&q) || title.to_lowercase().contains(&q))
            .filter(|(_, url, _)| !kept.contains(&crate::keep::canon(url)))
            .collect();
        let now = crate::journal::now();
        hits.sort_by(|a, b| {
            let score = |(r, url, _): &(&crate::start::Recent, &str, &str)| history_score(&q, url, r.visits, r.when, now);
            score(b).cmp(&score(a))
        });
        hits.into_iter()
            .take(limit)
            .map(|(r, url, title)| {
                let host = url.split("//").nth(1).unwrap_or(url).split('/').next().unwrap_or("").trim_start_matches("www.");
                let text = if title.is_empty() { url.to_string() } else { format!("{title} · {host}") };
                let action = if new_tab { crate::app::Action::NewBrowser(url.to_string()) } else { crate::app::Action::OpenInPane(url.to_string()) };
                crate::app::PaletteRow { num: format!("{}×", r.visits.max(1)), text, action }
            })
            .collect()
    }
}

/// A history row's rank: a host that starts with the query beats
/// everything; then each visit counts ten, and a visit today counts up to
/// sixty more, fading to nothing over ten days. (Recency used to be hours
/// since 1970, capped at 500,000: it stopped counting on 2027-01-15.)
pub(crate) fn history_score(q: &str, url: &str, visits: u32, when: u64, now: u64) -> i64 {
    let host = url.split("//").nth(1).unwrap_or(url).trim_start_matches("www.");
    let prefix = if !q.is_empty() && host.starts_with(q) { 1000 } else { 0 };
    let age_h = now.saturating_sub(when) / 3600;
    prefix + visits as i64 * 10 + (240 - age_h.min(240) as i64) / 4
}

#[cfg(test)]
mod history_tests {
    use super::history_score;
    const NOW: u64 = 1_800_000_000; // past 2027-01-15, where the old cap bit

    #[test]
    fn visits_lead_and_recency_still_counts_after_2027() {
        let day = 86_400;
        // Visited often beats visited once, today.
        assert!(history_score("", "https://a.test", 20, NOW - 30 * day, NOW) > history_score("", "https://b.test", 1, NOW, NOW));
        // Between equals, the newer one wins: recency is not a constant.
        assert!(history_score("", "https://a.test", 3, NOW, NOW) > history_score("", "https://b.test", 3, NOW - 3 * day, NOW));
        // A host prefix beats both.
        assert!(history_score("doc", "https://docs.rs", 1, NOW - 30 * day, NOW) > history_score("doc", "https://x.test/docs", 50, NOW, NOW));
    }
}

pub fn human_bytes(n: i64) -> String {
    let n = n.max(0) as f64;
    if n < 1024.0 {
        format!("{} B", n as i64)
    } else if n < 1024.0 * 1024.0 {
        format!("{:.0} KB", n / 1024.0)
    } else if n < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", n / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", n / 1024.0 / 1024.0 / 1024.0)
    }
}

#[cfg(test)]
mod pip_notice_tests {
    use super::*;
    #[test]
    fn maps_to_the_visible_video_in_a_scrolled_resizing_pane() {
        let page = Rect::new(120.0, 70.0, 800.0, 600.0);
        let drawn = Rect::new(120.0, 60.0, 1000.0, 600.0);
        let mut video = crate::browser::Video {
            x: 300.0, y: -20.0, w: 180.0, h: 100.0, vw: 500.0, vh: 300.0, ..Default::default()
        };
        assert_eq!(video_rect(page, drawn, &video), Some(Rect::new(720.0, 70.0, 200.0, 150.0)));
        video.y = 400.0;
        assert_eq!(video_rect(page, drawn, &video), None);
        video.y = f32::NAN;
        assert_eq!(video_rect(page, drawn, &video), None);
        video.vw = 0.0;
        assert_eq!(video_rect(page, drawn, &video), None);
    }
}
