//! Measurable art critique: renders a sprite at full size and at 64 px and scores the things
//! that separate premium game art from flat clip-art (value range, highlights and darks,
//! silhouette readability on dark and light backgrounds, small-size detail, edge crispness,
//! canvas use, hue harmony). Each issue comes with a concrete fix, so an agent can iterate.

use crate::model::Sprite;
use crate::render;
use serde::Serialize;
use tiny_skia as sk;

#[derive(Clone, Debug, Serialize)]
pub struct Critique {
    /// 0..100.
    pub score: u32,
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
    /// Share of opaque pixels that are specular-bright / ink-dark.
    pub highlight_share: f32,
    pub dark_share: f32,
    pub saturation_mean: f32,
    /// Bounding box of the art relative to the canvas (largest side, 0..1) and opaque share of it.
    pub canvas_use: f32,
    pub touches_edge: bool,
    /// Semi-transparent edge pixels per silhouette perimeter pixel (1–3 crisp, 6+ hazy).
    pub soft_edge_ratio: f32,
    /// Silhouette contrast at 64 px against a dark and a light background (0..1).
    pub read_dark_bg: f32,
    pub read_light_bg: f32,
    /// Mean luminance gradient inside the form at 64 px (0.06..0.24 is healthy).
    pub detail_64: f32,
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
            let (r, g, b) = (c[0] as f32 / 255.0 / a, c[1] as f32 / 255.0 / a, c[2] as f32 / 255.0 / a);
            let (r, g, b) = (r.min(1.0), g.min(1.0), b.min(1.0));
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

/// Opaque pixels that touch a transparent 4-neighbour.
fn perimeter(px: &[Px], w: usize, h: usize) -> Vec<usize> {
    let mut out = vec![];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if px[i].a < 0.5 {
                continue;
            }
            let edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h || px[i - 1].a < 0.5 || px[i + 1].a < 0.5 || px[i - w].a < 0.5 || px[i + w].a < 0.5;
            if edge {
                out.push(i);
            }
        }
    }
    out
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

