//! Geometry: turns parametric shapes into flattened primitives.
//!
//! Everything is flattened to polylines early so that the hand-drawn wobble,
//! tapering and boolean-by-winding tricks work the same for every shape.

use crate::font;
use crate::model::Shape;
use std::f32::consts::{PI, TAU};

pub type P = [f32; 2];

/// One drawable piece of a shape.
#[derive(Clone, Debug)]
pub struct Prim {
    pub contours: Vec<Vec<P>>,
    pub closed: bool,
    pub even_odd: bool,
    /// Lighten (>0) / darken (<0) the fill for this piece.
    pub shade: f32,
    /// Detail pieces get no ink outline and are hidden when `style.details` is false.
    pub detail: bool,
    /// When set, contours are center lines stroked with this width instead of filled.
    pub line_width: Option<f32>,
}

impl Prim {
    pub fn fill(contours: Vec<Vec<P>>) -> Self {
        Prim { contours, closed: true, even_odd: false, shade: 0.0, detail: false, line_width: None }
    }
    pub fn detail(contours: Vec<Vec<P>>, shade: f32) -> Self {
        Prim { contours, closed: true, even_odd: false, shade, detail: true, line_width: None }
    }
    pub fn line(contours: Vec<Vec<P>>, width: f32, closed: bool) -> Self {
        Prim { contours, closed, even_odd: false, shade: 0.0, detail: false, line_width: Some(width) }
    }
    pub fn eo(mut self) -> Self {
        self.even_odd = true;
        self
    }
}

// ---------------------------------------------------------------- helpers

pub fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
pub fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn mul(a: P, s: f32) -> P {
    [a[0] * s, a[1] * s]
}
pub fn len(a: P) -> f32 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}
pub fn norm(a: P) -> P {
    let l = len(a);
    if l < 1e-6 {
        [1.0, 0.0]
    } else {
        [a[0] / l, a[1] / l]
    }
}
pub fn perp(a: P) -> P {
    [-a[1], a[0]]
}
pub fn lerp(a: P, b: P, t: f32) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
pub fn rotate(p: P, ang: f32) -> P {
    let (s, c) = ang.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c]
}

pub fn signed_area(poly: &[P]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        a += p[0] * q[1] - q[0] * p[1];
    }
    a * 0.5
}

/// Orient a closed contour: positive = outer (union), negative = hole.
pub fn oriented(mut poly: Vec<P>, positive: bool) -> Vec<P> {
    if (signed_area(&poly) > 0.0) != positive {
        poly.reverse();
    }
    poly
}

/// Small deterministic hash -> 0..1
pub fn hash01(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 / 0x00ff_ffff as f32
}

pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.wrapping_mul(2654435761).wrapping_add(0x9e37_79b9))
    }
    pub fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        hash01(self.0)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

/// Smooth 1D value noise in -1..1.
pub fn noise1(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let i = i as i32 as u32;
    let a = hash01(i.wrapping_add(seed.wrapping_mul(7919))) * 2.0 - 1.0;
    let b = hash01(i.wrapping_add(1).wrapping_add(seed.wrapping_mul(7919))) * 2.0 - 1.0;
    let t = f * f * (3.0 - 2.0 * f);
    a + (b - a) * t
}

pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<P> {
    let n = ((rx.max(ry) * 0.9).clamp(12.0, 96.0)) as usize;
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

pub fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, n: usize) -> Vec<P> {
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        [cx + r * a.cos(), cy + r * a.sin()]
    }).collect()
}

