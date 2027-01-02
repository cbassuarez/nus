//! Translate the window's real activity into the carapace's small, bounded gestures.
use std::collections::HashMap;
use std::time::Instant;

use crate::app::{App, Pane};
use nus_render::{Color, Instance, Rect, Scene, Target, Theme};
use crate::carapace_activity::{Activity, ActivityInput};
use crate::surface::{Material, OpacityOn, Reaction, Shell, Surface};

impl Surface {
    pub(crate) fn ground_alpha(&self, translucent: bool, chrome: bool) -> f32 {
        match self.opacity_on {
            OpacityOn::Panes if translucent && !chrome => self.opacity,
            OpacityOn::Chrome if translucent => self.opacity,
            _ => 1.0,
        }
    }

    pub(crate) fn frame_extent(&self, material: Material, scale: f32) -> f32 {
        (self.shell_width * scale).round() + self.spread_px(material, scale)
    }

    /// Physical pixels reserved at the top, right, bottom and left.
    pub(crate) fn frame_insets(&self, extent: f32) -> (f32, f32, f32, f32) {
        match self.shell {
            Shell::Band => (extent, 0.0, 0.0, 0.0),
            _ => (extent, extent, extent, extent),
        }
    }

    fn spread_px(&self, material: Material, scale: f32) -> f32 {
        if material == Material::Dither { (self.dither_spread * scale).round() } else { 0.0 }
    }
}

/// One window's physical frame. Resolve the target's transparency and scale
/// separately so a floating window can move between displays independently.
pub(crate) struct WindowFrame {
    pub clear: Color,
    bounds: Rect,
    material: Material,
    width: f32,
    radius: f32,
    spread: f32,
    body: Option<(Rect, f32)>,
    chrome: Color,
    fade: Option<f32>,
}

impl WindowFrame {
    pub fn ground(&self, scene: &mut Scene) {
        scene.layer(None);
        scene.corner_radius = self.radius;
        scene.fade = self.fade;
        if let Some((rect, radius)) = self.body {
            scene.push(Instance::rounded(rect, radius, self.chrome));
        }
    }

    pub fn edge(&self, app: &App, scene: &mut Scene) {
        app.draw_frame(scene, self.bounds, self.material, self.width, self.radius, self.spread);
    }
}

impl App {
    pub(crate) fn window_frame(&self, target: &Target, material: Material, inset: f32, arriving: bool) -> WindowFrame {
        let bounds = Rect::new(0.0, 0.0, target.size.0 as f32, target.size.1 as f32);
        let width = self.px(self.surface.shell_width);
        let radius = self.px(self.surface.shell_radius);
        // Material hover in Look can preview a fade without moving the controls.
        let spread = self.dither_fade_px(material).min((inset - width).max(self.px(6.0)));
        let extent = (width + spread).min(inset);
        let translucent = target.translucent();
        let mut chrome = self.paper();
        chrome[3] = self.surface.ground_alpha(translucent, true);
        let fade = (translucent && self.surface.opacity_on == OpacityOn::Window && self.surface.opacity < 1.0)
            .then_some(self.surface.opacity);
        // Dither and glass must reveal the desktop even with opaque toolbars.
        let body = if material.has_transmission() && translucent {
            if self.surface.shell == Shell::Band {
                Some((Rect::new(0.0, extent, bounds.w, bounds.h - extent), 0.0))
            } else {
                Some((bounds.inset(extent), (radius - extent).max(0.0)))
            }
        } else if radius > 0.0 || arriving {
            Some((bounds, radius))
        } else {
            None
        };
        let clear = if translucent && body.is_some() {
            [0.0; 4]
        } else if radius > 0.0 {
            if self.theme.mode == nus_render::Mode::Ink { Theme::paper().paper } else { Theme::ink().paper }
        } else {
            let [r, g, b, a] = chrome;
            [r * a, g * a, b * a, a]
        };
        WindowFrame { clear, bounds, material, width, radius, spread, body, chrome, fade }
    }
}

