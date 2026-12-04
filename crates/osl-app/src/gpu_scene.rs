//! `osl_core` sprite → Vello scene.
//!
//! Plain vector items (every `Shape` that `geom` turns into primitives, with solid or gradient
//! fills, ink strokes, opacity and erase) are encoded as Vello paths and rasterized on the GPU,
//! using the same primitives (`render::item_prims`) and the same draw order as `render.rs`, so
//! the shapes match the CPU renderer.
//!
//! Items and layers with effects (materials are effect stacks) run them on the GPU too
//! (`gpu_fx`): the item / layer is rasterized by Vello into a tile, the effects run as compute
//! passes, and the result is drawn as an image. Those tiles are cached by content (+ light,
//! + scale).
//!
//! Anything with no GPU equivalent yet is rendered by tiny-skia and composited in as an image:
//! - per item: effects without a GPU port, media textures, imported images;
//! - per layer: such effects, paint-engine brush items (they paint onto the layer below them);
//! - per sprite: such post effects (done by the caller, see `gpu_canvas`).
//!
//! Those rasters are cached by content (+ light, + scale), so editing one layer only re-renders
//! that layer, and panning/zooming re-uses what is already rendered.

use crate::gpu_canvas::Gpu;
use crate::gpu_fx::{self, FxImage};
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
    /// Items / layers whose effects run on the GPU.
    pub fx_items: usize,
    pub fx_layers: usize,
    /// Post effects run on the GPU.
    pub fx_post: bool,
    /// Effect tiles (re)computed during the build, and their CPU-side cost (encode + Vello).
    pub fx_renders: usize,
    pub fx_ms: f32,
    /// Effect tiles still to be remade at the wanted scale (on the next builds).
    pub fx_pending: usize,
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
    /// GPU effect tiles remade at the wanted scale during this build, and the pixels left for
    /// more (the first one always goes ahead).
    pub fx_upgrades: usize,
    pub fx_budget: f32,
}

/// Effect-tile pixels to remake at full resolution per build (see `fx_tile`).
const FX_BUDGET: f32 = 1.5e6;

