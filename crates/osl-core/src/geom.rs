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
    /// Paint this piece in its own color (e.g. gold trim on a velvet cushion) instead of the fill.
    pub color: Option<crate::model::Color>,
    /// Soft light→dark gradient across this piece (0 = flat shade).
    pub grad: f32,
}

impl Prim {
    pub fn fill(contours: Vec<Vec<P>>) -> Self {
        Prim { contours, closed: true, even_odd: false, shade: 0.0, detail: false, line_width: None, color: None, grad: 0.0 }
    }
    pub fn detail(contours: Vec<Vec<P>>, shade: f32) -> Self {
        Prim { contours, closed: true, even_odd: false, shade, detail: true, line_width: None, color: None, grad: 0.0 }
    }
    pub fn line(contours: Vec<Vec<P>>, width: f32, closed: bool) -> Self {
        Prim { contours, closed, even_odd: false, shade: 0.0, detail: false, line_width: Some(width), color: None, grad: 0.0 }
    }
    pub fn eo(mut self) -> Self {
        self.even_odd = true;
        self
    }
    pub fn graded(mut self, g: f32) -> Self {
        self.grad = g;
        self
    }
    pub fn colored(mut self, c: crate::model::Color) -> Self {
        self.color = Some(c);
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
    // dense enough to stay round when supersampled / scaled up
    let n = ((rx.max(ry) * 2.2).clamp(28.0, 180.0)) as usize;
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
                vec![Prim { contours: vec![pts], closed: false, even_odd: false, shade: 0.0, detail: false, line_width: Some(0.0), color: None, grad: 0.0 }]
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
        Shape::Beads { radius, size, count, sweep, start } => bead_ring(*radius, *size, *sweep, *start, *count),
        Shape::Swirl { radius, width, arms, turns } => swirl(*radius, *width, *arms, *turns),
        Shape::Leaf { length, width, curve, vein } => leaf(*length, *width, *curve, *vein),
        Shape::Svg { d, center, even_odd, scale } => svg_prims(d, *center, *even_odd, *scale),
        Shape::Icon { name, size } => match crate::svg::icon(name, *size) {
            Some(cs) => {
                let eo = matches!(name.as_str(), "coin" | "skull" | "eye");
                let mut p = Prim::fill(cs.into_iter().map(|c| c.pts).collect());
                p.even_odd = eo;
                vec![p]
            }
            None => vec![],
        },
        Shape::Badge { sides, radius, thickness, corner, ornaments } => badge(*sides, *radius, *thickness, *corner, *ornaments),
        Shape::Diamond { width, seed: s } => brilliant(*width, s.wrapping_add(seed)),
        Shape::Cushion { w, h, trim, tassels } => cushion(*w, *h, trim.unwrap_or(crate::model::Color([224, 176, 64, 255])), *tassels),
        Shape::Glint { size, rays } => glint(*size, *rays),
        Shape::Coin { radius, tilt, thickness } => coin(*radius, *tilt, thickness.unwrap_or(radius * 0.14)),
        Shape::Scroll { w, h, curl, mirror, style, leaves, spread, weight } => scroll(*w, *h, *curl, *mirror, style, *leaves, *spread, *weight),
        Shape::Facet { sides, radius, table, contrast, rotate } => facet(*sides, *radius, *table, *contrast, *rotate),
        Shape::Jewel { cut, w, h, table, contrast, fire, seed: s, mains } => jewel(cut, *w, *h, *table, *contrast, *fire, s.wrapping_add(seed), *mains),
        Shape::Streak { w, h, turns, width, seed: s } => streak(*w, *h, *turns, width.unwrap_or(w * 0.07), s.wrapping_add(seed)),
        Shape::Box3 { w, h, depth, lid, lid_h, planks, bands, band_w, part } => {
            if part == "bands" {
                box3_bands(*w, *h, *depth, lid, *lid_h, *planks, bands, band_w.unwrap_or(w * 0.12))
            } else {
                box3(*w, *h, *depth, lid, *lid_h, *planks)
            }
        }
        Shape::Cylinder { rx, ry, h, ridges, taper, open } => cylinder(*rx, *ry, *h, *ridges, *taper, *open),
        Shape::Flask { r, squash, neck_w, neck_h, lip, wall, level, part } => {
            let f = FlaskDims::new(*r, *squash, *neck_w, *neck_h, *lip, *wall);
            flask(&f, *level, part)
        }
        Shape::Crown { w, h, points, tips, band, curve, dip, part } => {
            crown(*w, *h, *points, tips.unwrap_or(w * 0.075), band.unwrap_or(h * 0.2), *curve, *dip, part)
        }
        Shape::Curl { h, bend, wave, curl, start_curl, width, taper, ball_start, ball_end } => {
            curl_shape(*h, *bend, *wave, *curl, *start_curl, width.unwrap_or(h * 0.1), *taper, *ball_start, *ball_end)
        }
        Shape::Brush { strokes, brush } => {
            let lines: Vec<Vec<P>> = strokes.iter().map(|s| s.iter().map(|p| [p[0], p[1]]).collect()).collect();
            vec![Prim::line(lines, brush.size, false)]
        }
        Shape::Image { .. } => vec![],
    }
}

pub fn svg_prims(d: &str, center: bool, even_odd: bool, scale: f32) -> Vec<Prim> {
    let Ok(cs) = crate::svg::parse(d) else { return vec![] };
    let mut contours: Vec<Vec<P>> = cs.into_iter().map(|c| c.pts.into_iter().map(|p| mul(p, scale)).collect()).collect();
    if center {
        if let Some(b) = bounds(&[Prim::fill(contours.clone())]) {
            let c = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
            for ct in &mut contours {
                for p in ct.iter_mut() {
                    *p = sub(*p, c);
                }
            }
        }
    }
    let mut p = Prim::fill(contours);
    p.even_odd = even_odd;
    vec![p]
}

fn reg_poly(n: usize, r: f32) -> Vec<P> {
    (0..n).map(|i| {
        let a = -PI / 2.0 + i as f32 / n as f32 * TAU;
        [a.cos() * r, a.sin() * r]
    }).collect()
}

/// Round polygon corners with quadratic fillets of radius `r` (px along each edge).
pub fn round_poly(poly: &[P], r: f32) -> Vec<P> {
    if r <= 0.0 {
        return poly.to_vec();
    }
    let n = poly.len();
    let mut out = vec![];
    for i in 0..n {
        let (prev, v, next) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
        let la = len(sub(prev, v));
        let lb = len(sub(next, v));
        let k = r.min(la * 0.45).min(lb * 0.45);
        let a = add(v, mul(norm(sub(prev, v)), k));
        let b = add(v, mul(norm(sub(next, v)), k));
        for j in 0..=6 {
            let t = j as f32 / 6.0;
            let u = 1.0 - t;
            out.push([u * u * a[0] + 2.0 * u * t * v[0] + t * t * b[0], u * u * a[1] + 2.0 * u * t * v[1] + t * t * b[1]]);
        }
    }
    out
}

fn badge(sides: u32, r: f32, t: f32, corner: f32, ornaments: bool) -> Vec<Prim> {
    let n = sides.max(3) as usize;
    let k = 1.0 / (PI / n as f32).cos();
    let outer = round_poly(&reg_poly(n, r), corner);
    let inner = round_poly(&reg_poly(n, (r - t * k).max(1.0)), corner * 0.6);
    let mut prims = vec![Prim::fill(vec![oriented(outer, true), oriented(inner, false)])];
    // raised center ridge + dark inner lip
    let ridge = round_poly(&reg_poly(n, r - t * k * 0.45), corner * 0.8);
    prims.push(Prim::line(vec![ridge], (t * 0.14).max(0.8), true).into_detail(0.5));
    let lip = round_poly(&reg_poly(n, r - t * k * 0.92), corner * 0.6);
    prims.push(Prim::line(vec![lip], (t * 0.12).max(0.8), true).into_detail(-0.45));
    if ornaments {
        let mut orn = vec![];
        for v in reg_poly(n, r) {
            let d = norm(v);
            let pp = perp(d);
            let base = add(v, mul(d, -t * 0.3));
            let tip = add(v, mul(d, t * 1.15));
            let mid = add(v, mul(d, t * 0.35));
            orn.push(oriented(vec![base, add(mid, mul(pp, t * 0.42)), tip, add(mid, mul(pp, -t * 0.42))], true));
        }
        prims.push(Prim::fill(orn));
    }
    prims
}

fn convex_hull(mut pts: Vec<P>) -> Vec<P> {
    pts.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap().then(a[1].partial_cmp(&b[1]).unwrap()));
    let cross = |o: P, a: P, b: P| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<P> = vec![];
    for p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *p) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<P> = vec![];
    for p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *p) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Brilliant-cut diamond, 3/4 view from above.
