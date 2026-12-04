//! Clip Studio-style fill and gradient tools.
//!
//! **Fill** ([`fill_region`], [`Project::fill`]) floods the area around a point on a rendered
//! reference image (the target layer, every layer, or a chosen reference layer) and stores the
//! result as an ordinary, editable vector item: the region is traced into contours (marching
//! squares + Douglas–Peucker) and saved as an even-odd [`Shape::Svg`] path. That keeps it vector
//! (crisp at any zoom and export scale, recolourable, re-styleable, takes effects and materials)
//! and keeps `.osl` files small, where a raster item would freeze the fill at one resolution and
//! bloat the file with pixels.
//!
//! The flood itself works like a paint app's bucket:
//! - `tolerance`: how far a pixel's colour may be from the clicked one and still count as inside;
//! - `gap`: close gaps in line art up to N px: the line mask is dilated by N/2 before flooding,
//!   then the fill grows back by the same amount under the lines (but not through the gap);
//! - `expand` (area scaling): grow (or, negative, shrink) the result by N px so it tucks under the
//!   anti-aliased edge of the lines and leaves no halo;
//! - `leftovers`: fill unfilled specks up to N px² that the flood skipped (stray AA pixels, dots).
//!
//! **Gradient** ([`Project::gradient`]) turns a drag into a linear or radial [`Paint`]: on the
//! selected item's fill, or on a full-canvas rect in a new clipping layer above a layer.

use crate::model::*;
use crate::ops::NodeRef;
use crate::render;
use std::collections::HashMap;

type R<T> = Result<T, String>;

/// Which pixels the fill looks at to find the region's edges.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Refer {
    /// Only the layer the fill goes on.
    #[default]
    Layer,
    /// Everything visible on the sprite (all layers composited).
    All,
    /// Another layer (by id): line art on its own layer, colour on the layer below.
    Reference(String),
}

impl Refer {
    /// `"layer"`, `"all"`, or a layer id.
    pub fn parse(s: &str) -> Refer {
        match s {
            "" | "layer" | "this" | "current" => Refer::Layer,
            "all" | "all_layers" | "sprite" => Refer::All,
            id => Refer::Reference(id.to_string()),
        }
    }
}

/// Fill settings. Distances are in sprite pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct FillParams {
    /// 0..1: maximum per-channel difference from the clicked colour (0 = exact colour only).
    pub tolerance: f32,
    /// Close gaps in the line art up to this many px wide (0 = off).
    pub gap: f32,
    /// Area scaling: grow (+) or shrink (−) the filled area by this many px.
    pub expand: f32,
    /// Fill leftover specks up to this area (px²) inside / along the fill (0 = off).
    pub leftovers: f32,
    pub refer: Refer,
    /// Resolution the reference is rendered at (sprite px → mask px). None = auto (~512 px).
    pub scale: Option<f32>,
}

impl Default for FillParams {
    fn default() -> Self {
        FillParams { tolerance: 0.1, gap: 0.0, expand: 1.0, leftovers: 12.0, refer: Refer::Layer, scale: None }
    }
}

/// A binary mask at `scale` × the sprite resolution.
#[derive(Clone, Debug)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub scale: f32,
    pub data: Vec<bool>,
}

impl Mask {
    pub fn get(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h && self.data[y as usize * self.w + x as usize]
    }
    /// Is the sprite-space point inside the mask?
    pub fn contains(&self, p: [f32; 2]) -> bool {
        self.get((p[0] * self.scale).floor() as i64, (p[1] * self.scale).floor() as i64)
    }
    pub fn count(&self) -> usize {
        self.data.iter().filter(|b| **b).count()
    }
}

fn auto_scale(s: &Sprite) -> f32 {
    let m = s.width.max(s.height).max(1) as f32;
    (512.0 / m).clamp(1.0, 4.0).floor()
}

/// The image the fill looks at, premultiplied RGBA at `scale`.
fn reference(s: &Sprite, layer: &str, refer: &Refer, scale: f32) -> R<tiny_skia::Pixmap> {
    let (w, h) = render::canvas_size(s, scale);
    let find = |id: &str| s.layers.iter().find(|l| l.id == id).ok_or_else(|| format!("no layer '{id}' in sprite '{}'", s.id));
    Ok(match refer {
        Refer::All => render::render_sprite(s, scale),
        Refer::Layer => render::render_layer_lit(find(layer)?, w, h, scale, s.light.as_ref()),
        Refer::Reference(id) => render::render_layer_lit(find(id)?, w, h, scale, s.light.as_ref()),
    })
}