/// Catmull-Rom spline through points.
pub fn catmull_rom(pts: &[P], closed: bool, per_seg: usize) -> Vec<P> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let n = pts.len();
    let get = |i: isize| -> P {
        if closed {
            pts[((i % n as isize) + n as isize) as usize % n]
        } else {
            pts[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let segs = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(segs * per_seg + 1);
    for s in 0..segs as isize {
        let (p0, p1, p2, p3) = (get(s - 1), get(s), get(s + 1), get(s + 2));
        for k in 0..per_seg {
            let t = k as f32 / per_seg as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            out.push([f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]);
        }
    }
    if !closed {
        out.push(pts[n - 1]);
    }
    out
}

/// Resample a polyline at a fixed step (keeps corners roughly).
pub fn resample(pts: &[P], step: f32, closed: bool) -> Vec<P> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    let mut seq: Vec<P> = pts.to_vec();
    if closed {
        seq.push(pts[0]);
    }
    let mut out = vec![seq[0]];
    let mut carry = 0.0;
    for w in seq.windows(2) {
        let (a, b) = (w[0], w[1]);
        let l = len(sub(b, a));
        if l < 1e-6 {
            continue;
        }
        let mut d = step - carry;
        while d <= l {
            out.push(lerp(a, b, d / l));
            d += step;
        }
        carry = l - (d - step);
        // keep sharp corners
        if carry > step * 0.3 {
            out.push(b);
            carry = 0.0;
        }
    }
    if closed {
        if let (Some(f), Some(l)) = (out.first(), out.last()) {
            if len(sub(*f, *l)) < step * 0.3 {
                out.pop();
            }
        }
    } else if let Some(l) = out.last() {
        let end = *pts.last().unwrap();
        if len(sub(*l, end)) > 1e-3 {
            out.push(end);
        }
    }
    out
}

/// Hand-drawn wobble: displace along the normal by smooth noise.
pub fn wobble(pts: &[P], amp: f32, seed: u32, closed: bool) -> Vec<P> {
    if amp <= 0.0 || pts.len() < 2 {
        return pts.to_vec();
    }
    let step = (amp * 3.0).clamp(2.0, 8.0);
    let r = resample(pts, step, closed);
    let n = r.len();
    let mut out = Vec::with_capacity(n);
    let mut s = 0.0;
    for i in 0..n {
        let prev = if i == 0 { if closed { r[n - 1] } else { r[0] } } else { r[i - 1] };
        let next = if i + 1 == n { if closed { r[0] } else { r[n - 1] } } else { r[i + 1] };
        if i > 0 {
            s += len(sub(r[i], r[i - 1]));
        }
        let nrm = perp(norm(sub(next, prev)));
        // two octaves: slow sway + fine tremor
        let d = noise1(s / 28.0, seed) * 0.75 + noise1(s / 7.0, seed ^ 0xabcd) * 0.25;
        let mut k = amp * d;
        if !closed {
            // pin the ends so caps stay where the artist put them
            let e = (i.min(n - 1 - i) as f32 / 3.0).min(1.0);
            k *= e;
        }
        out.push(add(r[i], mul(nrm, k)));
    }
    out
}

/// Variable-width ribbon around a center line. `widths[i]` = full width at point i.
pub fn ribbon(center: &[P], widths: &[f32], round_caps: bool) -> Vec<P> {
    let n = center.len();
    if n == 0 {
        return vec![];
    }
    if n == 1 {
        return ellipse(center[0][0], center[0][1], widths[0] * 0.5, widths[0] * 0.5);
    }
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let prev = if i == 0 { center[0] } else { center[i - 1] };
        let next = if i + 1 == n { center[n - 1] } else { center[i + 1] };
        let nrm = perp(norm(sub(next, prev)));
        let h = widths[i] * 0.5;
        left.push(add(center[i], mul(nrm, h)));
        right.push(sub(center[i], mul(nrm, h)));
    }
    let mut out = left;
    if round_caps {
        let d = norm(sub(center[n - 1], center[n - 2]));
        let h = widths[n - 1] * 0.5;
        if h > 0.3 {
            let base = d[1].atan2(d[0]);
            for k in 1..8 {
                let a = base + PI * 0.5 - PI * k as f32 / 8.0;
                out.push(add(center[n - 1], [a.cos() * h, a.sin() * h]));
            }
        }
    }
    right.reverse();
    out.extend(right);
    if round_caps {
        let d = norm(sub(center[0], center[1]));
        let h = widths[0] * 0.5;
        if h > 0.3 {
            let base = d[1].atan2(d[0]);
            for k in 1..8 {
                let a = base + PI * 0.5 - PI * k as f32 / 8.0;
                out.push(add(center[0], [a.cos() * h, a.sin() * h]));
            }
        }
    }
    out
}

fn taper_profile(t: f32, ts: f32, te: f32) -> f32 {
    let mut k = 1.0f32;
    if ts > 0.0 && t < ts {
        k = k.min((t / ts).powf(0.7));
    }
    if te > 0.0 && t > 1.0 - te {
        k = k.min(((1.0 - t) / te).powf(0.7));
    }
    k.max(0.04)
}

fn polyline_lengths(pts: &[P]) -> (Vec<f32>, f32) {
    let mut acc = vec![0.0; pts.len()];
    for i in 1..pts.len() {
        acc[i] = acc[i - 1] + len(sub(pts[i], pts[i - 1]));
    }
    let total = *acc.last().unwrap_or(&0.0);
    (acc, total)
}

/// Point + tangent at arc length `s` along a polyline.
fn at_length(pts: &[P], acc: &[f32], s: f32) -> (P, P) {
    for i in 1..pts.len() {
        if acc[i] >= s {
            let seg = acc[i] - acc[i - 1];
            let t = if seg > 0.0 { (s - acc[i - 1]) / seg } else { 0.0 };
            return (lerp(pts[i - 1], pts[i], t), norm(sub(pts[i], pts[i - 1])));
        }
    }
    let n = pts.len();
    (pts[n - 1], norm(sub(pts[n - 1], pts[n.saturating_sub(2)])))
}

// ---------------------------------------------------------------- shapes

