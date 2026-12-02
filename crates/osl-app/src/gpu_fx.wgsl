// GPU ports of osl_core::effects (see gpu_fx.rs). Every kernel mirrors the CPU code in
// crates/osl-core/src/effects.rs line for line; the CPU stays the reference.
//
// Buffers (one tile = the item / layer / sprite pixels the effect stack runs over):
//   PX  premultiplied RGBA 0..1 (the CPU `Buf`)
//   NV  surface normals (xyz)
//   F0..F4  scalar fields (alpha, distance, height, blur temps…), picked by index
//   S   [0, 256): stats slots (16 floats each) and registers, [256, 1024): star lists,
//       [1024, …): per-line scratch (distance transform, row reductions)

struct Params { v: array<vec4<f32>, 64> }

@group(0) @binding(0) var<uniform> PR: Params;
@group(0) @binding(1) var<storage, read_write> PX: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> NV: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> F0: array<f32>;
@group(0) @binding(4) var<storage, read_write> F1: array<f32>;
@group(0) @binding(5) var<storage, read_write> F2: array<f32>;
@group(0) @binding(6) var<storage, read_write> F3: array<f32>;
@group(0) @binding(7) var<storage, read_write> F4: array<f32>;
@group(0) @binding(8) var<storage, read_write> S: array<f32>;
@group(1) @binding(0) var TIN: texture_2d<f32>;
@group(1) @binding(1) var TOUT: texture_storage_2d<rgba8unorm, write>;

const STARS: u32 = 256u;
const TMP: u32 = 1024u;
const BIG: f32 = 1e20;
const PI: f32 = 3.14159265358979;

// header: 0 w, 1 h, 2 ox, 3 oy (tile origin in canvas px), 4 canvas w, 5 canvas h, 6 scale
fn p(i: u32) -> f32 { return PR.v[i / 4u][i % 4u]; }
fn pu(i: u32) -> u32 { return u32(p(i)); }
fn pc(i: u32) -> vec4<f32> { return vec4<f32>(p(i), p(i + 1u), p(i + 2u), p(i + 3u)); }
fn W() -> u32 { return pu(0u); }
fn H() -> u32 { return pu(1u); }
fn NPX() -> u32 { return W() * H(); }
fn OX() -> f32 { return p(2u); }
fn OY() -> f32 { return p(3u); }
fn SCALE() -> f32 { return p(6u); }

fn fget(k: u32, i: u32) -> f32 {
    switch k {
        case 0u: { return F0[i]; }
        case 1u: { return F1[i]; }
        case 2u: { return F2[i]; }
        case 3u: { return F3[i]; }
        default: { return F4[i]; }
    }
}
fn fset(k: u32, i: u32, v: f32) {
    switch k {
        case 0u: { F0[i] = v; }
        case 1u: { F1[i] = v; }
        case 2u: { F2[i] = v; }
        case 3u: { F3[i] = v; }
        default: { F4[i] = v; }
    }
}
// clamped-edge field read (the CPU `at` helpers)
fn fat(k: u32, x: i32, y: i32) -> f32 {
    let xx = clamp(x, 0, i32(W()) - 1);
    let yy = clamp(y, 0, i32(H()) - 1);
    return fget(k, u32(yy) * W() + u32(xx));
}
// a size / radius parameter: >= 0 is the value, < 0 reads register S[-v - 1]
fn preg(i: u32) -> f32 {
    let v = p(i);
    if v >= 0.0 { return v; }
    return S[u32(-v - 1.0)];
}
fn stat(slot: u32, k: u32) -> f32 { return S[slot * 16u + k]; }

