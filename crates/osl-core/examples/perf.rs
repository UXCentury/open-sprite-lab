//! Render timing report: `cargo run --release -p osl-core --example perf -- examples/hero/hero_symbols.osl ...`
//! Times whole-sprite renders, per-layer cost, effect cost by type, undo snapshots,
//! a growing brush stroke, the magic wand and PNG encoding. Single-threaded, like the editor's render job.
use osl_core::effects::{self, Buf};
use osl_core::render;
use osl_core::selection::{SelMask, SelOp};
use osl_core::paint::BrushSpec;
use osl_core::{Effect, Project, Shape};
use std::collections::BTreeMap;
use std::time::Instant;

fn ms<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = Instant::now();
    let r = f();
    (r, t.elapsed().as_secs_f64() * 1000.0)
}

/// median of `n` runs
fn med(n: usize, mut f: impl FnMut()) -> f64 {
    let mut v: Vec<f64> = (0..n).map(|_| ms(&mut f).1).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn fx_name(fx: &Effect) -> String {
    serde_json::to_value(fx).ok().and_then(|v| v["type"].as_str().map(String::from)).unwrap_or_else(|| "?".into())
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    for f in &files {
        let (p, load_ms) = ms(|| osl_core::load(std::path::Path::new(f)).unwrap());
        let json_kb = std::fs::metadata(f).map(|m| m.len() / 1024).unwrap_or(0);
        println!("\n=== {f}  ({} sprites, {json_kb} KB, load {load_ms:.1} ms)", p.sprites.len());
        undo_cost(&p);
        sprites(&p);
    }
    if let Some(f) = files.first() {
        paint_breakdown(&osl_core::load(std::path::Path::new(f)).unwrap());
    }
    brush_stroke();
    wand();
    let pm = osl_core::tiny_skia::Pixmap::new(512, 512).unwrap();
    let mut pm2 = pm.clone();
    let t = med(9, || { let b = Buf::from_pixmap(&pm); b.write_to(&mut pm2); });
    println!("\nfull-canvas float round trip 512x512 (done per brush item and per effect stack): {t:.2} ms");
}

fn undo_cost(p: &Project) {
    let ser = med(5, || {
        serde_json::to_string(p).unwrap();
    });
    let s = serde_json::to_string(p).unwrap();
    let de = med(5, || {
        serde_json::from_str::<Project>(&s).unwrap();
    });
    let clone = med(5, || {
        let _ = p.clone();
    });
    println!(
        "undo checkpoint: serialize {ser:.1} ms, restore {de:.1} ms, snapshot {} KB  (x200 history = {} MB)  | plain clone {clone:.2} ms",
        s.len() / 1024,
        s.len() * 200 / 1024 / 1024
    );
}

fn sprites(p: &Project) {
    let mut by_fx: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    let mut rows = vec![];
    let mut cached_edit = vec![];
    for s in &p.sprites {
        let items: usize = s.layers.iter().map(|l| l.items.len()).sum();
        let t1 = med(3, || {
            render::render_sprite(s, 1.0);
        });
        let t2 = med(3, || {
            render::render_sprite(s, 2.0);
        });
        let thq = med(1, || {
            render::render_sprite_hq(s, 1.0);
        });
        let pm = render::render_sprite_hq(s, 1.0);
        if let Ok(d) = std::env::var("PERF_DUMP") {
            render::render_sprite(s, 2.0).save_png(format!("{d}/{}.png", s.name)).unwrap();
        }
        let png = med(1, || {
            pm.encode_png().unwrap();
        });
        // where the time goes at 2x: layer rendering with vs without effects
        let (w, h) = render::canvas_size(s, 2.0);
        let mut layer_fx = 0.0;
        let mut item_fx = 0.0;
        let mut slowest = (String::new(), 0.0f64);
        for l in s.layers.iter().filter(|l| l.visible) {
            let full = med(1, || {
                render::render_layer_lit(l, w, h, 2.0, s.light.as_ref());
            });
            let mut bare = l.clone();
            bare.effects.clear();
            let no_layer_fx = med(1, || {
                render::render_layer_lit(&bare, w, h, 2.0, s.light.as_ref());
            });
            for i in &mut bare.items {
                i.effects.clear();
                i.material = None;
            }
            let no_fx = med(1, || {
                render::render_layer_lit(&bare, w, h, 2.0, s.light.as_ref());
            });
            layer_fx += full - no_layer_fx;
            item_fx += no_layer_fx - no_fx;
            if full > slowest.1 {
                slowest = (l.name.clone(), full);
            }
            // per effect type, on this layer's real pixels
            let base = render::render_layer_lit(&bare, w, h, 2.0, None);
            for fx in &l.effects {
                if matches!(fx, Effect::ColorOverlay { .. }) {
                    continue;
                }
                let mut buf = Buf::from_pixmap(&base);
                let t = ms(|| effects::apply(&mut buf, fx, 2.0, None)).1;
                let e = by_fx.entry(fx_name(fx)).or_default();
                e.0 += 1;
                e.1 += t;
            }
        }
        // editing one layer with a warm layer cache (what the editor pays per change)
        let mut cache = render::LayerCache::default();
        render::render_sprite_cached(s, 2.0, &mut cache);
        let mut edits = vec![];
        for li in 0..s.layers.len() {
            let mut e = s.clone();
            e.layers[li].opacity *= 0.99;
            edits.push(ms(|| render::render_sprite_cached(&e, 2.0, &mut cache)).1);
            render::render_sprite_cached(s, 2.0, &mut cache);
        }
        let warm = med(3, || {
            render::render_sprite_cached(s, 2.0, &mut cache);
        });
        let mut np = s.clone();
        np.post.clear();
        render::render_sprite_cached(&np, 2.0, &mut cache);
        let warm_nopost = med(3, || {
            render::render_sprite_cached(&np, 2.0, &mut cache);
        });
        println!("  {}: all layers cached {warm:.1} ms, without post effects {warm_nopost:.1} ms", s.name);
        edits.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cached_edit.push((s.name.clone(), edits[edits.len() / 2], edits[edits.len() - 1]));
        rows.push((s.name.clone(), s.width, s.height, s.layers.len(), items, t1, t2, thq, png, layer_fx, item_fx, slowest));
    }
    rows.sort_by(|a, b| b.6.partial_cmp(&a.6).unwrap());
    println!(
        "{:<22} {:>9} {:>3} {:>5} | {:>7} {:>7} {:>7} {:>6} | at 2x: {:>8} {:>8}  slowest layer",
        "sprite", "size", "lay", "items", "1x ms", "2x ms", "HQ ms", "png", "layerFX", "itemFX"
    );
    for r in rows.iter().take(15) {
        println!(
            "{:<22} {:>4}x{:<4} {:>3} {:>5} | {:>7.1} {:>7.1} {:>7.1} {:>6.1} | {:>15.1} {:>8.1}  {} ({:.1})",
            r.0.chars().take(22).collect::<String>(), r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9, r.10, r.11 .0, r.11 .1
        );
    }
    let tot2: f64 = rows.iter().map(|r| r.6).sum();
    let fx: f64 = rows.iter().map(|r| r.9 + r.10).sum();
    println!("total at 2x: {tot2:.0} ms, of which effects ≈ {fx:.0} ms ({:.0}%)", fx / tot2.max(1e-9) * 100.0);
    println!("one-layer edit with layer cache at 2x (median / worst layer):");
    for (n, m, w) in &cached_edit {
        println!("  {n:<22} {m:>6.1} ms / {w:>6.1} ms");
    }
    let mut v: Vec<_> = by_fx.into_iter().collect();
    v.sort_by(|a, b| b.1 .1.partial_cmp(&a.1 .1).unwrap());
    println!("layer effects by type (2x, on real layer pixels):");
    for (k, (n, t)) in v.iter().take(12) {
        println!("  {k:<16} x{n:<4} total {t:>8.1} ms   avg {:>6.2} ms", t / *n as f64);
    }
}

/// A stroke growing point by point: the editor re-renders the whole item each frame.
fn brush_stroke() {
    println!("\n=== brush stroke on 512x512 at 2x (cost of one frame as the stroke grows)");
    let mut pts = vec![];
    for i in 0..800 {
        let t = i as f32 / 800.0;
        pts.push([40.0 + 430.0 * t, 256.0 + 140.0 * (t * 18.0).sin(), 0.5 + 0.5 * (t * 7.0).sin().abs()]);
    }
    let brush = BrushSpec { size: 18.0, ..Default::default() };
    let mut p = Project::new("bench");
    let sid = p.add_sprite("bench", 512, 512);
    let lid = p.add_layer(&sid, "L").unwrap();
    p.add_item(&lid, "stroke", Shape::Brush { strokes: vec![vec![]], brush }, Some(osl_core::Style::filled("#1b1b22")), Default::default()).unwrap();
    let mut s = p.sprite(&sid).unwrap().clone();
    let li = s.layers.len() - 1;
    for n in [50, 200, 400, 800] {
        if let Shape::Brush { strokes, .. } = &mut s.layers[li].items[0].shape {
            strokes[0] = pts[..n].to_vec();
        }
        let t = med(3, || {
            render::render_sprite(&s, 2.0);
        });
        println!("  {n:>4} points: {t:>7.1} ms per frame");
    }
}

fn wand() {
    println!("\n=== selection on 1024x1024 (2x mask)");
    let mut rgba = vec![0u8; 1024 * 1024 * 4];
    for y in 0..1024 {
        for x in 0..1024 {
            let d = ((x as f32 - 512.0).powi(2) + (y as f32 - 512.0).powi(2)).sqrt();
            let i = (y * 1024 + x) * 4;
            let v = if d < 380.0 + 20.0 * ((x as f32) * 0.05).sin() { 255 } else { 0 };
            rgba[i..i + 4].copy_from_slice(&[v, v / 2, 0, 255]);
        }
    }
    let mut m = SelMask::new(512, 512, 2.0);
    let t = ms(|| m.wand(&rgba, [256.0, 256.0], 0.1, true, SelOp::Replace)).1;
    let (c, tc) = ms(|| m.contours());
    println!("  wand {t:.1} ms, contours {tc:.1} ms ({} paths, {} pts)", c.len(), c.iter().map(|c| c.len()).sum::<usize>());
}

/// The slowest brush layer of each sprite, with brush features switched off one at a time.
fn paint_breakdown(p: &Project) {
    println!("\n=== painted layers at 2x: what the time is spent on");
    for s in &p.sprites {
        let (w, h) = render::canvas_size(s, 2.0);
        let brushy = |l: &osl_core::Layer| l.items.iter().filter(|i| matches!(i.shape, Shape::Brush { .. })).count();
        let Some(l) = s.layers.iter().filter(|l| brushy(l) > 0).max_by_key(|l| brushy(l)) else { continue };
        let time = |l: &osl_core::Layer| med(3, || {
            render::render_layer_lit(l, w, h, 2.0, None);
        });
        let edit = |f: &dyn Fn(&mut osl_core::paint::BrushSpec)| {
            let mut l = l.clone();
            for i in &mut l.items {
                if let Shape::Brush { brush, .. } = &mut i.shape {
                    f(brush);
                }
            }
            time(&l)
        };
        let dabs: usize = l.items.iter().map(|i| match &i.shape {
            Shape::Brush { strokes, .. } => strokes.iter().map(|s| s.len()).sum(),
            _ => 0,
        }).sum();
        // painting one more stroke on this layer with a warm cache
        let mut sp = s.clone();
        let mut cache = render::LayerCache::default();
        render::render_sprite_cached(&sp, 2.0, &mut cache);
        let li = sp.layers.iter().position(|x| x.id == l.id).unwrap();
        let mut extra = sp.layers[li].items.iter().rev().find(|i| matches!(i.shape, Shape::Brush { .. })).unwrap().clone();
        extra.id = "perf_extra".into();
        extra.transform.x += 5.0;
        sp.layers[li].items.push(extra);
        let add = ms(|| render::render_sprite_cached(&sp, 2.0, &mut cache)).1;
        println!("  {:<8} add one stroke to '{}': {add:.1} ms for the whole sprite (resumed {})", s.name, l.name, cache.last_resumed);
        println!(
            "  {:<8} {:<16} {:>3} brush items, {:>5} pts: full {:>6.1} | no texture {:>6.1} | no wet {:>6.1} | spacing x2 {:>6.1} | no smoothing {:>6.1} ms",
            s.name, l.name, brushy(l), dabs, time(l),
            edit(&|b| b.texture.clear()),
            edit(&|b| b.wet = 0.0),
            edit(&|b| b.spacing *= 2.0),
            edit(&|b| b.smooth = false),
        );
    }
}