/// Build the primitives of a shape. `seed` is used by generators with randomness.
pub fn build(shape: &Shape, seed: u32) -> Vec<Prim> {
    match shape {
        Shape::Rect { w, h, radius, chamfer } => vec![Prim::fill(vec![rect_poly(*w, *h, *radius, *chamfer)])],
        Shape::Ellipse { rx, ry } => vec![Prim::fill(vec![ellipse(0.0, 0.0, *rx, *ry)])],
        Shape::Polygon { sides, radius, inner_radius } => {
            let sides = (*sides).max(3);
            let mut pts = vec![];
            let steps = if inner_radius.is_some() { sides * 2 } else { sides };
            for i in 0..steps {
                let a = -PI / 2.0 + i as f32 / steps as f32 * TAU;
                let r = match inner_radius {
                    Some(ir) if i % 2 == 1 => *ir,
                    _ => *radius,
                };
                pts.push([a.cos() * r, a.sin() * r]);
            }
            vec![Prim::fill(vec![pts])]
        }
        Shape::Path { points, closed, smooth } => {
            let pts = if *smooth { catmull_rom(points, *closed, 10) } else { points.clone() };
            if *closed {
                vec![Prim::fill(vec![pts])]
            } else {
                // open paths are drawn by the stroke style only
                vec![Prim { contours: vec![pts], closed: false, even_odd: false, shade: 0.0, detail: false, line_width: Some(0.0) }]
            }
        }
        Shape::Stroke { points, width, taper_start, taper_end, smooth } => {
            vec![Prim::fill(vec![stroke_ribbon(points, *width, *taper_start, *taper_end, *smooth)])]
        }
        Shape::Bone { length, thickness, knob } => bone(*length, *thickness, knob.unwrap_or(thickness * 0.75)),
        Shape::Chain { points, link_length, link_width, thickness, smooth } => {
            chain(points, *link_length, *link_width, *thickness, *smooth)
        }
        Shape::Slash { length, width, count, spacing, curve } => {
            slash(*length, *width, *count, spacing.unwrap_or(width * 1.6), *curve)
        }
        Shape::Frame { w, h, thickness, chamfer, ornaments } => {
            frame(*w, *h, *thickness, chamfer.unwrap_or(w.min(*h) * 0.12), *ornaments)
        }
        Shape::Gem { radius, sides, irregularity, aspect, seed: s } => {
            gem(*radius, *sides, *irregularity, *aspect, s.wrapping_add(seed))
        }
        Shape::Cloud { w, h, lumps, seed: s } => cloud(*w, *h, *lumps, s.wrapping_add(seed)),
        Shape::Sparks { count, rx, ry, size, seed: s, kind } => sparks(*count, *rx, *ry, *size, s.wrapping_add(seed), kind),
        Shape::Text { text, size, weight, spacing } => {
            let lines = font::layout(text, *size, *spacing);
            vec![Prim::line(lines, size * weight, false)]
        }
        Shape::Flame { w, h, tongues, seed: s } => flame(*w, *h, *tongues, s.wrapping_add(seed)),
        Shape::Lightning { length, width, branches, seed: s } => lightning(*length, *width, *branches, s.wrapping_add(seed)),
        Shape::Burst { radius, inner_radius, spikes, seed: s } => burst(*radius, inner_radius.unwrap_or(radius * 0.58), *spikes, s.wrapping_add(seed)),
        Shape::Ring { radius, thickness, sweep, start } => ring(*radius, *thickness, *sweep, *start),
        Shape::Swirl { radius, width, arms, turns } => swirl(*radius, *width, *arms, *turns),
        Shape::Leaf { length, width, curve, vein } => leaf(*length, *width, *curve, *vein),
        Shape::Image { .. } => vec![],
    }
}

// ---------------------------------------------------------------- VFX + nature generators

/// One flame tongue: center line from the base (0,0) upward, with widths.
fn tongue(base: P, h: f32, r: f32, lean: f32, sway: f32, phase: f32) -> (Vec<P>, Vec<f32>) {
    let n = 36;
    let mut c = Vec::with_capacity(n + 1);
    let mut w = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let s = i as f32 / n as f32;
        let x = base[0] + lean * s * s * h * 0.35 + sway * (s * PI * 1.6 + phase).sin() * s * h * 0.12;
        let y = base[1] - s * h;
        c.push([x, y]);
        let k = 0.2;
        let prof = if s < k { (1.0 - ((k - s) / k).powi(2)).max(0.0).sqrt() } else { ((1.0 - s) / (1.0 - k)).powf(1.15) };
        w.push(2.0 * r * prof.max(0.0));
    }
    (c, w)
}