fn brilliant(w: f32, seed: u32) -> Vec<Prim> {
    let mut rng = Rng::new(seed ^ 0xd1a);
    let tab: Vec<P> = (0..8).map(|k| {
        let a = k as f32 / 8.0 * TAU + TAU / 16.0;
        [0.3 * w * a.cos(), -0.3 * w + 0.085 * w * a.sin()]
    }).collect();
    let gir: Vec<P> = (0..16).map(|k| {
        let b = k as f32 / 16.0 * TAU;
        [0.5 * w * b.cos(), -0.06 * w + 0.13 * w * b.sin()]
    }).collect();
    let culet = [0.0, 0.5 * w];
    let mut all = tab.clone();
    all.extend(gir.iter().cloned());
    all.push(culet);
    let hull = convex_hull(all);
    let light = norm([-0.55, -0.85]);
    let center = [0.0, -0.1 * w];
    let shade_of = |poly: &[P], base: f32, rng: &mut Rng| {
        let c = mul(poly.iter().fold([0.0, 0.0], |a, p| add(a, *p)), 1.0 / poly.len() as f32);
        let d = norm(sub(c, center));
        (d[0] * light[0] + d[1] * light[1]) * 0.45 + base + rng.range(-0.12, 0.12)
    };
    let mut prims = vec![Prim::fill(vec![oriented(hull, true)])];
    let mut edges: Vec<Vec<P>> = vec![];
    // pavilion (front half of the girdle down to the culet): strong fire contrast
    for j in 0..8 {
        let (a, b) = (gir[j], gir[j + 1]);
        let m = lerp(a, b, 0.5);
        let mid_low = lerp(m, culet, 0.55);
        for (k, tri) in [vec![a, m, mid_low], vec![m, b, mid_low], vec![a, mid_low, culet], vec![b, culet, mid_low]].into_iter().enumerate() {
            let base = if (j + k) % 2 == 0 { -0.42 } else { 0.32 };
            let sh = shade_of(&tri, base, &mut rng);
            prims.push(Prim::detail(vec![oriented(tri, true)], sh).graded(0.2));
        }
        edges.push(vec![a, culet]);
        edges.push(vec![m, mid_low]);
    }
    // crown: back facets first, then front
    let mut order: Vec<usize> = (0..8).collect();
    order.sort_by(|a, b| tab[*a][1].partial_cmp(&tab[*b][1]).unwrap());
    for &k in &order {
        let k2 = (k + 1) % 8;
        let (t0, t1) = (tab[k], tab[k2]);
        let (g0, g1, g2) = (gir[(2 * k) % 16], gir[(2 * k + 1) % 16], gir[(2 * k + 2) % 16]);
        for (i, tri) in [vec![t0, t1, g1], vec![t0, g0, g1], vec![t1, g1, g2]].into_iter().enumerate() {
            let base = [0.25, -0.05, 0.12][i];
            let sh = shade_of(&tri, base, &mut rng);
            prims.push(Prim::detail(vec![oriented(tri, true)], sh).graded(0.18));
        }
        edges.push(vec![t0, g1]);
        edges.push(vec![t1, g1]);
        edges.push(vec![g0, t0]);
    }
    prims.push(Prim::detail(vec![oriented(tab.clone(), true)], 0.38).graded(0.25));
    let mut tl = tab.clone();
    tl.push(tab[0]);
    edges.push(tl);
    let mut gl: Vec<P> = gir[0..=8].to_vec();
    gl.reverse();
    edges.push(gl);
    prims.push(Prim::line(edges, (w * 0.007).max(0.5), false).into_detail(0.7));
    // sparkles
    let mut gl = vec![];
    for (p, s) in [(tab[4], w * 0.16), (add(gir[2], [w * 0.02, w * 0.06]), w * 0.1)] {
        gl.extend(glint_contours(p, s, 4));
    }
    prims.push(Prim::detail(gl, 1.0));
    prims
}

fn glint_contours(c: P, size: f32, rays: u32) -> Vec<Vec<P>> {
    let mut out = vec![];
    let mut star = vec![];
    for i in 0..8 {
        let a = -PI / 2.0 + i as f32 * TAU / 8.0;
        let r = if i % 2 == 0 { size * 0.5 } else { size * 0.07 };
        star.push(add(c, [a.cos() * r, a.sin() * r]));
    }
    out.push(oriented(star, true));
    if rays >= 8 {
        let mut s2 = vec![];
        for i in 0..8 {
            let a = -PI / 4.0 + i as f32 * TAU / 8.0;
            let r = if i % 2 == 0 { size * 0.28 } else { size * 0.05 };
            s2.push(add(c, [a.cos() * r, a.sin() * r]));
        }
        out.push(oriented(s2, true));
    }
    out
}

fn glint(size: f32, rays: u32) -> Vec<Prim> {
    vec![Prim::fill(glint_contours([0.0, 0.0], size, rays))]
}

fn cushion(w: f32, h: f32, trim: crate::model::Color, tassels: bool) -> Vec<Prim> {
    let (hw, hh) = (w / 2.0, h / 2.0);
    // corners stick out a little, sides bulge: a plump pillow seen slightly from above
    let corners = [[-hw, -hh * 0.82], [hw, -hh * 0.82], [hw * 0.97, hh * 0.92], [-hw * 0.97, hh * 0.92]];
    let mids = [[0.0, -hh * 0.92], [hw * 0.9, 0.04 * h], [0.0, hh * 1.04], [-hw * 0.9, 0.04 * h]];
    let mut ring = vec![];
    for i in 0..4 {
        ring.push(corners[i]);
        // two control points per side keep the corners pointy
        ring.push(lerp(corners[i], mids[i], 0.55));
        ring.push(mids[i]);
        ring.push(lerp(mids[i], corners[(i + 1) % 4], 0.45));
    }
    let body = catmull_rom(&ring, true, 6);
    let mut prims = vec![Prim::fill(vec![oriented(body.clone(), true)])];
    // front face falls into shadow, top catches the light
    let low: Vec<P> = body.iter().map(|p| [p[0] * 0.9, p[1] * 0.6 + h * 0.22]).collect();
    prims.push(Prim::detail(vec![oriented(catmull_rom(&low, true, 1), true)], -0.16));
    prims.push(Prim::detail(vec![ellipse(0.0, h * 0.36, w * 0.4, h * 0.16)], -0.3));
    prims.push(Prim::detail(vec![ellipse(-w * 0.08, -h * 0.12, w * 0.34, h * 0.2)], 0.14));
    prims.push(Prim::detail(vec![ellipse(-w * 0.16, -h * 0.2, w * 0.14, h * 0.07)], 0.3));
    // folds from the tuft toward each corner
    let mut folds = vec![];
    for c in corners {
        let mid = add(mul(c, 0.5), [c[1] * 0.08, -c[0] * 0.03]);
        folds.push(catmull_rom(&[mul(c, 0.1), mid, mul(c, 0.8)], false, 6));
    }
    prims.push(Prim::line(folds, (h * 0.028).max(0.8), false).into_detail(-0.32));
    prims.push(Prim::detail(vec![ellipse(0.0, 0.02 * h, w * 0.045, h * 0.06)], -0.45));
    prims.push(Prim::detail(vec![ellipse(-w * 0.008, 0.0, w * 0.02, h * 0.022)], 0.35));
    // gold piping cord: dark under-line, body, bright top line
    prims.push(Prim::line(vec![body.iter().map(|p| add(*p, [0.0, h * 0.012])).collect()], (h * 0.075).max(1.2), true).colored(trim.shade(-0.55)).into_detail(0.0));
    prims.push(Prim::line(vec![body.clone()], (h * 0.055).max(1.0), true).colored(trim).into_detail(0.0));
    prims.push(Prim::line(vec![body.iter().map(|p| add(*p, [0.0, -h * 0.012])).collect()], (h * 0.018).max(0.5), true).colored(trim.shade(0.55)).into_detail(0.0));
    if tassels {
        for c in corners {
            let side = c[0].signum();
            let d = norm([side * 0.35, 1.0]);
            let pp = perp(d);
            let top = add(c, [side * h * 0.02, 0.0]);
            let end = add(top, mul(d, h * 0.34));
            let cl: Vec<P> = (0..=12).map(|i| lerp(top, end, i as f32 / 12.0)).collect();
            let wd: Vec<f32> = (0..=12).map(|i| {
                let t = i as f32 / 12.0;
                h * if t < 0.3 { 0.06 } else { 0.06 + 0.1 * ((t - 0.3) / 0.7).powf(0.8) }
            }).collect();
            prims.push(Prim::fill(vec![oriented(ribbon(&cl, &wd, false), true)]).colored(trim.shade(-0.08)));
            let mut fr = vec![];
            for k in 0..5 {
                let off = (k as f32 - 2.0) * h * 0.028;
                fr.push(vec![add(lerp(top, end, 0.38), mul(pp, off * 0.5)), add(end, mul(pp, off * 1.15))]);
            }
            prims.push(Prim::line(fr, (h * 0.01).max(0.5), false).colored(trim.shade(-0.5)).into_detail(0.0));
            // knot + cap
            let knot = lerp(top, end, 0.3);
            prims.push(Prim::fill(vec![ellipse(knot[0], knot[1], h * 0.06, h * 0.045)]).colored(trim.shade(0.1)));
            prims.push(Prim::fill(vec![ellipse(top[0], top[1], h * 0.055, h * 0.055)]).colored(trim));
        }
    }
    prims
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
        let j = k.div_ceil(2) as f32;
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

/// A ring of `n` round beads, `t` across, centered on radius `r` (see `Shape::Beads`).
fn bead_ring(r: f32, t: f32, sweep: f32, start: f32, n: u32) -> Vec<Prim> {
    let n = n.min(720) as usize;
    let full = sweep >= 359.9;
    let span = sweep.clamp(0.0, 360.0).to_radians();
    let a0 = start.to_radians();
    let br = (t * 0.5).max(0.3);
    let dots: Vec<Vec<P>> = (0..n)
        .map(|i| {
            let f = if full { i as f32 / n as f32 } else if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 };
            let a = a0 + span * f;
            oriented(ellipse(r * a.cos(), r * a.sin(), br, br), true)
        })
        .collect();
    vec![Prim::fill(dots)]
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
        prims.push(Prim::detail(vec![oriented(facet, true)], d * 0.38 + rng.range(-0.06, 0.06)).graded(0.15));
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

/// Keep the part of a convex polygon where `dot(p, n) >= c`.
fn clip_half(poly: &[P], n: P, c: f32) -> Vec<P> {
    let mut out = vec![];
    let m = poly.len();
    for i in 0..m {
        let (a, b) = (poly[i], poly[(i + 1) % m]);
        let (da, db) = (a[0] * n[0] + a[1] * n[1] - c, b[0] * n[0] + b[1] * n[1] - c);
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) && (da - db).abs() > 1e-6 {
            out.push(lerp(a, b, da / (da - db)));
        }
    }
    out
}

