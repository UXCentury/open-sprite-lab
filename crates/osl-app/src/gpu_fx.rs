//! Layer / item / post effects on the GPU (wgpu compute), so effect-heavy sprites — every
//! material is an effect stack — stay on the GPU canvas instead of falling back to tiny-skia.
//!
//! A tile (an item's, a layer's or the whole sprite's pixels, padded by how far its effects
//! reach) is rasterized by Vello, loaded into a float premultiplied buffer like the CPU `Buf`,
//! run through ports of `osl_core::effects` (`gpu_fx.wgsl`), and stored to an 8-bit texture
//! that Vello draws as an image. The building blocks match the CPU exactly where it matters:
//! the exact (Felzenszwalb) distance transform, zero-padded triple box blur, the same noise
//! hashes and RNG, and per-buffer stats (bounds, centroid) reduced on the GPU, so nothing is
//! read back mid-stack. The CPU renderer stays the reference; `gpu_canvas`'s parity test
//! checks each ported effect against it.

use osl_core::effects;
use osl_core::model::{Color, Effect, Light, Paint};
use std::collections::HashMap;
use std::sync::Arc;
use vello::peniko::{Blob, ImageAlphaType, ImageData, ImageFormat};
use vello::wgpu;

const WGSL: &str = include_str!("gpu_fx.wgsl");

/// Largest tile the effect buffers are sized for (pixels). Bigger tiles render at a lower scale.
pub const MAX_TILE_PX: f32 = 4.0e6;

/// Can this effect run on the GPU?
pub fn supported(fx: &Effect) -> bool {
    match fx {
        Effect::Outline { .. }
        | Effect::Glow { .. }
        | Effect::InnerGlow { .. }
        | Effect::DropShadow { .. }
        | Effect::InnerShadow { .. }
        | Effect::Bevel { .. }
        | Effect::Noise { .. }
        | Effect::Texture { .. }
        | Effect::RimLight { .. }
        | Effect::Fresnel { .. }
        | Effect::Nebula { .. }
        | Effect::Core { .. }
        | Effect::Glitter { .. }
        | Effect::Sparkle { .. }
        | Effect::Emboss { .. }
        | Effect::Relief { .. }
        | Effect::FormLight { .. }
        | Effect::Gemstone { .. }
        | Effect::Gloss { .. }
        | Effect::Bloom { .. }
        | Effect::Sharpen { .. }
        | Effect::Blur { .. }
        | Effect::ColorAdjust { .. }
        | Effect::CelShade { .. }
        | Effect::Hatch { .. }
        | Effect::Extrude { .. } => true,
        Effect::GradientMap { stops, .. } => stops.len() <= MAX_STOPS,
        Effect::OutlineStack { rings, .. } => rings.len() <= 12,
        Effect::Metal { .. } => metal_stops(fx).len() <= MAX_STOPS,
        Effect::ColorOverlay { paint, .. } => paint_stops(paint).len() <= MAX_STOPS,
        _ => false,
    }
}

/// How far (sprite px) beyond what it is given an effect can paint or read, for content about
/// `extent` sprite px across, so tiles are padded enough that cropping never changes the result.
/// That covers every blur's whole window: a separable blur's intermediate passes spread past
/// the content, and a tile edge would cut that spread off.
pub fn reach(fx: &Effect, extent: f32) -> f32 {
    let blur = |r: f32| r.max(0.0) * 1.5 + 2.0;
    // height fields are smoothed by at least 1.2 px
    let smooth = 3.0;
    match fx {
        Effect::Outline { width, .. } => width + 2.0,
        Effect::Glow { radius, .. } | Effect::InnerGlow { radius, .. } | Effect::Bloom { radius, .. } | Effect::Blur { radius } => blur(*radius),
        Effect::DropShadow { dx, dy, blur: r, .. } | Effect::InnerShadow { dx, dy, blur: r, .. } => dx.abs() + dy.abs() + blur(*r),
        Effect::OutlineStack { rings, light, .. } => {
            let tot: f32 = rings.iter().filter(|r| !r.inner).map(|r| r.width).sum();
            // the light weight is blurred from a field that is non-zero outside the shape too,
            // so the tile must hold the whole blur window around the widest ring
            let weight_blur = if *light > 0.0 { blur((tot * 1.5).max(2.0)) } else { 0.0 };
            tot * (1.0 + light.max(0.0)) + weight_blur + 2.0
        }
        Effect::Sparkle { size, .. } => size + 2.0,
        Effect::Bevel { size, .. } => blur(size.max(1.0)),
        Effect::RimLight { width, softness, .. } => blur((width * (2.0 + 4.0 * softness.clamp(0.0, 1.0))).max(2.0)),
        Effect::Relief { size, width, blur: b, .. } => (width.unwrap_or(size * 0.45) * 1.8 + blur(b.unwrap_or(size * 1.2))).max(blur(size * 0.3) + smooth),
        // auto size: up to the deepest point, about half the form
        Effect::FormLight { size, .. } => blur(if *size > 0.0 { size * 0.35 } else { extent * 0.5 * 0.95 * 0.35 }) + smooth,
        Effect::Emboss { .. } | Effect::Metal { .. } => smooth,
        Effect::Sharpen { radius, .. } => blur(*radius),
        // facing() of the whole form: blurred by ~0.45 × its radius / 0.35 × its size
        Effect::CelShade { .. } => blur(extent * 0.25) + smooth,
        Effect::Hatch { .. } => blur(extent * 0.35 + 4.0) + smooth,
        Effect::Extrude { dx, dy, .. } => dx.abs() + dy.abs() + 2.0,
        _ => 1.0,
    }
}