fn flame(w: f32, h: f32, tongues: u32, seed: u32) -> Vec<Prim> {
    let mut rng = Rng::new(seed ^ 0xf1a3);
    let mut specs = vec![([0.0f32, 0.0f32], h, w * 0.3, rng.range(-0.15, 0.15), rng.range(0.6, 1.0), rng.f() * TAU)];
    for k in 1..tongues.max(1) {
        let side = if k % 2 == 1 { -1.0 } else { 1.0 };
        let j = ((k + 1) / 2) as f32;
        let x = side * w * (0.1 + 0.11 * j) * rng.range(0.8, 1.15);
        let th = h * rng.range(0.42, 0.78) / (1.0 + 0.25 * (j - 1.0));
        specs.push(([x, -h * 0.02], th, w * rng.range(0.15, 0.22), side * rng.range(0.25, 0.6), rng.range(0.5, 1.2), rng.f() * TAU));
    }
    let mut outer = vec![];
    let mut mid = vec![];
    let mut core = vec![];
    for (b, th, r, lean, sway, ph) in &specs {
        let (c, wd) = tongue(*b, *th, *r, *lean, *sway, *ph);
        outer.push(oriented(ribbon(&c, &wd, false), true));
        let (c2, w2) = tongue([b[0], b[1] - th * 0.02], th * 0.72, r * 0.62, *lean, *sway, *ph);
        mid.push(oriented(ribbon(&c2, &w2, false), true));
        let (c3, w3) = tongue([b[0], b[1] - th * 0.03], th * 0.42, r * 0.34, lean * 0.5, *sway, *ph);
        core.push(oriented(ribbon(&c3, &w3, false), true));
    }
    vec![Prim::fill(outer), Prim::detail(mid, 0.42), Prim::detail(core, 0.88)]
}

fn jag(a: P, b: P, levels: u32, amp: f32, rng: &mut Rng) -> Vec<P> {
    let mut pts = vec![a, b];
    let mut amp = amp;
    for _ in 0..levels {
        let mut next = vec![pts[0]];
        for wv in pts.windows(2) {
            let m = lerp(wv[0], wv[1], rng.range(0.35, 0.65));
            let n = perp(norm(sub(wv[1], wv[0])));
            next.push(add(m, mul(n, rng.range(-amp, amp))));
            next.push(wv[1]);
        }
        pts = next;
        amp *= 0.5;
    }
    pts
}

fn taper_widths(pts: &[P], width: f32, ts: f32, te: f32) -> Vec<f32> {
    let (acc, total) = polyline_lengths(pts);
    acc.iter().map(|s| width * taper_profile(if total > 0.0 { s / total } else { 0.0 }, ts, te)).collect()
}

fn lightning(length: f32, width: f32, branches: u32, seed: u32) -> Vec<Prim> {
    let mut rng = Rng::new(seed ^ 0x11e7);
    let main = jag([0.0, -length / 2.0], [rng.range(-0.1, 0.1) * length, length / 2.0], 5, length * 0.16, &mut rng);
    let mut bolts = vec![(main.clone(), width)];
    for _ in 0..branches {
        let i = (rng.range(0.15, 0.7) * main.len() as f32) as usize;
        let a = main[i.min(main.len() - 1)];
        let side = if rng.f() < 0.5 { -1.0 } else { 1.0 };
        let ang = (90.0f32 + side * rng.range(25.0, 55.0)).to_radians();
        let l = length * rng.range(0.18, 0.38);
        let b = add(a, [ang.cos() * l, ang.sin() * l]);
        bolts.push((jag(a, b, 4, l * 0.2, &mut rng), width * rng.range(0.4, 0.6)));
    }
    let mut outer = vec![];
    let mut core = vec![];
    for (pts, w) in &bolts {
        let wd = taper_widths(pts, *w, 0.15, 0.6);
        outer.push(oriented(ribbon(pts, &wd, true), true));
        let wc: Vec<f32> = wd.iter().map(|v| v * 0.4).collect();
        core.push(oriented(ribbon(pts, &wc, true), true));
    }
    vec![Prim::fill(outer), Prim::detail(core, 0.9)]
}

fn burst(r: f32, ir: f32, spikes: u32, seed: u32) -> Vec<Prim> {
    let mut rng = Rng::new(seed ^ 0xb057);
    let n = spikes.max(4) as usize;
    let mut pts = vec![];
    let mut inner = vec![];
    for i in 0..n * 2 {
        let a = -PI / 2.0 + (i as f32 + rng.range(-0.25, 0.25)) / (n * 2) as f32 * TAU;
        let rr = if i % 2 == 0 { r * rng.range(0.72, 1.0) } else { ir * rng.range(0.88, 1.08) };
        pts.push([a.cos() * rr, a.sin() * rr]);
        let ri = if i % 2 == 0 { rr * 0.62 } else { rr * 0.6 };
        inner.push([a.cos() * ri, a.sin() * ri]);
    }
    vec![Prim::fill(vec![oriented(pts, true)]), Prim::detail(vec![oriented(inner, true)], 0.5)]
}

