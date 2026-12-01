//! `osl_core` sprite → Vello scene.
//!
//! Plain vector items (every `Shape` that `geom` turns into primitives, with solid or gradient
//! fills, ink strokes, opacity and erase) are encoded as Vello paths and rasterized on the GPU,
//! using the same primitives (`render::item_prims`) and the same draw order as `render.rs`, so
//! the shapes match the CPU renderer.
//!
//! Anything with no GPU equivalent yet is rendered by tiny-skia and composited in as an image:
//! - per item: item effects, materials, media textures, imported images;
//! - per layer: layer effects, paint-engine brush items (they paint onto the layer below them);
//! - per sprite: post effects (done by the caller, see `gpu_canvas`).
//!
//! Those rasters are cached by content (+ light, + scale), so editing one layer only re-renders
//! that layer, and panning/zooming re-uses what is already rendered.

use osl_core::model::*;
use osl_core::render;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::mpsc;
use std::sync::Arc;
use vello::kurbo::{Affine, BezPath, Cap, Join, Rect, Stroke};
use vello::peniko::{self, BlendMode, Blob, Compose, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, Mix};
use osl_core::tiny_skia;
use vello::Scene;

// ------------------------------------------------------------------ fallback rasters

/// A tiny-skia render cropped to its visible pixels, ready to draw in a Vello scene.
#[derive(Clone)]
pub struct Raster {
    pub image: ImageData,
    /// Crop offset in raster pixels.
    pub x: i32,
    pub y: i32,
    /// Raster pixels per sprite pixel.
    pub scale: f32,
}

impl Raster {
    /// Crop a premultiplied pixmap to its non-transparent pixels. None if it is empty.
    pub fn from_pixmap(pm: &tiny_skia::Pixmap, scale: f32) -> Option<Raster> {
        let (x, y, w, h) = alpha_bounds(pm)?;
        let src = pm.data();
        let pw = pm.width() as usize;
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let i = (row as usize * pw + x as usize) * 4;
            data.extend_from_slice(&src[i..i + w as usize * 4]);
        }
        Some(Raster {
            image: ImageData {
                data: Blob::new(Arc::new(data)),
                format: ImageFormat::Rgba8,
                alpha_type: ImageAlphaType::AlphaPremultiplied,
                width: w,
                height: h,
            },
            x: x as i32,
            y: y as i32,
            scale,
        })
    }

    /// Raster pixels → sprite space.
    fn transform(&self) -> Affine {
        Affine::scale(1.0 / self.scale as f64) * Affine::translate((self.x as f64, self.y as f64))
    }
}

