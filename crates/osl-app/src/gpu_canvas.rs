//! GPU canvas (experimental): the sprite is rasterized by Vello on the editor's own wgpu device,
//! straight into a texture egui draws. Zoom and pan re-render vector art crisply every frame;
//! CPU-only features come in as cached tiny-skia rasters (see `gpu_scene`).
//!
//! The tiny-skia renderer stays the reference and the export path; this is only the view.

use crate::gpu_scene::{self, RasterCache, Raster, View};
use eframe::egui::{self, Color32, Pos2, Rect};
use eframe::egui_wgpu;
use osl_core::model::Sprite;
use osl_core::tiny_skia;
use std::time::Instant;
use vello::kurbo::Affine;
use vello::wgpu;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};

/// Total CPU-raster area budget (pixels) for one sprite, so every fallback raster fits Vello's
/// image atlas (8192²) at once.
const RASTER_BUDGET: f32 = 24.0e6;

const PREMUL_WGSL: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // Vello writes straight alpha; egui wants premultiplied (both in sRGB space, like tiny-skia)
    let c = textureLoad(src, vec2<i32>(pos.xy), 0);
    return vec4<f32>(c.rgb * c.a, c.a);
}
"#;

/// Vello on a wgpu device (the editor's, or a headless one for tests).
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Renderer,
    pub adapter_name: String,
    premul: wgpu::RenderPipeline,
}

impl Gpu {
    pub fn new(adapter: &wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, String> {
        let caps = adapter.get_downlevel_capabilities();
        if !caps.flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS) {
            return Err("GPU has no compute shaders".into());
        }
        let renderer = Renderer::new(&device, RendererOptions { antialiasing_support: AaSupport::area_only(), ..Default::default() }).map_err(|e| e.to_string())?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("osl premultiply"), source: wgpu::ShaderSource::Wgsl(PREMUL_WGSL.into()) });
        let premul = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("osl premultiply"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Gpu { device, queue, renderer, adapter_name: adapter.get_info().name, premul })
    }

    #[cfg(test)]
    /// A device of its own (tests, benchmarks). Err when there is no usable GPU adapter.
    pub fn headless() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).map_err(|e| e.to_string())?;
        Gpu::new(&adapter, device, queue)
    }

    fn vello_texture(&self, w: u32, h: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("osl vello target"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn render(&mut self, scene: &Scene, view: &wgpu::TextureView, w: u32, h: u32) -> Result<(), String> {
        let params = RenderParams { base_color: vello::peniko::Color::TRANSPARENT, width: w, height: h, antialiasing_method: AaConfig::Area };
        self.renderer.render_to_texture(&self.device, &self.queue, scene, view, &params).map_err(|e| e.to_string())
    }

    /// Straight-alpha Vello output → premultiplied texture egui can draw.
    fn premultiply(&self, src: &wgpu::TextureView, dst: &wgpu::TextureView) {
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.premul.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) }],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("osl premultiply"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.premul);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }

    /// Read a Vello target back as a premultiplied pixmap.
    fn readback(&self, tex: &wgpu::Texture, w: u32, h: u32) -> Result<tiny_skia::Pixmap, String> {
        let bpr = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("osl readback"),
            size: (bpr * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let mut pm = tiny_skia::Pixmap::new(w, h).ok_or("empty readback")?;
        {
            let data = slice.get_mapped_range().map_err(|e| e.to_string())?;
            let out = pm.data_mut();
            for y in 0..h as usize {
                let row = &data[y * bpr as usize..y * bpr as usize + w as usize * 4];
                for (d, s) in out[y * w as usize * 4..(y + 1) * w as usize * 4].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                    let a = s[3] as u32;
                    let pre = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                    d.copy_from_slice(&[pre(s[0]), pre(s[1]), pre(s[2]), s[3]]);
                }
            }
        }
        buf.unmap();
        Ok(pm)
    }

    /// Render `scene` to a new w×h pixmap (premultiplied).
    pub fn render_pixmap(&mut self, scene: &Scene, w: u32, h: u32) -> Result<tiny_skia::Pixmap, String> {
        let tex = self.vello_texture(w, h);
        let view = tex.create_view(&Default::default());
        self.render(scene, &view, w, h)?;
        self.readback(&tex, w, h)
    }
}