fn ring(r: f32, t: f32, sweep: f32, start: f32) -> Vec<Prim> {
    if sweep >= 359.9 {
        let outer = oriented(ellipse(0.0, 0.0, r + t / 2.0, r + t / 2.0), true);
        let inner = oriented(ellipse(0.0, 0.0, (r - t / 2.0).max(0.5), (r - t / 2.0).max(0.5)), false);
        let hl = arc(0.0, 0.0, r - t * 0.12, PI * 1.05, PI * 1.6, 24);
        return vec![Prim::fill(vec![outer, inner]), Prim::line(vec![hl], (t * 0.22).max(0.8), false).into_detail(0.55)];
    }
    let a0 = start.to_radians();
    let a1 = (start + sweep).to_radians();
    let c = arc(0.0, 0.0, r, a0, a1, ((sweep / 4.0) as usize).clamp(8, 120));
    let wd = taper_widths(&c, t, 0.5, 0.5);
    let wc: Vec<f32> = wd.iter().map(|v| v * 0.35).collect();
    vec![Prim::fill(vec![ribbon(&c, &wd, false)]), Prim::detail(vec![ribbon(&c, &wc, false)], 0.75)]
}

fn swirl(r: f32, width: f32, arms: u32, turns: f32) -> Vec<Prim> {
    let arms = arms.max(1);
    let mut outer = vec![];
    let mut core = vec![];
    for k in 0..arms {
        let a0 = k as f32 / arms as f32 * TAU;
        let n = 64;
        let mut c = vec![];
        let mut w = vec![];
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let rr = r * (0.1 + 0.9 * t);
            let a = a0 + turns * TAU * t;
            c.push([a.cos() * rr, a.sin() * rr]);
            w.push(width * (PI * t).sin().max(0.0).powf(0.7) * (0.35 + 0.65 * t));
        }
        outer.push(oriented(ribbon(&c, &w, false), true));
        let wc: Vec<f32> = w.iter().map(|v| v * 0.35).collect();
        core.push(oriented(ribbon(&c, &wc, false), true));
    }
    vec![Prim::fill(outer), Prim::detail(core, 0.6)]
}

fn leaf(length: f32, width: f32, curve: f32, vein: bool) -> Vec<Prim> {
    let n = 40;
    let mut c = vec![];
    let mut w = vec![];
    for i in 0..=n {
        let t = i as f32 / n as f32;
        c.push([-length / 2.0 + length * t, -curve * length * 0.25 * (PI * t).sin()]);
        w.push(width * (PI * t.powf(0.8)).sin().max(0.0).powf(0.9));
    }
    let mut prims = vec![Prim::fill(vec![oriented(ribbon(&c, &w, false), true)])];
    // lit upper half
    let up: Vec<P> = c.iter().zip(&w).map(|(p, wv)| [p[0], p[1] - wv * 0.22]).collect();
    let wu: Vec<f32> = w.iter().map(|v| v * 0.42).collect();
    prims.push(Prim::detail(vec![ribbon(&up, &wu, false)], 0.18));
    if vein {
        let v: Vec<P> = c[2..n - 3].to_vec();
        prims.push(Prim::line(vec![v], (width * 0.05).max(0.8), false).into_detail(-0.35));
        let mut side = vec![];
        for j in 1..6 {
            let i = (j * n) / 7;
            let p = c[i];
            let d = norm(sub(c[i + 1], c[i - 1]));
            let nrm = perp(d);
            for sgn in [-1.0f32, 1.0] {
                let tip = add(add(p, mul(d, w[i] * 0.45)), mul(nrm, sgn * w[i] * 0.38));
                side.push(vec![p, tip]);
            }
        }
        prims.push(Prim::line(side, (width * 0.03).max(0.6), false).into_detail(-0.3));
    }
    prims
}

pub fn rect_poly(w: f32, h: f32, radius: f32, chamfer: f32) -> Vec<P> {
    let (x0, y0, x1, y1) = (-w / 2.0, -h / 2.0, w / 2.0, h / 2.0);
    if chamfer > 0.0 {
        let c = chamfer.min(w / 2.0).min(h / 2.0);
        return vec![
            [x0 + c, y0], [x1 - c, y0], [x1, y0 + c], [x1, y1 - c],
            [x1 - c, y1], [x0 + c, y1], [x0, y1 - c], [x0, y0 + c],
        ];
    }
    if radius <= 0.0 {
        return vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    }
    let r = radius.min(w / 2.0).min(h / 2.0);
    let mut out = vec![];
    out.extend(arc(x1 - r, y0 + r, r, -PI / 2.0, 0.0, 8));
    out.extend(arc(x1 - r, y1 - r, r, 0.0, PI / 2.0, 8));
    out.extend(arc(x0 + r, y1 - r, r, PI / 2.0, PI, 8));
    out.extend(arc(x0 + r, y0 + r, r, PI, PI * 1.5, 8));
    out
}