/// Brilliant-style cut seen from above: a narrow girdle step, kite + star crown facets and a
/// bright flat table. Light comes from the top-left of the *canvas*: `rotate` turns the outline
/// without turning the light (unlike the item's rotation).
fn facet(sides: u32, r: f32, table: f32, contrast: f32, turn: f32) -> Vec<Prim> {
    use crate::model::Color;
    let n = sides.max(3) as usize;
    let rot = turn.to_radians();
    let poly = |rad: f32| -> Vec<P> { reg_poly(n, rad).into_iter().map(|p| rotate(p, rot)).collect() };
    let outer = poly(r);
    let t = table.clamp(0.05, 0.95);
    // the table sits a little towards the light: the stone is seen slightly from below-right
    let tc = [-r * 0.035, -r * 0.05];
    let step = 1.0 - (1.0 - t) * 0.26;
    let girdle: Vec<P> = poly(r * step).into_iter().map(|p| add(p, mul(tc, 0.3))).collect();
    let inner: Vec<P> = poly(r * t).into_iter().map(|p| add(p, tc)).collect();
    let light = norm([-0.55, -0.85]);
    let lit = |p: P| -> f32 {
        let d = norm(sub(p, tc));
        d[0] * light[0] + d[1] * light[1]
    };
    let cen = |pts: &[P]| -> P {
        let mut c = [0.0, 0.0];
        for p in pts {
            c = add(c, *p);
        }
        mul(c, 1.0 / pts.len() as f32)
    };
    let c = contrast.max(0.0);
    // facets flash unevenly: a stone's reflections are never a smooth ramp
    let flash = |i: u32| (hash01(i.wrapping_mul(2246822519).wrapping_add(n as u32 * 97)) - 0.5) * 0.22;
    let mut prims = vec![Prim::fill(vec![oriented(outer.clone(), true)])];
    let lw = (r * 0.011).max(0.55);
    let (mut bright, mut soft, mut dark) = (vec![], vec![], vec![]);
    let mut put_edge = |a: P, b: P, bias: f32| {
        let d = lit(mul(add(a, b), 0.5)) + bias;
        if d > 0.2 {
            bright.push(vec![a, b]);
        } else if d < -0.25 {
            dark.push(vec![a, b]);
        } else {
            soft.push(vec![a, b]);
        }
    };
    for i in 0..n {
        let j = (i + 1) % n;
        // girdle step: steep, so it swings harder between light and dark than the crown
        let q = [outer[i], outer[j], girdle[j], girdle[i]];
        let d = lit(cen(&q));
        prims.push(Prim::detail(vec![oriented(q.to_vec(), true)], ((d * 0.62 - 0.1) * c).clamp(-0.8, 0.8)).graded(0.1 * c));
        // crown: a star facet on the table edge, flanked by the two halves of the corner kites
        let m = lerp(mul(add(girdle[i], girdle[j]), 0.5), mul(add(inner[i], inner[j]), 0.5), 0.08);
        let star = [m, inner[j], inner[i]];
        let ds = lit(cen(&star));
        prims.push(Prim::detail(vec![oriented(star.to_vec(), true)], ((ds * 0.42 + 0.16 + flash(i as u32 * 3)) * c).clamp(-0.8, 0.8)).graded(0.12 * c));
        for (k, tri) in [[girdle[i], m, inner[i]], [m, girdle[j], inner[j]]].iter().enumerate() {
            let dk = lit(cen(tri));
            // neighbouring halves alternate a little so every facet reads as its own plane
            let alt = if k == 0 { 0.11 } else { -0.11 };
            prims.push(Prim::detail(vec![oriented(tri.to_vec(), true)], ((dk * 0.56 + alt - 0.02 + flash(i as u32 * 3 + 1 + k as u32)) * c).clamp(-0.8, 0.8)).graded(0.14 * c));
        }
        put_edge(outer[i], girdle[i], 0.0);
        put_edge(girdle[i], inner[i], 0.0);
        put_edge(girdle[i], girdle[j], 0.0);
        put_edge(m, inner[i], -0.1);
        put_edge(m, inner[j], -0.1);
    }
    // table: the brightest, cleanest plane
    prims.push(Prim::detail(vec![oriented(inner.clone(), true)], (0.46 * c).min(0.8)).graded(0.08 * c));
    // window reflection: a lighter band across the lit half of the table
    let rt = r * t;
    let local: Vec<P> = inner.iter().map(|p| sub(*p, tc)).collect();
    let band = clip_half(&clip_half(&local, light, rt * 0.12), mul(light, -1.0), -rt * 0.62);
    if band.len() >= 3 {
        let band: Vec<P> = band.into_iter().map(|p| add(p, tc)).collect();
        prims.push(Prim::detail(vec![oriented(band, true)], 0.0).colored(Color([255, 255, 255, (46.0 * c).clamp(0.0, 120.0) as u8])));
    }
    let far = clip_half(&local, mul(light, -1.0), rt * 0.3);
    if far.len() >= 3 {
        let far: Vec<P> = far.into_iter().map(|p| add(p, tc)).collect();
        prims.push(Prim::detail(vec![oriented(far, true)], -0.14 * c));
    }
    // crisp cut lines: dark on the shadow side, soft elsewhere, bright where edges catch light
    prims.push(Prim::line(dark, lw, false).into_detail(-0.5 * c));
    prims.push(Prim::line(soft, lw * 0.9, false).into_detail(0.35 * c));
    prims.push(Prim::line(bright, lw, false).into_detail(0.0).colored(Color([255, 255, 255, (120.0 * c).clamp(0.0, 230.0) as u8])));
    let (mut tb, mut td) = (vec![], vec![]);
    for i in 0..n {
        let j = (i + 1) % n;
        if lit(mul(add(inner[i], inner[j]), 0.5)) > -0.1 { tb.push(vec![inner[i], inner[j]]) } else { td.push(vec![inner[i], inner[j]]) }
    }
    prims.push(Prim::line(td, lw * 1.1, false).into_detail(0.4 * c));
    prims.push(Prim::line(tb, lw * 1.3, false).into_detail(0.0).colored(Color([255, 255, 255, (215.0 * c).clamp(0.0, 245.0) as u8])));
    prims
}

/// Curve made of arcs whose radius changes smoothly: `(turn in radians, start radius, end
/// radius)` per segment. Positive turn = clockwise on screen. A long turn with a shrinking
/// radius is a spiral volute. Returns the points and the final heading.
fn spiral_path(start: P, heading: f32, segs: &[(f32, f32, f32)]) -> (Vec<P>, f32) {
    let (mut p, mut h) = (start, heading);
    let mut out = vec![p];
    for &(turn, r0, r1) in segs {
        let (r0, r1) = (r0.max(0.05), r1.max(0.05));
        let n = ((turn.abs() / 0.09).ceil() as usize).clamp(2, 600);
        let dt = turn / n as f32;
        for i in 0..n {
            let r = r0 + (r1 - r0) * (i as f32 + 0.5) / n as f32;
            h += dt * 0.5;
            p = add(p, [h.cos() * r * dt.abs(), h.sin() * r * dt.abs()]);
            h += dt * 0.5;
            out.push(p);
        }
    }
    (out, h)
}

/// Ribbon whose width runs from `w0` to `w1` along the curve (a tapering tendril).
fn tendril(center: &[P], w0: f32, w1: f32) -> Vec<P> {
    let (acc, total) = polyline_lengths(center);
    let widths: Vec<f32> = acc.iter().map(|s| {
        let t = if total > 0.0 { s / total } else { 0.0 };
        w0 + (w1 - w0) * t.clamp(0.0, 1.0).powf(0.85)
    }).collect();
    oriented(ribbon(center, &widths, true), true)
}

/// Leaf lobe along a curve: pointed at the tip, fullest a third of the way along.
fn lobe(center: &[P], width: f32) -> Vec<P> {
    let (acc, total) = polyline_lengths(center);
    let widths: Vec<f32> = acc.iter().map(|s| {
        let t = if total > 0.0 { (s / total).clamp(0.0, 1.0) } else { 0.0 };
        let bell = (t.powf(0.55) * PI).sin().max(0.0).powf(0.8);
        (width * bell).max(0.25)
    }).collect();
    oriented(ribbon(center, &widths, false), true)
}