/// Any pixel with alpha > 0 (`render::alpha_bounds` drops faint ones, which would lose glow tails).
fn alpha_bounds(pm: &tiny_skia::Pixmap) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = (pm.width(), pm.height());
    let d = pm.data();
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..h {
        let row = &d[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        if !row.chunks_exact(4).any(|p| p[3] != 0) {
            continue;
        }
        y0 = y0.min(y);
        y1 = y;
        for x in 0..w {
            if row[(x * 4 + 3) as usize] != 0 {
                x0 = x0.min(x);
                x1 = x1.max(x);
            }
        }
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

pub type Job = Box<dyn FnOnce() -> tiny_skia::Pixmap + Send>;

struct Entry {
    rasters: Vec<Option<Raster>>,
    scales: Vec<f32>,
    used: u64,
}

/// What the last scene build did (shown in the status line / used by the benchmarks).
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub vector_items: usize,
    pub raster_items: usize,
    pub raster_layers: usize,
    /// Rasters rendered synchronously during the build (cache misses).
    pub cpu_renders: usize,
    pub cpu_ms: f32,
    /// Rasters drawn at another scale than wanted (their re-render is pending).
    pub inexact: usize,
    /// Background re-renders still running (to the wanted scale).
    pub pending: usize,
}

/// Content-addressed cache of CPU fallback rasters.
pub struct RasterCache {
    entries: HashMap<u64, Entry>,
    pending: HashMap<(u64, u32), mpsc::Receiver<tiny_skia::Pixmap>>,
    frame: u64,
    /// Re-render at the wanted scale on worker threads (the editor). Off: always synchronous
    /// at the wanted scale (tests, benchmarks).
    pub background: bool,
    pub stats: Stats,
}

impl Default for RasterCache {
    fn default() -> Self {
        RasterCache { entries: HashMap::new(), pending: HashMap::new(), frame: 0, background: true, stats: Stats::default() }
    }
}

fn scale_key(s: f32) -> u32 {
    (s * 1000.0).round() as u32
}

impl RasterCache {
    #[cfg(test)]
    /// Everything rendered right away at the wanted scale (tests, benchmarks).
    pub fn synchronous() -> Self {
        RasterCache { background: false, ..Default::default() }
    }

    /// Start a build: collect finished background renders. True if any landed (re-render).
    pub fn begin(&mut self) -> bool {
        self.frame += 1;
        self.stats = Stats::default();
        let mut landed = false;
        let done: Vec<(u64, u32)> = self.pending.iter().filter_map(|(k, rx)| match rx.try_recv() {
            Ok(pm) => {
                if let Some(e) = self.entries.get_mut(&k.0) {
                    let s = k.1 as f32 / 1000.0;
                    e.rasters.push(Raster::from_pixmap(&pm, s));
                    e.scales.push(s);
                    landed = true;
                }
                Some(*k)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(*k),
        }).collect();
        for k in done {
            self.pending.remove(&k);
        }
        landed
    }

    /// Finish a build: drop rasters nothing used in the last two builds.
    /// Finish a build: evict least-recently-used rasters beyond the memory budget. (Not "unused
    /// this frame": a cached post-effects raster hides the layer rasters it was made from, and
    /// those are needed again on the next edit.)
    pub fn end(&mut self) {
        const BUDGET: usize = 384 << 20;
        let f = self.frame;
        let bytes = |e: &Entry| e.rasters.iter().flatten().map(|r| r.image.data.len()).sum::<usize>();
        let mut total: usize = self.entries.values().map(bytes).sum();
        if total > BUDGET {
            let mut old: Vec<(u64, u64, usize)> = self.entries.iter().filter(|(_, e)| e.used < f).map(|(k, e)| (e.used, *k, bytes(e))).collect();
            old.sort_unstable();
            for (_, k, b) in old {
                if total <= BUDGET {
                    break;
                }
                self.entries.remove(&k);
                total -= b;
            }
        }
        self.stats.pending = self.pending.len();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.pending.clear();
    }

    /// The raster for `key` at `want` scale. A brand-new key is rendered right away at `sync`
    /// scale; with `upgrade`, the `want` one follows on a worker thread, and until it lands the
    /// sharpest raster already rendered is used.
    pub fn get(&mut self, key: u64, want: f32, sync: f32, upgrade: bool, make: impl Fn(f32) -> tiny_skia::Pixmap + Send + Clone + 'static) -> Option<Raster> {
        let frame = self.frame;
        let wk = scale_key(want);
        if !self.entries.contains_key(&key) {
            let s = if self.background { sync.min(want) } else { want };
            let t = std::time::Instant::now();
            let pm = make.clone()(s);
            self.stats.cpu_ms += t.elapsed().as_secs_f32() * 1000.0;
            self.stats.cpu_renders += 1;
            self.entries.insert(key, Entry { rasters: vec![Raster::from_pixmap(&pm, s)], scales: vec![s], used: frame });
        }
        let has_want = self.entries[&key].scales.iter().any(|s| scale_key(*s) == wk);
        if !has_want {
            if !self.background {
                let t = std::time::Instant::now();
                let pm = make(want);
                self.stats.cpu_ms += t.elapsed().as_secs_f32() * 1000.0;
                self.stats.cpu_renders += 1;
                self.put(key, Raster::from_pixmap(&pm, want), want);
            } else if upgrade && !self.pending.contains_key(&(key, wk)) {
                self.spawn(key, want, Box::new(move || make(want)));
            }
        }
        let e = self.entries.get_mut(&key)?;
        e.used = frame;
        let i = match e.scales.iter().position(|s| scale_key(*s) == wk) {
            Some(i) => i,
            None => {
                self.stats.inexact += 1;
                (0..e.scales.len()).max_by(|a, b| e.scales[*a].total_cmp(&e.scales[*b]))?
            }
        };
        let chosen = e.rasters[i].clone();
        // keep the chosen raster and the newest other one
        let keep = scale_key(e.scales[i]);
        while e.scales.len() > 2 {
            let j = e.scales.iter().position(|s| scale_key(*s) != keep).unwrap_or(0);
            e.scales.remove(j);
            e.rasters.remove(j);
        }
        chosen
    }

    /// Run `job` on a worker thread; its pixmap becomes `key`'s raster at `scale`.
    pub fn spawn(&mut self, key: u64, scale: f32, job: Job) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.pending.insert((key, scale_key(scale)), rx);
    }

    #[cfg(test)]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_pending(&self, key: u64, scale: f32) -> bool {
        self.pending.contains_key(&(key, scale_key(scale)))
    }

    /// Insert a raster computed elsewhere (the post-effects pass).
    pub fn put(&mut self, key: u64, raster: Option<Raster>, scale: f32) {
        let frame = self.frame;
        let e = self.entries.entry(key).or_insert(Entry { rasters: vec![], scales: vec![], used: frame });
        e.used = frame;
        e.rasters.push(raster);
        e.scales.push(scale);
    }

    /// A raster for `key` at exactly `scale`, if cached (marks it used).
    pub fn lookup(&mut self, key: u64, scale: f32) -> Option<Option<Raster>> {
        let frame = self.frame;
        let e = self.entries.get_mut(&key)?;
        let i = e.scales.iter().position(|s| scale_key(*s) == scale_key(scale))?;
        e.used = frame;
        Some(e.rasters[i].clone())
    }

    /// Any cached raster for `key` (the sharpest), if one exists.
    pub fn best(&mut self, key: u64) -> Option<Option<Raster>> {
        let frame = self.frame;
        let e = self.entries.get_mut(&key)?;
        e.used = frame;
        let i = (0..e.scales.len()).max_by(|a, b| e.scales[*a].total_cmp(&e.scales[*b]))?;
        Some(e.rasters[i].clone())
    }
}

