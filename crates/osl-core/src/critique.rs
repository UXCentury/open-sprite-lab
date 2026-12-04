//! Measurable art critique: renders a sprite (analysis at ≤256 px and at 64 px) and scores the
//! things that separate premium game art from flat clip-art. The score is a weighted sum of
//! continuous sub-scores, so 100 is rare and mediocre art lands in the middle:
//!
//! | weight | check |
//! |---|---|
//! | 14 | values: range and hierarchy (not everything in the midtones) |
//! | 12 | speculars: present, a few confident blobs, on the side facing the sprite's light |
//! | 10 | darks and outline: dark accents exist and the ink runs consistently around the silhouette |
//! | 12 | focal point: the most contrasty detail is concentrated, not spread evenly |
//! | 12 | silhouette: distinct from a plain circle / rect / diamond / triangle / U |
//! | 12 | 64 px read on dark and light backgrounds |
//! | 10 | detail density at 64 px, and how much of the full-size detail survives |
//! | 10 | edges and canvas: no glow haze, good canvas use, no clipping |
//! |  8 | color: harmonious hue scheme, healthy saturation |
//!
//! A fundamental that collapses (values, darks/outline, 64 px read, 64 px detail below 0.35)
//! costs up to 10 extra points each.
//!
//! Every issue names a fix in terms of the tools, and the item it concerns when it can.

use crate::effects::blur;
use crate::model::{Effect, Item, Layer, Shape, Sprite};
use crate::render;
use serde::Serialize;
use tiny_skia as sk;

#[derive(Clone, Debug, Serialize)]
pub struct Critique {
    /// 0..100.
    pub score: u32,
    /// Sub-scores 0..1 by check.
    pub parts: Vec<(String, f32)>,
    pub metrics: Metrics,
    pub issues: Vec<String>,
    pub suggestions: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Metrics {
    /// Luminance percentiles of the opaque pixels (0..1).
    pub value_p2: f32,
    pub value_p50: f32,
    pub value_p98: f32,
    pub value_range: f32,
    /// Share of opaque pixels in the 0.3..0.75 midtones (high = weak hierarchy).
    pub midtone_share: f32,
    /// Share of opaque pixels that are specular-bright / ink-dark.
    pub highlight_share: f32,
    pub dark_share: f32,
    /// Separate specular blobs, and where their centroid sits relative to the light (-1 away … 1 toward).
    pub specular_blobs: u32,
    pub specular_toward_light: f32,
    /// Share of the silhouette edge that has dark ink within a few px (consistency of the outline).
    pub ink_coverage: f32,
    /// Spread of the most contrasty pixels relative to the form's radius (≈0.67 = uniform, < 0.45 focused).
    pub focal_spread: f32,
    /// Best intersection-over-union of the silhouette with a plain primitive, and which one.
    pub silhouette_iou: f32,
    pub silhouette_like: String,
    pub saturation_mean: f32,
    /// Bounding box of the art relative to the canvas (largest side, 0..1).
    pub canvas_use: f32,
    pub touches_edge: bool,
    /// Semi-transparent pixels connected to the outside per silhouette edge pixel (1–3 crisp, 6+ hazy).
    pub soft_edge_ratio: f32,
    /// Silhouette contrast at 64 px against a dark and a light background (0..1).
    pub read_dark_bg: f32,
    pub read_light_bg: f32,
    /// Mean luminance gradient inside the form at 64 px and at analysis size, and their ratio.
    pub detail_64: f32,
    pub detail_full: f32,
    pub detail_ratio: f32,
    /// Hue clusters (degrees) of the saturated pixels and the scheme they form.
    pub hue_clusters: Vec<f32>,
    pub hue_scheme: String,
}

struct Px {
    lum: f32,
    sat: f32,
    hue: f32,
    a: f32,
}

fn pixels(pm: &sk::Pixmap) -> Vec<Px> {
    pm.data()
        .chunks_exact(4)
        .map(|c| {
            let a = c[3] as f32 / 255.0;
            if a <= 0.0 {
                return Px { lum: 0.0, sat: 0.0, hue: 0.0, a };
            }
            let (r, g, b) = ((c[0] as f32 / 255.0 / a).min(1.0), (c[1] as f32 / 255.0 / a).min(1.0), (c[2] as f32 / 255.0 / a).min(1.0));
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let d = max - min;
            let hue = if d == 0.0 {
                0.0
            } else if max == r {
                60.0 * ((g - b) / d).rem_euclid(6.0)
            } else if max == g {
                60.0 * ((b - r) / d + 2.0)
            } else {
                60.0 * ((r - g) / d + 4.0)
            };
            Px { lum: 0.299 * r + 0.587 * g + 0.114 * b, sat: if max > 0.0 { d / max } else { 0.0 }, hue, a }
        })
        .collect()
}

fn percentile(v: &mut [f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f32 * p).round() as usize]
}