/// Padding for a whole stack over content `bounds`.
pub fn stack_reach(fxs: &[Effect], bounds: [f32; 4]) -> f32 {
    let mut extent = (bounds[2] - bounds[0]).max(bounds[3] - bounds[1]).max(0.0);
    let mut pad = 0.0;
    for fx in fxs {
        let r = reach(fx, extent);
        pad += r;
        extent += 2.0 * r;
    }
    pad
}

const MAX_STOPS: usize = 16;

fn metal_stops(fx: &Effect) -> Vec<(f32, Color)> {
    let Effect::Metal { preset, color, bands, ramp, .. } = fx else { return vec![] };
    match (ramp, color) {
        (Some(r), _) if !r.is_empty() => r.clone(),
        (_, Some(c)) => effects::banded_ramp(*c, *bands),
        _ => effects::metal_ramp(preset),
    }
}

fn paint_stops(p: &Paint) -> Vec<(f32, Color)> {
    match p {
        Paint::Solid(c) => vec![(0.0, *c)],
        Paint::Linear { linear } => linear.stops.clone(),
        Paint::Radial { radial } => radial.stops.clone(),
    }
}

// ------------------------------------------------------------------ recording

#[derive(Clone, Copy)]
enum Disp {
    Px,
    Rows,
    Cols,
    One,
}

const P: usize = 256;

/// One dispatch list over one tile.
struct Rec {
    header: [f32; 8],
    w: u32,
    h: u32,
    cmds: Vec<(&'static str, Disp)>,
    params: Vec<[f32; P]>,
}

// stats slots (16 floats each) and registers (slot 15)
const REG_SZ: usize = 240;
const REG_SMOOTH: usize = 241;
fn reg(i: usize) -> f32 {
    -(i as f32) - 1.0
}

impl Rec {
    fn k(&mut self, name: &'static str, d: Disp, args: &[(usize, f32)]) {
        let mut p = [0.0f32; P];
        p[..8].copy_from_slice(&self.header);
        for (i, v) in args {
            p[*i] = *v;
        }
        self.cmds.push((name, d));
        self.params.push(p);
    }

    fn color(args: &mut Vec<(usize, f32)>, at: usize, c: Color) {
        let f = c.f32();
        for (k, v) in f.iter().enumerate() {
            args.push((at + k, *v));
        }
    }

    fn stops(args: &mut Vec<(usize, f32)>, stops: &[(f32, Color)]) {
        args.push((20, stops.len() as f32));
        for (k, (t, c)) in stops.iter().enumerate() {
            args.push((24 + k * 8, t.clamp(0.0, 1.0)));
            Self::color(args, 24 + k * 8 + 1, *c);
        }
    }

    fn channel(&mut self, dst: u32, mode: u32) {
        self.k("k_channel", Disp::Px, &[(8, dst as f32), (9, mode as f32)]);
    }

    /// Triple box blur `src` → `dst` (`tmp` must differ from both). `radius` in buffer px, or a
    /// register (`reg`).
    fn blur(&mut self, src: u32, dst: u32, tmp: u32, radius: f32) {
        let pass = |r: &mut Self, s: u32, d: u32, vertical: bool, radius: f32| {
            let args = [(8, s as f32), (9, d as f32), (10, radius), (11, vertical as u32 as f32)];
            if (0.0..24.0).contains(&radius) {
                // small window: sum it per pixel (fully parallel)
                r.k("k_box_px", Disp::Px, &args);
            } else {
                // wide (or form-sized) window: a running sum per line
                r.k("k_box", if vertical { Disp::Cols } else { Disp::Rows }, &args);
            }
        };
        if (0.0..0.5).contains(&radius) {
            if src != dst {
                // radius 0: a copy
                pass(self, src, dst, false, 0.0);
            }
            return;
        }
        let mut s = src;
        for _ in 0..3 {
            pass(self, s, tmp, false, radius);
            pass(self, tmp, dst, true, radius);
            s = dst;
        }
    }

    /// Exact distance to the nearest pixel of the set, into `field`. Set 0: alpha >= 0.5, 1: alpha < 0.5.
    fn edt(&mut self, field: u32, set: u32) {
        self.k("k_seed", Disp::Px, &[(8, field as f32), (9, set as f32)]);
        self.k("k_edt_cols", Disp::Cols, &[(8, field as f32)]);
        self.k("k_edt_rows", Disp::Rows, &[(8, field as f32)]);
    }

    /// Reduce a field (99 = alpha) into a stats slot: count / sums / bounds where value >= t
    /// (> t when strict), and its max / min.
    fn stats(&mut self, src: u32, t: f32, strict: bool, slot: usize) {
        self.k("k_rows", Disp::Rows, &[(8, src as f32), (9, t), (10, strict as u32 as f32)]);
        self.k("k_reduce", Disp::One, &[(8, slot as f32)]);
    }

    /// `effects::height_normals_smooth` into NV (uses F0 = distance to outside, F1, F2).
    fn normals(&mut self, size: f32, profile: &str, depth: f32, inset: bool, smooth: f32) {
        let prof = match profile {
            "smooth" => 1.0,
            "dome" => 2.0,
            "ridge" => 3.0,
            _ => 0.0,
        };
        self.edt(0, 1);
        self.k("k_height", Disp::Px, &[(8, 0.0), (9, 1.0), (10, size), (11, prof)]);
        self.blur(1, 1, 2, smooth);
        self.k("k_normals", Disp::Px, &[(8, 1.0), (9, depth * if inset { -1.0 } else { 1.0 })]);
    }

