//! Renderer: model → pixels with tiny-skia, then layer effects and compositing.

use crate::effects::{self, Buf};
use crate::geom::{self, Prim};
use crate::model::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia as sk;

thread_local! {
    static IMAGES: RefCell<HashMap<String, Option<Rc<sk::Pixmap>>>> = RefCell::new(HashMap::new());
}

fn load_image(path: &str) -> Option<Rc<sk::Pixmap>> {
    IMAGES.with(|m| {
        m.borrow_mut()
            .entry(path.to_string())
            .or_insert_with(|| sk::Pixmap::load_png(path).ok().map(Rc::new))
            .clone()
    })
}

pub fn clear_image_cache() {
    IMAGES.with(|m| m.borrow_mut().clear());
}

fn sk_color(c: Color) -> sk::Color {
    let [r, g, b, a] = c.0;
    sk::Color::from_rgba8(r, g, b, a)
}

fn stops(s: &[(f32, Color)], alpha: f32) -> Vec<sk::GradientStop> {
    s.iter().map(|(t, c)| sk::GradientStop::new(t.clamp(0.0, 1.0), sk_color(c.with_alpha(alpha)))).collect()
}

pub fn shader(p: &Paint, alpha: f32) -> sk::Shader<'static> {
    let fallback = sk::Shader::SolidColor(sk_color(p.base_color().with_alpha(alpha)));
    match p {
        Paint::Solid(c) => sk::Shader::SolidColor(sk_color(c.with_alpha(alpha))),
        Paint::Linear { linear } => sk::LinearGradient::new(
            sk::Point::from_xy(linear.from[0], linear.from[1]),
            sk::Point::from_xy(linear.to[0], linear.to[1]),
            stops(&linear.stops, alpha),
            sk::SpreadMode::Pad,
            sk::Transform::identity(),
        )
        .unwrap_or(fallback),
        Paint::Radial { radial } => sk::RadialGradient::new(
            sk::Point::from_xy(radial.center[0], radial.center[1]),
            sk::Point::from_xy(radial.center[0], radial.center[1]),
            radial.radius.max(0.01),
            stops(&radial.stops, alpha),
            sk::SpreadMode::Pad,
            sk::Transform::identity(),
        )
        .unwrap_or(fallback),
    }
}

fn path_of(contours: &[Vec<geom::P>], closed: bool) -> Option<sk::Path> {
    let mut pb = sk::PathBuilder::new();
    for c in contours {
        if c.is_empty() {
            continue;
        }
        pb.move_to(c[0][0], c[0][1]);
        if c.len() == 1 {
            pb.line_to(c[0][0] + 0.01, c[0][1]);
        }
        for p in &c[1..] {
            pb.line_to(p[0], p[1]);
        }
        if closed && c.len() > 2 {
            pb.close();
        }
    }
    pb.finish()
}

/// Seed for an item's hand-drawn randomness.
pub fn item_seed(item: &Item) -> u32 {
    let mut h: u32 = 2166136261;
    for b in item.id.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    h ^ item.style.seed.wrapping_mul(0x9e37_79b9)
}

/// The item's primitives in local space, with the hand-drawn wobble applied.
pub fn item_prims(item: &Item) -> Vec<Prim> {
    let seed = item_seed(item);
    let mut prims = geom::build(&item.shape, item.style.seed);
    if !item.style.details {
        prims.retain(|p| !p.detail);
    }
    let amp = item.style.wobble;
    if amp > 0.0 {
        for (pi, p) in prims.iter_mut().enumerate() {
            let a = if p.detail { amp * 0.6 } else { amp };
            for (ci, c) in p.contours.iter_mut().enumerate() {
                let s = seed.wrapping_add((pi as u32) * 131 + ci as u32 * 17);
                *c = geom::wobble(c, a, s, p.closed);
            }
        }
    }
    prims
}

/// Sprite-space bounds of an item: [x0, y0, x1, y1].
pub fn item_bounds(item: &Item) -> Option<[f32; 4]> {
    let b = if let Shape::Image { w, h, .. } = &item.shape {
        Some([-w / 2.0, -h / 2.0, w / 2.0, h / 2.0])
    } else {
        geom::bounds(&item_prims(item))
    }?;
    let pad = item.style.stroke.as_ref().map(|s| s.width).unwrap_or(0.0);
    let corners = [[b[0] - pad, b[1] - pad], [b[2] + pad, b[1] - pad], [b[2] + pad, b[3] + pad], [b[0] - pad, b[3] + pad]];
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for c in corners {
        let p = item.transform.apply(c);
        out[0] = out[0].min(p[0]);
        out[1] = out[1].min(p[1]);
        out[2] = out[2].max(p[0]);
        out[3] = out[3].max(p[1]);
    }
    Some(out)
}