/// The post-effects pass: the layers composited on the GPU at `scale`, read back, finished with
/// the sprite's post effects (bloom, sharpen…) on the CPU.
fn post_pixmap(gpu: &mut Gpu, cache: &mut RasterCache, sprite: &Sprite, scale: f32) -> Result<tiny_skia::Pixmap, String> {
    let (w, h) = gpu_scene::canvas_size(sprite.width, sprite.height, scale);
    let mut scene = Scene::new();
    let view = View { transform: Affine::scale(scale as f64), raster_scale: scale, sync_scale: scale, upgrade: false };
    gpu_scene::build_layers(&mut scene, sprite, &view, cache);
    let pm = gpu.render_pixmap(&scene, w, h)?;
    Ok(apply_post(pm, sprite, scale))
}

fn apply_post(mut pm: tiny_skia::Pixmap, sprite: &Sprite, scale: f32) -> tiny_skia::Pixmap {
    use osl_core::effects;
    let mut buf = effects::Buf::from_pixmap(&pm);
    for fx in &sprite.post {
        match &sprite.light {
            Some(l) => effects::apply(&mut buf, &effects::relight(fx, l), scale, None),
            None => effects::apply(&mut buf, fx, scale, None),
        }
    }
    buf.write_to(&mut pm);
    pm
}

/// Encode a whole sprite for `view` (layers, or the finished post-effects raster).
pub fn sprite_scene(gpu: &mut Gpu, cache: &mut RasterCache, sprite: &Sprite, view: &View) -> Result<Scene, String> {
    let mut scene = Scene::new();
    if sprite.post.is_empty() {
        gpu_scene::build_layers(&mut scene, sprite, view, cache);
        return Ok(scene);
    }
    let key = gpu_scene::content_key("sprite", sprite, None);
    let want = view.raster_scale;
    let raster: Option<Raster> = match cache.lookup(key, want) {
        Some(r) => r,
        None => {
            let have = cache.best(key);
            let now = match have {
                Some(r) if cache.background => r,
                _ => {
                    // nothing yet (or no background work): composite right away at the sync scale
                    let s = if cache.background { view.sync_scale.min(want) } else { want };
                    let t = Instant::now();
                    let pm = post_pixmap(gpu, cache, sprite, s)?;
                    cache.stats.cpu_ms += t.elapsed().as_secs_f32() * 1000.0;
                    let r = Raster::from_pixmap(&pm, s);
                    cache.put(key, r.clone(), s);
                    r
                }
            };
            if cache.background && view.upgrade && !cache.is_pending(key, want) && cache.lookup(key, want).is_none() {
                // once every layer raster exists at the wanted scale, composite on the GPU now
                // and run the (slow) post effects on a worker thread
                let probe = View { transform: Affine::IDENTITY, raster_scale: want, sync_scale: view.sync_scale, upgrade: true };
                let before = cache.stats;
                gpu_scene::build_layers(&mut Scene::new(), sprite, &probe, cache);
                let inexact = cache.stats.inexact - before.inexact;
                cache.stats = Stats { vector_items: before.vector_items, raster_items: before.raster_items, raster_layers: before.raster_layers, ..cache.stats };
                if inexact == 0 {
                    let (w, h) = gpu_scene::canvas_size(sprite.width, sprite.height, want);
                    let mut scene = Scene::new();
                    let v = View { transform: Affine::scale(want as f64), raster_scale: want, sync_scale: want, upgrade: false };
                    gpu_scene::build_layers(&mut scene, sprite, &v, cache);
                    let pm = gpu.render_pixmap(&scene, w, h)?;
                    let s = sprite.clone();
                    cache.spawn(key, want, Box::new(move || apply_post(pm, &s, want)));
                }
            }
            now
        }
    };
    if let Some(r) = raster {
        gpu_scene::draw_sprite_raster(&mut scene, &r, view.transform);
    }
    Ok(scene)
}
use gpu_scene::Stats;

