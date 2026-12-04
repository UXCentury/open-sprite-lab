//! Renderer: model → pixels with tiny-skia, then layer effects and compositing.

use crate::effects::{self, Buf};
use crate::geom::{self, Prim};
use crate::model::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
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
    for p in prims.iter_mut() {
        for c in p.contours.iter_mut() {
            c.retain(|q| q[0].is_finite() && q[1].is_finite());
        }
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
        let fill = match prim.color {
            Some(c) => Some(Paint::Solid(c.shade(prim.shade))),
            None => style.fill.as_ref().map(|f| f.shaded(prim.shade)),
        };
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
                    paint.shader = match (f, prim.grad > 0.0, geom::bounds(std::slice::from_ref(prim))) {
                        // facets catch light across their surface instead of being flat
                        (Paint::Solid(c), true, Some(b)) => {
                            let (from, to) = (sk::Point::from_xy(b[0], b[1]), sk::Point::from_xy(b[2], b[3]));
                            sk::LinearGradient::new(from, to, vec![
                                sk::GradientStop::new(0.0, sk_color(c.shade(prim.grad))),
                                sk::GradientStop::new(1.0, sk_color(c.shade(-prim.grad))),
                            ], sk::SpreadMode::Pad, sk::Transform::identity()).unwrap_or_else(|| shader(f, 1.0))
                        }
                        _ => shader(f, 1.0),
                    };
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

/// Feature size (px) for an item's material: about 7% of its smaller side, clamped.
pub fn material_size(item: &Item) -> f32 {
    let b = geom::bounds(&geom::build(&item.shape, item.style.seed)).unwrap_or([0.0, 0.0, 64.0, 64.0]);
    let k = item.transform.scale_x.abs().min(item.transform.scale_y.abs()).max(0.01);
    (((b[2] - b[0]).min(b[3] - b[1]) * k) * 0.07).clamp(2.0, 10.0)
}

/// The effect stack an item renders with: its material's (if any), then its own.
pub fn item_effect_stack(item: &Item) -> Vec<Effect> {
    let mut out = match &item.material {
        Some(m) => crate::materials::effects(m, material_size(item)).unwrap_or_default(),
        None => vec![],
    };
    out.extend(item.effects.iter().cloned());
    out
}

/// Render one layer (items + effects) to its own pixmap.
pub fn render_layer(layer: &Layer, w: u32, h: u32, scale: f32) -> sk::Pixmap {
    render_layer_lit(layer, w, h, scale, None)
}

/// Render one layer with every effect re-aimed at the sprite's key light.
pub fn render_layer_lit(layer: &Layer, w: u32, h: u32, scale: f32, light: Option<&Light>) -> sk::Pixmap {
    let mut pm = sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
    draw_items(&mut pm, &layer.items, w, h, scale, light);
    finish_layer(&mut pm, layer, w, h, scale, light);
    pm
}

/// Draw items in order onto a layer's pixels (before the layer mask and effects).
fn draw_items(pm: &mut sk::Pixmap, items: &[Item], w: u32, h: u32, scale: f32, light: Option<&Light>) {
    let base = sk::Transform::from_scale(scale, scale);
    // Consecutive brush items share one float copy of the layer: converting the whole canvas
    // per item used to dominate painted layers. Flushed back before any non-brush item.
    let mut wet: Option<Buf> = None;
    for item in items.iter().filter(|i| i.visible) {
        if let Shape::Brush { strokes, brush } = &item.shape {
            // painted directly onto the layer so wet paint / smudge see what's underneath
            if item.clip.is_some() {
                if let Some(b) = wet.take() {
                    b.write_to(pm);
                }
            }
            let buf = wet.get_or_insert_with(|| Buf::from_pixmap(pm));
            let pts: Vec<Vec<[f32; 3]>> = strokes
                .iter()
                .map(|s| s.iter().map(|p| { let q = item.transform.apply([p[0], p[1]]); [q[0] * scale, q[1] * scale, p[2]] }).collect())
                .collect();
            let mut b = brush.clone();
            b.opacity *= item.style.opacity;
            b.size *= item.transform.scale_x.abs().max(0.01);
            let color = item.style.fill.as_ref().map(|f| f.base_color()).unwrap_or(Color::BLACK);
            crate::paint::paint_strokes(buf, &pts, &b, color, scale, item_seed(item));
            if let Some(clip) = &item.clip {
                // clipped: keep the new paint only inside the clip region
                let before = pm.clone();
                if let Some(b) = wet.take() {
                    b.write_to(pm);
                }
                if let Some(mask) = region_mask(clip, w, h, scale) {
                    restore_outside(pm, &before, &mask);
                }
            }
            continue;
        }
        if let Some(b) = wet.take() {
            b.write_to(pm);
        }
        // a material owns the fill color
        let owned;
        let item = match &item.material {
            Some(m) => {
                let mut it = item.clone();
                it.style.fill = Some(Paint::Solid(crate::materials::base_color(m)));
                owned = it;
                &owned
            }
            None => item,
        };
        let st = &item.style;
        if st.opacity < 0.999 || st.erase || !st.texture.is_empty() || !item.effects.is_empty() || item.material.is_some() || item.clip.is_some() {
            let mut tmp = sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
            draw_item(&mut tmp, item, base);
            if !st.texture.is_empty() {
                apply_texture(&mut tmp, item, scale);
            }
            let stack = item_effect_stack(item);
            if !stack.is_empty() {
                apply_effects(&mut tmp, &stack, w, h, scale, light);
            }
            let paint = sk::PixmapPaint {
                opacity: st.opacity.clamp(0.0, 1.0),
                blend_mode: if st.erase { sk::BlendMode::DestinationOut } else { sk::BlendMode::SourceOver },
                ..Default::default()
            };
            let clip = item.clip.as_ref().and_then(|c| region_mask(c, w, h, scale));
            pm.draw_pixmap(0, 0, tmp.as_ref(), &paint, sk::Transform::identity(), clip.as_ref());
        } else {
            draw_item(pm, item, base);
        }
    }
    if let Some(b) = wet.take() {
        b.write_to(pm);
    }
}

fn has_finish(layer: &Layer) -> bool {
    layer.mask.as_ref().is_some_and(|m| m.enabled) || !layer.effects.is_empty()
}

/// Layer mask, then layer effects.
fn finish_layer(pm: &mut sk::Pixmap, layer: &Layer, w: u32, h: u32, scale: f32, light: Option<&Light>) {
    if let Some(m) = layer.mask.as_ref().filter(|m| m.enabled) {
        let mask = render_mask(m, w, h, scale);
        pm.apply_mask(&mask);
    }
    if !layer.effects.is_empty() {
        apply_effects(pm, &layer.effects, w, h, scale, light);
    }
}

/// Run an effect stack over a pixmap (a layer's, or a single item's).
fn apply_effects(pm: &mut sk::Pixmap, fxs: &[Effect], w: u32, h: u32, scale: f32, light: Option<&Light>) {
    let base = sk::Transform::from_scale(scale, scale);
    let mut buf = Buf::from_pixmap(pm);
    for fx in fxs {
        let lit;
        let fx = match light {
            Some(l) => {
                lit = effects::relight(fx, l);
                &lit
            }
            None => fx,
        };
        let overlay = if let Effect::ColorOverlay { paint, fit, .. } = fx {
            let mut o = sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
            let p = sk::Paint { shader: shader(paint, 1.0), anti_alias: false, ..Default::default() };
            let (ts, rect) = if *fit {
                // unit square mapped onto the visible bounds of what is painted so far
                let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
                for (i, q) in buf.px.iter().enumerate() {
                    if q[3] > 0.02 {
                        let (x, y) = (i % buf.w, i / buf.w);
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x);
                        y1 = y1.max(y);
                    }
                }
                if x0 == usize::MAX {
                    continue;
                }
                let t = sk::Transform::from_row((x1 + 1 - x0) as f32, 0.0, 0.0, (y1 + 1 - y0) as f32, x0 as f32, y0 as f32);
                (t, sk::Rect::from_xywh(-1.0, -1.0, 3.0, 3.0))
            } else {
                (base, sk::Rect::from_xywh(0.0, 0.0, w as f32 / scale, h as f32 / scale))
            };
            if let Some(r) = rect {
                o.fill_rect(r, &p, ts, None);
            }
            Some(Buf::from_pixmap(&o))
        } else {
            None
        };
        effects::apply(&mut buf, fx, scale, overlay.as_ref());
    }
    buf.write_to(pm);
}