/// Work out the region a click at `point` (sprite px) on `layer` fills.
pub fn fill_region(s: &Sprite, layer: &str, point: [f32; 2], fp: &FillParams) -> R<Mask> {
    let scale = fp.scale.unwrap_or_else(|| auto_scale(s)).clamp(0.25, 8.0);
    let pm = reference(s, layer, &fp.refer, scale)?;
    Ok(region_from_pixels(pm.data(), pm.width() as usize, pm.height() as usize, scale, point, fp))
}

/// The flood on raw premultiplied RGBA pixels (exposed for tests and other raster sources).
pub fn region_from_pixels(px: &[u8], w: usize, h: usize, scale: f32, point: [f32; 2], fp: &FillParams) -> Mask {
    let n = w * h;
    let empty = Mask { w, h, scale, data: vec![false; n] };
    let (sx, sy) = ((point[0] * scale).floor() as i64, (point[1] * scale).floor() as i64);
    if sx < 0 || sy < 0 || sx as usize >= w || sy as usize >= h {
        return empty;
    }
    let seed = sy as usize * w + sx as usize;
    let sc = &px[seed * 4..seed * 4 + 4];
    let tol = (fp.tolerance.clamp(0.0, 1.0) * 255.0).round() as i32;
    // boundary: pixels that differ from the clicked colour by more than the tolerance
    let line: Vec<bool> = (0..n)
        .map(|i| (0..4).map(|c| (px[i * 4 + c] as i32 - sc[c] as i32).abs()).max().unwrap() > tol)
        .collect();

    // a gap of N px closes when both sides grow by N/2 (+ half a pixel so N itself closes)
    let r = if fp.gap > 0.0 { fp.gap * scale / 2.0 + 0.5 } else { 0.0 };
    let mut fill = if r >= 0.5 {
        // close gaps: thicken the lines by r, flood, then grow back under the thickening
        let d2 = edt_sq(&line, w, h);
        let blocked: Vec<bool> = d2.iter().map(|d| *d <= r * r).collect();
        if blocked[seed] {
            flood(&line, w, h, seed)
        } else {
            let core = flood(&blocked, w, h, seed);
            grow_within(&core, &line, w, h, r.ceil() as usize + 1)
        }
    } else {
        flood(&line, w, h, seed)
    };

    // fill leftovers: small unfilled specks enclosed by the fill or caught between fill and lines
    let speck = fp.leftovers.max(0.0) * scale * scale;
    if speck >= 1.0 {
        let not_fill: Vec<bool> = fill.iter().map(|f| !f).collect();
        fill_small_components(&mut fill, &not_fill, w, h, speck as usize, false);
        let gaps: Vec<bool> = (0..n).map(|i| !fill[i] && !line[i]).collect();
        fill_small_components(&mut fill, &gaps, w, h, speck as usize, true);
    }

    // area scaling
    let e = fp.expand * scale;
    if e.abs() >= 0.25 {
        if e > 0.0 {
            let d2 = edt_sq(&fill, w, h);
            fill = d2.iter().map(|d| *d <= e * e).collect();
        } else {
            let outside: Vec<bool> = fill.iter().map(|f| !f).collect();
            let d2 = edt_sq(&outside, w, h);
            fill = d2.iter().map(|d| *d > e * e).collect();
        }
    }
    Mask { w, h, scale, data: fill }
}

/// 4-connected flood from `seed` through pixels where `wall` is false.
fn flood(wall: &[bool], w: usize, h: usize, seed: usize) -> Vec<bool> {
    let mut out = vec![false; w * h];
    if wall[seed] {
        return out;
    }
    let mut stack = vec![seed];
    out[seed] = true;
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        let mut push = |j: usize| {
            if !out[j] && !wall[j] {
                out[j] = true;
                stack.push(j);
            }
        };
        if x > 0 {
            push(i - 1);
        }
        if x + 1 < w {
            push(i + 1);
        }
        if y > 0 {
            push(i - w);
        }
        if y + 1 < h {
            push(i + w);
        }
    }
    out
}

/// Grow `core` up to `steps` px (8-connected) into pixels that aren't `wall`.
fn grow_within(core: &[bool], wall: &[bool], w: usize, h: usize, steps: usize) -> Vec<bool> {
    let mut out = core.to_vec();
    let mut front: Vec<usize> = (0..w * h).filter(|i| core[*i]).collect();
    for _ in 0..steps {
        let mut next = vec![];
        for &i in &front {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if !out[j] && !wall[j] {
                    out[j] = true;
                    next.push(j);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        front = next;
    }
    out
}

/// Add to `fill` every 4-connected component of `set` with at most `max_area` pixels that
/// doesn't touch the image border (and, with `touch_fill`, borders the fill).
fn fill_small_components(fill: &mut [bool], set: &[bool], w: usize, h: usize, max_area: usize, touch_fill: bool) {
    let mut seen = vec![false; w * h];
    let mut comp = vec![];
    for start in 0..w * h {
        if !set[start] || seen[start] {
            continue;
        }
        comp.clear();
        let (mut border, mut touches) = (false, false);
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            comp.push(i);
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                border = true;
            }
            let nb = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
            for j in nb.into_iter().flatten() {
                if set[j] {
                    if !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                } else if fill[j] {
                    touches = true;
                }
            }
        }
        if !border && comp.len() <= max_area && (!touch_fill || touches) {
            for &i in &comp {
                fill[i] = true;
            }
        }
    }
}

