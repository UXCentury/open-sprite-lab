//! Layer effects on a float premultiplied RGBA buffer.

use crate::geom::hash01;
use std::f32::consts::PI;

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Sample `[(t, color)]` stops at `t` → straight RGBA 0..1.
pub fn sample_stops(stops: &[(f32, Color)], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let first = stops[0];
    if t <= first.0 {
        return first.1.f32();
    }
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b.0 {
            let k = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 0.0 };
            let (ca, cb) = (a.1.f32(), b.1.f32());
            return [0, 1, 2, 3].map(|i| ca[i] + (cb[i] - ca[i]) * k);
        }
    }
    stops[stops.len() - 1].1.f32()
}
use crate::model::{Color, Effect};

pub struct Buf {
    pub w: usize,
    pub h: usize,
    /// premultiplied RGBA 0..1
    pub px: Vec<[f32; 4]>,
}

impl Buf {
    pub fn from_pixmap(p: &tiny_skia::Pixmap) -> Self {
        let px = p
            .data()
            .chunks_exact(4)
            .map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0])
            .collect();
        Buf { w: p.width() as usize, h: p.height() as usize, px }
    }

    pub fn write_to(&self, p: &mut tiny_skia::Pixmap) {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        for (d, s) in p.data_mut().chunks_exact_mut(4).zip(&self.px) {
            let a = s[3].clamp(0.0, 1.0);
            d[3] = q(a);
            // keep premultiplied invariant rgb <= a
            d[0] = q(s[0].min(a));
            d[1] = q(s[1].min(a));
            d[2] = q(s[2].min(a));
        }
    }

    pub fn alpha(&self) -> Vec<f32> {
        self.px.iter().map(|p| p[3]).collect()
    }

    /// Composite a solid color with per-pixel coverage *behind* the existing pixels.
    fn behind(&mut self, c: Color, cov: &[f32]) {
        let [r, g, b, a] = c.f32();
        for (p, k) in self.px.iter_mut().zip(cov) {
            let k = (k * a).clamp(0.0, 1.0);
            if k <= 0.0 {
                continue;
            }
            let inv = 1.0 - p[3];
            p[0] += r * k * inv;
            p[1] += g * k * inv;
            p[2] += b * k * inv;
            p[3] += k * inv;
        }
    }

    /// Like `behind`, with a per-pixel straight color.
    fn behind_with(&mut self, cov: &[f32], col: impl Fn(usize) -> [f32; 4]) {
        for (i, (p, k)) in self.px.iter_mut().zip(cov).enumerate() {
            if *k <= 0.0 {
                continue;
            }
            let [r, g, b, a] = col(i);
            let k = (k * a).clamp(0.0, 1.0);
            let inv = 1.0 - p[3];
            p[0] += r * k * inv;
            p[1] += g * k * inv;
            p[2] += b * k * inv;
            p[3] += k * inv;
        }
    }

    /// Like `atop`, with a per-pixel straight color.
    fn atop_with(&mut self, cov: &[f32], col: impl Fn(usize) -> [f32; 4]) {
        for (i, (p, k)) in self.px.iter_mut().zip(cov).enumerate() {
            if *k <= 0.0 || p[3] <= 0.0 {
                continue;
            }
            let [r, g, b, a] = col(i);
            let k = (k * a).clamp(0.0, 1.0);
            let da = p[3];
            p[0] = r * k * da + p[0] * (1.0 - k);
            p[1] = g * k * da + p[1] * (1.0 - k);
            p[2] = b * k * da + p[2] * (1.0 - k);
        }
    }

    /// Paint a color on top, clipped to existing alpha (source-atop).
    fn atop(&mut self, c: Color, cov: &[f32]) {
        let [r, g, b, a] = c.f32();
        for (p, k) in self.px.iter_mut().zip(cov) {
            let k = (k * a).clamp(0.0, 1.0);
            if k <= 0.0 || p[3] <= 0.0 {
                continue;
            }
            let da = p[3];
            p[0] = r * k * da + p[0] * (1.0 - k);
            p[1] = g * k * da + p[1] * (1.0 - k);
            p[2] = b * k * da + p[2] * (1.0 - k);
        }
    }
}

// ---------------------------------------------------------------- blur

/// Rows per parallel band of the vertical blur pass.
const BAND: usize = 64;

fn box_blur_1d(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    use rayon::prelude::*;
    let norm = 1.0 / (2 * r + 1) as f32;
    if horizontal {
        // rows are independent: one running sum per row
        dst.par_chunks_mut(w.max(1)).zip(src.par_chunks(w.max(1))).for_each(|(d, s)| {
            let n = s.len();
            let mut acc = 0.0;
            for v in &s[..=r.min(n.saturating_sub(1))] {
                acc += v;
            }
            // left padding is zero
            for i in 0..n {
                d[i] = acc * norm;
                let add = i + r + 1;
                if add < n {
                    acc += s[add];
                }
                if i >= r {
                    acc -= s[i - r];
                }
            }
        });
        return;
    }
    // vertical: walk rows with one running sum per column (contiguous memory), in bands of
    // rows that each start their sums from scratch so they can run in parallel
    dst.par_chunks_mut((w * BAND).max(1)).enumerate().for_each(|(band, d)| {
        let y0 = band * BAND;
        let rows = d.len() / w.max(1);
        let mut acc = vec![0.0f32; w];
        // window for row y0 is rows y0-r ..= y0+r (rows outside the image are zero)
        for y in y0.saturating_sub(r)..=(y0 + r).min(h.saturating_sub(1)) {
            for (a, v) in acc.iter_mut().zip(&src[y * w..y * w + w]) {
                *a += v;
            }
        }
        for j in 0..rows {
            let y = y0 + j;
            for (o, a) in d[j * w..j * w + w].iter_mut().zip(&acc) {
                *o = a * norm;
            }
            let add = y + r + 1;
            if add < h {
                for (a, v) in acc.iter_mut().zip(&src[add * w..add * w + w]) {
                    *a += v;
                }
            }
            if y >= r {
                let sub = y - r;
                for (a, v) in acc.iter_mut().zip(&src[sub * w..sub * w + w]) {
                    *a -= v;
                }
            }
        }
    });
}

pub fn blur(ch: &[f32], w: usize, h: usize, radius: f32) -> Vec<f32> {
    if radius < 0.5 {
        return ch.to_vec();
    }
    // three box passes approximate a gaussian with sigma ≈ radius/2
    let r = ((radius / 2.0).max(0.5) as usize).max(1);
    let mut a = ch.to_vec();
    let mut b = vec![0.0; ch.len()];
    for _ in 0..3 {
        box_blur_1d(&a, &mut b, w, h, r, true);
        box_blur_1d(&b, &mut a, w, h, r, false);
    }
    // running sums leave tiny negative residue where the input is 0
    let lo = ch.iter().cloned().fold(f32::MAX, f32::min).min(0.0);
    for v in a.iter_mut() {
        if *v < lo {
            *v = lo;
        }
    }
    a
}

// ---------------------------------------------------------------- distance

fn edt_1d(f: &[f64], d: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let qf = q as f64;
        let mut s;
        loop {
            let p = v[k] as f64;
            s = ((f[q] + qf * qf) - (f[v[k]] + p * p)) / (2.0 * qf - 2.0 * p);
            if s <= z[k] {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    #[allow(clippy::needless_range_loop)] // q is both the index and the coordinate
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k] as f64;
        d[q] = (q as f64 - p).powi(2) + f[v[k]];
    }
}

/// Euclidean distance from each pixel to the nearest pixel where `inside` is true.
pub fn distance_to(inside: &[bool], w: usize, h: usize) -> Vec<f32> {
    use rayon::prelude::*;
    const INF: f64 = 1e20;
    // columns first (each column independent), kept column-major
    let cols: Vec<Vec<f64>> = (0..w)
        .into_par_iter()
        .map(|x| {
            let f: Vec<f64> = (0..h).map(|y| if inside[y * w + x] { 0.0 } else { INF }).collect();
            let (mut d, mut v, mut z) = (vec![0.0f64; h], vec![0usize; h], vec![0.0f64; h + 1]);
            edt_1d(&f, &mut d, &mut v, &mut z);
            d
        })
        .collect();
    // then rows
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
        let f: Vec<f64> = cols.iter().map(|c| c[y]).collect();
        let (mut d, mut v, mut z) = (vec![0.0f64; w], vec![0usize; w], vec![0.0f64; w + 1]);
        edt_1d(&f, &mut d, &mut v, &mut z);
        for (o, d) in row.iter_mut().zip(&d) {
            *o = d.sqrt() as f32;
        }
    });
    out
}