    /// `facing()` of the whole form into F1, sized by its pixel count (cel shade: 0.45 × its
    /// radius, hatch: 0.35 × √count); stats in slot 0.
    fn form_facing(&mut self, hatch: bool, angle: f32) {
        self.stats(99, 0.5, false, 0);
        self.k("k_form_size", Disp::One, &[(8, 0.0), (9, hatch as u32 as f32), (10, REG_SZ as f32)]);
        self.channel(1, 0);
        self.blur(1, 2, 3, reg(REG_SZ));
        self.k("k_facing", Disp::Px, &[(8, 2.0), (9, 1.0), (10, angle), (11, reg(REG_SZ))]);
    }

    /// `effects::apply` for one (already relit) effect.
    fn effect(&mut self, fx: &Effect, s: f32) {
        let mut a: Vec<(usize, f32)> = vec![];
        match fx {
            Effect::Outline { color, width } => {
                self.stats(99, 0.5, false, 0);
                self.edt(0, 0);
                a.extend([(8, 0.0), (14, 2.0), (15, 1.0), (16, width * s)]);
                Self::color(&mut a, 10, *color);
                self.k("k_cover", Disp::Px, &a);
            }
            Effect::Glow { color, radius, strength } => {
                self.channel(0, 0);
                self.blur(0, 1, 2, radius * s);
                a.extend([(8, 1.0), (9, strength * 2.0), (14, 0.0)]);
                Self::color(&mut a, 10, *color);
                self.k("k_cover", Disp::Px, &a);
            }
            Effect::InnerGlow { color, radius, strength } => {
                self.channel(0, 1);
                self.blur(0, 1, 2, radius * s);
                a.extend([(8, 1.0), (9, strength * 2.0), (14, 1.0)]);
                Self::color(&mut a, 10, *color);
                self.k("k_cover", Disp::Px, &a);
            }
            Effect::DropShadow { color, dx, dy, blur } | Effect::InnerShadow { color, dx, dy, blur } => {
                let inner = matches!(fx, Effect::InnerShadow { .. });
                self.channel(0, 0);
                let (ox, oy) = ((dx * s).round(), (dy * s).round());
                self.k("k_shift", Disp::Px, &[(8, 0.0), (9, 1.0), (10, ox), (11, oy), (12, inner as u32 as f32), (13, inner as u32 as f32)]);
                self.blur(1, 2, 3, blur * s);
                a.extend([(8, 2.0), (9, 1.0), (14, inner as u32 as f32)]);
                Self::color(&mut a, 10, *color);
                self.k("k_cover", Disp::Px, &a);
            }
            Effect::Bevel { size, angle, strength, highlight, shadow } => {
                let sz = size * s;
                self.channel(0, 0);
                self.blur(0, 1, 2, sz.max(1.0));
                self.k("k_facing", Disp::Px, &[(8, 1.0), (9, 0.0), (10, *angle), (11, sz)]);
                a.extend([(8, 0.0), (9, *strength)]);
                Self::color(&mut a, 12, *highlight);
                Self::color(&mut a, 16, *shadow);
                self.k("k_bevel", Disp::Px, &a);
            }
            Effect::ColorOverlay { paint, fit, mode, opacity } => {
                if *fit {
                    self.stats(99, 0.02, true, 1);
                }
                let mode = match mode.as_str() {
                    "multiply" => 1.0,
                    "screen" => 2.0,
                    "add" => 3.0,
                    "overlay" => 4.0,
                    "soft_light" => 5.0,
                    _ => 0.0,
                };
                a.extend([(9, *fit as u32 as f32), (10, mode), (11, *opacity), (12, 1.0)]);
                let solid = |a: &mut Vec<(usize, f32)>, c: Color| {
                    a.push((8, 0.0));
                    Self::stops(a, &[(0.0, c)]);
                };
                match paint {
                    Paint::Solid(c) => solid(&mut a, *c),
                    Paint::Linear { linear } if linear.stops.len() >= 2 && (linear.from[0] - linear.to[0]).hypot(linear.from[1] - linear.to[1]) > 1e-6 => {
                        a.extend([(8, 1.0), (16, linear.from[0]), (17, linear.from[1]), (18, linear.to[0]), (19, linear.to[1])]);
                        Self::stops(&mut a, &linear.stops);
                    }
                    Paint::Radial { radial } if radial.stops.len() >= 2 => {
                        a.extend([(8, 2.0), (16, radial.center[0]), (17, radial.center[1]), (18, radial.radius.max(0.01))]);
                        Self::stops(&mut a, &radial.stops);
                    }
                    p => solid(&mut a, paint_stops(p).first().map(|s| s.1).unwrap_or(p.base_color())),
                }
                self.k("k_overlay", Disp::Px, &a);
            }
            Effect::Noise { amount, scale: fs, seed } => {
                self.k("k_noise", Disp::Px, &[(8, *amount), (9, (fs * s).max(0.5)), (10, *seed as f32)]);
            }
            Effect::Texture { kind, scale: ts, angle, amount, color, seed } => {
                let kind = match kind.as_str() {
                    "wood" => 1.0,
                    "stone" => 2.0,
                    "fabric" => 3.0,
                    "leather" => 4.0,
                    _ => 0.0,
                };
                a.extend([(8, kind), (9, (ts * s).max(0.2)), (10, *angle), (11, *amount), (16, *seed as f32)]);
                Self::color(&mut a, 12, *color);
                self.k("k_texture", Disp::Px, &a);
            }
            Effect::RimLight { color, width, angle, softness, strength } => {
                let wpx = width * s;
                let soft = softness.clamp(0.0, 1.0);
                let fsize = (wpx * (2.0 + 4.0 * soft)).max(2.0);
                self.stats(99, 0.5, false, 2);
                self.edt(0, 1);
                self.channel(1, 0);
                self.blur(1, 2, 3, fsize.max(1.0));
                self.k("k_facing", Disp::Px, &[(8, 2.0), (9, 1.0), (10, *angle), (11, fsize)]);
                a.extend([(8, 0.0), (9, 1.0), (10, wpx), (11, *softness), (12, *strength), (20, 2.0)]);
                Self::color(&mut a, 16, *color);
                self.k("k_rim", Disp::Px, &a);
            }
            Effect::OutlineStack { rings, light, angle } => {
                let tot: f32 = rings.iter().filter(|r| !r.inner).map(|r| r.width * s).sum();
                self.stats(99, 0.5, false, 3);
                self.edt(0, 0);
                self.edt(1, 1);
                if *light > 0.0 {
                    self.k("k_ostack_raw", Disp::Px, &[(8, 0.0), (9, 2.0), (10, *angle)]);
                    self.blur(2, 2, 3, (tot * 1.5).max(2.0));
                }
                a.extend([(8, 0.0), (9, 1.0), (10, 2.0), (11, *light), (12, 3.0), (13, tot), (14, rings.len() as f32)]);
                for (k, r) in rings.iter().enumerate() {
                    let o = 16 + k * 12;
                    Self::color(&mut a, o, r.color);
                    Self::color(&mut a, o + 4, r.bottom.unwrap_or(r.color));
                    a.extend([(o + 8, r.width * s), (o + 9, r.inner as u32 as f32)]);
                }
                self.k("k_ostack", Disp::Px, &a);
            }
            Effect::Fresnel { center, width } => {
                self.stats(99, 0.5, false, 4);
                self.edt(0, 1);
                self.k("k_fresnel", Disp::Px, &[(8, 0.0), (9, (width * s).max(1.0)), (10, *center), (11, 4.0)]);
            }
            Effect::Nebula { color, core, arms, twist, scale: ns, amount, seed } => {
                self.stats(99, 0.5, false, 5);
                a.extend([(8, 5.0), (9, *arms as f32), (10, *twist), (11, *ns), (12, *amount), (13, *seed as f32)]);
                Self::color(&mut a, 16, *color);
                Self::color(&mut a, 20, core.unwrap_or(color.brighten(0.7)));
                self.k("k_nebula", Disp::Px, &a);
            }
            Effect::Core { color, width, strength } => {
                self.stats(99, 0.5, false, 6);
                self.edt(0, 1);
                a.extend([(8, 0.0), (9, (width * s).max(0.5)), (10, *strength), (16, 6.0)]);
                Self::color(&mut a, 12, *color);
                self.k("k_core", Disp::Px, &a);
            }
            Effect::Glitter { count, size, color, seed } => {
                self.k("k_glitter_place", Disp::One, &[(8, *count as f32), (9, size * s), (10, *seed as f32), (11, 7.0)]);
                a.push((8, 7.0));
                Self::color(&mut a, 12, *color);
                self.k("k_glitter", Disp::Px, &a);
            }
            Effect::Sparkle { count, size, color, threshold, seed } => {
                let base = (size * s).max(2.0);
                self.k("k_set", Disp::One, &[(8, 8.0 * 16.0), (9, 0.0)]);
                self.k("k_spark_keys", Disp::Px, &[(8, 0.0), (9, *threshold), (10, *seed as f32)]);
                for _ in 0..*count {
                    self.k("k_spark_rows", Disp::Rows, &[(8, 0.0), (9, base * 1.6), (11, 8.0)]);
                    self.k("k_spark_pick", Disp::One, &[(8, base), (9, *threshold), (11, 8.0)]);
                }
                a.push((8, 8.0));
                Self::color(&mut a, 12, *color);
                self.k("k_sparkle", Disp::Px, &a);
            }
            Effect::Emboss { size, profile, depth, angle, elevation, highlight, shadow, specular, shininess, inset } => {
                self.normals(size * s, profile, *depth, *inset, 1.2);
                a.extend([(8, *angle), (9, *elevation), (10, *specular), (11, *shininess), (20, 2.2), (21, 0.0)]);
                Self::color(&mut a, 12, *highlight);
                Self::color(&mut a, 16, *shadow);
                self.k("k_emboss", Disp::Px, &a);
            }
            Effect::Relief { size, depth, angle, elevation, highlight, shadow, specular, width, wall, blur: soft_r, soft } => {
                let sz = (size * s).max(0.5);
                self.channel(3, 0);
                self.normals(sz, "smooth", *depth, false, (sz * 0.3).max(1.2));
                a.extend([(8, *angle), (9, *elevation), (10, *specular), (11, 30.0), (20, 2.6), (21, 1.0)]);
                Self::color(&mut a, 12, *highlight);
                Self::color(&mut a, 16, *shadow);
                self.k("k_emboss", Disp::Px, &a);
                let l = effects::light_dir(*angle, *elevation);
                let m = (l[0] * l[0] + l[1] * l[1]).sqrt().max(1e-3);
                let away = [-l[0] / m, -l[1] / m];
                let ww = width.unwrap_or(size * 0.45) * s;
                let sr = soft_r.unwrap_or(size * 1.2) * s;
                for (k, r, c) in [(1.0, (0.6 * s).max(0.6), wall), (1.8, sr, soft)] {
                    self.k("k_shift_bilinear", Disp::Px, &[(8, 3.0), (9, 0.0), (10, away[0] * ww * k), (11, away[1] * ww * k)]);
                    self.blur(0, 1, 2, r);
                    let mut b = vec![(8, 1.0), (9, 1.0), (14, 0.0)];
                    Self::color(&mut b, 10, *c);
                    self.k("k_cover", Disp::Px, &b);
                }
            }
            Effect::FormLight { shadow, light, highlight, angle, elevation, size, occlusion, specular, shininess, amount } => {
                self.stats(99, 0.5, false, 9);
                self.edt(0, 1);
                self.stats(0, 0.0, false, 10);
                let sz = if *size > 0.0 { size * s } else { 0.0 };
                self.k("k_form_regs", Disp::One, &[(8, 10.0), (9, sz), (10, REG_SZ as f32), (11, REG_SMOOTH as f32)]);
                self.k("k_height", Disp::Px, &[(8, 0.0), (9, 1.0), (10, reg(REG_SZ)), (11, 2.0)]);
                self.blur(1, 1, 2, reg(REG_SMOOTH));
                self.k("k_normals", Disp::Px, &[(8, 1.0), (9, 1.0)]);
                a.extend([(8, 0.0), (9, *angle), (10, *elevation), (11, *occlusion), (12, *specular), (13, *shininess), (14, *amount), (15, REG_SZ as f32), (30, 9.0)]);
                Self::color(&mut a, 16, *shadow);
                Self::color(&mut a, 20, *light);
                Self::color(&mut a, 24, *highlight);
                self.k("k_form", Disp::Px, &a);
            }
            Effect::Gemstone { angle, glow, sparkles, seed } => {
                self.stats(99, 0.5, false, 11);
                self.edt(0, 1);
                self.k("k_gem_place", Disp::One, &[(8, 0.0), (9, 11.0), (10, *angle), (11, *sparkles as f32), (12, *seed as f32), (13, 12.0)]);
                self.k("k_gem", Disp::Px, &[(8, 0.0), (9, *glow), (10, *angle), (13, 12.0)]);
            }
            Effect::Metal { size, angle, detail, profile, specular, .. } => {
                self.stats(99, 0.5, false, 13);
                self.normals((size * s).max(1.0), profile, 1.0, false, 1.2);
                a.extend([(8, 13.0), (9, *angle), (10, *detail), (11, *specular)]);
                Self::stops(&mut a, &metal_stops(fx));
                self.k("k_metal", Disp::Px, &a);
            }
            Effect::Gloss { opacity, inset, height } => {
                self.stats(99, 0.5, false, 14);
                self.edt(0, 1);
                self.k("k_gloss", Disp::Px, &[(8, 0.0), (9, 14.0), (10, *opacity), (11, inset * s), (12, *height)]);
            }
            Effect::Bloom { threshold, radius, strength, tint } => {
                a.extend([(8, *threshold), (9, tint.is_some() as u32 as f32)]);
                Self::color(&mut a, 12, tint.unwrap_or(Color::WHITE));
                self.k("k_bloom_src", Disp::Px, &a);
                for c in 0..4 {
                    self.blur(c, c, 4, radius * s);
                }
                self.k("k_bloom", Disp::Px, &[(8, *strength)]);
            }
            Effect::Sharpen { amount, radius } => {
                for c in 0..3 {
                    self.channel(c, 2 + c);
                    self.blur(c, c, 4, radius * s);
                }
                self.k("k_sharpen", Disp::Px, &[(8, *amount)]);
            }
            Effect::Blur { radius } => {
                for c in 0..4 {
                    self.channel(c, 2 + c);
                    self.blur(c, c, 4, radius * s);
                }
                self.k("k_unpack", Disp::Px, &[]);
            }
            Effect::ColorAdjust { hue, saturation, brightness, contrast } => {
                self.k("k_adjust", Disp::Px, &[(8, *hue), (9, *saturation), (10, *brightness), (11, *contrast)]);
            }
            Effect::CelShade { shadow, highlight, angle, amount, softness } => {
                self.form_facing(false, *angle);
                a.extend([(8, 1.0), (9, 0.0), (10, *angle), (11, *amount), (12, *softness)]);
                Self::color(&mut a, 16, *shadow);
                Self::color(&mut a, 20, *highlight);
                self.k("k_cel", Disp::Px, &a);
            }
            Effect::Hatch { color, spacing, angle, coverage } => {
                self.form_facing(true, *angle);
                a.extend([(8, 1.0), (9, 0.0), (10, spacing * s), (11, *angle), (12, *coverage)]);
                Self::color(&mut a, 16, *color);
                self.k("k_hatch", Disp::Px, &a);
            }
            Effect::GradientMap { stops, opacity } => {
                a.push((8, *opacity));
                Self::stops(&mut a, stops);
                self.k("k_gradmap", Disp::Px, &a);
            }
            Effect::Extrude { dx, dy, color, far } => {
                let (ex, ey) = (dx * s, dy * s);
                let n = (ex * ex + ey * ey).sqrt().ceil() as usize;
                if n > 0 {
                    self.channel(0, 0);
                    let (near, farc) = (color.f32(), far.unwrap_or(color.deepen(0.6)).f32());
                    for st in 1..=n {
                        let t = st as f32 / n as f32;
                        let k = t.powf(0.8);
                        let c = Color::from_f32([0, 1, 2, 3].map(|i| near[i] + (farc[i] - near[i]) * k));
                        self.k("k_shift", Disp::Px, &[(8, 0.0), (9, 1.0), (10, (ex * t).round()), (11, (ey * t).round()), (12, 0.0), (13, 0.0)]);
                        let mut b = vec![(8, 1.0), (9, 1.0), (14, 0.0)];
                        Self::color(&mut b, 10, c);
                        self.k("k_cover", Disp::Px, &b);
                    }
                }
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ engine

/// Workgroups for a dispatch over a w×h tile.
fn dims(d: Disp, w: u32, h: u32) -> (u32, u32) {
    match d {
        Disp::Px => {
            let groups = (w * h).div_ceil(256);
            (groups.min(65535), groups.div_ceil(65535))
        }
        Disp::Rows => (h.div_ceil(64), 1),
        Disp::Cols => (w.div_ceil(64), 1),
        Disp::One => (1, 1),
    }
}

/// Where a tile sits: its size and origin in the canvas (both in canvas px at `scale`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Canvas size (px) the CPU would render the sprite at.
    pub cw: u32,
    pub ch: u32,
    pub scale: f32,
}

struct Work {
    px_cap: u64,
    s_cap: u64,
    bufs: Vec<wgpu::Buffer>,
}

pub struct FxEngine {
    layout0: wgpu::BindGroupLayout,
    layout1: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    pipes: HashMap<&'static str, wgpu::ComputePipeline>,
    work: Option<Work>,
    params: Option<(wgpu::Buffer, u64)>,
    input: Option<wgpu::Texture>,
    /// Dispatches recorded by the last `run` (for the status line / benchmarks).
    pub dispatches: usize,
    /// Tests: run a distance transform into F0 instead of effects.
    #[cfg(test)]
    debug_edt: Option<u32>,
    /// GPU ms per kernel with OSL_FX_PROFILE set (tests / benchmarks).
    #[cfg(test)]
    pub profile: HashMap<&'static str, f64>,
}

impl FxEngine {
    pub fn new(device: &wgpu::Device) -> Self {
        let storage = |b: u32| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let mut e0 = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new((P * 4) as u64) },
            count: None,
        }];
        e0.extend((1..=8).map(storage));
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("osl fx 0"), entries: &e0 });
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("osl fx 1"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba8Unorm, view_dimension: wgpu::TextureViewDimension::D2 },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("osl fx"), bind_group_layouts: &[Some(&layout0), Some(&layout1)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("osl fx"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        FxEngine {
            layout0,
            layout1,
            pipeline_layout,
            module,
            pipes: HashMap::new(),
            work: None,
            params: None,
            input: None,
            dispatches: 0,
            #[cfg(test)]
            debug_edt: None,
            #[cfg(test)]
            profile: HashMap::new(),
        }
    }

    fn pipe(&mut self, device: &wgpu::Device, name: &'static str) -> &wgpu::ComputePipeline {
        let (pl, m) = (&self.pipeline_layout, &self.module);
        self.pipes.entry(name).or_insert_with(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(pl),
                module: m,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        })
    }