/// 0 at `bad`, 1 at `good` (either direction), clamped.
fn ramp(x: f32, bad: f32, good: f32) -> f32 {
    ((x - bad) / (good - bad)).clamp(0.0, 1.0)
}

/// Opaque pixels that touch a transparent 4-neighbour.
fn perimeter(px: &[Px], w: usize, h: usize) -> Vec<usize> {
    let mut out = vec![];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if px[i].a < 0.5 {
                continue;
            }
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h || px[i - 1].a < 0.5 || px[i + 1].a < 0.5 || px[i - w].a < 0.5 || px[i + w].a < 0.5 {
                out.push(i);
            }
        }
    }
    out
}

fn mean_gradient(px: &[Px], w: usize, h: usize) -> f32 {
    let (mut g, mut n) = (0.0, 0.0);
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if px[i].a < 0.9 || px[i - 1].a < 0.9 || px[i + 1].a < 0.9 || px[i - w].a < 0.9 || px[i + w].a < 0.9 {
                continue;
            }
            let gx = (px[i + 1].lum - px[i - 1].lum) * 0.5;
            let gy = (px[i + w].lum - px[i - w].lum) * 0.5;
            g += (gx * gx + gy * gy).sqrt();
            n += 1.0;
        }
    }
    if n > 0.0 { g / n } else { 0.0 }
}

fn scheme(clusters: &[f32]) -> String {
    let dist = |a: f32, b: f32| {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    };
    match clusters.len() {
        0 => "neutral".into(),
        1 => "monochrome".into(),
        2 => {
            let d = dist(clusters[0], clusters[1]);
            if d <= 60.0 {
                "analogous".into()
            } else if d >= 130.0 {
                "complementary".into()
            } else {
                "split".into()
            }
        }
        3 => {
            let span = clusters.iter().map(|a| clusters.iter().map(|b| dist(*a, *b)).fold(0.0, f32::max)).fold(0.0, f32::max);
            if span <= 90.0 { "analogous".into() } else { "triad / accent".into() }
        }
        _ => "scattered".into(),
    }
}

/// Plain primitives the silhouette is compared against, in unit bbox coords.
fn primitive(name: &str, u: f32, v: f32) -> bool {
    let (x, y) = (2.0 * u - 1.0, 2.0 * v - 1.0);
    let slot = |k: f32, d: f32, flip: bool| {
        let v = if flip { 1.0 - v } else { v };
        x.abs() <= k && v <= d || (v > d && (x / k).powi(2) + ((v - d) / (k * 0.6)).powi(2) <= 1.0)
    };
    let round_end = |flip: bool| {
        let v = if flip { 1.0 - v } else { v };
        v < 0.5 || x * x + ((v - 0.5) * 2.0).powi(2) <= 1.0
    };
    match name {
        "circle" => x * x + y * y <= 1.0,
        "rect" => true,
        "rounded rect" => {
            let r = 0.45;
            let (qx, qy) = ((x.abs() - (1.0 - r)).max(0.0), (y.abs() - (1.0 - r)).max(0.0));
            qx * qx + qy * qy <= r * r
        }
        "diamond" => x.abs() + y.abs() <= 1.0,
        "triangle" => x.abs() <= v,
        "triangle (down)" => x.abs() <= 1.0 - v,
        "U" => round_end(false) && !slot(0.42, 0.62, false),
        "wide U" => round_end(false) && !slot(0.55, 0.7, false),
        "arch" => round_end(true) && !slot(0.42, 0.62, true),
        _ => false,
    }
}