#[cfg(test)]
/// Render a sprite fully on the GPU path at `scale` (whole canvas), for parity tests and
/// benchmarks. Same size and layout as `render::render_sprite(s, scale)`.
pub fn render_sprite(gpu: &mut Gpu, cache: &mut RasterCache, sprite: &Sprite, scale: f32) -> Result<tiny_skia::Pixmap, String> {
    cache.begin();
    let view = View { transform: Affine::scale(scale as f64), raster_scale: scale, sync_scale: scale, upgrade: false };
    let scene = sprite_scene(gpu, cache, sprite, &view)?;
    let (w, h) = gpu_scene::canvas_size(sprite.width, sprite.height, scale);
    let pm = gpu.render_pixmap(&scene, w, h);
    cache.end();
    pm
}

// ------------------------------------------------------------------ editor widget

struct Target {
    vello_view: wgpu::TextureView,
    display_view: wgpu::TextureView,
    size: (u32, u32),
    id: egui::TextureId,
}

/// The canvas view: owns the Vello renderer and the fallback-raster cache.
pub struct GpuCanvas {
    gpu: Gpu,
    render_state: egui_wgpu::RenderState,
    cache: RasterCache,
    target: Option<Target>,
    key: Option<(u64, [i32; 6], u32, bool)>,
    pub stats: Stats,
    /// Last full re-render (scene build + GPU), ms.
    pub frame_ms: f32,
    pub error: Option<String>,
}

impl GpuCanvas {
    /// None when eframe isn't on wgpu or the GPU can't run Vello's compute shaders.
    pub fn new(render_state: Option<&egui_wgpu::RenderState>) -> Result<Self, String> {
        let rs = render_state.ok_or("not running on wgpu")?;
        let gpu = Gpu::new(&rs.adapter, rs.device.clone(), rs.queue.clone())?;
        Ok(GpuCanvas { gpu, render_state: rs.clone(), cache: RasterCache::default(), target: None, key: None, stats: Stats::default(), frame_ms: 0.0, error: None })
    }

    pub fn adapter_name(&self) -> &str {
        &self.gpu.adapter_name
    }