    /// The Vello target a tile is rasterized into (at least w×h).
    pub fn input(&mut self, device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
        if self.input.as_ref().is_none_or(|t| t.width() < w || t.height() < h) {
            let (nw, nh) = (w.div_ceil(256) * 256, h.div_ceil(256) * 256);
            let (ow, oh) = self.input.as_ref().map(|t| (t.width(), t.height())).unwrap_or((0, 0));
            self.input = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("osl fx input"),
                size: wgpu::Extent3d { width: nw.max(ow), height: nh.max(oh), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        self.input.clone().unwrap()
    }

    fn work(&mut self, device: &wgpu::Device, px: u64, s: u64) {
        if self.work.as_ref().is_some_and(|w| w.px_cap >= px && w.s_cap >= s) {
            return;
        }
        let px = px.max(self.work.as_ref().map(|w| w.px_cap).unwrap_or(0)).max(1 << 16);
        let s = s.max(self.work.as_ref().map(|w| w.s_cap).unwrap_or(0));
        let buf = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false })
        };
        let mut bufs = vec![buf("osl fx px", px * 16), buf("osl fx nv", px * 16)];
        for _ in 0..5 {
            bufs.push(buf("osl fx field", px * 4));
        }
        bufs.push(buf("osl fx scratch", s * 4));
        self.work = Some(Work { px_cap: px, s_cap: s, bufs });
    }

    /// Run `fxs` (relit to `light`) over `input`'s top-left `tile.w × tile.h` pixels (straight
    /// alpha as Vello renders, or `premultiplied` as tiny-skia does); returns a new
    /// premultiplied texture of the tile.
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: &wgpu::Texture, tile: &Tile, premultiplied: bool, fxs: &[Effect], light: Option<&Light>) -> wgpu::Texture {
        let (w, h) = (tile.w.max(1), tile.h.max(1));
        let mut rec = Rec {
            header: [w as f32, h as f32, tile.x as f32, tile.y as f32, tile.cw as f32, tile.ch as f32, tile.scale, 0.0],
            w,
            h,
            cmds: vec![],
            params: vec![],
        };
        rec.k("k_load", Disp::Px, &[(8, premultiplied as u32 as f32)]);
        for fx in fxs {
            match light {
                Some(l) => rec.effect(&effects::relight(fx, l), tile.scale),
                None => rec.effect(fx, tile.scale),
            }
        }
        #[cfg(test)]
        if let Some(set) = self.debug_edt.take() {
            rec.edt(0, set);
        }
        rec.k("k_store", Disp::Px, &[]);
        self.dispatches = rec.cmds.len();

        let n = (w * h) as u64;
        let m = w.max(h) as u64;
        self.work(device, n, 1024 + 3 * n + m + 8 * m + 64);
        // params, one 1 KiB block per dispatch
        let need = (rec.params.len() * P * 4) as u64;
        if self.params.as_ref().is_none_or(|p| p.1 < need) {
            let size = need.next_power_of_two().max(64 << 10);
            let b = device.create_buffer(&wgpu::BufferDescriptor { label: Some("osl fx params"), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.params = Some((b, size));
        }
        let pbuf = &self.params.as_ref().unwrap().0;
        let bytes: Vec<u8> = rec.params.iter().flat_map(|p| p.iter().flat_map(|v| v.to_le_bytes())).collect();
        queue.write_buffer(pbuf, 0, &bytes);

        let out = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("osl fx out"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let work = self.work.as_ref().unwrap();
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: pbuf, offset: 0, size: wgpu::BufferSize::new((P * 4) as u64) }),
        }];
        for (k, b) in work.bufs.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry { binding: k as u32 + 1, resource: b.as_entire_binding() });
        }
        let g0 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("osl fx 0"), layout: &self.layout0, entries: &entries });
        let iv = input.create_view(&Default::default());
        let ov = out.create_view(&Default::default());
        let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("osl fx 1"),
            layout: &self.layout1,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&iv) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&ov) }],
        });
        for (name, _) in &rec.cmds {
            self.pipe(device, name);
        }
        #[cfg(test)]
        if std::env::var("OSL_FX_PROFILE").is_ok() {
            // one submit per dispatch, waited for: per-kernel GPU time (tests / benchmarks only)
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            for (k, (name, d)) in rec.cmds.iter().enumerate() {
                let t = std::time::Instant::now();
                let mut enc = device.create_command_encoder(&Default::default());
                {
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_bind_group(1, &g1, &[]);
                    pass.set_pipeline(&self.pipes[name]);
                    pass.set_bind_group(0, &g0, &[(k * P * 4) as u32]);
                    let (x, y) = dims(*d, rec.w, rec.h);
                    pass.dispatch_workgroups(x, y, 1);
                }
                queue.submit([enc.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                *self.profile.entry(name).or_default() += t.elapsed().as_secs_f64() * 1000.0;
            }
            return out;
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("osl fx") });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("osl fx"), timestamp_writes: None });
            pass.set_bind_group(1, &g1, &[]);
            for (k, (name, d)) in rec.cmds.iter().enumerate() {
                pass.set_pipeline(&self.pipes[name]);
                pass.set_bind_group(0, &g0, &[(k * P * 4) as u32]);
                let (x, y) = dims(*d, rec.w, rec.h);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        queue.submit([enc.finish()]);
        out
    }
}