const PRIMITIVES: &[&str] = &["circle", "rect", "rounded rect", "diamond", "triangle", "triangle (down)", "U", "wide U", "arch"];

fn silhouette_match(px: &[Px], w: usize, h: usize) -> (f32, String) {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if px[y * w + x].a >= 0.5 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return (0.0, "none".into());
    }
    let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let mut best = (0.0f32, String::new());
    for name in PRIMITIVES {
        let (mut inter, mut uni) = (0u32, 0u32);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let a = px[y * w + x].a >= 0.5;
                let b = primitive(name, (x - x0) as f32 / bw + 0.5 / bw, (y - y0) as f32 / bh + 0.5 / bh);
                inter += (a && b) as u32;
                uni += (a || b) as u32;
            }
        }
        let iou = inter as f32 / uni.max(1) as f32;
        if iou > best.0 {
            best = (iou, name.to_string());
        }
    }
    best
}

/// "item_7 'lid' (svg on layer 'wood')".
fn label(it: &Item, l: &Layer) -> String {
    let n = if it.name.is_empty() { String::new() } else { format!(" '{}'", it.name) };
    format!("{}{} ({} on layer '{}')", it.id, n, it.shape.type_name(), if l.name.is_empty() { &l.id } else { &l.name })
}

fn has_outline(fx: &[Effect]) -> bool {
    fx.iter().any(|e| matches!(e, Effect::Outline { .. } | Effect::OutlineStack { .. }))
}

