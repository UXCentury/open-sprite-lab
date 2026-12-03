//! Raster painting like a human: a dab-based brush engine (pressure, texture, wet paint
//! that mixes with what's underneath, smudge/blend/glaze modes) and a form painter that
//! lays in shadows, lights and highlights as strokes that follow the shape.

use crate::effects::{blur, distance_to, smoothstep, value_noise2, Buf};
use crate::geom::{catmull_rom, noise1, Rng, P};
use crate::model::Color;
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// A brush. Start from a preset (`BrushSpec::preset`) and override fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushSpec {
    /// Name of the preset this came from (informational).
    pub preset: String,
    /// Diameter in px.
    pub size: f32,
    /// 0 = soft airbrush falloff, 1 = hard edge.
    pub hardness: f32,
    /// Max coverage of a stroke (0..1).
    pub opacity: f32,
    /// Paint laid down per dab (0..1); low flow builds up gradually.
    pub flow: f32,
    /// Dab spacing as a fraction of the size.
    pub spacing: f32,
    /// How much pressure changes size / opacity (0..1).
    pub size_pressure: f32,
    pub opacity_pressure: f32,
    /// Random dab offset (fraction of size), size and angle variation.
    pub jitter: f32,
    pub size_jitter: f32,
    /// Dab shape: roundness 1 = circle, 0.3 = flat brush; angle in degrees.
    pub roundness: f32,
    pub angle: f32,
    /// Rotate dabs to follow the stroke direction (flat brushes, bristles).
    pub follow: bool,
    /// "" | bristle | canvas | chalk | grain
    pub texture: String,
    pub texture_amount: f32,
    /// paint | smudge | blend | erase | glaze (multiply) | light (screen) | glow (add)
    pub mode: String,
    /// Wet paint: how much color is picked up from the canvas under the brush (0..1).
    pub wet: f32,
    /// Random hue/value variation per stroke (0..0.2).
    pub color_jitter: f32,
    /// Taper both ends of each stroke (0..0.5 of its length).
    pub taper: f32,
    /// Smooth stroke paths (Catmull-Rom).
    pub smooth: bool,
}

impl Default for BrushSpec {
    fn default() -> Self {
        BrushSpec::preset("round")
    }
}

pub const PRESETS: &str = "round, ink, hair, soft (airbrush), oil, gouache, watercolor, chalk, pencil, smudge, blender, glaze, light, glow, eraser";

impl BrushSpec {
    fn base(name: &str) -> Self {
        BrushSpec {
            preset: name.into(),
            size: 12.0,
            hardness: 0.85,
            opacity: 1.0,
            flow: 0.9,
            spacing: 0.08,
            size_pressure: 0.7,
            opacity_pressure: 0.0,
            jitter: 0.0,
            size_jitter: 0.0,
            roundness: 1.0,
            angle: 0.0,
            follow: false,
            texture: String::new(),
            texture_amount: 0.0,
            mode: "paint".into(),
            wet: 0.0,
            color_jitter: 0.0,
            taper: 0.2,
            smooth: true,
        }
    }

    pub fn preset(name: &str) -> Self {
        let mut b = BrushSpec::base(name);
        match name {
            "ink" => {
                b.hardness = 0.95;
                b.flow = 1.0;
                b.size_pressure = 0.9;
                b.taper = 0.35;
            }
            "hair" => {
                b.size = 2.5;
                b.hardness = 0.9;
                b.size_pressure = 0.8;
                b.taper = 0.45;
            }
            "soft" | "airbrush" => {
                b.hardness = 0.0;
                b.flow = 0.07;
                b.size_pressure = 0.2;
                b.opacity_pressure = 0.8;
                b.size = 40.0;
                b.taper = 0.0;
            }
            "oil" => {
                b.size = 18.0;
                b.hardness = 0.55;
                b.flow = 0.38;
                b.spacing = 0.06;
                b.texture = "bristle".into();
                b.texture_amount = 0.65;
                b.wet = 0.35;
                b.follow = true;
                b.roundness = 0.6;
                b.color_jitter = 0.04;
                b.taper = 0.25;
                b.size_pressure = 0.5;
            }
            "gouache" => {
                b.size = 16.0;
                b.hardness = 0.75;
                b.flow = 0.5;
                b.texture = "canvas".into();
                b.texture_amount = 0.3;
                b.wet = 0.15;
                b.roundness = 0.8;
                b.follow = true;
                b.color_jitter = 0.03;
            }
            "watercolor" => {
                b.size = 26.0;
                b.hardness = 0.25;
                b.flow = 0.07;
                b.wet = 0.5;
                b.texture = "grain".into();
                b.texture_amount = 0.35;
                b.opacity = 0.7;
                b.color_jitter = 0.05;
            }
            "chalk" => {
                b.size = 14.0;
                b.hardness = 0.8;
                b.flow = 0.6;
                b.texture = "chalk".into();
                b.texture_amount = 0.85;
                b.follow = true;
                b.roundness = 0.7;
            }
            "pencil" => {
                b.size = 3.0;
                b.hardness = 0.9;
                b.flow = 0.45;
                b.texture = "grain".into();
                b.texture_amount = 0.6;
                b.size_pressure = 0.3;
                b.opacity_pressure = 0.6;
            }
            "smudge" => {
                b.size = 18.0;
                b.hardness = 0.35;
                b.flow = 0.6;
                b.mode = "smudge".into();
                b.taper = 0.0;
            }
            "blender" => {
                b.size = 20.0;
                b.hardness = 0.2;
                b.flow = 0.35;
                b.mode = "blend".into();
                b.taper = 0.0;
            }
            "glaze" => {
                b.size = 30.0;
                b.hardness = 0.15;
                b.flow = 0.08;
                b.mode = "glaze".into();
                b.taper = 0.1;
            }
            "light" => {
                b.size = 24.0;
                b.hardness = 0.15;
                b.flow = 0.08;
                b.mode = "light".into();
            }
            "glow" => {
                b.size = 30.0;
                b.hardness = 0.0;
                b.flow = 0.05;
                b.mode = "glow".into();
                b.taper = 0.0;
            }
            "eraser" => {
                b.hardness = 0.6;
                b.flow = 0.8;
                b.mode = "erase".into();
            }
            _ => {}
        }
        b
    }