/// Exact squared Euclidean distance from every pixel to the nearest `src` pixel
/// (Felzenszwalb–Huttenlocher, two separable 1-D passes).
pub fn edt_sq(src: &[bool], w: usize, h: usize) -> Vec<f32> {
    const INF: f32 = 1e20;
    let mut g: Vec<f32> = src.iter().map(|b| if *b { 0.0 } else { INF }).collect();
    let mut f = vec![0f32; w.max(h)];
    let mut d = vec![0f32; w.max(h)];
    let mut v = vec![0usize; w.max(h)];
    let mut z = vec![0f32; w.max(h) + 1];
    for x in 0..w {
        for y in 0..h {
            f[y] = g[y * w + x];
        }
        dt1d(&f[..h], &mut d[..h], &mut v, &mut z);
        for y in 0..h {
            g[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        f[..w].copy_from_slice(&g[y * w..y * w + w]);
        dt1d(&f[..w], &mut d[..w], &mut v, &mut z);
        g[y * w..y * w + w].copy_from_slice(&d[..w]);
    }
    g
}

fn dt1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        let parab = |p: usize| ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * q as f32 - 2.0 * p as f32);
        let mut s = parab(v[k]);
        // z[0] = -inf, so this never steps below k = 0
        while s <= z[k] {
            k -= 1;
            s = parab(v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f32::INFINITY;
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        let dq = q as f32 - p as f32;
        *out = dq * dq + f[p];
    }
}

// ---------------------------------------------------------------- contour tracing

/// Trace a mask into closed contours in sprite coordinates: marching squares on a lightly
/// smoothed copy of the mask (so pixel staircases become clean diagonals and curves), then
/// Douglas–Peucker simplification to `tolerance` sprite px. Outer edges and holes both come out
/// as contours; draw them with the even-odd rule.
pub fn trace(m: &Mask, tolerance: f32) -> Vec<Vec<[f32; 2]>> {
    let (w, h) = (m.w, m.h);
    if w == 0 || h == 0 {
        return vec![];
    }
    // padded sample grid: sample (gx, gy) = pixel (gx-1, gy-1), zero border so every contour closes
    let (gw, gh) = (w + 2, h + 2);
    let raw = |x: i64, y: i64| if m.get(x, y) { 1.0f32 } else { 0.0 };
    let mut tmp = vec![0f32; gw * gh];
    let mut field = vec![0f32; gw * gh];
    for gy in 0..gh {
        for gx in 0..gw {
            let (x, y) = (gx as i64 - 1, gy as i64 - 1);
            tmp[gy * gw + gx] = (raw(x - 1, y) + 2.0 * raw(x, y) + raw(x + 1, y)) / 4.0;
        }
    }
    for gy in 0..gh {
        for gx in 0..gw {
            let at = |yy: i64| if yy < 0 || yy >= gh as i64 { 0.0 } else { tmp[yy as usize * gw + gx] };
            let y = gy as i64;
            field[gy * gw + gx] = (at(y - 1) + 2.0 * at(y) + at(y + 1)) / 4.0;
        }
    }
    let iso = 0.5f32;
    let val = |gx: usize, gy: usize| field[gy * gw + gx];
    let inside = |gx: usize, gy: usize| val(gx, gy) > iso;
    // edge ids: horizontal edge from (gx,gy) to (gx+1,gy) = 2k, vertical (gx,gy)→(gx,gy+1) = 2k+1
    let hid = |gx: usize, gy: usize| (gy * gw + gx) * 2;
    let vid = |gx: usize, gy: usize| (gy * gw + gx) * 2 + 1;
    let mut links: HashMap<usize, [usize; 2]> = HashMap::new();
    let mut link = |a: usize, b: usize| {
        for (x, y) in [(a, b), (b, a)] {
            let e = links.entry(x).or_insert([usize::MAX; 2]);
            if e[0] == usize::MAX {
                e[0] = y;
            } else {
                e[1] = y;
            }
        }
    };
    for cy in 0..gh - 1 {
        for cx in 0..gw - 1 {
            let case = (inside(cx, cy) as u8) << 3 | (inside(cx + 1, cy) as u8) << 2 | (inside(cx + 1, cy + 1) as u8) << 1 | inside(cx, cy + 1) as u8;
            if case == 0 || case == 15 {
                continue;
            }
            let (t, b, l, r) = (hid(cx, cy), hid(cx, cy + 1), vid(cx, cy), vid(cx + 1, cy));
            let center_in = || (val(cx, cy) + val(cx + 1, cy) + val(cx + 1, cy + 1) + val(cx, cy + 1)) / 4.0 > iso;
            match case {
                1 | 14 => link(l, b),
                2 | 13 => link(b, r),
                3 | 12 => link(l, r),
                4 | 11 => link(t, r),
                6 | 9 => link(t, b),
                7 | 8 => link(l, t),
                5 => {
                    if center_in() {
                        link(l, t);
                        link(b, r);
                    } else {
                        link(t, r);
                        link(l, b);
                    }
                }
                10 => {
                    if center_in() {
                        link(t, r);
                        link(l, b);
                    } else {
                        link(l, t);
                        link(b, r);
                    }
                }
                _ => {}
            }
        }
    }
    let point = |e: usize| -> [f32; 2] {
        let k = e / 2;
        let (gx, gy) = (k % gw, k / gw);
        let a = val(gx, gy);
        let (b, dx, dy) = if e.is_multiple_of(2) { (val(gx + 1, gy), 1.0, 0.0) } else { (val(gx, gy + 1), 0.0, 1.0) };
        let t = if (b - a).abs() > 1e-6 { ((iso - a) / (b - a)).clamp(0.0, 1.0) } else { 0.5 };
        // sample (gx, gy) sits at the centre of pixel (gx-1, gy-1)
        [(gx as f32 - 0.5 + t * dx) / m.scale, (gy as f32 - 0.5 + t * dy) / m.scale]
    };
    let mut keys: Vec<usize> = links.keys().copied().collect();
    keys.sort_unstable();
    let mut visited: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut out = vec![];
    for start in keys {
        if visited.contains(&start) {
            continue;
        }
        let mut loop_pts = vec![];
        let (mut prev, mut cur) = (usize::MAX, start);
        loop {
            visited.insert(cur);
            loop_pts.push(point(cur));
            let nb = links[&cur];
            let next = if nb[0] != prev && nb[0] != usize::MAX { nb[0] } else { nb[1] };
            if next == usize::MAX || next == start || visited.contains(&next) {
                break;
            }
            prev = cur;
            cur = next;
        }
        let simplified = simplify_closed(&loop_pts, tolerance);
        if simplified.len() >= 3 && poly_area(&simplified).abs() * m.scale * m.scale >= 1.0 {
            out.push(simplified);
        }
    }
    out
}

fn poly_area(p: &[[f32; 2]]) -> f32 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (u, v) = (p[i], p[(i + 1) % p.len()]);
        a += u[0] * v[1] - v[0] * u[1];
    }
    a / 2.0
}

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2)).sqrt()
}

