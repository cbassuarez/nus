struct Globals {
    screen: vec2<f32>,
    corner_radius: f32,
    padding: f32,
    // x: live headroom relative to SDR white; remaining components reserved.
    display: vec4<f32>,
};
var<immediate> globals: Globals;
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
// Polygon corners for kind 13, relative to the instance's box.
@group(1) @binding(0) var<storage, read> points: array<vec2<f32>>;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) kind: u32,
    @location(5) color2: u32,
    @location(6) phase: f32,
    @location(7) extra: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) local: vec2<f32>,
    @location(4) @interpolate(flat) size: vec2<f32>,
    @location(5) @interpolate(flat) params: vec2<f32>,
    @location(6) @interpolate(flat) color2: vec4<f32>,
    @location(7) @interpolate(flat) phase: f32,
    @location(8) @interpolate(flat) extra: u32,
    @location(9) @interpolate(flat) stop3: vec4<f32>,
    @location(10) @interpolate(flat) stop4: vec4<f32>,
    @location(11) @interpolate(flat) raw2: u32,
    @location(12) @interpolate(flat) controls: vec2<f32>,
};

fn unpack(c: u32) -> vec4<f32> {
    return vec4(f32(c & 0xffu), f32((c >> 8u) & 0xffu), f32((c >> 16u) & 0xffu), f32((c >> 24u) & 0xffu)) / 255.0;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
    );
    let c = corners[vi];
    var px = inst.pos + c * inst.size;
    // Glyph instances may spin about their centre: phase is the angle.
    if inst.kind == 1u && inst.phase != 0.0 {
        let half = inst.size * 0.5;
        let d = c * inst.size - half;
        let cs = cos(inst.phase);
        let sn = sin(inst.phase);
        px = inst.pos + half + vec2(d.x * cs - d.y * sn, d.x * sn + d.y * cs);
    }
    let ndc = vec2(px.x / globals.screen.x * 2.0 - 1.0, 1.0 - px.y / globals.screen.y * 2.0);
    var out: VsOut;
    out.clip = vec4(ndc, 0.0, 1.0);
    out.uv = mix(inst.uv.xy, inst.uv.zw, c);
    out.color = inst.color;
    out.kind = inst.kind;
    out.local = c * inst.size;
    out.size = inst.size;
    out.params = inst.uv.xy;
    out.color2 = unpack(inst.color2);
    out.phase = inst.phase;
    out.extra = inst.extra;
    out.stop3 = unpack(bitcast<u32>(inst.uv.z));
    out.stop4 = unpack(bitcast<u32>(inst.uv.w));
    out.raw2 = inst.color2;
    out.controls = inst.uv.zw;
    return out;
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

// A colour ramp through up to four stops; when `looping` the ramp returns
// to the first stop so a drifting `t` never jumps.
fn ramp(t: f32, n: u32, looping: bool, c0: vec4<f32>, c1: vec4<f32>, c2: vec4<f32>, c3: vec4<f32>) -> vec4<f32> {
    var segs = f32(n - 1u);
    if looping {
        segs = f32(n);
    }
    let x = t * segs;
    let i = u32(floor(x));
    let f = smoothstep(0.0, 1.0, fract(x));
    var a = c0;
    var b = c1;
    let i0 = i % n;
    let i1 = (i + 1u) % n;
    if i0 == 1u { a = c1; } else if i0 == 2u { a = c2; } else if i0 == 3u { a = c3; }
    if i1 == 0u { b = c0; } else if i1 == 2u { b = c2; } else if i1 == 3u { b = c3; }
    return mix(a, b, f);
}