#[allow(clippy::too_many_arguments)]
fn scroll(w: f32, h: f32, curl: f32, mirror: bool, style: &str, leaves: u32, spread: f32, weight: f32) -> Vec<Prim> {
    let curl = if curl.is_finite() { curl.clamp(0.25, 3.5) } else { 1.25 };
    let wt = if weight.is_finite() { weight.clamp(0.3, 3.0) } else { 1.0 };
    let spread = if spread.is_finite() { spread.clamp(-90.0, 90.0).to_radians() } else { 0.0 };
    let k = (w.abs() / 100.0).min(h.abs() / 36.0);
    if !k.is_finite() || k <= 0.0 {
        return vec![];
    }
    let deg = |d: f32| d.to_radians();
    // ---- one wing, on the right of the center, in design units (y down, frame above)
    let mut wing: Vec<Vec<P>> = vec![];
    // C-scroll: an arch under the edge that winds into a big volute at the outer end and a
    // smaller one beside the center piece. Built outwards from the top of the arch.
    let top = [27.0, 6.2];
    let (r0, r1) = (12.0, 1.6 + 0.5 * wt);
    let out_arc = (deg(16.0), 42.0, 42.0);
    let (main, mh) = spiral_path(top, deg(-4.0), &[out_arc, (curl * TAU, r0, r1)]);
    let eye = add(*main.last().unwrap(), [-mh.sin() * r1, mh.cos() * r1]);
    wing.push(tendril(&main, 6.0 * wt, 1.5 * wt));
    // arm joining the arch to the center (the wing pivots here when `spread` raises it)
    let pivot = [0.0, 4.0];
    wing.push(tendril(&[pivot, lerp(pivot, top, 0.5), top], 4.4 * wt, 5.6 * wt));
    wing.push(oriented(ellipse(eye[0], eye[1], r1 + 0.8 * wt, r1 + 0.8 * wt), true));
    let (r0b, r1b) = (7.6, 1.3 + 0.4 * wt);
    let (inner, ih) = spiral_path(top, deg(184.0), &[(deg(-14.0), 42.0, 42.0), (-(curl * 0.85) * TAU, r0b, r1b)]);
    let eye2 = add(*inner.last().unwrap(), [ih.sin() * r1b, -ih.cos() * r1b]);
    wing.push(tendril(&inner, 6.0 * wt, 1.3 * wt));
    wing.push(oriented(ellipse(eye2[0], eye2[1], r1b + 0.7 * wt, r1b + 0.7 * wt), true));
    // the arch splits where the big volute starts: a hooked tendril flicks up and out
    let (arc_pts, ah) = spiral_path(top, deg(-4.0), &[out_arc]);
    let junction = *arc_pts.last().unwrap();
    let (hook, _) = spiral_path(junction, ah - deg(14.0), &[(deg(-112.0), 13.0, 4.0)]);
    wing.push(tendril(&hook, 4.0 * wt, 0.7 * wt));
    // acanthus lobes: one hangs between the volutes, the rest peel off the big volute's rim
    let nl = leaves.min(6);
    if nl > 0 {
        let (lf, _) = spiral_path([top[0] - 2.0, top[1] + 1.0], deg(98.0), &[(deg(-26.0), 34.0, 26.0)]);
        wing.push(lobe(&lf, 5.6 * wt));
    }
    let (acc, total) = polyline_lengths(&main);
    let arc_len = polyline_lengths(&arc_pts).1;
    // length of the volute's first turn (radius shrinks linearly with the angle)
    let first = if curl > 1.0 { TAU * (r0 + (r1 - r0) * 0.5 / curl) } else { total - arc_len };
    for i in 1..nl {
        let t = (i as f32 - 0.5) / (nl - 1) as f32;
        let s_at = (arc_len + first * (0.1 + 0.62 * t)).min(total * 0.98);
        let (pt, tan) = at_length(&main, &acc, s_at);
        let size = 1.05 - 0.35 * t;
        let from = add(pt, mul(perp(tan), -wt));
        let (lf, _) = spiral_path(from, tan[1].atan2(tan[0]) - deg(54.0), &[(deg(98.0), 8.5 * size, 5.5 * size)]);
        wing.push(lobe(&lf, 6.4 * wt * size));
    }
    // ---- place the wing(s)
    let mut contours: Vec<Vec<P>> = vec![];
    for c in &wing {
        let r: Vec<P> = c.iter().map(|p| add(pivot, rotate(sub(*p, pivot), -spread))).collect();
        if mirror {
            contours.push(oriented(r.iter().map(|p| [-p[0], p[1]]).collect(), true));
        }
        contours.push(oriented(r, true));
    }
    // ---- center piece
    let drop_line = |y0: f32, y1: f32| -> Vec<P> { (0..=10).map(|i| [0.0, y0 + (y1 - y0) * i as f32 / 10.0]).collect() };
    match style {
        "corner" => {
            contours.push(lobe(&drop_line(1.0, 30.0), 8.0 * wt));
            for sgn in [-1.0f32, 1.0] {
                if sgn < 0.0 && !mirror {
                    continue;
                }
                let (side, _) = spiral_path([sgn * 1.5, 5.0], deg(90.0 - sgn * 38.0), &[(sgn * deg(48.0), 22.0, 12.0)]);
                contours.push(lobe(&side, 5.4 * wt));
            }
            contours.push(oriented(ellipse(0.0, 4.5, 4.2 + wt, 4.2 + wt), true));
        }
        "flourish" => {
            contours.push(oriented(vec![[0.0, 0.5], [6.0 + wt, 9.0], [0.0, 19.0], [-6.0 - wt, 9.0]], true));
        }
        _ => {
            // collar under the frame, round bezel for a jewel at (0, 13), pointed drop below
            contours.push(oriented(ellipse(0.0, 13.0, 7.2 + 0.6 * wt, 7.2 + 0.6 * wt), true));
            contours.push(lobe(&drop_line(18.0, 36.0), 6.0 * wt));
        }
    }
    for c in contours.iter_mut() {
        for p in c.iter_mut() {
            *p = mul(*p, k);
        }
    }
    vec![Prim::fill(contours)]
}

/// Coin with rim, field and emblem ring; self-lit (lit top-left) so overlapping coins separate.
fn coin(r: f32, tilt: f32, th: f32) -> Vec<Prim> {
    let ry = r * (1.0 - tilt.clamp(0.0, 0.92));
    let edge_h = th * tilt.clamp(0.0, 1.0);
    let mut prims = vec![];
    if edge_h > 0.3 {
        // the visible edge band: lower half of the face outline, down to the same curve shifted
        let lower = |dy: f32| -> Vec<P> { arc(0.0, 0.0, 1.0, 0.0, PI, 40).into_iter().map(|p| [p[0] * r, p[1] * ry + dy]).collect() };
        let mut side = lower(0.0);
        side.extend(lower(edge_h).into_iter().rev());
        prims.push(Prim::fill(vec![oriented(side, true)]).into_detail(-0.35));
        // reeded edge
        let reeds: Vec<Vec<P>> = (1..14)
            .map(|i| {
                let a = PI * i as f32 / 14.0;
                let (x, y) = (a.cos() * r, a.sin() * ry);
                vec![[x, y + edge_h * 0.15], [x, y + edge_h * 0.85]]
            })
            .collect();
        prims.push(Prim::line(reeds, (r * 0.03).max(0.5), false).into_detail(-0.55));
    }
    prims.push(Prim::fill(vec![oriented(ellipse(0.0, 0.0, r, ry), true)]));
    // raised rim: lit top-left, shadowed bottom-right
    prims.push(Prim::line(vec![arc(0.0, 0.0, 1.0, PI * 0.75, PI * 1.85, 30).into_iter().map(|p| [p[0] * r * 0.9, p[1] * ry * 0.9]).collect()], (r * 0.1).max(0.8), false).into_detail(0.45));
    prims.push(Prim::line(vec![arc(0.0, 0.0, 1.0, -PI * 0.15, PI * 0.75, 30).into_iter().map(|p| [p[0] * r * 0.9, p[1] * ry * 0.9]).collect()], (r * 0.1).max(0.8), false).into_detail(-0.35));
    // field and emblem ring
    prims.push(Prim::detail(vec![oriented(ellipse(0.0, 0.0, r * 0.74, ry * 0.74), true)], -0.08).graded(0.22));
    prims.push(Prim::line(vec![ellipse(0.0, 0.0, r * 0.5, ry * 0.5)], (r * 0.05).max(0.5), true).into_detail(0.35));
    let star: Vec<P> = (0..10).map(|i| {
        let a = -PI / 2.0 + i as f32 * PI / 5.0;
        let rr = if i % 2 == 0 { r * 0.3 } else { r * 0.13 };
        [a.cos() * rr, a.sin() * rr * (ry / r)]
    }).collect();
    prims.push(Prim::detail(vec![oriented(star, true)], 0.3).graded(0.25));
    // specular glint
    prims.push(Prim::detail(vec![ellipse(-r * 0.35, -ry * 0.42, r * 0.18, ry * 0.08)], 0.85));
    prims
}


// ---------------------------------------------------------------- jewel

pub const JEWEL_CUTS: &[&str] = &["round", "oval", "cushion", "marquise", "pear", "heart", "trillion", "emerald"];

/// Default height for a cut when only the width is given.
pub fn jewel_default_h(cut: &str, w: f32) -> f32 {
    w * match cut {
        "oval" => 1.3,
        "marquise" => 1.85,
        "pear" => 1.35,
        "emerald" => 1.3,
        "trillion" => 0.92,
        "heart" => 0.92,
        _ => 1.0,
    }
}

/// Girdle outline of a cut in its own unit space, as the distance from the cut's center along
/// screen direction `a` (radians, y down).
fn jewel_unit(cut: &str, a: f32) -> f32 {
    let (s, c) = a.sin_cos();
    // two circular arcs meeting in points along y: half-length `ah`, half-width `bh`
    let lens = |ah: f32, bh: f32| {
        let k = (ah * ah - bh * bh) / (2.0 * bh);
        -k * c.abs() + (k * k * c * c + ah * ah).sqrt()
    };
    match cut {
        "cushion" => (c.abs().powf(3.0) + s.abs().powf(3.0)).powf(-1.0 / 3.0),
        "marquise" => lens(1.0, 0.5),
        // point on top, round below
        "pear" if s < 0.0 => lens(1.3, 1.0),
        "pear" => 1.0,
        "heart" => {
            // implicit heart (x²+y²-1)³ - x²y³ = 0 with y up, star-shaped around the origin
            let f = |r: f32| {
                let (x, y) = (r * c, -r * s);
                (x * x + y * y - 1.0).powi(3) - x * x * y * y * y
            };
            let (mut lo, mut hi) = (0.0f32, 2.0f32);
            for _ in 0..30 {
                let m = (lo + hi) * 0.5;
                if f(m) < 0.0 { lo = m } else { hi = m }
            }
            lo
        }
        "trillion" => {
            // equilateral triangle (tip up) with slightly convex sides and softened tips
            let nrm = [90.0f32, 210.0, 330.0].map(|d| (a - d.to_radians()).cos());
            let m = nrm.iter().cloned().fold(f32::MIN, f32::max).max(0.5);
            let rt = 0.5 / m;
            (rt * (1.0 + 0.12 * (1.0 - (rt - 0.5) / 0.5))).min(0.9)
        }
        // emerald / step cut: rectangle with clipped corners
        "emerald" => {
            let (hw, hh, ch) = (1.0f32, 1.0f32, 0.32f32);
            let mut r = f32::MAX;
            for (nx, ny, d) in [(1.0, 0.0, hw), (0.0, 1.0, hh), (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2, (hw + hh - ch) * std::f32::consts::FRAC_1_SQRT_2)] {
                let den = (c.abs() * nx + s.abs() * ny).max(1e-4);
                r = r.min(d / den);
            }
            r
        }
        _ => 1.0,
    }
}