fn dilate(alpha: &[f32], w: usize, h: usize, width: f32) -> Vec<f32> {
    let inside: Vec<bool> = alpha.iter().map(|&a| a >= 0.5).collect();
    if !inside.iter().any(|&b| b) {
        return vec![0.0; alpha.len()];
    }
    let d = distance_to(&inside, w, h);
    d.iter().zip(alpha).map(|(d, a)| (width + 0.5 - d).clamp(0.0, 1.0).max(*a)).collect()
}

// ---------------------------------------------------------------- lighting

/// Unit surface normals from a crisp distance-field height map.
/// `profile`: chisel | smooth | dome | ridge. `size` in buffer px.
pub fn height_normals(alpha: &[f32], w: usize, h: usize, size: f32, profile: &str, depth: f32, inset: bool) -> Vec<[f32; 3]> {
    height_normals_smooth(alpha, w, h, size, profile, depth, inset, 1.2)
}

/// Like `height_normals`, with extra smoothing of the height field (px). Large smoothing rounds
/// off the distance field's medial-axis ridges (the "roof" crease on rectangles).
#[allow(clippy::too_many_arguments)]
pub fn height_normals_smooth(alpha: &[f32], w: usize, h: usize, size: f32, profile: &str, depth: f32, inset: bool, smooth: f32) -> Vec<[f32; 3]> {
    let outside: Vec<bool> = alpha.iter().map(|&a| a < 0.5).collect();
    let d = distance_to(&outside, w, h);
    let size = size.max(0.5);
    let prof = |t: f32| -> f32 {
        let t = t.clamp(0.0, 1.0);
        match profile {
            "smooth" => (t * PI / 2.0).sin(),
            "dome" => (1.0 - (1.0 - t) * (1.0 - t)).max(0.0).sqrt(),
            "ridge" => {
                if t < 0.45 {
                    (t / 0.45 * PI / 2.0).sin()
                } else if t < 0.75 {
                    1.0 - 0.45 * ((t - 0.45) / 0.3 * PI / 2.0).sin()
                } else {
                    0.55 + 0.25 * ((t - 0.75) / 0.25 * PI / 2.0).sin()
                }
            }
            _ => t,
        }
    };
    // sub-pixel edge: use coverage for the outermost ring so the bevel is anti-aliased
    let mut hgt: Vec<f32> = d
        .iter()
        .zip(alpha)
        .map(|(d, a)| {
            let dd = if *d <= 0.0 { a - 0.5 } else { d - 0.5 + a.min(1.0) * 0.5 };
            prof(dd.max(0.0) / size) * size
        })
        .collect();
    hgt = blur(&hgt, w, h, smooth.max(1.2));
    // keep the silhouette edge: smoothing must not raise the outside
    let k = depth * if inset { -1.0 } else { 1.0 };
    let mut n = vec![[0.0f32, 0.0, 1.0]; alpha.len()];
    use rayon::prelude::*;
    n.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let at = |xx: isize, yy: isize| -> f32 {
                let xx = xx.clamp(0, w as isize - 1) as usize;
                let yy = yy.clamp(0, h as isize - 1) as usize;
                hgt[yy * w + xx]
            };
            let (xi, yi) = (x as isize, y as isize);
            let gx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * k;
            let gy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * k;
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            *o = [-gx / l, -gy / l, 1.0 / l];
        }
    });
    n
}

/// `a` moved by (dx, dy) px, bilinear.
fn shifted(a: &[f32], w: usize, h: usize, dx: f32, dy: f32) -> Vec<f32> {
    let at = |x: isize, y: isize| -> f32 {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize { 0.0 } else { a[y as usize * w + x as usize] }
    };
    let (fx, fy) = (dx.floor(), dy.floor());
    let (tx, ty) = (dx - fx, dy - fy);
    let (ix, iy) = (fx as isize, fy as isize);
    let mut out = vec![0.0; a.len()];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let (sx, sy) = (x - ix, y - iy);
            let v = at(sx, sy) * (1.0 - tx) * (1.0 - ty) + at(sx - 1, sy) * tx * (1.0 - ty) + at(sx, sy - 1) * (1.0 - tx) * ty + at(sx - 1, sy - 1) * tx * ty;
            out[y as usize * w + x as usize] = v;
        }
    }
    out
}

pub fn light_dir(angle_deg: f32, elev_deg: f32) -> [f32; 3] {
    let (a, e) = (angle_deg.to_radians(), elev_deg.to_radians());
    [a.cos() * e.cos(), -a.sin() * e.cos(), e.sin()]
}

/// Slope toward the light from a blurred alpha height field, -1..1.
fn facing(alpha: &[f32], w: usize, h: usize, size: f32, angle_deg: f32) -> Vec<f32> {
    let hgt = blur(alpha, w, h, size.max(1.0));
    let a = angle_deg.to_radians();
    let (lx, ly) = (a.cos(), -a.sin());
    let gain = size.max(1.0) * 1.6;
    let mut out = vec![0.0; alpha.len()];
    for y in 0..h {
        for x in 0..w {
            let at = |xx: isize, yy: isize| -> f32 {
                let xx = xx.clamp(0, w as isize - 1) as usize;
                let yy = yy.clamp(0, h as isize - 1) as usize;
                hgt[yy * w + xx]
            };
            let gx = (at(x as isize + 1, y as isize) - at(x as isize - 1, y as isize)) * 0.5;
            let gy = (at(x as isize, y as isize + 1) - at(x as isize, y as isize - 1)) * 0.5;
            // the slope rising away from the light faces it
            out[y * w + x] = (-(gx * lx + gy * ly) * gain).clamp(-1.0, 1.0);
        }
    }
    out
}

pub fn value_noise2(x: f32, y: f32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (xi, yi) = (xi as i32, yi as i32);
    let h = |i: i32, j: i32| hash01((i as u32).wrapping_mul(73856093) ^ (j as u32).wrapping_mul(19349663) ^ seed.wrapping_mul(83492791));
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(fx), s(fy));
    let a = h(xi, yi) + (h(xi + 1, yi) - h(xi, yi)) * sx;
    let b = h(xi, yi + 1) + (h(xi + 1, yi + 1) - h(xi, yi + 1)) * sx;
    (a + (b - a) * sy) * 2.0 - 1.0
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let c = v * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    (r + m, g + m, b + m)
}

pub fn blend_channel(mode: &str, b: f32, t: f32) -> f32 {
    match mode {
        "multiply" => b * t,
        "screen" => 1.0 - (1.0 - b) * (1.0 - t),
        "add" => (b + t).min(1.0),
        "overlay" => {
            if b < 0.5 {
                2.0 * b * t
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - t)
            }
        }
        "soft_light" => (1.0 - 2.0 * t) * b * b + 2.0 * t * b,
        _ => t,
    }
}

/// Re-aim an effect authored for the default top-left light (120°) at `light`: light angles
/// turn by the difference, cast shadow offsets swing around to stay opposite the light, and
/// rendered bevels take the light's elevation.
pub fn relight(fx: &Effect, light: &crate::model::Light) -> Effect {
    let delta = light.angle - 120.0;
    let mut e = fx.clone();
    let turn = |a: &mut f32| *a = (*a + delta).rem_euclid(360.0);
    let swing = |dx: &mut f32, dy: &mut f32| {
        let (sn, cs) = delta.to_radians().sin_cos();
        let (x, ym) = (*dx, -*dy);
        *dx = x * cs - ym * sn;
        *dy = -(x * sn + ym * cs);
    };
    match &mut e {
        Effect::Bevel { angle, .. }
        | Effect::Gemstone { angle, .. }
        | Effect::Metal { angle, .. }
        | Effect::CelShade { angle, .. }
        | Effect::Hatch { angle, .. }
        | Effect::RimLight { angle, .. }
        | Effect::OutlineStack { angle, .. } => turn(angle),
        Effect::Emboss { angle, elevation, .. } | Effect::Relief { angle, elevation, .. } | Effect::FormLight { angle, elevation, .. } => {
            turn(angle);
            if let Some(el) = light.elevation {
                *elevation = el;
            }
        }
        Effect::DropShadow { dx, dy, .. } | Effect::InnerShadow { dx, dy, .. } => swing(dx, dy),
        _ => {}
    }
    e
}