    fn ensure_target(&mut self, w: u32, h: u32) -> &Target {
        // grow in 256 px steps so resizing the panel doesn't reallocate every frame
        let need = (w.div_ceil(256) * 256, h.div_ceil(256) * 256);
        if self.target.as_ref().is_none_or(|t| t.size.0 < w || t.size.1 < h) {
            let device = &self.gpu.device;
            let vello = self.gpu.vello_texture(need.0, need.1);
            let display = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("osl canvas"),
                size: wgpu::Extent3d { width: need.0, height: need.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let vello_view = vello.create_view(&Default::default());
            let display_view = display.create_view(&Default::default());
            let mut r = self.render_state.renderer.write();
            let id = match self.target.take() {
                Some(old) => {
                    r.update_egui_texture_from_wgpu_texture(device, &display_view, wgpu::FilterMode::Nearest, old.id);
                    old.id
                }
                None => r.register_native_texture(device, &display_view, wgpu::FilterMode::Nearest),
            };
            self.target = Some(Target { vello_view, display_view, size: need, id });
        }
        self.target.as_ref().unwrap()
    }

    /// Draw `sprite` into `canvas_rect` (points), clipped to `clip`. `rev` changes on every edit.
    /// False on a GPU error (the caller falls back to the CPU canvas).
    pub fn paint(&mut self, painter: &egui::Painter, sprite: &Sprite, rev: u64, canvas_rect: Rect, clip: Rect, interactive: bool) -> bool {
        if self.error.is_some() {
            return false;
        }
        let ppp = painter.ctx().pixels_per_point();
        let vis = canvas_rect.intersect(clip);
        if vis.width() <= 0.0 || vis.height() <= 0.0 {
            return true;
        }
        let px0 = [(vis.min.x * ppp).floor() as i32, (vis.min.y * ppp).floor() as i32];
        let px1 = [(vis.max.x * ppp).ceil() as i32, (vis.max.y * ppp).ceil() as i32];
        let (w, h) = ((px1[0] - px0[0]).max(1) as u32, (px1[1] - px0[1]).max(1) as u32);
        let scale = canvas_rect.width() / sprite.width.max(1) as f32 * ppp;
        // whole device pixels, so rasters drawn 1:1 stay sharp
        let origin = [(canvas_rect.min.x * ppp).round() as i32 - px0[0], (canvas_rect.min.y * ppp).round() as i32 - px0[1]];
        let view_scale_bits = scale.to_bits();

        let landed = self.cache.begin();
        let key = (rev, [px0[0], px0[1], px1[0], px1[1], origin[0], origin[1]], view_scale_bits, interactive);
        if landed || self.key != Some(key) || self.target.is_none() {
            let t = Instant::now();
            let view = View {
                transform: Affine::translate((origin[0] as f64, origin[1] as f64)) * Affine::scale(scale as f64),
                raster_scale: raster_scale(sprite, scale),
                sync_scale: if interactive { 1.5 } else { 2.0 },
                // full-resolution re-renders of what is being dragged would be stale on arrival
                upgrade: !interactive,
            };
            let res = sprite_scene(&mut self.gpu, &mut self.cache, sprite, &view).and_then(|scene| {
                let t = self.ensure_target(w, h);
                let (vv, dv) = (t.vello_view.clone(), t.display_view.clone());
                self.gpu.render(&scene, &vv, w, h)?;
                self.gpu.premultiply(&vv, &dv);
                Ok(())
            });
            self.cache.end();
            if let Err(e) = res {
                self.error = Some(e);
                return false;
            }
            self.stats = self.cache.stats;
            self.frame_ms = t.elapsed().as_secs_f32() * 1000.0;
            self.key = Some(key);
        } else {
            self.cache.end();
        }
        if self.cache.stats.pending > 0 {
            painter.ctx().request_repaint_after(std::time::Duration::from_millis(30));
        }
        let t = self.target.as_ref().unwrap();
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(w as f32 / t.size.0 as f32, h as f32 / t.size.1 as f32));
        let r = Rect::from_min_max(Pos2::new(px0[0] as f32 / ppp, px0[1] as f32 / ppp), Pos2::new(px1[0] as f32 / ppp, px1[1] as f32 / ppp));
        painter.image(t.id, r, uv, Color32::WHITE);
        let st = &self.stats;
        let note = format!(
            "GPU {:.1} ms · {} vector · {} CPU layers · {} CPU items{}",
            self.frame_ms,
            st.vector_items,
            st.raster_layers,
            st.raster_items,
            if st.pending > 0 { format!(" · refining {}", st.pending) } else { String::new() }
        );
        painter.text(clip.left_bottom() + egui::vec2(8.0, -6.0), egui::Align2::LEFT_BOTTOM, note, egui::FontId::monospace(10.0), Color32::from_gray(150));
        true
    }

    /// Drop every cached raster (e.g. after the GPU canvas is switched off).
    pub fn clear(&mut self) {
        self.cache.clear();
        self.key = None;
    }
}

