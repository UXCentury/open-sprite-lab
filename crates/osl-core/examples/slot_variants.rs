//! Contact sheet of slot_symbol / jewel_cushion variants:
//! `cargo run --release -p osl-core --example slot_variants -- out.png [small_px]`
use osl_core::{recipes, Project};
use serde_json::json;
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "slot_variants.png".into());
    let small: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(96);
    let variants = [
        ("slot_symbol", json!({})),
        ("slot_symbol", json!({"shape":"hexagon","color":"#2f7df0","icon":"moon","frame":"silver"})),
        ("slot_symbol", json!({"shape":"triangle","color":"#e02a3c","icon":"heart","icon_metal":"gold"})),
        ("slot_symbol", json!({"shape":"octagon","color":"#22b45a","icon":"clover"})),
        ("slot_symbol", json!({"shape":"square","color":"#9a3cf0","icon":"star","icon_metal":"gold"})),
        ("slot_symbol", json!({"shape":"triangle_up","color":"#18c0c8","icon":"drop","frame":"rose_gold"})),
        ("slot_symbol", json!({"shape":"hexagon_flat","color":"#f06a1c","icon":"flame","style":"clean"})),
        ("jewel_cushion", json!({})),
    ];
    let cell = 256u32;
    let cols = 4u32;
    let rows = (variants.len() as u32).div_ceil(cols);
    let mut sheet = tiny_skia::Pixmap::new(cols * cell, rows * (cell + small)).unwrap();
    sheet.fill(tiny_skia::Color::from_rgba8(38, 30, 52, 255));
    let mut p = Project::new("variants");
    for (i, (r, params)) in variants.iter().enumerate() {
        let id = recipes::run(&mut p, r, None, params).unwrap();
        let s = p.sprite(&id).unwrap();
        let (cx, cy) = ((i as u32 % cols) * cell, (i as u32 / cols) * (cell + small));
        for (scale, ox, oy) in [(1.0f32, cx, cy), (small as f32 / cell as f32, cx + (cell - small) / 2, cy + cell)] {
            let png = osl_core::render::render_preview_png(s, scale, false).unwrap();
            let pm = tiny_skia::Pixmap::decode_png(&png).unwrap();
            sheet.draw_pixmap(ox as i32, oy as i32, pm.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
        }
    }
    sheet.save_png(&out).unwrap();
    // optional close-ups: `-- out.png 96 0,2` also writes out.png.zoom.png with those variants at 2x
    if let Some(list) = std::env::args().nth(3) {
        let idx: Vec<usize> = list.split(',').filter_map(|v| v.parse().ok()).collect();
        let mut zoom = tiny_skia::Pixmap::new(512 * idx.len().max(1) as u32, 512).unwrap();
        zoom.fill(tiny_skia::Color::from_rgba8(38, 30, 52, 255));
        let ids: Vec<String> = p.sprites.iter().map(|s| s.id.clone()).collect();
        for (k, i) in idx.iter().enumerate() {
            let Some(id) = ids.get(*i) else { continue };
            let png = osl_core::render::render_preview_png(p.sprite(id).unwrap(), 2.0, false).unwrap();
            let pm = tiny_skia::Pixmap::decode_png(&png).unwrap();
            zoom.draw_pixmap(k as i32 * 512, 0, pm.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
        }
        zoom.save_png(format!("{out}.zoom.png")).unwrap();
    }
}