// ------------------------------------------------------------------ results cache

/// A finished effect tile, registered with Vello as an image.
pub struct FxImage {
    /// A placeholder Vello image overridden by the result texture.
    pub image: ImageData,
    pub tile: Tile,
}

impl FxImage {
    /// Register `texture` (premultiplied) with `renderer` so scenes can draw it.
    pub fn new(renderer: &mut vello::Renderer, texture: wgpu::Texture, tile: Tile) -> Self {
        let image = ImageData {
            data: Blob::new(Arc::new([0u8; 0])),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: texture.width(),
            height: texture.height(),
        };
        renderer.override_image(
            &image,
            Some(wgpu::TexelCopyTextureInfoBase { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }),
        );
        FxImage { image, tile }
    }
}

struct FxEntry {
    scale: f32,
    img: Option<Arc<FxImage>>,
    used: u64,
    /// Made from content that was not all at this scale yet (CPU rasters still refining, tiles
    /// reused at another scale while dragging): made again on the next build that wants it.
    exact: bool,
}

/// Content-addressed cache of effect tiles (GPU textures), by content key, at one or more scales.
#[derive(Default)]
pub struct FxCache {
    entries: HashMap<u64, Vec<FxEntry>>,
    frame: u64,
}

impl FxCache {
    pub fn begin(&mut self) {
        self.frame += 1;
    }