    /// Resolve a brush given as a preset name or `{preset, ...overrides}`.
    pub fn resolve(v: &serde_json::Value) -> Result<BrushSpec, String> {
        match v {
            serde_json::Value::String(name) => Ok(BrushSpec::preset(name)),
            serde_json::Value::Object(o) => {
                let name = o.get("preset").and_then(|p| p.as_str()).unwrap_or("round");
                let mut base = serde_json::to_value(BrushSpec::preset(name)).unwrap();
                crate::ops::merge(&mut base, v);
                serde_json::from_value(base).map_err(|e| format!("brush: {e}"))
            }
            serde_json::Value::Null => Ok(BrushSpec::default()),
            _ => Err("brush must be a preset name or an object".into()),
        }
    }
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Average premultiplied color under a disc.
fn sample(buf: &Buf, cx: f32, cy: f32, r: f32) -> [f32; 4] {
    let mut acc = [0.0f32; 4];
    let mut n = 0.0;
    let r = r.max(1.0);
    let step = (r / 2.5).max(1.0);
    let mut y = cy - r;
    while y <= cy + r {
        let mut x = cx - r;
        while x <= cx + r {
            if (x - cx).powi(2) + (y - cy).powi(2) <= r * r {
                let (xi, yi) = (x as isize, y as isize);
                if xi >= 0 && yi >= 0 && (xi as usize) < buf.w && (yi as usize) < buf.h {
                    let p = buf.px[yi as usize * buf.w + xi as usize];
                    for c in 0..4 {
                        acc[c] += p[c];
                    }
                }
                n += 1.0;
            }
            x += step;
        }
        y += step;
    }
    if n > 0.0 {
        for v in acc.iter_mut() {
            *v /= n;
        }
    }
    acc
}

/// Dabs covering at least this many pixels are painted on several cores.
const PAR_DAB_PX: usize = 1200;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Paint,
    Erase,
    Smudge,
    Blend,
    Glaze,
    Light,
    Glow,
}

#[derive(Clone, Copy, PartialEq)]
enum Tex {
    None,
    Bristle,
    Canvas,
    Chalk,
    Grain,
}