/// Hit test in sprite space.
pub fn hit_item(item: &Item, p: [f32; 2], tolerance: f32) -> bool {
    let local = item.transform.inverse_apply(p);
    if let Shape::Image { w, h, .. } = &item.shape {
        return local[0].abs() <= w / 2.0 && local[1].abs() <= h / 2.0;
    }
    let tol = tolerance / item.transform.scale_x.abs().max(0.01) + item.style.stroke.as_ref().map(|s| s.width).unwrap_or(0.0);
    geom::hit(&item_prims(item), local, tol)
}

fn draw_item(pm: &mut sk::Pixmap, item: &Item, base: sk::Transform) {
    let ts = base.pre_concat(item.transform.to_skia());
    if let Shape::Image { path, w, h } = &item.shape {
        if let Some(img) = load_image(path) {
            let t = ts
                .pre_translate(-w / 2.0, -h / 2.0)
                .pre_scale(w / img.width() as f32, h / img.height() as f32);
            let paint = sk::PixmapPaint { opacity: item.style.opacity.clamp(0.0, 1.0), quality: sk::FilterQuality::Bicubic, ..Default::default() };
            pm.draw_pixmap(0, 0, img.as_ref().as_ref(), &paint, t, None);
        }
        return;
    }
    let style = &item.style;
    let prims = item_prims(item);
    let mut paint = sk::Paint { anti_alias: true, ..Default::default() };
    let ink = style.stroke.as_ref().filter(|s| s.width > 0.0);
    let round = sk::Stroke { line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
    for prim in &prims {
        let Some(path) = path_of(&prim.contours, prim.closed) else { continue };
        let rule = if prim.even_odd { sk::FillRule::EvenOdd } else { sk::FillRule::Winding };
        let fill = style.fill.as_ref().map(|f| f.shaded(prim.shade));
        match prim.line_width {
            Some(lw) if lw <= 0.0 => {
                // open path: only the ink line
                if let Some(s) = ink {
                    paint.shader = sk::Shader::SolidColor(sk_color(s.color));
                    pm.stroke_path(&path, &paint, &sk::Stroke { width: s.width, ..round.clone() }, ts, None);
                } else if let Some(f) = &fill {
                    paint.shader = shader(f, 1.0);
                    pm.stroke_path(&path, &paint, &sk::Stroke { width: 2.0, ..round.clone() }, ts, None);
                }
            }
            Some(lw) => {
                if let (Some(s), false) = (ink, prim.detail) {
                    paint.shader = sk::Shader::SolidColor(sk_color(s.color));
                    pm.stroke_path(&path, &paint, &sk::Stroke { width: lw + 2.0 * s.width, ..round.clone() }, ts, None);
                }
                if let Some(f) = &fill {
                    paint.shader = shader(f, 1.0);
                    pm.stroke_path(&path, &paint, &sk::Stroke { width: lw, ..round.clone() }, ts, None);
                }
            }
            None => {
                if let (Some(s), false) = (ink, prim.detail) {
                    paint.shader = sk::Shader::SolidColor(sk_color(s.color));
                    // outside-aligned ink: twice as wide, then covered by the fill
                    let w = if fill.is_some() { s.width * 2.0 } else { s.width };
                    pm.stroke_path(&path, &paint, &sk::Stroke { width: w, ..round.clone() }, ts, None);
                }
                if let Some(f) = &fill {
                    paint.shader = shader(f, 1.0);
                    pm.fill_path(&path, &paint, rule, ts, None);
                }
            }
        }
    }
}

fn sk_blend(b: BlendMode) -> sk::BlendMode {
    match b {
        BlendMode::Normal => sk::BlendMode::SourceOver,
        BlendMode::Multiply => sk::BlendMode::Multiply,
        BlendMode::Screen => sk::BlendMode::Screen,
        BlendMode::Overlay => sk::BlendMode::Overlay,
        BlendMode::Add => sk::BlendMode::Plus,
        BlendMode::Darken => sk::BlendMode::Darken,
        BlendMode::Lighten => sk::BlendMode::Lighten,
        BlendMode::ColorDodge => sk::BlendMode::ColorDodge,
    }
}

/// Render one layer (items + effects) to its own pixmap.
pub fn render_layer(layer: &Layer, w: u32, h: u32, scale: f32) -> sk::Pixmap {
    let mut pm = sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
    let base = sk::Transform::from_scale(scale, scale);
    for item in layer.items.iter().filter(|i| i.visible) {
        if item.style.opacity < 0.999 {
            let mut tmp = sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
            draw_item(&mut tmp, item, base);
            let paint = sk::PixmapPaint { opacity: item.style.opacity.clamp(0.0, 1.0), ..Default::default() };
            pm.draw_pixmap(0, 0, tmp.as_ref(), &paint, sk::Transform::identity(), None);
        } else {
            draw_item(&mut pm, item, base);
        }
    }
    if !layer.effects.is_empty() {
        let mut buf = Buf::from_pixmap(&pm);
        for fx in &layer.effects {
            let overlay = if let Effect::ColorOverlay { paint, .. } = fx {
                let mut o = sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
                let p = sk::Paint { shader: shader(paint, 1.0), anti_alias: false, ..Default::default() };
                if let Some(r) = sk::Rect::from_xywh(0.0, 0.0, w as f32 / scale, h as f32 / scale) {
                    o.fill_rect(r, &p, base, None);
                }
                Some(Buf::from_pixmap(&o))
            } else {
                None
            };
            effects::apply(&mut buf, fx, scale, overlay.as_ref());
        }
        buf.write_to(&mut pm);
    }
    pm
}

pub fn composite(dst: &mut sk::Pixmap, layer_px: &sk::Pixmap, layer: &Layer) {
    let paint = sk::PixmapPaint {
        opacity: layer.opacity.clamp(0.0, 1.0),
        blend_mode: sk_blend(layer.blend),
        quality: sk::FilterQuality::Nearest,
    };
    dst.draw_pixmap(0, 0, layer_px.as_ref(), &paint, sk::Transform::identity(), None);
}

pub fn canvas_size(s: &Sprite, scale: f32) -> (u32, u32) {
    (((s.width as f32 * scale).round() as u32).max(1), ((s.height as f32 * scale).round() as u32).max(1))
}

/// Render a whole sprite at `scale` (1.0 = native pixel size).
pub fn render_sprite(s: &Sprite, scale: f32) -> sk::Pixmap {
    let (w, h) = canvas_size(s, scale);
    let mut pm = sk::Pixmap::new(w, h).expect("pixmap");
    if let Some(bg) = s.background {
        pm.fill(sk_color(bg));
    }
    for layer in s.layers.iter().filter(|l| l.visible) {
        let lp = render_layer(layer, w, h, scale);
        composite(&mut pm, &lp, layer);
    }
    pm
}

pub fn render_sprite_png(s: &Sprite, scale: f32) -> Result<Vec<u8>, String> {
    render_sprite(s, scale).encode_png().map_err(|e| e.to_string())
}

/// Checkerboard-backed preview (what agents see: transparency is visible).
pub fn render_preview_png(s: &Sprite, scale: f32, checker: bool) -> Result<Vec<u8>, String> {
    let art = render_sprite(s, scale);
    if !checker || s.background.is_some() {
        return art.encode_png().map_err(|e| e.to_string());
    }
    let mut pm = sk::Pixmap::new(art.width(), art.height()).expect("pixmap");
    let cell = 8u32;
    for (i, px) in pm.pixels_mut().iter_mut().enumerate() {
        let x = i as u32 % art.width();
        let y = i as u32 / art.width();
        let v = if ((x / cell) + (y / cell)) % 2 == 0 { 236 } else { 212 };
        *px = sk::PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
    }
    pm.draw_pixmap(0, 0, art.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
    pm.encode_png().map_err(|e| e.to_string())
}

/// Bounding box of non-transparent pixels: (x, y, w, h).
pub fn alpha_bounds(pm: &sk::Pixmap) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = (pm.width(), pm.height());
    let d = pm.data();
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if d[((y * w + x) * 4 + 3) as usize] > 2 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}