/// Content hash of anything serializable (+ the light, which every effect follows).
pub fn content_key<T: serde::Serialize>(tag: &str, v: &T, light: Option<&Light>) -> u64 {
    let mut h = DefaultHasher::new();
    tag.hash(&mut h);
    serde_json::to_vec(v).unwrap_or_default().hash(&mut h);
    serde_json::to_vec(&light).unwrap_or_default().hash(&mut h);
    h.finish()
}

// ------------------------------------------------------------------ classification

/// Can this item be drawn as Vello paths (no CPU-only feature)?
pub fn item_is_vector(item: &Item) -> bool {
    !matches!(item.shape, Shape::Brush { .. } | Shape::Image { .. })
        && item.effects.is_empty()
        && item.material.is_none()
        && item.style.texture.is_empty()
}

/// Must the whole layer be rendered by tiny-skia?
pub fn layer_needs_raster(layer: &Layer) -> bool {
    // brush items paint onto (smudge, wet-mix with) what is already on the layer
    !layer.effects.is_empty() || layer.items.iter().any(|i| i.visible && matches!(i.shape, Shape::Brush { .. }))
}

#[cfg(test)]
/// Why a sprite (or part of it) still needs the CPU: a list of feature names.
pub fn cpu_features(s: &Sprite) -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    let name = |e: &Effect| serde_json::to_value(e).ok().and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from)).unwrap_or_default();
    for e in &s.post {
        out.insert(format!("post:{}", name(e)));
    }
    for l in &s.layers {
        for e in &l.effects {
            out.insert(format!("layer:{}", name(e)));
        }
        for i in &l.items {
            match &i.shape {
                Shape::Brush { .. } => {
                    out.insert("brush (paint engine)".into());
                }
                Shape::Image { .. } => {
                    out.insert("image".into());
                }
                _ => {}
            }
            for e in &i.effects {
                out.insert(format!("item:{}", name(e)));
            }
            if let Some(m) = &i.material {
                out.insert(format!("material:{}", m.name));
            }
            if !i.style.texture.is_empty() {
                out.insert(format!("texture:{}", i.style.texture));
            }
        }
    }
    out.into_iter().collect()
}