/// Anti-aliased coverage mask of an even-odd region given in sprite px.
pub fn region_mask(contours: &[Vec<[f32; 2]>], w: u32, h: u32, scale: f32) -> Option<sk::Mask> {
    let mut pb = sk::PathBuilder::new();
    for c in contours.iter().filter(|c| c.len() >= 3) {
        pb.move_to(c[0][0], c[0][1]);
        for p in &c[1..] {
            pb.line_to(p[0], p[1]);
        }
        pb.close();
    }
    let path = pb.finish()?;
    let mut m = sk::Mask::new(w.max(1), h.max(1))?;
    m.fill_path(&path, sk::FillRule::EvenOdd, true, sk::Transform::from_scale(scale, scale));
    Some(m)
}

/// Put back `before` wherever `mask` is 0 (blending by coverage on soft edges).
fn restore_outside(pm: &mut sk::Pixmap, before: &sk::Pixmap, mask: &sk::Mask) {
    let m = mask.data();
    for ((d, b), &k) in pm.data_mut().chunks_exact_mut(4).zip(before.data().chunks_exact(4)).zip(m) {
        let t = k as u32;
        for c in 0..4 {
            d[c] = ((d[c] as u32 * t + b[c] as u32 * (255 - t) + 127) / 255) as u8;
        }
    }
}