/// Paint strokes (points in buffer pixels: x, y, pressure) into the buffer.
pub fn paint_strokes(buf: &mut Buf, strokes: &[Vec<[f32; 3]>], brush: &BrushSpec, color: Color, scale: f32, seed: u32) {
    let base = color.f32();
    let mut rng = Rng::new(seed ^ 0xb7);
    let (w, h) = (buf.w, buf.h);
    let mode = match brush.mode.as_str() {
        "erase" => Mode::Erase,
        "smudge" => Mode::Smudge,
        "blend" => Mode::Blend,
        "glaze" => Mode::Glaze,
        "light" => Mode::Light,
        "glow" => Mode::Glow,
        _ => Mode::Paint,
    };
    let tex = if brush.texture.is_empty() || brush.texture_amount <= 0.0 {
        Tex::None
    } else {
        match brush.texture.as_str() {
            "bristle" => Tex::Bristle,
            "canvas" => Tex::Canvas,
            "chalk" => Tex::Chalk,
            _ => Tex::Grain,
        }
    };
    for (si, raw) in strokes.iter().enumerate() {
        if raw.is_empty() {
            continue;
        }
        // stroke path with pressure, optionally smoothed
        let pts: Vec<[f32; 3]> = if brush.smooth && raw.len() >= 3 {
            let xy: Vec<P> = raw.iter().map(|p| [p[0], p[1]]).collect();
            let pr: Vec<P> = raw.iter().enumerate().map(|(i, p)| [i as f32, if p[2] > 0.0 { p[2] } else { 1.0 }]).collect();
            let c = catmull_rom(&xy, false, 5);
            let pc = catmull_rom(&pr, false, 5);
            c.iter().zip(pc.iter()).map(|(a, b)| [a[0], a[1], b[1].clamp(0.02, 1.0)]).collect()
        } else {
            raw.iter().map(|p| [p[0], p[1], if p[2] > 0.0 { p[2] } else { 1.0 }]).collect()
        };
        let mut acc = vec![0.0f32; pts.len()];
        for i in 1..pts.len() {
            acc[i] = acc[i - 1] + ((pts[i][0] - pts[i - 1][0]).powi(2) + (pts[i][1] - pts[i - 1][1]).powi(2)).sqrt();
        }
        let total = *acc.last().unwrap();
        // per-stroke color variation like real paint
        let cj = brush.color_jitter;
        let mut carried = if cj > 0.0 {
            let k = 1.0 + rng.range(-cj, cj) * 2.0;
            let hshift = rng.range(-cj, cj);
            [(base[0] * k + hshift).clamp(0.0, 1.0), (base[1] * k).clamp(0.0, 1.0), (base[2] * k - hshift).clamp(0.0, 1.0)]
        } else {
            [base[0], base[1], base[2]]
        };
        let mut carried_a = base[3];
        let loaded = carried;
        let stroke_seed = seed.wrapping_add(si as u32 * 7919);
        if brush.mode == "smudge" {
            let p = &pts[0];
            let s = sample(buf, p[0], p[1], brush.size * scale * 0.3);
            if s[3] > 0.0 {
                carried = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
            }
            carried_a = s[3];
        }
        let mut dist = 0.0f32;
        let mut seg = 0usize;
        loop {
            // position along the path
            while seg + 1 < pts.len() && acc[seg + 1] < dist {
                seg += 1;
            }
            if seg + 1 >= pts.len() && dist > total {
                break;
            }
            let (a, b) = if pts.len() == 1 { (pts[0], pts[0]) } else { (pts[seg], pts[(seg + 1).min(pts.len() - 1)]) };
            let sl = (acc[(seg + 1).min(pts.len() - 1)] - acc[seg]).max(1e-6);
            let t = ((dist - acc[seg]) / sl).clamp(0.0, 1.0);
            let (x, y, p) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t);
            let dir = [b[0] - a[0], b[1] - a[1]];
            let u = if total > 0.0 { dist / total } else { 0.5 };
            let tp = if brush.taper > 0.0 {
                let e = brush.taper;
                let mut k: f32 = 1.0;
                if u < e {
                    k = k.min((u / e).powf(0.6));
                }
                if u > 1.0 - e {
                    k = k.min(((1.0 - u) / e).powf(0.6));
                }
                k.max(0.05)
            } else {
                1.0
            };
            let pr_size = 1.0 - brush.size_pressure + brush.size_pressure * p;
            let r = (brush.size * 0.5 * scale * pr_size * tp * (1.0 + brush.size_jitter * rng.range(-1.0, 1.0))).max(0.35);
            let pr_op = 1.0 - brush.opacity_pressure + brush.opacity_pressure * p;
            let flow = (brush.flow * pr_op * brush.opacity).clamp(0.0, 1.0);
            let jx = brush.jitter * brush.size * scale * rng.range(-0.5, 0.5);
            let jy = brush.jitter * brush.size * scale * rng.range(-0.5, 0.5);
            let (cx, cy) = (x + jx, y + jy);
            let ang = if brush.follow && (dir[0] != 0.0 || dir[1] != 0.0) { dir[1].atan2(dir[0]) } else { brush.angle.to_radians() };
            let (sa, ca) = ang.sin_cos();
            let ry = r * brush.roundness.clamp(0.05, 1.0);
            // wet paint: the brush picks up what's under it as it travels (rates are per brush
            // diameter, so they don't depend on dab spacing) and keeps some of its own load
            let travel = ((r * 2.0 * brush.spacing.max(0.01)).max(0.35) / (r * 2.0)).min(1.0);
            if brush.wet > 0.0 && brush.mode == "paint" {
                let s = sample(buf, cx, cy, r * 0.6);
                if s[3] > 0.01 {
                    let under = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
                    let pick = 1.0 - (1.0 - brush.wet * 0.45 * s[3]).max(0.0).powf(travel);
                    carried = mix3(carried, under, pick);
                }
                let reload = 1.0 - (1.0f32 - 0.3).powf(travel);
                carried = mix3(carried, loaded, reload);
            }
            let blend_avg = if brush.mode == "blend" { Some(sample(buf, cx, cy, r)) } else { None };
            // tight box around the (possibly rotated, oval) dab
            let ex = ((r * ca).powi(2) + (ry * sa).powi(2)).sqrt();
            let ey = ((r * sa).powi(2) + (ry * ca).powi(2)).sqrt();
            let (x0, x1) = (((cx - ex - 1.0).floor().max(0.0)) as usize, ((cx + ex + 1.0).ceil() as isize).clamp(0, w as isize) as usize);
            let (y0, y1) = (((cy - ey - 1.0).floor().max(0.0)) as usize, ((cy + ey + 1.0).ceil() as isize).clamp(0, h as isize) as usize);
            let hard = brush.hardness.clamp(0.0, 0.99);
            let tex_amount = brush.texture_amount;
            // one row of the dab; rows are independent, so big dabs split across cores
            let row = |py: usize, line: &mut [[f32; 4]]| {
                for (px, q) in line.iter_mut().enumerate().take(x1).skip(x0) {
                    let dx = px as f32 + 0.5 - cx;
                    let dy = py as f32 + 0.5 - cy;
                    let along = dx * ca + dy * sa;
                    let across = -dx * sa + dy * ca;
                    let d2 = (along / r).powi(2) + (across / ry).powi(2);
                    if d2 >= 1.0 {
                        continue;
                    }
                    let d = d2.sqrt();
                    let mut m = if d <= hard { 1.0 } else { smoothstep(1.0, hard, d) };
                    if tex != Tex::None {
                        let (sx, sy) = (px as f32 / scale, py as f32 / scale);
                        let t = match tex {
                            // bristles: streaks across the stroke that stay put along it
                            Tex::Bristle => {
                                let v = across / scale / (brush.size * 0.07).max(0.4);
                                0.5 + 0.5 * noise1(v + stroke_seed as f32 * 0.37, stroke_seed)
                            }
                            Tex::Canvas => 0.5 + 0.25 * ((sx * 1.3).sin() * (sy * 1.3).sin()) + 0.25 * value_noise2(sx / 1.5, sy / 1.5, 9),
                            Tex::Chalk => smoothstep(-0.35, 0.25, value_noise2(sx / 1.1, sy / 1.1, 3) * 0.6 + value_noise2(sx / 4.0, sy / 4.0, 5) * 0.5),
                            _ => 0.5 + 0.5 * value_noise2(sx / 0.9, sy / 0.9, 11),
                        };
                        m *= 1.0 - tex_amount * (1.0 - t);
                    }
                    let k = (m * flow).clamp(0.0, 1.0);
                    if k <= 0.0 {
                        continue;
                    }
                    match mode {
                        Mode::Erase => {
                            for c in q.iter_mut() {
                                *c *= 1.0 - k;
                            }
                        }
                        Mode::Smudge => {
                            let src = [carried[0] * carried_a, carried[1] * carried_a, carried[2] * carried_a, carried_a];
                            for c in 0..4 {
                                q[c] += (src[c] - q[c]) * k;
                            }
                        }
                        Mode::Blend => {
                            if let Some(avg) = blend_avg {
                                for c in 0..4 {
                                    q[c] += (avg[c] - q[c]) * k * 0.6;
                                }
                            }
                        }
                        Mode::Glaze => {
                            for c in 0..3 {
                                q[c] *= 1.0 - k * (1.0 - carried[c]);
                            }
                        }
                        Mode::Light => {
                            let a = q[3];
                            if a < 0.02 {
                                // nothing to lighten (e.g. an empty clip layer): lay the light
                                // down as translucent paint so it isn't silently lost
                                let ka = k * 0.6;
                                for c in 0..3 {
                                    q[c] = carried[c] * ka + q[c] * (1.0 - ka);
                                }
                                q[3] = ka + q[3] * (1.0 - ka);
                            } else {
                                for c in 0..3 {
                                    q[c] += (a - q[c]) * carried[c] * k;
                                }
                            }
                        }
                        Mode::Glow => {
                            for c in 0..3 {
                                q[c] = (q[c] + carried[c] * k).min(1.0);
                            }
                            q[3] = (q[3] + k * 0.5).min(1.0);
                            for c in 0..3 {
                                q[c] = q[c].min(q[3]);
                            }
                        }
                        Mode::Paint => {
                            let ka = k * carried_a;
                            for c in 0..3 {
                                q[c] = carried[c] * ka + q[c] * (1.0 - ka);
                            }
                            q[3] = ka + q[3] * (1.0 - ka);
                        }
                    }
                }
            };
            if x1 > x0 && y1 > y0 {
                let rows = &mut buf.px[y0 * w..y1 * w];
                if (x1 - x0) * (y1 - y0) >= PAR_DAB_PX {
                    use rayon::prelude::*;
                    rows.par_chunks_mut(w).enumerate().for_each(|(j, line)| row(y0 + j, line));
                } else {
                    for (j, line) in rows.chunks_mut(w).enumerate() {
                        row(y0 + j, line);
                    }
                }
            }
            if brush.mode == "smudge" {
                // the brush keeps picking up and dragging paint
                let s = sample(buf, cx, cy, r * 0.5);
                let k = 1.0 - (1.0f32 - 0.4).powf(travel);
                if s[3] > 0.0 {
                    carried = mix3(carried, [s[0] / s[3], s[1] / s[3], s[2] / s[3]], k);
                }
                carried_a += (s[3] - carried_a) * k;
            }
            let step = (r * 2.0 * brush.spacing.max(0.01)).max(0.35);
            if total <= 0.0 {
                break;
            }
            dist += step;
            if dist > total + step * 0.5 {
                break;
            }
            let _ = PI;
        }
    }
}