    /// The tile for `key` at exactly `scale`.
    pub fn get(&mut self, key: u64, scale: f32) -> Option<Option<Arc<FxImage>>> {
        let f = self.frame;
        let e = self.entries.get_mut(&key)?.iter_mut().find(|e| scale_key(e.scale) == scale_key(scale))?;
        if !e.exact && e.used < f {
            return None;
        }
        e.used = f;
        Some(e.img.clone())
    }

    /// The sharpest tile for `key` at any scale.
    pub fn best(&mut self, key: u64) -> Option<Option<Arc<FxImage>>> {
        let f = self.frame;
        let e = self.entries.get_mut(&key)?.iter_mut().max_by(|a, b| a.scale.total_cmp(&b.scale))?;
        e.used = f;
        Some(e.img.clone())
    }

    pub fn put(&mut self, renderer: &mut vello::Renderer, key: u64, scale: f32, img: Option<Arc<FxImage>>, exact: bool) {
        let used = self.frame;
        let list = self.entries.entry(key).or_default();
        if let Some(i) = list.iter().position(|e| scale_key(e.scale) == scale_key(scale)) {
            if let Some(old) = list.remove(i).img {
                renderer.override_image(&old.image, None);
            }
        }
        list.push(FxEntry { scale, img, used, exact });
    }