// ------------------------------------------------------------------ vector translation

fn color(c: Color) -> peniko::Color {
    let [r, g, b, a] = c.0;
    peniko::Color::from_rgba8(r, g, b, a)
}

fn solid(c: Color) -> peniko::Brush {
    peniko::Brush::Solid(color(c))
}

fn gradient_stops(s: &[(f32, Color)]) -> Vec<peniko::ColorStop> {
    s.iter().map(|(t, c)| peniko::ColorStop::from((t.clamp(0.0, 1.0), color(*c)))).collect()
}

/// `render::shader` as a Vello brush (same degenerate-case fallbacks).
fn brush(p: &Paint) -> peniko::Brush {
    let fallback = solid(p.base_color());
    match p {
        Paint::Solid(c) => solid(*c),
        Paint::Linear { linear } => {
            if linear.stops.len() < 2 {
                return linear.stops.first().map(|s| solid(s.1)).unwrap_or(fallback);
            }
            let (a, b) = (linear.from, linear.to);
            if ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() < 1e-4 {
                return fallback;
            }
            peniko::Gradient::new_linear((a[0] as f64, a[1] as f64), (b[0] as f64, b[1] as f64))
                .with_stops(gradient_stops(&linear.stops).as_slice())
                .into()
        }
        Paint::Radial { radial } => {
            if radial.stops.len() < 2 {
                return radial.stops.first().map(|s| solid(s.1)).unwrap_or(fallback);
            }
            peniko::Gradient::new_radial((radial.center[0] as f64, radial.center[1] as f64), radial.radius.max(0.01))
                .with_stops(gradient_stops(&radial.stops).as_slice())
                .into()
        }
    }
}

/// `render.rs`'s `path_of`.
fn path_of(contours: &[Vec<[f32; 2]>], closed: bool) -> Option<BezPath> {
    let mut pb = BezPath::new();
    for c in contours {
        if c.is_empty() {
            continue;
        }
        pb.move_to((c[0][0] as f64, c[0][1] as f64));
        if c.len() == 1 {
            pb.line_to((c[0][0] as f64 + 0.01, c[0][1] as f64));
        }
        for p in &c[1..] {
            pb.line_to((p[0] as f64, p[1] as f64));
        }
        if closed && c.len() > 2 {
            pb.close_path();
        }
    }
    (!pb.elements().is_empty()).then_some(pb)
}

pub fn item_affine(t: &Transform) -> Affine {
    Affine::translate((t.x as f64, t.y as f64)) * Affine::rotate((t.rotation as f64).to_radians()) * Affine::scale_non_uniform(t.scale_x as f64, t.scale_y as f64)
}

fn round_stroke(w: f32) -> Stroke {
    Stroke::new(w as f64).with_caps(Cap::Round).with_join(Join::Round)
}

