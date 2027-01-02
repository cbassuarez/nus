// Frame Optics. The four ring maps store responses to the studio lights.
// Sample them in the rotating frame of the rim so an arbitrarily sized
// window gets the same reflected light as the rounded Blender section.
const OPTICS_TAU = 6.28318530718;

fn optics_axis(angle: f32) -> vec2<f32> {
    return vec2(cos(angle), sin(angle));
}

fn optics_bell(x: f32) -> f32 {
    return exp(-x * x);
}

fn optics_outward(q: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec2<f32> {
    let d = abs(q) - half_size + vec2(radius);
    let edge = max(d, vec2(0.0)) * sign(q);
    if dot(edge, edge) < 0.00001 {
        // On the inside of a square corner use the closest side.
        if d.x > d.y { return vec2(select(-1.0, 1.0, q.x > 0.0), 0.0); }
        return vec2(0.0, select(-1.0, 1.0, q.y > 0.0));
    }
    return normalize(edge);
}

// Cut tiles encode height, tangent slope and inward slope in local
// coordinates. Bend those slopes around the corner before lighting them.
fn optics_glass(
    p: vec2<f32>, size: vec2<f32>, path: vec2<f32>, v: f32, outward: vec2<f32>,
    width: f32, scale: f32, light: f32, key: vec2<f32>, power: f32,
    finish: u32, cut: u32, reverse: bool, pitch_px: f32, grooves: u32,
    primary: vec3<f32>, secondary: vec3<f32>,
) -> vec4<f32> {
    // An integer number of flutes meets at the perimeter seam.
    let flutes = max(1.0, round(path.y / pitch_px));
    let turn = path.x / path.y;
    let phase = (turn - round(turn)) * flutes;
    let freq = select(1.0, f32(max(1u, grooves)), cut == 1u);
    let tangent = vec2(-outward.y, outward.x);
    let view_axis = vec2(0.82, 0.57);
    let axes = vec2(dot(tangent, view_axis), dot(-outward, view_axis));
    let near_edge = min(v, 1.0 - v);
    let soft = saturate(near_edge / 0.155);
    let shoulders = soft * soft * (3.0 - 2.0 * soft);
    let slope = soft * (1.0 - soft) * 6.0 / 0.155 * sign(0.5 - v);
    let angle = 0.5 * OPTICS_TAU * v;
    let dome = 0.146 * 0.65 * 0.5 * OPTICS_TAU * cos(angle) * pow(max(sin(angle), 0.005), -0.35);
    let amplitude = power * select(0.162, 0.160 / freq, cut == 1u);

    // A reverse cut is seen through the smooth face with some parallax.
    let lens = select(1.0, 0.30, reverse);
    let parallax = (1.0 - lens) * power * shoulders;
    let data = frame_cut(cut, phase + 0.23 * parallax * axes.x,
                         fract(freq * clamp(v - 0.135 * parallax * dome, 0.0001, 0.9999)));
    let gradient = vec2(data.y * shoulders * width * flutes / path.y,
                        data.z * shoulders * freq + data.x * slope) * amplitude;
    let facing = gradient * lens + vec2(0.0, dome);
    let normal = normalize(vec3(outward * facing.y - tangent * facing.x, 1.0));
    let ray = reflect(vec3(0.0, 0.0, -1.0), normal);
    let x = dot(ray.xy, key);
    let y = dot(ray.xy, vec2(-key.y, key.x));
    let softbox = (1.0 - smoothstep(0.126, 0.157, abs(x - 0.38))) * (1.0 - smoothstep(0.68, 0.86, abs(y)));
    let card = (1.0 - smoothstep(0.17, 0.22, abs(y + 0.43))) * (1.0 - smoothstep(0.47, 0.79, abs(x + 0.22)));
    let strip = optics_bell((x + 0.29 * y + 0.52) / 0.032) + 0.68 * optics_bell((x + 0.29 * y + 0.425) / 0.012);
    let warm = optics_bell((y - 0.802 - 0.075 * x) / 0.025);

    // Tint the inner return with the second glass colour from the theme.
    let tint = mix(primary, secondary, 0.34 * smoothstep(0.56, 0.94, v));
    let beam = saturate(v + 0.16 * (dome + gradient.y * select(1.09, -1.67, reverse))
                        + 0.32 * gradient.x * select(1.0, 1.62, reverse));
    let tilt = optics_axis(0.85 * light + gradient.x * 1.45);
    let direction = outward * tilt.x + tangent * tilt.y;
    let bank = frame_map(vec2(0.5) + direction * ((5.89 - 0.79 * beam) / 12.5), 1);
    let caustic = optics_bell((beam - 0.52) / 0.142) + 0.65 * optics_bell((beam - 0.24) / 0.036)
                + 0.46 * optics_bell((beam - 0.79) / 0.019);
    let fire = optics_bell((beam - 0.451) / 0.018) + 0.62 * optics_bell((beam - 0.30) / 0.011);
    var color = tint * (0.17 + 0.63 * caustic + 0.25 * bank.b + 0.13 * data.x * power) + vec3(bank.g * 0.17);
    color += 0.44 * fire * mix(tint, vec3(1.0), 0.63);
    color *= 0.79 + 0.27 * x;
    color += vec3(0.43, 0.70, 0.95) * (0.46 * card + 0.17 * optics_bell((x + 0.13) / 0.29));
    let reflection = saturate(0.72 * softbox + 0.89 * strip + 0.65 * warm);
    color = mix(color, vec3(0.96, 0.98, 1.0), reflection);
    color += vec3(1.0, 0.8, 0.5) * warm * 0.44;
    let fine = optics_bell((near_edge - 0.049) / 0.016);
    let edge = 1.0 - smoothstep(0.024, 0.105, near_edge);
    color = mix(color, 0.16 * tint + vec3(0.45 * bank.g), edge * 0.71);
    color += vec3(0.84, 0.93, 1.0) * (fine * (0.35 + 0.44 * bank.g) + 0.51 * optics_bell((v - 0.89) / 0.022));
    color += 0.32 * optics_bell((v - 0.097) / 0.018) * tint;
    var opacity = 0.57 + 0.34 * edge + 0.18 * optics_bell((v - 0.54) / 0.22) + 0.085 * shoulders * data.x * power;
    let xy = p / size;
    let sweep = optics_bell((xy.x + 0.33 * xy.y - 0.6 - 0.72 * light + 0.035 * ray.y) / 0.036);
    color += vec3(sweep * (0.10 + 0.32 * edge + 0.14 * reflection));
    if finish == 1u {
        // Frost scatters the light. The etch stays fixed as the light moves.
        let grain = floor(p * (17.0 / scale));
        let noise = fract(52.982 * fract(dot(grain, vec2(0.06711056, 0.00583715)))) - 0.5;
        let glow = optics_bell((x - 0.34) / 0.40) * 0.46 + 0.34 * optics_bell((y + 0.28) / 0.38);
        let scatter = 0.63 + 0.18 * x + 0.28 * glow + 0.095 * noise;
        let milky = mix(tint, vec3(0.94, 0.96, 1.0), 0.39) * scatter + vec3(0.067 * bank.g + 0.18 * sweep + 0.10 * caustic);
        color = mix(color, milky, 0.82 - 0.45 * edge) + vec3(0.09 * fine);
        opacity = 0.81 + 0.12 * edge + 0.058 * power * data.x;
    } else if finish == 2u {
        // Split both the strip and the internal caustic by wavelength.
        let incidence = 1.0 - abs(normal.z);
        let rgb = vec3(1.0, 0.0, -1.0);
        let displaced = vec3(beam - 0.53) + rgb * (0.024 + 0.18 * incidence);
        let ring = exp(-displaced * displaced * 194.0);
        let rays = vec3(x + 0.29 * y + 0.5) + rgb * (0.033 + 0.10 * incidence);
        let sparkle = exp(-rays * rays * 866.0);
        let field = vec3(0.5) + 0.5 * cos(vec3(1.98, 4.17, 0.0) + vec3(x * 6.16 - 2.7 * y + 7.0 * incidence));
        color = color * 0.68 + 0.56 * ring + 0.74 * sparkle + 0.42 * field * (0.28 + abs(x)) + vec3(0.16 * reflection);
        opacity = 0.72 + 0.18 * edge + 0.09 * shoulders * power * data.x;
    }
    return saturate(vec4(color, opacity));
}

// Blend neighbouring whole windings so the reflection also joins smoothly
// while the window resizes across a wave-count boundary.
fn optics_wave(count: f32, angle: f32, axis: vec2<f32>, offset: f32) -> vec2<f32> {
    let z = optics_axis(floor(count) * angle + offset);
    let next = z * axis.x + vec2(-z.y, z.x) * axis.y;
    return mix(z, next, smoothstep(0.0, 1.0, fract(count)));
}

fn optics_mercury(
    path: vec2<f32>, depth: f32, width: f32, scale: f32, amount: f32,
    light: f32, phase: f32, tint: vec3<f32>,
) -> vec3<f32> {
    let x = OPTICS_TAU * (fract(path.x / path.y + 0.5) - 0.5);
    let time = OPTICS_TAU * fract(phase);
    let axis = optics_axis(x);
    let v = depth - 0.5;

    // Independent travelling ripples and a slower swell. Each completes
    // a whole number of turns per cycle. Only surface orientation moves.
    let count = path.y / max(42.0 * scale, 7.0 * width);
    let swell = optics_wave(0.31 * count, x, axis, -time + 0.7);
    let crest = optics_wave(count, x, axis, -2.0 * time + 1.56 * swell.y + 2.04 * v);
    let eddy = optics_wave(1.67 * count, x, axis, time + 0.64 * crest.y - 2.8 * v + 0.56);
    let roll = amount * (0.61 * crest.y + 0.28 * eddy.y + 0.33 * swell.y);
    let pitch = amount * (0.68 * crest.x + 0.37 * eddy.x + 0.14 * swell.x);

    // The displacement vanishes at either lip of the silver.
    let shoulder = 4.0 * depth * (1.0 - depth);
    let u = depth - 0.224 * roll * shoulder;
    let azimuth = x - 1.63 + 0.83 * light + 0.7 * pitch * shoulder;
    let uv = vec2(0.5) + optics_axis(azimuth) * ((6.0 - clamp(u, 0.026, 0.974)) / 12.5);
    let bank = frame_map(uv, 2);
    let metal_tint = mix(vec3(0.77, 0.84, 1.0), tint, 0.76);
    let body = metal_tint * (0.135 + 0.168 * shoulder + 0.066 * pitch) + 0.11 * bank;
    let daylight = vec3(0.94, 0.966, 1.0);
    var metal = mix(body, daylight, 0.89 * smoothstep(0.19, 0.95, bank.g));
    let line = 0.482 + 0.127 * light + 0.078 * axis.x * axis.y * 2.0;
    let band = abs(u - line) / (0.073 + 0.029 * pitch);
    metal = mix(metal, daylight, (1.0 - smoothstep(0.38, 1.07, band)) * 0.96);
    metal += 0.115 * daylight * optics_bell(band * 0.62);
    let return_line = u - 0.81 + 0.057 * light - 0.043 * pitch;
    metal = mix(metal, vec3(1.0, 0.951, 0.85), 0.73 * optics_bell(return_line / 0.019));
    metal *= 1.0 - 0.64 * smoothstep(0.87, 0.995, depth);
    var seat = mix(vec3(0.093, 0.052, 0.32), metal_tint * 0.78, 0.17);
    let bevel = optics_bell((depth - 0.055 - 0.016 * pitch) / 0.017);
    seat += vec3(0.47, 0.42, 0.87) * bevel * (0.69 + 0.28 * axis.x);
    return saturate(mix(seat, metal, smoothstep(0.087, 0.102, depth)));
}

// Green records the neutral highlight in the baked maps. Excess blue
// carries the dyed bed and excess red carries the metal trim.
fn optics_pigment(bank: vec3<f32>, dye: vec3<f32>, gold: vec3<f32>) -> vec3<f32> {
    let pigment = max(0.0, bank.b - bank.g);
    let metal = max(0.0, bank.r - bank.g);
    let white = max(0.025, bank.g - min(bank.g * 0.57, pigment * 0.42));
    return saturate(white * vec3(0.97, 0.987, 1.03) + pigment * dye + metal * gold);
}

fn optics_metalwork(
    p: vec2<f32>, size: vec2<f32>, radius: f32, width: f32, enamel: bool,
    tint: vec3<f32>, scale: f32, light: f32, control: f32, full_detail: bool,
) -> vec4<f32> {
    let half_size = size * 0.5;
    let q = p - half_size;
    let near = min(p, size - p);
    let arm = min(radius + (10.0 + 40.0 * control) * scale, min(half_size.x, half_size.y) * 0.81);
    let remaining = arm - max(near.x, near.y);
    let aa = select(0.5, 0.026, full_detail);
    let alpha = select(smoothstep(-aa, aa, remaining), 1.0, enamel);
    if alpha <= 0.0 { return vec4(0.0); }

    let xy = p / size;
    let thin = 1.0 - smoothstep(1.0, 5.0, width / scale);
    let path = carapace_path(p, size, radius);
    let t = OPTICS_TAU * path.x / path.y;
    let light_x = 0.5 + 0.41 * light;
    let outward = optics_outward(q, half_size, radius);
    let position = xy.x + 0.27 * xy.y - light_x;
    let angle = atan2(outward.y, outward.x) + light * 1.23 + 0.62 * position + 0.14 * sin(xy.x * 5.0 - xy.y * 3.0);
    let glint = optics_bell((xy.x - 0.25 * xy.y - light_x + 0.13) / 0.05)
              + 0.48 * optics_bell((xy.y + 0.14 * xy.x + 0.33 * light - 0.66) / 0.11);
    let depth = saturate(-sd_box(q, half_size, radius) / width);
    let dye = pow(tint, vec3(1.38)) * 1.28;
    let gold = mix(vec3(0.89, 0.94, 1.0), vec3(1.0, 0.752, 0.357), select(1.0, control, enamel));
    let layer = select(3i, 0i, enamel);

    // The magnified surface resolves the trim at its original coordinates.
    // At display size integrate across a one-pixel section of the rim.
    let count = select(5u, 1u, full_detail);
    var color = vec3(0.0);
    for (var j = 0u; j < count; j++) {
        let d = select(saturate(depth + (f32(j) - 2.0) * 0.2 / width), depth, full_detail);
        let axis = optics_axis(angle + 0.032 * (d - 0.5));
        let uv = vec2(0.5) + axis * ((6.0 - clamp(d, 0.014, 0.986)) / 12.5);
        let bank = frame_map(uv, layer);
        var lit = optics_pigment(bank, dye, gold);
        let highlight = saturate(glint * optics_bell((d - 0.28) / 0.24));
        if enamel {
            // Engine-turned silver under a convex glaze, between two wires.
            let amp = 1.0 - thin * 0.65;
            let engraved = cos(round(path.y / (2.05 * width)) * t + 3.2 * sin(10.0 * d));
            let body = smoothstep(0.04, 0.2, d) * (1.0 - smoothstep(0.80, 0.99, d));
            let roll = 0.43 + 0.58 * optics_bell((d - 0.37) / 0.27);
            let coat = tint * (roll + 0.095 * amp * engraved) * vec3(0.92, 0.966, 1.1);
            lit = mix(lit * (0.48 + 0.6 * roll), coat, 0.42 * body + 0.27 * thin);
            let flash = optics_bell((xy.x + 0.34 * xy.y - 0.074 - 0.34 * light + 0.055 * (d - 0.34)) / 0.025);
            let rim = optics_bell((d - 0.28 - 0.045 * sin(t * 7.0 + light)) / 0.085);
            lit += vec3(0.31 * rim * amp + 0.50 * flash * (0.34 + 0.66 * rim));
            let wire = 1.0 - smoothstep(0.08, 0.143, min(d, 1.0 - d));
            let alloy = mix(vec3(0.8, 0.91, 1.0), vec3(1.0, 0.704, 0.272), control);
            lit = mix(lit, alloy * (0.67 + 0.32 * bank.r + 0.29 * glint + 0.18 * flash), wire * (1.0 - 0.46 * thin));
        } else {
            // The milled teeth stay registered to the end of each arm.
            let x = remaining / max(1.36 * width, 8.0 * scale);
            let groove = smoothstep(0.22, 0.32, d) * (1.0 - smoothstep(0.68, 0.78, d));
            let cuts = groove * (1.0 - smoothstep(0.15, 0.26, abs(fract(5.5 * x) - 0.5)))
                     * (1.0 - smoothstep(0.96, 1.04, x));
            lit = lit * 0.81 + tint * 0.20 + vec3(optics_bell((d - 0.123) / 0.065) * 0.42);
            lit *= 1.0 - 0.76 * cuts;
            lit += vec3(0.72, 0.5, 0.23) * optics_bell((d - 0.883) / 0.03);
        }
        color += mix(lit, vec3(1.0), 0.65 * highlight) * select(0.2, 1.0, full_detail);
    }
    return vec4(saturate(color), alpha);
}

// Called only on the visible rim. Coverage and activity are applied once
// by carapace() after the material has supplied its straight-alpha colour.
fn frame_optics(
    p: vec2<f32>, size: vec2<f32>, radius: f32, width: f32, material: u32,
    tint: vec3<f32>, secondary: vec3<f32>, scale: f32, light: f32, control: f32,
    phase: f32, finish: u32, cut: u32, reverse: bool, pitch: f32, grooves: u32, full_detail: bool,
) -> vec4<f32> {
    if material == 2u || material == 9u {
        return optics_metalwork(p, size, radius, width, material == 2u, tint, scale, light, control, full_detail);
    }

    // Paired samples in both axes resolve narrow facets at low display scales.
    let offsets = array<vec2<f32>, 8>(
        vec2(-0.40, -0.18), vec2(0.40, 0.18), vec2(-0.14, 0.38), vec2(0.14, -0.38),
        vec2(0.30, -0.08), vec2(-0.30, 0.08), vec2(-0.05, -0.28), vec2(0.05, 0.28),
    );
    let count = select(select(4u, 8u, material == 7u), 1u, full_detail);
    let half_size = size * 0.5;
    let key = optics_axis(0.47 + 1.33 * light);
    let pitch_px = max(1.0, pitch * scale);
    var samples = vec4(0.0);
    for (var i = 0u; i < count; i++) {
        let pos = select(p + offsets[i], p, full_detail);
        let path = carapace_path(pos, size, radius);
        let depth = saturate(-sd_box(pos - half_size, half_size, radius) / width);
        if material == 7u {
            let outward = optics_outward(pos - half_size, half_size, radius);
            samples += optics_glass(pos, size, path, depth, outward, width, scale, light, key, control,
                                    finish, cut, reverse, pitch_px, grooves, tint, secondary);
        } else {
            samples += vec4(optics_mercury(path, depth, width, scale, control, light, phase, tint), 1.0);
        }
    }
    return samples / f32(count);
}
