//! Renders one sprite per feature into a contact sheet: `cargo run -p osl-core --example features -- out.png`
use osl_core::*;
use serde_json::{json, Value};

fn add(p: &mut Project, sprite: &str, layer_fx: Value, items: Value, clip: bool) -> String {
    let l = p.add_layer(sprite, "").unwrap();
    p.patch(&l, &json!({"effects": layer_fx, "clip": clip})).unwrap();
    for it in items.as_array().unwrap() {
        let shape: Shape = serde_json::from_value(it["shape"].clone()).unwrap();
        let style = it.get("style").map(|s| {
            let mut base = serde_json::to_value(shape.default_style()).unwrap();
            ops::merge(&mut base, s);
            serde_json::from_value(base).unwrap()
        });
        let t = Transform { x: it["x"].as_f64().unwrap_or(80.0) as f32, y: it["y"].as_f64().unwrap_or(80.0) as f32, rotation: it["r"].as_f64().unwrap_or(0.0) as f32, ..Default::default() };
        p.add_item(&l, "", shape, style, t).unwrap();
    }
    l
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or("features.png".into());
    let mut p = Project::new("features");
    let mut ids = vec![];
    let mut sp = |p: &mut Project, n: &str| { let id = p.add_sprite(n, 160, 160); ids.push(id.clone()); id };

    let s = sp(&mut p, "flame");
    add(&mut p, &s, json!([{"type":"glow","color":"#ff5a1f","radius":14}]), json!([{"shape":{"type":"flame","w":90,"h":130},"y":145}]), false);
    let s = sp(&mut p, "lightning");
    add(&mut p, &s, json!([{"type":"glow","color":"#3fb8ff","radius":10,"strength":1.3}]), json!([{"shape":{"type":"lightning","length":140,"width":12,"seed":2}}]), false);
    let s = sp(&mut p, "burst");
    add(&mut p, &s, json!([{"type":"drop_shadow","color":"#0006","dx":3,"dy":4}]), json!([{"shape":{"type":"burst","radius":70}},{"shape":{"type":"text","text":"POW","size":26,"weight":0.22},"style":{"fill":"#e8322a","stroke":{"color":"#2a1606","width":3}},"r":-8}]), false);
    let s = sp(&mut p, "rings");
    add(&mut p, &s, json!([{"type":"glow","color":"#3fe0ff","radius":8}]), json!([{"shape":{"type":"ring","radius":60,"thickness":8}},{"shape":{"type":"ring","radius":42,"thickness":10,"sweep":240,"start":200}}]), false);
    let s = sp(&mut p, "swirl");
    add(&mut p, &s, json!([{"type":"glow","color":"#9b4dff","radius":10}]), json!([{"shape":{"type":"swirl","radius":70,"width":22}}]), false);
    let s = sp(&mut p, "leaves");
    add(&mut p, &s, json!([]), json!([{"shape":{"type":"leaf","length":110,"width":40,"curve":0.3},"r":-40,"x":75,"y":90},{"shape":{"type":"leaf","length":80,"width":30,"curve":-0.3},"style":{"fill":"#8fd14f"},"r":30,"x":95,"y":70}]), false);
    // cel shade + rim light on a hand-drawn blob, with clip-mask hatching
    let s = sp(&mut p, "cel");
    add(&mut p, &s, json!([{"type":"cel_shade"},{"type":"rim_light","color":"#fff6","width":3,"angle":300},{"type":"outline","color":"#1b1b22","width":3}]),
        json!([{"shape":{"type":"path","smooth":true,"points":[[-50,-20],[-10,-60],[45,-40],[60,10],[20,55],[-40,45]]},"style":{"fill":"#4fa3ff","stroke":null,"wobble":2}}]), false);
    // gradient map: draw in grays -> fire
    let s = sp(&mut p, "gradmap");
    add(&mut p, &s, json!([{"type":"blur","radius":2},{"type":"gradient_map","stops":[[0,"#2a0500"],[0.4,"#c4180c"],[0.75,"#ff9a1f"],[1,"#fff6c0"]]}]),
        json!([{"shape":{"type":"cloud","w":130,"h":90},"style":{"fill":"#555"}},{"shape":{"type":"cloud","w":80,"h":50,"seed":3},"style":{"fill":"#bbb"},"y":90},{"shape":{"type":"ellipse","rx":18,"ry":12},"style":{"fill":"#fff","stroke":null},"y":92}]), false);
    // textures
    for (i, tex) in ["pencil", "chalk", "charcoal", "soft", "marker", "watercolor"].iter().enumerate() {
        let s = sp(&mut p, tex);
        let col = ["#33333a", "#f4efe6", "#1b1b22", "#ff5fa2", "#2fb59a", "#2a6bff"][i];
        let bg = if *tex == "chalk" { json!("#24303a") } else { json!(null) };
        p.patch(&s, &json!({"background": bg})).unwrap();
        add(&mut p, &s, json!([]), json!([
            {"shape":{"type":"stroke","points":[[20,50,0.4],[60,30,1],[100,60,0.9],[140,35,0.5]],"width":18,"taper_start":0.2,"taper_end":0.3},"style":{"fill":col,"texture":tex},"x":0,"y":0},
            {"shape":{"type":"ellipse","rx":40,"ry":28},"style":{"fill":col,"stroke":null,"texture":tex,"wobble":2},"x":80,"y":112}
        ]), false);
    }
    // clip + erase: base blob, clipped stripes, erased hole
    let s = sp(&mut p, "clip+erase");
    add(&mut p, &s, json!([{"type":"outline","color":"#1b1b22","width":3}]), json!([{"shape":{"type":"ellipse","rx":60,"ry":55},"style":{"fill":"#ffd23f","stroke":null}},{"shape":{"type":"ellipse","rx":18,"ry":18},"style":{"erase":true},"x":100,"y":60}]), false);
    add(&mut p, &s, json!([]), json!([{"shape":{"type":"stroke","points":[[0,140,1],[160,40,1]],"width":20},"style":{"fill":"#ff5a1f"},"x":0,"y":0},{"shape":{"type":"stroke","points":[[0,170,1],[160,80,1]],"width":12},"style":{"fill":"#ff5a1f","texture":"pencil"},"x":0,"y":0}]), true);

    // sheet
    let cols = 5;
    let cell = 170u32;
    let rows = (ids.len() as u32).div_ceil(cols);
    let mut sheet = tiny_skia::Pixmap::new(cols * cell, rows * cell).unwrap();
    sheet.fill(tiny_skia::Color::from_rgba8(232, 232, 236, 255));
    for (i, id) in ids.iter().enumerate() {
        let img = render::render_sprite(p.sprite(id).unwrap(), 1.0);
        sheet.draw_pixmap(((i as u32 % cols) * cell + 5) as i32, ((i as u32 / cols) * cell + 5) as i32, img.as_ref(), &Default::default(), tiny_skia::Transform::identity(), None);
    }
    sheet.save_png(&out).unwrap();
    save(&p, std::path::Path::new(&out.replace(".png", ".osl"))).unwrap();
}