pub fn stroke_ribbon(points: &[[f32; 3]], width: f32, ts: f32, te: f32, smooth: bool) -> Vec<P> {
    if points.is_empty() {
        return vec![];
    }
    let xy: Vec<P> = points.iter().map(|p| [p[0], p[1]]).collect();
    let pr: Vec<f32> = points.iter().map(|p| if p[2] > 0.0 { p[2] } else { 1.0 }).collect();
    // spline both position and pressure
    let (center, press) = if smooth && xy.len() >= 3 {
        let c = catmull_rom(&xy, false, 6);
        let pp: Vec<P> = pr.iter().enumerate().map(|(i, p)| [i as f32, *p]).collect();
        let ps = catmull_rom(&pp, false, 6);
        (c, ps.iter().map(|v| v[1].max(0.05)).collect::<Vec<_>>())
    } else {
        (xy, pr)
    };
    let (acc, total) = polyline_lengths(&center);
    let widths: Vec<f32> = (0..center.len())
        .map(|i| {
            let t = if total > 0.0 { acc[i] / total } else { 0.0 };
            width * press[i.min(press.len() - 1)] * taper_profile(t, ts, te)
        })
        .collect();
    ribbon(&center, &widths, true)
}

fn bone(length: f32, t: f32, k: f32) -> Vec<Prim> {
    let half = length / 2.0 - k;
    let mut shaft = vec![];
    let n = 24;
    // top edge: slightly pinched waist
    for i in 0..=n {
        let u = i as f32 / n as f32;
        let x = -half + 2.0 * half * u;
        let w = t / 2.0 * (1.0 - 0.18 * (PI * u).sin());
        shaft.push([x, -w]);
    }
    for i in (0..=n).rev() {
        let u = i as f32 / n as f32;
        let x = -half + 2.0 * half * u;
        let w = t / 2.0 * (1.0 - 0.18 * (PI * u).sin());
        shaft.push([x, w]);
    }
    let off = k * 0.72;
    let mut contours = vec![oriented(shaft, true)];
    for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        contours.push(oriented(ellipse(sx * (half + k * 0.25), sy * off, k, k), true));
    }
    // highlight stripe along the top of the shaft + knob glints
    let mut hl = vec![];
    for i in 0..=n {
        let u = 0.12 + 0.76 * i as f32 / n as f32;
        let x = -half + 2.0 * half * u;
        let w = t / 2.0 * (1.0 - 0.18 * (PI * u).sin());
        hl.push([x, -w * 0.45]);
    }
    let widths: Vec<f32> = (0..hl.len()).map(|i| t * 0.16 * (PI * i as f32 / (hl.len() - 1) as f32).sin().max(0.2)).collect();
    let stripe = ribbon(&hl, &widths, true);
    let mut shadow = vec![];
    for i in 0..=n {
        let u = 0.1 + 0.8 * i as f32 / n as f32;
        let x = -half + 2.0 * half * u;
        let w = t / 2.0 * (1.0 - 0.18 * (PI * u).sin());
        shadow.push([x, w * 0.62]);
    }
    let sw: Vec<f32> = (0..shadow.len()).map(|i| t * 0.22 * (PI * i as f32 / (shadow.len() - 1) as f32).sin().max(0.2)).collect();
    let glints = vec![
        ellipse(-(half + k * 0.45), -off - k * 0.3, k * 0.28, k * 0.18),
        ellipse(half + k * 0.05, -off - k * 0.35, k * 0.28, k * 0.18),
    ];
    vec![
        Prim::fill(contours),
        Prim::detail(vec![ribbon(&shadow, &sw, true)], -0.22),
        Prim::detail(vec![stripe], 0.45),
        Prim::detail(glints, 0.6),
    ]
}

fn chain(points: &[P], ll: f32, lw: f32, th: f32, smooth: bool) -> Vec<Prim> {
    if points.len() < 2 {
        return vec![];
    }
    let path = if smooth { catmull_rom(points, false, 10) } else { points.to_vec() };
    let (acc, total) = polyline_lengths(&path);
    let pitch = (ll - th * 1.1).max(ll * 0.4);
    let count = ((total / pitch).floor() as usize).max(1);
    let mut flat = vec![];
    let mut side = vec![];
    for i in 0..=count {
        let s = (i as f32 * pitch).min(total);
        let (c, tan) = at_length(&path, &acc, s);
        let ang = tan[1].atan2(tan[0]);
        let place = |p: Vec<P>| -> Vec<P> { p.into_iter().map(|q| add(c, rotate(q, ang))).collect() };
        if i % 2 == 0 {
            let outer = oriented(place(ellipse(0.0, 0.0, ll / 2.0, lw / 2.0)), true);
            let inner = oriented(place(ellipse(0.0, 0.0, (ll / 2.0 - th).max(1.0), (lw / 2.0 - th).max(0.5))), false);
            flat.push(Prim::fill(vec![outer, inner]));
            // inner rim shadow
            let rim = place(arc(0.0, 0.0, 1.0, PI * 0.15, PI * 0.85, 10).into_iter()
                .map(|p| [p[0] * (ll / 2.0 - th * 0.5), p[1] * (lw / 2.0 - th * 0.5)]).collect());
            flat.push(Prim::line(vec![rim], th * 0.35, false).into_detail(-0.3));
        } else {
            let bar = oriented(place(rect_poly(ll, th * 1.15, th * 0.55, 0.0)), true);
            side.push(Prim::fill(vec![bar]));
            let hl = place(vec![[-ll * 0.32, -th * 0.18], [ll * 0.32, -th * 0.18]]);
            side.push(Prim::line(vec![hl], th * 0.28, false).into_detail(0.45));
        }
    }
    // interleave so each side link sits over its neighbours
    let mut out = flat;
    out.extend(side);
    out
}