/// Make agent-written strokes feel hand-made: natural pressure curve where none was
/// given, a little wobble and speed variation.
pub fn humanize(strokes: &mut [Vec<[f32; 3]>], amount: f32, seed: u32) {
    let mut rng = Rng::new(seed ^ 0x4a);
    for (si, s) in strokes.iter_mut().enumerate() {
        let n = s.len();
        if n == 0 {
            continue;
        }
        let no_pressure = s.iter().all(|p| p[2] <= 0.0 || (p[2] - 1.0).abs() < 1e-6);
        // densify long segments so the wobble can bend them
        let mut dense: Vec<[f32; 3]> = vec![s[0]];
        for i in 1..n {
            let (a, b) = (s[i - 1], s[i]);
            let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let k = (l / 6.0).ceil().max(1.0) as usize;
            for j in 1..=k {
                let t = j as f32 / k as f32;
                dense.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]);
            }
        }
        let m = dense.len();
        let phase = rng.f() * 100.0;
        let mut along = 0.0;
        for i in 0..m {
            if i > 0 {
                along += ((dense[i][0] - dense[i - 1][0]).powi(2) + (dense[i][1] - dense[i - 1][1]).powi(2)).sqrt();
            }
            let t = if m > 1 { i as f32 / (m - 1) as f32 } else { 0.5 };
            let prev = dense[i.saturating_sub(1)];
            let next = dense[(i + 1).min(m - 1)];
            let (dx, dy) = (next[0] - prev[0], next[1] - prev[1]);
            let l = (dx * dx + dy * dy).sqrt().max(1e-6);
            let (nx, ny) = (-dy / l, dx / l);
            let pin = (t.min(1.0 - t) * 6.0).min(1.0);
            let wob = noise1(along / 22.0 + phase, seed.wrapping_add(si as u32)) * amount * 1.4 * pin;
            dense[i][0] += nx * wob;
            dense[i][1] += ny * wob;
            if no_pressure {
                // press in, ride, lift off — with a little tremor
                let p = (PI * t).sin().max(0.0).powf(0.45) * 0.85 + 0.15 + noise1(along / 9.0 + phase, 77) * 0.08 * amount;
                dense[i][2] = p.clamp(0.05, 1.0);
            }
        }
        *s = dense;
    }
}