/// `render.rs`'s `draw_item` for vector items: same primitives, same order, same paints.
fn draw_item(scene: &mut Scene, item: &Item, base: Affine) {
    let ts = base * item_affine(&item.transform);
    let style = &item.style;
    let ink = style.stroke.as_ref().filter(|s| s.width > 0.0);
    for prim in render::item_prims(item) {
        let Some(path) = path_of(&prim.contours, prim.closed) else { continue };
        let rule = if prim.even_odd { Fill::EvenOdd } else { Fill::NonZero };
        let fill = match prim.color {
            Some(c) => Some(Paint::Solid(c.shade(prim.shade))),
            None => style.fill.as_ref().map(|f| f.shaded(prim.shade)),
        };
        match prim.line_width {
            Some(lw) if lw <= 0.0 => {
                if let Some(s) = ink {
                    scene.stroke(&round_stroke(s.width), ts, &solid(s.color), None, &path);
                } else if let Some(f) = &fill {
                    scene.stroke(&round_stroke(2.0), ts, &brush(f), None, &path);
                }
            }
            Some(lw) => {
                if let (Some(s), false) = (ink, prim.detail) {
                    scene.stroke(&round_stroke(lw + 2.0 * s.width), ts, &solid(s.color), None, &path);
                }
                if let Some(f) = &fill {
                    scene.stroke(&round_stroke(lw), ts, &brush(f), None, &path);
                }
            }
            None => {
                if let (Some(s), false) = (ink, prim.detail) {
                    let w = if fill.is_some() { s.width * 2.0 } else { s.width };
                    scene.stroke(&round_stroke(w), ts, &solid(s.color), None, &path);
                }
                if let Some(f) = &fill {
                    let b = match (f, prim.grad > 0.0, osl_core::geom::bounds(std::slice::from_ref(&prim))) {
                        (Paint::Solid(c), true, Some(b)) => peniko::Gradient::new_linear((b[0] as f64, b[1] as f64), (b[2] as f64, b[3] as f64))
                            .with_stops([(0.0, color(c.shade(prim.grad))), (1.0, color(c.shade(-prim.grad)))])
                            .into(),
                        _ => brush(f),
                    };
                    scene.fill(rule, ts, &b, None, &path);
                }
            }
        }
    }
}

fn blend(b: BlendModeOsl) -> BlendMode {
    match b {
        BlendModeOsl::Normal => BlendMode::new(Mix::Normal, Compose::SrcOver),
        BlendModeOsl::Multiply => Mix::Multiply.into(),
        BlendModeOsl::Screen => Mix::Screen.into(),
        BlendModeOsl::Overlay => Mix::Overlay.into(),
        BlendModeOsl::Add => BlendMode::new(Mix::Normal, Compose::Plus),
        BlendModeOsl::Darken => Mix::Darken.into(),
        BlendModeOsl::Lighten => Mix::Lighten.into(),
        BlendModeOsl::ColorDodge => Mix::ColorDodge.into(),
    }
}
use osl_core::model::BlendMode as BlendModeOsl;

// ------------------------------------------------------------------ scene

/// How a sprite maps onto the render target.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Sprite space → target pixels.
    pub transform: Affine,
    /// Scale CPU fallback rasters should have (raster px per sprite px).
    pub raster_scale: f32,
    /// Scale to render brand-new rasters at right away (lower while dragging; the full
    /// `raster_scale` follows in the background).
    pub sync_scale: f32,
    /// Re-render rasters at `raster_scale` in the background when only another scale exists.
    pub upgrade: bool,
}

fn draw_raster(scene: &mut Scene, r: &Raster, view: Affine, blend_mode: BlendMode, alpha: f32) {
    let t = view * r.transform();
    let full = blend_mode == BlendMode::new(Mix::Normal, Compose::SrcOver) && alpha >= 0.999;
    if !full {
        let rect = Rect::new(0.0, 0.0, r.image.width as f64, r.image.height as f64);
        scene.push_layer(Fill::NonZero, blend_mode, alpha, t, &rect);
    }
    let img = ImageBrush::new(r.image.clone()).with_quality(peniko::ImageQuality::Medium);
    scene.draw_image(&img, t);
    if !full {
        scene.pop_layer();
    }
}

/// A one-item layer: tiny-skia renders it exactly as `render_layer_lit` would inside its layer.
fn solo_layer(item: &Item) -> Layer {
    Layer { id: String::new(), name: String::new(), visible: true, locked: false, opacity: 1.0, blend: BlendModeOsl::Normal, clip: false, items: vec![item.clone()], effects: vec![] }
}