/// Apply one effect. `scale` converts sprite pixels to buffer pixels.
/// `overlay` must be provided for ColorOverlay (the paint rendered to a buffer).
pub fn apply(buf: &mut Buf, fx: &Effect, scale: f32, overlay: Option<&Buf>) {
    let (w, h) = (buf.w, buf.h);
    match fx {
        Effect::Outline { color, width } => {
            let a = buf.alpha();
            let d = dilate(&a, w, h, width * scale);
            buf.behind(*color, &d);
        }
        Effect::Glow { color, radius, strength } => {
            let a = buf.alpha();
            let g: Vec<f32> = blur(&a, w, h, radius * scale).iter().map(|v| (v * strength * 2.0).min(1.0)).collect();
            buf.behind(*color, &g);
        }
        Effect::InnerGlow { color, radius, strength } => {
            let inv: Vec<f32> = buf.px.iter().map(|p| 1.0 - p[3]).collect();
            let b = blur(&inv, w, h, radius * scale);
            let cov: Vec<f32> = b.iter().map(|v| (v * strength * 2.0).min(1.0)).collect();
            buf.atop(*color, &cov);
        }
        Effect::DropShadow { color, dx, dy, blur: r } => {
            let a = buf.alpha();
            let (ox, oy) = ((dx * scale).round() as isize, (dy * scale).round() as isize);
            let mut s = vec![0.0; a.len()];
            for y in 0..h as isize {
                for x in 0..w as isize {
                    let (sx, sy) = (x - ox, y - oy);
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        s[y as usize * w + x as usize] = a[sy as usize * w + sx as usize];
                    }
                }
            }
            let s = blur(&s, w, h, r * scale);
            buf.behind(*color, &s);
        }
        Effect::Bevel { size, angle, strength, highlight, shadow } => {
            let a = buf.alpha();
            let f = facing(&a, w, h, size * scale, *angle);
            let hl: Vec<f32> = f.iter().map(|v| (v * strength).clamp(0.0, 1.0)).collect();
            let sh: Vec<f32> = f.iter().map(|v| (-v * strength).clamp(0.0, 1.0)).collect();
            buf.atop(*highlight, &hl);
            buf.atop(*shadow, &sh);
        }
        Effect::ColorOverlay { mode, opacity, .. } => {
            let Some(ov) = overlay else { return };
            for (p, o) in buf.px.iter_mut().zip(&ov.px) {
                if p[3] <= 0.0 || o[3] <= 0.0 {
                    continue;
                }
                let ta = (o[3] * opacity).clamp(0.0, 1.0);
                for c in 0..3 {
                    let base = p[c] / p[3];
                    let top = o[c] / o[3];
                    let v = blend_channel(mode, base, top);
                    p[c] = (base * (1.0 - ta) + v * ta) * p[3];
                }
            }
        }
        Effect::Noise { amount, scale: fs, seed } => {
            let f = (fs * scale).max(0.5);
            for y in 0..h {
                for x in 0..w {
                    let p = &mut buf.px[y * w + x];
                    if p[3] <= 0.0 {
                        continue;
                    }
                    let n = value_noise2(x as f32 / f, y as f32 / f, *seed) * 0.6
                        + value_noise2(x as f32 / (f * 6.0), y as f32 / (f * 6.0), seed ^ 0x77) * 0.4;
                    let k = 1.0 + n * amount;
                    for c in 0..3 {
                        p[c] = (p[c] * k).min(p[3]).max(0.0);
                    }
                }
            }
        }
        Effect::Hatch { color, spacing, angle, coverage } => {
            let a = buf.alpha();
            let inside: Vec<bool> = a.iter().map(|&v| v >= 0.5).collect();
            let n = inside.iter().filter(|b| **b).count();
            if n == 0 {
                return;
            }
            let big = ((n as f32).sqrt() * 0.35).max(4.0);
            let f = facing(&a, w, h, big, *angle);
            let sp = (spacing * scale).max(2.0);
            let ha = (angle + 45.0).to_radians();
            let (c, s) = (ha.cos(), ha.sin());
            let thr = 1.0 - coverage.clamp(0.0, 1.0) * 1.6;
            let mut cov = vec![0.0; a.len()];
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let shade = -f[i] * 2.0;
                    if shade < thr {
                        continue;
                    }
                    let u = x as f32 * c + y as f32 * s;
                    let v = -(x as f32) * s + y as f32 * c;
                    // wobbly pen lines
                    let u = u + value_noise2(v / (sp * 4.0), u / (sp * 9.0), 7) * sp * 0.35;
                    let t = (u / sp).rem_euclid(1.0);
                    let line = (1.0 - ((t - 0.5).abs() * 2.0 - 0.0) * 2.2).clamp(0.0, 1.0);
                    let fade = ((shade - thr) * 3.0).clamp(0.0, 1.0);
                    cov[i] = line * fade;
                }
            }
            buf.atop(*color, &cov);
        }
        Effect::CelShade { shadow, highlight, angle, amount, softness } => {
            let a = buf.alpha();
            let inside: Vec<bool> = a.iter().map(|&v| v >= 0.5).collect();
            let n = inside.iter().filter(|b| **b).count();
            if n == 0 {
                return;
            }
            // centroid + radius estimate give a planar light split across the whole form,
            // the blurred-silhouette slope bends it around the edges like real volume
            let (mut cx, mut cy) = (0.0f32, 0.0f32);
            for y in 0..h {
                for x in 0..w {
                    if inside[y * w + x] {
                        cx += x as f32;
                        cy += y as f32;
                    }
                }
            }
            cx /= n as f32;
            cy /= n as f32;
            let extent = (n as f32 / PI).sqrt().max(1.0);
            let f = facing(&a, w, h, extent * 0.45, *angle);
            let ang = angle.to_radians();
            let (lx, ly) = (ang.cos(), -ang.sin());
            let thr = (0.5 - amount.clamp(0.0, 1.0)) * 1.2;
            let soft = softness.max(0.005);
            let mut sh = vec![0.0; a.len()];
            let mut hl = vec![0.0; a.len()];
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    if a[i] <= 0.0 {
                        continue;
                    }
                    let proj = ((x as f32 - cx) * lx + (y as f32 - cy) * ly) / extent;
                    let lit = f[i] * 0.9 + proj * 0.7;
                    sh[i] = smoothstep(thr + soft, thr - soft, lit);
                    hl[i] = smoothstep(0.85 - soft, 0.85 + soft, lit);
                }
            }
            buf.atop(*shadow, &sh);
            buf.atop(*highlight, &hl);
        }
        Effect::RimLight { color, width, angle, softness, strength } => {
            let a = buf.alpha();
            let outside: Vec<bool> = a.iter().map(|&v| v < 0.5).collect();
            if !outside.iter().any(|b| !*b) {
                return;
            }
            let d = distance_to(&outside, w, h);
            let wpx = width * scale;
            let soft = softness.clamp(0.0, 1.0);
            let f = facing(&a, w, h, (wpx * (2.0 + 4.0 * soft)).max(2.0), *angle);
            let reach = wpx * (1.0 + 3.0 * soft);
            let cov: Vec<f32> = d
                .iter()
                .zip(&f)
                .map(|(d, f)| {
                    let hard = (wpx - d + 0.5).clamp(0.0, 1.0);
                    let falloff = (1.0 - d / reach.max(0.5)).max(0.0).powi(2);
                    let band = hard + (falloff - hard) * soft;
                    (band * (f * (2.5 - 1.2 * soft)).clamp(0.0, 1.0) * strength).clamp(0.0, 1.0)
                })
                .collect();
            buf.atop(*color, &cov);
        }
        Effect::OutlineStack { rings, light, angle } => {
            let a = buf.alpha();
            let inside: Vec<bool> = a.iter().map(|&v| v >= 0.5).collect();
            if !inside.iter().any(|b| *b) {
                return;
            }
            let (mut y0, mut y1) = (h, 0usize);
            for y in 0..h {
                if inside[y * w..y * w + w].iter().any(|b| *b) {
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
            let outside: Vec<bool> = inside.iter().map(|b| !b).collect();
            let d_out = distance_to(&inside, w, h);
            let d_in = distance_to(&outside, w, h);
            let tot: f32 = rings.iter().filter(|r| !r.inner).map(|r| r.width * scale).sum();
            let (fy0, fy1) = (y0 as f32 - tot, y1 as f32 + tot);
            let ring_color = |r: &crate::model::OutlineRing| {
                let (top, bot) = (r.color.f32(), r.bottom.unwrap_or(r.color).f32());
                move |i: usize| {
                    let t = (((i / w) as f32 - fy0) / (fy1 - fy0).max(1.0)).clamp(0.0, 1.0);
                    [0, 1, 2, 3].map(|c| top[c] + (bot[c] - top[c]) * t)
                }
            };
            let mut cum = 0.0f32;
            for r in rings.iter().filter(|r| r.inner) {
                let wpx = r.width * scale;
                let cov: Vec<f32> = d_in.iter().map(|d| (cum + wpx - d + 0.5).clamp(0.0, 1.0) * (d - cum + 0.5).clamp(0.0, 1.0)).collect();
                buf.atop_with(&cov, ring_color(r));
                cum += wpx;
            }
            // weight follows the light: thin where the edge faces it, heavy on the shadow side
            let weight: Vec<f32> = if *light > 0.0 {
                let ang = angle.to_radians();
                let (lx, ly) = (ang.cos(), -ang.sin());
                let at = |x: isize, y: isize| d_out[(y.clamp(0, h as isize - 1) as usize) * w + x.clamp(0, w as isize - 1) as usize];
                let raw: Vec<f32> = (0..w * h)
                    .map(|i| {
                        let (x, y) = ((i % w) as isize, (i / w) as isize);
                        let (gx, gy) = (at(x + 1, y) - at(x - 1, y), at(x, y + 1) - at(x, y - 1));
                        let l = (gx * gx + gy * gy).sqrt();
                        if l < 1e-4 { 0.0 } else { (gx * lx + gy * ly) / l }
                    })
                    .collect();
                // smooth so the line swells gradually around corners
                blur(&raw, w, h, (tot * 1.5).max(2.0)).iter().map(|f| (1.0 - light * f * 1.4).clamp(1.0 - light, 1.0 + light)).collect()
            } else {
                vec![1.0; w * h]
            };
            cum = 0.0;
            for r in rings.iter().filter(|r| !r.inner) {
                cum += r.width * scale;
                let cov: Vec<f32> = d_out.iter().zip(&weight).map(|(d, k)| (cum * k - d + 0.5).clamp(0.0, 1.0)).collect();
                buf.behind_with(&cov, ring_color(r));
            }
        }
        Effect::Extrude { dx, dy, color, far } => {
            let a = buf.alpha();
            let (ex, ey) = (dx * scale, dy * scale);
            let n = (ex * ex + ey * ey).sqrt().ceil() as usize;
            if n == 0 {
                return;
            }
            let (near, farc) = (color.f32(), far.unwrap_or(color.deepen(0.6)).f32());
            for s in 1..=n {
                let t = s as f32 / n as f32;
                let (ox, oy) = ((ex * t).round() as isize, (ey * t).round() as isize);
                let mut cov = vec![0.0f32; a.len()];
                for y in 0..h as isize {
                    let sy = y - oy;
                    if sy < 0 || sy >= h as isize {
                        continue;
                    }
                    for x in 0..w as isize {
                        let sx = x - ox;
                        if sx >= 0 && (sx as usize) < w {
                            cov[y as usize * w + x as usize] = a[sy as usize * w + sx as usize];
                        }
                    }
                }
                // the side walls darken with depth, the very back edge a touch more
                let k = t.powf(0.8);
                let c = [0, 1, 2, 3].map(|i| near[i] + (farc[i] - near[i]) * k);
                buf.behind(Color::from_f32(c), &cov);
            }
        }
        Effect::Fresnel { center, width } => {
            let a = buf.alpha();
            let outside: Vec<bool> = a.iter().map(|&v| v < 0.5).collect();
            if outside.iter().all(|o| *o) {
                return;
            }
            let d = distance_to(&outside, w, h);
            let wpx = (width * scale).max(1.0);
            let c = center.clamp(0.0, 1.0);
            for (q, d) in buf.px.iter_mut().zip(&d) {
                if q[3] <= 0.0 {
                    continue;
                }
                // smooth falloff from the rim into the clear middle
                let t = smoothstep(0.0, wpx, *d);
                let k = 1.0 - (1.0 - c) * t;
                for v in q.iter_mut() {
                    *v *= k;
                }
            }
        }
        Effect::Nebula { color, core, arms, twist, scale: ns, amount, seed } => {
            let (mut cx, mut cy, mut n) = (0.0f32, 0.0f32, 0.0f32);
            for (i, q) in buf.px.iter().enumerate() {
                if q[3] >= 0.5 {
                    cx += (i % w) as f32;
                    cy += (i / w) as f32;
                    n += 1.0;
                }
            }
            if n < 4.0 {
                return;
            }
            cx /= n;
            cy /= n;
            let r0 = (n / PI).sqrt();
            let (col, corec) = (color.f32(), core.unwrap_or(color.brighten(0.7)).f32());
            let f = 2.6 / ns.max(0.05);
            for (i, q) in buf.px.iter_mut().enumerate() {
                if q[3] <= 0.0 {
                    continue;
                }
                let (u, v) = (((i % w) as f32 - cx) / r0, ((i / w) as f32 - cy) / r0);
                let r = (u * u + v * v).sqrt();
                let th = v.atan2(u);
                let fbm = value_noise2(u * f, v * f, *seed) * 0.55 + value_noise2(u * f * 2.3, v * f * 2.3, seed ^ 0x51) * 0.3 + value_noise2(u * f * 5.1, v * f * 5.1, seed ^ 0xa7) * 0.15;
                // arms: a soft glowing band with a thin hot streak along its middle
                let (arm, streak) = if *arms > 0 {
                    let a = (*arms as f32 * (th + twist * 2.4 * (r + 0.08).ln()) + fbm * 1.8).cos();
                    (smoothstep(0.35, 1.0, a).powf(1.4), smoothstep(0.9, 1.0, a))
                } else {
                    (smoothstep(0.1, 0.7, fbm), smoothstep(0.55, 0.75, fbm))
                };
                let body = (1.0 - r).clamp(0.0, 1.0).powf(0.6);
                let hot = (-(r / 0.22).powi(2)).exp();
                let k = (amount * (body * (arm * (0.55 + 0.6 * fbm) + streak * 0.9) + hot * 0.5)).clamp(0.0, 1.0);
                if k <= 0.0 {
                    continue;
                }
                let al = q[3];
                for c in 0..3 {
                    let cc = col[c] + (corec[c] - col[c]) * hot;
                    let base = q[c] / al;
                    // screen: light added without blowing out
                    let v = 1.0 - (1.0 - base) * (1.0 - cc * k);
                    q[c] = v.clamp(0.0, 1.0) * al;
                }
            }
        }
        Effect::Core { color, width, strength } => {
            let a = buf.alpha();
            let outside: Vec<bool> = a.iter().map(|&v| v < 0.5).collect();
            if outside.iter().all(|o| *o) {
                return;
            }
            let d = distance_to(&outside, w, h);
            let wpx = (width * scale).max(0.5);
            let cov: Vec<f32> = d.iter().map(|d| (smoothstep(0.0, wpx, *d) * strength).clamp(0.0, 1.0)).collect();
            buf.atop(*color, &cov);
        }
        Effect::Glitter { count, size, color, seed } => {
            let mut rng = crate::geom::Rng::new(seed.wrapping_mul(7919) ^ 0x611);
            let col = color.f32();
            let base = (size * scale).max(1.0);
            let mut placed = 0;
            let mut tries = 0;
            while placed < *count && tries < count * 40 + 40 {
                tries += 1;
                let (x, y) = (rng.f() * w as f32, rng.f() * h as f32);
                let i = (y as usize).min(h - 1) * w + (x as usize).min(w - 1);
                if buf.px[i][3] < 0.6 {
                    continue;
                }
                placed += 1;
                let r = base * rng.range(0.3, 1.0);
                let star = rng.f() < 0.65;
                let bright = rng.range(0.55, 1.0);
                let (x0, x1) = (((x - r).floor().max(0.0)) as usize, ((x + r).ceil() as usize).min(w - 1));
                let (y0, y1) = (((y - r).floor().max(0.0)) as usize, ((y + r).ceil() as usize).min(h - 1));
                for yy in y0..=y1 {
                    for xx in x0..=x1 {
                        let (dx, dy) = (xx as f32 + 0.5 - x, yy as f32 + 0.5 - y);
                        let d = (dx * dx + dy * dy).sqrt();
                        let m = if star {
                            let ray = |a: f32, b: f32| { let t = 1.0 - a.abs() / r; if t <= 0.0 { 0.0 } else { (1.0 - b.abs() / (r * 0.08 * t + 0.45)).clamp(0.0, 1.0) * t * t } };
                            ray(dx, dy).max(ray(dy, dx)) + (-(d / (r * 0.18)).powi(2)).exp()
                        } else {
                            (1.0 - d / (r * 0.35)).clamp(0.0, 1.0)
                        };
                        let k = (m * bright * col[3]).clamp(0.0, 1.0);
                        let p = &mut buf.px[yy * w + xx];
                        if k <= 0.0 || p[3] <= 0.0 {
                            continue;
                        }
                        for c in 0..3 {
                            p[c] = p[c] * (1.0 - k) + col[c] * k * p[3];
                        }
                    }
                }
            }
        }
        Effect::Sparkle { count, size, color, threshold, seed } => {
            let mut cand: Vec<(f32, usize)> = vec![];
            for (i, q) in buf.px.iter().enumerate() {
                if q[3] < 0.5 {
                    continue;
                }
                let lum = (0.299 * q[0] + 0.587 * q[1] + 0.114 * q[2]) / q[3];
                if lum >= *threshold {
                    let jitter = hash01((i as u32).wrapping_mul(2654435761) ^ seed.wrapping_mul(40503)) * 0.08;
                    cand.push((lum + jitter, i));
                }
            }
            cand.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let base = (size * scale).max(2.0);
            let mut picked: Vec<(f32, f32, f32)> = vec![];
            for (lum, i) in cand {
                if picked.len() >= *count as usize {
                    break;
                }
                let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                if picked.iter().any(|(px, py, _)| (px - x).hypot(py - y) < base * 1.6) {
                    continue;
                }
                let k = if picked.is_empty() { 1.0 } else { 0.45 + 0.4 * ((lum - threshold) / (1.0 - threshold).max(0.05)).clamp(0.0, 1.0) };
                picked.push((x, y, base * k));
            }
            let col = color.f32();
            for (sx, sy, r) in picked {
                let (x0, x1) = (((sx - r).floor().max(0.0)) as usize, ((sx + r).ceil() as usize).min(w.saturating_sub(1)));
                let (y0, y1) = (((sy - r).floor().max(0.0)) as usize, ((sy + r).ceil() as usize).min(h.saturating_sub(1)));
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (dx, dy) = (x as f32 + 0.5 - sx, y as f32 + 0.5 - sy);
                        let ray = |u: f32, v: f32, len: f32| {
                            let t = 1.0 - u.abs() / len;
                            if t <= 0.0 { 0.0 } else { (1.0 - v.abs() / (len * 0.06 * t + 0.55)).clamp(0.0, 1.0) * t.powf(1.5) }
                        };
                        let (du, dv) = ((dx + dy) * std::f32::consts::FRAC_1_SQRT_2, (dy - dx) * std::f32::consts::FRAC_1_SQRT_2);
                        let m = ray(dx, dy, r).max(ray(dy, dx, r)).max(ray(du, dv, r * 0.45).max(ray(dv, du, r * 0.45)) * 0.7);
                        let dd = (dx * dx + dy * dy).sqrt();
                        let halo = (-(dd / (r * 0.22)).powi(2)).exp() * 0.9 + (-(dd / (r * 0.5)).powi(2)).exp() * 0.25;
                        let k = ((m + halo) * col[3]).clamp(0.0, 1.0);
                        if k <= 0.0 {
                            continue;
                        }
                        let p = &mut buf.px[y * w + x];
                        for c in 0..3 {
                            p[c] = p[c] * (1.0 - k) + col[c] * k;
                        }
                        p[3] = p[3] * (1.0 - k) + k;
                    }
                }
            }
        }
        Effect::GradientMap { stops, opacity } => {
            if stops.is_empty() {
                return;
            }
            for p in buf.px.iter_mut() {
                if p[3] <= 0.0 {
                    continue;
                }
                let a = p[3];
                let l = (0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]) / a;
                let c = sample_stops(stops, l);
                let k = opacity.clamp(0.0, 1.0);
                for ch in 0..3 {
                    p[ch] = (p[ch] / a * (1.0 - k) + c[ch] * k) * a;
                }
            }
        }
        Effect::Emboss { size, profile, depth, angle, elevation, highlight, shadow, specular, shininess, inset } => {
            let a = buf.alpha();
            let n = height_normals(&a, w, h, size * scale, profile, *depth, *inset);
            let l = light_dir(*angle, *elevation);
            let hv = { let v = [l[0], l[1], l[2] + 1.0]; let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); [v[0] / m, v[1] / m, v[2] / m] };
            let mut hl = vec![0.0; a.len()];
            let mut sh = vec![0.0; a.len()];
            for i in 0..a.len() {
                if a[i] <= 0.0 {
                    continue;
                }
                let nn = n[i];
                let diff = nn[0] * l[0] + nn[1] * l[1] + nn[2] * l[2] - l[2];
                let spec = (nn[0] * hv[0] + nn[1] * hv[1] + nn[2] * hv[2]).max(0.0).powf(*shininess);
                // flat areas have spec of the flat normal; only count the excess
                let flat = hv[2].powf(*shininess);
                let s = ((spec - flat) / (1.0 - flat).max(1e-3)).max(0.0) * specular;
                hl[i] = (diff * 2.2).clamp(0.0, 1.0) + s;
                sh[i] = (-diff * 2.2).clamp(0.0, 1.0);
            }
            buf.atop(*shadow, &sh);
            buf.atop(*highlight, &hl);
        }
        Effect::Relief { size, depth, angle, elevation, highlight, shadow, specular, width, wall, blur: soft_r, soft } => {
            let a = buf.alpha();
            let sz = (size * scale).max(0.5);
            // rounded stamp: smooth bevel, the height field softened so corners stay crisp but
            // the medial-axis creases don't show
            let n = height_normals_smooth(&a, w, h, sz, "smooth", *depth, false, (sz * 0.3).max(1.2));
            let l = light_dir(*angle, *elevation);
            let hv = { let v = [l[0], l[1], l[2] + 1.0]; let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); [v[0] / m, v[1] / m, v[2] / m] };
            let flat = hv[2].powf(30.0);
            let mut hl = vec![0.0; a.len()];
            let mut sh = vec![0.0; a.len()];
            for i in 0..a.len() {
                if a[i] <= 0.0 {
                    continue;
                }
                let nn = n[i];
                let diff = nn[0] * l[0] + nn[1] * l[1] + nn[2] * l[2] - l[2];
                let spec = (nn[0] * hv[0] + nn[1] * hv[1] + nn[2] * hv[2]).max(0.0).powf(30.0);
                let s = ((spec - flat) / (1.0 - flat).max(1e-3)).max(0.0) * specular;
                hl[i] = ((diff * 2.6).clamp(0.0, 1.0) + s).min(1.0) * a[i];
                sh[i] = (-diff * 2.6).clamp(0.0, 1.0) * a[i];
            }
            buf.atop(*shadow, &sh);
            buf.atop(*highlight, &hl);
            // cast onto the field, away from the light: a tight side wall, then a soft shadow
            let away = { let m = (l[0] * l[0] + l[1] * l[1]).sqrt().max(1e-3); [-l[0] / m, -l[1] / m] };
            let ww = width.unwrap_or(size * 0.45) * scale;
            let wall_cov = blur(&shifted(&a, w, h, away[0] * ww, away[1] * ww), w, h, (0.6 * scale).max(0.6));
            buf.behind(*wall, &wall_cov);
            let sr = soft_r.unwrap_or(size * 1.2) * scale;
            let soft_cov = blur(&shifted(&a, w, h, away[0] * ww * 1.8, away[1] * ww * 1.8), w, h, sr);
            buf.behind(*soft, &soft_cov);
        }
        Effect::FormLight { shadow, light, highlight, angle, elevation, size, occlusion, specular, shininess, amount } => {
            let a = buf.alpha();
            let outside: Vec<bool> = a.iter().map(|&v| v < 0.5).collect();
            if outside.iter().all(|o| *o) {
                return;
            }
            let d = distance_to(&outside, w, h);
            let dmax = d.iter().cloned().fold(0.0f32, f32::max).max(1.0);
            let sz = if *size > 0.0 { size * scale } else { dmax * 0.95 };
            let n = height_normals_smooth(&a, w, h, sz, "dome", 1.0, false, sz * 0.35);
            let l = light_dir(*angle, *elevation);
            let flat = l[2];
            let hv = { let v = [l[0], l[1], l[2] + 1.0]; let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); [v[0] / m, v[1] / m, v[2] / m] };
            let flat_spec = hv[2].powf(*shininess);
            let (sh, li, hl) = (shadow.f32(), light.f32(), highlight.f32());
            let k = amount.clamp(0.0, 1.0);
            for i in 0..a.len() {
                let q = &mut buf.px[i];
                if q[3] <= 0.0 {
                    continue;
                }
                let al = q[3];
                let c = [q[0] / al, q[1] / al, q[2] / al];
                let nn = n[i];
                let lam = nn[0] * l[0] + nn[1] * l[1] + nn[2] * l[2];
                let s_amt = smoothstep(flat + 0.04, flat - 0.5, lam) * (0.55 + 0.45 * smoothstep(3.0, 14.0, dmax / scale.max(0.01)));
                let l_amt = smoothstep(flat - 0.02, flat + 0.38, lam);
                let edge = 1.0 - smoothstep(0.0, sz * 0.32, d[i]);
                // tiny forms (pearls, studs) are almost all edge: fade occlusion out for them
                let small = smoothstep(3.0, 14.0, dmax / scale.max(0.01));
                let occ = (occlusion * edge * (0.35 + 0.65 * s_amt) * small).min(1.0);
                let sp = (nn[0] * hv[0] + nn[1] * hv[1] + nn[2] * hv[2]).max(0.0).powf(*shininess);
                let spec = (((sp - flat_spec) / (1.0 - flat_spec).max(1e-3)).max(0.0) * specular).min(1.0);
                let mut o = [0.0f32; 3];
                for ch in 0..3 {
                    // shadows keep a little local color, lights are a glaze of warm light
                    let ts = c[ch] * 0.28 + sh[ch] * 0.72;
                    let tl = 1.0 - (1.0 - c[ch]) * (1.0 - li[ch] * 0.75);
                    let mut v = c[ch] + (ts - c[ch]) * (s_amt * 0.88 + occ).min(1.0);
                    v += (tl - v) * l_amt * 0.62;
                    v += (hl[ch] - v) * spec;
                    o[ch] = c[ch] + (v - c[ch]) * k;
                }
                q[0] = o[0].clamp(0.0, 1.0) * al;
                q[1] = o[1].clamp(0.0, 1.0) * al;
                q[2] = o[2].clamp(0.0, 1.0) * al;
            }
        }
        Effect::Gemstone { angle, glow, sparkles, seed } => {
            let a = buf.alpha();
            let outside: Vec<bool> = a.iter().map(|&v| v < 0.5).collect();
            let cnt = outside.iter().filter(|o| !**o).count();
            if cnt < 4 {
                return;
            }
            let d = distance_to(&outside, w, h);
            let (mut cx, mut cy) = (0.0f32, 0.0f32);
            for y in 0..h {
                for x in 0..w {
                    if !outside[y * w + x] {
                        cx += x as f32;
                        cy += y as f32;
                    }
                }
            }
            cx /= cnt as f32;
            cy /= cnt as f32;
            let ext = (cnt as f32 / PI).sqrt().max(2.0);
            let ang = angle.to_radians();
            let (lx, ly) = (ang.cos(), -ang.sin());
            // light enters on the lit side and exits as a glow on the far side
            let (gx, gy) = (cx - lx * ext * 0.36, cy - ly * ext * 0.36);
            let mut sp_cov = vec![0.0f32; a.len()];
            let mut rng = crate::geom::Rng::new(*seed ^ 0x6e3);
            let mut stars: Vec<(f32, f32, f32, f32)> = vec![];
            let mut tries = 0;
            while stars.len() < *sparkles as usize && tries < 400 {
                tries += 1;
                let (x, y) = (gx + rng.range(-1.0, 1.0) * ext * 0.6, gy + rng.range(-1.0, 1.0) * ext * 0.6);
                let (xi, yi) = (x as isize, y as isize);
                if xi < 0 || yi < 0 || xi as usize >= w || yi as usize >= h || outside[yi as usize * w + xi as usize] {
                    continue;
                }
                if d[yi as usize * w + xi as usize] < ext * 0.12 {
                    continue;
                }
                stars.push((x, y, ext * rng.range(0.05, 0.13), rng.range(0.0, 0.6)));
            }
            // white specular glints on the lit side
            for k in 0..2 {
                let off = if k == 0 { 0.42 } else { 0.2 };
                let (x, y) = (cx + lx * ext * off - ly * ext * 0.12 * k as f32, cy + ly * ext * off + lx * ext * 0.12 * k as f32);
                stars.push((x, y, ext * if k == 0 { 0.2 } else { 0.1 }, 0.0));
            }
            for (sx, sy, len, rot) in &stars {
                let (sr, cr) = rot.sin_cos();
                let r = *len;
                let (x0, x1) = (((sx - r).floor().max(0.0)) as usize, ((sx + r).ceil() as usize).min(w.saturating_sub(1)));
                let (y0, y1) = (((sy - r).floor().max(0.0)) as usize, ((sy + r).ceil() as usize).min(h.saturating_sub(1)));
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (dx, dy) = (x as f32 + 0.5 - sx, y as f32 + 0.5 - sy);
                        let (u, v) = (dx * cr + dy * sr, -dx * sr + dy * cr);
                        let ray = |a: f32, b: f32| {
                            let t = 1.0 - a.abs() / r;
                            if t <= 0.0 { 0.0 } else { (1.0 - b.abs() / (r * 0.09 * t + 0.6)).clamp(0.0, 1.0) * t }
                        };
                        let m = ray(u, v).max(ray(v, u));
                        let core = (1.0 - (dx * dx + dy * dy).sqrt() / (r * 0.28)).clamp(0.0, 1.0);
                        let i = y * w + x;
                        sp_cov[i] = sp_cov[i].max((m + core).min(1.0));
                    }
                }
            }
            let g = glow.max(0.0);
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let q = &mut buf.px[i];
                    if q[3] <= 0.0 {
                        continue;
                    }
                    let al = q[3];
                    let c = Color::from_f32([q[0] / al, q[1] / al, q[2] / al, 1.0]);
                    let (fx, fy) = (x as f32, y as f32);
                    let gd = ((fx - gx).powi(2) + (fy - gy).powi(2)).sqrt() / (ext * 0.95);
                    let glow_k = ((1.0 - gd).max(0.0)).powf(1.2) * g * 1.15;
                    let hot = ((1.0 - gd * 2.4).max(0.0)).powi(2) * g;
                    let proj = ((fx - cx) * lx + (fy - cy) * ly) / ext;
                    let dark_k = smoothstep(0.0, 1.0, proj) * 0.1;
                    let rim_k = (1.0 - smoothstep(0.0, ext * 0.1, d[i])) * 0.3;
                    let deep = c.deepen(0.55).f32();
                    let bright = c.brighten(0.55).f32();
                    let hotc = c.brighten(0.92).f32();
                    let mut o = c.f32();
                    for ch in 0..3 {
                        o[ch] += (deep[ch] - o[ch]) * (dark_k + rim_k).min(1.0);
                        // light leaving the stone multiplies what is there, so facet planes keep
                        // their contrast while the far side turns luminous
                        o[ch] = 1.0 - (1.0 - o[ch]).clamp(0.0, 1.0).powf(1.0 + 1.5 * glow_k.min(1.2));
                        o[ch] = 1.0 - (1.0 - o[ch]) * (1.0 - bright[ch] * glow_k.min(1.0) * 0.35);
                        o[ch] += (hotc[ch] - o[ch]) * hot.min(1.0);
                        let s = sp_cov[i];
                        o[ch] += (1.0 - o[ch]) * s * (0.75 + 0.25 * hotc[ch]);
                    }
                    q[0] = o[0].clamp(0.0, 1.0) * al;
                    q[1] = o[1].clamp(0.0, 1.0) * al;
                    q[2] = o[2].clamp(0.0, 1.0) * al;
                }
            }
        }
        Effect::Bloom { threshold, radius, strength, tint } => {
            let mut br = vec![[0.0f32; 4]; buf.px.len()];
            let tc = tint.map(|c| c.f32());
            for (b, q) in br.iter_mut().zip(&buf.px) {
                if q[3] <= 0.0 {
                    continue;
                }
                let lum = 0.299 * q[0] + 0.587 * q[1] + 0.114 * q[2];
                let k = ((lum - threshold) / (1.0 - threshold).max(0.05)).max(0.0);
                *b = match tc {
                    Some(t) => [t[0] * lum * k, t[1] * lum * k, t[2] * lum * k, lum * k],
                    None => [q[0] * k, q[1] * k, q[2] * k, lum * k],
                };
            }
            let mut chans = vec![];
            for c in 0..4 {
                let ch: Vec<f32> = br.iter().map(|p| p[c]).collect();
                chans.push(blur(&ch, w, h, radius * scale));
            }
            for (i, q) in buf.px.iter_mut().enumerate() {
                let add = [chans[0][i] * strength, chans[1][i] * strength, chans[2][i] * strength, (chans[3][i] * strength * 1.2).min(1.0)];
                let na = (q[3] + add[3] * (1.0 - q[3])).clamp(0.0, 1.0);
                for c in 0..3 {
                    q[c] = (q[c] + add[c] * (1.0 - q[c] / na.max(1e-4))).min(na);
                }
                q[3] = na;
            }
        }
        Effect::Sharpen { amount, radius } => {
            let mut chans = vec![];
            for c in 0..3 {
                let ch: Vec<f32> = buf.px.iter().map(|p| p[c]).collect();
                chans.push(blur(&ch, w, h, radius * scale));
            }
            for (i, q) in buf.px.iter_mut().enumerate() {
                for c in 0..3 {
                    q[c] = (q[c] + (q[c] - chans[c][i]) * amount).clamp(0.0, q[3].max(0.0));
                }
            }
        }
        Effect::Texture { kind, scale: ts, angle, amount, color, seed } => {
            let (sa, ca) = angle.to_radians().sin_cos();
            let tint = color.f32();
            let s0 = (ts * scale).max(0.2);
            for y in 0..h {
                for x in 0..w {
                    let q = &mut buf.px[y * w + x];
                    if q[3] <= 0.0 {
                        continue;
                    }
                    // texture space: rotated, in sprite px / scale
                    let (fx, fy) = (x as f32, y as f32);
                    let u = (fx * ca + fy * sa) / s0;
                    let v = (-fx * sa + fy * ca) / s0;
                    let n = |a: f32, b: f32, k: u32| value_noise2(a, b, seed.wrapping_add(k));
                    let m = match kind.as_str() {
                        // grain lines along u, warped by low-frequency noise, with knots
                        "wood" => {
                            let warp = n(u / 18.0, v / 6.0, 1) * 3.0 + n(u / 5.0, v / 2.0, 2) * 0.6;
                            let rings = ((v * 0.9 + warp) * PI).sin();
                            let fine = n(u / 1.2, v * 1.6, 3) * 0.35;
                            (rings * 0.65 + fine).clamp(-1.0, 1.0)
                        }
                        "stone" => n(u / 6.0, v / 6.0, 4) * 0.6 + n(u / 1.5, v / 1.5, 5) * 0.4,
                        "fabric" => ((u * 2.2).sin() * (v * 2.2).sin()) * 0.6 + n(u / 2.0, v / 2.0, 6) * 0.4,
                        "leather" => {
                            let c = n(u / 2.0, v / 2.0, 7).abs();
                            (0.4 - c) * 1.6 + n(u / 0.8, v / 0.8, 8) * 0.2
                        }
                        // brushed metal: long fine streaks
                        _ => n(u / 25.0, v * 3.0, 9) * 0.7 + n(u / 4.0, v * 6.0, 10) * 0.3,
                    };
                    let k = amount * m.max(0.0);
                    let lift = amount * 0.35 * (-m).max(0.0);
                    let al = q[3];
                    for c in 0..3 {
                        // dark grain toward the tint color, light grain lifts a little
                        let v0 = q[c] / al;
                        let dv = v0 + (tint[c] - v0) * k * tint[3];
                        q[c] = (dv + (1.0 - dv) * lift * 0.5).clamp(0.0, 1.0) * al;
                    }
                }
            }
        }
        Effect::InnerShadow { color, dx, dy, blur: r } => {
            let a = buf.alpha();
            let (ox, oy) = ((dx * scale).round() as isize, (dy * scale).round() as isize);
            let mut inv = vec![1.0f32; a.len()];
            for y in 0..h as isize {
                for x in 0..w as isize {
                    let (sx, sy) = (x - ox, y - oy);
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        inv[y as usize * w + x as usize] = 1.0 - a[sy as usize * w + sx as usize];
                    }
                }
            }
            let b = blur(&inv, w, h, r * scale);
            buf.atop(*color, &b);
        }
        Effect::Metal { preset, color, bands, size, angle, ramp, detail, profile, specular } => {
            let a = buf.alpha();
            if !a.iter().any(|v| *v >= 0.5) {
                return;
            }
            let stops: Vec<(f32, Color)> = match (ramp, color) {
                (Some(r), _) if !r.is_empty() => r.clone(),
                (_, Some(c)) => banded_ramp(*c, *bands),
                _ => metal_ramp(preset),
            };
            let n = height_normals(&a, w, h, (size * scale).max(1.0), profile, 1.0, false);
            let l = light_dir(*angle, 40.0);
            let hv = { let v = [l[0], l[1], l[2] + 1.0]; let m = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); [v[0] / m, v[1] / m, v[2] / m] };
            let (mut y0, mut y1) = (h, 0);
            for y in 0..h {
                for x in 0..w {
                    if a[y * w + x] >= 0.5 {
                        y0 = y0.min(y);
                        y1 = y1.max(y);
                    }
                }
            }
            let hgt = (y1.saturating_sub(y0)).max(1) as f32;
            let lxy = { let m = (l[0] * l[0] + l[1] * l[1]).sqrt().max(1e-3); [l[0] / m, l[1] / m] };
            let mut spec_cov = vec![0.0; a.len()];
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let p = &mut buf.px[i];
                    if p[3] <= 0.0 {
                        continue;
                    }
                    let al = p[3];
                    let lum = (0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]) / al;
                    let nn = n[i];
                    // reflection of the view ray: up-facing planes mirror the bright sky,
                    // down-facing ones the dark ground; the side toward the light gets a boost
                    let (rx, ry) = (2.0 * nn[2] * nn[0], 2.0 * nn[2] * nn[1]);
                    let up = -ry;
                    let side = rx * lxy[0] + ry * lxy[1];
                    let yr = (y as f32 - y0 as f32) / hgt;
                    // studio environment: bright sky above, a dark horizon band, warm ground
                    // bounce below; flat plateaus mirror it instead of turning one color
                    let flatness = nn[2].powi(4);
                    let horizon = -0.22 * (-((yr - 0.56) / 0.09).powi(2)).exp() + 0.1 * (-((yr - 0.3) / 0.12).powi(2)).exp();
                    let env = 0.08 - 0.16 * yr + horizon * flatness;
                    let t = 0.5 + 0.4 * up + 0.14 * side + env + detail * (lum - 0.55);
                    let c = sample_stops(&stops, t);
                    p[0] = c[0] * al;
                    p[1] = c[1] * al;
                    p[2] = c[2] * al;
                    let sp = (nn[0] * hv[0] + nn[1] * hv[1] + nn[2] * hv[2]).max(0.0).powf(40.0);
                    let flat = hv[2].powf(40.0);
                    spec_cov[i] = (((sp - flat) / (1.0 - flat).max(1e-3)).max(0.0) * specular).min(1.0);
                }
            }
            buf.atop(Color([255, 252, 235, 255]), &spec_cov);
        }
        Effect::Gloss { opacity, inset, height } => {
            let a = buf.alpha();
            let outside: Vec<bool> = a.iter().map(|&v| v < 0.5).collect();
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
            for y in 0..h {
                for x in 0..w {
                    if !outside[y * w + x] {
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x);
                        y1 = y1.max(y);
                    }
                }
            }
            if x1 < x0 {
                return;
            }
            let d = distance_to(&outside, w, h);
            let ins = inset * scale;
            let (cx, bw) = ((x0 + x1) as f32 / 2.0, (x1 - x0) as f32 / 2.0);
            let gh = ((y1 - y0) as f32 * height.clamp(0.05, 1.0)).max(1.0);
            let mut cov = vec![0.0; a.len()];
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let i = y * w + x;
                    let ex = (x as f32 - cx) / (bw * 0.92);
                    let ey = (y as f32 - y0 as f32 - ins) / gh;
                    let e = ex * ex + ey * ey;
                    if ey < 0.0 || e >= 1.0 {
                        continue;
                    }
                    let edge = smoothstep(ins, ins + 1.5 * scale, d[i]);
                    let fade = (1.0 - ey).powf(0.8) * 0.85 + 0.15;
                    cov[i] = opacity * edge * smoothstep(1.0, 0.82, e) * fade;
                }
            }
            buf.atop(Color::WHITE, &cov);
        }
        Effect::ColorAdjust { hue, saturation, brightness, contrast } => {
            for p in buf.px.iter_mut() {
                if p[3] <= 0.0 {
                    continue;
                }
                let a = p[3];
                let (h0, s0, v0) = rgb_to_hsv(p[0] / a, p[1] / a, p[2] / a);
                let (r, g, b) = hsv_to_rgb(h0 + hue, (s0 * saturation).clamp(0.0, 1.0), v0);
                let adj = |v: f32| (((v - 0.5) * contrast + 0.5) + brightness).clamp(0.0, 1.0) * a;
                p[0] = adj(r);
                p[1] = adj(g);
                p[2] = adj(b);
            }
        }
        Effect::Blur { radius } => {
            for c in 0..4 {
                let ch: Vec<f32> = buf.px.iter().map(|p| p[c]).collect();
                let b = blur(&ch, w, h, radius * scale);
                for (p, v) in buf.px.iter_mut().zip(b) {
                    p[c] = v;
                }
            }
        }
        Effect::Pixelate { size, colors } => {
            let s = ((size * scale).round() as usize).max(1);
            let levels = *colors;
            for by in (0..h).step_by(s) {
                for bx in (0..w).step_by(s) {
                    let mut acc = [0.0f32; 4];
                    let mut n = 0.0;
                    for y in by..(by + s).min(h) {
                        for x in bx..(bx + s).min(w) {
                            let p = buf.px[y * w + x];
                            for c in 0..4 {
                                acc[c] += p[c];
                            }
                            n += 1.0;
                        }
                    }
                    let a = acc[3] / n;
                    let mut out = [0.0; 4];
                    if a >= 0.5 {
                        for c in 0..3 {
                            let mut v = acc[c] / acc[3];
                            if levels >= 2 {
                                let l = (levels - 1) as f32;
                                v = (v * l).round() / l;
                            }
                            out[c] = v;
                        }
                        out[3] = 1.0;
                    }
                    for y in by..(by + s).min(h) {
                        for x in bx..(bx + s).min(w) {
                            buf.px[y * w + x] = out;
                        }
                    }
                }
            }
        }
    }
}