/// A point on a jewel cut's girdle at screen angle `a` (radians), in item-local px, for
/// placing beads, prongs or settings around a stone.
pub fn jewel_point(cut: &str, w: f32, h: Option<f32>, a: f32) -> P {
    let h = h.unwrap_or_else(|| jewel_default_h(cut, w));
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for i in 0..360 {
        let b = (i as f32).to_radians();
        let r = jewel_unit(cut, b);
        x0 = x0.min(r * b.cos());
        x1 = x1.max(r * b.cos());
        y0 = y0.min(r * b.sin());
        y1 = y1.max(r * b.sin());
    }
    let r = jewel_unit(cut, a);
    [(r * a.cos() - (x0 + x1) * 0.5) * w / (x1 - x0).max(1e-3), (r * a.sin() - (y0 + y1) * 0.5) * h / (y1 - y0).max(1e-3)]
}

/// Front-view faceted gem (see `Shape::Jewel`). Facet shades are relative to the fill color.
#[allow(clippy::too_many_arguments)]
fn jewel(cut: &str, w: f32, h: Option<f32>, table: f32, contrast: f32, fire: f32, seed: u32, mains: Option<u32>) -> Vec<Prim> {
    use crate::model::Color;
    let h = h.unwrap_or_else(|| jewel_default_h(cut, w));
    let c = contrast.max(0.0);
    // fit the unit outline's bounding box to w × h
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for i in 0..360 {
        let a = (i as f32).to_radians();
        let r = jewel_unit(cut, a);
        let (x, y) = (r * a.cos(), r * a.sin());
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    let (sx, sy) = (w / (x1 - x0).max(1e-3), h / (y1 - y0).max(1e-3));
    let (ox, oy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let at = |s: f32, a: f32| -> P {
        let r = jewel_unit(cut, a) * s;
        [(r * a.cos() - ox) * sx, (r * a.sin() - oy) * sy]
    };
    let center = at(0.0, 0.0);
    let rr = w.min(h) * 0.5;
    let light = norm([-0.55, -0.85]);
    let lit = |p: P| -> f32 {
        let d = norm(sub(p, center));
        d[0] * light[0] + d[1] * light[1]
    };
    let cen = |pts: &[P]| -> P {
        let mut q = [0.0, 0.0];
        for p in pts {
            q = add(q, *p);
        }
        mul(q, 1.0 / pts.len() as f32)
    };
    let flash = |i: u32| (hash01(i.wrapping_mul(2654435761).wrapping_add(seed.wrapping_mul(97))) - 0.5) * 0.26;
    let girdle: Vec<P> = (0..128).map(|i| at(1.0, -PI / 2.0 + i as f32 / 128.0 * 2.0 * PI)).collect();
    let mut prims = vec![Prim::fill(vec![oriented(girdle.clone(), true)])];
    let lw = (rr * 0.012).max(0.5);
    let (mut bright, mut soft, mut dark) = (vec![], vec![], vec![]);
    let mut edge = |a: P, b: P, bias: f32| {
        let d = lit(mul(add(a, b), 0.5)) + bias;
        if d > 0.25 {
            bright.push(vec![a, b]);
        } else if d < -0.3 {
            dark.push(vec![a, b]);
        } else {
            soft.push(vec![a, b]);
        }
    };
    let fill_sh = |v: f32| (v * c).clamp(-0.85, 0.85);
    let t = table.clamp(0.2, 0.85);
    let mut facets: Vec<(Vec<P>, f32)> = vec![];
    if cut == "emerald" {
        // step cut: concentric steps of trapezoids, a long flat table and a hall of mirrors
        let corner = |s: f32, j: usize| -> P {
            let a = [-112.0f32, -68.0, -22.0, 22.0, 68.0, 112.0, 158.0, 202.0][j].to_radians();
            // corners of the clipped rectangle sit exactly on these directions in unit space
            let r = jewel_unit("emerald", a);
            let (xu, yu) = (r * a.cos(), r * a.sin());
            [(xu * s - ox) * sx, (yu * s - oy) * sy]
        };
        let rings = [1.0f32, 0.97, 1.0 - (1.0 - t) * 0.45, 1.0 - (1.0 - t) * 0.75, t];
        for (ri, win) in rings.windows(2).enumerate() {
            for j in 0..8 {
                let k = (j + 1) % 8;
                let q = vec![corner(win[0], j), corner(win[0], k), corner(win[1], k), corner(win[1], j)];
                let d = lit(cen(&q));
                // steps alternate hard between light and dark: the hall-of-mirrors look
                let band = match ri {
                    0 => d * 0.4 - 0.2,
                    1 => d * 0.7 + 0.22,
                    2 => -d * 0.35 - 0.42,
                    _ => d * 0.55 + 0.3,
                };
                facets.push((q, band + flash((ri * 8 + j) as u32) * 0.6));
                edge(corner(win[0], j), corner(win[1], j), 0.0);
                edge(corner(win[1], j), corner(win[1], k), 0.0);
            }
        }
        let tab: Vec<P> = (0..8).map(|j| corner(t, j)).collect();
        facets.push((tab, 0.08));
        for (s, v) in [(0.8f32, -0.5f32), (0.6, 0.22), (0.4, -0.55), (0.2, 0.1)] {
            facets.push(((0..8).map(|j| corner(t * s, j)).collect(), v));
        }
    } else {
        let n: usize = mains.map(|m| m.clamp(3, 16) as usize).unwrap_or(if cut == "trillion" { 6 } else { 8 });
        let step = 2.0 * PI / (2 * n) as f32;
        let phi = |k: usize| -PI / 2.0 + step * k as f32;
        let tc: Vec<P> = (0..n).map(|i| at(t, phi(2 * i))).collect();
        let st = t + (1.0 - t) * 0.52;
        let star: Vec<P> = (0..n).map(|i| at(st, phi(2 * i + 1))).collect();
        let gp: Vec<P> = (0..2 * n).map(|k| at(1.0, phi(k))).collect();
        // curved girdle edge between two girdle points
        let garc = |k0: usize| -> Vec<P> { (1..4).map(|q| at(1.0, phi(k0) + step * q as f32 / 4.0)).collect() };
        for i in 0..n {
            let j = (i + 1) % n;
            let prev = (i + n - 1) % n;
            // star facet on the table edge
            let sf = vec![tc[i], star[i], tc[j]];
            facets.push((sf.clone(), lit(cen(&sf)) * 0.45 + 0.18 + flash(i as u32 * 5)));
            // kite (bezel) facet from a table corner down to a main girdle point
            let kite = vec![tc[i], star[prev], gp[2 * i], star[i]];
            let kl = lit(cen(&kite));
            facets.push((kite, kl * 0.6 + if i % 2 == 0 { 0.06 } else { -0.06 } + flash(i as u32 * 5 + 1)));
            // upper girdle pair: the two halves catch opposite light
            let mut ug0 = vec![star[i], gp[2 * i]];
            ug0.extend(garc(2 * i));
            ug0.push(gp[2 * i + 1]);
            let mut ug1 = vec![star[i], gp[2 * i + 1]];
            ug1.extend(garc(2 * i + 1));
            ug1.push(gp[(2 * i + 2) % (2 * n)]);
            let l0 = lit(cen(&ug0));
            let l1 = lit(cen(&ug1));
            facets.push((ug0, l0 * 0.7 + 0.16 + flash(i as u32 * 5 + 2)));
            facets.push((ug1, l1 * 0.7 - 0.2 + flash(i as u32 * 5 + 3)));
            edge(tc[i], tc[j], 0.05);
            edge(tc[i], star[i], 0.0);
            edge(star[i], tc[j], 0.0);
            edge(star[i], gp[2 * i], -0.05);
            edge(star[i], gp[2 * i + 1], -0.1);
            edge(star[i], gp[(2 * i + 2) % (2 * n)], -0.05);
        }
        let tab = tc.clone();
        facets.push((tab, 0.26));
        // the pavilion seen through the table: dark arrows toward the mains, lighter wedges
        // between them, and a bow-tie across the short axis of elongated cuts
        let culet = add(center, mul(light, -rr * 0.04));
        // a bold stone (fewer than 8 mains) shows the pavilion as big alternating triangles that
        // still read at 64 px; a fine stone shows thin arrows and wedges
        let bold = n < 8;
        for i in (0..n).filter(|_| bold) {
            let j = (i + 1) % n;
            let tri = vec![culet, at(t * 0.97, phi(2 * i)), at(t * 0.97, phi(2 * j))];
            let d = lit(cen(&tri));
            let v = if i % 2 == 0 { -0.42 + d * 0.2 } else { 0.3 + d * 0.25 };
            facets.push((tri, v + flash(i as u32 * 7 + 4) * 0.5));
            edge(culet, at(t * 0.97, phi(2 * i)), -0.2);
        }
        for i in (0..n).filter(|_| !bold) {
            let a = phi(2 * i);
            let shaft = vec![culet, at(t * 0.93, a - step * 0.28), at(t * 0.99, a), at(t * 0.93, a + step * 0.28)];
            let d = lit(cen(&shaft));
            facets.push((shaft, -0.34 + d * 0.12 + flash(i as u32 * 7 + 4) * 0.5));
            let b = phi(2 * i + 1);
            let wedge = vec![culet, at(t * 0.78, b - step * 0.35), at(t * 0.86, b), at(t * 0.78, b + step * 0.35)];
            facets.push((wedge, 0.34 + lit(cen(&{ let w: Vec<P> = vec![culet, at(t, b)]; w })) * 0.15));
        }
        if matches!(cut, "oval" | "marquise" | "pear") {
            let horizontal = w > h;
            let (a0, a1) = if horizontal { (-PI / 2.0, PI / 2.0) } else { (0.0, PI) };
            let half = if cut == "marquise" { 0.5 } else { 0.38 };
            for a in [a0, a1] {
                let bow = vec![culet, at(t * 1.02, a - half), at(t * 1.06, a), at(t * 1.02, a + half)];
                facets.push((bow, -0.55));
            }
        }
    }
    // girdle band: a thin bright/dark lip all around
    let inner: Vec<P> = (0..128).map(|i| at(0.955, -PI / 2.0 + i as f32 / 128.0 * 2.0 * PI)).collect();
    for (k, f) in facets.iter().enumerate() {
        let g = if k % 3 == 0 { 0.16 } else { 0.1 };
        prims.push(Prim::detail(vec![oriented(f.0.clone(), true)], fill_sh(f.1)).graded(g * c));
    }
    for seg in 0..16 {
        let a0 = seg * 8;
        let mut band: Vec<P> = girdle[a0..=(a0 + 8).min(127)].to_vec();
        if a0 + 8 > 127 {
            band.push(girdle[0]);
        }
        let mut back: Vec<P> = inner[a0..=(a0 + 8).min(127)].to_vec();
        if a0 + 8 > 127 {
            back.push(inner[0]);
        }
        back.reverse();
        band.extend(back);
        let d = lit(cen(&band));
        prims.push(Prim::detail(vec![oriented(band, true)], fill_sh(d * 0.55 - 0.05)));
    }
    // window reflection on the lit half of the table, as a soft white band
    let tl: Vec<P> = (0..48).map(|i| sub(at(t * 0.92, -PI / 2.0 + i as f32 / 48.0 * 2.0 * PI), center)).collect();
    let band = clip_half(&clip_half(&tl, light, rr * t * 0.18), mul(light, -1.0), -rr * t * 0.72);
    if band.len() >= 3 {
        let band: Vec<P> = band.into_iter().map(|p| add(p, center)).collect();
        prims.push(Prim::detail(vec![oriented(band, true)], 0.0).colored(Color([255, 255, 255, (52.0 * c).clamp(0.0, 120.0) as u8])));
    }
    // spectral fire: a few facets flash pure color, mostly away from the light
    if fire > 0.0 {
        let fires = [[255u8, 96, 72], [255, 214, 64], [90, 240, 160], [80, 170, 255], [220, 100, 255]];
        let mut rng = Rng::new(seed ^ 0xf17e);
        let count = (3.0 + fire * 4.0) as usize;
        for k in 0..count {
            let idx = (rng.f() * facets.len() as f32) as usize % facets.len().max(1);
            let f = &facets[idx];
            if lit(cen(&f.0)) > 0.3 {
                continue;
            }
            let col = fires[(k + seed as usize) % fires.len()];
            let a = (fire.clamp(0.0, 1.0) * 120.0 * rng.range(0.5, 1.0)) as u8;
            prims.push(Prim::detail(vec![oriented(f.0.clone(), true)], 0.0).colored(Color([col[0], col[1], col[2], a])));
        }
    }
    prims.push(Prim::line(dark, lw, false).into_detail(-0.6 * c));
    prims.push(Prim::line(soft, lw * 0.85, false).into_detail(0.3 * c));
    prims.push(Prim::line(bright, lw * 1.1, false).into_detail(0.0).colored(Color([255, 255, 255, (150.0 * c).clamp(0.0, 235.0) as u8])));
    prims
}


// ---------------------------------------------------------------- 3/4 view solids

fn face(pts: Vec<P>, shade: f32, grad: f32) -> Prim {
    let mut p = Prim::fill(vec![oriented(pts, true)]);
    p.shade = shade;
    p.grad = grad;
    p
}

/// Wavy grain lines running from `a` to `b` across a plank `span` wide (perpendicular offset).
fn grain(a: P, b: P, across: P, span: f32, lines: usize, seed: u32) -> Vec<Vec<P>> {
    (0..lines)
        .map(|j| {
            let off = span * (0.22 + 0.56 * (j as f32 + hash01(seed.wrapping_add(j as u32 * 7)) * 0.6) / lines as f32);
            let st = 0.04 + 0.3 * hash01(seed.wrapping_mul(31).wrapping_add(j as u32));
            let en = 0.62 + 0.34 * hash01(seed.wrapping_mul(17).wrapping_add(j as u32 * 3));
            (0..=18)
                .map(|i| {
                    let t = st + (en - st) * i as f32 / 18.0;
                    let wob = noise1(t * 5.0 + j as f32 * 3.1, seed.wrapping_add(j as u32)) * span * 0.16;
                    add(lerp(a, b, t), mul(across, off + wob))
                })
                .collect()
        })
        .collect()
}

/// How far along a `box3` dome's arch (0..1) the vault stays visible: past the crest, up to
/// where the surface turns away from the viewer.
fn vault_reach(dy: f32, lh: f32) -> f32 {
    if lh <= 0.0 {
        return 0.5;
    }
    ((dy / (lh * PI)).clamp(-1.0, 1.0).acos() / PI).clamp(0.5, 0.75)
}

/// Metal straps for a `box3` (see `Shape::Box3`): each strap runs down the front and over the
/// vault band by band with the vault's shading, so the metal shows the lid's curvature. Adds a
/// rim band along the lid seam and an arched band around the dome's end cap.
#[allow(clippy::too_many_arguments)]
fn box3_bands(w: f32, h: f32, depth: f32, lid: &str, lid_h: Option<f32>, planks: u32, bands: &[f32], bw: f32) -> Vec<Prim> {
    let (dx, dy) = (depth * 0.62, -depth * 0.5);
    let (x0, x1, y0, y1) = (-w / 2.0, w / 2.0, -h / 2.0, h / 2.0);
    let lh = lid_h.unwrap_or(h * 0.45).max(0.0);
    let dome = lid == "dome" && lh > 0.0;
    let bw = bw.abs().clamp(1.0, w * 0.5);
    let rim = bw * 0.62;
    let arch = |a: P, b: P, t: f32| -> P { let q = lerp(a, b, t); [q[0], q[1] - lh * (t * PI).sin()] };
    let nv = (planks.max(1) as usize).max(3) * 2;
    let reach = vault_reach(dy, lh);
    let mut prims = vec![];
    for &f in bands {
        let xc = (f.clamp(-0.5, 0.5) * w).clamp(x0 + bw * 0.5, x1 - bw * 0.5);
        let (xa, xb) = (xc - bw * 0.5, xc + bw * 0.5);
        prims.push(face(vec![[xa, y0], [xb, y0], [xb, y1], [xa, y1]], 0.0, 0.12));
        if dome {
            for k in 0..nv {
                let (ta, tb) = (reach * k as f32 / nv as f32, reach * (k + 1) as f32 / nv as f32);
                let (la, lb, ra, rb) = ([xa, y0], [xa + dx, y0 + dy], [xb, y0], [xb + dx, y0 + dy]);
                let mut q: Vec<P> = (0..=3).map(|i| arch(la, lb, ta + (tb - ta) * i as f32 / 3.0)).collect();
                q.extend((0..=3).rev().map(|i| arch(ra, rb, ta + (tb - ta) * i as f32 / 3.0)));
                let up = (k as f32 + 0.5) / nv as f32;
                prims.push(face(q, -0.2 + 0.6 * up.powf(0.9), 0.04));
            }
        }
    }
    // rim band along the lid seam: front and side
    prims.push(face(vec![[x0 - 2.0, y0 - rim * 0.5], [x1, y0 - rim * 0.5], [x1, y0 + rim * 0.5], [x0 - 2.0, y0 + rim * 0.5]], 0.04, 0.1));
    prims.push(face(vec![[x1, y0 - rim * 0.5], [x1 + dx, y0 + dy - rim * 0.5], [x1 + dx, y0 + dy + rim * 0.5], [x1, y0 + rim * 0.5]], -0.26, 0.06));
    if dome {
        // arched band around the end cap, inset from its edge
        let (ra, rb) = ([x1, y0], [x1 + dx, y0 + dy]);
        let n = 24;
        let outer: Vec<P> = (0..=n).map(|i| arch(ra, rb, i as f32 / n as f32)).collect();
        let inner: Vec<P> = (0..=n).map(|i| {
            let t = i as f32 / n as f32;
            let p = arch(ra, rb, t);
            [p[0], p[1] + rim * (0.35 + 0.65 * (t * PI).sin())]
        }).collect();
        let mut cap = outer;
        cap.extend(inner.into_iter().rev());
        prims.push(face(cap, -0.12, 0.1));
    }
    prims
}

/// Box in 3/4 view; see `Shape::Box3`. Front face centered on the origin, depth recedes up-right.
/// With `planks`, every plank is its own face (slightly different tone), separated by dark gaps
/// with a light catch line under each, and carries a few grain lines.
fn box3(w: f32, h: f32, depth: f32, lid: &str, lid_h: Option<f32>, planks: u32) -> Vec<Prim> {
    let (dx, dy) = (depth * 0.62, -depth * 0.5);
    let (x0, x1, y0) = (-w / 2.0, w / 2.0, -h / 2.0);
    let lh = lid_h.unwrap_or(h * 0.45).max(0.0);
    let seam = (h.min(w) * 0.022).max(1.0);
    let np = planks.max(1) as usize;
    let tone = |k: usize| (hash01(k as u32 * 977 + 13) - 0.5) * 0.12;
    let mut prims = vec![];
    let mut seams: Vec<Vec<P>> = vec![];
    let mut catches: Vec<Vec<P>> = vec![];
    let mut grains: Vec<Vec<P>> = vec![];
    // receding right side, plank by plank
    for k in 0..np {
        let (ya, yb) = (y0 + h * k as f32 / np as f32, y0 + h * (k + 1) as f32 / np as f32);
        prims.push(face(vec![[x1, ya], [x1 + dx, ya + dy], [x1 + dx, yb + dy], [x1, yb]], -0.32 + tone(k + 40), 0.08));
    }
    // arch over a base segment a→b, `t` in 0..1 along it
    let arch = |a: P, b: P, t: f32| -> P { let q = lerp(a, b, t); [q[0], q[1] - lh * (t * PI).sin()] };
    match lid {
        "dome" if lh > 0.0 => {
            let (ra, rb) = ([x1, y0], [x1 + dx, y0 + dy]);
            let (la, lb) = ([x0, y0], [x0 + dx, y0 + dy]);
            // right end cap: the whole arch, with planks running along the depth
            let mut cap: Vec<P> = (0..=24).map(|i| arch(ra, rb, i as f32 / 24.0)).collect();
            cap.push(ra);
            prims.push(face(cap, -0.2, 0.12));
            // the vault, one band per plank from the base up to the crest: the bands turn
            // toward the light as they rise, so the shading itself draws the curvature
            let nv = np.max(3);
            let reach = vault_reach(dy, lh);
            for k in 0..nv {
                let (ta, tb) = (reach * k as f32 / nv as f32, reach * (k + 1) as f32 / nv as f32);
                let mut band: Vec<P> = (0..=6).map(|i| arch(la, lb, ta + (tb - ta) * i as f32 / 6.0)).collect();
                band.extend((0..=6).rev().map(|i| arch(ra, rb, ta + (tb - ta) * i as f32 / 6.0)));
                let up = (k as f32 + 0.5) / nv as f32;
                prims.push(face(band, -0.1 + 0.4 * up.powf(0.8) + tone(k + 80), 0.1));
                let (pa, pb) = (arch(la, lb, ta), arch(ra, rb, ta));
                if k > 0 {
                    seams.push(vec![pa, pb]);
                    catches.push(vec![add(pa, [0.0, seam * 1.2]), add(pb, [0.0, seam * 1.2])]);
                }
                let (qa, qb) = (arch(la, lb, tb), arch(ra, rb, tb));
                let mid_a = lerp(pa, qa, 0.5);
                let across = norm(sub(qa, pa));
                let span = len(sub(qa, pa));
                let g = grain(sub(mid_a, mul(across, span * 0.5)), sub(lerp(pb, qb, 0.5), mul(across, span * 0.5)), across, span, 2, k as u32 * 101 + 7);
                grains.extend(g);
            }
            // planks on the end cap: lines between matching heights of the arch
            for k in 1..nv {
                let t = 0.5 * k as f32 / nv as f32;
                seams.push(vec![arch(ra, rb, t), arch(ra, rb, 1.0 - t)]);
            }
            // a dark crease where the vault meets the box
            seams.push(vec![[x0, y0], [x1, y0], [x1 + dx, y0 + dy]]);
        }
        "flat" if lh > 0.0 => {
            let yt = y0 - lh;
            prims.push(face(vec![[x1, yt], [x1 + dx, yt + dy], [x1 + dx, y0 + dy], [x1, y0]], -0.3, 0.08));
            prims.push(face(vec![[x0, yt], [x1, yt], [x1 + dx, yt + dy], [x0 + dx, yt + dy]], 0.28, 0.1));
            prims.push(face(vec![[x0, yt], [x1, yt], [x1, y0], [x0, y0]], 0.06, 0.12));
            seams.push(vec![[x0, y0], [x1, y0]]);
        }
        _ => {
            prims.push(face(vec![[x0, y0], [x1, y0], [x1 + dx, y0 + dy], [x0 + dx, y0 + dy]], 0.28, 0.1));
        }
    }
    // front face, plank by plank
    for k in 0..np {
        let (ya, yb) = (y0 + h * k as f32 / np as f32, y0 + h * (k + 1) as f32 / np as f32);
        prims.push(face(vec![[x0, ya], [x1, ya], [x1, yb], [x0, yb]], tone(k), 0.14));
        if planks > 0 {
            grains.extend(grain([x0, ya], [x1, ya], [0.0, 1.0], yb - ya, 3, k as u32 * 53 + 1));
            grains.extend(grain([x1, ya], [x1 + dx, ya + dy], [0.0, 1.0], yb - ya, 1, k as u32 * 59 + 3));
        }
    }
    for k in 1..planks {
        let y = y0 + h * k as f32 / planks as f32;
        seams.push(vec![[x0, y], [x1, y]]);
        seams.push(vec![[x1, y], [x1 + dx, y + dy]]);
        catches.push(vec![[x0, y + seam * 1.2], [x1, y + seam * 1.2]]);
    }
    if planks > 0 {
        prims.push(Prim::line(grains, seam * 0.45, false).into_detail(-0.22));
    }
    if !catches.is_empty() {
        prims.push(Prim::line(catches, seam * 0.7, false).into_detail(0.0).colored(crate::model::Color([255, 226, 180, 70])));
    }
    if !seams.is_empty() {
        prims.push(Prim::line(seams, seam, false).into_detail(-0.72));
    }
    prims
}

/// Cylinder from slightly above; see `Shape::Cylinder`. `taper` scales the bottom radius.
fn cylinder(rx: f32, ry: f32, h: f32, ridges: u32, taper: f32, open: bool) -> Vec<Prim> {
    let tp = if taper.is_finite() { taper.clamp(0.05, 4.0) } else { 1.0 };
    let (yt, yb) = (-h / 2.0, h / 2.0);
    let (bx, by) = (rx * tp, ry * tp);
    let mut body = vec![[-rx, yt]];
    body.extend((0..=32).map(|i| {
        let a = PI - PI * i as f32 / 32.0;
        [bx * a.cos(), yb + by * a.sin()]
    }));
    body.push([rx, yt]);
    let front_rim = |dy: f32| -> Vec<P> { (0..=32).map(|i| { let a = PI * i as f32 / 32.0; [rx * a.cos(), yt + dy + ry * a.sin()] }).collect() };
    if open {
        body.extend(front_rim(0.0).into_iter().skip(1));
    }
    let mut prims = vec![face(body, -0.22, 0.3)];
    if ridges > 0 {
        let lines: Vec<Vec<P>> = (1..ridges)
            .map(|i| {
                let a = PI * i as f32 / ridges as f32;
                vec![[rx * a.cos(), yt + ry * a.sin()], [bx * a.cos(), yb + by * a.sin()]]
            })
            .collect();
        // reeding: a dark groove and a light catch line per ridge, so it reads at icon size
        let lw = (rx * 0.014).max(0.7);
        let catches: Vec<Vec<P>> = (1..ridges)
            .map(|i| {
                let a = PI * (i as f32 + 0.38) / ridges as f32;
                vec![[rx * a.cos(), yt + ry * a.sin()], [bx * a.cos(), yb + by * a.sin()]]
            })
            .collect();
        prims.push(Prim::line(lines, lw, false).into_detail(-0.6));
        prims.push(Prim::line(catches, lw * 0.8, false).into_detail(0.0).colored(crate::model::Color([255, 246, 210, 110])));
    }
    if open {
        // the lip: a bright band just under the front rim
        let lip = (ry * 0.35).max(1.0);
        let mut band = front_rim(0.0);
        band.extend(front_rim(lip).into_iter().rev());
        prims.push(face(band, 0.22, 0.1));
    } else {
        prims.push(face(ellipse(0.0, yt, rx, ry), 0.16, 0.12));
    }
    prims
}

// ---------------------------------------------------------------- flask

/// Resolved flask proportions (see `Shape::Flask`); origin at the bulb center.
pub struct FlaskDims {
    pub r: f32,
    pub ry: f32,
    pub neck: f32,
    pub neck_h: f32,
    pub lip: f32,
    pub wall: f32,
}

impl FlaskDims {
    pub fn new(r: f32, squash: f32, neck_w: Option<f32>, neck_h: Option<f32>, lip: Option<f32>, wall: Option<f32>) -> Self {
        let r = r.abs().max(1.0);
        let sq = if squash.is_finite() { squash.clamp(0.4, 1.6) } else { 0.86 };
        FlaskDims {
            r,
            ry: r * sq,
            neck: neck_w.unwrap_or(r * 0.62).clamp(r * 0.1, r * 1.6) / 2.0,
            neck_h: neck_h.unwrap_or(r * 0.42).max(0.0),
            lip: lip.unwrap_or(r * 0.11).max(0.0),
            wall: wall.unwrap_or(r * 0.06).clamp(0.0, r * 0.4),
        }
    }
    /// y of the mouth (top of the neck).
    pub fn top(&self) -> f32 {
        -self.ry - self.neck_h
    }
    /// Outer half-width at height y (bulb and neck joined by a smooth fillet).
    pub fn half_width(&self, y: f32) -> f32 {
        let bulb = self.r * (1.0 - (y / self.ry).powi(2)).max(0.0).sqrt();
        if y > 0.0 {
            return bulb;
        }
        // polynomial smooth max: the neck flows into the shoulder instead of meeting it at a corner
        let k = self.r * 0.38;
        let hh = (k - (bulb - self.neck).abs()).max(0.0) / k;
        bulb.max(self.neck) + hh * hh * k * 0.25
    }
    /// Outline, clockwise from the mouth's left corner, inset by `inset`.
    fn outline(&self, inset: f32) -> Vec<P> {
        let top = self.top() + inset * 0.5;
        let mut right: Vec<P> = vec![];
        for i in 0..=56 {
            let y = top + (0.0 - top) * i as f32 / 56.0;
            right.push([(self.half_width(y) - inset).max(0.5), y]);
        }
        for i in 1..=28 {
            let a = PI * 0.5 * i as f32 / 28.0;
            right.push([((self.r - inset) * a.cos()).max(0.0), (self.ry - inset) * a.sin()]);
        }
        let mut pts = right.clone();
        pts.extend(right.iter().rev().skip(1).map(|p| [-p[0], p[1]]));
        pts
    }
}

fn flask(f: &FlaskDims, level: f32, part: &str) -> Vec<Prim> {
    let top = f.top();
    match part {
        "lip" => {
            let (w, h) = ((f.neck + f.lip * 1.25) * 2.0, f.lip * 1.9);
            let mut p = Prim::fill(vec![oriented(rect_poly(w, h, h * 0.5, 0.0).iter().map(|q| [q[0], q[1] + top + f.lip * 0.35]).collect(), true)]);
            p.grad = 0.2;
            vec![p]
        }
        "cork" => {
            // seated: the bottom half sits inside the neck, the top stands above the lip
            let rx = (f.neck - f.wall * 0.7).max(1.0);
            let (y0, y1) = (top - f.r * 0.34, top + f.neck_h * 0.6);
            let mut prims = cylinder(rx * 1.06, rx * 0.3, y1 - y0, 0, 0.9, false);
            for pr in prims.iter_mut() {
                for c in pr.contours.iter_mut() {
                    for q in c.iter_mut() {
                        q[1] += (y0 + y1) * 0.5;
                    }
                }
            }
            prims
        }
        "shine" => {
            // curved window reflection inside the upper-left of the bulb, fattest in the middle
            let n = 28;
            let (a0, a1) = (PI * 0.98, PI * 1.36);
            let (o, w) = (f.wall + f.r * 0.1, f.r * 0.13);
            let at = |a: f32, d: f32| -> P { [(f.r - d) * a.cos(), (f.ry - d * f.ry / f.r) * a.sin()] };
            let mut pts: Vec<P> = (0..=n).map(|i| at(a0 + (a1 - a0) * i as f32 / n as f32, o)).collect();
            pts.extend((0..=n).rev().map(|i| {
                let t = i as f32 / n as f32;
                at(a0 + (a1 - a0) * t, o + w * (PI * t).sin().powf(0.8))
            }));
            let spot = ellipse(-f.r * 0.36, -f.ry * 0.66, f.r * 0.045, f.r * 0.045);
            vec![Prim::fill(vec![oriented(pts, true), oriented(spot, true)])]
        }
        "liquid" | "surface" => {
            let lv = if level.is_finite() { level.clamp(0.02, 0.98) } else { 0.62 };
            let yl = f.ry - lv * 2.0 * f.ry;
            let hw = (f.half_width(yl) - f.wall).max(1.0);
            let ery = hw * 0.17;
            if part == "surface" {
                return vec![Prim::fill(vec![oriented(ellipse(0.0, yl, hw, ery), true)])];
            }
            // inside of the glass below the surface, capped by the far half of the surface ellipse
            let inside = f.outline(f.wall);
            let mut right: Vec<P> = inside.iter().filter(|p| p[0] >= 0.0 && p[1] > yl).copied().collect();
            right.sort_by(|a, b| a[1].partial_cmp(&b[1]).unwrap());
            let mut pts: Vec<P> = vec![];
            pts.extend((0..=24).map(|i| {
                let a = PI + PI * i as f32 / 24.0;
                [hw * a.cos(), yl + ery * a.sin()]
            }));
            pts.extend(right.iter().copied());
            pts.extend(right.iter().rev().map(|p| [-p[0], p[1]]));
            vec![Prim::fill(vec![oriented(pts, true)])]
        }
        _ => {
            let mut glass = Prim::fill(vec![oriented(f.outline(0.0), true)]);
            glass.grad = 0.1;
            // the thick glass floor: a bright arc just inside the bottom
            let fy = f.ry * 0.8;
            let fw = f.half_width(fy) * 0.82;
            let floor: Vec<P> = (0..=24).map(|i| {
                let a = PI * 0.08 + PI * 0.84 * i as f32 / 24.0;
                [fw * a.cos(), fy + fw * 0.16 * a.sin()]
            }).collect();
            let lw = (f.r * 0.035).max(0.8);
            vec![glass, Prim::line(vec![floor], lw, false).into_detail(0.0).colored(crate::model::Color([255, 255, 255, 120]))]
        }
    }
}

// ---------------------------------------------------------------- crown

fn quad(a: P, c: P, b: P, n: usize) -> Vec<P> {
    (0..=n).map(|i| {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        [u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0], u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1]]
    }).collect()
}