/// A layer's own pixels (before its opacity / blend): vector items, or CPU rasters.
fn layer_content(scene: &mut Scene, layer: &Layer, sprite: &Sprite, view: &View, cache: &mut RasterCache) {
    let light = sprite.light.clone();
    let (w, h) = (sprite.width, sprite.height);
    if layer_needs_raster(layer) {
        cache.stats.raster_layers += 1;
        let key = content_key("layer", layer, light.as_ref());
        let l = layer.clone();
        let make = move |s: f32| {
            let (cw, ch) = canvas_size(w, h, s);
            render::render_layer_lit(&l, cw, ch, s, light.as_ref())
        };
        if let Some(r) = cache.get(key, view.raster_scale, view.sync_scale, view.upgrade, make) {
            draw_raster(scene, &r, view.transform, BlendMode::default(), 1.0);
        }
        return;
    }
    let area = Rect::new(0.0, 0.0, w as f64, h as f64);
    for item in layer.items.iter().filter(|i| i.visible) {
        let st = &item.style;
        let compose = if st.erase { Compose::DestOut } else { Compose::SrcOver };
        let alpha = st.opacity.clamp(0.0, 1.0);
        if item_is_vector(item) {
            cache.stats.vector_items += 1;
            let group = st.opacity < 0.999 || st.erase;
            if group {
                scene.push_layer(Fill::NonZero, BlendMode::new(Mix::Normal, compose), alpha, view.transform, &area);
            }
            draw_item(scene, item, view.transform);
            if group {
                scene.pop_layer();
            }
        } else {
            cache.stats.raster_items += 1;
            // render at full opacity, unerased; opacity and erase are applied here like on the CPU
            let mut it = item.clone();
            it.style.opacity = 1.0;
            it.style.erase = false;
            let key = content_key("item", &it, light.as_ref());
            let l = solo_layer(&it);
            let light = light.clone();
            let make = move |s: f32| {
                let (cw, ch) = canvas_size(w, h, s);
                render::render_layer_lit(&l, cw, ch, s, light.as_ref())
            };
            if let Some(r) = cache.get(key, view.raster_scale, view.sync_scale, view.upgrade, make) {
                draw_raster(scene, &r, view.transform, BlendMode::new(Mix::Normal, compose), alpha);
            }
        }
    }
}

pub fn canvas_size(w: u32, h: u32, scale: f32) -> (u32, u32) {
    (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1))
}

/// Encode the sprite's background + layers (not its post effects) into `scene`.
pub fn build_layers(scene: &mut Scene, sprite: &Sprite, view: &View, cache: &mut RasterCache) {
    let area = Rect::new(0.0, 0.0, sprite.width as f64, sprite.height as f64);
    if let Some(bg) = sprite.background {
        scene.fill(Fill::NonZero, view.transform, color(bg), None, &area);
    }
    // clipping masks clip to the nearest non-clipped layer below
    let mut base: Option<&Layer> = None;
    for layer in &sprite.layers {
        if !layer.clip {
            base = None;
        }
        if !layer.visible || (layer.clip && base.is_none()) {
            continue;
        }
        scene.push_layer(Fill::NonZero, blend(layer.blend), layer.opacity.clamp(0.0, 1.0), view.transform, &area);
        layer_content(scene, layer, sprite, view, cache);
        if layer.clip {
            // keep only where the base layer has pixels
            scene.push_layer(Fill::NonZero, BlendMode::new(Mix::Normal, Compose::DestIn), 1.0, view.transform, &area);
            layer_content(scene, base.unwrap(), sprite, view, cache);
            scene.pop_layer();
        } else {
            base = Some(layer);
        }
        scene.pop_layer();
    }
}

/// Draw a finished (post-processed) sprite raster.
pub fn draw_sprite_raster(scene: &mut Scene, r: &Raster, view: Affine) {
    draw_raster(scene, r, view, BlendMode::default(), 1.0);
}