fn hexs(v: &[(f32, &str)]) -> Vec<(f32, Color)> {
    v.iter().map(|(t, c)| (*t, Color::parse(c).unwrap())).collect()
}

/// A polished-metal reflection ramp generated from any base color: `bands` (2..5, default 3)
/// alternating dark troughs and bright crests that climb in value, hue-shifted like paint
/// (shadows toward red-violet, lights toward warm yellow), ending in a near-white specular.
pub fn banded_ramp(base: Color, bands: u32) -> Vec<(f32, Color)> {
    let n = if bands == 0 { 3 } else { bands.clamp(2, 5) } as f32;
    let mut out = vec![(0.0, base.deepen(0.92)), (0.06, base.deepen(0.75))];
    let span = 0.9;
    for i in 0..n as u32 {
        let fi = i as f32;
        let trough = 0.06 + (fi + 0.35) / n * span;
        let crest = 0.06 + (fi + 0.8) / n * span;
        let up = (fi + 1.0) / n;
        out.push((trough, base.deepen(0.62 - 0.45 * up)));
        out.push((crest, if up >= 1.0 { base.brighten(0.86) } else { base.brighten(0.12 + 0.55 * up) }));
    }
    out.push((1.0, base.brighten(0.97)));
    out.retain(|(t, _)| *t <= 1.0);
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    out
}