fn smoothstep_(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn powf(x: f32, y: f32) -> f32 {
    if x <= 0.0 { if y == 0.0 { return 1.0; } return 0.0; }
    return pow(x, y);
}
fn hash01(x0: u32) -> f32 {
    var x = x0;
    x = x ^ (x >> 16u);
    x = x * 0x7feb352du;
    x = x ^ (x >> 15u);
    x = x * 0x846ca68bu;
    x = x ^ (x >> 16u);
    return f32(x & 0x00ffffffu) / f32(0x00ffffffu);
}
fn vnoise(x: f32, y: f32, seed: u32) -> f32 {
    let xf = floor(x);
    let yf = floor(y);
    let fx = x - xf;
    let fy = y - yf;
    let xi = bitcast<u32>(i32(xf));
    let yi = bitcast<u32>(i32(yf));
    let sm = seed * 83492791u;
    let h00 = hash01((xi * 73856093u) ^ (yi * 19349663u) ^ sm);
    let h10 = hash01(((xi + 1u) * 73856093u) ^ (yi * 19349663u) ^ sm);
    let h01 = hash01((xi * 73856093u) ^ ((yi + 1u) * 19349663u) ^ sm);
    let h11 = hash01(((xi + 1u) * 73856093u) ^ ((yi + 1u) * 19349663u) ^ sm);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let a = h00 + (h10 - h00) * sx;
    let b = h01 + (h11 - h01) * sx;
    return (a + (b - a) * sy) * 2.0 - 1.0;
}
// geom::Rng
var<private> rng_state: u32;
fn rng_new(seed: u32) { rng_state = seed * 2654435761u + 0x9e3779b9u; }
fn rng_f() -> f32 { rng_state = rng_state + 0x6d2b79f5u; return hash01(rng_state); }
fn rng_range(a: f32, b: f32) -> f32 { return a + (b - a) * rng_f(); }

fn light_dir(angle: f32, elev: f32) -> vec3<f32> {
    let a = radians(angle);
    let e = radians(elev);
    return vec3<f32>(cos(a) * cos(e), -sin(a) * cos(e), sin(e));
}
fn half_vec(l: vec3<f32>) -> vec3<f32> {
    let v = vec3<f32>(l.x, l.y, l.z + 1.0);
    return v / length(v);
}

// Buf::behind / atop with a straight color and coverage
fn behind(i: u32, c: vec4<f32>, cov: f32) {
    let k = clamp(cov * c.a, 0.0, 1.0);
    if k <= 0.0 { return; }
    var q = PX[i];
    let inv = 1.0 - q.a;
    q = vec4<f32>(q.rgb + c.rgb * k * inv, q.a + k * inv);
    PX[i] = q;
}
fn atop(i: u32, c: vec4<f32>, cov: f32) {
    let k = clamp(cov * c.a, 0.0, 1.0);
    let q = PX[i];
    if k <= 0.0 || q.a <= 0.0 { return; }
    PX[i] = vec4<f32>(c.rgb * k * q.a + q.rgb * (1.0 - k), q.a);
}

// Color::from_f32 → u8 → f32 (the CPU quantizes colors it builds per pixel)
fn q8(v: vec4<f32>) -> vec4<f32> { return round(clamp(v, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0) / 255.0; }
fn rem_euclid(a: f32, b: f32) -> f32 { let r = a - b * trunc(a / b); if r < 0.0 { return r + b; } return r; }
// Color::hsv_shift (deepen < 0 < brighten), on a quantized color
fn hsv_shift(c: vec4<f32>, amount: f32) -> vec4<f32> {
    let r = c.r; let g = c.g; let b = c.b;
    let mx = max(r, max(g, b));
    let mn = min(r, min(g, b));
    let d = mx - mn;
    var h = 0.0;
    if d == 0.0 { h = 0.0; } else if mx == r { h = 60.0 * rem_euclid((g - b) / d, 6.0); } else if mx == g { h = 60.0 * ((b - r) / d + 2.0); } else { h = 60.0 * ((r - g) / d + 4.0); }
    var s = 0.0;
    if mx != 0.0 { s = d / mx; }
    var v = mx;
    let t = min(abs(amount), 1.0);
    let warm = !(h >= 150.0 && h <= 300.0);
    if amount < 0.0 {
        v = v * (1.0 - 0.82 * t);
        s = min(s + (1.0 - s) * 0.55 * t, 1.0);
        if warm { h = h - 14.0 * t; } else { h = h + 16.0 * t; }
    } else {
        v = v + (1.0 - v) * t;
        s = s * (1.0 - 0.4 * t);
        let dh = ((55.0 - h + 540.0) % 360.0) - 180.0;
        h = h + dh * 0.18 * t;
    }
    let hh = rem_euclid(h, 360.0);
    let cc = v * s;
    let x = cc * (1.0 - abs((hh / 60.0) % 2.0 - 1.0));
    var rgb = vec3<f32>(cc, 0.0, x);
    switch u32(hh / 60.0) {
        case 0u: { rgb = vec3<f32>(cc, x, 0.0); }
        case 1u: { rgb = vec3<f32>(x, cc, 0.0); }
        case 2u: { rgb = vec3<f32>(0.0, cc, x); }
        case 3u: { rgb = vec3<f32>(0.0, x, cc); }
        case 4u: { rgb = vec3<f32>(x, 0.0, cc); }
        default: {}
    }
    let m = v - cc;
    return q8(vec4<f32>(rgb + m, c.a));
}

// ------------------------------------------------------------------ dispatch shapes

fn pix_index(wid: vec3<u32>, li: u32) -> u32 { return (wid.y * 65535u + wid.x) * 256u + li; }
fn line_index(wid: vec3<u32>, li: u32) -> u32 { return wid.x * 64u + li; }

// ------------------------------------------------------------------ in / out

// 8: input is premultiplied
@compute @workgroup_size(256)
fn k_load(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let c = textureLoad(TIN, vec2<i32>(i32(i % W()), i32(i / W())), 0);
    if pu(8u) == 1u {
        // a tiny-skia pixmap: already premultiplied
        PX[i] = c;
        return;
    }
    // what a premultiplied 8-bit pixmap holds
    PX[i] = vec4<f32>(round(c.rgb * c.a * 255.0) / 255.0, c.a);
}

@compute @workgroup_size(256)
fn k_store(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let q = PX[i];
    let a = clamp(q.a, 0.0, 1.0);
    textureStore(TOUT, vec2<i32>(i32(i % W()), i32(i / W())), vec4<f32>(clamp(min(q.rgb, vec3<f32>(a)), vec3<f32>(0.0), vec3<f32>(1.0)), a));
}

// ------------------------------------------------------------------ fields

// 8 index, 9 value
@compute @workgroup_size(1)
fn k_set() { S[pu(8u)] = p(9u); }

// 8 dst, 9 mode: 0 alpha, 1 1 - alpha, 2..5 channel 0..3
@compute @workgroup_size(256)
fn k_channel(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let m = pu(9u);
    let q = PX[i];
    var v = q.a;
    if m == 1u { v = 1.0 - q.a; } else if m >= 2u { v = q[m - 2u]; }
    fset(pu(8u), i, v);
}

// distance-transform seed: 8 dst, 9 mode (0: inside = a >= 0.5, 1: inside = a < 0.5)
@compute @workgroup_size(256)
fn k_seed(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let a = PX[i].a;
    var inside = a >= 0.5;
    if pu(9u) == 1u { inside = a < 0.5; }
    fset(pu(8u), i, select(BIG, 0.0, inside));
}

// Felzenszwalb lower envelope over one line. Scratch is interleaved across lines (entry k of
// line l at TMP + k * lines + l) so neighbouring threads touch neighbouring words:
// f[0, n), v[n, 2n), z[2n, 3n + 1).
fn sc(line: u32, lines: u32, k: u32) -> u32 { return TMP + k * lines + line; }
fn edt_line(line: u32, lines: u32, n: u32) {
    let f = 0u;
    let v = n;
    let z = 2u * n;
    var k = 0u;
    S[sc(line, lines, v)] = 0.0;
    S[sc(line, lines, z)] = -3.0e38;
    S[sc(line, lines, z + 1u)] = 3.0e38;
    for (var q = 1u; q < n; q = q + 1u) {
        let qf = f32(q);
        let fq = S[sc(line, lines, f + q)] + qf * qf;
        var s = 0.0;
        loop {
            let vk = u32(S[sc(line, lines, v + k)]);
            let pp = f32(vk);
            s = (fq - (S[sc(line, lines, f + vk)] + pp * pp)) / (2.0 * qf - 2.0 * pp);
            if s <= S[sc(line, lines, z + k)] && k > 0u { k = k - 1u; } else { break; }
        }
        if s <= S[sc(line, lines, z + k)] {
            // k == 0 and the new parabola wins everywhere
            S[sc(line, lines, v)] = qf;
            S[sc(line, lines, z + 1u)] = 3.0e38;
            continue;
        }
        k = k + 1u;
        S[sc(line, lines, v + k)] = qf;
        S[sc(line, lines, z + k)] = s;
        S[sc(line, lines, z + k + 1u)] = 3.0e38;
    }
}
fn edt_out(line: u32, lines: u32, n: u32, q: u32, k: ptr<function, u32>) -> f32 {
    while S[sc(line, lines, 2u * n + *k + 1u)] < f32(q) { *k = *k + 1u; }
    let vk = u32(S[sc(line, lines, n + *k)]);
    let d = f32(q) - f32(vk);
    return d * d + S[sc(line, lines, vk)];
}

// 8 field (in place): squared distance down each column
@compute @workgroup_size(64)
fn k_edt_cols(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let x = line_index(wid, li);
    let w = W();
    let h = H();
    if x >= w { return; }
    let fk = pu(8u);
    for (var y = 0u; y < h; y = y + 1u) { S[sc(x, w, y)] = fget(fk, y * w + x); }
    edt_line(x, w, h);
    var k = 0u;
    for (var q = 0u; q < h; q = q + 1u) { fset(fk, q * w + x, edt_out(x, w, h, q, &k)); }
}

// 8 field (in place): distance along each row, square-rooted
@compute @workgroup_size(64)
fn k_edt_rows(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let y = line_index(wid, li);
    let w = W();
    let h = H();
    if y >= h { return; }
    let fk = pu(8u);
    for (var x = 0u; x < w; x = x + 1u) { S[sc(y, h, x)] = fget(fk, y * w + x); }
    edt_line(y, h, w);
    var k = 0u;
    for (var q = 0u; q < w; q = q + 1u) { fset(fk, y * w + q, sqrt(edt_out(y, h, w, q, &k))); }
}

// box blur pass, one thread per line with a running sum (effects::box_blur_1d, same order of
// additions): 8 src, 9 dst (must differ), 10 radius (preg), 11 vertical
fn blur_r(radius: f32) -> u32 {
    if radius < 0.5 { return 0u; }
    return max(u32(max(radius / 2.0, 0.5)), 1u);
}
fn line_at(line: u32, i: u32, vertical: bool) -> u32 {
    if vertical { return i * W() + line; }
    return line * W() + i;
}
// the same pass, one thread per pixel summing the window directly (small radii)
@compute @workgroup_size(256)
fn k_box_px(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let r = i32(blur_r(preg(10u)));
    let src = pu(8u);
    let w = i32(W());
    let h = i32(H());
    let x = i32(i % W());
    let y = i32(i / W());
    var acc = 0.0;
    if pu(11u) == 0u {
        for (var j = max(x - r, 0); j <= min(x + r, w - 1); j = j + 1) { acc = acc + fget(src, u32(y * w + j)); }
    } else {
        for (var j = max(y - r, 0); j <= min(y + r, h - 1); j = j + 1) { acc = acc + fget(src, u32(j * w + x)); }
    }
    fset(pu(9u), i, acc / f32(2 * r + 1));
}

@compute @workgroup_size(64)
fn k_box(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let line = line_index(wid, li);
    let vertical = pu(11u) == 1u;
    let n = select(W(), H(), vertical);
    if line >= select(H(), W(), vertical) { return; }
    let r = blur_r(preg(10u));
    let src = pu(8u);
    let dst = pu(9u);
    let norm = 1.0 / f32(2u * r + 1u);
    var acc = 0.0;
    for (var k = 0u; k <= min(r, n - 1u); k = k + 1u) { acc = acc + fget(src, line_at(line, k, vertical)); }
    for (var i = 0u; i < n; i = i + 1u) {
        fset(dst, line_at(line, i, vertical), acc * norm);
        let add = i + r + 1u;
        if add < n { acc = acc + fget(src, line_at(line, add, vertical)); }
        if i >= r { acc = acc - fget(src, line_at(line, i - r, vertical)); }
    }
}

// per-row reduction over a field (8: field, 99 = alpha), 9 threshold, 10 mode (0 >=, 1 >)
@compute @workgroup_size(64)
fn k_rows(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let y = line_index(wid, li);
    let w = W();
    if y >= H() { return; }
    let src = pu(8u);
    let t = p(9u);
    let strict = pu(10u) == 1u;
    var n = 0.0; var sx = 0.0; var x0 = 3.0e38; var x1 = -1.0; var vmax = -3.0e38; var vmin = 3.0e38;
    for (var x = 0u; x < w; x = x + 1u) {
        let i = y * w + x;
        var v = 0.0;
        if src == 99u { v = PX[i].a; } else { v = fget(src, i); }
        vmax = max(vmax, v);
        vmin = min(vmin, v);
        let inside = select(v >= t, v > t, strict);
        if inside {
            n = n + 1.0;
            sx = sx + f32(x);
            x0 = min(x0, f32(x));
            x1 = max(x1, f32(x));
        }
    }
    let o = TMP + y * 8u;
    S[o] = n; S[o + 1u] = sx; S[o + 2u] = x0; S[o + 3u] = x1; S[o + 4u] = vmax; S[o + 5u] = vmin;
}
// 8 slot → n, sum x, sum y, x0, y0, x1, y1, max, min
@compute @workgroup_size(1)
fn k_reduce() {
    var n = 0.0; var sx = 0.0; var sy = 0.0; var x0 = 3.0e38; var y0 = 3.0e38; var x1 = -1.0; var y1 = -1.0; var vmax = -3.0e38; var vmin = 3.0e38;
    for (var y = 0u; y < H(); y = y + 1u) {
        let o = TMP + y * 8u;
        let rn = S[o];
        if rn > 0.0 {
            n = n + rn;
            sx = sx + S[o + 1u];
            sy = sy + rn * f32(y);
            x0 = min(x0, S[o + 2u]);
            x1 = max(x1, S[o + 3u]);
            y0 = min(y0, f32(y));
            y1 = f32(y);
        }
        vmax = max(vmax, S[o + 4u]);
        vmin = min(vmin, S[o + 5u]);
    }
    let s = pu(8u) * 16u;
    S[s] = n; S[s + 1u] = sx; S[s + 2u] = sy; S[s + 3u] = x0; S[s + 4u] = y0; S[s + 5u] = x1; S[s + 6u] = y1; S[s + 7u] = vmax; S[s + 8u] = vmin;
}

// facing(): slope toward the light of a blurred height. 8 src, 9 dst, 10 angle, 11 size (preg)
@compute @workgroup_size(256)
fn k_facing(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let src = pu(8u);
    let x = i32(i % W());
    let y = i32(i / W());
    let a = radians(p(10u));
    let l = vec2<f32>(cos(a), -sin(a));
    let gain = max(preg(11u), 1.0) * 1.6;
    let gx = (fat(src, x + 1, y) - fat(src, x - 1, y)) * 0.5;
    let gy = (fat(src, x, y + 1) - fat(src, x, y - 1)) * 0.5;
    fset(pu(9u), i, clamp(-(gx * l.x + gy * l.y) * gain, -1.0, 1.0));
}

// height field from a distance-to-outside field: 8 d, 9 dst, 10 size (preg), 11 profile
// (0 chisel, 1 smooth, 2 dome, 3 ridge)
fn profile(t0: f32, prof: u32) -> f32 {
    let t = clamp(t0, 0.0, 1.0);
    switch prof {
        case 1u: { return sin(t * PI / 2.0); }
        case 2u: { return sqrt(max(1.0 - (1.0 - t) * (1.0 - t), 0.0)); }
        case 3u: {
            if t < 0.45 { return sin(t / 0.45 * PI / 2.0); }
            if t < 0.75 { return 1.0 - 0.45 * sin((t - 0.45) / 0.3 * PI / 2.0); }
            return 0.55 + 0.25 * sin((t - 0.75) / 0.25 * PI / 2.0);
        }
        default: { return t; }
    }
}
@compute @workgroup_size(256)
fn k_height(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let d = fget(pu(8u), i);
    let a = PX[i].a;
    let size = max(preg(10u), 0.5);
    var dd = d - 0.5 + min(a, 1.0) * 0.5;
    if d <= 0.0 { dd = a - 0.5; }
    fset(pu(9u), i, profile(max(dd, 0.0) / size, pu(11u)) * size);
}
// normals from a height field: 8 src, 9 k (depth, signed)
@compute @workgroup_size(256)
fn k_normals(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let src = pu(8u);
    let k = p(9u);
    let x = i32(i % W());
    let y = i32(i / W());
    let gx = (fat(src, x + 1, y) - fat(src, x - 1, y)) * 0.5 * k;
    let gy = (fat(src, x, y + 1) - fat(src, x, y - 1)) * 0.5 * k;
    let l = sqrt(gx * gx + gy * gy + 1.0);
    NV[i] = vec4<f32>(-gx / l, -gy / l, 1.0 / l, 0.0);
}

// alpha (a field) moved by whole pixels: 8 src, 9 dst, 10 dx, 11 dy, 12 fill outside, 13 invert
@compute @workgroup_size(256)
fn k_shift(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let sx = i32(i % W()) - i32(p(10u));
    let sy = i32(i / W()) - i32(p(11u));
    var v = p(12u);
    if sx >= 0 && sy >= 0 && sx < i32(W()) && sy < i32(H()) {
        v = fget(pu(8u), u32(sy) * W() + u32(sx));
        if pu(13u) == 1u { v = 1.0 - v; }
    }
    fset(pu(9u), i, v);
}
// bilinear shift (effects::shifted): 8 src, 9 dst, 10 dx, 11 dy
fn at0(k: u32, x: i32, y: i32) -> f32 {
    if x < 0 || y < 0 || x >= i32(W()) || y >= i32(H()) { return 0.0; }
    return fget(k, u32(y) * W() + u32(x));
}
@compute @workgroup_size(256)
fn k_shift_bilinear(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let src = pu(8u);
    let dx = p(10u);
    let dy = p(11u);
    let fx = floor(dx);
    let fy = floor(dy);
    let tx = dx - fx;
    let ty = dy - fy;
    let sx = i32(i % W()) - i32(fx);
    let sy = i32(i / W()) - i32(fy);
    let v = at0(src, sx, sy) * (1.0 - tx) * (1.0 - ty) + at0(src, sx - 1, sy) * tx * (1.0 - ty) + at0(src, sx, sy - 1) * (1.0 - tx) * ty + at0(src, sx - 1, sy - 1) * tx * ty;
    fset(pu(9u), i, v);
}

// ------------------------------------------------------------------ composite helpers

// behind / atop a color with coverage min(field * mul, 1) (or max with alpha: outline).
// 8 src, 9 mul, 10..13 color, 14 mode (0 behind, 1 atop, 2 outline: max(clamp(w + .5 - d), a)),
// 15 gate slot (+1, 0 = none), 16 outline width
@compute @workgroup_size(256)
fn k_cover(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let gate = pu(15u);
    if gate > 0u && stat(gate - 1u, 0u) <= 0.0 { return; }
    let v = fget(pu(8u), i);
    let c = pc(10u);
    switch pu(14u) {
        case 0u: { behind(i, c, min(v * p(9u), 1.0)); }
        case 1u: { atop(i, c, min(v * p(9u), 1.0)); }
        default: { behind(i, c, max(clamp(p(16u) + 0.5 - v, 0.0, 1.0), PX[i].a)); }
    }
}

// ------------------------------------------------------------------ effects

// bevel: 8 facing field, 9 strength, 12.. highlight, 16.. shadow
@compute @workgroup_size(256)
fn k_bevel(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let f = fget(pu(8u), i);
    atop(i, pc(12u), clamp(f * p(9u), 0.0, 1.0));
    atop(i, pc(16u), clamp(-f * p(9u), 0.0, 1.0));
}

// color overlay. 8 kind (0 solid, 1 linear, 2 radial), 9 fit, 10 mode, 11 opacity, 12 stats slot,
// 16..19 from/center+radius, 20 stop count, 24.. stops (t, r, g, b, a: 8 floats each)
fn blend_channel(mode: u32, b: f32, t: f32) -> f32 {
    switch mode {
        case 1u: { return b * t; }
        case 2u: { return 1.0 - (1.0 - b) * (1.0 - t); }
        case 3u: { return min(b + t, 1.0); }
        case 4u: { if b < 0.5 { return 2.0 * b * t; } return 1.0 - 2.0 * (1.0 - b) * (1.0 - t); }
        case 5u: { return (1.0 - 2.0 * t) * b * b + 2.0 * t * b; }
        default: { return t; }
    }
}
fn stop_t(k: u32) -> f32 { return p(24u + k * 8u); }
fn stop_c(k: u32) -> vec4<f32> { return pc(24u + k * 8u + 1u); }
fn sample_paint(t0: f32) -> vec4<f32> {
    let n = pu(20u);
    let t = clamp(t0, 0.0, 1.0);
    if t <= stop_t(0u) { return stop_c(0u); }
    for (var k = 1u; k < n; k = k + 1u) {
        if t <= stop_t(k) {
            let a = stop_t(k - 1u);
            let b = stop_t(k);
            var f = 0.0;
            if b > a { f = (t - a) / (b - a); }
            return mix(stop_c(k - 1u), stop_c(k), f);
        }
    }
    return stop_c(n - 1u);
}
@compute @workgroup_size(256)
fn k_overlay(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let x = f32(i % W()) + 0.5;
    let y = f32(i / W()) + 0.5;
    var pt = vec2<f32>((x + OX()) / SCALE(), (y + OY()) / SCALE());
    if pu(9u) == 1u {
        let sl = pu(12u);
        if stat(sl, 0u) <= 0.0 { return; }
        let x0 = stat(sl, 3u); let y0 = stat(sl, 4u); let x1 = stat(sl, 5u); let y1 = stat(sl, 6u);
        pt = vec2<f32>((x - x0) / (x1 + 1.0 - x0), (y - y0) / (y1 + 1.0 - y0));
    }
    var c = stop_c(0u);
    let kind = pu(8u);
    if kind == 1u {
        let a = vec2<f32>(p(16u), p(17u));
        let d = vec2<f32>(p(18u), p(19u)) - a;
        c = sample_paint(dot(pt - a, d) / dot(d, d));
    } else if kind == 2u {
        c = sample_paint(length(pt - vec2<f32>(p(16u), p(17u))) / p(18u));
    }
    // the overlay is an 8-bit premultiplied pixmap on the CPU
    let oa = round(c.a * 255.0) / 255.0;
    if oa <= 0.0 { return; }
    let top = (round(c.rgb * c.a * 255.0) / 255.0) / oa;
    let ta = clamp(oa * p(11u), 0.0, 1.0);
    let mode = pu(10u);
    for (var ch = 0u; ch < 3u; ch = ch + 1u) {
        let base = q[ch] / q.a;
        let v = blend_channel(mode, base, top[ch]);
        q[ch] = (base * (1.0 - ta) + v * ta) * q.a;
    }
    PX[i] = q;
}

// noise: 8 amount, 9 scale (buffer px), 10 seed
@compute @workgroup_size(256)
fn k_noise(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let f = max(p(9u), 0.5);
    let x = f32(i % W()) + OX();
    let y = f32(i / W()) + OY();
    let seed = pu(10u);
    let n = vnoise(x / f, y / f, seed) * 0.6 + vnoise(x / (f * 6.0), y / (f * 6.0), seed ^ 0x77u) * 0.4;
    let k = 1.0 + n * p(8u);
    q = vec4<f32>(max(min(q.rgb * k, vec3<f32>(q.a)), vec3<f32>(0.0)), q.a);
    PX[i] = q;
}

// texture: 8 kind (0 brushed, 1 wood, 2 stone, 3 fabric, 4 leather), 9 scale px, 10 angle,
// 11 amount, 12.. tint, 16 seed
fn tn(a: f32, b: f32, k: u32) -> f32 { return vnoise(a, b, pu(16u) + k); }
@compute @workgroup_size(256)
fn k_texture(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let ang = radians(p(10u));
    let sa = sin(ang);
    let ca = cos(ang);
    let s0 = max(p(9u), 0.2);
    let fx = f32(i % W()) + OX();
    let fy = f32(i / W()) + OY();
    let u = (fx * ca + fy * sa) / s0;
    let v = (-fx * sa + fy * ca) / s0;
    var m = 0.0;
    switch pu(8u) {
        case 1u: {
            let warp = tn(u / 18.0, v / 6.0, 1u) * 3.0 + tn(u / 5.0, v / 2.0, 2u) * 0.6;
            let rings = sin((v * 0.9 + warp) * PI);
            let fine = tn(u / 1.2, v * 1.6, 3u) * 0.35;
            m = clamp(rings * 0.65 + fine, -1.0, 1.0);
        }
        case 2u: { m = tn(u / 6.0, v / 6.0, 4u) * 0.6 + tn(u / 1.5, v / 1.5, 5u) * 0.4; }
        case 3u: { m = (sin(u * 2.2) * sin(v * 2.2)) * 0.6 + tn(u / 2.0, v / 2.0, 6u) * 0.4; }
        case 4u: {
            let c = abs(tn(u / 2.0, v / 2.0, 7u));
            m = (0.4 - c) * 1.6 + tn(u / 0.8, v / 0.8, 8u) * 0.2;
        }
        default: { m = tn(u / 25.0, v * 3.0, 9u) * 0.7 + tn(u / 4.0, v * 6.0, 10u) * 0.3; }
    }
    let amount = p(11u);
    let k = amount * max(m, 0.0);
    let lift = amount * 0.35 * max(-m, 0.0);
    let tint = pc(12u);
    let al = q.a;
    for (var c = 0u; c < 3u; c = c + 1u) {
        let v0 = q[c] / al;
        let dv = v0 + (tint[c] - v0) * k * tint.a;
        q[c] = clamp(dv + (1.0 - dv) * lift * 0.5, 0.0, 1.0) * al;
    }
    PX[i] = q;
}

// rim light: 8 d (to outside), 9 facing, 10 width px, 11 softness, 12 strength, 16.. color, 20 gate slot
@compute @workgroup_size(256)
fn k_rim(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    if stat(pu(20u), 0u) <= 0.0 { return; }
    let d = fget(pu(8u), i);
    let f = fget(pu(9u), i);
    let wpx = p(10u);
    let soft = clamp(p(11u), 0.0, 1.0);
    let reach = wpx * (1.0 + 3.0 * soft);
    let hard = clamp(wpx - d + 0.5, 0.0, 1.0);
    let fo = max(1.0 - d / max(reach, 0.5), 0.0);
    let falloff = fo * fo;
    let band = hard + (falloff - hard) * soft;
    atop(i, pc(16u), clamp(band * clamp(f * (2.5 - 1.2 * soft), 0.0, 1.0) * p(12u), 0.0, 1.0));
}

// outline stack. 8 d_out, 9 d_in, 10 weight field, 11 light, 12 stats slot, 13 total outer px,
// 14 ring count; rings from 16, 12 floats each: top rgba, bottom rgba, width px, inner
fn ring_color(r: u32, y: f32) -> vec4<f32> {
    let sl = pu(12u);
    let tot = p(13u);
    let fy0 = stat(sl, 4u) - tot;
    let fy1 = stat(sl, 6u) + tot;
    let t = clamp((y - fy0) / max(fy1 - fy0, 1.0), 0.0, 1.0);
    let o = 16u + r * 12u;
    return mix(pc(o), pc(o + 4u), t);
}
@compute @workgroup_size(256)
fn k_ostack(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    if stat(pu(12u), 0u) <= 0.0 { return; }
    let y = f32(i / W());
    let d_in = fget(pu(9u), i);
    let n = pu(14u);
    var cum = 0.0;
    for (var r = 0u; r < n; r = r + 1u) {
        let o = 16u + r * 12u;
        if p(o + 9u) == 0.0 { continue; }
        let wpx = p(o + 8u);
        let cov = clamp(cum + wpx - d_in + 0.5, 0.0, 1.0) * clamp(d_in - cum + 0.5, 0.0, 1.0);
        if cov > 0.0 { atop(i, ring_color(r, y), cov); }
        cum = cum + wpx;
    }
    let light = p(11u);
    var k = 1.0;
    if light > 0.0 { k = clamp(1.0 - light * fget(pu(10u), i) * 1.4, 1.0 - light, 1.0 + light); }
    let d_out = fget(pu(8u), i);
    cum = 0.0;
    for (var r = 0u; r < n; r = r + 1u) {
        let o = 16u + r * 12u;
        if p(o + 9u) != 0.0 { continue; }
        cum = cum + p(o + 8u);
        let cov = clamp(cum * k - d_out + 0.5, 0.0, 1.0);
        if cov > 0.0 { behind(i, ring_color(r, y), cov); }
    }
}
// outline stack light weight (before blurring): 8 d_out, 9 dst, 10 angle
@compute @workgroup_size(256)
fn k_ostack_raw(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let src = pu(8u);
    let x = i32(i % W());
    let y = i32(i / W());
    let a = radians(p(10u));
    let gx = fat(src, x + 1, y) - fat(src, x - 1, y);
    let gy = fat(src, x, y + 1) - fat(src, x, y - 1);
    let l = sqrt(gx * gx + gy * gy);
    var v = 0.0;
    if l >= 1e-4 { v = (gx * cos(a) + gy * -sin(a)) / l; }
    fset(pu(9u), i, v);
}

// fresnel: 8 d, 9 width px, 10 center, 11 gate slot
@compute @workgroup_size(256)
fn k_fresnel(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    if stat(pu(11u), 0u) <= 0.0 { return; }
    let q = PX[i];
    if q.a <= 0.0 { return; }
    let t = smoothstep_(0.0, max(p(9u), 1.0), fget(pu(8u), i));
    PX[i] = q * (1.0 - (1.0 - clamp(p(10u), 0.0, 1.0)) * t);
}

// core: 8 d, 9 width px, 10 strength, 12.. color, 16 gate slot
@compute @workgroup_size(256)
fn k_core(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    if stat(pu(16u), 0u) <= 0.0 { return; }
    let cov = clamp(smoothstep_(0.0, max(p(9u), 0.5), fget(pu(8u), i)) * p(10u), 0.0, 1.0);
    atop(i, pc(12u), cov);
}

// nebula: 8 stats slot, 9 arms, 10 twist, 11 scale, 12 amount, 13 seed, 16.. color, 20.. core
@compute @workgroup_size(256)
fn k_nebula(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let sl = pu(8u);
    let n = stat(sl, 0u);
    if n < 4.0 { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let cx = stat(sl, 1u) / n;
    let cy = stat(sl, 2u) / n;
    let r0 = sqrt(n / PI);
    let f = 2.6 / max(p(11u), 0.05);
    let seed = pu(13u);
    let u = (f32(i % W()) - cx) / r0;
    let v = (f32(i / W()) - cy) / r0;
    let r = sqrt(u * u + v * v);
    let th = atan2(v, u);
    let fbm = vnoise(u * f, v * f, seed) * 0.55 + vnoise(u * f * 2.3, v * f * 2.3, seed ^ 0x51u) * 0.3 + vnoise(u * f * 5.1, v * f * 5.1, seed ^ 0xa7u) * 0.15;
    var arm = 0.0;
    var streak = 0.0;
    let arms = p(9u);
    if arms > 0.0 {
        let a = cos(arms * (th + p(10u) * 2.4 * log(r + 0.08)) + fbm * 1.8);
        arm = powf(smoothstep_(0.35, 1.0, a), 1.4);
        streak = smoothstep_(0.9, 1.0, a);
    } else {
        arm = smoothstep_(0.1, 0.7, fbm);
        streak = smoothstep_(0.55, 0.75, fbm);
    }
    let body = powf(clamp(1.0 - r, 0.0, 1.0), 0.6);
    let hot = exp(-((r / 0.22) * (r / 0.22)));
    let k = clamp(p(12u) * (body * (arm * (0.55 + 0.6 * fbm) + streak * 0.9) + hot * 0.5), 0.0, 1.0);
    if k <= 0.0 { return; }
    let col = pc(16u);
    let corec = pc(20u);
    let al = q.a;
    for (var c = 0u; c < 3u; c = c + 1u) {
        let cc = col[c] + (corec[c] - col[c]) * hot;
        let base = q[c] / al;
        let vv = 1.0 - (1.0 - base) * (1.0 - cc * k);
        q[c] = clamp(vv, 0.0, 1.0) * al;
    }
    PX[i] = q;
}

// glitter placement (one thread): 8 count, 9 size px, 10 seed, 11 list slot. Stars in canvas px.
@compute @workgroup_size(1)
fn k_glitter_place() {
    rng_new((pu(10u) * 7919u) ^ 0x611u);
    let count = pu(8u);
    let base = max(p(9u), 1.0);
    let cw = p(4u);
    let ch = p(5u);
    var placed = 0u;
    var tries = 0u;
    while placed < count && tries < count * 40u + 40u {
        tries = tries + 1u;
        let x = rng_f() * cw;
        let y = rng_f() * ch;
        let cx = min(u32(x), u32(cw) - 1u);
        let cy = min(u32(y), u32(ch) - 1u);
        let tx = i32(cx) - i32(OX());
        let ty = i32(cy) - i32(OY());
        var a = 0.0;
        if tx >= 0 && ty >= 0 && tx < i32(W()) && ty < i32(H()) { a = PX[u32(ty) * W() + u32(tx)].a; }
        if a < 0.6 { continue; }
        let r = base * rng_range(0.3, 1.0);
        let star = rng_f() < 0.65;
        let bright = rng_range(0.55, 1.0);
        let o = STARS + placed * 4u;
        S[o] = x; S[o + 1u] = y; S[o + 2u] = r; S[o + 3u] = select(-bright, bright, star);
        placed = placed + 1u;
    }
    S[pu(11u) * 16u] = f32(placed);
}
// 8 list slot, 12.. color
@compute @workgroup_size(256)
fn k_glitter(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let n = u32(stat(pu(8u), 0u));
    let col = pc(12u);
    let gx = f32(i % W()) + OX();
    let gy = f32(i / W()) + OY();
    let cw = p(4u);
    let ch = p(5u);
    for (var s = 0u; s < n; s = s + 1u) {
        let o = STARS + s * 4u;
        let x = S[o]; let y = S[o + 1u]; let r = S[o + 2u];
        let star = S[o + 3u] > 0.0;
        let bright = abs(S[o + 3u]);
        let x0 = max(floor(x - r), 0.0);
        let x1 = min(f32(u32(ceil(x + r))), cw - 1.0);
        let y0 = max(floor(y - r), 0.0);
        let y1 = min(f32(u32(ceil(y + r))), ch - 1.0);
        if gx < x0 || gx > x1 || gy < y0 || gy > y1 { continue; }
        let dx = gx + 0.5 - x;
        let dy = gy + 0.5 - y;
        let d = sqrt(dx * dx + dy * dy);
        var m = 0.0;
        if star {
            var ra = 0.0;
            let t1 = 1.0 - abs(dx) / r;
            if t1 > 0.0 { ra = clamp(1.0 - abs(dy) / (r * 0.08 * t1 + 0.45), 0.0, 1.0) * t1 * t1; }
            var rb = 0.0;
            let t2 = 1.0 - abs(dy) / r;
            if t2 > 0.0 { rb = clamp(1.0 - abs(dx) / (r * 0.08 * t2 + 0.45), 0.0, 1.0) * t2 * t2; }
            m = max(ra, rb) + exp(-((d / (r * 0.18)) * (d / (r * 0.18))));
        } else {
            m = clamp(1.0 - d / (r * 0.35), 0.0, 1.0);
        }
        let k = clamp(m * bright * col.a, 0.0, 1.0);
        var q = PX[i];
        if k <= 0.0 || q.a <= 0.0 { continue; }
        q = vec4<f32>(q.rgb * (1.0 - k) + col.rgb * k * q.a, q.a);
        PX[i] = q;
    }
}

// sparkle candidates: 8 dst field, 9 threshold, 10 seed. Key = lum + jitter, -1 = no candidate.
@compute @workgroup_size(256)
fn k_spark_keys(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let q = PX[i];
    var key = -1.0;
    if q.a >= 0.5 {
        let lum = (0.299 * q.r + 0.587 * q.g + 0.114 * q.b) / q.a;
        if lum >= p(9u) {
            let gi = u32(f32(i / W()) + OY()) * u32(p(4u)) + u32(f32(i % W()) + OX());
            key = lum + hash01((gi * 2654435761u) ^ (pu(10u) * 40503u)) * 0.08;
        }
    }
    fset(pu(8u), i, key);
}
// best key per row among candidates not too close to a picked star: 8 keys, 9 min dist, 11 list slot
@compute @workgroup_size(64)
fn k_spark_rows(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let y = line_index(wid, li);
    let w = W();
    if y >= H() { return; }
    let n = u32(stat(pu(11u), 0u));
    let md = p(9u);
    var best = -1.0;
    var bi = 0.0;
    for (var x = 0u; x < w; x = x + 1u) {
        let i = y * w + x;
        let key = fget(pu(8u), i);
        if key <= best { continue; }
        let px = f32(x) + 0.5;
        let py = f32(y) + 0.5;
        var near = false;
        for (var s = 0u; s < n; s = s + 1u) {
            let o = STARS + s * 4u;
            let dx = S[o] - px;
            let dy = S[o + 1u] - py;
            if sqrt(dx * dx + dy * dy) < md { near = true; break; }
        }
        if near { continue; }
        best = key;
        bi = f32(i);
    }
    S[TMP + y * 8u] = best;
    S[TMP + y * 8u + 1u] = bi;
}
// pick the best (lowest index on ties): 8 base px, 9 threshold, 11 list slot
@compute @workgroup_size(1)
fn k_spark_pick() {
    var best = -1.0;
    var bi = 0.0;
    for (var y = 0u; y < H(); y = y + 1u) {
        let k = S[TMP + y * 8u];
        if k > best { best = k; bi = S[TMP + y * 8u + 1u]; }
    }
    if best < 0.0 { return; }
    let sl = pu(11u) * 16u;
    let n = u32(S[sl]);
    let i = u32(bi);
    // jitter is part of the key; the size uses the luminance-plus-jitter like the CPU
    let thr = p(9u);
    var k = 1.0;
    if n > 0u { k = 0.45 + 0.4 * clamp((best - thr) / max(1.0 - thr, 0.05), 0.0, 1.0); }
    let o = STARS + n * 4u;
    S[o] = f32(i % W()) + 0.5;
    S[o + 1u] = f32(i / W()) + 0.5;
    S[o + 2u] = p(8u) * k;
    S[sl] = f32(n + 1u);
}
// 8 list slot, 12.. color. Star positions in tile px.
@compute @workgroup_size(256)
fn k_sparkle(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let n = u32(stat(pu(8u), 0u));
    let col = pc(12u);
    let gx = f32(i % W()) + OX();
    let gy = f32(i / W()) + OY();
    let cw = p(4u);
    let ch = p(5u);
    for (var s = 0u; s < n; s = s + 1u) {
        let o = STARS + s * 4u;
        let sx = S[o] + OX();
        let sy = S[o + 1u] + OY();
        let r = S[o + 2u];
        let x0 = max(floor(sx - r), 0.0);
        let x1 = min(f32(u32(ceil(sx + r))), cw - 1.0);
        let y0 = max(floor(sy - r), 0.0);
        let y1 = min(f32(u32(ceil(sy + r))), ch - 1.0);
        if gx < x0 || gx > x1 || gy < y0 || gy > y1 { continue; }
        let dx = gx + 0.5 - sx;
        let dy = gy + 0.5 - sy;
        let du = (dx + dy) * 0.70710678;
        let dv = (dy - dx) * 0.70710678;
        let m = max(max(sray(dx, dy, r), sray(dy, dx, r)), max(sray(du, dv, r * 0.45), sray(dv, du, r * 0.45)) * 0.7);
        let dd = sqrt(dx * dx + dy * dy);
        let halo = exp(-((dd / (r * 0.22)) * (dd / (r * 0.22)))) * 0.9 + exp(-((dd / (r * 0.5)) * (dd / (r * 0.5)))) * 0.25;
        let k = clamp((m + halo) * col.a, 0.0, 1.0);
        if k <= 0.0 { continue; }
        let q = PX[i];
        PX[i] = vec4<f32>(q.rgb * (1.0 - k) + col.rgb * k, q.a * (1.0 - k) + k);
    }
}
fn sray(u: f32, v: f32, len: f32) -> f32 {
    let t = 1.0 - abs(u) / len;
    if t <= 0.0 { return 0.0; }
    return clamp(1.0 - abs(v) / (len * 0.06 * t + 0.55), 0.0, 1.0) * powf(t, 1.5);
}

// emboss (and relief's lighting): 8 angle, 9 elevation, 10 specular, 11 shininess,
// 12.. highlight, 16.. shadow, 20 diffuse gain, 21 weight by alpha (relief), 22 hl cap (relief)
@compute @workgroup_size(256)
fn k_emboss(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let a = PX[i].a;
    if a <= 0.0 { return; }
    let l = light_dir(p(8u), p(9u));
    let hv = half_vec(l);
    let n = NV[i].xyz;
    let shin = p(11u);
    let diff = dot(n, l) - l.z;
    let spec = powf(max(dot(n, hv), 0.0), shin);
    let flat = powf(hv.z, shin);
    let s = max((spec - flat) / max(1.0 - flat, 1e-3), 0.0) * p(10u);
    let gain = p(20u);
    var hl = clamp(diff * gain, 0.0, 1.0) + s;
    var sh = clamp(-diff * gain, 0.0, 1.0);
    if p(21u) > 0.0 {
        hl = min(hl, 1.0) * a;
        sh = sh * a;
    }
    atop(i, pc(16u), sh);
    atop(i, pc(12u), hl);
}

// form light registers: 8 stats slot (of d), 9 size px (0 = from the form), 10 reg sz, 11 reg smooth
@compute @workgroup_size(1)
fn k_form_regs() {
    let dmax = max(max(stat(pu(8u), 7u), 0.0), 1.0);
    var sz = dmax * 0.95;
    if p(9u) > 0.0 { sz = p(9u); }
    S[pu(10u)] = sz;
    S[pu(11u)] = max(sz * 0.35, 1.2);
    S[pu(10u) + 2u] = dmax;
}
// form light: 8 d, 9 angle, 10 elevation, 11 occlusion, 12 specular, 13 shininess, 14 amount,
// 15 reg sz (dmax at +2), 16.. shadow, 20.. light, 24.. highlight, 30 gate slot
@compute @workgroup_size(256)
fn k_form(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    if stat(pu(30u), 0u) <= 0.0 { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let sz = S[pu(15u)];
    let dmax = S[pu(15u) + 2u];
    let scale = SCALE();
    let l = light_dir(p(9u), p(10u));
    let flat = l.z;
    let hv = half_vec(l);
    let shin = p(13u);
    let flat_spec = powf(hv.z, shin);
    let sh = pc(16u);
    let lc = pc(20u);
    let hl = pc(24u);
    let k = clamp(p(14u), 0.0, 1.0);
    let al = q.a;
    let c = q.rgb / al;
    let n = NV[i].xyz;
    let lam = dot(n, l);
    let small = smoothstep_(3.0, 14.0, dmax / max(scale, 0.01));
    let s_amt = smoothstep_(flat + 0.04, flat - 0.5, lam) * (0.55 + 0.45 * small);
    let l_amt = smoothstep_(flat - 0.02, flat + 0.38, lam);
    let edge = 1.0 - smoothstep_(0.0, sz * 0.32, fget(pu(8u), i));
    let occ = min(p(11u) * edge * (0.35 + 0.65 * s_amt) * small, 1.0);
    let sp = powf(max(dot(n, hv), 0.0), shin);
    let spec = min(max((sp - flat_spec) / max(1.0 - flat_spec, 1e-3), 0.0) * p(12u), 1.0);
    for (var ch = 0u; ch < 3u; ch = ch + 1u) {
        let ts = c[ch] * 0.28 + sh[ch] * 0.72;
        let tl = 1.0 - (1.0 - c[ch]) * (1.0 - lc[ch] * 0.75);
        var v = c[ch] + (ts - c[ch]) * min(s_amt * 0.88 + occ, 1.0);
        v = v + (tl - v) * l_amt * 0.62;
        v = v + (hl[ch] - v) * spec;
        q[ch] = clamp(c[ch] + (v - c[ch]) * k, 0.0, 1.0) * al;
    }
    PX[i] = q;
}

// gemstone placement (one thread): 8 d, 9 stats slot, 10 angle, 11 sparkles, 12 seed, 13 list slot
@compute @workgroup_size(1)
fn k_gem_place() {
    let sl = pu(9u);
    let cnt = stat(sl, 0u);
    let lst = pu(13u) * 16u;
    S[lst] = 0.0;
    if cnt < 4.0 { return; }
    let cx = stat(sl, 1u) / cnt;
    let cy = stat(sl, 2u) / cnt;
    let ext = max(sqrt(cnt / PI), 2.0);
    let ang = radians(p(10u));
    let lx = cos(ang);
    let ly = -sin(ang);
    let gx = cx - lx * ext * 0.36;
    let gy = cy - ly * ext * 0.36;
    rng_new(pu(12u) ^ 0x6e3u);
    var n = 0u;
    var tries = 0u;
    let want = pu(11u);
    while n < want && tries < 400u {
        tries = tries + 1u;
        let x = gx + rng_range(-1.0, 1.0) * ext * 0.6;
        let y = gy + rng_range(-1.0, 1.0) * ext * 0.6;
        let xi = i32(x);
        let yi = i32(y);
        if xi < 0 || yi < 0 || xi >= i32(W()) || yi >= i32(H()) { continue; }
        let ii = u32(yi) * W() + u32(xi);
        if PX[ii].a < 0.5 { continue; }
        if fget(pu(8u), ii) < ext * 0.12 { continue; }
        let len = ext * rng_range(0.05, 0.13);
        let rot = rng_range(0.0, 0.6);
        let o = STARS + n * 4u;
        S[o] = x; S[o + 1u] = y; S[o + 2u] = len; S[o + 3u] = rot;
        n = n + 1u;
    }
    for (var k = 0u; k < 2u; k = k + 1u) {
        var off = 0.2;
        var len = ext * 0.1;
        if k == 0u { off = 0.42; len = ext * 0.2; }
        let fk = f32(k);
        let o = STARS + n * 4u;
        S[o] = cx + lx * ext * off - ly * ext * 0.12 * fk;
        S[o + 1u] = cy + ly * ext * off + lx * ext * 0.12 * fk;
        S[o + 2u] = len;
        S[o + 3u] = 0.0;
        n = n + 1u;
    }
    S[lst] = f32(n);
    S[lst + 1u] = cx; S[lst + 2u] = cy; S[lst + 3u] = ext; S[lst + 4u] = gx; S[lst + 5u] = gy;
}
// gemstone: 8 d, 9 glow, 10 angle, 13 list slot
@compute @workgroup_size(256)
fn k_gem(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let lst = pu(13u) * 16u;
    if S[lst] <= 0.0 { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let n = u32(S[lst]);
    let cx = S[lst + 1u]; let cy = S[lst + 2u]; let ext = S[lst + 3u]; let gx = S[lst + 4u]; let gy = S[lst + 5u];
    let fx = f32(i % W());
    let fy = f32(i / W());
    let w = f32(W());
    let h = f32(H());
    var sp = 0.0;
    for (var s = 0u; s < n; s = s + 1u) {
        let o = STARS + s * 4u;
        let sx = S[o]; let sy = S[o + 1u]; let r = S[o + 2u]; let rot = S[o + 3u];
        let x0 = max(floor(sx - r), 0.0);
        let x1 = min(f32(u32(max(ceil(sx + r), 0.0))), max(w - 1.0, 0.0));
        let y0 = max(floor(sy - r), 0.0);
        let y1 = min(f32(u32(max(ceil(sy + r), 0.0))), max(h - 1.0, 0.0));
        if fx < x0 || fx > x1 || fy < y0 || fy > y1 { continue; }
        let sr = sin(rot);
        let cr = cos(rot);
        let dx = fx + 0.5 - sx;
        let dy = fy + 0.5 - sy;
        let u = dx * cr + dy * sr;
        let v = -dx * sr + dy * cr;
        let m = max(gray(u, v, r), gray(v, u, r));
        let core = clamp(1.0 - sqrt(dx * dx + dy * dy) / (r * 0.28), 0.0, 1.0);
        sp = max(sp, min(m + core, 1.0));
    }
    let g = max(p(9u), 0.0);
    let ang = radians(p(10u));
    let lx = cos(ang);
    let ly = -sin(ang);
    let al = q.a;
    let c = q8(vec4<f32>(q.rgb / al, 1.0));
    let gd = sqrt((fx - gx) * (fx - gx) + (fy - gy) * (fy - gy)) / (ext * 0.95);
    let glow_k = powf(max(1.0 - gd, 0.0), 1.2) * g * 1.15;
    let hb = max(1.0 - gd * 2.4, 0.0);
    let hot = hb * hb * g;
    let proj = ((fx - cx) * lx + (fy - cy) * ly) / ext;
    let dark_k = smoothstep_(0.0, 1.0, proj) * 0.1;
    let rim_k = (1.0 - smoothstep_(0.0, ext * 0.1, fget(pu(8u), i))) * 0.3;
    let deep = hsv_shift(c, -0.55);
    let bright = hsv_shift(c, 0.55);
    let hotc = hsv_shift(c, 0.92);
    var o = c;
    for (var ch = 0u; ch < 3u; ch = ch + 1u) {
        o[ch] = o[ch] + (deep[ch] - o[ch]) * min(dark_k + rim_k, 1.0);
        o[ch] = 1.0 - powf(clamp(1.0 - o[ch], 0.0, 1.0), 1.0 + 1.5 * min(glow_k, 1.2));
        o[ch] = 1.0 - (1.0 - o[ch]) * (1.0 - bright[ch] * min(glow_k, 1.0) * 0.35);
        o[ch] = o[ch] + (hotc[ch] - o[ch]) * min(hot, 1.0);
        o[ch] = o[ch] + (1.0 - o[ch]) * sp * (0.75 + 0.25 * hotc[ch]);
    }
    PX[i] = vec4<f32>(clamp(o.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * al, al);
}
fn gray(a: f32, b: f32, r: f32) -> f32 {
    let t = 1.0 - abs(a) / r;
    if t <= 0.0 { return 0.0; }
    return clamp(1.0 - abs(b) / (r * 0.09 * t + 0.6), 0.0, 1.0) * t;
}

// metal: 8 stats slot, 9 angle, 10 detail, 11 specular, 20 stop count, 24.. stops (as overlay)
@compute @workgroup_size(256)
fn k_metal(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let sl = pu(8u);
    if stat(sl, 0u) <= 0.0 { return; }
    var q = PX[i];
    if q.a <= 0.0 { return; }
    let y0 = stat(sl, 4u);
    let y1 = stat(sl, 6u);
    let hgt = max(y1 - y0, 1.0);
    let l = light_dir(p(9u), 40.0);
    let hv = half_vec(l);
    let lm = max(sqrt(l.x * l.x + l.y * l.y), 1e-3);
    let lxy = vec2<f32>(l.x / lm, l.y / lm);
    let al = q.a;
    let lum = (0.299 * q.r + 0.587 * q.g + 0.114 * q.b) / al;
    let n = NV[i].xyz;
    let rx = 2.0 * n.z * n.x;
    let ry = 2.0 * n.z * n.y;
    let up = -ry;
    let side = rx * lxy.x + ry * lxy.y;
    let yr = (f32(i / W()) - y0) / hgt;
    let flatness = n.z * n.z * n.z * n.z;
    let e1 = (yr - 0.56) / 0.09;
    let e2 = (yr - 0.3) / 0.12;
    let horizon = -0.22 * exp(-(e1 * e1)) + 0.1 * exp(-(e2 * e2));
    let env = 0.08 - 0.16 * yr + horizon * flatness;
    let t = 0.5 + 0.4 * up + 0.14 * side + env + p(10u) * (lum - 0.55);
    let c = sample_paint(t);
    q = vec4<f32>(c.rgb * al, al);
    PX[i] = q;
    let sp = powf(max(dot(n, hv), 0.0), 40.0);
    let flat = powf(hv.z, 40.0);
    let spec = min(max((sp - flat) / max(1.0 - flat, 1e-3), 0.0) * p(11u), 1.0);
    atop(i, vec4<f32>(1.0, 252.0 / 255.0, 235.0 / 255.0, 1.0), spec);
}

// gloss: 8 d, 9 stats slot, 10 opacity, 11 inset px, 12 height
@compute @workgroup_size(256)
fn k_gloss(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let sl = pu(9u);
    if stat(sl, 0u) <= 0.0 { return; }
    let x0 = stat(sl, 3u); let y0 = stat(sl, 4u); let x1 = stat(sl, 5u); let y1 = stat(sl, 6u);
    let x = f32(i % W());
    let y = f32(i / W());
    if x < x0 || x > x1 || y < y0 || y > y1 { return; }
    let ins = p(11u);
    let cx = (x0 + x1) / 2.0;
    let bw = (x1 - x0) / 2.0;
    let gh = max((y1 - y0) * clamp(p(12u), 0.05, 1.0), 1.0);
    let ex = (x - cx) / (bw * 0.92);
    let ey = (y - y0 - ins) / gh;
    let e = ex * ex + ey * ey;
    if ey < 0.0 || e >= 1.0 { return; }
    let edge = smoothstep_(ins, ins + 1.5 * SCALE(), fget(pu(8u), i));
    let fade = powf(1.0 - ey, 0.8) * 0.85 + 0.15;
    atop(i, vec4<f32>(1.0), p(10u) * edge * smoothstep_(1.0, 0.82, e) * fade);
}

// bloom combine: blurred channels in F0..F3, 8 strength
@compute @workgroup_size(256)
fn k_bloom_src(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    // 8 threshold, 9 tinted, 12.. tint
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let q = PX[i];
    var b = vec4<f32>(0.0);
    if q.a > 0.0 {
        let thr = p(8u);
        let lum = 0.299 * q.r + 0.587 * q.g + 0.114 * q.b;
        let k = max((lum - thr) / max(1.0 - thr, 0.05), 0.0);
        if p(9u) > 0.0 {
            let t = pc(12u);
            b = vec4<f32>(t.rgb * lum * k, lum * k);
        } else {
            b = vec4<f32>(q.rgb * k, lum * k);
        }
    }
    F0[i] = b.r; F1[i] = b.g; F2[i] = b.b; F3[i] = b.a;
}
@compute @workgroup_size(256)
fn k_bloom(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let s = p(8u);
    var q = PX[i];
    let add = vec4<f32>(F0[i] * s, F1[i] * s, F2[i] * s, min(F3[i] * s * 1.2, 1.0));
    let na = clamp(q.a + add.a * (1.0 - q.a), 0.0, 1.0);
    for (var c = 0u; c < 3u; c = c + 1u) {
        q[c] = min(q[c] + add[c] * (1.0 - q[c] / max(na, 1e-4)), na);
    }
    q.a = na;
    PX[i] = q;
}
// sharpen: blurred rgb in F0..F2, 8 amount
@compute @workgroup_size(256)
fn k_sharpen(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    var q = PX[i];
    let b = vec3<f32>(F0[i], F1[i], F2[i]);
    let amt = p(8u);
    for (var c = 0u; c < 3u; c = c + 1u) {
        q[c] = clamp(q[c] + (q[c] - b[c]) * amt, 0.0, max(q.a, 0.0));
    }
    PX[i] = q;
}
// blur result: F0..F3 → PX
@compute @workgroup_size(256)
fn k_unpack(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    PX[i] = vec4<f32>(F0[i], F1[i], F2[i], F3[i]);
}

// color adjust: 8 hue, 9 saturation, 10 brightness, 11 contrast
fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let d = mx - mn;
    var h = 0.0;
    if d == 0.0 { h = 0.0; } else if mx == c.r { h = 60.0 * rem_euclid((c.g - c.b) / d, 6.0); } else if mx == c.g { h = 60.0 * ((c.b - c.r) / d + 2.0); } else { h = 60.0 * ((c.r - c.g) / d + 4.0); }
    var s = 0.0;
    if mx != 0.0 { s = d / mx; }
    return vec3<f32>(h, s, mx);
}
fn hsv_to_rgb(h: f32, s: f32, v: f32) -> vec3<f32> {
    let c = v * s;
    let hp = rem_euclid(h, 360.0) / 60.0;
    let x = c * (1.0 - abs(hp % 2.0 - 1.0));
    var rgb = vec3<f32>(c, 0.0, x);
    switch u32(hp) {
        case 0u: { rgb = vec3<f32>(c, x, 0.0); }
        case 1u: { rgb = vec3<f32>(x, c, 0.0); }
        case 2u: { rgb = vec3<f32>(0.0, c, x); }
        case 3u: { rgb = vec3<f32>(0.0, x, c); }
        case 4u: { rgb = vec3<f32>(x, 0.0, c); }
        default: {}
    }
    return rgb + (v - c);
}
@compute @workgroup_size(256)
fn k_adjust(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let q = PX[i];
    if q.a <= 0.0 { return; }
    let a = q.a;
    let hsv = rgb_to_hsv(q.rgb / a);
    let rgb = hsv_to_rgb(hsv.x + p(8u), clamp(hsv.y * p(9u), 0.0, 1.0), hsv.z);
    let adj = clamp(((rgb - 0.5) * p(11u) + 0.5) + p(10u), vec3<f32>(0.0), vec3<f32>(1.0)) * a;
    PX[i] = vec4<f32>(adj, a);
}

// cel shade / hatch registers: 8 stats slot, 9 mode (0 cel: extent * 0.45, 1 hatch: big),
// 10 register
@compute @workgroup_size(1)
fn k_form_size() {
    let n = stat(pu(8u), 0u);
    // facing() blurs by size.max(1)
    var v = max(max(sqrt(n / PI), 1.0) * 0.45, 1.0);
    if pu(9u) == 1u { v = max(sqrt(n) * 0.35, 4.0); }
    S[pu(10u)] = v;
}

// cel shade: 8 facing, 9 stats slot, 10 angle, 11 amount, 12 softness, 16.. shadow, 20.. highlight
@compute @workgroup_size(256)
fn k_cel(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    let sl = pu(9u);
    let n = stat(sl, 0u);
    if n <= 0.0 || PX[i].a <= 0.0 { return; }
    let cx = stat(sl, 1u) / n;
    let cy = stat(sl, 2u) / n;
    let extent = max(sqrt(n / PI), 1.0);
    let ang = radians(p(10u));
    let lx = cos(ang);
    let ly = -sin(ang);
    let thr = (0.5 - clamp(p(11u), 0.0, 1.0)) * 1.2;
    let soft = max(p(12u), 0.005);
    let proj = ((f32(i % W()) - cx) * lx + (f32(i / W()) - cy) * ly) / extent;
    let lit = fget(pu(8u), i) * 0.9 + proj * 0.7;
    atop(i, pc(16u), smoothstep_(thr + soft, thr - soft, lit));
    atop(i, pc(20u), smoothstep_(0.85 - soft, 0.85 + soft, lit));
}

// hatch: 8 facing, 9 stats slot, 10 spacing px, 11 angle, 12 coverage, 16.. color
@compute @workgroup_size(256)
fn k_hatch(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    if stat(pu(9u), 0u) <= 0.0 { return; }
    let sp = max(p(10u), 2.0);
    let ha = radians(p(11u) + 45.0);
    let c = cos(ha);
    let s = sin(ha);
    let thr = 1.0 - clamp(p(12u), 0.0, 1.0) * 1.6;
    let shade = -fget(pu(8u), i) * 2.0;
    if shade < thr { return; }
    let x = f32(i % W()) + OX();
    let y = f32(i / W()) + OY();
    var u = x * c + y * s;
    let v = -x * s + y * c;
    u = u + vnoise(v / (sp * 4.0), u / (sp * 9.0), 7u) * sp * 0.35;
    let t = rem_euclid(u / sp, 1.0);
    let line = clamp(1.0 - (abs(t - 0.5) * 2.0 - 0.0) * 2.2, 0.0, 1.0);
    let fade = clamp((shade - thr) * 3.0, 0.0, 1.0);
    atop(i, pc(16u), line * fade);
}

// gradient map: 8 opacity, 20 stop count, 24.. stops
@compute @workgroup_size(256)
fn k_gradmap(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = pix_index(wid, li);
    if i >= NPX() { return; }
    var q = PX[i];
    if q.a <= 0.0 || pu(20u) == 0u { return; }
    let a = q.a;
    let l = (0.299 * q.r + 0.587 * q.g + 0.114 * q.b) / a;
    let c = sample_paint(l);
    let k = clamp(p(8u), 0.0, 1.0);
    q = vec4<f32>((q.rgb / a * (1.0 - k) + c.rgb * k) * a, a);
    PX[i] = q;
}