// ---------------------------------------------------------------- form painter

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FormParams {
    /// Light direction (degrees, 120 = from top-left) and elevation.
    pub angle: f32,
    pub elevation: f32,
    pub shadow: Color,
    pub light: Color,
    pub highlight: Color,
    /// Reflected light on the shadow side (bounce from the ground).
    pub reflect: Option<Color>,
    /// Main brush size in px (0 = auto from the form size).
    pub size: f32,
    /// Stroke density multiplier.
    pub density: f32,
    /// Stroke length multiplier.
    pub length: f32,
    /// contour (around the form) | cross (across it) | loose (painterly mix)
    pub direction: String,
    /// Brush preset for the passes.
    pub brush: String,
    /// Soften band edges with blender strokes (0..1).
    pub blend: f32,
    /// How much of the form is in shadow (0..1).
    pub shadow_amount: f32,
    pub seed: u32,
    /// Lay a smooth rendered value base (form_light effect on the mask layer) before the strokes,
    /// like a painter's blocked-in gradient. Strokes then add texture and accents.
    pub base: bool,
    /// Opacity multiplier for the stroke passes.
    pub stroke_opacity: f32,
    /// Paint the bloom + crisp highlight cluster (turn off for matte materials like velvet).
    pub highlights: bool,
}

impl Default for FormParams {
    fn default() -> Self {
        FormParams {
            angle: 120.0,
            elevation: 40.0,
            shadow: Color([60, 30, 90, 255]),
            light: Color([255, 240, 210, 255]),
            highlight: Color([255, 255, 255, 255]),
            reflect: None,
            size: 0.0,
            density: 1.0,
            length: 1.0,
            direction: "contour".into(),
            brush: "oil".into(),
            blend: 0.5,
            shadow_amount: 0.5,
            seed: 1,
            base: true,
            stroke_opacity: 0.55,
            highlights: true,
        }
    }
}

pub struct Pass {
    pub name: &'static str,
    pub color: Color,
    pub brush: BrushSpec,
    pub strokes: Vec<Vec<[f32; 3]>>,
}