/// Reflection ramps: deliberately non-monotonic so polished metal shows bands.
pub fn metal_ramp(preset: &str) -> Vec<(f32, Color)> {
    match preset {
        "silver" | "platinum" => hexs(&[(0.0, "#22262c"), (0.12, "#4c535d"), (0.25, "#a7b0bb"), (0.36, "#66707c"), (0.5, "#c3cbd4"), (0.62, "#e6ebf0"), (0.72, "#ffffff"), (0.84, "#b9c2cc"), (1.0, "#ffffff")]),
        "steel" => hexs(&[(0.0, "#161b22"), (0.15, "#3a4552"), (0.3, "#7d8b9b"), (0.42, "#4f5b69"), (0.55, "#8e9cac"), (0.7, "#d4dde8"), (0.82, "#7f8c9b"), (1.0, "#eef4fb")]),
        "bronze" => hexs(&[(0.0, "#1f0f04"), (0.14, "#5a3313"), (0.28, "#a5682d"), (0.38, "#6e4119"), (0.5, "#b97a3a"), (0.64, "#e3ae6e"), (0.74, "#ffe0b0"), (0.86, "#b5743a"), (1.0, "#fff0d6")]),
        "copper" => hexs(&[(0.0, "#240a04"), (0.15, "#6b2a12"), (0.28, "#c25e33"), (0.4, "#7d3519"), (0.52, "#d46e40"), (0.65, "#f3a37a"), (0.75, "#ffe1cf"), (0.87, "#c6603a"), (1.0, "#fff1e8")]),
        "rose_gold" => hexs(&[(0.0, "#2e1414"), (0.15, "#7a3f3f"), (0.3, "#d08b7f"), (0.4, "#93524c"), (0.52, "#e0a090"), (0.65, "#f6cabc"), (0.75, "#fff0ea"), (0.86, "#cf8a7c"), (1.0, "#fff7f4")]),
        "obsidian" => hexs(&[(0.0, "#030305"), (0.3, "#12121a"), (0.45, "#262636"), (0.55, "#4a4a66"), (0.62, "#191924"), (0.8, "#2c2c40"), (0.9, "#8a8ab0"), (1.0, "#d0d0f0")]),
        // slot-machine gold: lemon highlights, saturated orange body, red-brown shadows
        "slot_gold" => hexs(&[(0.0, "#5a1600"), (0.1, "#a83c00"), (0.21, "#ea7a00"), (0.31, "#d46200"), (0.42, "#ffac00"), (0.52, "#ffcc00"), (0.62, "#ffe31c"), (0.72, "#fff59c"), (0.83, "#ffd000"), (1.0, "#fffff2")]),
        // pink / lavender gold for fantasy and candy themes
        "pink_gold" => hexs(&[(0.0, "#2a0622"), (0.1, "#5e1a50"), (0.22, "#c45a98"), (0.32, "#7e2c68"), (0.45, "#ec8cbc"), (0.57, "#fbc0d8"), (0.67, "#fff2ea"), (0.79, "#c86ea2"), (1.0, "#fffaf6")]),
        // satin gold: broad warm faces from deep orange-brown to lemon, cream specular
        "satin_gold" => hexs(&[(0.0, "#5a2600"), (0.12, "#8a4206"), (0.26, "#c46e0e"), (0.38, "#e0981a"), (0.5, "#f4bc2c"), (0.62, "#ffd84a"), (0.72, "#ffe98a"), (0.82, "#fff3c0"), (0.9, "#ffe070"), (1.0, "#fffdf0")]),
        "satin_silver" => hexs(&[(0.0, "#2a3240"), (0.14, "#5a6678"), (0.3, "#9aa6b6"), (0.45, "#c4ccd8"), (0.6, "#e2e8ef"), (0.72, "#f6f9fc"), (0.84, "#d6dde6"), (1.0, "#ffffff")]),
        // chunky polished silver: blue-black troughs, hard white crests
        "polished_silver" => hexs(&[(0.0, "#10161e"), (0.11, "#323e4e"), (0.23, "#b4c2d2"), (0.33, "#4a586c"), (0.45, "#ccd6e2"), (0.57, "#eef3f9"), (0.67, "#ffffff"), (0.79, "#7e8ca2"), (1.0, "#ffffff")]),
        "pale_gold" => hexs(&[(0.0, "#2e1802"), (0.12, "#6b420a"), (0.25, "#c08a22"), (0.36, "#8a5a10"), (0.5, "#e2ad32"), (0.62, "#f7d466"), (0.72, "#fff4c4"), (0.84, "#f0c048"), (1.0, "#fffbe8")]),
        // rich saturated gold: orange-brown shadows, deep yellow body, cream highlights
        _ => hexs(&[(0.0, "#2a1000"), (0.1, "#5e2c02"), (0.22, "#b5650a"), (0.32, "#7a3e04"), (0.46, "#e49a12"), (0.58, "#ffc21f"), (0.68, "#ffe27a"), (0.76, "#fff6d2"), (0.86, "#f2a81a"), (1.0, "#fffbe6")]),
    }
}