#[allow(clippy::too_many_arguments)]
fn crown(w: f32, h: f32, points: u32, tip: f32, band: f32, curve: f32, dip: f32, part: &str) -> Vec<Prim> {
    let n = points.clamp(1, 9) as usize;
    let (w, h) = (w.abs().max(2.0), h.abs().max(2.0));
    let band = band.clamp(0.0, h * 0.6);
    let (yt, yb) = (-h / 2.0, h / 2.0);
    let lift = |x: f32| -> f32 { -curve * h * (x / (w * 0.5)).powi(2) };
    let bw = w * 0.88;
    let base_y = yb - band; // top edge of the band at x = 0
    let span = w * 0.46;
    let peaks: Vec<P> = (0..n).map(|i| {
        let x = if n == 1 { 0.0 } else { -span + 2.0 * span * i as f32 / (n - 1) as f32 };
        [x, yt + tip + h * 0.12 * (x / span).abs().powi(2)]
    }).collect();
    let mut out = vec![];
    // ---- body: peaks joined by concave sweeps, sides narrowing to the band
    if part == "body" || part == "all" {
        let body_h = base_y - yt;
        let valley = yt + tip + body_h * dip.clamp(0.05, 0.95);
        let wb = bw * 0.47;
        let bl = [-wb, base_y + lift(-wb) + band * 0.35];
        let br = [wb, base_y + lift(wb) + band * 0.35];
        let mut pts = vec![bl];
        let first = peaks[0];
        pts.extend(quad(bl, [first[0] + (bl[0] - first[0]) * 0.1, lerp(bl, first, 0.55)[1]], first, 14).into_iter().skip(1));
        for i in 0..n.saturating_sub(1) {
            let (a, b) = (peaks[i], peaks[i + 1]);
            // V-shaped valley with slightly concave flanks: crisp triangular points that read
            // at 64 px (a U-shaped sweep turns the points into thin spikes)
            let v = [(a[0] + b[0]) * 0.5, valley];
            let sag = |p: P, q: P| -> P {
                let m = lerp(p, q, 0.5);
                let d = sub(q, p);
                let nrm = norm([d[1], -d[0]]);
                // bow toward the inside of the crown (downward)
                let nrm = if nrm[1] < 0.0 { mul(nrm, -1.0) } else { nrm };
                add(m, mul(nrm, len(d) * 0.05))
            };
            pts.extend(quad(a, sag(a, v), v, 12).into_iter().skip(1));
            pts.extend(quad(v, sag(v, b), b, 12).into_iter().skip(1));
        }
        let last = peaks[n - 1];
        pts.extend(quad(last, [last[0] + (br[0] - last[0]) * 0.1, lerp(last, br, 0.45)[1]], br, 14).into_iter().skip(1));
        // bottom edge follows the band's curve
        pts.extend((1..16).map(|i| {
            let x = wb - 2.0 * wb * i as f32 / 16.0;
            [x, base_y + lift(x) + band * 0.35]
        }));
        let mut p = Prim::fill(vec![oriented(pts, true)]);
        p.grad = 0.12;
        out.push(p);
    }
    if (part == "tips" || part == "all") && tip > 0.0 {
        out.push(Prim::fill(peaks.iter().map(|q| oriented(ellipse(q[0], q[1] - tip * 0.55, tip, tip), true)).collect()));
    }
    // ---- band: a curved bar with rounded ends
    if (part == "band" || part == "all") && band > 0.0 {
        let centre: Vec<P> = (0..=24).map(|i| {
            let x = -bw * 0.5 + band * 0.5 + (bw - band) * i as f32 / 24.0;
            [x, base_y + band * 0.5 + lift(x)]
        }).collect();
        let widths = vec![band; centre.len()];
        let mut p = Prim::fill(vec![oriented(ribbon(&centre, &widths, true), true)]);
        p.grad = 0.18;
        out.push(p);
    }
    out
}