/// Plan the strokes a painter would use to model a form, from its silhouette alpha
/// (sprite px, `w`×`h`). Returns passes in painting order.
pub fn form_passes(alpha: &[f32], w: usize, h: usize, fp: &FormParams) -> Vec<Pass> {
    let inside: Vec<bool> = alpha.iter().map(|&a| a >= 0.5).collect();
    let area = inside.iter().filter(|b| **b).count();
    if area < 16 {
        return vec![];
    }
    let outside: Vec<bool> = inside.iter().map(|b| !b).collect();
    let d = distance_to(&outside, w, h);
    let dmax = d.iter().cloned().fold(0.0f32, f32::max).max(1.0);
    // rounded volume: height rises like a dome from the edge
    let hgt: Vec<f32> = d.iter().map(|v| {
        let t = (v / (dmax * 0.95)).min(1.0);
        (1.0 - (1.0 - t).powi(2)).max(0.0).sqrt() * dmax
    }).collect();
    let hgt = blur(&hgt, w, h, 2.0);
    let ds = blur(&d, w, h, 2.0);
    let l = crate::effects::light_dir(fp.angle, fp.elevation);
    let at = |v: &Vec<f32>, x: f32, y: f32| -> f32 {
        let xi = (x as isize).clamp(0, w as isize - 1) as usize;
        let yi = (y as isize).clamp(0, h as isize - 1) as usize;
        v[yi * w + xi]
    };
    let grad = |v: &Vec<f32>, x: f32, y: f32| -> [f32; 2] {
        [(at(v, x + 1.0, y) - at(v, x - 1.0, y)) * 0.5, (at(v, x, y + 1.0) - at(v, x, y - 1.0)) * 0.5]
    };
    let lit = |x: f32, y: f32| -> f32 {
        let g = grad(&hgt, x, y);
        let n = [-g[0], -g[1], 1.0];
        let m = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / m
    };
    let is_in = |x: f32, y: f32| -> bool {
        x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h && inside[y as usize * w + x as usize]
    };
    let size = if fp.size > 0.0 { fp.size } else { (dmax * 0.55).clamp(4.0, 60.0) };
    let mut rng = Rng::new(fp.seed ^ 0xf0f0);
    // lit values of a flat top vs. the extremes, to place bands relative to this form
    let flat = l[2];
    let sh_t = flat - 0.18 - (fp.shadow_amount - 0.5) * 0.5;

    // follow the form: contour = tangent to the distance field, cross = along it
    let trace = |rng: &mut Rng, x0: f32, y0: f32, len: f32, band: &dyn Fn(f32) -> bool| -> Vec<[f32; 3]> {
        let mut pts = vec![];
        let (mut x, mut y) = (x0, y0);
        let step = (size * 0.35).max(1.0);
        let mut prev: Option<[f32; 2]> = None;
        let mode = fp.direction.as_str();
        let twist = rng.range(-0.35, 0.35);
        let n = ((len / step) as usize).max(2);
        for _ in 0..n {
            if !is_in(x, y) {
                break;
            }
            pts.push([x, y, 1.0]);
            let g = grad(&ds, x, y);
            let gl = (g[0] * g[0] + g[1] * g[1]).sqrt();
            let mut dir = if gl < 1e-4 {
                prev.unwrap_or([1.0, 0.0])
            } else {
                let (gx, gy) = (g[0] / gl, g[1] / gl);
                match mode {
                    "cross" => [gx, gy],
                    "loose" => {
                        let a: f32 = twist * 2.2;
                        let (s, c) = a.sin_cos();
                        [-gy * c - gx * s, gx * c - gy * s]
                    }
                    _ => {
                        let (s, c) = (twist * 0.5).sin_cos();
                        [-gy * c - gx * s, gx * c - gy * s]
                    }
                }
            };
            if let Some(p) = prev {
                if dir[0] * p[0] + dir[1] * p[1] < 0.0 {
                    dir = [-dir[0], -dir[1]];
                }
                // inertia: real strokes don't turn on a dime
                dir = [p[0] * 0.55 + dir[0] * 0.45, p[1] * 0.55 + dir[1] * 0.45];
                let m = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(1e-6);
                dir = [dir[0] / m, dir[1] / m];
            }
            prev = Some(dir);
            x += dir[0] * step;
            y += dir[1] * step;
            if !band(lit(x, y)) && pts.len() > 2 {
                break;
            }
        }
        // natural pressure: press, ride, lift
        let m = pts.len();
        for (i, p) in pts.iter_mut().enumerate() {
            let t = if m > 1 { i as f32 / (m - 1) as f32 } else { 0.5 };
            p[2] = ((PI * t).sin().max(0.0).powf(0.5) * 0.8 + 0.2).clamp(0.05, 1.0);
        }
        pts
    };

    let seeds = |rng: &mut Rng, count: usize, band: &dyn Fn(f32, f32, f32) -> bool| -> Vec<[f32; 2]> {
        let mut out = vec![];
        let mut tries = 0;
        while out.len() < count && tries < count * 60 {
            tries += 1;
            let (x, y) = (rng.f() * w as f32, rng.f() * h as f32);
            if is_in(x, y) && band(x, y, lit(x, y)) {
                out.push([x, y]);
            }
        }
        out
    };

    let so = fp.stroke_opacity.clamp(0.0, 1.0);
    let brush_of = |name: &str, sz: f32, opacity: f32| -> BrushSpec {
        let mut b = BrushSpec::preset(name);
        b.size = sz;
        b.opacity = opacity * so;
        // a smooth base is underneath: strokes can be longer and calmer
        if fp.base {
            b.texture_amount *= 0.7;
            b.wet = (b.wet + 0.15).min(0.6);
        }
        b
    };
    let density = fp.density.max(0.05);
    let n_for = |frac: f32, sz: f32| -> usize { ((area as f32 * frac / (sz * sz) * 2.2 * density) as usize).clamp(3, 900) };
    let mut passes = vec![];

    // 1. shadow mass
    {
        let sz = size;
        let mut st = vec![];
        let band = |v: f32| v < sh_t + 0.08;
        for s in seeds(&mut rng, n_for(0.5, sz), &|_, _, v| v < sh_t) {
            let len = sz * rng.range(2.0, 4.5) * fp.length;
            let t = trace(&mut rng, s[0], s[1], len, &band);
            if t.len() >= 2 {
                st.push(t);
            }
        }
        passes.push(Pass { name: "shadow", color: fp.shadow, brush: brush_of(&fp.brush, sz, 0.55), strokes: st });
    }
    // 2. core shadow + occlusion: darkest, near the terminator and the far edge
    {
        let sz = size * 0.6;
        let mut st = vec![];
        let band = |v: f32| v < sh_t - 0.05;
        for s in seeds(&mut rng, n_for(0.25, sz), &|_, _, v| v < sh_t - 0.12) {
            let len = sz * rng.range(2.0, 4.0) * fp.length;
            let t = trace(&mut rng, s[0], s[1], len, &band);
            if t.len() >= 2 {
                st.push(t);
            }
        }
        passes.push(Pass { name: "core_shadow", color: fp.shadow.deepen(0.45), brush: brush_of(&fp.brush, sz, 0.5), strokes: st });
    }
    // 3. reflected light along the shadow-side rim
    if let Some(rc) = fp.reflect {
        let sz = size * 0.35;
        let mut st = vec![];
        let band = |v: f32| v < sh_t + 0.05;
        let rim = |x: f32, y: f32, v: f32| v < sh_t && at(&d, x, y) < size * 0.5;
        let mut fp2 = fp.clone();
        fp2.direction = "contour".into();
        for s in seeds(&mut rng, n_for(0.12, sz), &rim) {
            let len = sz * rng.range(3.0, 6.0) * fp.length;
            let t = trace(&mut rng, s[0], s[1], len, &band);
            if t.len() >= 2 {
                st.push(t);
            }
        }
        passes.push(Pass { name: "reflected_light", color: rc, brush: brush_of(&fp.brush, sz, 0.35), strokes: st });
    }
    // 4. light planes
    {
        let sz = size * 0.8;
        let mut st = vec![];
        let lt = flat + 0.12;
        let band = move |v: f32| v > lt - 0.06;
        for s in seeds(&mut rng, n_for(0.4, sz), &move |_, _, v| v > lt) {
            let len = sz * rng.range(1.8, 3.8) * fp.length;
            let t = trace(&mut rng, s[0], s[1], len, &band);
            if t.len() >= 2 {
                st.push(t);
            }
        }
        passes.push(Pass { name: "light", color: fp.light, brush: brush_of(&fp.brush, sz, 0.5), strokes: st });
    }
    // 5. blend: soften where bands meet, like dragging a dry brush over them
    if fp.blend > 0.0 {
        let sz = size * 1.1;
        let mut st = vec![];
        for s in seeds(&mut rng, ((n_for(0.5, sz) as f32) * fp.blend) as usize, &|_, _, v| (v - sh_t).abs() < 0.12 || (v - flat - 0.12).abs() < 0.08) {
            let len = sz * rng.range(1.5, 3.0);
            let t = trace(&mut rng, s[0], s[1], len, &|_| true);
            if t.len() >= 2 {
                st.push(t);
            }
        }
        let mut b = BrushSpec::preset("blender");
        b.size = sz;
        b.flow = 0.3 * fp.blend.min(1.0);
        passes.push(Pass { name: "blend", color: Color::WHITE, brush: b, strokes: st });
    }
    // 6. highlights: one confident cluster where the light hits hardest
    {
        // find the brightest spot of the form
        let (mut best, mut bx, mut by) = (f32::MIN, 0.0f32, 0.0f32);
        let stepg = (w.max(h) / 96).max(1);
        for y in (0..h).step_by(stepg) {
            for x in (0..w).step_by(stepg) {
                if inside[y * w + x] && d[y * w + x] > size * 0.4 {
                    let v = lit(x as f32, y as f32);
                    if v > best {
                        best = v;
                        bx = x as f32;
                        by = y as f32;
                    }
                }
            }
        }
        if best > f32::MIN && fp.highlights {
            // soft bloom of light first
            let mut glow = BrushSpec::preset("soft");
            glow.size = size * 2.2;
            glow.flow = 0.05;
            glow.mode = "light".into();
            let bloom = vec![vec![[bx - size * 0.4, by - size * 0.1, 0.8], [bx + size * 0.4, by + size * 0.1, 0.8]]];
            passes.push(Pass { name: "bloom", color: fp.light, brush: glow, strokes: bloom });
            // then a few crisp strokes curving along the form, plus a sharp dot
            let sz = (size * 0.3).max(2.0);
            let mut st = vec![];
            let ht = best - 0.12;
            let band = move |v: f32| v > ht - 0.08;
            for _ in 0..(3.0 * density.sqrt()).round().max(2.0) as usize {
                let (x, y) = (bx + rng.range(-size, size) * 0.5, by + rng.range(-size, size) * 0.4);
                if !is_in(x, y) {
                    continue;
                }
                let len = sz * rng.range(2.5, 4.5);
                let t = trace(&mut rng, x, y, len, &band);
                if t.len() >= 2 {
                    st.push(t);
                }
            }
            st.push(vec![[bx - sz * 0.3, by - sz * 0.2, 0.9], [bx + sz * 0.3, by + sz * 0.15, 0.9]]);
            let mut b = brush_of(if fp.brush == "oil" { "gouache" } else { &fp.brush }, sz, 0.95 / so.max(0.3));
            b.hardness = 0.75;
            b.wet = 0.08;
            passes.push(Pass { name: "highlight", color: fp.highlight, brush: b, strokes: st });
        }
    }
    passes
}