impl Prim {
    pub fn into_detail(mut self, shade: f32) -> Self {
        self.detail = true;
        self.shade = shade;
        self
    }
}

fn blade(length: f32, width: f32, curve: f32) -> (Vec<P>, Vec<f32>) {
    let n = 40;
    let mut c = vec![];
    let mut w = vec![];
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let x = -length / 2.0 + length * t;
        let y = -curve * length * 0.25 * (PI * t).sin();
        c.push([x, y]);
        // sharp at both ends, fat a bit after the middle: reads as a fast swipe
        let prof = (PI * t.powf(0.8)).sin().max(0.0).powf(1.25);
        w.push(width * prof);
    }
    (c, w)
}

fn slash(length: f32, width: f32, count: u32, spacing: f32, curve: f32) -> Vec<Prim> {
    let count = count.max(1);
    let mut outer = vec![];
    let mut core = vec![];
    for i in 0..count {
        let k = i as f32 - (count - 1) as f32 / 2.0;
        let l = length * (1.0 - 0.12 * k.abs());
        let (c, w) = blade(l, width, curve);
        let shift = [k * spacing * 0.35, k * spacing];
        let c: Vec<P> = c.into_iter().map(|p| add(p, shift)).collect();
        outer.push(ribbon(&c, &w, false));
        let wc: Vec<f32> = w.iter().map(|v| v * 0.42).collect();
        let cc: Vec<P> = c.iter().map(|p| add(*p, [0.0, -width * 0.08])).collect();
        core.push(ribbon(&cc, &wc, false));
    }
    vec![Prim::fill(outer), Prim::detail(core, 0.92)]
}

fn frame(w: f32, h: f32, t: f32, ch: f32, ornaments: bool) -> Vec<Prim> {
    let outer = oriented(rect_poly(w, h, 0.0, ch), true);
    let inner = oriented(rect_poly(w - 2.0 * t, h - 2.0 * t, 0.0, (ch - t * 0.6).max(0.0)), false);
    let mut out = vec![Prim::fill(vec![outer, inner])];
    // bevel line in the middle of the ring
    let mid = rect_poly(w - t, h - t, 0.0, (ch - t * 0.3).max(0.0));
    out.push(Prim::line(vec![mid], (t * 0.18).max(0.8), true).into_detail(0.35));
    if ornaments {
        let s = t * 1.4;
        let mut orn = vec![];
        for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let cx = sx * (w / 2.0 - ch * 0.5);
            let cy = sy * (h / 2.0 - ch * 0.5);
            let d = vec![[cx + sx * s, cy + sy * s], [cx + sx * s * 0.2, cy - sy * s * 0.15], [cx - sx * s * 0.35, cy - sy * s * 0.35], [cx - sx * s * 0.15, cy + sy * s * 0.2]];
            orn.push(oriented(d, true));
        }
        out.push(Prim::fill(orn));
    }
    out
}