fn rdp(pts: &[[f32; 2]], eps: f32, out: &mut Vec<[f32; 2]>) {
    // appends every point except the last
    if pts.len() < 3 {
        out.push(pts[0]);
        return;
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (mut best, mut idx) = (0.0, 0);
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = seg_dist(*p, a, b);
        if d > best {
            best = d;
            idx = i;
        }
    }
    if best > eps {
        rdp(&pts[..=idx], eps, out);
        rdp(&pts[idx..], eps, out);
    } else {
        out.push(a);
    }
}

/// Douglas–Peucker on a closed loop: split at the point farthest from the first one.
pub fn simplify_closed(pts: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if pts.len() < 4 || eps <= 0.0 {
        return pts.to_vec();
    }
    let p0 = pts[0];
    let far = (1..pts.len())
        .max_by(|a, b| {
            let da = (pts[*a][0] - p0[0]).powi(2) + (pts[*a][1] - p0[1]).powi(2);
            let db = (pts[*b][0] - p0[0]).powi(2) + (pts[*b][1] - p0[1]).powi(2);
            da.total_cmp(&db)
        })
        .unwrap();
    let mut out = vec![];
    rdp(&pts[..=far], eps, &mut out);
    let mut tail: Vec<[f32; 2]> = pts[far..].to_vec();
    tail.push(p0);
    rdp(&tail, eps, &mut out);
    out
}