#[derive(Default)]
struct Seen {
    command_done: Option<Instant>,
    agent_done: Option<Instant>,
    loading_since: Option<Instant>,
    progress: Option<(u8, u8)>,
}

#[derive(Default)]
pub(crate) struct Carapace {
    pub activity: Activity,
    pub output: u64,
    pub typed: u64,
    /// NUS_SHOT's deterministic visual fixture; ordinary windows leave it empty.
    pub fixture: Option<ActivityInput>,
    /// Only holding workspace preview can temporarily change the pane insets.
    pub workspace_material: Option<Material>,
    completion: u64,
    seen: HashMap<(u64, bool), Seen>,
}

impl App {
    pub(crate) fn carapace_tick(&mut self) {
        use crate::agent::Phase;
        let now = crate::clock::now();
        let mut input = ActivityInput::default();
        // Completion is an event, not the disappearance of work on a tab switch.
        // Only the focused pane's output contributes energy; background panes
        // can leave a held attention mark or announce a meaningful completion.
        self.carapace.seen.retain(|(id, _), _| self.tabs.iter().any(|t| t.id == *id && !t.hatch));
        for (index, tab) in self.tabs.iter().enumerate().filter(|(_, t)| !t.hatch) {
            for (right, pane) in std::iter::once((false, &tab.left)).chain(tab.right.as_ref().map(|p| (true, p))) {
                let focused = index == self.active && right == (tab.focus_right && tab.right.is_some());
                let mut state = Seen::default();
                let old = self.carapace.seen.get(&(tab.id, right));
                if focused { input.identity = tab.id.wrapping_mul(2) + u64::from(right); }
                match pane {
                    Pane::Term(t) => {
                        state.command_done = t.done.filter(|(exit, _)| exit.is_none_or(|code| code == 0)).map(|(_, at)| at);
                        state.agent_done = t.agent.as_ref().filter(|a| a.phase == Phase::Done).map(|a| a.since);
                        state.progress = t.progress;
                        input.attention |= t.waiting || t.agent.as_ref().is_some_and(|a| a.phase == Phase::Waiting)
                            || matches!(t.progress, Some((2 | 4, _)));
                        if focused {
                            input.working = t.agent.as_ref().map_or(t.running_since.is_some(), |a| a.phase == Phase::Working)
                                && !matches!(t.progress, Some((2 | 4, _)) | Some((1, 100)));
                            input.loading = matches!(t.progress, Some((3, _))) || matches!(t.progress, Some((1, p)) if p < 100);
                            input.progress = t.progress.filter(|(kind, _)| matches!(kind, 1 | 2 | 4)).map(|(_, p)| f32::from(p.min(100)) / 100.0);
                        }
                        if let Some(old) = old {
                            if (state.agent_done.is_some() && state.agent_done != old.agent_done)
                                || (t.agent.is_none() && state.command_done.is_some() && state.command_done != old.command_done)
                                || (state.progress == Some((1, 100)) && matches!(old.progress, Some((1, p)) if p < 100))
                            {
                                self.carapace.completion = self.carapace.completion.wrapping_add(1);
                            }
                        }
                    }
                    Pane::Web(w) => {
                        let page = w.tab.shared.borrow();
                        if page.loading {
                            state.loading_since = Some(old.and_then(|s| s.loading_since).unwrap_or(now));
                        } else if page.failed_url.is_none() && page.settled
                            && old.and_then(|s| s.loading_since).is_some_and(|at| now.saturating_duration_since(at).as_secs_f32() > 0.5)
                        {
                            self.carapace.completion = self.carapace.completion.wrapping_add(1);
                        }
                        if focused {
                            input.loading = page.loading;
                            // WebKit's fallback currently reports a synthetic midpoint.
                            // Keep it indeterminate until it supplies real progress.
                            input.progress = (page.loading && page.native.is_none()).then_some(page.progress as f32);
                            input.attention |= page.failed_url.is_some();
                            input.media = w.tab.playing();
                        }
                    }
                    _ => {}
                }
                self.carapace.seen.insert((tab.id, right), state);
            }
        }
        input.output = self.carapace.output;
        input.typed = self.carapace.typed;
        input.completion = self.carapace.completion;
        if let Some(fixture) = self.carapace.fixture { input = fixture; }
        let reaction = if self.surface.material == Material::Plain { Reaction::Still } else { self.surface.reaction };
        let changed = self.carapace.activity.observe(now, input, reaction, self.surface.react_to, self.motion.reduced());
        if changed || self.carapace.activity.animating() {
            self.dirty = true;
        }
    }