fn gem(r: f32, sides: u32, irr: f32, aspect: f32, seed: u32) -> Vec<Prim> {
    let sides = sides.max(4) as usize;
    let mut rng = Rng::new(seed ^ 0x6e6d);
    let mut outer = vec![];
    for i in 0..sides {
        let a = -PI / 2.0 + (i as f32 + rng.range(-0.3, 0.3) * irr) / sides as f32 * TAU;
        let rr = r * (1.0 + rng.range(-0.25, 0.12) * irr);
        outer.push([a.cos() * rr, a.sin() * rr * aspect]);
    }
    let table_c = [-r * 0.08, -r * 0.1 * aspect];
    let table: Vec<P> = outer.iter().map(|p| add(table_c, mul(*p, 0.52))).collect();
    let light = norm([-0.6, -0.8]);
    let mut prims = vec![Prim::fill(vec![oriented(outer.clone(), true)])];
    for i in 0..sides {
        let j = (i + 1) % sides;
        let facet = vec![outer[i], outer[j], table[j], table[i]];
        let mid = mul(add(outer[i], outer[j]), 0.5);
        let n = norm(sub(mid, table_c));
        let d = n[0] * light[0] + n[1] * light[1];
        prims.push(Prim::detail(vec![oriented(facet, true)], d * 0.38 + rng.range(-0.06, 0.06)));
    }
    prims.push(Prim::detail(vec![oriented(table.clone(), true)], 0.12));
    // facet edge lines
    let mut edges = vec![];
    for i in 0..sides {
        edges.push(vec![outer[i], table[i]]);
    }
    prims.push(Prim::line(edges, (r * 0.025).max(0.6), false).into_detail(0.5));
    // sparkle
    let g = add(table_c, [-r * 0.22, -r * 0.2 * aspect]);
    let s = r * 0.16;
    let star = vec![[g[0], g[1] - s], [g[0] + s * 0.22, g[1] - s * 0.22], [g[0] + s, g[1]], [g[0] + s * 0.22, g[1] + s * 0.22],
        [g[0], g[1] + s], [g[0] - s * 0.22, g[1] + s * 0.22], [g[0] - s, g[1]], [g[0] - s * 0.22, g[1] - s * 0.22]];
    prims.push(Prim::detail(vec![star], 1.0));
    prims
}

fn cloud(w: f32, h: f32, lumps: u32, seed: u32) -> Vec<Prim> {
    let mut rng = Rng::new(seed ^ 0xc10d);
    let lumps = lumps.max(3) as usize;
    let mut base = vec![oriented(ellipse(0.0, h * 0.12, w * 0.42, h * 0.3), true)];
    let mut hl = vec![];
    for i in 0..lumps {
        let t = i as f32 / (lumps - 1) as f32;
        let x = (-0.38 + 0.76 * t) * w;
        let arch = (PI * t).sin();
        let r = h * (0.22 + 0.2 * arch) * rng.range(0.8, 1.15);
        let y = h * 0.1 - arch * h * 0.22 + rng.range(-0.05, 0.05) * h;
        base.push(oriented(ellipse(x, y, r, r), true));
        hl.push(oriented(ellipse(x - r * 0.18, y - r * 0.22, r * 0.62, r * 0.55), true));
    }
    vec![Prim::fill(base), Prim::detail(hl, 0.22)]
}

fn sparks(count: u32, rx: f32, ry: f32, size: f32, seed: u32, kind: &str) -> Vec<Prim> {
    let mut rng = Rng::new(seed ^ 0x5a5a);
    let mut c = vec![];
    for _ in 0..count {
        let a = rng.f() * TAU;
        let d = rng.f().sqrt();
        let p = [a.cos() * rx * d, a.sin() * ry * d];
        let s = size * rng.range(0.35, 1.0);
        let ang = rng.f() * TAU;
        let poly = match kind {
            "dot" => ellipse(p[0], p[1], s * 0.5, s * 0.5),
            "shard" => {
                let q = vec![[s * 0.9, 0.0], [-s * 0.3, s * 0.28], [-s * 0.5, -s * 0.1]];
                q.into_iter().map(|v| add(p, rotate(v, ang))).collect()
            }
            _ => {
                let q = vec![[s * 0.7, 0.0], [0.0, s * 0.3], [-s * 0.7, 0.0], [0.0, -s * 0.3]];
                q.into_iter().map(|v| add(p, rotate(v, ang))).collect()
            }
        };
        c.push(oriented(poly, true));
    }
    vec![Prim::fill(c)]
}

/// Axis-aligned bounds of a set of prims (local space).
pub fn bounds(prims: &[Prim]) -> Option<[f32; 4]> {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut any = false;
    for p in prims {
        let pad = p.line_width.unwrap_or(0.0) * 0.5;
        for c in &p.contours {
            for q in c {
                any = true;
                b[0] = b[0].min(q[0] - pad);
                b[1] = b[1].min(q[1] - pad);
                b[2] = b[2].max(q[0] + pad);
                b[3] = b[3].max(q[1] + pad);
            }
        }
    }
    any.then_some(b)
}

/// Point-in-prims hit test (local space), used by the editor for selection.
pub fn hit(prims: &[Prim], p: P, tolerance: f32) -> bool {
    for pr in prims {
        for c in &pr.contours {
            if let Some(w) = pr.line_width {
                let r = w * 0.5 + tolerance;
                for s in c.windows(2) {
                    if dist_seg(p, s[0], s[1]) <= r {
                        return true;
                    }
                }
            } else if c.len() >= 3 && point_in_poly(p, c) {
                return true;
            }
        }
    }
    false
}

fn dist_seg(p: P, a: P, b: P) -> f32 {
    let ab = sub(b, a);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    len(sub(p, lerp(a, b, t)))
}

fn point_in_poly(p: P, poly: &[P]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}