fn fmt_num(v: f32) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// SVG path data (`M … L … Z` per contour) for [`Shape::Svg`] with `even_odd`.
pub fn contours_to_svg(cs: &[Vec<[f32; 2]>]) -> String {
    let mut d = String::new();
    for c in cs {
        for (i, p) in c.iter().enumerate() {
            d.push(if i == 0 { 'M' } else { 'L' });
            d.push_str(&fmt_num(p[0]));
            d.push(' ');
            d.push_str(&fmt_num(p[1]));
        }
        d.push('Z');
    }
    d
}

/// The vector shape for a fill mask (None if it's empty).
pub fn mask_shape(m: &Mask) -> Option<Shape> {
    let cs = trace(m, 0.35 / m.scale.max(1.0));
    if cs.is_empty() {
        return None;
    }
    Some(Shape::Svg { d: contours_to_svg(&cs), center: false, even_odd: true, scale: 1.0 })
}

/// What a fill did.
#[derive(Clone, Debug)]
pub struct FillResult {
    pub item: String,
    /// Filled area in sprite px².
    pub area: f32,
    pub contours: usize,
    /// Bounds [x0, y0, x1, y1] in sprite px.
    pub bounds: [f32; 4],
}

// ---------------------------------------------------------------- gradients

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
}

impl GradientKind {
    pub fn parse(s: &str) -> Option<GradientKind> {
        match s {
            "linear" => Some(GradientKind::Linear),
            "radial" => Some(GradientKind::Radial),
            _ => None,
        }
    }
}

/// A gradient paint from a drag `from` → `to` (both in the coordinates the paint is used in).
/// Radial: centred on `from`, reaching `to`.
pub fn gradient_paint(kind: GradientKind, from: [f32; 2], to: [f32; 2], stops: Vec<(f32, Color)>) -> Paint {
    match kind {
        GradientKind::Linear => Paint::Linear { linear: LinearGradient { from, to, stops } },
        GradientKind::Radial => {
            let radius = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt().max(0.5);
            Paint::Radial { radial: RadialGradient { center: from, radius, stops } }
        }
    }
}

/// Evenly spaced stops through `colors`.
pub fn even_stops(colors: &[Color]) -> Vec<(f32, Color)> {
    match colors.len() {
        0 => vec![(0.0, Color::WHITE), (1.0, Color::BLACK)],
        1 => vec![(0.0, colors[0]), (1.0, colors[0].with_alpha(0.0))],
        n => colors.iter().enumerate().map(|(i, c)| (i as f32 / (n - 1) as f32, *c)).collect(),
    }
}

impl Project {
    /// Bucket fill: flood the region around `point` (sprite px) and add it as a vector item on
    /// `layer`, painted with `paint`. The item goes directly above whatever filled item on that
    /// layer is under the click (a previous fill, a base shape), or at the bottom of the layer, so
    /// it stays under line art drawn on the same layer.
    pub fn fill(&mut self, layer: &str, point: [f32; 2], paint: Paint, fp: &FillParams) -> R<FillResult> {
        let (si, li) = match self.locate(layer) {
            Some(NodeRef::Layer(s, l)) => (s, l),
            Some(NodeRef::Sprite(s)) => match self.sprites[s].layers.len() {
                0 => return Err(format!("sprite '{layer}' has no layers")),
                n => (s, n - 1),
            },
            _ => return Err(format!("no layer '{layer}'")),
        };
        let sprite = &self.sprites[si];
        if point[0] < 0.0 || point[1] < 0.0 || point[0] >= sprite.width as f32 || point[1] >= sprite.height as f32 {
            return Err(format!("point {point:?} is outside the {}×{} sprite", sprite.width, sprite.height));
        }
        let layer_id = sprite.layers[li].id.clone();
        let m = fill_region(sprite, &layer_id, point, fp)?;
        let filled = m.count();
        if filled == 0 {
            return Err("nothing to fill there".into());
        }
        let shape = mask_shape(&m).ok_or("the filled area is too small to trace")?;
        let bounds = crate::geom::bounds(&render::item_prims(&Item {
            id: String::new(),
            name: String::new(),
            visible: true,
            transform: Transform::default(),
            shape: shape.clone(),
            style: Style::default(),
            effects: vec![],
            material: None,
            clip: None,
        }))
        .unwrap_or([0.0; 4]);
        let contours = match &shape {
            Shape::Svg { d, .. } => d.matches('M').count(),
            _ => 0,
        };
        let style = Style { fill: Some(paint), stroke: None, wobble: 0.0, details: false, ..Style::default() };
        let id = self.gen_id("item");
        let item = Item { id: id.clone(), name: "Fill".into(), visible: true, transform: Transform::default(), shape, style, effects: vec![], material: None, clip: None };
        let items = &mut self.sprites[si].layers[li].items;
        let at = items
            .iter()
            .rposition(|it| it.visible && !it.style.erase && it.style.fill.is_some() && render::hit_item(it, point, 0.0))
            .map(|i| i + 1)
            .unwrap_or(0);
        items.insert(at, item);
        Ok(FillResult { item: id, area: filled as f32 / (m.scale * m.scale), contours, bounds })
    }