impl Default for RasterCache {
    fn default() -> Self {
        RasterCache { entries: HashMap::new(), pending: HashMap::new(), frame: 0, background: true, stats: Stats::default(), fx_upgrades: 0, fx_budget: FX_BUDGET }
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
        self.fx_upgrades = 0;
        self.fx_budget = FX_BUDGET;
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
        && item.clip.is_none()
}

/// Can this item's effect stack (its material's, then its own) run on the GPU?
pub fn item_gpu_fx(item: &Item) -> bool {
    !matches!(item.shape, Shape::Brush { .. } | Shape::Image { .. })
        && item.style.texture.is_empty()
        && item.clip.is_none()
        && (item.material.is_some() || !item.effects.is_empty())
        && render::item_effect_stack(item).iter().all(gpu_fx::supported)
}

fn has_brush(layer: &Layer) -> bool {
    // brush items paint onto (smudge, wet-mix with) what is already on the layer
    layer.items.iter().any(|i| i.visible && matches!(i.shape, Shape::Brush { .. }))
}

/// Do the layer's effects run on the GPU (over its composited items)?
pub fn layer_gpu_fx(layer: &Layer) -> bool {
    !layer.effects.is_empty() && layer.effects.iter().all(gpu_fx::supported) && !has_brush(layer)
}

/// Must the whole layer be rendered by tiny-skia?
pub fn layer_needs_raster(layer: &Layer) -> bool {
    // masked layers (and clip paths, via the raster item path) are rendered by tiny-skia
    has_brush(layer) || layer.mask.as_ref().is_some_and(|m| m.enabled) || (!layer.effects.is_empty() && !layer_gpu_fx(layer))
}

#[cfg(test)]
/// Why a sprite (or part of it) still needs the CPU: a list of feature names.
pub fn cpu_features(s: &Sprite) -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    let name = |e: &Effect| serde_json::to_value(e).ok().and_then(|v| v.get("type").and_then(|t| t.as_str()).map(String::from)).unwrap_or_default();
    for e in s.post.iter().filter(|e| !gpu_fx::supported(e)) {
        out.insert(format!("post:{}", name(e)));
    }
    for l in &s.layers {
        for e in l.effects.iter().filter(|e| !gpu_fx::supported(e)) {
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
            for e in render::item_effect_stack(i).iter().filter(|e| !gpu_fx::supported(e)) {
                out.insert(format!("item:{}", name(e)));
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
    Layer { id: String::new(), name: String::new(), visible: true, locked: false, opacity: 1.0, blend: BlendModeOsl::Normal, clip: false, items: vec![item.clone()], effects: vec![], mask: None, group: None }
}

/// Sprite-space bounds an item can paint into, with its effects.
fn item_reach_bounds(item: &Item) -> Option<[f32; 4]> {
    let b = render::item_bounds(item)?;
    let pad = gpu_fx::stack_reach(&render::item_effect_stack(item), b);
    Some([b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad])
}

fn union(a: Option<[f32; 4]>, b: [f32; 4]) -> [f32; 4] {
    match a {
        None => b,
        Some(a) => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
    }
}

/// Draws tile content into a tile-local scene.
pub type DrawTile<'a> = Box<dyn FnOnce(&mut Scene, &View, &mut Gpu, &mut RasterCache) + 'a>;

/// What an effect tile runs over.
pub enum TileContent<'a> {
    /// Plain vector items, rasterized by tiny-skia like the CPU renderer does before its
    /// effects. Effects threshold coverage at 0.5 (distance fields, bevels), so the input must
    /// match tiny-skia's anti-aliasing exactly, which Vello's analytic coverage doesn't.
    Cpu(Layer),
    /// Anything else (nested effect tiles, CPU rasters…), drawn into a tile-local Vello scene.
    Scene(DrawTile<'a>),
}

/// A layer that tiny-skia can rasterize cheaply as an effect input: plain items only.
fn plain_layer(items: Vec<Item>) -> Layer {
    Layer { id: String::new(), name: String::new(), visible: true, locked: false, opacity: 1.0, blend: BlendModeOsl::Normal, clip: false, items, effects: vec![], mask: None, group: None }
}

/// `layer` moved so that canvas pixel (tile.x, tile.y) lands on (0, 0) at `scale`.
fn shifted_layer(layer: &Layer, tile: &gpu_fx::Tile) -> Layer {
    let (dx, dy) = (tile.x as f32 / tile.scale, tile.y as f32 / tile.scale);
    let mut l = layer.clone();
    for i in &mut l.items {
        i.transform.x -= dx;
        i.transform.y -= dy;
    }
    l
}

/// An effect tile: `content` rasterized at `scale` around `bounds` (+ `pad`), then `fxs` on
/// the GPU. Cached under `key`.
#[allow(clippy::too_many_arguments)]
pub fn fx_tile(
    gpu: &mut Gpu,
    cache: &mut RasterCache,
    key: u64,
    view: &View,
    sprite: &Sprite,
    bounds: [f32; 4],
    pad: f32,
    fxs: &[Effect],
    content: TileContent,
) -> Option<Arc<FxImage>> {
    let want = view.raster_scale;
    if let Some(r) = gpu.fx_cache.get(key, want) {
        return r;
    }
    // In the editor (background mode) tiles are progressive, like the CPU rasters: a new tile is
    // first made at the sync scale (≤ 2×) so it shows right away, then remade at the wanted
    // scale on later builds, a few per build (`fx_budget`) so no single frame stalls. While
    // dragging, whatever exists is reused and only new content is made (at the sync scale).
    let progressive = cache.background;
    let interactive = progressive && !view.upgrade;
    let best = if progressive { gpu.fx_cache.best(key) } else { None };
    let mut scale = want;
    if let Some(r) = &best {
        if interactive || (cache.fx_upgrades > 0 && cache.fx_budget <= 0.0) {
            cache.stats.inexact += 1;
            if !interactive {
                cache.stats.fx_pending += 1;
            }
            return r.clone();
        }
    } else if progressive {
        scale = want.min(view.sync_scale);
    }
    let t0 = std::time::Instant::now();
    let Some(tile) = gpu_fx::tile_for(bounds, pad, sprite.width, sprite.height, scale) else {
        gpu.fx_cache.put(&mut gpu.renderer, key, want, None, true);
        return None;
    };
    let inexact = cache.stats.inexact;
    let before = cache.stats.fx_ms;
    let premultiplied = matches!(content, TileContent::Cpu(_));
    let input = match content {
        TileContent::Cpu(layer) => {
            let pm = render::render_layer(&shifted_layer(&layer, &tile), tile.w, tile.h, tile.scale);
            let input = gpu.fx.input(&gpu.device, tile.w, tile.h);
            gpu.queue.write_texture(
                vello::wgpu::TexelCopyTextureInfo { texture: &input, mip_level: 0, origin: vello::wgpu::Origin3d::ZERO, aspect: vello::wgpu::TextureAspect::All },
                pm.data(),
                vello::wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(tile.w * 4), rows_per_image: None },
                vello::wgpu::Extent3d { width: tile.w, height: tile.h, depth_or_array_layers: 1 },
            );
            input
        }
        TileContent::Scene(draw) => {
            let mut sub = Scene::new();
            let v = View {
                transform: Affine::scale(tile.scale as f64).then_translate((-tile.x as f64, -tile.y as f64).into()),
                raster_scale: tile.scale,
                sync_scale: view.sync_scale.min(tile.scale),
                upgrade: view.upgrade,
            };
            draw(&mut sub, &v, gpu, cache);
            if let (Some(r), true) = (&best, cache.stats.inexact > inexact) {
                // what this tile is made of is still refining: keep the old one until it's done
                cache.stats.fx_pending += 1;
                return r.clone();
            }
            let input = gpu.fx.input(&gpu.device, tile.w, tile.h);
            let params = vello::RenderParams { base_color: peniko::Color::TRANSPARENT, width: tile.w, height: tile.h, antialiasing_method: vello::AaConfig::Area };
            if let Err(e) = gpu.renderer.render_to_texture(&gpu.device, &gpu.queue, &sub, &input.create_view(&Default::default()), &params) {
                gpu.error = Some(e.to_string());
                return None;
            }
            input
        }
    };
    // exact: everything in it was at its own scale
    let exact = cache.stats.inexact == inexact;
    if scale != want {
        cache.stats.inexact += 1;
        if !interactive {
            cache.stats.fx_pending += 1;
        }
    } else if progressive {
        cache.fx_upgrades += 1;
        cache.fx_budget -= (tile.w * tile.h) as f32;
    }
    let out = gpu.fx.run(&gpu.device, &gpu.queue, &input, &tile, premultiplied, fxs, sprite.light.as_ref());
    let img = Arc::new(FxImage::new(&mut gpu.renderer, out, tile));
    gpu.fx_cache.put(&mut gpu.renderer, key, scale, Some(img.clone()), exact);
    cache.stats.fx_renders += 1;
    // nested tiles already counted themselves
    cache.stats.fx_ms = before + t0.elapsed().as_secs_f32() * 1000.0;
    Some(img)
}

pub fn draw_fx(scene: &mut Scene, img: &FxImage, view: Affine, blend_mode: BlendMode, alpha: f32) {
    let t = img.tile;
    let r = Raster { image: img.image.clone(), x: t.x, y: t.y, scale: t.scale };
    draw_raster(scene, &r, view, blend_mode, alpha);
}

/// A material item paints with the material's base color (like `render_layer_lit`).
fn material_filled(item: &Item) -> Item {
    let mut it = item.clone();
    if let Some(m) = &it.material {
        it.style.fill = Some(Paint::Solid(osl_core::materials::base_color(m)));
    }
    it
}

/// A layer's own pixels (before its opacity / blend): vector items, GPU effect tiles, or CPU
/// rasters.
fn layer_content(scene: &mut Scene, layer: &Layer, sprite: &Sprite, view: &View, cache: &mut RasterCache, gpu: &mut Gpu) {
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
    if layer_gpu_fx(layer) {
        cache.stats.fx_layers += 1;
        let mut bare = layer.clone();
        bare.effects.clear();
        let Some(bounds) = layer.items.iter().filter(|i| i.visible).filter_map(item_reach_bounds).fold(None, |acc, b| Some(union(acc, b))) else { return };
        let pad = gpu_fx::stack_reach(&layer.effects, bounds);
        let key = content_key("fx-layer", &(layer, w, h), light.as_ref());
        // plain items (and images) → tiny-skia, exactly like the CPU; nested effects → Vello
        let plain = bare.items.iter().filter(|i| i.visible).all(|i| item_is_vector(i) || matches!(i.shape, Shape::Image { .. }));
        let content = if plain {
            TileContent::Cpu(plain_layer(bare.items.iter().filter(|i| i.visible).cloned().collect()))
        } else {
            TileContent::Scene(Box::new(|sc: &mut Scene, v: &View, gpu: &mut Gpu, cache: &mut RasterCache| layer_content(sc, &bare, sprite, v, cache, gpu)))
        };
        let img = fx_tile(gpu, cache, key, view, sprite, bounds, pad, &layer.effects, content);
        if let Some(img) = img {
            draw_fx(scene, &img, view.transform, BlendMode::default(), 1.0);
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
        } else if item_gpu_fx(item) {
            cache.stats.fx_items += 1;
            // rendered at full opacity, unerased; opacity and erase are applied here like on the CPU
            let mut it = material_filled(item);
            it.style.opacity = 1.0;
            it.style.erase = false;
            let Some(bounds) = render::item_bounds(&it) else { continue };
            let stack = render::item_effect_stack(&it);
            let pad = gpu_fx::stack_reach(&stack, bounds);
            let key = content_key("fx-item", &(&it, w, h), light.as_ref());
            let mut plain = it.clone();
            plain.material = None;
            plain.effects.clear();
            let img = fx_tile(gpu, cache, key, view, sprite, bounds, pad, &stack, TileContent::Cpu(plain_layer(vec![plain])));
            if let Some(img) = img {
                draw_fx(scene, &img, view.transform, BlendMode::new(Mix::Normal, compose), alpha);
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
pub fn build_layers(scene: &mut Scene, sprite: &Sprite, view: &View, cache: &mut RasterCache, gpu: &mut Gpu) {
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
        if !sprite.layer_shown(layer) || (layer.clip && base.is_none()) {
            continue;
        }
        scene.push_layer(Fill::NonZero, blend(layer.blend), sprite.layer_opacity(layer), view.transform, &area);
        layer_content(scene, layer, sprite, view, cache, gpu);
        if layer.clip {
            // keep only where the base layer has pixels
            scene.push_layer(Fill::NonZero, BlendMode::new(Mix::Normal, Compose::DestIn), 1.0, view.transform, &area);
            layer_content(scene, base.unwrap(), sprite, view, cache, gpu);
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