    /// Resolve the exact pigments used by a card or by the live window.
    /// The implicit ramp follows Accent and Text until a stop is edited.
    pub(crate) fn frame_colors(&self, material: Material) -> Vec<Color> {
        if material.uses_pair() {
            let mut pair = self.surface.ramp(self.theme.ink);
            pair.truncate(2);
            pair
        } else if material == Material::Plain && matches!(self.surface.shell, Shell::Gradient | Shell::Aurora) {
            self.surface.ramp(self.theme.ink)
        } else {
            vec![self.surface.signal]
        }
    }

    pub(crate) fn dither_fade_px(&self, material: Material) -> f32 {
        self.surface.spread_px(material, self.scale)
    }

    /// The dither falloff needs its own transparent margin beyond the core.
    /// Hover leaves the control positions fixed. Holding Space and applying
    /// the material show the actual workspace at its new size.
    pub(crate) fn frame_extent_px(&self) -> f32 {
        let material = self.carapace.workspace_material.unwrap_or(self.surface.material);
        self.surface.frame_extent(material, self.scale)
    }

    pub(crate) fn material_look(&self, material: Material, width: f32, radius: f32, spread: f32) -> nus_render::CarapaceLook {
        let surface = &self.surface;
        let frame = self.carapace.activity.frame();
        let colors = self.frame_colors(material);
        nus_render::CarapaceLook {
            material: material.render_id(), width, radius, band: surface.shell == Shell::Band,
            signal: colors[0], secondary: *colors.last().unwrap(),
            glass_fluting: surface.glass_fluting,
            dither_pattern: surface.dither_pattern.render_id(),
            dither_size: self.px(surface.dither_size).max(1.0),
            dither_density: surface.dither_density,
            dither_spread: spread,
            phase: frame.phase, energy: frame.energy, progress: frame.progress,
            attention: frame.attention,
        }
    }

    /// Cards and the real window use the same pigments, pattern and activity.
    pub(crate) fn draw_frame(&self, scene: &mut Scene, rect: Rect, material: Material, width: f32, radius: f32, spread: f32) {
        if material != Material::Plain {
            scene.push(Instance::carapace(rect, self.material_look(material, width, radius, spread)));
            return;
        }

        let surface = &self.surface;
        let band = surface.shell == Shell::Band;
        let colors = self.frame_colors(material);
        let clip = scene.clip();
        let aurora = surface.shell == Shell::Aurora;
        let phase = if aurora { self.shell_phase } else { 0.0 };
        let breath = 1.0 + surface.breath * 0.6 * (phase * std::f32::consts::TAU * 2.0).sin();
        let width = (width * breath).max(1.0);
        if band {
            let top = Rect::new(rect.x, rect.y, rect.w, width);
            scene.layer(Some(clip.map_or(top, |c| c.intersect(&top))));
            scene.push(Instance::rounded(rect, radius, colors[0]));
        } else if colors.len() == 1 {
            scene.push(Instance::stroke(rect, radius, width, colors[0], None, 0.0));
        } else {
            scene.push(Instance::stroke_stops(rect, radius, width, &colors, surface.angle, phase, aurora));
        }
        if band { scene.layer(clip); }
    }
}