    /// Gradient from a drag `from` → `to` in sprite px.
    /// - `target` = item: the gradient becomes that item's fill (mapped into its local space).
    /// - `target` = layer: a new clipping layer right above it holds a full-canvas rect with the
    ///   gradient, so it only shows where that layer has pixels.
    /// - `target` = sprite: a new (unclipped) top layer with the full-canvas gradient.
    ///
    /// Returns the id of the item that carries the gradient.
    pub fn gradient(&mut self, target: &str, kind: GradientKind, from: [f32; 2], to: [f32; 2], stops: Vec<(f32, Color)>) -> R<String> {
        match self.locate(target) {
            Some(NodeRef::Item(..)) => {
                let it = self.item_mut(target)?;
                let t = it.transform;
                let (a, b) = (t.inverse_apply(from), t.inverse_apply(to));
                it.style.fill = Some(gradient_paint(kind, a, b, stops));
                Ok(target.to_string())
            }
            Some(NodeRef::Layer(si, li)) => self.gradient_layer(si, Some(li), kind, from, to, stops),
            Some(NodeRef::Sprite(si)) => self.gradient_layer(si, None, kind, from, to, stops),
            None => Err(format!("no item, layer or sprite '{target}'")),
        }
    }

    fn gradient_layer(&mut self, si: usize, above: Option<usize>, kind: GradientKind, from: [f32; 2], to: [f32; 2], stops: Vec<(f32, Color)>) -> R<String> {
        let lid = self.gen_id("layer");
        let iid = self.gen_id("item");
        let s = &mut self.sprites[si];
        let (w, h) = (s.width as f32, s.height as f32);
        let c = [w / 2.0, h / 2.0];
        let local = |p: [f32; 2]| [p[0] - c[0], p[1] - c[1]];
        let item = Item {
            id: iid.clone(),
            name: "Gradient".into(),
            visible: true,
            transform: Transform::at(c[0], c[1]),
            shape: Shape::Rect { w, h, radius: 0.0, chamfer: 0.0 },
            style: Style { fill: Some(gradient_paint(kind, local(from), local(to), stops)), details: false, ..Style::default() },
            effects: vec![],
            material: None,
            clip: None,
        };
        let layer = Layer {
            id: lid,
            name: "Gradient".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: above.is_some(),
            items: vec![item],
            effects: vec![],
            mask: None,
            // a clipping layer stays in the group of the layer it clips
            group: above.and_then(|li| s.layers[li].group.clone()),
        };
        match above {
            Some(li) => s.layers.insert(li + 1, layer),
            None => s.layers.push(layer),
        }
        Ok(iid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite_with(items: Vec<(Shape, Style, Transform)>) -> (Project, String, String) {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 100, 100);
        let lid = p.add_layer(&sid, "lines").unwrap();
        for (sh, st, tr) in items {
            p.add_item(&lid, "", sh, Some(st), tr).unwrap();
        }
        (p, sid, lid)
    }

    fn ring_outline(gap_px: f32) -> (Shape, Style, Transform) {
        // a 4 px black outline circle of radius 30 around (50,50), optionally with an opening of
        // `gap_px` between the (round) ends of the line
        let r = 30.0f32;
        let gap_deg = if gap_px > 0.0 { ((gap_px + 4.0) / r).to_degrees() } else { 0.0 };
        let pts: Vec<[f32; 3]> = (0..=180)
            .map(|i| {
                let a = (gap_deg / 2.0 + i as f32 / 180.0 * (360.0 - gap_deg)).to_radians();
                [a.cos() * r, a.sin() * r, 1.0]
            })
            .collect();
        let shape = Shape::Stroke { points: pts, width: 4.0, taper_start: 0.0, taper_end: 0.0, smooth: false };
        (shape, Style { fill: Some(Paint::Solid(Color::BLACK)), ..Style::default() }, Transform::at(50.0, 50.0))
    }

    fn red() -> Paint {
        Paint::Solid(Color::parse("#ff0000").unwrap())
    }

    fn params(gap: f32) -> FillParams {
        FillParams { gap, scale: Some(1.0), ..FillParams::default() }
    }

    #[test]
    fn fills_inside_a_closed_shape() {
        let (mut p, sid, lid) = sprite_with(vec![ring_outline(0.0)]);
        let r = p.fill(&lid, [50.0, 50.0], red(), &params(0.0)).unwrap();
        // interior disc of radius ~28 (+1 px expand)
        let expect = std::f32::consts::PI * 28.5f32.powi(2);
        assert!((r.area - expect).abs() / expect < 0.12, "area {} vs {}", r.area, expect);
        let s = p.sprite(&sid).unwrap();
        let m = fill_region(s, &lid, [50.0, 50.0], &params(0.0)).unwrap();
        assert!(m.contains([50.0, 50.0]) && m.contains([70.0, 50.0]));
        assert!(!m.contains([5.0, 5.0]) && !m.contains([95.0, 50.0]));
        // the traced item renders red in the middle and nothing in the corner
        let pm = render::render_sprite(s, 1.0);
        let px = |x: u32, y: u32| pm.pixel(x, y).unwrap();
        assert_eq!((px(50, 50).red(), px(50, 50).green(), px(50, 50).alpha()), (255, 0, 255));
        assert_eq!(px(5, 5).alpha(), 0);
        // fill sits under the line art on the same layer
        assert_eq!(s.layers[0].items[0].name, "Fill");
    }

    #[test]
    fn closed_outline_does_not_leak() {
        let (p, sid, lid) = sprite_with(vec![ring_outline(0.0)]);
        let s = p.sprite(&sid).unwrap();
        // clicking outside fills outside only
        let m = fill_region(s, &lid, [3.0, 3.0], &params(0.0)).unwrap();
        assert!(m.contains([95.0, 95.0]));
        assert!(!m.contains([50.0, 50.0]), "leaked into the closed shape");
        // and inside stays inside, with and without gap closing
        for gap in [0.0, 5.0] {
            let m = fill_region(s, &lid, [50.0, 50.0], &params(gap)).unwrap();
            assert!(!m.contains([3.0, 3.0]) && !m.contains([50.0, 90.0]), "leaked out (gap {gap})");
        }
    }

    #[test]
    fn closes_a_3px_gap() {
        let (p, sid, lid) = sprite_with(vec![ring_outline(3.0)]);
        let s = p.sprite(&sid).unwrap();
        // the line really has a ~3 px opening on the right (x = 80)
        let pm = render::render_sprite(s, 1.0);
        let open_px = (40..60).filter(|y| pm.pixel(80, *y).unwrap().alpha() < 128).count();
        assert!((2..=4).contains(&open_px), "opening is {open_px} px");
        // without gap closing the fill escapes through the opening at the right
        let open = fill_region(s, &lid, [50.0, 50.0], &params(0.0)).unwrap();
        assert!(open.contains([3.0, 3.0]), "expected a leak through the gap");
        // with gap = 3 it stays inside and still fills right up to the line
        let closed = fill_region(s, &lid, [50.0, 50.0], &params(3.0)).unwrap();
        assert!(!closed.contains([3.0, 3.0]) && !closed.contains([95.0, 50.0]), "leaked through the gap");
        assert!(closed.contains([50.0, 50.0]) && closed.contains([76.0, 50.0]) && closed.contains([50.0, 23.0]));
        // barely spills past the gap
        let outside: usize = (82..100).flat_map(|x| (40..60).map(move |y| (x, y))).filter(|(x, y)| closed.get(*x, *y)).count();
        assert!(outside < 6, "{outside} px past the gap");
        let area = closed.count() as f32;
        let expect = std::f32::consts::PI * 28.5f32.powi(2);
        assert!((area - expect).abs() / expect < 0.12, "area {area} vs {expect}");
    }

    #[test]
    fn tolerance_leftovers_and_area_scaling() {
        // a white square with a few dark specks inside an outline
        let mut items = vec![(Shape::Rect { w: 60.0, h: 60.0, radius: 0.0, chamfer: 0.0 }, Style::inked("#ffffff", "#000000", 3.0), Transform::at(50.0, 50.0))];
        for (x, y) in [(40.0, 40.0), (60.0, 55.0)] {
            items.push((Shape::Ellipse { rx: 1.0, ry: 1.0 }, Style::filled("#333333"), Transform::at(x, y)));
        }
        let (p, sid, lid) = sprite_with(items);
        let s = p.sprite(&sid).unwrap();
        let base = FillParams { expand: 0.0, leftovers: 0.0, ..params(0.0) };
        let plain = fill_region(s, &lid, [50.0, 50.0], &base).unwrap();
        assert!(!plain.contains([40.0, 40.0]), "speck should be a hole without leftovers");
        let tidy = fill_region(s, &lid, [50.0, 50.0], &FillParams { leftovers: 20.0, ..base.clone() }).unwrap();
        assert!(tidy.contains([40.0, 40.0]) && tidy.contains([60.0, 55.0]));
        let grown = fill_region(s, &lid, [50.0, 50.0], &FillParams { expand: 2.0, ..base.clone() }).unwrap();
        let shrunk = fill_region(s, &lid, [50.0, 50.0], &FillParams { expand: -2.0, ..base.clone() }).unwrap();
        assert!(grown.count() > plain.count() && shrunk.count() < plain.count());
        // a high tolerance treats the specks as the same colour
        let loose = fill_region(s, &lid, [50.0, 50.0], &FillParams { tolerance: 0.85, ..base }).unwrap();
        assert!(loose.contains([40.0, 40.0]));
    }

    #[test]
    fn refers_to_another_layer() {
        let (mut p, sid, lines) = sprite_with(vec![ring_outline(0.0)]);
        let color = p.add_layer(&sid, "color").unwrap();
        p.reorder(&color, Some(0), None).unwrap();
        // the colour layer is empty: referring to it alone floods the whole canvas
        let s = p.sprite(&sid).unwrap();
        let all = fill_region(s, &color, [50.0, 50.0], &params(0.0)).unwrap();
        assert_eq!(all.count(), 100 * 100);
        let fp = FillParams { refer: Refer::Reference(lines.clone()), ..params(0.0) };
        let r = p.fill(&color, [50.0, 50.0], red(), &fp).unwrap();
        assert!(r.area < 3000.0);
        let fp = FillParams { refer: Refer::All, ..params(0.0) };
        let r2 = p.fill(&color, [3.0, 3.0], red(), &fp).unwrap();
        assert!(r2.area > 5000.0);
        let s = p.sprite(&sid).unwrap();
        assert_eq!(s.layers[0].items.len(), 2);
        // svg path round-trips through the file format
        let back = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn traces_holes() {
        let mut data = vec![false; 20 * 20];
        for y in 2..18 {
            for x in 2..18 {
                data[y * 20 + x] = !(7..13).contains(&x) || !(7..13).contains(&y);
            }
        }
        let m = Mask { w: 20, h: 20, scale: 1.0, data };
        let cs = trace(&m, 0.3);
        assert_eq!(cs.len(), 2, "outer edge + hole");
        let areas: Vec<f32> = cs.iter().map(|c| poly_area(c).abs()).collect();
        assert!(areas.iter().any(|a| (a - 256.0).abs() < 8.0), "{areas:?}");
        assert!(areas.iter().any(|a| (a - 36.0).abs() < 6.0), "{areas:?}");
    }

    #[test]
    fn edt_matches_brute_force() {
        let (w, h) = (17, 11);
        let src: Vec<bool> = (0..w * h).map(|i| i % 23 == 5 || i == 100).collect();
        let d = edt_sq(&src, w, h);
        for y in 0..h {
            for x in 0..w {
                let best = (0..w * h).filter(|i| src[*i]).map(|i| ((i % w) as f32 - x as f32).powi(2) + ((i / w) as f32 - y as f32).powi(2)).fold(f32::MAX, f32::min);
                assert!((d[y * w + x] - best).abs() < 1e-3, "({x},{y}) {} vs {best}", d[y * w + x]);
            }
        }
    }

    #[test]
    fn gradients_on_items_and_layers() {
        let (mut p, sid, lid) = sprite_with(vec![(Shape::Rect { w: 40.0, h: 40.0, radius: 0.0, chamfer: 0.0 }, Style::filled("#ffffff"), Transform::at(50.0, 50.0))]);
        let item = p.sprite(&sid).unwrap().layers[0].items[0].id.clone();
        let stops = even_stops(&[Color::BLACK, Color::WHITE]);
        p.gradient(&item, GradientKind::Linear, [30.0, 50.0], [70.0, 50.0], stops.clone()).unwrap();
        match &p.item(&item).unwrap().style.fill {
            Some(Paint::Linear { linear }) => assert_eq!((linear.from, linear.to), ([-20.0, 0.0], [20.0, 0.0])),
            f => panic!("{f:?}"),
        }
        let gid = p.gradient(&lid, GradientKind::Radial, [50.0, 50.0], [50.0, 80.0], stops).unwrap();
        let s = p.sprite(&sid).unwrap();
        assert_eq!(s.layers.len(), 2);
        assert!(s.layers[1].clip && s.layers[1].items[0].id == gid);
        let pm = render::render_sprite(s, 1.0);
        // clipped: nothing outside the rect, dark at the radial centre
        assert_eq!(pm.pixel(5, 5).unwrap().alpha(), 0);
        let c = pm.pixel(50, 50).unwrap();
        assert!(c.red() < 40 && c.alpha() == 255, "{c:?}");
    }
}