/// Stroke stabilizer ("lazy rope" plus smoothing), like the stabilization slider in paint apps.
///
/// The drawn point trails the pen on a rope of length `rope`: hand jitter shorter than the rope
/// is ignored and corners round off, and an exponential average on top smooths what is left.
/// Pressure is smoothed the same way. Call [`Stabilizer::finish`] when the pen lifts, so the
/// stroke still ends where the pen did.
#[derive(Clone, Debug)]
pub struct Stabilizer {
    rope: f32,
    alpha: f32,
    pos: Option<[f32; 3]>,
    out: Option<[f32; 3]>,
    last_raw: Option<[f32; 3]>,
}

impl Stabilizer {
    /// `strength` 0 (off) ..= 1 (heavy); `rope_max` is the rope length at full strength, in the
    /// same units as the points.
    pub fn new(strength: f32, rope_max: f32) -> Self {
        let s = strength.clamp(0.0, 1.0);
        Stabilizer { rope: s * rope_max.max(0.0), alpha: 1.0 - 0.8 * s, pos: None, out: None, last_raw: None }
    }

    /// Feed a raw pen sample; returns the stabilized point to draw, if the pen moved enough.
    pub fn push(&mut self, raw: [f32; 3]) -> Option<[f32; 3]> {
        self.last_raw = Some(raw);
        let Some(pos) = self.pos else {
            self.pos = Some(raw);
            self.out = Some(raw);
            return Some(raw);
        };
        let (dx, dy) = (raw[0] - pos[0], raw[1] - pos[1]);
        let d = (dx * dx + dy * dy).sqrt();
        let pressure = pos[2] + (raw[2] - pos[2]) * self.alpha;
        if d <= self.rope {
            self.pos = Some([pos[0], pos[1], pressure]);
            return None;
        }
        let k = (d - self.rope) / d;
        let moved = [pos[0] + dx * k, pos[1] + dy * k, pressure];
        self.pos = Some(moved);
        Some(self.smooth(moved))
    }