/// Render a layer mask to a coverage mask (255 = layer visible).
pub fn render_mask(m: &LayerMask, w: u32, h: u32, scale: f32) -> sk::Mask {
    let (w, h) = (w.max(1), h.max(1));
    let mut a: Vec<f32> = vec![if m.reveal_all { 1.0 } else { 0.0 }; (w * h) as usize];
    for e in &m.edits {
        // coverage of this edit
        let mut cov: Vec<f32> = vec![0.0; a.len()];
        if let Some(rm) = region_mask(&e.region, w, h, scale) {
            for (c, &v) in cov.iter_mut().zip(rm.data()) {
                *c = v as f32 / 255.0;
            }
        }
        if !e.strokes.is_empty() {
            let mut pm = sk::Pixmap::new(w, h).expect("pixmap");
            let mut buf = Buf::from_pixmap(&pm);
            let pts: Vec<Vec<[f32; 3]>> = e.strokes.iter().map(|s| s.iter().map(|p| [p[0] * scale, p[1] * scale, p[2]]).collect()).collect();
            let mut b = e.brush.clone().unwrap_or_else(|| crate::paint::BrushSpec::preset("soft"));
            // a mask records coverage only: no wet mixing, smudge or texture tint
            b.mode = "paint".into();
            b.wet = 0.0;
            crate::paint::paint_strokes(&mut buf, &pts, &b, Color::WHITE, scale, 7);
            buf.write_to(&mut pm);
            for (c, px) in cov.iter_mut().zip(pm.data().chunks_exact(4)) {
                *c = c.max(px[3] as f32 / 255.0);
            }
        }
        if e.feather > 0.0 {
            cov = effects::blur(&cov, w as usize, h as usize, e.feather * scale);
        }
        for (v, c) in a.iter_mut().zip(&cov) {
            *v = if e.hide { *v * (1.0 - c) } else { *v + (1.0 - *v) * c };
        }
    }
    let mut mask = sk::Mask::new(w, h).expect("mask");
    for (d, v) in mask.data_mut().iter_mut().zip(&a) {
        *d = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }
    mask
}

