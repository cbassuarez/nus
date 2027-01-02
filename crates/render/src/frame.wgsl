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

@group(0) @binding(2) var reflections: texture_2d_array<f32>;
@group(0) @binding(3) var glass_relief: texture_2d<f32>;
@group(0) @binding(4) var mist: texture_2d<u32>;

fn frame_map(uv: vec2<f32>, layer: i32) -> vec3<f32> {
    return textureSampleLevel(reflections, tex_sampler, uv, layer, 0.0).rgb;
}

fn frame_cut(cut: u32, phase: f32, v: f32) -> vec3<f32> {
    let y = (f32(cut) + clamp(v, 0.5/256.0, 255.5/256.0)) * 0.25;
    return textureSampleLevel(glass_relief, tex_sampler, vec2(phase, y), 0.0).rgb;
}

fn pigment_screen(grid: vec2<u32>, pattern: u32, p: vec2<f32>, cell: f32) -> f32 {
    if pattern == 2u {
        let rank = textureLoad(mist, vec2<i32>(grid & vec2(63u)), 0).x;
        return (f32(rank) + 0.5) / 4096.0;
    }
    if pattern == 1u {
        // Clustered dots on a rotated screen. At high coverage, the gaps
        // become round holes. No side of the frame gets a separate gradient.
        let a = p / max(3.85, cell * 2.34);
        let b = fract(vec2(dot(a, vec2(0.902, 0.43175)), dot(a, vec2(-0.43175, 0.902)))) - 0.5;
        let inv = 0.5 - abs(b);
        return select(max(0.501, 1.0 - 3.141593 * dot(inv, inv)),
                      min(0.499, 3.141593 * dot(b, b)), abs(b.x) + abs(b.y) < 0.5);
    }
    let fine = 0.23 + ordered_screen(grid >> vec2<u32>(1u)) * 0.54;
    // Bayer's alternating parity at half coverage, with its lower bits
    // permuted between rows to avoid synchronised stripes as density fades.
    let x = array<u32, 16>(0,8,4,12,7,15,3,11,1,9,5,13,6,14,2,10);
    let y = array<u32, 16>(0,14,3,13,6,9,5,10,1,15,2,12,7,8,4,11);
    let rank = x[grid.x & 15u] ^ y[grid.y & 15u];
    return (f32(rank) + fine) / 16.0;
}

// kind 22: a material, not a rectangular texture overlay. All light, pigment,
// and activity share the exact same final silhouette.
fn carapace(in: VsOut, detail: bool) -> vec4<f32> {
    if any(in.local < vec2(0.0)) || any(in.local >= in.size) { return vec4(0.0); }
    let half = in.size * 0.5;
    let radius = in.params.x;
    let width = in.params.y;
    if width <= 0.0 || min(in.size.x, in.size.y) <= 0.0 { return vec4(0.0); }
    let p = in.local;
    let outer = sd_box(p - half, half, radius);
    let spread = select(0.0, f32(in.extra >> 8u) / 64.0, (in.extra & 15u) == 1u);
    let extent = width + spread;
    let material = in.extra & 15u;
    let inner = sd_box(p - half, max(half - vec2(extent), vec2(0.0)), max(radius - extent, 0.0));
    // Half a pixel keeps straight Dither edges binary while smoothing
    // curved corners. Wider filtering would tint the first content pixel.
    let aa = select(select(0.6, 0.5, material == 1u), 0.035, detail);
    var alpha = (1.0 - smoothstep(-aa, aa, outer)) * smoothstep(-aa, aa, inner);
    let band = (in.extra & 32u) != 0u;
    if band { alpha *= 1.0 - smoothstep(extent - 0.5, extent + 0.5, p.y); }
    if alpha <= 0.0 { return vec4(0.0); }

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
    let white = vec3(0.969, 0.945, 0.871);
    let along = s / perimeter;
    // A local reflection follows actual progress when known. At rest the
    // light rigs are completely stationary, even if the scene clock runs.
    let delta = abs(select(along, v.x, band) - travel);
    let dist = select(min(delta, 1.0 - delta), delta, determinate);
    let shine = e * (1.0 - smoothstep(0.0, 0.14, dist));
    var color = base;

    if material == 1u {
        // Keep a single pixel lattice across all four sides and corners.
        // Vary area coverage, never opacity. A cell either transmits its
        // background or carries the full pigment through the entire fade.
        let cell = max(1.0, f32(in.raw2 & 255u));
        let pattern = (in.raw2 >> 8u) & 3u;
        let fade = (in.raw2 >> 10u) & 3u;
        let count = max(round(in.size / cell), vec2(1.0));
        let grid = floor(p / in.size * count);
        let threshold = pigment_screen(vec2<u32>(grid), pattern, p, cell);
        let density = in.color2.a;
        var level = density + min(density, 1.0 - density) * shine * 0.72;
        if spread > 0.0 {
            let centre = (grid + 0.5) / count * in.size;
            var d = select(-sd_box(centre - half, half, radius), centre.y, band);
            if pattern == 1u || spread < cell * 2.0 || width < cell {
                d = select(-outer, p.y, band);
            }
            if fade == 0u { d = min(d, extent - d) * 2.0; }
            if fade == 2u { d = extent - d; }
            level *= smoothstep(0.0, spread, d);
        }
        alpha *= select(0.0, 1.0, threshold < level);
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
    } else {
        let light = (f32((in.extra >> 6u) & 255u) - 100.0) / 100.0;
        let scale = f32((in.extra >> 14u) & 63u) / 8.0;
        let finish = (in.extra >> 20u) & 3u;
        let cut = (in.extra >> 22u) & 3u;
        let reverse = (in.extra & (1u << 24u)) != 0u;
        let pitch = in.extra >> 25u;
        let flow = f32(in.raw2 & 65535u) / 65535.0;
        let sample = frame_optics(p, in.size, radius, width, material, base, in.color2.rgb, scale,
            light, in.color2.a, flow, finish, cut, reverse, max(1.0, f32(pitch) * 0.5), pitch, detail);
        color = mix(sample.rgb, white, shine * 0.43);
        alpha *= sample.a;
    }
    if attention && material != 5u && v.x + v.y < 0.22 {
        color = mix(color, white, (0.35 + 0.25 * e) * (1.0 - smoothstep(0.0, 0.22, v.x + v.y)));
    }
    return vec4(color, in.color.a * alpha);
}