/// Score a sprite.
pub fn critique(s: &Sprite) -> Critique {
    let big = s.width.max(s.height) as f32;
    let ana = render::render_sprite_hq(s, (256.0 / big).min(1.0));
    let small = render::render_sprite_hq(s, 64.0 / big);
    let (fw, fh) = (ana.width() as usize, ana.height() as usize);
    let px = pixels(&ana);
    let mut m = Metrics::default();
    let opaque_idx: Vec<usize> = (0..px.len()).filter(|i| px[*i].a >= 0.5).collect();
    if opaque_idx.is_empty() {
        return Critique { score: 0, parts: vec![], metrics: m, issues: vec!["the sprite is empty".into()], suggestions: vec!["add shapes to a layer".into()] };
    }
    let n = opaque_idx.len() as f32;
    let light = s.light.as_ref().map(|l| l.angle).unwrap_or(120.0).to_radians();
    let (lx, ly) = (light.cos(), -light.sin());

    // ---- values
    let mut lums: Vec<f32> = opaque_idx.iter().map(|i| px[*i].lum).collect();
    m.value_p2 = percentile(&mut lums, 0.02);
    m.value_p50 = percentile(&mut lums, 0.5);
    m.value_p98 = percentile(&mut lums, 0.98);
    m.value_range = m.value_p98 - m.value_p2;
    m.midtone_share = lums.iter().filter(|l| **l > 0.3 && **l < 0.75).count() as f32 / n;
    m.highlight_share = lums.iter().filter(|l| **l > 0.88).count() as f32 / n;
    m.dark_share = lums.iter().filter(|l| **l < 0.15).count() as f32 / n;
    m.saturation_mean = opaque_idx.iter().map(|i| px[*i].sat).sum::<f32>() / n;
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    for i in &opaque_idx {
        cx += (i % fw) as f32;
        cy += (i / fw) as f32;
    }
    cx /= n;
    cy /= n;
    let radius = (n / std::f32::consts::PI).sqrt().max(1.0);

    // ---- speculars: blobs of near-white pixels and where they sit relative to the light
    let hot: Vec<bool> = px.iter().map(|p| p.a >= 0.5 && p.lum > 0.92).collect();
    let mut seen = vec![false; px.len()];
    let (mut hx, mut hy, mut hn) = (0.0f32, 0.0f32, 0.0f32);
    for start in 0..px.len() {
        if !hot[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let mut size = 0;
        while let Some(i) = stack.pop() {
            size += 1;
            hx += (i % fw) as f32;
            hy += (i / fw) as f32;
            hn += 1.0;
            let (x, y) = (i % fw, i / fw);
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < fw, i + 1), (y > 0, i.wrapping_sub(fw)), (y + 1 < fh, i + fw)] {
                if ok && hot[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        // a specular reads as its own hot spot only when it has some size
        if size as f32 >= (n * 0.0015).max(6.0) {
            m.specular_blobs += 1;
        }
    }
    if hn > 0.0 {
        let (dx, dy) = ((hx / hn - cx) / radius, (hy / hn - cy) / radius);
        m.specular_toward_light = (dx * lx + dy * ly).clamp(-1.0, 1.0);
    }

    // ---- ink: dark pixels within 3 px inside the silhouette edge
    let per = perimeter(&px, fw, fh);
    let mut inked = 0;
    for &i in &per {
        let (x, y) = ((i % fw) as isize, (i / fw) as isize);
        let mut dark = false;
        'n: for dy in -3..=3isize {
            for dx in -3..=3isize {
                let (xx, yy) = (x + dx, y + dy);
                if xx < 0 || yy < 0 || xx >= fw as isize || yy >= fh as isize {
                    continue;
                }
                let q = &px[yy as usize * fw + xx as usize];
                if q.a >= 0.5 && q.lum < 0.3 {
                    dark = true;
                    break 'n;
                }
            }
        }
        inked += dark as u32;
    }
    m.ink_coverage = inked as f32 / per.len().max(1) as f32;

    // ---- focal point: spread of the most contrasty pixels, away from the silhouette edge
    // (outlines are contrasty all the way round and would hide any focus)
    let outside: Vec<bool> = px.iter().map(|p| p.a < 0.5).collect();
    let dist_in = crate::effects::distance_to(&outside, fw, fh);
    // luminance plus opponent color channels (red–green, yellow–blue): a green stone in gold
    // draws the eye by hue even at the same value
    let opp: Vec<[f32; 2]> = ana
        .data()
        .chunks_exact(4)
        .map(|c| {
            let a = (c[3] as f32 / 255.0).max(1e-3);
            let (r, g, b) = (c[0] as f32 / 255.0 / a, c[1] as f32 / 255.0 / a, c[2] as f32 / 255.0 / a);
            [r - g, 0.5 * (r + g) - b]
        })
        .collect();
    let lum_ch: Vec<f32> = px.iter().map(|p| if p.a >= 0.5 { p.lum } else { 0.0 }).collect();
    let rg_ch: Vec<f32> = px.iter().zip(&opp).map(|(p, o)| if p.a >= 0.5 { o[0] } else { 0.0 }).collect();
    let yb_ch: Vec<f32> = px.iter().zip(&opp).map(|(p, o)| if p.a >= 0.5 { o[1] } else { 0.0 }).collect();
    let mask: Vec<f32> = px.iter().map(|p| if p.a >= 0.5 { 1.0 } else { 0.0 }).collect();
    let (bl, brg, byb, bm) = (blur(&lum_ch, fw, fh, 10.0), blur(&rg_ch, fw, fh, 10.0), blur(&yb_ch, fw, fh, 10.0), blur(&mask, fw, fh, 10.0));
    let mut sal: Vec<(f32, usize)> = opaque_idx
        .iter()
        .filter(|i| dist_in[**i] > radius * 0.12)
        .map(|&i| {
            let k = 1.0 / bm[i].max(1e-3);
            let dc = ((opp[i][0] - brg[i] * k).powi(2) + (opp[i][1] - byb[i] * k).powi(2)).sqrt();
            ((px[i].lum - bl[i] * k).abs() + 0.8 * dc, i)
        })
        .collect();
    sal.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let top = &sal[..(sal.len() / 25).max(1).min(sal.len())];
    if !top.is_empty() {
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for (_, i) in top {
            sx += (i % fw) as f32;
            sy += (i / fw) as f32;
        }
        sx /= top.len() as f32;
        sy /= top.len() as f32;
        let d: f32 = top.iter().map(|(_, i)| (((i % fw) as f32 - sx).powi(2) + ((i / fw) as f32 - sy).powi(2)).sqrt()).sum::<f32>() / top.len() as f32;
        // normalised by the form's extent (not its area), so rings and thin shapes compare fairly
        let ext = render::alpha_bounds(&ana).map(|(_, _, w, h)| w.max(h) as f32 * 0.5).unwrap_or(radius);
        m.focal_spread = d / ext.max(1.0);
    }

    // ---- silhouette vs plain primitives
    let (iou, like) = silhouette_match(&px, fw, fh);
    m.silhouette_iou = iou;
    m.silhouette_like = like;

    // ---- canvas, haze
    if let Some((x, y, w, h)) = render::alpha_bounds(&ana) {
        m.canvas_use = (w as f32 / fw as f32).max(h as f32 / fh as f32);
        m.touches_edge = x == 0 || y == 0 || x + w >= fw as u32 || y + h >= fh as u32;
    }
    let mut seen = vec![false; px.len()];
    let mut stack: Vec<usize> = (0..px.len()).filter(|i| px[*i].a <= 0.08).collect();
    for i in &stack {
        seen[*i] = true;
    }
    let mut semi = 0.0f32;
    while let Some(i) = stack.pop() {
        let (x, y) = (i % fw, i / fw);
        for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < fw, i + 1), (y > 0, i.wrapping_sub(fw)), (y + 1 < fh, i + fw)] {
            if ok && !seen[j] && px[j].a < 0.92 {
                seen[j] = true;
                semi += 1.0;
                stack.push(j);
            }
        }
    }
    m.soft_edge_ratio = semi / (per.len().max(1) as f32);

    // ---- 64 px read and detail
    let sp = pixels(&small);
    let (sw, sh) = (small.width() as usize, small.height() as usize);
    let ring = perimeter(&sp, sw, sh);
    if !ring.is_empty() {
        let mut rl: Vec<f32> = ring.iter().map(|i| sp[*i].lum).collect();
        m.read_dark_bg = (percentile(&mut rl, 0.75) - 0.1).max(0.0);
        m.read_light_bg = (0.85 - percentile(&mut rl, 0.25)).max(0.0);
    }
    m.detail_64 = mean_gradient(&sp, sw, sh);
    m.detail_full = mean_gradient(&px, fw, fh);
    m.detail_ratio = m.detail_64 / m.detail_full.max(1e-4);

    // ---- hue clusters
    let mut bins = [0.0f32; 12];
    for i in &opaque_idx {
        let p = &px[*i];
        if p.sat > 0.25 && p.lum > 0.08 {
            bins[((p.hue / 30.0) as usize).min(11)] += p.sat;
        }
    }
    let total: f32 = bins.iter().sum();
    if total > 0.0 {
        let strong: Vec<bool> = bins.iter().map(|b| b / total >= 0.08).collect();
        let mut seen = [false; 12];
        for i in 0..12 {
            if !strong[i] || seen[i] {
                continue;
            }
            let mut j = i;
            while strong[(j + 11) % 12] && !seen[(j + 11) % 12] && (j + 11) % 12 != i {
                j = (j + 11) % 12;
            }
            let (mut wsum, mut ax, mut ay) = (0.0, 0.0, 0.0);
            let mut k = j;
            while strong[k] && !seen[k] {
                seen[k] = true;
                let a = ((k as f32 + 0.5) * 30.0).to_radians();
                ax += a.cos() * bins[k];
                ay += a.sin() * bins[k];
                wsum += bins[k];
                k = (k + 1) % 12;
            }
            if wsum > 0.0 {
                m.hue_clusters.push(ay.atan2(ax).to_degrees().rem_euclid(360.0).round());
            }
        }
    }
    m.hue_scheme = scheme(&m.hue_clusters);

    // ---- items the advice can point at
    let canvas = (s.width * s.height) as f32;
    let mut items: Vec<(f32, &Item, &Layer)> = s
        .layers
        .iter()
        .filter(|l| s.layer_shown(l))
        .flat_map(|l| l.items.iter().filter(|i| i.visible).map(move |i| (i, l)))
        .filter_map(|(i, l)| render::item_bounds(i).map(|b| ((b[2] - b[0]) * (b[3] - b[1]), i, l)))
        .collect();
    items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let largest = items.iter().find(|(_, i, _)| !matches!(i.shape, Shape::Glint { .. } | Shape::Sparks { .. })).map(|(_, i, l)| label(i, l));
    let unoutlined: Vec<String> = items
        .iter()
        .filter(|(a, i, l)| {
            *a > canvas * 0.02
                && !l.clip
                && !matches!(i.shape, Shape::Glint { .. } | Shape::Sparks { .. } | Shape::Brush { .. })
                && !i.material.as_ref().is_some_and(|m| m.outline)
                && !has_outline(&i.effects)
                && !has_outline(&l.effects)
                && i.style.stroke.is_none()
        })
        .take(3)
        .map(|(_, i, l)| label(i, l))
        .collect();
    let shiny = items
        .iter()
        .find(|(_, i, l)| {
            i.material.as_ref().is_some_and(|m| matches!(m.name.as_str(), "gold" | "silver" | "pink_gold" | "bronze" | "metal" | "gem" | "glass" | "pearl"))
                || l.effects.iter().chain(&i.effects).any(|e| matches!(e, Effect::Metal { .. } | Effect::Gemstone { .. }))
        })
        .map(|(_, i, l)| label(i, l));
    let on = |who: &Option<String>| who.as_ref().map(|w| format!(" on {w}")).unwrap_or_default();
    let light_deg = light.to_degrees().round();

    // ---- sub-scores
    let values = 0.6 * ramp(m.value_range, 0.4, 0.85) + 0.4 * ramp(m.midtone_share, 0.9, 0.55);
    let spec_amount = ramp(m.highlight_share, 0.0, 0.012) * ramp(m.highlight_share, 0.35, 0.18);
    let spec_count = match m.specular_blobs {
        0 => 0.0,
        1..=10 => 1.0,
        11..=18 => 0.6,
        _ => 0.3,
    };
    let spec_place = if hn > 0.0 { ramp(m.specular_toward_light, -0.35, 0.15) } else { 0.0 };
    let speculars = 0.35 * spec_amount + 0.3 * spec_count + 0.35 * spec_place;
    let darks = 0.45 * (ramp(m.dark_share, 0.0, 0.05) * ramp(m.dark_share, 0.5, 0.3)) + 0.55 * ramp(m.ink_coverage, 0.3, 0.85);
    let focal = ramp(m.focal_spread, 0.7, 0.38);
    let silhouette = ramp(m.silhouette_iou, 0.95, 0.72);
    let read = ramp(m.read_dark_bg.min(m.read_light_bg), 0.1, 0.4);
    let detail = ramp(m.detail_64, 0.035, 0.09) * ramp(m.detail_64, 0.32, 0.24) * (0.5 + 0.5 * ramp(m.detail_ratio, 0.9, 1.6));
    let canvas_s = ramp(m.canvas_use, 0.5, 0.8) * if m.touches_edge { 0.4 } else { 1.0 };
    let edges = 0.5 * ramp(m.soft_edge_ratio, 9.0, 4.0) + 0.5 * canvas_s;
    let color = 0.6 * match m.hue_scheme.as_str() {
        "scattered" => 0.35,
        "neutral" => 0.6,
        _ => 1.0,
    } + 0.4 * ramp(m.saturation_mean, 0.1, 0.35);
    let parts: Vec<(&str, f32, f32)> = vec![
        ("values", values, 14.0),
        ("speculars", speculars, 12.0),
        ("darks_outline", darks, 10.0),
        ("focal_point", focal, 12.0),
        ("silhouette", silhouette, 12.0),
        ("read_64", read, 12.0),
        ("detail_64", detail, 10.0),
        ("edges_canvas", edges, 10.0),
        ("color", color, 8.0),
    ];
    // a collapsed fundamental (unreadable, no values, no ink, mush) costs extra: such art fails
    // in a game no matter how polished the rest is
    let critical = ["values", "darks_outline", "read_64", "detail_64"];
    let collapse: f32 = parts.iter().filter(|(k, v, _)| critical.contains(k) && *v < 0.35).map(|(_, v, _)| 10.0 * (1.0 - v / 0.35)).sum();
    let score = (parts.iter().map(|(_, v, w)| v * w).sum::<f32>() - collapse).round().clamp(0.0, 100.0) as u32;

    // ---- issues + actionable fixes
    let mut issues = vec![];
    let mut sug = vec![];
    let mut flag = |issue: String, fix: String| {
        issues.push(issue);
        sug.push(fix);
    };
    if values < 0.75 {
        if m.value_range < 0.7 {
            flag(format!("flat values: range {:.2} (want ≥ 0.75)", m.value_range), format!("give the main forms volume: set a material (gold, glass, jelly, wood…) or form_light/metal{} and darken its shadow color", on(&largest)));
        }
        if m.midtone_share > 0.7 {
            flag(format!("weak value hierarchy: {:.0}% of the art is midtone", m.midtone_share * 100.0), "commit to a darkest dark (ink, recesses: outline_stack, inner_shadow) and a brightest light (specular, sparkle) so the eye has anchors".into());
        }
    }
    if speculars < 0.75 {
        if hn == 0.0 {
            flag("no specular highlights".into(), format!("add a shiny material or sparkle{}; a glint shape (+glow) on the lit side", on(&shiny.clone().or(largest.clone()))));
        } else {
            if m.specular_blobs > 10 {
                flag(format!("speculars scattered: {} separate hot spots", m.specular_blobs), "keep 2–6: lower sparkle count / specular on minor parts (material sparkle:false), lower bloom".into());
            }
            if m.specular_toward_light < -0.1 {
                flag(format!("highlights sit away from the light (light from {light_deg}°)"), format!("move glints / gloss to the lit side, or set_light to where the highlights are; baked-light shapes (jewel, facet, coin) are lit from 120°{}", on(&shiny)));
            }
            if m.highlight_share > 0.18 {
                flag(format!("blown out: {:.0}% near-white", m.highlight_share * 100.0), "lower bloom strength / specular, darken base colors so highlights stay small and confident".into());
            }
        }
    }
    if darks < 0.7 {
        if m.ink_coverage < 0.6 {
            let who = if unoutlined.is_empty() { String::new() } else { format!(" — no outline on: {}", unoutlined.join(", ")) };
            flag(format!("inconsistent outline: ink on {:.0}% of the silhouette", m.ink_coverage * 100.0), format!("run an outline_stack (light inner lip + dark ink) around every outer part, or give them materials with outline: true{who}"));
        }
        if m.dark_share < 0.02 {
            flag("no dark accents".into(), "add recesses and contact darks: inner_shadow in grooves/sockets, drop_shadow under parts, a deep ink ring".into());
        }
    }
    if focal < 0.6 {
        flag(format!("no focal point: the contrast is spread evenly (spread {:.2}, want < 0.45)", m.focal_spread), format!("concentrate contrast in one place: a jewel / emblem with a gem material and a glint near the visual center (around {:.0}, {:.0}){}, and keep secondary parts lower in contrast", cx / fw as f32 * s.width as f32, cy / fh as f32 * s.height as f32, on(&largest)));
    }
    if silhouette < 0.6 {
        flag(format!("generic silhouette: {:.0}% the same as a plain {}", m.silhouette_iou * 100.0, m.silhouette_like), format!("break the {} outline{}: tapering, flares, notches, clips, ornaments or parts that stick out (svg path), so the symbol is recognisable from its shadow", m.silhouette_like, on(&largest)));
    }
    if read < 0.7 {
        if m.read_dark_bg < 0.3 {
            flag(format!("weak read on dark backgrounds at 64 px ({:.2})", m.read_dark_bg), "add a light inner lip (outline_stack inner ring), a tight light halo (glow, small radius) or rim_light so the edge separates from dark reels".into());
        }
        if m.read_light_bg < 0.3 {
            flag(format!("weak read on light backgrounds at 64 px ({:.2})", m.read_light_bg), "add a darker outer ink ring (outline_stack) so the silhouette holds on light backgrounds".into());
        }
    }
    if detail < 0.7 {
        if m.detail_64 < 0.07 {
            flag(format!("turns to mush at 64 px (detail {:.3})", m.detail_64), format!("push big value shapes{}: a stronger light/shadow split, a bold emblem or inner shape, fewer tiny details", on(&largest)));
        } else if m.detail_64 > 0.26 {
            flag(format!("noisy at 64 px (detail {:.3})", m.detail_64), "simplify: fewer small high-contrast details, lower noise/texture amount".into());
        }
        if m.detail_ratio < 1.1 {
            flag(format!("fine detail is lost at 64 px (64 px / full detail ratio {:.2})", m.detail_ratio), "make details bigger and bolder (thicker grooves, larger studs) or drop them; small symbols need a few large contrasts".into());
        }
    }
    if edges < 0.75 {
        if m.soft_edge_ratio > 6.0 {
            flag(format!("hazy silhouette: soft-edge ratio {:.1}", m.soft_edge_ratio), "tighten glows (smaller radius / lower strength) and bloom; keep the outline stack crisp outside any glow".into());
        }
        if m.canvas_use < 0.7 {
            flag(format!("art fills only {:.0}% of the canvas", m.canvas_use * 100.0), "scale the design up (resize items or use a smaller canvas) so the symbol fills ~80–92% of it".into());
        }
        if m.touches_edge {
            flag("art touches the canvas edge (glow/shadow/outline gets clipped)".into(), "leave a margin of a few px: scale the design down slightly or enlarge the canvas".into());
        }
    }
    if color < 0.7 {
        if m.hue_scheme == "scattered" {
            flag(format!("scattered palette ({} hue clusters)", m.hue_clusters.len()), "limit to a main hue family plus one complementary accent (e.g. gold + blue gem)".into());
        }
        if m.saturation_mean < 0.2 {
            flag(format!("dull colors (mean saturation {:.2})", m.saturation_mean), "use saturated midtones; keep greys for metal troughs only".into());
        }
    }
    Critique { score, parts: parts.iter().map(|(k, v, _)| (k.to_string(), (v * 100.0).round() / 100.0)).collect(), metrics: m, issues, suggestions: sug }
}