    /// Evict least-recently-used tiles beyond the memory budget (never ones used this frame).
    pub fn end(&mut self, renderer: &mut vello::Renderer) {
        const BUDGET: u64 = 512 << 20;
        let bytes = |e: &FxEntry| e.img.as_ref().map(|i| (i.tile.w * i.tile.h * 4) as u64).unwrap_or(0);
        let mut total: u64 = self.entries.values().flatten().map(bytes).sum();
        if total <= BUDGET {
            return;
        }
        let f = self.frame;
        let mut old: Vec<(u64, u64, u32, u64)> =
            self.entries.iter().flat_map(|(k, l)| l.iter().filter(|e| e.used < f).map(move |e| (e.used, *k, scale_key(e.scale), bytes(e)))).collect();
        old.sort_unstable();
        for (_, k, sk, b) in old {
            if total <= BUDGET {
                break;
            }
            if let Some(list) = self.entries.get_mut(&k) {
                if let Some(i) = list.iter().position(|e| scale_key(e.scale) == sk) {
                    if let Some(img) = list.remove(i).img {
                        renderer.override_image(&img.image, None);
                    }
                }
                if list.is_empty() {
                    self.entries.remove(&k);
                }
            }
            total -= b;
        }
    }

    pub fn clear(&mut self, renderer: &mut vello::Renderer) {
        for e in self.entries.drain().flat_map(|(_, l)| l) {
            if let Some(i) = e.img {
                renderer.override_image(&i.image, None);
            }
        }
    }
}