/// Draw a rendered layer onto `dst` with its blend mode at `opacity` (the layer's own times
/// its group's: see [`Sprite::layer_opacity`]).
pub fn composite(dst: &mut sk::Pixmap, layer_px: &sk::Pixmap, layer: &Layer, opacity: f32) {
    let paint = sk::PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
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
    let layers = drawn_layers(s);
    // independent layers render in parallel while they fit in memory, else one at a time
    if layers.len() > 1 && layers.len() * (w * h * 4) as usize <= PARALLEL_BYTES {
        use rayon::prelude::*;
        let mut px: HashMap<&str, Arc<sk::Pixmap>> =
            layers.par_iter().map(|l| (l.id.as_str(), Arc::new(render_layer_lit(l, w, h, scale, s.light.as_ref())))).collect();
        return render_sprite_with(s, scale, &mut |layer, w, h, scale, light| {
            px.remove(layer.id.as_str()).unwrap_or_else(|| Arc::new(render_layer_lit(layer, w, h, scale, light)))
        });
    }
    render_sprite_with(s, scale, &mut |layer, w, h, scale, light| Arc::new(render_layer_lit(layer, w, h, scale, light)))
}

/// Pixel memory allowed for rendering layers side by side.
const PARALLEL_BYTES: usize = 512 << 20;

/// The layers `render_sprite_with` will ask for, in order (same visibility / clip rules).
fn drawn_layers(s: &Sprite) -> Vec<&Layer> {
    let mut out = vec![];
    let mut has_base = false;
    for layer in &s.layers {
        if !layer.clip {
            has_base = false;
        }
        if !s.layer_shown(layer) || (layer.clip && !has_base) {
            continue;
        }
        if !layer.clip {
            has_base = true;
        }
        out.push(layer);
    }
    out
}

/// Rendered layers kept between renders, so an edit only re-renders the layers it touched.
/// Keyed by sprite + layer id; an entry is reused only while a hash of the layer's content,
/// the scale and the sprite light still match. Bounded by `budget` bytes of pixels.
pub struct LayerCache {
    entries: HashMap<(String, String), Entry>,
    budget: usize,
    /// layers re-rendered by the last `render_sprite_cached` call (for tests and stats)
    pub last_misses: usize,
    /// of those, layers that only drew newly added items on top of their cached pixels
    pub last_resumed: usize,
}

struct Entry {
    key: u64,
    px: Arc<sk::Pixmap>,
    /// pixels after the items, before mask and effects (shares `px` when there are none)
    pre: Arc<sk::Pixmap>,
    /// size, scale and light the pixels were drawn with
    ctx: u64,
    /// one hash per item, in order
    items: Vec<u64>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.px.data().len() + if Arc::ptr_eq(&self.px, &self.pre) { 0 } else { self.pre.data().len() }
    }
}

impl Default for LayerCache {
    fn default() -> Self {
        LayerCache { entries: HashMap::new(), budget: 384 << 20, last_misses: 0, last_resumed: 0 }
    }
}

impl LayerCache {
    pub fn with_budget(bytes: usize) -> Self {
        LayerCache { budget: bytes, ..Default::default() }
    }
    pub fn clear(&mut self) {
        self.entries.clear();
    }
    pub fn bytes(&self) -> usize {
        self.entries.values().map(Entry::bytes).sum()
    }
}

fn hash_json<T: serde::Serialize + ?Sized>(v: &T, hs: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    if let Ok(j) = serde_json::to_vec(v) {
        j.hash(hs);
    }
}

fn layer_key(layer: &Layer, w: u32, h: u32, scale: f32, light: Option<&Light>) -> u64 {
    use std::hash::Hasher;
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    // serde JSON is the one complete, stable view of a layer's content (a few µs per KB)
    hash_json(layer, &mut hs);
    hs.write_u64(ctx_key(w, h, scale, light));
    hs.finish()
}

fn ctx_key(w: u32, h: u32, scale: f32, light: Option<&Light>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    if let Some(l) = light {
        hash_json(l, &mut hs);
    }
    (w, h, scale.to_bits()).hash(&mut hs);
    hs.finish()
}