// Signed distance to a rounded box of half-size `b` and radius `r`, centered at 0.
fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2(r, r);
    return length(max(q, vec2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// The sky (kind 14): value noise, fBm, and a day that turns with the sun.
fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
fn fbm(p0: vec2<f32>) -> f32 {
    var p = p0;
    var s = 0.0;
    var a = 0.5;
    let m = mat2x2<f32>(vec2(1.6, 1.2), vec2(-1.2, 1.6));
    for (var i = 0; i < 6; i = i + 1) {
        s = s + a * vnoise(p);
        p = m * p + vec2(3.1, 1.7);
        a = a * 0.5;
    }
    return s;
}
fn sky_at(y: f32, alt: f32) -> vec3<f32> {
    let day = smoothstep(-0.12, 0.25, alt);
    let dusk = smoothstep(-0.25, 0.0, alt) * (1.0 - smoothstep(0.0, 0.3, alt));
    let zen = mix(vec3(0.02, 0.03, 0.07), vec3(0.16, 0.38, 0.82), day);
    let hor = mix(vec3(0.05, 0.06, 0.11), vec3(0.70, 0.82, 0.94), day);
    var c = mix(hor, zen, pow(clamp(y, 0.0, 1.0), 0.55));
    c = mix(c, vec3(1.0, 0.55, 0.28), dusk * pow(1.0 - clamp(y, 0.0, 1.0), 2.5) * 0.85);
    return c;
}
// A bounded single-scattering approximation: wavelength-dependent Rayleigh
// extinction, Rayleigh phase and forward Mie scattering. Twilight remains an
// artistic approximation, not a claim to Bruneton multiple-scattering accuracy.
fn atmospheric_day(view: vec3<f32>, sun: vec3<f32>, sun_height: f32) -> vec3<f32> {
    let mu = clamp(dot(view, sun), -1.0, 1.0);
    let rayleigh = vec3(0.0464, 0.108, 0.2648); // sea-level beta * 8 km scale height
    let haze = vec3(0.025);
    let view_mass = 1.0 / max(0.045, view.y + 0.025);
    let sun_mass = 1.0 / max(0.025, sun_height + 0.025);
    let sunlight = exp(-(rayleigh + haze) * sun_mass);
    let extinction = exp(-(rayleigh + haze) * view_mass);
    let ray_phase = 0.75 * (1.0 + mu * mu);
    let g = 0.76;
    let mie_phase = (1.0 - g*g) / pow(max(0.02, 1.0 + g*g - 2.0*g*mu), 1.5);
    let scatter = (rayleigh * ray_phase + haze * mie_phase) / (rayleigh + haze);
    let direct = (vec3(1.0) - extinction) * scatter * sunlight;
    let ambient = (vec3(1.0) - exp(-rayleigh * view_mass)) * vec3(0.19, 0.28, 0.42);
    return pow(vec3(1.0) - exp(-(direct * 1.6 + ambient)), vec3(1.0/2.2));
}

fn sky(in: VsOut) -> vec4<f32> {
    let uv = vec2(in.local.x / in.size.x, 1.0 - in.local.y / in.size.y);
    let ar = in.size.x / in.size.y;
    let az = in.params.x;
    let alt = in.params.y;
    let cover = in.color.r;
    let wind = in.color.g;
    let pan = vec2(in.color.b, in.color.a);
    let t = in.phase;
    // The horizon a little under the pane: a sky looked up at.
    let y = uv.y * 0.9 + 0.08;
    let sp = vec2(0.5 + az * 0.55, alt * 0.9 + 0.02);
    let view = normalize(vec3((uv.x - 0.5) * ar * 1.6, y * 1.6, 1.0));
    let sun_dir = normalize(vec3((sp.x - 0.5) * ar * 1.6, max(0.0,alt) * 1.6, 1.0));
    var col = mix(sky_at(y, alt), atmospheric_day(view,sun_dir,alt), smoothstep(-0.015,0.12,alt));
    let day = smoothstep(-0.12, 0.25, alt);
    // The sun: a disc and a glow where it is.
    let dist = length((uv - sp) * vec2(ar, 1.0));
    let sun_col = mix(vec3(1.0, 0.75, 0.45), vec3(1.0, 0.98, 0.92), smoothstep(0.0, 0.35, alt));
    col = col + sun_col * (0.9 * exp(-dist * 28.0) + 0.35 * exp(-dist * 6.0)) * step(-0.12, alt);
    col = col + sun_col * smoothstep(0.018, 0.012, dist) * step(-0.05, alt);
    // A dated lunar position and phase, visible by day too; no fictional
    // full Moon opposite every Sun. 16-bit positions avoid quantized drift.
    let moon = unpack2x16unorm(in.raw2) * 2.0 - vec2(1.0);
    let moon_light = f32(in.extra & 65535u) / 65535.0;
    let mp = vec2(0.5 + moon.x * 0.55, moon.y * 0.9 + 0.02);
    let moon_uv = (uv - mp) * vec2(ar,1.0) / 0.010;
    let md = length(moon_uv);
    let moon_z = sqrt(max(0.0,1.0-dot(moon_uv,moon_uv)));
    let toward_sun = normalize((sp-mp)*vec2(ar,1.0)+vec2(0.00001));
    let phase_z = 2.0*moon_light-1.0;
    let normal_light = dot(moon_uv,toward_sun)*sqrt(max(0.0,1.0-phase_z*phase_z))+moon_z*phase_z;
    let lunar = smoothstep(-0.025,0.035,normal_light) * (1.0-smoothstep(0.94,1.03,md));
    let lunar_visible = smoothstep(-0.015,0.01,moon.y);
    col = mix(col,vec3(0.87,0.89,0.92),lunar*lunar_visible*(0.9-0.45*day));
    col += vec3(0.08,0.09,0.12)*exp(-md*0.2)*moon_light*lunar_visible*(1.0-day);
    let cell = floor(uv * in.size * 0.5);
    // Atmospheric scintillation strengthens toward the horizon; positions stay fixed.
    let twinkle = 0.88 + (0.025 + 0.08*(1.0-y))*sin(t*2.3+hash(cell)*40.0);
    let st = step(0.997, hash(cell)) * (1.0-day) * twinkle * smoothstep(0.0,0.2,y);
    col = col + vec3(st);
    // Clouds: flatter and denser toward the horizon; the field warps itself.
    let z = 1.0 / (y * 1.25 + 0.22);
    let p = vec2((uv.x - 0.5) * ar * z * 0.95, z * 0.9) * 1.45 + pan;
    let w = vec2(wind * t * 0.010, wind * t * 0.0015);
    let q = p + w;
    let warp = 0.35 * vec2(fbm(q * 0.9 + vec2(1.7, 9.2)), fbm(q * 0.9 + vec2(8.3, 2.8)));
    let base = fbm(q + warp) * 0.8 + fbm((q + warp * 0.5) * 3.1 + 7.0) * 0.3;
    let edge = 0.62 - cover * 0.42;
    var dens = smoothstep(edge - 0.06, edge + 0.26, base);
    let core = smoothstep(edge + 0.12, edge + 0.5, base);
    dens = dens * smoothstep(0.0, 0.2, y);
    // Lit from the sun: the field a step toward it, for a cheap normal.
    let to_sun = normalize(vec2(az * 0.6, max(alt, 0.08)));
    let q2 = q + to_sun * 0.05;
    let warp2 = 0.35 * vec2(fbm(q2 * 0.9 + vec2(1.7, 9.2)), fbm(q2 * 0.9 + vec2(8.3, 2.8)));
    let nl = fbm(q2 + warp2) * 0.8 + fbm((q2 + warp2 * 0.5) * 3.1 + 7.0) * 0.3;
    let lit = clamp(0.5 + (nl - base) * 9.0, 0.0, 1.0);
    var shade = mix(vec3(0.72, 0.76, 0.86), vec3(0.30, 0.32, 0.40), 1.0 - day);
    var light = mix(vec3(1.0), sun_col, 0.25);
    light = mix(vec3(0.22, 0.24, 0.32), light, day);
    let dusk_t = smoothstep(-0.2, 0.0, alt) * (1.0 - smoothstep(0.0, 0.3, alt));
    light = mix(light, vec3(1.0, 0.66, 0.45), dusk_t * 0.7);
    shade = mix(shade, vec3(0.55, 0.42, 0.48), dusk_t * 0.5);
    var cc = mix(shade, light, lit);
    cc = mix(cc, light, core * 0.35);
    let rim = smoothstep(0.0, 0.1, dens) * (1.0 - smoothstep(0.1, 0.4, dens));
    cc = cc + light * rim * 0.3 * day;
    col = mix(col, cc, min(1.0, dens * 1.05));
    // A hair of grain so the gradient never bands.
    col = col + (hash(uv * in.size) - 0.5) * 0.012;
    return vec4(col, 1.0);
}

// kind 19: the intelligence atom. One instance draws the instrument (dial,
// flat hairline orbits, electrons) and the fused-mercury nucleus, raymarched
// against the studio. params = (level, value); stop3 = signal; color = ink;
// color2 = the provider's metal. `extra`: bits 0–3 mode (0 instrument, 1 a
// chrome bead, 2 orbits without the dial), 8–15 pixel scale × 32, 16–23
// nucleons × 16, 24–31 roughness × 255. `phase` is time in seconds.
fn atom_env(d: vec3<f32>) -> vec3<f32> {
    let y = d.y;
    let sky = mix(vec3(0.86), vec3(1.0), smoothstep(0.0, 0.5, y));
    let gr = mix(vec3(0.30), vec3(0.62), smoothstep(-0.9, -0.05, y));
    var c = mix(gr, sky, smoothstep(-0.015, 0.015, y));
    c *= 1.0 - 0.93 * exp(-pow((y - 0.035) / 0.022, 2.0));
    c *= 1.0 - 0.55 * exp(-pow((y + 0.22) / 0.05, 2.0));
    c *= 1.0 - 0.45 * exp(-pow((y - 0.38) / 0.045, 2.0));
    c *= 1.0 - 0.60 * exp(-pow((d.x + 0.55) / 0.05, 2.0)) * smoothstep(-0.2, 0.2, y);
    let k = normalize(vec3(-0.55, 0.62, 0.56));
    c += vec3(2.2) * smoothstep(0.94, 0.975, dot(d, k));
    let f = normalize(vec3(0.30, 0.95, 0.2));
    c += vec3(1.4) * smoothstep(0.92, 0.97, dot(d, f));
    let strip = smoothstep(0.975, 0.992, dot(normalize(vec3(d.x, 0.0, d.z)), normalize(vec3(0.9, 0.0, 0.3))))
        * smoothstep(-0.3, 0.0, y) * smoothstep(0.9, 0.6, y);
    return c + vec3(1.6) * strip;
}

fn atom_smin(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

// Nine nucleons on a golden spiral, turning slowly, breathing a little.
fn atom_map(p: vec3<f32>, t: f32, nuc: f32) -> f32 {
    var d = 1e5;
    for (var i = 0; i < 9; i++) {
        let k = f32(i);
        let w = clamp(nuc - k, 0.0, 1.0);
        if w > 0.0 {
            let y = 1.0 - 2.0 * (k + 0.5) / 9.0;
            let r = sqrt(max(0.0, 1.0 - y * y));
            let a = k * 2.39996 + t * 0.22;
            let c = vec3(cos(a) * r, y, sin(a) * r) * (0.36 + 0.012 * sin(t * 0.9 + k * 1.3));
            d = atom_smin(d, length(p - c) - 0.30 * w, 0.24);
        }
    }
    return d;
}

fn atom_metal(n: vec3<f32>, rd: vec3<f32>, tint: vec3<f32>, rough: f32) -> vec3<f32> {
    let r = reflect(rd, n);
    let fr = pow(1.0 - max(dot(n, -rd), 0.0), 5.0);
    var e = atom_env(r);
    if rough > 0.01 {
        let t1 = normalize(cross(r, vec3(0.0, 1.0, 0.001)));
        let t2 = cross(r, t1);
        let s = rough * 0.35;
        e = (e + atom_env(normalize(r + t1 * s)) + atom_env(normalize(r - t1 * s))
            + atom_env(normalize(r + t2 * s)) + atom_env(normalize(r - t2 * s))) / 5.0;
    }
    return e * mix(tint * 0.86, vec3(1.0), fr);
}

// Premultiplied colour of the nucleus at `uv` (y up, units of the short side).
// The metal stays the provider's at every level; only the electrons and the
// dial run hot.
fn atom_nucleus(uv: vec2<f32>, px: f32, t: f32, nuc: f32, tint: vec3<f32>, rough: f32) -> vec4<f32> {
    let ro = vec3(0.0, 0.35, 8.2);
    let ww = normalize(-ro);
    let uu = normalize(cross(ww, vec3(0.0, 1.0, 0.0)));
    let vv = cross(uu, ww);
    let rd = normalize(uv.x * uu + uv.y * vv + 1.42 * ww);
    // Bound: nothing outside a sphere of radius 0.95.
    let b = dot(ro, rd);
    let disc = b * b - dot(ro, ro) + 0.95 * 0.95;
    if disc < 0.0 {
        return vec4(0.0);
    }
    var dist = -b - sqrt(disc);
    var dmin = 1e5;
    var tmin = dist;
    var hit = false;
    for (var i = 0; i < 72; i++) {
        let h = atom_map(ro + rd * dist, t, nuc);
        if h < dmin {
            dmin = h;
            tmin = dist;
        }
        if h < 0.0006 * dist {
            hit = true;
            break;
        }
        dist += h * 0.9;
        if dist > -b + sqrt(disc) {
            break;
        }
    }
    // A pixel's footprint at that depth: the silhouette is antialiased.
    let foot = tmin * px / 1.42;
    var cov = 1.0;
    if !hit {
        cov = clamp(0.5 - dmin / foot, 0.0, 1.0);
        if cov <= 0.0 {
            return vec4(0.0);
        }
        dist = tmin;
    }
    let p = ro + rd * dist;
    let e = vec2(0.0012, -0.0012);
    let n = normalize(e.xyy * atom_map(p + e.xyy, t, nuc) + e.yyx * atom_map(p + e.yyx, t, nuc)
        + e.yxy * atom_map(p + e.yxy, t, nuc) + e.xxx * atom_map(p + e.xxx, t, nuc));
    var c = atom_metal(n, rd, tint, rough);
    let ao = clamp(0.5 + 0.5 * atom_map(p + n * 0.12, t, nuc) / 0.12, 0.0, 1.0);
    c *= mix(0.6, 1.0, ao);
    return vec4(clamp(c, vec3(0.0), vec3(1.0)) * cov, cov);
}

// Degrees along the dial from its start (lower left, 225°) clockwise.
fn atom_dial(q: vec2<f32>) -> f32 {
    let deg = atan2(q.y, q.x) * 57.29578;
    return ((225.0 - deg) % 360.0 + 360.0) % 360.0;
}

fn atom_over(acc: vec4<f32>, col: vec3<f32>, a: f32) -> vec4<f32> {
    let k = clamp(a, 0.0, 1.0);
    return vec4(acc.rgb * (1.0 - k) + col * k, acc.a * (1.0 - k) + k);
}

// Coverage of a line `w` px wide at distance `d` px from its centre.
fn atom_line(d: f32, w: f32) -> f32 {
    return clamp(0.5 * w + 0.5 - d, 0.0, 1.0);
}

fn atom(in: VsOut) -> vec4<f32> {
    let mode = in.extra & 0xfu;
    let s = max(f32((in.extra >> 8u) & 0xffu) / 32.0, 0.25);
    let nuc = f32((in.extra >> 16u) & 0xffu) / 16.0;
    let rough = f32((in.extra >> 24u) & 0xffu) / 255.0;
    let tint = in.color2.rgb;
    let ink = in.color.rgb;
    let signal = in.stop3.rgb;
    let level = in.params.x;
    let value = in.params.y;
    let t = in.phase;
    let m = min(in.size.x, in.size.y);
    let p = in.local - in.size * 0.5;
    let q = vec2(p.x, -p.y);
    if mode == 1u {
        // A chrome bead: an analytic sphere in the same studio.
        let uv = q / (0.5 * m);
        let r = length(uv);
        let a = clamp((1.0 - r) * 0.5 * m + 0.5, 0.0, 1.0);
        if a <= 0.0 {
            return vec4(0.0);
        }
        let n = vec3(uv, sqrt(max(0.0, 1.0 - r * r)));
        var c = atom_metal(n, vec3(0.0, 0.0, -1.0), tint, rough);
        c = mix(c, c * signal * 1.3 + signal * 0.4, clamp(value - 3.0, 0.0, 1.0));
        return vec4(clamp(c, vec3(0.0), vec3(1.0)), a * in.color.a);
    }
    let heat = clamp(level - 3.0, 0.0, 1.0);
    let hot = mix(ink, signal, heat);
    let rq = length(q);
    var acc = vec4(0.0);
    // Orbits: flat hairlines, the current one drawn a touch firmer.
    for (var f = 0; f < 5; f++) {
        let ff = f32(f);
        let act = max(0.0, 1.0 - abs(ff - level));
        let r = m * (0.14 + 0.042 * ff);
        let al = select(0.1, 0.24, ff < level) + 0.5 * act;
        acc = atom_over(acc, ink, al * atom_line(abs(rq - r), (0.5 + 0.4 * act) * s));
    }
    // Electrons: one per level, evenly spaced, each with a short fading wake.
    let rv = m * (0.14 + 0.042 * level);
    let sp = 0.30 + 0.10 * level;
    let count = level + 1.0;
    let n = max(count, 1.0);
    let ang = atan2(q.y, q.x);
    for (var e = 0; e < 5; e++) {
        let g = clamp(count - f32(e), 0.0, 1.0);
        if g > 0.0 {
            let a = t * sp + f32(e) * 6.2831853 / n;
            let behind = ((a - ang) % 6.2831853 + 6.2831853) % 6.2831853;
            if behind < 0.9 {
                let u = 1.0 - behind / 0.9;
                acc = atom_over(acc, hot, g * 0.7 * u * u * atom_line(abs(rq - rv), (0.5 + u) * s));
            }
            let c = vec2(cos(a), sin(a)) * rv;
            let d = length(q - c) - 3.2 * s * g;
            acc = atom_over(acc, hot, g * clamp(0.5 - d, 0.0, 1.0));
        }
    }
    if mode == 0u {
        // The dial: sixty-four graduations over 270°, majors at the stops,
        // lit up to the value, and a hairline arc just outside them.
        let r1 = m * 0.372;
        let r2 = m * 0.392;
        let d = atom_dial(q);
        let lit_col = select(ink, signal, heat > 0.5);
        if d <= 272.0 {
            let i = clamp(round(d / 270.0 * 64.0), 0.0, 64.0);
            let perp = abs(d - i / 64.0 * 270.0) / 57.29578 * rq;
            let major = (u32(i) % 16u) == 0u;
            let r0 = select(r1, r1 - 6.0 * s, major);
            let radial = clamp(min(rq - r0, r2 - rq) + 0.5, 0.0, 1.0);
            let lit = i / 16.0 <= value + 0.001;
            let al = select(0.22, 0.95, lit);
            let w = select(0.8, 1.2, major) * s;
            acc = atom_over(acc, select(ink, lit_col, lit), al * radial * atom_line(perp, w));
            let arc = d / 270.0 * 4.0;
            if arc <= value {
                acc = atom_over(acc, lit_col, 0.95 * atom_line(abs(rq - r2 - 4.0 * s), 1.5 * s));
            }
        }
    }
    let nucleus = atom_nucleus(q / m, 1.0 / m, t, nuc, tint, rough);
    let out = vec4(acc.rgb * (1.0 - nucleus.a) + nucleus.rgb, acc.a * (1.0 - nucleus.a) + nucleus.a);
    if out.a <= 0.0 {
        return vec4(0.0);
    }
    return vec4(out.rgb / out.a, out.a * in.color.a);
}

// Distance along the outer rounded perimeter, starting at its top-left
// tangent. Unlike a nearest-side coordinate, this stays continuous on arcs.
fn carapace_path(p: vec2<f32>, size: vec2<f32>, radius: f32) -> vec2<f32> {
    let r = radius;
    let a = r * 1.570796327;
    let w = size.x - 2.0 * r;
    let h = size.y - 2.0 * r;
    let length = 2.0 * (w + h) + 4.0 * a;
    var s = p.x - r;
    if r > 0.0 && p.x > size.x - r && p.y < r {
        s = w + (atan2(p.y - r, p.x - size.x + r) + 1.570796327) * r;
    } else if r > 0.0 && p.x > size.x - r && p.y > size.y - r {
        s = w + a + h + atan2(p.y - size.y + r, p.x - size.x + r) * r;
    } else if r > 0.0 && p.x < r && p.y > size.y - r {
        s = 2.0 * w + 2.0 * a + h + (atan2(p.y - size.y + r, p.x - r) - 1.570796327) * r;
    } else if r > 0.0 && p.x < r && p.y < r {
        s = length + (atan2(p.y - r, p.x - r) + 1.570796327) * r;
    } else if min(p.x, size.x - p.x) < min(p.y, size.y - p.y) {
        s = select(length - a - (p.y - r), w + a + p.y - r, p.x > size.x * 0.5);
    } else if p.y > size.y * 0.5 {
        s = w + 2.0 * a + h + size.x - r - p.x;
    }
    return vec2(s, max(length, 1.0));
}

fn ordered_screen(grid: vec2<u32>) -> f32 {
    let bayer = array<u32, 64>(0,32,8,40,2,34,10,42,48,16,56,24,50,18,58,26,12,44,4,36,14,46,6,38,60,28,52,20,62,30,54,22,3,35,11,43,1,33,9,41,51,19,59,27,49,17,57,25,15,47,7,39,13,45,5,37,63,31,55,23,61,29,53,21);
    return (f32(bayer[(grid.y & 7u) * 8u + (grid.x & 7u)]) + 0.5) / 64.0;
}

// The three screens assign one threshold to each whole cell. Every row
// and column of the ordered and clustered screens includes both low and high
// ranks, so even the thinnest border has pigment and holes at extreme settings.
fn pigment_screen(grid: vec2<u32>, pattern: u32) -> f32 {
    if pattern == 2u {
        var n = grid.x * 1597334677u + grid.y * 3812015801u;
        n = (n ^ (n >> 16u)) * 2246822519u;
        return f32(n ^ (n >> 13u)) / 4294967296.0;
    }
    let fine = 0.23 + ordered_screen(grid >> vec2<u32>(1u)) * 0.54;
    if pattern == 1u {
        // Lattice vectors (4,-1) and (1,4) enclose 17 cells. Visit them
        // from the centre outward to grow discrete, staggered dot clusters.
        let dots = array<u32, 17>(0,1,9,7,3,5,13,15,11,12,16,14,6,4,8,10,2);
        let i = (grid.x + grid.y * 4u) % 17u;
        return (f32(dots[i]) + fine) / 17.0;
    }
    // Bayer's alternating parity at half coverage, with its lower bits
    // permuted between rows to avoid synchronised stripes as density fades.
    let x = array<u32, 16>(0,8,4,12,7,15,3,11,1,9,5,13,6,14,2,10);
    let y = array<u32, 16>(0,14,3,13,6,9,5,10,1,15,2,12,7,8,4,11);
    let rank = x[grid.x & 15u] ^ y[grid.y & 15u];
    return (f32(rank) + fine) / 16.0;
}

// kind 22: a material, not a rectangular texture overlay. All light, pigment,
// and activity share the exact same final silhouette.
fn carapace(in: VsOut) -> vec4<f32> {
    let half = in.size * 0.5;
    let radius = in.params.x;
    let width = in.params.y;
    if width <= 0.0 || min(in.size.x, in.size.y) <= 0.0 { return vec4(0.0); }
    let p = in.local;
    let outer = sd_box(p - half, half, radius);
    let spread = f32(in.extra >> 8u) / 64.0;
    let extent = width + spread;
    let material = in.extra & 15u;
    let inner = sd_box(p - half, max(half - vec2(extent), vec2(0.0)), max(radius - extent, 0.0));
    // Half a pixel keeps straight Dither edges binary while smoothing
    // curved corners. Wider filtering would tint the first content pixel.
    let aa = select(0.6, 0.5, material == 1u);
    var alpha = (1.0 - smoothstep(-aa, aa, outer)) * smoothstep(-aa, aa, inner);
    let band = (in.extra & 32u) != 0u;
    if band { alpha *= 1.0 - smoothstep(extent - 0.5, extent + 0.5, p.y); }
    if alpha <= 0.0 { return vec4(0.0); }
    let depth = -outer;
    let u = clamp(depth / width, 0.0, 1.0);
    let v = p / max(in.size, vec2(1.0));
    let path = carapace_path(p, in.size, radius);
    let s = path.x;
    let perimeter = path.y;
    let e = in.controls.x;
    // A still material is independent of the caller's clock, including its
    // geometry. Attention can leave a held accent without introducing motion.
    let determinate = in.controls.y >= 0.0 && e > 0.0;
    let progress = clamp(in.controls.y, 0.0, 1.0);
    let phase = select(0.0, select(in.phase * 6.283185307, progress * 3.141592654, determinate), e > 0.0);
    let travel = select(0.0, select(in.phase, progress, determinate), e > 0.0);
    let attention = (in.extra & 16u) != 0u;
    let base = in.color.rgb;
    let black = vec3(0.059, 0.086, 0.102);
    let white = vec3(0.969, 0.945, 0.871);
    let tau = 6.283185307;
    let along = s / perimeter;
    // A local reflection follows actual progress when known. At rest the
    // light rigs are completely stationary, even if the scene clock runs.
    let delta = abs(select(along, v.x, band) - travel);
    let dist = select(min(delta, 1.0 - delta), delta, determinate);
    let shine = e * (1.0 - smoothstep(0.0, 0.14, dist));
    let detail = smoothstep(1.0, 5.0, width);
    var color = base;

    if material == 1u {
        // Keep a single pixel lattice across all four sides and corners.
        // Vary area coverage, never opacity. A cell either transmits its
        // background or carries the full pigment through the entire fade.
        let cell = max(1.0, f32(in.raw2 & 255u));
        let pattern = (in.raw2 >> 8u) & 3u;
        let grid = floor(p / cell);
        let threshold = pigment_screen(vec2<u32>(grid), pattern);
        let density = in.color2.a;
        var level = density + min(density, 1.0 - density) * shine * 0.72;
        if spread > 0.0 {
            // Depth grows from the desktop toward the window. Keep the
            // full-density core against the content, starting at spread.
            let centre = (grid + 0.5) * cell;
            let distance = select(-sd_box(centre - half, half, radius), centre.y, band);
            level *= clamp(distance / spread, 0.0, 1.0);
        }
        alpha *= select(0.0, 1.0, threshold < level);
    } else if material == 2u {
        // A saturated enamel body under a convex clear coat. Long soft
        // boxes cross the rim at a slant; a second much narrower reflection
        // sits on the lip, above a deep inner line of pigment.
        let bend = 0.036 * cos(tau * along * 3.0 + sin(phase) * e);
        let glint = v.x + v.y * 0.31 + (u - 0.5) * 0.065 + bend + e * sin(phase) * 0.11;
        let box = max(1.0 - smoothstep(0.048, 0.079, abs(glint - 0.29)),
                      1.0 - smoothstep(0.015, 0.041, abs(glint - 1.09)));
        let sky = 0.5 + 0.5 * cos(tau * (along * 2.0 - 0.16));
        let nose = 1.0 - smoothstep(0.025, 0.155, abs(u - 0.23 - bend));
        let glaze = 1.0 - smoothstep(0.0, 0.31, abs(u - 0.32));
        let lip = smoothstep(0.70, 1.0, u) + 0.31 * (1.0 - smoothstep(0.0, 0.17, u));
        color = mix(base, black, 0.08 + 0.19 * (1.0 - sky) + 0.51 * lip * detail);
        color = mix(color, base, 0.60 * sin(u * 3.141592654));
        let inner_lip = (1.0 - detail) * smoothstep(0.50, 0.78, u);
        color = mix(color, black, inner_lip * 0.54);
        color = mix(color, vec3(0.90, 0.96, 1.0),
                    (0.05 + sky * 0.23 + box * 0.47 + shine * 0.20) * mix(0.53, glaze, detail));
        let thin_glint = 0.76 * box * (1.0 - inner_lip);
        color = mix(color, vec3(1.0), (0.12 + sky * 0.28 + box * 0.59) * mix(thin_glint, nose, detail));
        color += 0.15 * vec3(1.0, 0.90, 0.72) * smoothstep(0.94, 1.0, u) * detail;
    } else if material == 5u {
        let near = min(p, in.size - p);
        let active_corner = p.x < half.x && p.y < half.y;
        let resting_length = min(max(36.0, radius + width * 1.5), min(in.size.x, in.size.y) * 0.28);
        var extension = e * 18.0 * (0.5 + 0.5 * sin(phase - s / perimeter * 6.283185307));
        if determinate {
            let corner_index = select(select(3.0, 2.0, p.x >= half.x), select(0.0, 1.0, p.x >= half.x), p.y < half.y);
            extension = e * 18.0 * clamp(progress * 4.0 - corner_index, 0.0, 1.0);
        }
        if attention { extension = select(0.0, 12.0 + e * 9.0, active_corner); }
        let arm = min(resting_length + extension, min(in.size.x, in.size.y) * 0.38);
        // Empty spans stay empty during activity.
        alpha *= 1.0 - smoothstep(arm - 0.6, arm + 0.6, max(near.x, near.y));
        if attention && active_corner { color = mix(color, white, 0.20 + e * 0.25); }
    } else if material == 7u {
        // A transparent centre transmits the actual surface behind the
        // frame. Opposing rims catch and occlude light. Increasing fluting
        // adds lateral refraction and a small caustic to each ridge.
        let amount = in.color2.a;
        let flutes = max(1.0, round(perimeter / max(4.8, width * 0.58)));
        let x = fract(along * flutes);
        let facet = 1.0 - smoothstep(0.0, 0.63, abs(x - 0.35));
        let focus = 1.0 - smoothstep(0.0, 0.19, abs(x - 0.25));
        let rotation = along * tau * 2.0 + 0.73 + e * sin(phase) * 0.61;
        let split = cos(rotation + 0.65 * (x - 0.5) * amount);
        let tint = mix(base, in.color2.rgb, smoothstep(-0.90, 0.90, split));
        let rim = 1.0 - smoothstep(0.54, 1.50, min(depth, width - depth));
        let glare = 1.0 - smoothstep(0.02, 0.18, abs(fract(v.x + v.y * 0.48 + 0.08 * u + 0.08 * shine) - 0.21));
        let edge = 1.0 - smoothstep(0.06, 0.29, abs(u - 0.25));
        let sky = 0.5 + 0.5 * cos(rotation + u * 2.3);
        let gloss = glare * (0.2 + edge * 0.36) + rim * (0.18 + 0.44 * sky) + shine * 0.18;
        let bevel = 1.0 - smoothstep(0.0, 0.18, abs(u - 0.77 + 0.05 * cos(rotation)));
        let smooth_glass = mix(tint * (1.0 - 0.46 * bevel * detail), vec3(1.0), clamp(gloss, 0.0, 1.0));
        let rib = tint * (0.46 + 0.54 * facet) * (1.0 - 0.26 * detail * u);
        let fluted = mix(rib, vec3(1.0), focus * (0.35 + 0.29 * shine) + 0.15 * shine);
        color = mix(smooth_glass, fluted, amount);
        let opacity = 0.30 + 0.42 * rim + 0.18 * glare + 0.06 * sky + 0.19 * detail * bevel;
        alpha *= mix(min(opacity, 0.98), 0.89 + 0.08 * focus, amount);
    }
    if attention && material != 5u && v.x + v.y < 0.22 {
        color = mix(color, white, (0.35 + 0.25 * e) * (1.0 - smoothstep(0.0, 0.22, v.x + v.y)));
    }
    return vec4(color, in.color.a * alpha);
}

// kind 0: solid. 1: atlas glyph (R = coverage). 2: external RGBA texture.
// 3: rounded fill (params.x = radius). 4: rounded stroke (params.x = radius,
// params.y = thickness). 3 and 4 blend toward color2 along a diagonal
// gradient when color2.a > 0; `phase` slides it (aurora).
fn shade(in: VsOut) -> vec4<f32> {
    if in.kind == 23u {
        // One or two rectangular cores; coverage only feathers OUTSIDE them.
        // Weighted max-union avoids double alpha where the footer meets results.
        // The reading area and footer can have different opacity, in one draw.
        var coverage = 0.0;
        for (var region = 0u; region < min(in.raw2, 2u); region = region + 1u) {
            let at = in.extra + region * 3u;
            let origin = points[at];
            let size = points[at + 1u];
            let feather = points[at + 2u].x;
            let weight = clamp(points[at + 2u].y, 0.0, 1.0);
            let half_size = size * 0.5;
            let outside = max(abs(in.local - origin - half_size) - half_size, vec2(0.0));
            let distance = length(outside);
            var mask = select(0.0, 1.0, distance <= 0.0);
            if feather > 0.0 {
                mask = 1.0 - smoothstep(0.0, feather, distance);
            }
            coverage = max(coverage, mask * weight);
        }
        // fs_main converts RGB for extended-linear output; alpha stays the
        // requested alpha on every target. Never substitute an opaque paper.
        return vec4(in.color.rgb, in.color.a * coverage);
    }
    if in.kind == 22u {
        return carapace(in);
    }
    if in.kind == 20u {
        // Square, pixel-precise core with a small analytic halo outside it.
        let half = in.size * 0.5;
        let core_half = max(half - vec2(in.params.x), vec2(0.0));
        let distance = sd_box(in.local - half, core_half, 0.0);
        let core = 1.0 - smoothstep(-0.5, 0.5, distance);
        let spread = clamp(core_half.y / 6.0, 0.75, 3.0);
        let halo = 0.14 * in.params.y * exp(-pow(max(distance, 0.0) / spread, 2.0) * 0.5);
        return vec4(in.color.rgb, in.color.a * (core + halo * (1.0 - core)));
    }
    if in.kind == 19u {
        return atom(in);
    }
    if in.kind == 18u {
        let scale = in.params.y;
        let head = in.size.x * in.params.x;
        let y = (in.local.y - in.size.y * 0.5) / scale;
        let dx = max(max(-in.local.x, in.local.x-head), 0.0) / scale;
        let d = length(vec2(dx,y));
        let core = exp(-d*d/0.65);
        let halo = 0.10 * exp(-d*d/8.0);
        let tip = exp(-pow((in.local.x-head)/(2.6*scale),2.0)-y*y);
        let coverage = clamp(core+halo+tip,0.0,1.0);
        let body = mix(in.color.rgb,vec3(0.94,0.97,1.0),0.72);
        // Encoded value for a 4x linear-light highlight. No SDR tone map.
        let hot = vec3(1.8248,1.799,1.746);
        return vec4(mix(body,hot,tip),coverage*in.color.a);
    }
    if in.kind == 0u {
        return in.color;
    }
    if in.kind == 17u {
        let pixel = in.params.x;
        let uv = in.local / in.size;
        let cell = floor(in.local / (pixel * 12.0));
        let seed = hash(cell);
        let star = (cell + vec2(hash(cell + vec2(19.0, 7.0)), hash(cell + vec2(2.0, 31.0)))) * pixel * 12.0;
        let life = 3.0 + seed * 7.0;
        let pulse = pow(max(0.0, sin((in.phase / life + seed) * 6.2831853)), 3.0);
        let size = pixel * select(0.75, 1.4, seed > 0.92);
        let delta = abs(in.local - star);
        var alpha = select(0.0, (0.2 + seed * 0.5) * pulse, max(delta.x, delta.y) < size * 0.5 && seed > 0.42);
        alpha *= 1.0 - smoothstep(0.56, 0.77, uv.y);
        var mask = 0.0;
        let aspect = in.size.y / in.size.x;
        let p = uv * vec2(1.0, aspect);
        for (var i = 0u; i < in.raw2; i++) {
            let at = in.extra + i * 2u;
            let a = points[at] * vec2(1.0, aspect);
            let age = points[at + 1u].x;
            var distance = length(p - a);
            if i + 1u < in.raw2 {
                let b = points[at + 2u] * vec2(1.0, aspect);
                let ab = b - a;
                let q = clamp(dot(p - a, ab) / max(dot(ab, ab), 0.000001), 0.0, 1.0);
                distance = length(p - a - ab * q);
            }
            let radius = 0.063 + age * 0.019;
            mask = max(mask, exp(-1.7 * distance * distance / (radius * radius)) * pow(max(0.0, 1.0 - age / 2.3), 1.1));
        }
        if mask > 0.005 {
            let t = in.phase * 0.13;
            let a = uv.x * 1.3 + uv.y * 0.67 + 0.105 * sin(uv.y * 5.1 + t);
            let b = uv.y - uv.x * 0.34 + 0.13 * sin(uv.x * 4.9 - t * 0.6);
            let fold = 0.5 + 0.5 * sin(a * 10.4 - t + b * b * 4.5);
            let density = mask * (0.10 + 0.65 * pow(fold, 1.4));
            let grid = vec2<u32>(floor(in.local / (pixel * 1.0)));
            let threshold = ordered_screen(grid);
            alpha = max(alpha, select(0.0, 0.78, density > threshold));
        }
        return vec4(in.color.rgb, alpha * in.color.a);
    }
    if in.kind == 16u {
        let p = (in.local / in.size - vec2(0.5)) * 2.0;
        let r2 = dot(p, p);
        let falloff = exp(-4.5 * r2) * (1.0 - smoothstep(0.65, 1.0, r2));
        return vec4(in.color.rgb, in.color.a * falloff);
    }
    if in.kind == 15u {
        // Fixed silhouette; reflections advect along the wet stems and orbit.
        let t = in.phase * 0.7853981634;
        let uv = in.uv;
        let orbit = smoothstep(0.66, 0.76, uv.y);
        let direction = mix(vec2(-0.30, 0.954), vec2(0.94, -0.342), orbit);
        let travel = uv.y * 19.0 - uv.x * 7.0 - t;
        let offset = (sin(travel) + 0.3 * sin(travel * 2.0 + t)) * 0.009 * in.color.r;
        let body = textureSample(tex, tex_sampler, uv);
        let reflection = textureSample(tex, tex_sampler, uv + direction * offset);
        let guard = min(textureSample(tex, tex_sampler, uv - direction * 0.012).a,
                        textureSample(tex, tex_sampler, uv + direction * 0.012).a);
        let interior = smoothstep(0.98, 1.0, body.a) * smoothstep(0.98, 1.0, reflection.a) * smoothstep(0.98, 1.0, guard);
        return vec4(mix(body.rgb, reflection.rgb, interior * 0.85), body.a * in.color.a);
    }

    if in.kind == 14u {
        return sky(in);
    }
    if in.kind == 13u {
        // A polygon: `extra` is where its corners start in `points`, raw2
        // how many. Signed distance to the outline (even-odd inside) gives
        // one anti-aliased edge and no seams within, however translucent.
        let start = in.extra;
        let n = in.raw2;
        let p = in.local;
        var d2 = 1.0e18;
        var inside = false;
        for (var i = 0u; i < n; i = i + 1u) {
            let a = points[start + i];
            let b = points[start + (i + 1u) % n];
            let e = b - a;
            let w = p - a;
            let t = clamp(dot(w, e) / max(dot(e, e), 1.0e-6), 0.0, 1.0);
            let q = w - e * t;
            d2 = min(d2, dot(q, q));
            if (a.y <= p.y) != (b.y <= p.y) {
                let x = a.x + (p.y - a.y) * e.x / e.y;
                if p.x < x {
                    inside = !inside;
                }
            }
        }
        var sd = sqrt(d2);
        if inside {
            sd = -sd;
        }
        let cov = 1.0 - smoothstep(-0.75, 0.75, sd);
        return vec4(in.color.rgb, in.color.a * cov);
    }
    if in.kind == 12u {
        // A convex quad: four corners inside the instance box, c0 in params,
        // c1 and c2 as two u16 each in uv.z / uv.w (seen here as bytes), c3
        // in color2's bytes. Signed distance to the polygon gives the edge.
        let c0 = in.params * in.size;
        let c1 = vec2(in.stop3.r * 255.0 + in.stop3.g * 255.0 * 256.0, in.stop3.b * 255.0 + in.stop3.a * 255.0 * 256.0) / 65535.0 * in.size;
        let c2 = vec2(in.stop4.r * 255.0 + in.stop4.g * 255.0 * 256.0, in.stop4.b * 255.0 + in.stop4.a * 255.0 * 256.0) / 65535.0 * in.size;
        let c3 = vec2(in.color2.r * 255.0 + in.color2.g * 255.0 * 256.0, in.color2.b * 255.0 + in.color2.a * 255.0 * 256.0) / 65535.0 * in.size;
        let centre = (c0 + c1 + c2 + c3) * 0.25;
        var corners = array<vec2<f32>, 4>(c0, c1, c2, c3);
        var sd = -1.0e9;
        for (var i = 0u; i < 4u; i = i + 1u) {
            let a = corners[i];
            let b = corners[(i + 1u) % 4u];
            let e = b - a;
            let len = max(length(e), 1.0e-4);
            var n = vec2(e.y, -e.x) / len;
            if dot(n, centre - a) > 0.0 {
                n = -n;
            }
            sd = max(sd, dot(n, in.local - a));
        }
        let cov = 1.0 - smoothstep(-0.75, 0.75, sd);
        return vec4(in.color.rgb, in.color.a * cov);
    }
    if in.kind == 1u || in.kind == 21u || in.kind == 24u {
        var coverage = textureSample(tex, tex_sampler, in.uv).r;
        if in.kind == 24u {
            // Marquee ink. Both edges are in glyph-local pixels.
            let edge = min(in.local.x - bitcast<f32>(in.raw2), bitcast<f32>(in.extra) - in.local.x);
            coverage *= smoothstep(0.0, in.phase, edge);
        }
        return vec4(in.color.rgb, in.color.a * coverage);
    }
    if in.kind == 2u {
        let s = textureSample(tex, tex_sampler, in.uv);
        return vec4(s.rgb, s.a * in.color.a);
    }
    let half = in.size * 0.5;
    let p = in.local - half;
    let d = sd_box(p, half, in.params.x);
    var cov = 1.0 - smoothstep(-0.75, 0.75, d);
    if in.kind == 4u || in.kind == 5u {
        let inner = sd_box(p, half - vec2(in.params.y, in.params.y), max(in.params.x - in.params.y, 0.0));
        cov = cov * smoothstep(-0.75, 0.75, inner);
    }
    var color = in.color;
    if in.kind == 5u {
        // Hazard tape: diagonal stripes of color / color2, `phase` px per stripe.
        let s = (in.local.x + in.local.y) / max(in.phase, 1.0);
        if fract(s * 0.5) >= 0.5 {
            color = in.color2;
        }
        return vec4(color.rgb, color.a * cov);
    }
    let n = in.extra & 0xffu;
    if n >= 2u {
        // Multi-stop ramp along `angle`; looping wraps for the aurora drift.
        let ang = f32((in.extra >> 8u) & 0x3ffu) * 0.017453292;
        let dir = vec2(cos(ang), sin(ang));
        let ext = abs(dir.x) * in.size.x + abs(dir.y) * in.size.y;
        var t = (dot(in.local - in.size * 0.5, dir) / max(ext, 1.0)) + 0.5;
        let looping = ((in.extra >> 18u) & 1u) == 1u;
        if looping {
            t = fract(t + in.phase);
        } else {
            t = clamp(t, 0.0, 1.0);
        }
        color = ramp(t, n, looping, in.color, in.color2, in.stop3, in.stop4);
    } else if in.color2.a > 0.0 {
        let t = (in.local.x + in.local.y) / (in.size.x + in.size.y);
        let g = 0.5 + 0.5 * sin(6.2831853 * (t + in.phase));
        color = mix(in.color, in.color2, g);
    }
    return vec4(color.rgb, color.a * cov);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var color = shade(in);
    // Existing UI and Chromium textures are encoded sRGB. Extended linear
    // surfaces need linear light; SDR snapshots keep their original encoding.
    if globals.padding > 0.0 {
        let rgb = max(color.rgb, vec3(0.0));
        color = vec4(select(rgb / 12.92, pow((rgb + vec3(0.055)) / 1.055, vec3(2.4)), rgb > vec3(0.04045)) * globals.padding, color.a);
        if in.kind == 20u {
            let half = in.size * 0.5;
            let core_half = max(half - vec2(in.params.x), vec2(0.0));
            let distance = sd_box(in.local - half, core_half, 0.0);
            let core = 1.0 - smoothstep(-0.5, 0.5, distance);
            let gain = min(clamp(in.phase, 1.0, 3.0), max(globals.display.x, 1.0));
            // Emit only from the active core, never the halo or surrounding
            // text. The encoded input is clamped before it reaches this path.
            color = vec4(color.rgb * (1.0 + (gain - 1.0) * core), color.a);
        }
    }
    if in.kind == 21u {
        var ink = in.color2.rgb;
        if globals.padding > 0.0 {
            ink = select(ink / 12.92, pow((ink + vec3(0.055)) / 1.055, vec3(2.4)), ink > vec3(0.04045)) * globals.padding;
        }
        color = vec4(mix(color.rgb, ink, in.phase), color.a);
    }
    let radius = min(globals.corner_radius, min(globals.screen.x, globals.screen.y) * 0.5);
    if radius <= 0.0 { return color; }
    let half_size = globals.screen * 0.5;
    let q = abs(in.clip.xy - half_size) - half_size + vec2(radius);
    let distance = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    return color * (1.0 - smoothstep(-0.5, 0.5, distance));
}