// ---------------------------------------------------------------- curl

#[allow(clippy::too_many_arguments)]
fn curl_shape(h: f32, bend: f32, wave: f32, curl: f32, start_curl: f32, width: f32, taper: f32, ball_start: f32, ball_end: f32) -> Vec<Prim> {
    let h = h.abs().max(2.0);
    let width = width.abs().max(0.5);
    let wave = if wave.is_finite() { wave.clamp(0.25, 6.0) } else { 1.0 };
    let bend = if bend.is_finite() { bend.clamp(-2.0, 2.0) } else { 0.25 };
    let taper = if taper.is_finite() { taper.clamp(0.05, 1.0) } else { 0.55 };
    let mut centre: Vec<P> = (0..=40).map(|i| {
        let t = i as f32 / 40.0;
        [0.5 * bend * h * (wave * PI * t).sin(), -h / 2.0 + h * t]
    }).collect();
    let heading = |a: P, b: P| (b[1] - a[1]).atan2(b[0] - a[0]);
    let vr = h * 0.13;
    let volute = |from: P, head: f32, turns: f32| -> Vec<P> {
        let turns = turns.clamp(-3.0, 3.0);
        spiral_path(from, head, &[(turns * TAU, vr, vr * 0.22)]).0
    };
    if curl.abs() > 0.01 {
        let n = centre.len();
        let v = volute(centre[n - 1], heading(centre[n - 2], centre[n - 1]), curl);
        centre.extend(v.into_iter().skip(1));
    }
    if start_curl.abs() > 0.01 {
        let v = volute(centre[0], heading(centre[1], centre[0]), start_curl);
        let mut pre: Vec<P> = v.into_iter().skip(1).collect();
        pre.reverse();
        pre.extend(centre);
        centre = pre;
    }
    let (acc, total) = polyline_lengths(&centre);
    let widths: Vec<f32> = acc.iter().map(|s| {
        let u = if total > 0.0 { (s / total).clamp(0.0, 1.0) } else { 0.5 };
        width * (taper + (1.0 - taper) * (PI * u).sin().powf(0.7))
    }).collect();
    let mut contours = vec![oriented(ribbon(&centre, &widths, true), true)];
    if ball_start > 0.0 {
        let p = centre[0];
        contours.push(oriented(ellipse(p[0], p[1], ball_start, ball_start), true));
    }
    if ball_end > 0.0 {
        let p = *centre.last().unwrap();
        contours.push(oriented(ellipse(p[0], p[1], ball_end, ball_end), true));
    }
    vec![Prim::fill(contours)]
}

/// S-swirl ribbon; see `Shape::Streak`.
fn streak(w: f32, h: f32, turns: f32, width: f32, seed: u32) -> Vec<Prim> {
    let phase = (hash01(seed.wrapping_mul(2654435761)) - 0.5) * 0.8;
    let n = 48;
    let pts: Vec<[f32; 3]> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            // wider swing in the middle, a little wobble so it reads hand-drawn
            let env = 0.35 + 0.65 * (PI * t).sin();
            let wob = noise1(t * 6.0, seed) * 0.08;
            let x = 0.5 * w * env * (turns * PI * t + phase).sin() + wob * w;
            let y = h * 0.5 - h * t;
            [x, y, (PI * t).sin().powf(0.7).max(0.05)]
        })
        .collect();
    vec![Prim::fill(vec![stroke_ribbon(&pts, width.max(0.5), 0.15, 0.25, true)])]
}