/// Render a layer for the cache. When the cached version was drawn in the same context from
/// items that are a prefix of the current ones (the usual case while painting: each stroke is
/// a new item on top), only the new items are drawn onto the cached pixels.
fn render_entry(layer: &Layer, key: u64, w: u32, h: u32, scale: f32, light: Option<&Light>, prev: Option<&Entry>) -> (Entry, bool) {
    use std::hash::Hasher;
    let ctx = ctx_key(w, h, scale, light);
    let items: Vec<u64> = layer
        .items
        .iter()
        .map(|i| {
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            hash_json(i, &mut hs);
            hs.finish()
        })
        .collect();
    let resume = prev.filter(|p| p.ctx == ctx && !p.items.is_empty() && p.items.len() <= items.len() && p.items[..] == items[..p.items.len()]);
    let (mut pre, from) = match resume {
        Some(p) => ((*p.pre).clone(), p.items.len()),
        None => (sk::Pixmap::new(w.max(1), h.max(1)).expect("pixmap"), 0),
    };
    draw_items(&mut pre, &layer.items[from..], w, h, scale, light);
    let pre = Arc::new(pre);
    let px = if has_finish(layer) {
        let mut px = (*pre).clone();
        finish_layer(&mut px, layer, w, h, scale, light);
        Arc::new(px)
    } else {
        pre.clone()
    };
    (Entry { key, px, pre, ctx, items }, resume.is_some())
}

/// `render_sprite`, reusing layers that haven't changed since the last call.
pub fn render_sprite_cached(s: &Sprite, scale: f32, cache: &mut LayerCache) -> sk::Pixmap {
    render_cached(s, scale, cache, None)
}

/// Like [`render_sprite_cached`], for a preview that holds a temporary change to one layer
/// (a brush stroke still being drawn): that layer resumes from its cached pixels but its
/// result is not stored, so the next preview frame and the committed edit both resume from
/// the layer's real state instead of from the throwaway one.
pub fn render_sprite_preview(s: &Sprite, scale: f32, cache: &mut LayerCache, scratch_layer: &str) -> sk::Pixmap {
    render_cached(s, scale, cache, Some(scratch_layer))
}

fn render_cached(s: &Sprite, scale: f32, cache: &mut LayerCache, scratch: Option<&str>) -> sk::Pixmap {
    use rayon::prelude::*;
    let (w, h) = canvas_size(s, scale);
    let light = s.light.as_ref();
    let layers = drawn_layers(s);
    let keys: HashMap<&str, u64> = layers.iter().map(|l| (l.id.as_str(), layer_key(l, w, h, scale, light))).collect();
    let stale: Vec<&Layer> = layers
        .iter()
        .copied()
        .filter(|l| cache.entries.get(&(s.id.clone(), l.id.clone())).is_none_or(|e| e.key != keys[l.id.as_str()]))
        .collect();
    // changed layers render side by side
    let fresh: Vec<(String, Entry, bool)> = if stale.len() * (w * h * 4) as usize <= PARALLEL_BYTES {
        stale
            .par_iter()
            .map(|l| {
                let (e, r) = render_entry(l, keys[l.id.as_str()], w, h, scale, light, cache.entries.get(&(s.id.clone(), l.id.clone())));
                (l.id.clone(), e, r)
            })
            .collect()
    } else {
        stale
            .iter()
            .map(|l| {
                let (e, r) = render_entry(l, keys[l.id.as_str()], w, h, scale, light, cache.entries.get(&(s.id.clone(), l.id.clone())));
                (l.id.clone(), e, r)
            })
            .collect()
    };
    cache.last_misses = fresh.len();
    cache.last_resumed = fresh.iter().filter(|f| f.2).count();
    // forget deleted layers of this sprite, then store within the budget (other sprites go first)
    let ids: Vec<&str> = layers.iter().map(|l| l.id.as_str()).collect();
    cache.entries.retain(|k, _| k.0 != s.id || ids.contains(&k.1.as_str()));
    let mut px: HashMap<String, Arc<sk::Pixmap>> = HashMap::new();
    for (id, e, _) in fresh {
        px.insert(id.clone(), e.px.clone());
        if scratch == Some(id.as_str()) {
            continue;
        }
        let k = (s.id.clone(), id);
        cache.entries.remove(&k);
        if cache.bytes() + e.bytes() > cache.budget {
            let sid = s.id.clone();
            cache.entries.retain(|k, _| k.0 == sid);
        }
        if cache.bytes() + e.bytes() <= cache.budget {
            cache.entries.insert(k, e);
        }
    }
    render_sprite_with(s, scale, &mut |layer, w, h, scale, light| {
        if let Some(p) = px.get(&layer.id) {
            return p.clone();
        }
        match cache.entries.get(&(s.id.clone(), layer.id.clone())) {
            Some(e) => e.px.clone(),
            None => Arc::new(render_layer_lit(layer, w, h, scale, light)),
        }
    })
}