fn scale_key(s: f32) -> u32 {
    (s * 1000.0).round() as u32
}

/// The tile covering sprite-space `bounds` padded by `pad` sprite px, at `scale`, clipped to the
/// canvas; the scale drops if the tile would exceed `MAX_TILE_PX`. None when nothing is visible.
pub fn tile_for(bounds: [f32; 4], pad: f32, sw: u32, sh: u32, scale: f32) -> Option<Tile> {
    let mut s = scale;
    for _ in 0..4 {
        let (cw, ch) = crate::gpu_scene::canvas_size(sw, sh, s);
        let x0 = (((bounds[0] - pad) * s).floor() as i64).clamp(0, cw as i64);
        let y0 = (((bounds[1] - pad) * s).floor() as i64).clamp(0, ch as i64);
        let x1 = (((bounds[2] + pad) * s).ceil() as i64).clamp(0, cw as i64);
        let y1 = (((bounds[3] + pad) * s).ceil() as i64).clamp(0, ch as i64);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let px = ((x1 - x0) * (y1 - y0)) as f32;
        if px > MAX_TILE_PX {
            s *= (MAX_TILE_PX / px).sqrt() * 0.98;
            continue;
        }
        return Some(Tile { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as u32, h: (y1 - y0) as u32, cw, ch, scale: s });
    }
    None
}

#[cfg(test)]
impl FxEngine {
    /// The distance transform of a straight-alpha RGBA8 image's `set` (0: alpha >= 0.5,
    /// 1: alpha < 0.5), read back (tests).
    pub fn debug_edt(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, rgba: &[u8], (w, h): (u32, u32), set: u32) -> Vec<f32> {
        let tex = self.input(device, w, h);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let tile = Tile { x: 0, y: 0, w, h, cw: w, ch: h, scale: 1.0 };
        self.debug_edt = Some(set);
        let _ = self.run(device, queue, &tex, &tile, false, &[], None);
        let src = &self.work.as_ref().unwrap().bufs[2];
        let n = (w * h) as u64 * 4;
        let rb = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: n, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(src, 0, &rb, 0, n);
        queue.submit([enc.finish()]);
        rb.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = rb.slice(..).get_mapped_range().unwrap();
        data.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    }
}

#[cfg(test)]
mod tests {
    /// The GPU distance transform against `effects::distance_to`, on the slot symbol frame (long
    /// 45° edges), both sets.
    #[test]
    fn edt_matches_cpu() {
        let Ok(gpu) = crate::gpu_canvas::Gpu::headless() else { return };
        let mut gpu = gpu;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let s = osl_core::load(&root.join("gallery.osl")).unwrap().sprites.into_iter().find(|s| s.name == "slot_symbol").unwrap();
        let layer = s.layers.iter().find(|l| l.name == "frame").unwrap();
        let mut bare = layer.clone();
        bare.effects.clear();
        let pm = osl_core::render::render_layer(&bare, 512, 512, 2.0);
        // straight alpha, as Vello hands it over
        let rgba: Vec<u8> = pm.data().chunks_exact(4).flat_map(|p| {
            let a = p[3] as u32;
            let un = |c: u8| (c as u32 * 255 + a / 2).checked_div(a).map_or(0, |v| v.min(255) as u8);
            [un(p[0]), un(p[1]), un(p[2]), p[3]]
        }).collect();
        let alpha: Vec<f32> = pm.data().chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect();
        for set in [0u32, 1] {
            let inside: Vec<bool> = alpha.iter().map(|&a| if set == 0 { a >= 0.5 } else { a < 0.5 }).collect();
            let cpu = osl_core::effects::distance_to(&inside, 512, 512);
            let g = gpu.fx.debug_edt(&gpu.device, &gpu.queue, &rgba, (512, 512), set);
            let mut worst = (0.0f32, 0usize);
            let mut n = 0;
            for (i, (a, b)) in cpu.iter().zip(&g).enumerate() {
                let d = (a - b).abs();
                if d > 1e-3 { n += 1; }
                if d > worst.0 { worst = (d, i); }
            }
            println!("set {set}: {n} px differ, worst {} at ({}, {}): cpu {} gpu {}", worst.0, worst.1 % 512, worst.1 / 512, cpu[worst.1], g[worst.1]);
            assert_eq!(n, 0, "distance transform differs");
        }
    }
}