/// Score a sprite. Renders it twice (≤512 px full view and 64 px).
pub fn critique(s: &Sprite) -> Critique {
    let big = s.width.max(s.height) as f32;
    let full = render::render_sprite_hq(s, (512.0 / big).min(1.0));
    let small = render::render_sprite_hq(s, 64.0 / big);
    let (fw, fh) = (full.width() as usize, full.height() as usize);
    let px = pixels(&full);
    let mut m = Metrics::default();
    let opaque: Vec<&Px> = px.iter().filter(|p| p.a >= 0.5).collect();
    let mut issues = vec![];
    let mut sug = vec![];
    if opaque.is_empty() {
        return Critique { score: 0, metrics: m, issues: vec!["the sprite is empty".into()], suggestions: vec!["add shapes to a layer".into()] };
    }
    let n = opaque.len() as f32;
    let mut lums: Vec<f32> = opaque.iter().map(|p| p.lum).collect();
    m.value_p2 = percentile(&mut lums, 0.02);
    m.value_p50 = percentile(&mut lums, 0.5);
    m.value_p98 = percentile(&mut lums, 0.98);
    m.value_range = m.value_p98 - m.value_p2;
    m.highlight_share = opaque.iter().filter(|p| p.lum > 0.88).count() as f32 / n;
    m.dark_share = opaque.iter().filter(|p| p.lum < 0.15).count() as f32 / n;
    m.saturation_mean = opaque.iter().map(|p| p.sat).sum::<f32>() / n;
    if let Some((x, y, w, h)) = render::alpha_bounds(&full) {
        m.canvas_use = (w as f32 / fw as f32).max(h as f32 / fh as f32);
        m.touches_edge = x == 0 || y == 0 || x + w >= fw as u32 || y + h >= fh as u32;
    }
    let per = perimeter(&px, fw, fh);
    // haze = semi-transparent pixels reachable from the outside (glows, blur); translucent glass
    // enclosed by an opaque rim is not haze
    let mut seen = vec![false; px.len()];
    let mut stack: Vec<usize> = (0..px.len()).filter(|i| px[*i].a <= 0.08).collect();
    for i in &stack {
        seen[*i] = true;
    }
    let mut semi = 0.0f32;
    while let Some(i) = stack.pop() {
        let (x, y) = (i % fw, i / fw);
        let mut nb = [usize::MAX; 4];
        if x > 0 { nb[0] = i - 1 }
        if x + 1 < fw { nb[1] = i + 1 }
        if y > 0 { nb[2] = i - fw }
        if y + 1 < fh { nb[3] = i + fw }
        for j in nb {
            if j == usize::MAX || seen[j] || px[j].a >= 0.92 {
                continue;
            }
            seen[j] = true;
            semi += 1.0;
            stack.push(j);
        }
    }
    m.soft_edge_ratio = semi / (per.len().max(1) as f32);
    // 64 px read
    let sp = pixels(&small);
    let (sw, sh) = (small.width() as usize, small.height() as usize);
    let ring = perimeter(&sp, sw, sh);
    if !ring.is_empty() {
        let mut rl: Vec<f32> = ring.iter().map(|i| sp[*i].lum).collect();
        let hi = percentile(&mut rl, 0.75);
        let lo = percentile(&mut rl, 0.25);
        m.read_dark_bg = (hi - 0.1).max(0.0);
        m.read_light_bg = (0.85 - lo).max(0.0);
    }
    let mut grad = 0.0;
    let mut cnt = 0.0;
    for y in 1..sh.saturating_sub(1) {
        for x in 1..sw.saturating_sub(1) {
            let i = y * sw + x;
            if sp[i].a < 0.9 || sp[i - 1].a < 0.9 || sp[i + 1].a < 0.9 || sp[i - sw].a < 0.9 || sp[i + sw].a < 0.9 {
                continue;
            }
            let gx = (sp[i + 1].lum - sp[i - 1].lum) * 0.5;
            let gy = (sp[i + sw].lum - sp[i - sw].lum) * 0.5;
            grad += (gx * gx + gy * gy).sqrt();
            cnt += 1.0;
        }
    }
    m.detail_64 = if cnt > 0.0 { grad / cnt } else { 0.0 };
    // hue clusters over saturated pixels, weighted by saturation
    let mut bins = [0.0f32; 12];
    for p in opaque.iter().filter(|p| p.sat > 0.25 && p.lum > 0.08) {
        bins[((p.hue / 30.0) as usize).min(11)] += p.sat;
    }
    let total: f32 = bins.iter().sum();
    if total > 0.0 {
        let strong: Vec<bool> = bins.iter().map(|b| b / total >= 0.08).collect();
        let mut seen = [false; 12];
        for i in 0..12 {
            if !strong[i] || seen[i] {
                continue;
            }
            // walk the run of adjacent strong bins (wrapping) into one cluster
            let mut j = i;
            while strong[(j + 11) % 12] && !seen[(j + 11) % 12] && (j + 11) % 12 != i {
                j = (j + 11) % 12;
            }
            let (mut wsum, mut hx, mut hy) = (0.0, 0.0, 0.0);
            let mut k = j;
            while strong[k] && !seen[k] {
                seen[k] = true;
                let a = ((k as f32 + 0.5) * 30.0).to_radians();
                hx += a.cos() * bins[k];
                hy += a.sin() * bins[k];
                wsum += bins[k];
                k = (k + 1) % 12;
            }
            if wsum > 0.0 {
                m.hue_clusters.push((hy.atan2(hx).to_degrees().rem_euclid(360.0)).round());
            }
        }
    }
    m.hue_scheme = scheme(&m.hue_clusters);

    let mut score = 100i32;
    let mut flag = |pen: i32, issue: String, fix: &str| {
        score -= pen;
        issues.push(issue);
        sug.push(fix.to_string());
    };
    if m.value_range < 0.55 {
        flag(18, format!("flat values: range {:.2} (want ≥ 0.6)", m.value_range), "give the forms volume: a material (gold, glass, jelly…), form_light or metal on the main layers; add a dark ink with outline_stack and bright highlights");
    }
    if m.highlight_share < 0.004 {
        flag(10, "no specular highlights".into(), "add sparkle (star glints), a glint shape, gloss, or a shinier material (metal specular, glass, gem)");
    } else if m.highlight_share > 0.3 {
        flag(8, format!("blown out: {:.0}% of the art is near-white", m.highlight_share * 100.0), "lower bloom strength / specular, or darken the base colors so highlights stay small and confident");
    }
    if m.dark_share < 0.03 {
        flag(10, "no dark accents or ink".into(), "add an outline_stack with a dark ink ring (deep hue, not black), inner shadows in recesses, or a drop_shadow");
    } else if m.dark_share > 0.4 {
        flag(8, format!("murky: {:.0}% of the art is near-black", m.dark_share * 100.0), "raise the midtones (lighter base colors, form_light light color, less occlusion)");
    }
    if m.canvas_use < 0.6 {
        flag(10, format!("art fills only {:.0}% of the canvas", m.canvas_use * 100.0), "scale the design up (resize items or use a smaller canvas) so the symbol fills ~80–92% of it");
    }
    if m.touches_edge {
        flag(10, "art touches the canvas edge (glow/shadow/outline gets clipped)".into(), "leave a margin of a few px: scale the design down slightly or enlarge the canvas");
    }
    if m.soft_edge_ratio > 6.0 {
        flag(8, format!("hazy silhouette: soft-edge ratio {:.1}", m.soft_edge_ratio), "tighten glows (smaller radius / lower strength) and bloom; keep the outline stack crisp outside any glow");
    }
    if m.read_dark_bg < 0.25 {
        flag(10, format!("weak read on dark backgrounds at 64 px ({:.2})", m.read_dark_bg), "add a light inner lip (outline_stack inner ring) or a rim_light so the edge separates from dark reels");
    }
    if m.read_light_bg < 0.25 {
        flag(10, format!("weak read on light backgrounds at 64 px ({:.2})", m.read_light_bg), "add a darker outer ink ring (outline_stack) so the silhouette holds on light backgrounds");
    }
    if m.detail_64 < 0.06 {
        flag(8, format!("turns to mush at 64 px (detail {:.3})", m.detail_64), "push big value shapes: stronger light/shadow split, fewer tiny details, a bold emblem or inner shape");
    } else if m.detail_64 > 0.24 {
        flag(6, format!("noisy at 64 px (detail {:.3})", m.detail_64), "simplify: fewer small high-contrast details, less noise/texture amount");
    }
    if m.hue_scheme == "scattered" {
        flag(8, format!("scattered palette ({} hue clusters)", m.hue_clusters.len()), "limit to a main hue family plus one complementary accent (e.g. gold + blue gem)");
    }
    if m.saturation_mean < 0.18 {
        flag(6, format!("dull colors (mean saturation {:.2})", m.saturation_mean), "use saturated midtones; keep greys for metal troughs only");
    }
    Critique { score: score.clamp(0, 100) as u32, metrics: m, issues, suggestions: sug }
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
    // light swatch behind the second small copy
    let rect = sk::Rect::from_xywh(x0 as f32 + small.width() as f32 + 8.0, 0.0, small.width() as f32 + 12.0, small.height() as f32 + 12.0);
    if let Some(r) = rect {
        let mut p = sk::Paint::default();
        p.set_color(sk::Color::from_rgba8(216, 216, 222, 255));
        pm.fill_rect(r, &p, sk::Transform::identity(), None);
    }
    pm.draw_pixmap(x0, 6, small.as_ref(), &paint, sk::Transform::identity(), None);
    pm.draw_pixmap(x0 + small.width() as i32 + 14, 6, small.as_ref(), &paint, sk::Transform::identity(), None);
    pm.encode_png().map_err(|e| e.to_string())
}