    fn smooth(&mut self, p: [f32; 3]) -> [f32; 3] {
        let o = match self.out {
            Some(o) => [o[0] + (p[0] - o[0]) * self.alpha, o[1] + (p[1] - o[1]) * self.alpha, o[2] + (p[2] - o[2]) * self.alpha],
            None => p,
        };
        self.out = Some(o);
        o
    }

    /// Pen lifted: the points that carry the stroke from where it trails to where the pen is.
    pub fn finish(&mut self) -> Vec<[f32; 3]> {
        let (Some(end), Some(mut o)) = (self.last_raw, self.out) else { return vec![] };
        let mut tail = vec![];
        for _ in 0..64 {
            let d = ((end[0] - o[0]).powi(2) + (end[1] - o[1]).powi(2)).sqrt();
            if d < 0.5 {
                break;
            }
            let t = self.alpha.max(0.35);
            o = [o[0] + (end[0] - o[0]) * t, o[1] + (end[1] - o[1]) * t, o[2] + (end[2] - o[2]) * t];
            tail.push(o);
        }
        if tail.last().is_none_or(|l| (l[0] - end[0]).abs() > 1e-3 || (l[1] - end[1]).abs() > 1e-3) {
            tail.push([end[0], end[1], o[2]]);
        }
        self.out = Some(o);
        tail
    }
}

/// Run a whole stroke through a [`Stabilizer`] (for strokes that arrive all at once, e.g. from an
/// agent). `rope_max` is usually around the brush size.
pub fn stabilize_stroke(points: &[[f32; 3]], strength: f32, rope_max: f32) -> Vec<[f32; 3]> {
    if strength <= 0.0 || points.len() < 3 {
        return points.to_vec();
    }
    let mut s = Stabilizer::new(strength, rope_max);
    let mut out: Vec<[f32; 3]> = points.iter().filter_map(|p| s.push(*p)).collect();
    out.extend(s.finish());
    out
}

/// Pen pressure response curve: `gamma` < 1 makes light pressure count for more (soft feel),
/// > 1 needs a firmer press (hard feel). Input and output 0..1.
pub fn pressure_curve(p: f32, gamma: f32) -> f32 {
    p.clamp(0.0, 1.0).powf(gamma.clamp(0.2, 5.0))
}

/// Pressure from pen speed, for mice and pens without pressure: `amount` < 0 thins fast
/// strokes (like ink), > 0 thickens them. `speed` in screen px per second.
pub fn speed_pressure(pressure: f32, speed: f32, amount: f32) -> f32 {
    let fast = (speed / 2500.0).clamp(0.0, 1.0);
    (pressure * (1.0 + amount.clamp(-1.0, 1.0) * fast * 0.75)).clamp(0.05, 1.0)
}
