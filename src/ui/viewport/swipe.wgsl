// SPDX-License-Identifier: GPL-3.0-only

fn neck(reach: f32) -> vec4f {
    let ripple = vec4f(30.0, 9.4, 0.43, 1.43);
    let bulge = vec4f(38.5, 19.0, 0.39, 1.80);
    let round = vec4f(44.0, 22.3, 0.39, 2.05);
    let pull = vec4f(54.6, 19.25, 0.236, 1.325);
    let thin = vec4f(47.8, 19.4, 0.26, 0.98);
    let pinch = vec4f(41.1, 22.27, 0.377, 0.879);
    if reach < 12.0 { return vec4f(ripple.x * sqrt(reach / 12.0), reach * 0.78, ripple.zw); }
    if reach < 32.0 { return mix(ripple, bulge, (reach - 12.0) / 20.0); }
    if reach < 50.0 { return mix(bulge, round, (reach - 32.0) / 18.0); }
    if reach < 66.0 { return mix(round, pull, (reach - 50.0) / 16.0); }
    if reach < 74.5 { return mix(pull, thin, (reach - 66.0) / 8.5); }
    return mix(thin, pinch, saturate((reach - 74.5) / 5.5));
}

fn bridge(edge: f32, reach: f32) -> f32 {
    let profile = neck(reach);
    let x = max(0.0, edge) / max(0.001, profile.y);
    let t = 1.0 - pow(x, profile.z);
    let blend = max(0.001, (1.5 - profile.w) * 0.1);
    let u = max(t + blend, 0.0);
    let tail = select(u * u / (4.0 * blend), t, t > blend);
    return profile.x * pow(tail, profile.w);
}

fn chevron(p: vec2f) -> f32 {
    let start = vec2f(p.x + 6.0, abs(p.y));
    let end = vec2f(9.5, 9.35);
    return length(start - end * saturate(dot(start, end) / dot(end, end))) - 1.75;
}

@fragment
fn fs_main(input: RuneShaderIn) -> @location(0) vec4f {
    let gesture = u_rune.params[0];
    let base = u_rune.params[1].rgb;
    let glyph_color = u_rune.params[2].rgb;
    let snap = max(0.0, u_rune.params[3].x);
    let release = u_rune.params[3].y;
    let scale = max(0.15, 1.0 - release * gesture.w);
    let reach = gesture.y * (1.0 - release * (1.0 - gesture.w));
    let radius = gesture.z;
    let local = (input.uv - 0.5) * u_rune.size * vec2f(gesture.x, 1.0);
    let edge = local.x + reach - radius;
    let detached = smoothstep(0.02, 0.20, snap);
    let center = local - vec2f(15.0 * snap, 0.0);
    let stretch = snap * (1.0 - snap);
    let disc = length(center) - (radius + 4.0 * stretch) * scale;
    let lip = mix(7.0, 2.0, gesture.w) * (1.0 - snap) * exp(-local.y * local.y / 270.0);
    let d = disc - bridge(edge, reach) * (1.0 - detached);
    let body = saturate(0.5 - d / max(fwidth(d), 0.001));
    let ripple = saturate((lip - edge) * u_rune.scale) * detached;
    let coverage = max(body, ripple) * step(0.0, edge) * smoothstep(0.0, 1.0, reach);
    let radial = saturate(length(center) / max(0.01, radius * scale));
    let sheen = pow(radial, 3.5) * (0.072 - 0.04 * center.y / radius);
    let rim = 0.07 * exp(-abs(d) * 2.0);
    let glass = base + mix(0.11, sheen + rim, smoothstep(0.0, 25.0, edge));
    let ink = mix(0.75 * smoothstep(34.0, 62.0, reach), 1.0, saturate(snap));
    let p = center / max(0.01, scale);
    let plus = length(vec2f(max(max(abs(p.x), abs(p.y)) - 8.0, 0.0), min(abs(p.x), abs(p.y)))) - 1.75;
    let glyph = select(chevron(p), plus, u_rune.params[3].z > 0.5);
    let mask = saturate(0.5 - glyph * scale * u_rune.scale);
    let color = mix(glass, glyph_color, mask * ink * (1.0 - release * gesture.w));
    return rune_from_srgb(vec4f(color, coverage));
}