// Magnify the upper-left corner in window coordinates. This keeps the cut,
// light rig, Mercury phase and screen origin registered to the real rim.
fn frame_lens(in: VsOut) -> vec4<f32> {
    let pixels = (in.kind & (1u << 9u)) != 0u;
    let paper = (in.kind & (1u << 10u)) != 0u;
    let material = in.extra & 15u;
    let dots = material == 1u;
    let plate = dots && !pixels;
    let corner = material == 5u || material == 9u;
    let radius = in.params.x;
    let extent = max(1.0, in.params.y + select(0.0, f32(in.extra >> 8u) / 64.0, dots));
    let side = min(in.size.x, in.size.y);
    let uv = in.local / in.size;
    let fraction = select(0.195, 0.37, dots);
    var zoom = min(side * fraction / extent, side * 0.596 / max(extent, radius));
    if corner && !pixels {
        var arm = min(max(36.0, radius + in.params.y * 1.5), min(globals.screen.x, globals.screen.y) * 0.28);
        if material == 9u {
            let scale = f32((in.extra >> 14u) & 63u) / 8.0;
            arm = radius + (10.0 + 40.0 * in.color2.a) * scale;
        }
        zoom = min(zoom, side * 0.55 / max(arm, 1.0));
    }
    var origin = vec2(0.103, 0.129) * side;
    if pixels {
        zoom = max(1.0, round(zoom));
        origin = round(origin);
    }
    let point = (in.local - origin) / zoom;
    var rim = in;
    rim.size = globals.screen;
    rim.local = select(point, floor(point) + 0.5, pixels);
    if plate {
        let box = in.size * vec2(0.85, 0.54);
        let scale = max(0.125, f32((in.raw2 >> 12u) & 63u) / 8.0);
        let lens = min(box.x / (140.0 * scale), min(box.y, box.x) / max(4.8 * extent, 2.0 * radius));
        rim.size = round(box / lens);
        rim.local = (in.local - vec2(0.5, 0.365) * in.size) / lens + rim.size * 0.5;
    }
    let sample = carapace(rim, !pixels);
    let h = rim.size * 0.5;
    let outer = sd_box(rim.local - h, h, radius) * zoom / side;
    let inner = sd_box(rim.local - h, h - extent, max(radius - extent, 0.0)) * zoom / side;
    let warm = saturate(0.53 + uv.x * 0.83 - uv.y);
    var slate = mix(vec3(0.154,0.17,0.228),vec3(0.507,0.509,0.51),warm);
    var base = mix(vec3(0.058,0.06,0.08),vec3(0.228,0.238,0.271),warm);
    if paper {
        slate = mix(vec3(0.527,0.513,0.538),vec3(0.961,0.907,0.84),warm);
        base = mix(vec3(0.346,0.309,0.282),vec3(0.749,0.694,0.624),warm);
    }
    if pixels {
        slate = select(vec3(0.24,0.25,0.38),vec3(0.85,0.77,0.71),paper);
        base = select(vec3(0.06),vec3(0.95),paper);
    } else if plate {
        slate = select(vec3(0.121,0.119,0.133),vec3(0.865,0.825,0.77),paper);
        base = select(vec3(0.056,0.056,0.068),vec3(0.957,0.928,0.865),paper);
    } else if !corner {
        slate *= 1.0 - 0.47 * exp(-max(0.0,outer)*20.0);
        base *= 1.0 - 0.62 * exp(-max(0.0,-inner)*24.0);
    }
    let band = (in.extra & 32u) != 0u;
    let content = select(inner < 0.0, outer < 0.0 && rim.local.y > extent, band);
    let grain = fract(52.982 * fract(dot(floor(in.local),vec2(0.06711056,0.00583715)))) - 0.5;
    var color = mix(select(slate,base,content) + grain*0.013, sample.rgb, sample.a);
    if pixels && zoom >= 6.0 {
        let grid = abs(fract(point + 0.5) - 0.5);
        color = mix(color, vec3(0.84), 0.127 * (1.0-smoothstep(0.1,0.86,min(grid.x,grid.y)*zoom)));
    }
    color = mix(color, vec3(0.031,0.034,0.049), 0.976 * smoothstep(0.615,0.89,uv.y));
    return vec4(color, 1.0);
}

@fragment
fn fs_frame(in: VsOut) -> @location(0) vec4<f32> {
    if (in.kind & (1u << 8u)) != 0u { return display_color(in, frame_lens(in)); }
    return display_color(in, carapace(in, false));
}