type LayerFn<'a> = dyn FnMut(&Layer, u32, u32, f32, Option<&Light>) -> Arc<sk::Pixmap> + 'a;

fn render_sprite_with(s: &Sprite, scale: f32, layer_px: &mut LayerFn) -> sk::Pixmap {
    let (w, h) = canvas_size(s, scale);
    let mut pm = sk::Pixmap::new(w, h).expect("pixmap");
    if let Some(bg) = s.background {
        pm.fill(sk_color(bg));
    }
    // clipping masks clip to the nearest non-clipped layer below
    let mut base: Option<Arc<sk::Pixmap>> = None;
    for layer in &s.layers {
        if !layer.clip {
            base = None;
        }
        if !s.layer_shown(layer) || (layer.clip && base.is_none()) {
            continue;
        }
        let lp = layer_px(layer, w, h, scale, s.light.as_ref());
        if layer.clip {
            let mut lp = (*lp).clone();
            let b = base.as_ref().unwrap();
            let paint = sk::PixmapPaint { blend_mode: sk::BlendMode::DestinationIn, ..Default::default() };
            lp.draw_pixmap(0, 0, b.as_ref().as_ref(), &paint, sk::Transform::identity(), None);
            composite(&mut pm, &lp, layer, s.layer_opacity(layer));
        } else {
            composite(&mut pm, &lp, layer, s.layer_opacity(layer));
            base = Some(lp);
        }
    }
    if !s.post.is_empty() {
        let mut buf = Buf::from_pixmap(&pm);
        for fx in &s.post {
            match &s.light {
                Some(l) => effects::apply(&mut buf, &effects::relight(fx, l), scale, None),
                None => effects::apply(&mut buf, fx, scale, None),
            }
        }
        buf.write_to(&mut pm);
    }
    pm
}

/// High-quality render: 2× supersampled then box-filtered down. Crisper edges and finer
/// brush texture; used for previews and exports.
pub fn render_sprite_hq(s: &Sprite, scale: f32) -> sk::Pixmap {
    let (w, h) = canvas_size(s, scale);
    let big = render_sprite(s, scale * 2.0);
    let mut out = sk::Pixmap::new(w, h).expect("pixmap");
    let (bw, bh) = (big.width() as usize, big.height() as usize);
    let src = big.data();
    let dst = out.data_mut();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut acc = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((x * 2 + dx).min(bw - 1), (y * 2 + dy).min(bh - 1));
                let i = (sy * bw + sx) * 4;
                for c in 0..4 {
                    acc[c] += src[i + c] as u32;
                }
            }
            let o = (y * w as usize + x) * 4;
            for c in 0..4 {
                dst[o + c] = ((acc[c] + 2) / 4) as u8;
            }
        }
    }
    out
}