/// CPU-raster scale for a view scale: quarter-octave steps (small zoom changes reuse rasters),
/// within the atlas budget.
pub fn raster_scale(sprite: &Sprite, view_scale: f32) -> f32 {
    let units = 1 + sprite.layers.iter().filter(|l| l.visible).map(|l| if gpu_scene::layer_needs_raster(l) { 1 } else { l.items.iter().filter(|i| !gpu_scene::item_is_vector(i)).count() }).sum::<usize>();
    let area = (sprite.width * sprite.height).max(1) as f32;
    let cap = (RASTER_BUDGET / (units as f32 * area)).sqrt();
    let s = 2f32.powf((view_scale.max(0.01).log2() * 4.0).ceil() / 4.0);
    s.min(cap).max(0.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<(String, Sprite)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut out = vec![];
        for f in ["features.osl", "gallery.osl", "hero/hero_symbols.osl"] {
            let p = osl_core::load(&root.join(f)).expect("sample");
            for s in p.sprites {
                out.push((format!("{f}:{}", s.name), s));
            }
        }
        out
    }

    /// Mean / max absolute channel difference (0..255) and share of pixels off by more than 16.
    fn diff(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap) -> (f32, u8, f32) {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        let (mut sum, mut max, mut bad) = (0u64, 0u8, 0usize);
        for (p, q) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)) {
            let d = (0..4).map(|i| p[i].abs_diff(q[i])).max().unwrap();
            sum += (0..4).map(|i| p[i].abs_diff(q[i]) as u64).sum::<u64>();
            max = max.max(d);
            if d > 16 {
                bad += 1;
            }
        }
        let n = (a.width() * a.height()) as f32;
        (sum as f32 / (n * 4.0), max, bad as f32 / n)
    }

    fn gpu() -> Option<Gpu> {
        match Gpu::headless() {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                None
            }
        }
    }

    /// The sample with every CPU-only feature stripped, so all of it goes through Vello paths.
    fn vector_only(s: &Sprite) -> Sprite {
        let mut v = s.clone();
        v.post.clear();
        for l in &mut v.layers {
            l.effects.clear();
            l.items.retain(|i| !matches!(i.shape, osl_core::model::Shape::Brush { .. } | osl_core::model::Shape::Image { .. }));
            for i in &mut l.items {
                i.effects.clear();
                i.material = None;
                i.style.texture.clear();
            }
        }
        v
    }

    /// Every sample sprite, GPU vs CPU at 1× and 2×.
    #[test]
    fn gpu_matches_cpu() {
        let Some(mut gpu) = gpu() else { return };
        let mut cache = RasterCache::synchronous();
        println!("adapter: {}", gpu.adapter_name);
        println!("{:<34} {:>5} {:>7} {:>5} {:>7}  cpu-only features", "sprite", "scale", "mean", "max", ">16");
        let mut worst = 0.0f32;
        let all = samples().into_iter().flat_map(|(n, s)| {
            let v = vector_only(&s);
            [(n.clone(), s), (format!("{n} [vector]"), v)]
        });
        for (name, s) in all {
            for scale in [1.0, 2.0] {
                let cpu = osl_core::render::render_sprite(&s, scale);
                let g = render_sprite(&mut gpu, &mut cache, &s, scale).expect("gpu render");
                let (mean, max, bad) = diff(&cpu, &g);
                worst = worst.max(bad);
                println!("{name:<34} {scale:>5} {mean:>7.3} {max:>5} {:>6.2}%  {}", bad * 100.0, gpu_scene::cpu_features(&s).join(", "));
                if std::env::var("OSL_DUMP").is_ok() {
                    let dir = std::path::PathBuf::from(std::env::var("OSL_DUMP").unwrap());
                    std::fs::create_dir_all(&dir).unwrap();
                    let n = name.replace(['/', ':'], "_");
                    cpu.save_png(dir.join(format!("{n}@{scale}_cpu.png"))).unwrap();
                    g.save_png(dir.join(format!("{n}@{scale}_gpu.png"))).unwrap();
                }
                // anti-aliasing differs at edges; a real mismatch (missing / misplaced shape,
                // wrong blend) moves far more pixels than this
                assert!(bad < 0.02, "{name} @{scale}: {:.2}% of pixels differ by more than 16", bad * 100.0);
                assert!(mean < 2.0, "{name} @{scale}: mean difference {mean}");
            }
        }
        println!("worst share of pixels off by >16: {:.3}%", worst * 100.0);
    }

    /// Frame times for the heavy sprites: the CPU canvas (full re-render) vs the GPU canvas, at
    /// 100 / 400 / 1600 % zoom in a 1200×800 viewport.
    /// `cargo test --release -p openspritelab gpu_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn gpu_bench() {
        let Some(mut gpu) = gpu() else { return };
        println!("adapter: {}", gpu.adapter_name);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut list: Vec<Sprite> = osl_core::load(&root.join("hero/hero_symbols.osl")).unwrap().sprites;
        list.extend(osl_core::load(&root.join("gallery.osl")).unwrap().sprites.into_iter().filter(|s| s.name == "slot_symbol" || s.name == "flame_sword"));
        let (vw, vh) = (1200u32, 800u32);
        let tex = gpu.vello_texture(vw, vh);
        let tv = tex.create_view(&Default::default());
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        // one editor frame: scene build (+ any CPU raster misses) + GPU render, waited for
        let frame = |gpu: &mut Gpu, cache: &mut RasterCache, s: &Sprite, zoom: f32, dx: f64, sync: f32| -> f64 {
            let t = Instant::now();
            cache.begin();
            let ox = vw as f64 / 2.0 - s.width as f64 * zoom as f64 / 2.0 + dx;
            let oy = vh as f64 / 2.0 - s.height as f64 * zoom as f64 / 2.0;
            let v = View { transform: Affine::translate((ox.round(), oy.round())) * Affine::scale(zoom as f64), raster_scale: raster_scale(s, zoom), sync_scale: sync, upgrade: sync >= 2.0 };
            let scene = sprite_scene(gpu, cache, s, &v).unwrap();
            gpu.render(&scene, &tv, vw, vh).unwrap();
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            cache.end();
            ms(t)
        };
        let wait_jobs = |cache: &mut RasterCache| {
            while cache.stats.pending > 0 || cache.pending_len() > 0 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                cache.begin();
                cache.end();
            }
        };
        println!("{:<12} {:>5} | {:>10} | {:>9} {:>10} | {:>8} {:>9} {:>9} | {:>6}", "sprite", "zoom", "CPU frame", "GPU first", "GPU sharp", "GPU pan", "GPU drag", "drag CPU", "rs");
        for s in &list {
            for zoom in [1.0f32, 4.0, 16.0] {
                // CPU canvas: one full render at the display scale (capped at 2048 px like the editor)
                let cs = zoom.min(2048.0 / s.width.max(s.height) as f32);
                let t = Instant::now();
                let _ = osl_core::render::render_sprite(s, cs);
                let cpu = ms(t);

                let mut cache = RasterCache::default();
                // first frame (empty cache, rasters at ≤2×), then until everything is sharp
                let first = frame(&mut gpu, &mut cache, s, zoom, 0.0, 2.0);
                let t = Instant::now();
                loop {
                    wait_jobs(&mut cache);
                    frame(&mut gpu, &mut cache, s, zoom, 0.0, 2.0);
                    if cache.stats.inexact == 0 && cache.pending_len() == 0 {
                        break;
                    }
                }
                let sharp = first + ms(t);
                // pan / zoom within cached rasters
                let pan = (0..10).map(|i| frame(&mut gpu, &mut cache, s, zoom, i as f64 * 3.0, 2.0)).sum::<f64>() / 10.0;
                // drag the topmost item: 10 moves (its layer re-rasterized at 1.5× each move)
                let mut e = s.clone();
                let mut drag = vec![];
                let mut drag_cpu = 0.0;
                for i in 0..10 {
                    if let Some(it) = e.layers.iter_mut().rev().filter(|l| l.visible).flat_map(|l| l.items.iter_mut()).next() {
                        it.transform.x += 1.0;
                    }
                    drag.push(frame(&mut gpu, &mut cache, &e, zoom, 0.0, 1.5));
                    if i > 0 {
                        drag_cpu += cache.stats.cpu_ms as f64;
                    }
                }
                let drag_avg = drag[1..].iter().sum::<f64>() / 9.0;
                wait_jobs(&mut cache);
                println!(
                    "{:<12} {:>4}% | {cpu:>8.1}ms | {first:>7.1}ms {sharp:>8.1}ms | {pan:>6.1}ms {drag_avg:>7.1}ms {:>7.1}ms | {:>6.2}",
                    s.name, (zoom * 100.0) as u32, drag_cpu / 9.0, raster_scale(s, zoom)
                );
            }
        }
    }
}
