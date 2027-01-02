//! A frame's draw list: instanced quads grouped into layers, each layer with
//! an optional clip rect and a texture binding.

use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    /// The overlap of two rects (empty, at `self`'s origin, when they miss).
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        if r <= x || b <= y {
            return Rect::new(self.x, self.y, 0.0, 0.0);
        }
        Rect::new(x, y, r - x, b - y)
    }

    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
}

pub type Color = [f32; 4];

/// Pigment and light confined to a carapace's border. Material identifiers are
/// 1 dither, 2 enamel, 5 open corners, 7 glass, 8 mercury and 9 clasp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarapaceLook {
    pub material: u32,
    pub radius: f32,
    pub width: f32,
    pub signal: Color,
    /// Second pigment for glass. The primary
    /// pigment's alpha applies to the entire frame.
    pub secondary: Color,
    /// Dither screen: 0 ordered, 1 halftone, 2 balanced mist.
    pub dither_pattern: u32,
    /// Screen cell size in physical pixels.
    pub dither_size: f32,
    /// Coverage of the primary pigment, from 0.05 to 1.0.
    pub dither_density: f32,
    /// Both edges (0), desktop (1), inside (2), uniform (3).
    pub dither_fade: u32,
    /// Additional physical pixels shared between the selected edges.
    pub dither_spread: f32,
    /// Zero for a smooth pane, one for deeply fluted glass.
    pub glass_fluting: f32,
    /// Clear, frosted or prismatic, independent of the relief.
    pub glass_finish: u32,
    /// Reed, channel, twist or prism.
    pub glass_cut: u32,
    pub glass_reverse: bool,
    pub glass_spacing: f32,
    pub glass_grooves: u32,
    pub scale: f32,
    pub light: f32,
    pub gold_trim: f32,
    /// Physical flow is independent of temporary activity on the tab.
    pub mercury_phase: f32,
    pub mercury_ripple: f32,
    pub clasp_length: f32,
    /// Activity phase in turns. It has no effect when `energy` is zero.
    pub phase: f32,
    pub energy: f32,
    /// Known completion fraction. `None` uses the phase for indeterminate
    /// activity; a known value anchors the reaction independently of time.
    pub progress: Option<f32>,
    pub attention: bool,
    pub band: bool,
}