/// Preview for the critique: the full render next to 64 px renders on a dark and a light background.
pub fn preview_png(s: &Sprite) -> Result<Vec<u8>, String> {
    let big = s.width.max(s.height) as f32;
    let full = render::render_sprite_hq(s, (256.0 / big).min(2.0));
    let small = render::render_sprite_hq(s, 64.0 / big);
    let (w, h) = (full.width() + 2 * small.width() + 40, full.height().max(small.height() * 2 + 30));
    let mut pm = sk::Pixmap::new(w, h).ok_or("preview size")?;
    pm.fill(sk::Color::from_rgba8(36, 30, 44, 255));
    let paint = sk::PixmapPaint::default();
    pm.draw_pixmap(0, 0, full.as_ref(), &paint, sk::Transform::identity(), None);
    let x0 = full.width() as i32 + 12;
    if let Some(r) = sk::Rect::from_xywh(x0 as f32 + small.width() as f32 + 8.0, 0.0, small.width() as f32 + 12.0, small.height() as f32 + 12.0) {
        let mut p = sk::Paint::default();
        p.set_color(sk::Color::from_rgba8(216, 216, 222, 255));
        pm.fill_rect(r, &p, sk::Transform::identity(), None);
    }
    pm.draw_pixmap(x0, 6, small.as_ref(), &paint, sk::Transform::identity(), None);
    pm.draw_pixmap(x0 + small.width() as i32 + 14, 6, small.as_ref(), &paint, sk::Transform::identity(), None);
    pm.encode_png().map_err(|e| e.to_string())
}