/// Traditional-media look applied to one item's pixels (noise in sprite space, so it doesn't swim when zooming).
fn apply_texture(pm: &mut sk::Pixmap, item: &Item, scale: f32) {
    use crate::effects::{blur, smoothstep, value_noise2};
    let mut buf = Buf::from_pixmap(pm);
    let (w, h) = (buf.w, buf.h);
    let seed = item_seed(item);
    let s = scale.max(0.01);
    let tex = item.style.texture.as_str();
    if tex == "soft" {
        let r = match &item.shape {
            Shape::Stroke { width, .. } => width * 0.45,
            _ => 4.0,
        } * s;
        for c in 0..4 {
            let ch: Vec<f32> = buf.px.iter().map(|p| p[c]).collect();
            let b = blur(&ch, w, h, r);
            for (p, v) in buf.px.iter_mut().zip(b) {
                p[c] = v;
            }
        }
        buf.write_to(pm);
        return;
    }
    let edge = if tex == "watercolor" {
        let a = buf.alpha();
        let b = blur(&a, w, h, 5.0 * s);
        Some(a.iter().zip(&b).map(|(a, b)| ((a - b) * 2.5).clamp(0.0, 1.0)).collect::<Vec<f32>>())
    } else {
        None
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let p = &mut buf.px[i];
            if p[3] <= 0.0 {
                continue;
            }
            let (sx, sy) = (x as f32 / s, y as f32 / s);
            let fine = value_noise2(sx / 0.9, sy / 0.9, seed);
            let tooth = value_noise2(sx / 4.0, sy / 2.5, seed ^ 0x51);
            let coarse = value_noise2(sx / 14.0, sy / 14.0, seed ^ 0x77);
            let (k, darken) = match tex {
                "pencil" => {
                    // graphite: diagonal streaks + paper tooth catching the lead, mostly solid
                    let (u, v) = ((sx + sy) * std::f32::consts::FRAC_1_SQRT_2, (sy - sx) * std::f32::consts::FRAC_1_SQRT_2);
                    let streak = value_noise2(u / 6.0, v / 0.7, seed ^ 0x99);
                    (smoothstep(-0.9, 0.1, streak * 0.6 + tooth * 0.5 + fine * 0.25) * 0.9, 0.0)
                }
                "chalk" => (smoothstep(-0.45, 0.2, fine * 0.6 + tooth * 0.6 + coarse * 0.3), 0.0),
                "charcoal" => (smoothstep(-0.7, 0.25, fine * 0.5 + value_noise2(sx / 1.0, sy / 7.0, seed ^ 3) * 0.6 + coarse * 0.3), 0.25),
                "marker" => (0.8 + 0.08 * value_noise2(sx / 0.7, sy / 9.0, seed), 0.0),
                "watercolor" => (0.62 + 0.22 * coarse + 0.08 * fine, edge.as_ref().map(|e| e[i] * 0.45).unwrap_or(0.0)),
                _ => (1.0, 0.0),
            };
            let k = k.clamp(0.0, 1.0);
            for v in p.iter_mut().take(3) {
                *v *= k * (1.0 - darken);
            }
            p[3] *= k;
        }
    }
    buf.write_to(pm);
}

pub fn render_sprite_png(s: &Sprite, scale: f32) -> Result<Vec<u8>, String> {
    render_sprite_hq(s, scale).encode_png().map_err(|e| e.to_string())
}