impl Default for CarapaceLook {
    fn default() -> Self {
        Self {
            material: 1,
            radius: 10.0,
            width: 6.0,
            signal: [0.21, 0.40, 0.46, 1.0],
            secondary: [0.95, 0.94, 0.91, 1.0],
            dither_pattern: 0,
            dither_size: 1.0,
            dither_density: 0.5,
            dither_spread: 0.0,
            glass_fluting: 0.0,
            dither_fade: 1,
            glass_finish: 0,
            glass_cut: 2,
            glass_reverse: false,
            glass_spacing: 6.0,
            glass_grooves: 2,
            scale: 1.0,
            light: 0.0,
            gold_trim: 1.0,
            mercury_phase: 0.0,
            mercury_ripple: 0.88,
            clasp_length: 25.0,
            phase: 0.0,
            energy: 0.0,
            progress: None,
            attention: false,
            band: false,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub uv: [f32; 4],
    pub color: [f32; 4],
    pub kind: u32,
    /// Second color, packed RGBA8 (kinds 3/4); 0 = none.
    pub color2: u32,
    /// Gradient phase in turns (kinds 3/4).
    pub phase: f32,
    /// Kinds 3/4: gradient stops beyond two — bits 0–7 stop count (0 = the
    /// legacy two-colour diagonal), bits 8–17 angle in degrees, bit 18 loop
    /// (aurora); stops 3 and 4 ride packed in `uv.z` / `uv.w`.
    pub extra: u32,
}

impl Instance {
    /// One material instance, preserving the ordinary 64-byte quad layout.
    /// Activity is evaluated inside the material's coverage, so dither
    /// holes and open spans remain genuinely transparent.
    pub fn carapace(r: Rect, look: CarapaceLook) -> Instance {
        let finite = |v: f32, fallback: f32| {
            if v.is_finite() {
                v
            } else {
                fallback
            }
        };
        let color = |c: Color| c.map(|v| finite(v, 0.0).clamp(0.0, 1.0));
        let short = finite(r.w.min(r.h), 0.0).max(0.0);
        let energy = finite(look.energy, 0.0).clamp(0.0, 1.0);
        let mut i = Self::rect(r, color(look.signal));
        i.kind = 22;
        // Dither uses one pigment, so its spare RGB bytes carry the whole
        // screen definition. For glass the spare alpha stores the fluting.
        let unorm = |v: f32| (finite(v, 0.0).clamp(0.0, 1.0) * 255.0).round() as u32;
        i.color2 = match look.material {
            1 => {
                let cell = finite(look.dither_size, 1.0).round().clamp(1.0, 255.0) as u32;
                let density = finite(look.dither_density, 0.5).clamp(0.05, 1.0);
                cell | (look.dither_pattern.min(2) << 8)
                    | (look.dither_fade.min(3) << 10)
                    | (((density * 255.0).round() as u32) << 24)
            }
            2 => unorm(look.gold_trim) << 24,
            8 => {
                let flow = finite(look.mercury_phase, 0.0).rem_euclid(1.0);
                (unorm(look.mercury_ripple) << 24) | (flow * 65535.0).round() as u32
            }
            9 => unorm((look.clasp_length - 10.0) / 40.0) << 24,
            7 => {
                let mut secondary = color(look.secondary);
                secondary[3] = finite(look.glass_fluting, 0.0).clamp(0.0, 1.0);
                pack(secondary)
            }
            _ => 0,
        };
        i.uv = [
            finite(look.radius, 0.0).clamp(0.0, short * 0.5),
            finite(look.width, 0.0).clamp(0.0, short * 0.5),
            energy,
            look.progress
                .filter(|v| v.is_finite())
                .map_or(-1.0, |v| v.clamp(0.0, 1.0)),
        ];
        i.phase = if energy > 0.0 {
            finite(look.phase, 0.0).rem_euclid(1.0)
        } else {
            0.0
        };
        i.extra = look.material.clamp(1, 9)
            | (u32::from(look.attention) << 4)
            | (u32::from(look.band) << 5);
        if look.material == 1 {
            // Confine opposing fades to their own half, including on cards.
            let limit = (short * 0.5 - i.uv[1]).min(65535.0);
            let spread = if look.dither_fade >= 3 {
                0.0
            } else {
                finite(look.dither_spread, 0.0).clamp(0.0, limit)
            };
            i.extra |= ((spread * 64.0).round() as u32) << 8;
        } else if matches!(look.material, 2 | 7 | 8 | 9) {
            // Frame-only bit fields match frame.wgsl. No cost for ordinary quads.
            let light = (finite(look.light, 0.0).clamp(-1.0, 1.0) * 100.0 + 100.0).round() as u32;
            let scale = (finite(look.scale, 1.0) * 8.0).round().clamp(1.0, 63.0) as u32;
            i.extra |= (light << 6) | (scale << 14);
            if look.material == 7 {
                let pitch = if look.glass_cut == 1 {
                    look.glass_grooves.clamp(1, 5)
                } else {
                    (finite(look.glass_spacing, 6.0).clamp(2.0, 18.0) * 2.0).round() as u32
                };
                i.extra |= (look.glass_finish.min(2) << 20)
                    | (look.glass_cut.min(3) << 22)
                    | (u32::from(look.glass_reverse) << 24)
                    | (pitch << 25);
            }
        }
        i
    }

    /// A lens on the same window-space material. Pixel inspection snaps the
    /// sample point to the physical pixel grid, including the edge filter.
    pub fn frame_inspector(r: Rect, look: CarapaceLook, pixels: bool, paper: bool) -> Instance {
        let mut i = Self::carapace(r, look);
        // Keep the frame kind in the low byte. The preview flags belong
        // only to frames and must not consume other quad kinds.
        i.kind |= (1 << 8) | (u32::from(pixels) << 9) | (u32::from(paper) << 10);
        if look.material == 1 {
            // The Dither overview is measured in logical points. Bits 12..18
            // are unused between its fade selector and density.
            i.color2 |= ((look.scale * 8.0).round().clamp(1.0, 63.0) as u32) << 12;
        }
        i
    }

    /// A square caret with a restrained halo. The core remains exactly `r`;
    /// only the instance bounds grow to contain the analytic falloff. `gain`
    /// is a linear-light multiplier, bounded again by the display at draw time.
    pub fn caret(r: Rect, color: Color, glow: f32, gain: f32) -> Instance {
        // As the pipe widens into a cell, lower halo density continuously so
        // its larger perimeter does not turn a quiet point into a bright box.
        let density = ((r.h * 0.12) / r.w.max(1.0)).clamp(0.0, 1.0).sqrt();
        let glow = if glow.is_finite() {
            glow.clamp(0.0, 1.0) * density
        } else {
            0.0
        };
        let gain = if gain.is_finite() {
            gain.clamp(1.0, 3.0)
        } else {
            1.0
        };
        let spread = (r.h / 12.0).clamp(0.75, 3.0);
        let pad = if glow > 0.0 {
            (spread * 3.0).ceil()
        } else {
            1.0
        };
        let mut i = Self::rect(
            r.inset(-pad),
            color.map(|v| {
                if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }),
        );
        i.kind = 20;
        i.uv = [pad, glow, 0.0, 0.0];
        i.phase = gain;
        i
    }

    /// Encoded sRGB radiance may exceed 1.0. The HDR pipeline converts to
    /// extended linear light; an SDR target clips only the small highlight.
    pub fn loading_light(r: Rect, progress: f32, scale: f32, color: Color) -> Instance {
        let mut instance = Self::rect(r, color);
        instance.kind = 18;
        instance.uv = [progress.clamp(0.0, 1.0), scale.max(0.1), 0.0, 0.0];
        instance
    }

    pub fn rect(r: Rect, color: Color) -> Instance {
        Instance {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            uv: [0.0; 4],
            color,
            kind: 0,
            color2: 0,
            phase: 0.0,
            extra: 0,
        }
    }
    pub fn glyph(x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], color: Color) -> Instance {
        Instance {
            pos: [x, y],
            size: [w, h],
            uv,
            color,
            kind: 1,
            color2: 0,
            phase: 0.0,
            extra: 0,
        }
    }
    /// Recolor an existing glyph beneath a cell caret without reshaping it.
    /// The shader blends in the target's color space with the core's opacity.
    pub fn caret_ink(mut self, ink: Color, opacity: f32) -> Instance {
        self.kind = 21;
        self.color2 = pack(ink);
        self.phase = opacity.clamp(0.0, 1.0);
        self
    }
    pub fn textured(r: Rect, alpha: f32) -> Instance {
        Instance {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [1.0, 1.0, 1.0, alpha],
            kind: 2,
            color2: 0,
            phase: 0.0,
            extra: 0,
        }
    }
    /// The intelligence atom (kind 19): see `atom` in quad.wgsl. `level` and
    /// `value` run 0–4 (the orbits follow `level`, the dial `value`);
    /// `nucleons` 0–9 is the model, `metal` and `roughness` its provider.
    pub fn atom(r: Rect, look: AtomLook) -> Instance {
        let q = |v: f32, k: f32| ((v * k).round().clamp(0.0, 255.0)) as u32;
        let mut i = Self::rect(r, look.ink);
        i.kind = 19;
        i.phase = look.seconds;
        i.uv = [
            look.level,
            look.value,
            f32::from_bits(pack(look.signal)),
            0.0,
        ];
        i.color2 = pack(look.metal);
        i.extra = look.mode as u32
            | q(look.scale, 32.0) << 8
            | q(look.nucleons, 16.0) << 16
            | q(look.roughness, 255.0) << 24;
        i
    }
    /// Rounded fill.
    pub fn rounded(r: Rect, radius: f32, color: Color) -> Instance {
        Instance {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            uv: [radius, 0.0, 0.0, 0.0],
            color,
            kind: 3,
            color2: 0,
            phase: 0.0,
            extra: 0,
        }
    }
    /// Rounded stroke of `thickness` inside `r`; optional gradient toward
    /// `color2`, shifted by `phase` turns.
    pub fn stroke(
        r: Rect,
        radius: f32,
        thickness: f32,
        color: Color,
        color2: Option<Color>,
        phase: f32,
    ) -> Instance {
        Instance {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            uv: [radius, thickness, 0.0, 0.0],
            color,
            kind: 4,
            color2: color2.map(pack).unwrap_or(0),
            phase,
            extra: 0,
        }
    }
}

impl Instance {
    /// Diagonal hazard tape as a stroke of `thickness` inside `r`.
    /// A convex quad through four corners (clockwise or counter), in
    /// pixels. Corners ride inside the bounding box as 16-bit fractions.
    pub fn quad(corners: [[f32; 2]; 4], color: Color) -> Instance {
        let min_x = corners.iter().map(|c| c[0]).fold(f32::INFINITY, f32::min);
        let min_y = corners.iter().map(|c| c[1]).fold(f32::INFINITY, f32::min);
        let max_x = corners
            .iter()
            .map(|c| c[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y = corners
            .iter()
            .map(|c| c[1])
            .fold(f32::NEG_INFINITY, f32::max);
        // A pixel of slack so the anti-aliased edge isn't clipped.
        let (x, y) = (min_x.floor() - 1.0, min_y.floor() - 1.0);
        let (w, h) = ((max_x - x).ceil() + 1.0, (max_y - y).ceil() + 1.0);
        let norm = |c: [f32; 2]| ((c[0] - x) / w, (c[1] - y) / h);
        let pack16 = |c: [f32; 2]| -> u32 {
            let (nx, ny) = norm(c);
            let a = (nx.clamp(0.0, 1.0) * 65535.0).round() as u32;
            let b = (ny.clamp(0.0, 1.0) * 65535.0).round() as u32;
            a | (b << 16)
        };
        let (c0x, c0y) = norm(corners[0]);
        Instance {
            pos: [x, y],
            size: [w, h],
            uv: [
                c0x,
                c0y,
                f32::from_bits(pack16(corners[1])),
                f32::from_bits(pack16(corners[2])),
            ],
            color,
            kind: 12,
            color2: pack16(corners[3]),
            phase: 0.0,
            extra: 0,
        }
    }

    pub fn hazard(r: Rect, thickness: f32, a: Color, b: Color, period: f32) -> Instance {
        Instance {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            uv: [0.0, thickness, 0.0, 0.0],
            color: a,
            kind: 5,
            color2: pack(b),
            phase: period,
            extra: 0,
        }
    }
}

impl Instance {
    /// Rounded stroke through up to four `stops`, running at `angle`
    /// degrees (0 = left→right, 90 = top→bottom); `looping` wraps the
    /// ramp so `phase` can drift it forever (aurora).
    pub fn stroke_stops(
        r: Rect,
        radius: f32,
        thickness: f32,
        stops: &[Color],
        angle: f32,
        phase: f32,
        looping: bool,
    ) -> Instance {
        let mut i = Instance::stroke(r, radius, thickness, stops[0], stops.get(1).copied(), phase);
        i.set_stops(stops, angle, looping);
        i
    }

    /// Rounded fill through up to four stops (see `stroke_stops`).
    pub fn rounded_stops(
        r: Rect,
        radius: f32,
        stops: &[Color],
        angle: f32,
        phase: f32,
        looping: bool,
    ) -> Instance {
        let mut i = Instance::rounded(r, radius, stops[0]);
        i.phase = phase;
        i.set_stops(stops, angle, looping);
        i
    }

    fn set_stops(&mut self, stops: &[Color], angle: f32, looping: bool) {
        let n = stops.len().clamp(1, 4) as u32;
        if n >= 2 {
            self.color2 = pack(stops[1]);
        }
        if n >= 3 {
            self.uv[2] = f32::from_bits(pack(stops[2]));
        }
        if n >= 4 {
            self.uv[3] = f32::from_bits(pack(stops[3]));
        }
        let a = (angle.rem_euclid(360.0)) as u32;
        self.extra = n | (a << 8) | ((looping as u32) << 18);
    }
}

/// What the atom shows this frame.
#[derive(Clone, Copy, Debug)]
pub struct AtomLook {
    pub mode: AtomMode,
    pub seconds: f32,
    pub level: f32,
    pub value: f32,
    pub nucleons: f32,
    pub metal: Color,
    pub roughness: f32,
    pub ink: Color,
    pub signal: Color,
    /// Device pixels per layout pixel, for hairlines.
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomMode {
    /// Dial, orbits, electrons and the nucleus.
    Instrument = 0,
    /// A chrome bead alone.
    Bead = 1,
    /// Orbits, electrons and the nucleus, without the dial.
    Orbits = 2,
}

pub fn pack(c: Color) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    q(c[0]) | (q(c[1]) << 8) | (q(c[2]) << 16) | (q(c[3]) << 24)
}

#[derive(Clone)]
pub enum Bind {
    Atlas,
    Frame,
    External(Arc<wgpu::BindGroup>),
}

#[derive(Clone)]
pub struct Layer {
    pub range: Range<usize>,
    pub clip: Option<Rect>,
    pub bind: Bind,
    /// Replaces what is beneath instead of blending over it (`Scene::ground`).
    pub ground: bool,
}

/// Build with `push`/`text` inside `layer(...)` groups; instances within a
/// layer draw in push order, layers draw in creation order.
#[derive(Default, Clone)]
pub struct Scene {
    /// Round the complete window, including child surfaces and chrome.
    pub corner_radius: f32,
    /// The finished frame's opacity, when below 1: every pixel, words and
    /// grounds alike, scaled once after everything is drawn, so overlaps
    /// do not thicken as translucent layers would.
    pub fade: Option<f32>,
    /// The instance the fade draws with (set by `finish`).
    fade_at: Option<usize>,
    instances: Vec<Instance>,
    layers: Vec<Layer>,
    open: Option<(usize, Option<Rect>)>,
    /// Polygon corners for the frame's `poly` instances, in the order pushed.
    points: Vec<[f32; 2]>,
}

/// The most corners one polygon may have; the shader walks them per pixel.
pub const POLY_MAX: usize = 1024;

impl Scene {
    pub fn new() -> Scene {
        Scene::default()
    }

    pub fn clear(&mut self) {
        self.corner_radius = 0.0;
        self.fade = None;
        self.fade_at = None;
        self.instances.clear();
        self.layers.clear();
        self.open = None;
        self.points.clear();
    }

    /// A filled polygon through `pts` (either winding, concave allowed,
    /// even-odd where it crosses itself), anti-aliased at its edge and
    /// seamless inside however translucent the colour: the shader fills it
    /// from the signed distance to the outline rather than from triangles.
    pub fn poly(&mut self, pts: &[[f32; 2]], color: Color) {
        let n = pts.len().min(POLY_MAX);
        if n < 3 || color[3] <= 0.0 {
            return;
        }
        let pts = &pts[..n];
        let min_x = pts.iter().map(|c| c[0]).fold(f32::INFINITY, f32::min);
        let min_y = pts.iter().map(|c| c[1]).fold(f32::INFINITY, f32::min);
        let max_x = pts.iter().map(|c| c[0]).fold(f32::NEG_INFINITY, f32::max);
        let max_y = pts.iter().map(|c| c[1]).fold(f32::NEG_INFINITY, f32::max);
        if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
            return;
        }
        // A pixel of slack so the anti-aliased edge isn't clipped.
        let (x, y) = (min_x.floor() - 1.0, min_y.floor() - 1.0);
        let (w, h) = ((max_x - x).ceil() + 1.0, (max_y - y).ceil() + 1.0);
        let start = self.points.len() as u32;
        // Corners ride relative to the box, as the shader sees the pixel.
        self.points.extend(pts.iter().map(|c| [c[0] - x, c[1] - y]));
        self.push(Instance {
            pos: [x, y],
            size: [w, h],
            uv: [0.0; 4],
            color,
            kind: 13,
            color2: n as u32,
            phase: 0.0,
            extra: start,
        });
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }

    /// A sky over `r`: the gradient by the sun's height, the sun (or the
    /// moon and stars) where it is, and cumulus from a noise field, lit
    /// from the sun and drifting on the wind — all in the fragment shader.
    /// `az` runs -1 (east, left) to 1 (west, right); `alt` is the sine of
    /// the sun's altitude; `cover` 0..1; `t` seconds; `seed` picks the field.
    // Eight independent scalars, each one named in the lines above and each
    // going straight to the shader: a struct here would only move the list.
    #[allow(clippy::too_many_arguments)]
    pub fn sky(
        &mut self,
        r: Rect,
        az: f32,
        alt: f32,
        cover: f32,
        wind: f32,
        t: f32,
        seed: [f32; 2],
        moon: [f32; 4],
    ) {
        self.push(Instance {
            pos: [r.x, r.y],
            size: [r.w, r.h],
            uv: [az, alt, 0.0, 0.0],
            color: [cover, wind, seed[0], seed[1]],
            kind: 14,
            color2: (((moon[0].clamp(-1.0, 1.0) + 1.0) * 0.5 * 65535.0).round() as u32)
                | ((((moon[1].clamp(-1.0, 1.0) + 1.0) * 0.5 * 65535.0).round() as u32) << 16),
            phase: t,
            extra: ((moon[2].clamp(0.0, 1.0) * 65535.0).round() as u32)
                | ((u32::from(moon[3] > 0.0)) << 16),
        });
    }

    /// The clip of the layer being drawn now, if any: read it before
    /// opening a nested clip, and restore it after, so a card clipped to
    /// itself inside a scrolling page doesn't leave the page unclipped.
    pub fn clip(&self) -> Option<Rect> {
        self.open.and_then(|(_, c)| c)
    }

    /// Apply a reveal to the entire composed surface, including nested panes.
    /// Existing clips are intersected, so a reveal cannot expose pane overflow.
    pub fn clip_all(&mut self, rect: Rect) {
        self.close();
        for layer in &mut self.layers {
            layer.clip = Some(layer.clip.map(|c| c.intersect(&rect)).unwrap_or(rect));
        }
    }

    /// Start (or restart) an atlas-bound layer with an optional clip.
    pub fn layer(&mut self, clip: Option<Rect>) {
        self.close();
        self.open = Some((self.instances.len(), clip));
    }

    /// Clip a label to its box and fade the ink at the overflowing edges.
    /// No background quad is needed, even over a translucent or patterned row.
    pub fn clipped_label(
        &mut self,
        bounds: Rect,
        width: f32,
        fade_left: bool,
        fade_right: bool,
        draw: impl FnOnce(&mut Self),
    ) {
        let outer = self.clip();
        let start = self.instances.len();
        self.layer(Some(outer.map_or(bounds, |r| r.intersect(&bounds))));
        draw(self);
        self.layer(outer);

        if width <= 0.0 || !(fade_left || fade_right) {
            return;
        }
        // Put disabled fades outside the clip. Only glyphs crossing a fade
        // need the alternate shader path. Rotated icons already use phase.
        for glyph in &mut self.instances[start..] {
            if glyph.kind != 1 || glyph.phase != 0.0 {
                continue;
            }
            let x = glyph.pos[0];
            let end = x + glyph.size[0];
            let at_left = fade_left && end > bounds.x && x < bounds.x + width;
            let at_right = fade_right && x < bounds.right() && end > bounds.right() - width;
            if !at_left && !at_right {
                continue;
            }
            // Kind 24 keeps both edges relative to the glyph so a translated
            // layer carries the fade along with the text.
            glyph.kind = 24;
            glyph.phase = width;
            let left = if at_left { bounds.x - x } else { -width };
            let right = if at_right {
                bounds.right() - x
            } else {
                glyph.size[0] + width
            };
            glyph.color2 = left.to_bits();
            glyph.extra = right.to_bits();
        }
    }

    fn close(&mut self) {
        if let Some((start, clip)) = self.open.take() {
            let end = self.instances.len();
            if end > start {
                self.layers.push(Layer {
                    range: start..end,
                    clip,
                    bind: Bind::Atlas,
                    ground: false,
                });
            }
        }
    }

    /// Draw an external texture into `rect`, as its own layer.
    pub fn texture(&mut self, rect: Rect, bind: Arc<wgpu::BindGroup>, clip: Option<Rect>) {
        self.texture_uv(rect, [0.0, 0.0, 1.0, 1.0], bind, clip);
    }

    /// Draw an external texture with an alpha, as its own layer.
    pub fn texture_alpha(&mut self, rect: Rect, bind: Arc<wgpu::BindGroup>, alpha: f32) {
        self.close();
        let start = self.instances.len();
        self.instances.push(Instance::textured(rect, alpha));
        self.layers.push(Layer {
            range: start..start + 1,
            clip: None,
            bind: Bind::External(bind),
            ground: false,
        });
    }

    /// Art-directed liquid displacement of an RGBA material study. Zero
    /// motion samples the original artwork exactly (including reduced motion).
    pub fn liquid_texture(
        &mut self,
        rect: Rect,
        bind: Arc<wgpu::BindGroup>,
        alpha: f32,
        seconds: f32,
        motion: f32,
    ) {
        let clip = self.clip();
        self.close();
        let start = self.instances.len();
        let mut i = Instance::textured(rect, alpha);
        i.kind = 15;
        i.phase = seconds;
        i.color[0] = motion.clamp(0.0, 1.0);
        self.instances.push(i);
        self.layers.push(Layer {
            range: start..start + 1,
            clip,
            bind: Bind::External(bind),
            ground: false,
        });
    }

    /// Procedural twinkling stars and ordered-dither pointer trails. Trail
    /// positions are normalized to this rect; the third value is age in seconds.
    pub fn mercury_field(
        &mut self,
        rect: Rect,
        seconds: f32,
        alpha: f32,
        pixel: f32,
        trail: &[[f32; 3]],
    ) {
        let mut i = Instance::rect(rect, [0.17, 0.18, 0.20, alpha]);
        i.kind = 17;
        i.phase = seconds;
        i.uv[0] = pixel.max(1.0);
        i.extra = self.points.len() as u32;
        i.color2 = trail.len().min(28) as u32;
        for p in trail.iter().take(28) {
            self.points.push([p[0], p[1]]);
            self.points.push([p[2], 0.0]);
        }
        self.push(i);
    }

    /// A feathered elliptical light or contact shadow, fading to zero at its
    /// bounds. Unlike a rounded rectangle this has no straight edge segments.
    pub fn soft_ellipse(&mut self, rect: Rect, color: Color) {
        let mut i = Instance::rect(rect, color);
        i.kind = 16;
        self.push(i);
    }

    /// A uniform reading surface inside `rect`, feathering only outside it.
    /// This convenience form uses the normal target's blending convention.
    pub fn reading_field(&mut self, rect: Rect, feather: f32, color: Color) {
        self.reading_fields(
            [(rect, feather), (Rect::new(0.0, 0.0, 0.0, 0.0), 0.0)],
            color,
            None,
        );
    }

    /// Draw two reading regions with equal strength and max-union coverage.
    ///
    /// `legacy_linear_surface` is retained for source compatibility with the
    /// first reading-field API. It no longer changes RGB or alpha on HDR output:
    /// a translucent color must never become an opaque local paper there.
    /// Use an opaque `color` explicitly when a local paper is required.
    /// The current layer and clip are retained. Coordinates are physical px.
    pub fn reading_fields(
        &mut self,
        fields: [(Rect, f32); 2],
        color: Color,
        _legacy_linear_surface: Option<Color>,
    ) {
        self.reading_fields_weighted(fields.map(|(r, feather)| (r, feather, 1.0)), color);
    }

    /// A single reading material with independently weighted regions.
    /// Each tuple is (core, outward feather in px, opacity multiplier).
    /// Final alpha = color.a * max(mask_0 * weight_0, mask_1 * weight_1).
    /// Weights are clamped to [0, 1]; zero/invalid regions contribute nothing.
    /// In particular, a faint footer cannot double-darken the reading area.
    /// Output color-space conversion changes RGB only, never these opacities.
    pub fn reading_fields_weighted(&mut self, fields: [(Rect, f32, f32); 2], color: Color) {
        if color.iter().any(|v| !v.is_finite()) || color[3] <= 0.0 {
            return;
        }
        let valid = |r: Rect| {
            r.w > 0.0
                && r.h > 0.0
                && [r.x, r.y, r.w, r.h, r.right(), r.bottom()]
                    .iter()
                    .all(|v| v.is_finite())
        };
        let empty = Rect::new(0.0, 0.0, 0.0, 0.0);
        let mut regions = [(empty, 0.0, 0.0); 2];
        let mut count = 0usize;
        let mut bounds: Option<Rect> = None;
        for (core, feather, weight) in fields {
            if !valid(core) || !feather.is_finite() || !weight.is_finite() || weight <= 0.0 {
                continue;
            }
            let feather = feather.max(0.0);
            let outer = core.inset(-feather);
            if !valid(outer) {
                continue;
            }
            let union = match bounds {
                None => outer,
                Some(old) => {
                    let x = old.x.min(outer.x);
                    let y = old.y.min(outer.y);
                    Rect::new(
                        x,
                        y,
                        old.right().max(outer.right()) - x,
                        old.bottom().max(outer.bottom()) - y,
                    )
                }
            };
            // Do not append partial point data when the combined bounds overflow.
            if !valid(union) {
                return;
            }
            bounds = Some(union);
            regions[count] = (core, feather, weight.min(1.0));
            count += 1;
        }
        let Some(bounds) = bounds else { return };
        let Ok(start) = u32::try_from(self.points.len()) else {
            return;
        };
        if start.checked_add((count * 3) as u32).is_none() {
            return;
        }
        let mut instance = Instance::rect(bounds, color.map(|v| v.clamp(0.0, 1.0)));
        instance.kind = 23;
        instance.extra = start;
        instance.color2 = count as u32;
        for &(core, feather, weight) in &regions[..count] {
            self.points.push([core.x - bounds.x, core.y - bounds.y]);
            self.points.push([core.w, core.h]);
            // The third record's previously reserved y component is the
            // opacity multiplier. No change to the 64-byte Instance ABI.
            self.points.push([feather, weight]);
        }
        self.push(instance);
    }

    /// Draw a sub-rectangle (`uv` = u0, v0, u1, v1) of an external texture.
    pub fn texture_uv(
        &mut self,
        rect: Rect,
        uv: [f32; 4],
        bind: Arc<wgpu::BindGroup>,
        clip: Option<Rect>,
    ) {
        self.texture_uv_alpha(rect, uv, bind, clip, 1.0);
    }

    /// A texture with both opacity and an explicit clip, for nested previews.
    pub fn texture_uv_alpha(
        &mut self,
        rect: Rect,
        uv: [f32; 4],
        bind: Arc<wgpu::BindGroup>,
        clip: Option<Rect>,
        alpha: f32,
    ) {
        self.close();
        let start = self.instances.len();
        let mut i = Instance::textured(rect, alpha);
        i.uv = uv;
        self.instances.push(i);
        self.layers.push(Layer {
            range: start..start + 1,
            clip,
            bind: Bind::External(bind),
            ground: false,
        });
    }

    pub fn push(&mut self, i: Instance) {
        // Keep the optical shader and textures off the glyph / pane hot path.
        // Preserve the current clip, including inside scrolling settings cards.
        if i.kind & 0xff == 22 {
            let clip = self.clip();
            self.close();
            let start = self.instances.len();
            self.instances.push(i);
            self.layers.push(Layer {
                range: start..start + 1,
                clip,
                bind: Bind::Frame,
                ground: false,
            });
            self.open = Some((start + 1, clip));
            return;
        }
        if self.open.is_none() {
            self.open = Some((self.instances.len(), None));
        }
        self.instances.push(i);
    }

    pub fn rect(&mut self, r: Rect, color: Color) {
        self.push(Instance::rect(r, color));
    }

    /// A region's own background. It replaces what is beneath rather than
    /// blending over it, so a see-through pane is exactly as see-through as
    /// its colour says, whatever was drawn under it first; a translucent
    /// `rect` there would add its alpha to the window's. Opaque, the two
    /// are the same.
    pub fn ground(&mut self, r: Rect, color: Color) {
        if color[3] >= 1.0 {
            return self.rect(r, color);
        }
        let clip = self.clip();
        self.close();
        let start = self.instances.len();
        self.instances.push(Instance::rect(r, color));
        self.layers.push(Layer {
            range: start..start + 1,
            clip,
            bind: Bind::Atlas,
            ground: true,
        });
        self.open = Some((self.instances.len(), clip));
    }

    /// Shared pipe/cell material. Selection fills and replacement indicators
    /// remain ordinary SDR shapes; only the small active caret emits light.
    pub fn caret(&mut self, r: Rect, color: Color, glow: f32, hdr_gain: f32) {
        if r.w > 0.0
            && r.h > 0.0
            && color[3] > 0.0
            && [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite())
        {
            self.push(Instance::caret(r, color, glow, hdr_gain));
        }
    }

    /// A steady, unlit replacement rule; the caller supplies its exact bounds.
    pub fn caret_replacement(&mut self, r: Rect, color: Color) {
        if r.w > 0.0 && r.h > 0.0 && color[3] > 0.0 {
            self.rect(r, color);
        }
    }

    pub fn hline(&mut self, x: f32, y: f32, w: f32, thickness: f32, color: Color) {
        self.rect(Rect::new(x, y, w, thickness), color);
    }

    pub fn vline(&mut self, x: f32, y: f32, h: f32, thickness: f32, color: Color) {
        self.rect(Rect::new(x, y, thickness, h), color);
    }

    pub fn outline(&mut self, r: Rect, thickness: f32, color: Color) {
        self.hline(r.x, r.y, r.w, thickness, color);
        self.hline(r.x, r.bottom() - thickness, r.w, thickness, color);
        self.vline(r.x, r.y, r.h, thickness, color);
        self.vline(r.right() - thickness, r.y, r.h, thickness, color);
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Restrict the existing composition, retaining every nested clip. New
    /// layers added afterward are unaffected (for a reveal's drawing head).
    pub fn clip_existing(&mut self, clip: Rect) {
        self.close();
        for layer in &mut self.layers {
            layer.clip = Some(layer.clip.map_or(clip, |old| old.intersect(&clip)));
        }
    }

    /// Keep only what lies inside `a` or `b`. The two must not overlap
    /// (anything in both would draw twice): each layer is kept once clipped
    /// to `a` and once more, as a copy, clipped to `b`.
    pub fn clip_existing_pair(&mut self, a: Rect, b: Rect) {
        self.close();
        let copies: Vec<Layer> = self
            .layers
            .iter()
            .map(|layer| {
                let mut copy = layer.clone();
                copy.clip = Some(copy.clip.map_or(b, |old| old.intersect(&b)));
                copy
            })
            .collect();
        for layer in &mut self.layers {
            layer.clip = Some(layer.clip.map_or(a, |old| old.intersect(&a)));
        }
        self.layers.extend(copies);
    }

    /// Finish the frame (closes the open layer). Call before rendering.
    pub fn finish(&mut self) {
        self.close();
        // Outside every layer: only the fade draws it, over all the screen.
        self.fade_at = None;
        if self.fade.is_some_and(|f| f < 1.0) {
            self.fade_at = Some(self.instances.len());
            self.instances
                .push(Instance::rect(Rect::new(0.0, 0.0, 1.0e6, 1.0e6), [0.0; 4]));
        }
    }

    /// The fade and the instance it draws with, once `finish` has run.
    pub fn fade_pass(&self) -> Option<(f32, usize)> {
        Some((self.fade?, self.fade_at?))
    }
}

#[cfg(test)]
mod reading_field_tests {
    use super::*;

    const VEIL: Color = [0.0, 0.0, 0.0, 0.10];
    const EMPTY: Rect = Rect::new(0.0, 0.0, 0.0, 0.0);

    #[test]
    fn reading_field_keeps_the_instance_abi_and_one_clip() {
        let mut scene = Scene::new();
        let clip = Rect::new(0.0, 0.0, 500.0, 300.0);
        let core = Rect::new(50.0, 40.0, 200.0, 60.0);
        scene.layer(Some(clip));
        scene.reading_field(core, 20.0, VEIL);
        assert_eq!(scene.clip(), Some(clip));
        scene.rect(Rect::new(60.0, 60.0, 3.0, 10.0), [1.0; 4]);
        scene.finish();
        assert_eq!(std::mem::size_of::<Instance>(), 64);
        assert_eq!(scene.layers().len(), 1);
        assert_eq!(scene.layers()[0].clip, Some(clip));
        assert_eq!(scene.instances()[0].kind, 23);
        assert_eq!(scene.instances()[0].color2, 1);
        assert_eq!(scene.instances()[0].pos, [30.0, 20.0]);
        assert_eq!(scene.instances()[0].size, [240.0, 100.0]);
        assert_eq!(scene.points(), &[[20.0, 20.0], [200.0, 60.0], [20.0, 1.0]]);
    }

    #[test]
    fn reading_pair_ignores_legacy_opaque_hdr_paper() {
        let mut scene = Scene::new();
        let linear = [0.293372, 0.301934, 0.311917, 1.0];
        scene.reading_fields(
            [
                (Rect::new(20.0, 20.0, 200.0, 100.0), 56.0),
                (Rect::new(10.0, 110.0, 240.0, 28.0), 20.0),
            ],
            VEIL,
            Some(linear),
        );
        assert_eq!(scene.instances().len(), 1);
        assert_eq!(scene.points().len(), 6);
        let instance = &scene.instances()[0];
        assert_eq!(instance.color2, 2);
        assert_eq!(instance.color, VEIL);
        assert_eq!(instance.uv, [0.0; 4]);
        assert_eq!(instance.phase, 0.0);
        assert_eq!(scene.points()[2][1], 1.0);
        assert_eq!(scene.points()[5][1], 1.0);
    }

    #[test]
    fn empty_hidden_footer_and_invalid_inputs_do_not_append_points() {
        let mut scene = Scene::new();
        scene.reading_fields([(EMPTY, 20.0), (EMPTY, 56.0)], VEIL, None);
        let core = Rect::new(10.0, 10.0, 80.0, 30.0);
        scene.reading_field(core, f32::NAN, VEIL);
        scene.reading_field(core, 20.0, [f32::NAN, 0.0, 0.0, 1.0]);
        scene.reading_field(core, 20.0, [0.0; 4]);
        scene.reading_field(Rect::new(f32::MAX, 0.0, f32::MAX, 10.0), 20.0, VEIL);
        assert!(scene.instances().is_empty());
        assert!(scene.points().is_empty());
        scene.reading_fields([(core, 0.0), (EMPTY, 20.0)], VEIL, None);
        assert_eq!(scene.instances().len(), 1);
        assert_eq!(scene.instances()[0].pos, [10.0, 10.0]);
        assert_eq!(scene.instances()[0].size, [80.0, 30.0]);
        assert_eq!(scene.points()[2], [0.0, 1.0]);
    }

    #[test]
    fn reading_and_footer_have_independent_strength_in_one_instance() {
        let mut scene = Scene::new();
        scene.reading_fields_weighted(
            [
                (Rect::new(20.0, 20.0, 200.0, 100.0), 56.0, 1.0),
                (Rect::new(10.0, 110.0, 240.0, 28.0), 20.0, 0.3),
            ],
            VEIL,
        );
        assert_eq!(scene.instances().len(), 1);
        assert_eq!(scene.instances()[0].color[3], 0.10);
        assert_eq!(scene.points().len(), 6);
        assert_eq!(scene.points()[2], [56.0, 1.0]);
        assert_eq!(scene.points()[5], [20.0, 0.3]);
    }

    #[test]
    fn invalid_or_zero_weights_are_absent_and_large_weights_are_clamped() {
        let core = Rect::new(10.0, 10.0, 40.0, 20.0);
        for weight in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let mut scene = Scene::new();
            scene.reading_fields_weighted([(core, 4.0, weight), (EMPTY, 0.0, 1.0)], VEIL);
            assert!(scene.instances().is_empty());
            assert!(scene.points().is_empty());
        }
        let mut scene = Scene::new();
        scene.reading_fields_weighted([(core, -4.0, 2.0), (EMPTY, 0.0, 1.0)], VEIL);
        assert_eq!(scene.points()[2], [0.0, 1.0]);
        assert_eq!(scene.instances()[0].pos, [10.0, 10.0]);
    }

    #[test]
    fn zero_weight_footer_does_not_expand_bounds_and_full_opacity_is_explicit() {
        let mut scene = Scene::new();
        let core = Rect::new(10.0, 10.0, 40.0, 20.0);
        scene.reading_fields_weighted(
            [
                (core, 0.0, 1.0),
                (Rect::new(-1000.0, -1000.0, 4000.0, 4000.0), 50.0, 0.0),
            ],
            [0.25, 0.25, 0.25, 1.0],
        );
        assert_eq!(scene.instances()[0].pos, [10.0, 10.0]);
        assert_eq!(scene.instances()[0].size, [40.0, 20.0]);
        assert_eq!(scene.instances()[0].color[3], 1.0);
        assert_eq!(scene.points().len(), 3);
    }

    #[test]
    fn reading_points_follow_existing_polygon_points() {
        let mut scene = Scene::new();
        scene.poly(&[[0.0, 0.0], [10.0, 0.0], [5.0, 10.0]], [1.0; 4]);
        let start = scene.points().len();
        scene.reading_field(Rect::new(20.0, 20.0, 30.0, 30.0), 5.0, VEIL);
        assert_eq!(scene.instances().last().unwrap().extra as usize, start);
        assert_eq!(scene.points().len(), start + 3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_fade_is_scoped_to_edge_glyphs_and_restores_the_parent_clip() {
        let mut scene = Scene::new();
        let outer = Rect::new(0.0, 4.0, 120.0, 80.0);
        let label = Rect::new(10.0, 0.0, 100.0, 24.0);
        let glyph = |x| Instance::glyph(x, 6.0, 12.0, 12.0, [0.2, 0.4, 0.3, 0.6], [0.8; 4]);
        scene.layer(Some(outer));
        scene.push(glyph(104.0));
        scene.clipped_label(label, 8.0, false, true, |scene| {
            assert_eq!(scene.clip(), Some(outer.intersect(&label)));
            scene.push(glyph(6.0));
            scene.push(glyph(52.0));
            scene.push(glyph(104.0));
            scene.push(glyph(116.0));
            let mut icon = glyph(102.0);
            icon.phase = 1.0;
            scene.push(icon);
        });
        assert_eq!(scene.clip(), Some(outer));
        scene.push(glyph(104.0));
        let items = scene.instances();
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [1, 1, 1, 24, 1, 1, 1]
        );
        assert_eq!(items[3].uv, items[0].uv);
        assert_eq!(items[3].color, items[0].color);
        assert_eq!(items[3].phase, 8.0);
        assert_eq!(f32::from_bits(items[3].extra), 6.0);
    }

    #[test]
    fn quad_shader_validates() {
        let source = crate::frame::SOURCE;
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }

    #[test]
    fn inspector_modes_share_the_frame_kind_and_preserve_ordinary_layers() {
        let rect = Rect::new(0.0, 0.0, 640.0, 360.0);
        let mut scene = Scene::new();
        let look = CarapaceLook::default();
        let frame = Instance::carapace(rect, look);
        for pixels in [false, true] {
            for paper in [false, true] {
                let preview = Instance::frame_inspector(rect, look, pixels, paper);
                assert_eq!(preview.kind & 0xff, frame.kind);
                assert_eq!(
                    preview.kind >> 8,
                    1 + 2 * u32::from(pixels) + 4 * u32::from(paper)
                );
                scene.push(preview);
            }
        }
        let mut ordinary = Instance::rect(rect, [1.0; 4]);
        ordinary.kind = 24;
        scene.push(ordinary);
        scene.finish();
        assert!(scene.layers()[..4]
            .iter()
            .all(|layer| matches!(layer.bind, Bind::Frame)));
        assert!(!matches!(scene.layers()[4].bind, Bind::Frame));
    }

    #[test]
    fn carapace_still_ignores_clock_and_rejects_nonfinite_controls() {
        let r = Rect::new(4.0, 8.0, 300.0, 200.0);
        let still = Instance::carapace(
            r,
            CarapaceLook {
                phase: 0.75,
                ..Default::default()
            },
        );
        assert_eq!(std::mem::size_of::<Instance>(), 64);
        assert_eq!(still.phase, 0.0);
        assert_eq!(still.uv[3], -1.0);
        let invalid = Instance::carapace(
            r,
            CarapaceLook {
                radius: f32::NAN,
                width: f32::INFINITY,
                energy: f32::NAN,
                phase: f32::INFINITY,
                progress: Some(f32::NAN),
                dither_spread: f32::INFINITY,
                dither_pattern: u32::MAX,
                dither_size: f32::INFINITY,
                dither_density: f32::NAN,
                signal: [f32::NAN, -1.0, 3.0, 1.0],
                ..Default::default()
            },
        );
        assert!(invalid.uv.into_iter().all(f32::is_finite));
        assert!(invalid.color.into_iter().all(f32::is_finite));
        assert!(invalid.phase.is_finite());
        assert_eq!(invalid.color, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(invalid.uv[3], -1.0);
        assert_eq!((invalid.color2 >> 8) & 3, 2);
        assert_eq!(invalid.color2 & 255, 1);
        assert_eq!(invalid.color2 >> 24, 128);
        assert_eq!(invalid.extra >> 8, 0);
        let wide = Instance::carapace(
            r,
            CarapaceLook {
                width: 2.0,
                dither_spread: 500.0,
                ..Default::default()
            },
        );
        assert_eq!(wide.extra >> 8, 98 * 64);
    }

    #[test]
    fn a_pair_of_clips_keeps_both_regions_and_draws_nothing_twice() {
        let mut scene = Scene::new();
        scene.layer(Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
        scene.rect(Rect::new(0.0, 0.0, 100.0, 100.0), [1.0; 4]);
        scene.layer(None);
        scene.rect(Rect::new(10.0, 10.0, 20.0, 20.0), [1.0; 4]);
        scene.finish();
        let before = scene.layers().len();
        let a = Rect::new(0.0, 0.0, 100.0, 40.0);
        let b = Rect::new(20.0, 40.0, 50.0, 30.0);
        scene.clip_existing_pair(a, b);
        let layers = scene.layers();
        assert_eq!(layers.len(), before * 2);
        for layer in &layers[..before] {
            let c = layer.clip.unwrap();
            assert!(c.y >= a.y && c.bottom() <= a.bottom());
        }
        for layer in &layers[before..] {
            let c = layer.clip.unwrap();
            assert!(
                c.w == 0.0
                    || (c.y >= b.y
                        && c.bottom() <= b.bottom()
                        && c.x >= b.x
                        && c.right() <= b.right())
            );
        }
    }
}

#[cfg(test)]
mod ground_tests {
    use super::*;

    #[test]
    fn a_translucent_ground_is_its_own_layer_in_the_open_clip() {
        let clip = Rect::new(0.0, 0.0, 400.0, 300.0);
        let mut scene = Scene::new();
        scene.layer(Some(clip));
        scene.rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0; 4]);
        scene.ground(Rect::new(0.0, 0.0, 400.0, 300.0), [1.0, 1.0, 1.0, 0.6]);
        scene.rect(Rect::new(5.0, 5.0, 10.0, 10.0), [0.0, 0.0, 0.0, 1.0]);
        scene.finish();
        let grounds: Vec<bool> = scene.layers().iter().map(|l| l.ground).collect();
        assert_eq!(grounds, [false, true, false]);
        assert!(scene.layers().iter().all(|l| l.clip == Some(clip)));
        assert_eq!(scene.layers()[1].range.len(), 1);
    }

    #[test]
    fn an_opaque_ground_is_an_ordinary_rect() {
        let mut scene = Scene::new();
        scene.ground(Rect::new(0.0, 0.0, 40.0, 30.0), [1.0; 4]);
        scene.finish();
        assert_eq!(scene.layers().len(), 1);
        assert!(!scene.layers()[0].ground);
    }

    #[test]
    fn the_fade_draws_one_instance_outside_every_layer() {
        let mut scene = Scene::new();
        scene.rect(Rect::new(0.0, 0.0, 40.0, 30.0), [1.0; 4]);
        scene.fade = Some(0.7);
        scene.finish();
        let (fade, at) = scene.fade_pass().unwrap();
        assert_eq!(fade, 0.7);
        assert!(scene.layers().iter().all(|l| !l.range.contains(&at)));
        scene.clear();
        scene.fade = Some(1.0);
        scene.finish();
        assert!(scene.fade_pass().is_none());
    }
}