/// Checkerboard-backed preview (what agents see: transparency is visible).
pub fn render_preview_png(s: &Sprite, scale: f32, checker: bool) -> Result<Vec<u8>, String> {
    let art = render_sprite_hq(s, scale);
    if !checker || s.background.is_some() {
        return art.encode_png().map_err(|e| e.to_string());
    }
    let mut pm = sk::Pixmap::new(art.width(), art.height()).expect("pixmap");
    let cell = 8u32;
    for (i, px) in pm.pixels_mut().iter_mut().enumerate() {
        let x = i as u32 % art.width();
        let y = i as u32 / art.width();
        let v = if ((x / cell) + (y / cell)).is_multiple_of(2) { 236 } else { 212 };
        *px = sk::PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
    }
    pm.draw_pixmap(0, 0, art.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
    pm.encode_png().map_err(|e| e.to_string())
}

/// Agent-facing preview: checkerboard, optional labelled coordinate grid (sprite px)
/// and highlighted items (box + id number), so an agent can place things precisely.
pub fn render_annotated_png(s: &Sprite, scale: f32, checker: bool, grid: bool, highlight: &[String]) -> Result<Vec<u8>, String> {
    let png = render_preview_png(s, scale, checker)?;
    if !grid && highlight.is_empty() {
        return Ok(png);
    }
    let mut pm = sk::Pixmap::decode_png(&png).map_err(|e| e.to_string())?;
    let ts = sk::Transform::from_scale(scale, scale);
    let mut paint = sk::Paint { anti_alias: true, ..Default::default() };
    let label = |pm: &mut sk::Pixmap, text: &str, x: f32, y: f32, color: sk::Color| {
        let size = 9.0;
        let lines = crate::font::layout_plain(text, size);
        let w = text.chars().count() as f32 * size * 0.9;
        let mut pb = sk::PathBuilder::new();
        for l in &lines {
            if let Some(f) = l.first() {
                pb.move_to(f[0] + x + w / 2.0, f[1] + y + size / 2.0);
                for q in &l[1..] {
                    pb.line_to(q[0] + x + w / 2.0, q[1] + y + size / 2.0);
                }
            }
        }
        if let Some(path) = pb.finish() {
            let mut p = sk::Paint { anti_alias: true, ..Default::default() };
            p.set_color(sk::Color::from_rgba8(255, 255, 255, 230));
            let st = sk::Stroke { width: 3.6, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
            pm.stroke_path(&path, &p, &st, sk::Transform::identity(), None);
            p.set_color(color);
            pm.stroke_path(&path, &p, &sk::Stroke { width: 1.4, ..st }, sk::Transform::identity(), None);
        }
    };
    if grid {
        let m = s.width.max(s.height) as f32;
        let step = [8.0f32, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0].into_iter().find(|st| m / st <= 10.0).unwrap_or(1024.0);
        paint.set_color(sk::Color::from_rgba8(230, 0, 120, 70));
        let mut pb = sk::PathBuilder::new();
        let mut v = step;
        while v < s.width as f32 {
            pb.move_to(v, 0.0);
            pb.line_to(v, s.height as f32);
            v += step;
        }
        v = step;
        while v < s.height as f32 {
            pb.move_to(0.0, v);
            pb.line_to(s.width as f32, v);
            v += step;
        }
        if let Some(path) = pb.finish() {
            pm.stroke_path(&path, &paint, &sk::Stroke { width: 1.0 / scale, ..Default::default() }, ts, None);
        }
        let c = sk::Color::from_rgba8(170, 0, 90, 255);
        v = step;
        while v < s.width as f32 {
            label(&mut pm, &format!("{}", v as i32), v * scale + 2.0, 2.0, c);
            v += step;
        }
        v = step;
        while v < s.height as f32 {
            label(&mut pm, &format!("{}", v as i32), 2.0, v * scale + 2.0, c);
            v += step;
        }
    }
    for id in highlight {
        let Some(item) = s.layers.iter().flat_map(|l| &l.items).find(|i| &i.id == id) else { continue };
        let Some(b) = item_bounds(item) else { continue };
        if let Some(r) = sk::Rect::from_ltrb(b[0], b[1], b[2], b[3]) {
            paint.set_color(sk::Color::from_rgba8(240, 138, 75, 255));
            let path = sk::PathBuilder::from_rect(r);
            pm.stroke_path(&path, &paint, &sk::Stroke { width: 2.0 / scale, dash: sk::StrokeDash::new(vec![6.0 / scale, 4.0 / scale], 0.0), ..Default::default() }, ts, None);
            let num = id.rsplit('_').next().unwrap_or(id);
            label(&mut pm, num, b[0] * scale + 2.0, (b[1] * scale - 12.0).max(1.0), sk::Color::from_rgba8(200, 90, 20, 255));
        }
    }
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
