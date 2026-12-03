//! Recipes: one call builds a complete, game-ready sprite out of ordinary
//! layers, shapes and effects. Everything they create stays editable.

use crate::model::*;
use crate::ops::R;
use serde_json::{json, Value};

pub struct RecipeInfo {
    pub name: &'static str,
    pub about: &'static str,
    pub params: &'static str,
}

pub const RECIPES: &[RecipeInfo] = &[
    RecipeInfo { name: "bone", about: "Cartoon bone item: form-lit ivory with a light-weighted ink line, optional leather rope wraps", params: "color, ink, length, angle, rope (bool), rope_color, size" },
    RecipeInfo { name: "claw_slash", about: "Glowing claw/blade slash VFX: white-hot cores, colored glow, a blurred motion smear, sparks and dots", params: "color, count, length, angle, sparks (int), size" },
    RecipeInfo { name: "icon_tile", about: "Chamfered card/inventory tile: starry nebula background in a polished metal frame", params: "color (bg), frame_color, size, bg (bool)" },
    RecipeInfo { name: "rune_stone", about: "Faceted gem crystal with a carved, glowing rune", params: "color, rune (ᚠ ᛏ ᚢ ᛉ ᚱ ᛟ or a letter), sides, size, seed" },
    RecipeInfo { name: "score_digits", about: "Carved gradient display text for scores/counters", params: "text, top (color), bottom (color), ink, size (px glyph height)" },
    RecipeInfo { name: "chain", about: "Sagging polished metal chain (metal ramp from color)", params: "color, length, sag, link (px), angle, size" },
    RecipeInfo { name: "smoke_puff", about: "Billowing smoke/dust cloud: three form-lit billows plus stray wisps (color tints it: grey smoke, orange dust…)", params: "color, size, seed" },
    RecipeInfo { name: "potion", about: "Round potion flask: see-through glass with rim light, glowing glittering liquid with a meniscus, cork, lip and glint", params: "color, level (0..1), size" },
    RecipeInfo { name: "flame_sword", about: "Steel sword with a gold guard, wrapped leather grip and gem pommel, wreathed in hot-cored fire and embers", params: "fire (color), gem (color), size" },
    RecipeInfo { name: "slime", about: "Cute glossy slime monster: lit jelly body with inner glow, bubbles, big eyes and blush", params: "color, size" },
    RecipeInfo { name: "portal", about: "Glowing magic vortex portal with rings and sparks", params: "color, size" },
    RecipeInfo { name: "impact", about: "Comic impact burst VFX: hot core, layered inked bursts, shockwave ring, shards and debris (try make_frames on it)", params: "color, edge (outer burst color), size" },
    RecipeInfo { name: "slot_symbol", about: "Premium slot/match-3 symbol: hand-painted faceted gem in a polished metal frame, engraved emblem, gold scrollwork", params: "style (painted|clean), shape (rhombus|triangle|triangle_up|hexagon|hexagon_flat|square|octagon), color, icon (any icon name), icon_metal (none = engraved|gold|silver|steel|bronze), icon_color, frame (gold|silver|bronze|rose_gold|steel|obsidian), clasp (bool: scrollwork under the frame), flourish (bool: small crest on top), seed, size" },
    RecipeInfo { name: "premium_gem", about: "S-grade cut gemstone (full facet map, internal refraction, fire) in a beaded metal bezel with prongs, glints and bloom", params: "cut (round|oval|cushion|marquise|pear|heart|trillion|emerald), color, setting (gold|silver|pink_gold|none), seed, size" },
    RecipeInfo { name: "premium_coin", about: "Slot gold coin: raised rim with a groove, recessed field, relief emblem, dentil beads, sparkles; tilt shows the thick edge", params: "icon (any icon name), metal (gold|silver|pink_gold), tilt (0..1), size" },
    RecipeInfo { name: "premium_crown", about: "Gold crown with velvet cap, pearl-tipped spires and cut jewels on the band (each jewel lit by its own per-item effects)", params: "velvet (color), metal (gold|silver|pink_gold), size" },
    RecipeInfo { name: "premium_orb", about: "Magic crystal ball: glass sphere with an inner nebula swirl and stars, refraction-dark edges, specular + bounce light, on a gold claw stand with a jewel", params: "color, glow (color), metal (gold|silver|pink_gold), size" },
    RecipeInfo { name: "premium_letter", about: "Title lettering (WIN, BIG, MEGA…): gradient face, bevel, light/colored/dark outline stack, 3D extrusion in a contrasting color, sparkles", params: "text, color, depth (extrusion color, default magenta-maroon), glyph (px glyph height), style (letter|candy)" },
    RecipeInfo { name: "jewel_cushion", about: "Hand-painted treasure resting on a painted velvet cushion with gold piping and tassels", params: "style (painted|clean), object (diamond|goblet|apple|crown|any icon name), velvet (color), trim (color), metal (gold|silver|...), color, seed, size" },
];

/// Add items from a JSON array: {name?, shape, style? (merged onto the shape's default look), x, y, rotation?, scale?}.
fn put(p: &mut Project, layer: &str, items: Value) -> R<Vec<String>> {
    let mut ids = vec![];
    for it in items.as_array().cloned().unwrap_or_default() {
        let shape: Shape = serde_json::from_value(it["shape"].clone()).map_err(|e| e.to_string())?;
        let mut style = serde_json::to_value(shape.default_style()).unwrap();
        if let Some(s) = it.get("style") {
            crate::ops::merge(&mut style, s);
        }
        let style: Style = serde_json::from_value(style).map_err(|e| e.to_string())?;
        let g = |k: &str, d: f32| it.get(k).and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(d);
        let sc = g("scale", 1.0);
        let t = Transform { x: g("x", 128.0), y: g("y", 128.0), rotation: g("rotation", 0.0), scale_x: sc, scale_y: sc };
        ids.push(p.add_item(layer, it.get("name").and_then(|v| v.as_str()).unwrap_or(""), shape, Some(style), t)?);
    }
    Ok(ids)
}

/// Paint a layer's form with brush strokes (shadow/light/highlight passes) on a clip layer above it.
#[allow(clippy::too_many_arguments)]
fn painted(p: &mut Project, mask: &str, shadow: Color, light: Color, highlight: Color, brush: &str, direction: &str, density: f32, blend: f32, seed: u32) -> R<()> {
    let fp = crate::paint::FormParams {
        shadow,
        light,
        highlight,
        brush: brush.into(),
        direction: direction.into(),
        density,
        blend,
        seed,
        shadow_amount: 0.45,
        ..Default::default()
    };
    p.paint_form(mask, None, &fp)?;
    Ok(())
}

fn layer(p: &mut Project, sid: &str, name: &str, props: Value) -> R<String> {
    let l = p.add_layer(sid, name)?;
    p.patch(&l, &props)?;
    Ok(l)
}

fn f(p: &Value, k: &str, d: f32) -> f32 {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(d)
}
fn u(p: &Value, k: &str, d: u32) -> u32 {
    p.get(k).and_then(|v| v.as_u64()).map(|v| v as u32).unwrap_or(d)
}
fn s<'a>(p: &'a Value, k: &str, d: &'a str) -> &'a str {
    p.get(k).and_then(|v| v.as_str()).unwrap_or(d)
}
fn b(p: &Value, k: &str, d: bool) -> bool {
    p.get(k).and_then(|v| v.as_bool()).unwrap_or(d)
}
fn c(p: &Value, k: &str, d: &str) -> Color {
    Color::parse(s(p, k, d)).unwrap_or_else(|| Color::parse(d).unwrap())
}
fn fx(v: Value) -> Effect {
    serde_json::from_value(v).expect("recipe effect")
}
fn sh(v: Value) -> Shape {
    serde_json::from_value(v).expect("recipe shape")
}
fn st(v: Value) -> Style {
    serde_json::from_value(v).expect("recipe style")
}

/// Run a recipe. If `sprite` is None a new sprite is created.
/// Returns the sprite id.
pub fn run(p: &mut Project, recipe: &str, sprite: Option<&str>, params: &Value) -> R<String> {
    let size = u(params, "size", match recipe {
        "claw_slash" => 384,
        "score_digits" | "premium_letter" => 0,
        _ => 256,
    });
    let name = s(params, "name", recipe).to_string();
    let sid = match sprite {
        Some(id) => p.sprite(id)?.id.clone(),
        None if recipe == "premium_letter" => {
            let text = s(params, "text", "WIN");
            let gh = f(params, "glyph", 96.0);
            let longest = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(1) as f32;
            let lines = text.split('\n').count() as f32;
            let w = (longest * gh * 0.9 + gh * 0.9) as u32;
            let h = (gh * (1.0 + 1.35 * (lines - 1.0)) + gh * 0.95) as u32;
            p.add_sprite(&name, w, h)
        }
        None if recipe == "score_digits" => {
            let text = s(params, "text", "0123456789");
            let gh = f(params, "glyph", 96.0);
            let longest = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(1) as f32;
            let lines = text.split('\n').count() as f32;
            let w = (longest * gh * 0.88 + gh * 0.6) as u32;
            let h = (gh * (1.0 + 1.35 * (lines - 1.0)) + gh * 0.7) as u32;
            p.add_sprite(&name, w, h)
        }
        None => p.add_sprite(&name, size, size),
    };
    let (w, h) = {
        let sp = p.sprite(&sid)?;
        (sp.width as f32, sp.height as f32)
    };
    let center = Transform::at(w / 2.0, h / 2.0);
    let k = w.min(h) / 256.0;

    match recipe {
        "claw_slash" => {
            let col = c(params, "color", "#ff2333");
            let ang = f(params, "angle", -30.0);
            let n = u(params, "count", 3);
            let len = f(params, "length", w * 0.78 / k) * k;
            // motion smear: the same claws, wider and blurred, trailing behind
            let smear = p.add_layer(&sid, "smear")?;
            p.add_item(&smear, "smear", sh(json!({"type":"slash","length":len*0.92,"width":w*0.13,"count":n,"curve":0.35})),
                Some(st(json!({"fill": col.with_alpha(0.22), "stroke": null}))), Transform::at(w / 2.0 - w * 0.015, h / 2.0 + h * 0.015).rot(ang))?;
            p.layer_mut(&smear)?.effects = vec![fx(json!({"type":"blur","radius": w*0.04}))];
            let glow = p.add_layer(&sid, "slash")?;
            p.add_item(&glow, "slash", sh(json!({"type":"slash","length":len,"width":w*0.07,"count":n,"curve":0.35})),
                Some(st(json!({"fill": col, "stroke": null}))), center.rot(ang))?;
            p.layer_mut(&glow)?.effects = vec![
                fx(json!({"type":"core","color":"#fff6f2","width": w*0.009,"strength":0.9})),
                fx(json!({"type":"outline_stack","rings":[{"color": col.deepen(0.5),"width": 1.2*k}]})),
                fx(json!({"type":"glow","color": col,"radius": w*0.035,"strength":1.4})),
                fx(json!({"type":"glow","color": col.with_alpha(0.55),"radius": w*0.11,"strength":0.8})),
            ];
            let n = u(params, "sparks", 26);
            if n > 0 {
                let sp = p.add_layer(&sid, "sparks")?;
                p.add_item(&sp, "sparks", sh(json!({"type":"sparks","count":n,"rx":w*0.42,"ry":h*0.3,"size":w*0.03,"kind":"diamond"})),
                    Some(st(json!({"fill": col.brighten(0.5), "stroke": null}))), center.rot(ang))?;
                p.add_item(&sp, "dots", sh(json!({"type":"sparks","count":n / 2,"rx":w*0.45,"ry":h*0.34,"size":w*0.016,"kind":"dot","seed":9})),
                    Some(st(json!({"fill": "#ffffff", "stroke": null}))), center.rot(ang))?;
                p.layer_mut(&sp)?.effects = vec![
                    fx(json!({"type":"core","color":"#ffffff","width": w*0.006,"strength":0.8})),
                    fx(json!({"type":"glow","color": col,"radius":w*0.02,"strength":1.1}))];
            }
            p.sprite_mut(&sid)?.post = crate::styles::finish_effects("premium")?;
            p.sprite_mut(&sid)?.tags.push("vfx".into());
        }
        "icon_tile" => {
            let bgc = c(params, "color", "#1d3f8c");
            if b(params, "bg", true) {
                let bg = p.add_layer(&sid, "background")?;
                let hi = bgc.shade(0.35);
                let lo = bgc.shade(-0.65);
                p.add_item(&bg, "tile", sh(json!({"type":"rect","w":w*0.86,"h":h*0.86,"chamfer":w*0.1})),
                    Some(st(json!({"fill": {"radial": {"center":[-w*0.08,-h*0.12],"radius":w*0.62,"stops":[[0.0, hi],[0.55, bgc],[1.0, lo]]}}, "stroke": null}))), center)?;
                p.layer_mut(&bg)?.effects = vec![
                    fx(json!({"type":"nebula","color": bgc.brighten(0.55),"arms":0,"scale":1.4,"amount":0.55,"seed":3})),
                    fx(json!({"type":"glitter","count":16,"size":5.0*k,"color": bgc.brighten(0.9),"seed":2})),
                    fx(json!({"type":"inner_glow","color":"#000000b0","radius":16.0*k})),
                ];
            }
            let fr = p.add_layer(&sid, "frame")?;
            let fc = c(params, "frame_color", "#6a7390");
            p.add_item(&fr, "frame", sh(json!({"type":"frame","w":w*0.9,"h":h*0.9,"thickness":w*0.05,"chamfer":w*0.12})),
                Some(st(json!({"fill": fc, "stroke": null}))), center)?;
            p.layer_mut(&fr)?.effects = vec![
                fx(json!({"type":"metal","color": fc,"bands":3,"profile":"ridge","size":6.0*k,"specular":1.1,"detail":0.2})),
                fx(json!({"type":"outline_stack","rings":[{"color": fc.brighten(0.8).with_alpha(0.7),"width":1.2*k,"inner":true},{"color": fc.deepen(0.92),"width":2.4*k}]})),
                fx(json!({"type":"sparkle","count":2,"size":18.0*k,"threshold":0.9,"seed":4})),
                fx(json!({"type":"drop_shadow","color":"#00000080","dx":0,"dy":4.0*k,"blur":6.0*k})),
            ];
            p.sprite_mut(&sid)?.tags.push("ui".into());
        }
        "rune_stone" => {
            let col = c(params, "color", "#21b394");
            let g = p.add_layer(&sid, "stone")?;
            p.add_item(&g, "gem", sh(json!({"type":"gem","radius":w*0.36,"sides":u(params,"sides",7),"irregularity":0.3,"aspect":1.12,"seed":u(params,"seed",1)})),
                Some(st(json!({"fill": col, "stroke": null}))), center)?;
            p.layer_mut(&g)?.effects = crate::styles::style_effects("gem", Some(col), 5.0 * k)?;
            let r = p.add_layer(&sid, "rune")?;
            p.add_item(&r, "rune", sh(json!({"type":"text","text": s(params,"rune","ᚠ"),"size":h*0.36,"weight":0.16})),
                Some(st(json!({"fill": col.brighten(0.85), "stroke": null, "wobble": 0.6*k}))), Transform::at(w / 2.0, h / 2.0 + h * 0.02))?;
            p.layer_mut(&r)?.effects = vec![
                fx(json!({"type":"emboss","profile":"smooth","size":2.0*k,"depth":0.8,"inset":true})),
                fx(json!({"type":"outline_stack","rings":[{"color": col.deepen(0.85),"width":1.6*k}]})),
                fx(json!({"type":"glow","color": col.brighten(0.6),"radius":9.0*k,"strength":1.1})),
            ];
            p.sprite_mut(&sid)?.post = crate::styles::finish_effects("magic")?;
        }
        "score_digits" => {
            let text = s(params, "text", "0123456789").to_string();
            let gh = f(params, "glyph", 96.0);
            let ink = s(params, "ink", "#3a0b55").to_string();
            let back = p.add_layer(&sid, "ink")?;
            let shape = json!({"type":"text","text":text,"size":gh,"weight":0.24});
            p.add_item(&back, "ink", sh(shape.clone()), Some(st(json!({"fill": ink, "stroke": {"color": ink, "width": gh*0.06}, "wobble": gh*0.01}))), center)?;
            p.layer_mut(&back)?.effects = vec![fx(json!({"type":"drop_shadow","color":"#00000070","dx":0,"dy":gh*0.05,"blur":gh*0.03}))];
            let face = p.add_layer(&sid, "face")?;
            p.add_item(&face, "face", sh(shape), Some(st(json!({"fill":"#ffffff", "wobble": gh*0.01}))), center)?;
            p.layer_mut(&face)?.effects = vec![
                fx(json!({"type":"color_overlay","paint":{"linear":{"from":[0,h/2.0-gh*0.5],"to":[0,h/2.0+gh*0.5],"stops":[[0.0, s(params,"top","#ff9cf5")],[0.5, s(params,"mid","#c45cff")],[1.0, s(params,"bottom","#6d1fc4")]]}}})),
                fx(json!({"type":"bevel","size":gh*0.05,"strength":1.1})),
                fx(json!({"type":"inner_glow","color":"#ffffff60","radius":gh*0.03})),
            ];
            p.sprite_mut(&sid)?.tags.push("ui".into());
        }
        "premium_letter" => {
            let text = s(params, "text", "WIN").to_string();
            let gh = f(params, "glyph", 96.0);
            let style = s(params, "style", "letter");
            let col = params.get("color").and_then(|v| v.as_str()).and_then(Color::parse);
            let l = p.add_layer(&sid, "letters")?;
            // sit a little high: the extrusion hangs below
            p.add_item(&l, "text", sh(json!({"type":"text","text":text,"size":gh,"weight":0.26,"spacing":gh*0.04})),
                Some(st(json!({"fill":"#ffffff","stroke":null}))), Transform::at(w / 2.0, h / 2.0 - gh * 0.06))?;
            let mut fxs = crate::styles::style_effects(style, col, gh * 0.075)?;
            if let Some(d) = params.get("depth").and_then(|v| v.as_str()).and_then(Color::parse) {
                for e in fxs.iter_mut() {
                    if let Effect::Extrude { color, far, .. } = e {
                        *color = d;
                        *far = Some(d.deepen(0.75));
                    }
                }
            }
            fxs.push(fx(json!({"type":"sparkle","count":2,"size":gh*0.2,"threshold":0.9,"seed":3})));
            p.layer_mut(&l)?.effects = fxs;
            p.sprite_mut(&sid)?.post = crate::styles::finish_effects("premium")?;
            p.sprite_mut(&sid)?.tags.push("ui".into());
        }
        "premium_gem" | "premium_coin" | "premium_crown" | "premium_orb" => {
            let design = 256u32;
            {
                let sp = p.sprite_mut(&sid)?;
                sp.width = design;
                sp.height = design;
            }
            premium(p, &sid, recipe, params)?;
            if size != design {
                p.resize_sprite(&sid, size, size, true)?;
            }
        }
        "flame_sword" | "slime" | "portal" | "impact" | "slot_symbol" | "jewel_cushion" | "bone" | "chain" | "smoke_puff" | "potion" => {
            // designed on a 256 canvas, then scaled to the requested size
            let design = 256u32;
            {
                let sp = p.sprite_mut(&sid)?;
                sp.width = design;
                sp.height = design;
            }
            match recipe {
                "flame_sword" => {
                    let fire = c(params, "fire", "#ff5a14");
                    let gem = c(params, "gem", "#ff3355");
                    let ink = "#1a1420";
                    // the sword lies on the 45° diagonal: t = 0 at the pommel, 1 at the tip
                    let at = |t: f32| (40.0 + t * 160.0, 226.0 - t * 160.0);
                    let back = layer(p, &sid, "fire_back", json!({"effects":[
                        {"type":"core","color": fire.brighten(0.5),"width":14,"strength":0.8},
                        {"type":"glow","color": fire.with_alpha(0.8),"radius":20,"strength":1.0}]}))?;
                    let blade = layer(p, &sid, "blade", json!({"effects":[
                        {"type":"metal","preset":"steel","profile":"ridge","size":7,"specular":1.2,"detail":0.3},
                        {"type":"rim_light","color": fire.brighten(0.35).with_alpha(0.85),"width":6,"angle":300,"softness":0.7},
                        {"type":"outline_stack","light":0.6,"rings":[{"color": ink,"width":3}]}]}))?;
                    let (bx, by) = at(0.62);
                    put_clean(p, &blade, json!([
                        {"name":"blade","shape":{"type":"path","closed":true,"points":[[-15,-58],[0,-92],[15,-58],[12,88],[-12,88]]},"style":{"fill":"#c3ced9"},"x":bx,"y":by,"rotation":45}]))?;
                    let guard = layer(p, &sid, "guard", json!({"effects":[
                        {"type":"metal","preset":"slot_gold","profile":"dome","size":5,"specular":1.2,"detail":0.3},
                        {"type":"outline_stack","light":0.6,"rings":[{"color":"#3a1a04","width":2.6}]},
                        {"type":"drop_shadow","color":"#00000060","dx":2,"dy":4,"blur":3}]}))?;
                    let (gx, gy) = at(0.3);
                    put_clean(p, &guard, json!([
                        {"name":"guard","shape":{"type":"path","smooth":true,"closed":true,"points":[[-40,-4],[-30,-9],[0,-7],[30,-9],[40,-4],[34,6],[0,8],[-34,6]]},"style":{"fill":"#d4a531"},"x":gx,"y":gy,"rotation":45},
                        {"name":"knob","shape":{"type":"ellipse","rx":7,"ry":7},"style":{"fill":"#d4a531"},"x":gx - 28.0,"y":gy - 28.0},
                        {"name":"knob","shape":{"type":"ellipse","rx":7,"ry":7},"style":{"fill":"#d4a531"},"x":gx + 28.0,"y":gy + 28.0}]))?;
                    let grip = layer(p, &sid, "grip", json!({"effects":[
                        {"type":"form_light","shadow":"#24100a","light":"#9a5a36","occlusion":0.5,"specular":0.2},
                        {"type":"outline_stack","rings":[{"color": ink,"width":2.6}]}]}))?;
                    let (hx, hy) = at(0.17);
                    put_clean(p, &grip, json!([{"name":"grip","shape":{"type":"rect","w":14,"h":44,"radius":5},"style":{"fill":"#5a2e1c"},"x":hx,"y":hy,"rotation":45}]))?;
                    let wraps = layer(p, &sid, "wraps", json!({"clip": true}))?;
                    let strokes: Vec<Value> = (0..5).map(|k| {
                        let (cx, cy) = at(0.08 + k as f32 * 0.04);
                        json!({"name":"wrap","shape":{"type":"stroke","points":[[cx-9.0, cy-4.0, 1],[cx+4.0, cy+9.0, 1]],"width":2.6},"style":{"fill":"#1e0c06","stroke":null},"x":0,"y":0})
                    }).collect();
                    put(p, &wraps, json!(strokes))?;
                    let pommel = layer(p, &sid, "pommel", json!({}))?;
                    p.patch(&pommel, &json!({"effects": styled("gem", Some(gem), 3.0)?}))?;
                    let (px, py) = at(0.065);
                    put_clean(p, &pommel, json!([{"name":"pommel","shape":{"type":"gem","radius":13,"sides":6,"seed":3},"style":{"fill": gem},"x":px,"y":py}]))?;
                    let front = layer(p, &sid, "fire_front", json!({"opacity":0.95,"effects":[
                        {"type":"core","color":"#fff3b0","width":9,"strength":1.0},
                        {"type":"glow","color": fire.brighten(0.3),"radius":8,"strength":0.9}]}))?;
                    for (i, (t, fh)) in [(0.4f32, 44.0f32), (0.52, 58.0), (0.64, 66.0), (0.76, 58.0), (0.88, 46.0), (0.97, 32.0)].iter().enumerate() {
                        let (x, y) = at(*t);
                        let (tgt, fw, fh, col) = if i % 2 == 1 { (&back, 46.0, fh * 1.3, fire.deepen(0.25)) } else { (&front, 34.0, *fh, fire) };
                        put_clean(p, tgt, json!([{"name":"flame","shape":{"type":"flame","w":fw,"h":fh,"tongues":4,"seed":i+1},"style":{"fill": col,"details":false},"x":x + 4.0,"y":y - fh * 0.28}]))?;
                    }
                    let embers = layer(p, &sid, "embers", json!({"effects":[{"type":"glow","color": fire,"radius":5,"strength":1.0}]}))?;
                    let (ex, ey) = at(0.68);
                    put_clean(p, &embers, json!([{"shape":{"type":"sparks","count":14,"rx":70,"ry":60,"size":6,"kind":"dot","seed":5},"style":{"fill": fire.brighten(0.6)},"x":ex,"y":ey - 30.0}]))?;
                    p.sprite_mut(&sid)?.post = crate::styles::finish_effects("warm")?;
                }
                "bone" => {
                    let col = c(params, "color", "#efe2c4");
                    let ink = c(params, "ink", "#2a1d12");
                    let len = f(params, "length", 200.0 * k) / k;
                    let at = Transform::at(128.0, 128.0).rot(f(params, "angle", -35.0));
                    let l = layer(p, &sid, "bone", json!({"effects":[
                        {"type":"form_light","shadow": col.deepen(0.62),"light": col.brighten(0.55),"highlight":"#fffdf2","occlusion":0.55,"specular":0.45,"shininess":20},
                        {"type":"noise","amount":0.03,"scale":2,"seed":4},
                        {"type":"rim_light","color": col.brighten(0.4).with_alpha(0.7),"width":4,"angle":300,"softness":0.7},
                        {"type":"outline_stack","light":0.7,"rings":[{"color": ink,"width":3.4}]},
                        {"type":"drop_shadow","color":"#00000050","dx":3,"dy":7,"blur":6}]}))?;
                    p.add_item(&l, "bone", sh(json!({"type":"bone","length":len,"thickness":len*0.19})), Some(st(json!({"fill": col, "stroke": null, "wobble": 0.8}))), at)?;
                    if b(params, "rope", true) {
                        let rc = c(params, "rope_color", "#7a4a2a");
                        let r = layer(p, &sid, "rope", json!({"effects":[
                            {"type":"form_light","shadow": rc.deepen(0.7),"light": rc.brighten(0.45),"occlusion":0.5,"specular":0.2},
                            {"type":"outline_stack","light":0.5,"rings":[{"color": ink,"width":2.2}]}]}))?;
                        for (i, x) in [-0.2f32, -0.11, 0.12].iter().enumerate() {
                            let (x, t) = (x * len, len * 0.12);
                            let pts = json!([[x - t*0.28, -t*0.92, 0.7], [x, 0.0, 1.0], [x + t*0.28, t*0.92, 0.7]]);
                            p.add_item(&r, &format!("rope{}", i + 1), sh(json!({"type":"stroke","points":pts,"width":t*0.5,"taper_start":0.15,"taper_end":0.15})),
                                Some(st(json!({"fill": rc, "stroke": null, "wobble": 0.5}))), at)?;
                        }
                    }
                }
                "chain" => {
                    let len = f(params, "length", 205.0 * k) / k;
                    let sag = f(params, "sag", 64.0 * k) / k;
                    let link = f(params, "link", 38.0 * k) / k;
                    let pts: Vec<[f32; 2]> = (0..=8).map(|i| { let t = i as f32 / 8.0; [-len/2.0 + len*t, sag * (1.0 - (2.0*t-1.0).powi(2)) - sag*0.5] }).collect();
                    let col = c(params, "color", "#8d99a6");
                    let l = layer(p, &sid, "chain", json!({"effects":[
                        {"type":"metal","color": col,"bands":3,"profile":"dome","size":4.5,"specular":1.3,"detail":0.2},
                        {"type":"outline_stack","light":0.5,"rings":[{"color": col.deepen(0.9),"width":2.0}]},
                        {"type":"sparkle","count":2,"size":14,"threshold":0.9,"seed":2},
                        {"type":"drop_shadow","color":"#00000060","dx":2,"dy":5,"blur":4}]}))?;
                    p.add_item(&l, "chain", sh(json!({"type":"chain","points":pts,"link_length":link,"link_width":link*0.62,"thickness":link*0.21,"smooth":true})),
                        Some(st(json!({"fill": col, "stroke": null}))), Transform::at(128.0, 128.0).rot(f(params, "angle", 0.0)))?;
                }
                "smoke_puff" => {
                    let col = c(params, "color", "#d9d3e6");
                    let seed = u(params, "seed", 1);
                    let lit = |base: Color, blur: f32| json!([
                        {"type":"form_light","shadow": base.deepen(0.72),"light": base.brighten(0.75),"highlight":"#ffffff","occlusion":0.6,"specular":0.05},
                        {"type":"rim_light","color": base.brighten(0.9).with_alpha(0.8),"width":7,"angle":120,"softness":0.85},
                        {"type":"noise","amount":0.05,"scale":3,"seed":seed},
                        {"type":"blur","radius": blur}]);
                    // billows back to front, each lit as its own ball of smoke
                    let billows = [("back", col.deepen(0.25), 150.0f32, 104.0f32, 158.0f32, 108.0f32, 1u32, 1.8f32),
                        ("left", col.deepen(0.1), 118.0, 92.0, 82.0, 146.0, 2, 1.5),
                        ("front", col, 136.0, 100.0, 140.0, 158.0, 0, 1.2)];
                    for (name, base, bw, bh, x, y, ds, blur) in billows {
                        let l = layer(p, &sid, name, json!({"effects": lit(base, blur)}))?;
                        put_clean(p, &l, json!([{"shape":{"type":"cloud","w":bw,"h":bh,"lumps":6,"seed":seed + ds},"style":{"fill": base,"details":false},"x":x,"y":y}]))?;
                    }
                    let wisps = layer(p, &sid, "wisps", json!({"opacity":0.85,"effects": lit(col, 2.0)}))?;
                    put_clean(p, &wisps, json!([
                        {"shape":{"type":"cloud","w":44,"h":32,"lumps":4,"seed":seed+3},"style":{"fill": col,"details":false},"x":222,"y":120},
                        {"shape":{"type":"ellipse","rx":10,"ry":9},"style":{"fill": col},"x":210,"y":200},
                        {"shape":{"type":"ellipse","rx":7,"ry":6},"style":{"fill": col},"x":40,"y":96},
                        {"shape":{"type":"ellipse","rx":4.5,"ry":4},"style":{"fill": col},"x":28,"y":196}]))?;
                    p.sprite_mut(&sid)?.tags.push("vfx".into());
                }
                "potion" => {
                    let col = c(params, "color", "#e0334f");
                    let (x, y, r) = (128.0f32, 156.0f32, 74.0f32);
                    let part = |name: &str| json!({"type":"flask","r":r,"level":f(params,"level",0.62),"part":name});
                    let ink = "#1a2433";
                    let gs = layer(p, &sid, "ground_shadow", json!({"opacity":0.5,"effects":[{"type":"blur","radius":6}]}))?;
                    put_clean(p, &gs, json!([{"shape":{"type":"ellipse","rx":r*0.9,"ry":r*0.15},"style":{"fill": col.deepen(0.85)},"x":x,"y":y + r*0.84}]))?;
                    let back = layer(p, &sid, "glass_back", json!({"opacity":0.35}))?;
                    put_clean(p, &back, json!([{"shape": part("glass"),"style":{"fill":"#bfe0f0"},"x":x,"y":y}]))?;
                    let liq = layer(p, &sid, "liquid", json!({"effects":[
                        {"type":"form_light","shadow": col.deepen(0.8),"light": col.brighten(0.45),"highlight": col.brighten(0.9),"occlusion":0.5,"specular":0.25},
                        {"type":"nebula","color": col.brighten(0.6),"arms":0,"amount":0.45,"seed":3},
                        {"type":"glitter","count":14,"size":5,"color": col.brighten(0.95),"seed":2},
                        {"type":"inner_glow","color": col.deepen(0.9).with_alpha(0.6),"radius":10}]}))?;
                    put_clean(p, &liq, json!([{"shape": part("liquid"),"style":{"fill": col},"x":x,"y":y}]))?;
                    let surf = layer(p, &sid, "surface", json!({"effects":[{"type":"outline_stack","rings":[{"color": col.brighten(0.9),"width":1.6,"inner":true}]}]}))?;
                    put_clean(p, &surf, json!([{"shape": part("surface"),"style":{"fill": col.brighten(0.3)},"x":x,"y":y}]))?;
                    let glass = layer(p, &sid, "glass", json!({"effects":[
                        {"type":"fresnel","center":0.06,"width":14},
                        {"type":"rim_light","color":"#ffffffd0","width":4,"angle":120,"softness":0.5},
                        {"type":"rim_light","color": col.brighten(0.6).with_alpha(0.8),"width":7,"angle":300,"softness":0.8},
                        {"type":"outline_stack","light":0.5,"rings":[{"color": ink,"width":3.0}]}]}))?;
                    put_clean(p, &glass, json!([{"shape": part("glass"),"style":{"fill":"#e6f5ff"},"x":x,"y":y}]))?;
                    let shine = layer(p, &sid, "shine", json!({}))?;
                    put_clean(p, &shine, json!([{"shape": part("shine"),"style":{"fill":"#ffffffd8"},"x":x,"y":y}]))?;
                    let cork = layer(p, &sid, "cork", json!({"effects":[
                        {"type":"form_light","shadow":"#4a2a12","light":"#e3b47c","occlusion":0.5,"specular":0.1},
                        {"type":"noise","amount":0.14,"scale":2,"seed":6},
                        {"type":"outline_stack","light":0.5,"rings":[{"color":"#2a170a","width":2.5}]}]}))?;
                    put_clean(p, &cork, json!([{"shape": part("cork"),"style":{"fill":"#a8743f"},"x":x,"y":y}]))?;
                    let lip = layer(p, &sid, "lip", json!({"effects":[
                        {"type":"form_light","shadow":"#5f7f96","light":"#ffffff","occlusion":0.4,"specular":0.8,"shininess":30},
                        {"type":"outline_stack","light":0.5,"rings":[{"color": ink,"width":2.5}]}]}))?;
                    put_clean(p, &lip, json!([{"shape": part("lip"),"style":{"fill":"#d6eef9"},"x":x,"y":y}]))?;
                    let gl = layer(p, &sid, "glints", json!({"effects":[{"type":"glow","color":"#ffffffc0","radius":4}]}))?;
                    put_clean(p, &gl, json!([{"shape":{"type":"glint","size":28,"rays":8},"x":x - r*0.5,"y":y - r*0.42}]))?;
                    p.sprite_mut(&sid)?.post = crate::styles::finish_effects("premium")?;
                }
                "slime" => {
                    let col = c(params, "color", "#7cc94a");
                    let ink = col.deepen(0.85);
                    let sh = layer(p, &sid, "shadow", json!({"opacity":0.4,"effects":[{"type":"blur","radius":5}]}))?;
                    put(p, &sh, json!([{"shape":{"type":"ellipse","rx":88,"ry":15},"style":{"fill": col.deepen(0.92),"stroke":null},"x":128,"y":214}]))?;
                    let body = layer(p, &sid, "body", json!({"effects":[
                        {"type":"form_light","shadow": col.deepen(0.65),"light": col.brighten(0.45),"highlight":"#ffffff","occlusion":0.45,"specular":0.9,"shininess":34},
                        {"type":"inner_glow","color": col.brighten(0.55).with_alpha(0.55),"radius":16},
                        {"type":"gloss","opacity":0.3,"inset":12,"height":0.38},
                        {"type":"rim_light","color": col.brighten(0.8).with_alpha(0.8),"width":4,"angle":300,"softness":0.6},
                        {"type":"outline_stack","light":0.6,"rings":[{"color": ink,"width":4}]}]}))?;
                    put(p, &body, json!([
                        {"name":"blob","shape":{"type":"path","smooth":true,"points":[[-88,40],[-80,-10],[-40,-60],[0,-80],[45,-62],[78,-15],[90,40],[60,58],[0,62],[-60,58]]},"style":{"fill": col,"stroke":null,"wobble":1.5},"x":128,"y":150},
                        {"name":"drip","shape":{"type":"path","smooth":true,"points":[[-8,0],[8,0],[6,22],[0,30],[-6,22]]},"style":{"fill": col,"stroke":null},"x":80,"y":198}
                    ]))?;
                    let bub = layer(p, &sid, "bubbles", json!({"clip": true, "opacity": 0.55}))?;
                    put_clean(p, &bub, json!([
                        {"shape":{"type":"ring","radius":7,"thickness":2},"style":{"fill": col.brighten(0.8)},"x":176,"y":176},
                        {"shape":{"type":"ring","radius":4.5,"thickness":1.6},"style":{"fill": col.brighten(0.8)},"x":192,"y":158},
                        {"shape":{"type":"ellipse","rx":3,"ry":3},"style":{"fill": col.brighten(0.85)},"x":92,"y":186},
                        {"shape":{"type":"ellipse","rx":2.2,"ry":2.2},"style":{"fill": col.brighten(0.85)},"x":164,"y":196}]))?;
                    let face = layer(p, &sid, "face", json!({}))?;
                    put(p, &face, json!([
                        {"name":"eyeL","shape":{"type":"ellipse","rx":17,"ry":21},"style":{"fill":"#ffffff","stroke":{"color": ink,"width":3},"wobble":0.8},"x":100,"y":130},
                        {"name":"eyeR","shape":{"type":"ellipse","rx":15,"ry":19},"style":{"fill":"#ffffff","stroke":{"color": ink,"width":3},"wobble":0.8},"x":152,"y":126},
                        {"name":"pupilL","shape":{"type":"ellipse","rx":8,"ry":10},"style":{"fill": ink,"stroke":null},"x":105,"y":134},
                        {"name":"pupilR","shape":{"type":"ellipse","rx":7,"ry":9},"style":{"fill": ink,"stroke":null},"x":156,"y":130},
                        {"name":"glintL","shape":{"type":"ellipse","rx":3.5,"ry":3.5},"style":{"fill":"#ffffff","stroke":null},"x":109,"y":128},
                        {"name":"glintR","shape":{"type":"ellipse","rx":3,"ry":3},"style":{"fill":"#ffffff","stroke":null},"x":159,"y":124},
                        {"name":"blushL","shape":{"type":"ellipse","rx":10,"ry":5},"style":{"fill":"#ff7a8a","stroke":null,"opacity":0.45},"x":84,"y":158},
                        {"name":"blushR","shape":{"type":"ellipse","rx":9,"ry":4.5},"style":{"fill":"#ff7a8a","stroke":null,"opacity":0.45},"x":170,"y":154},
                        {"name":"mouth","shape":{"type":"stroke","points":[[108,165,0.5],[126,176,1],[146,166,0.5]],"width":5,"taper_start":0.25,"taper_end":0.35},"style":{"fill": ink},"x":0,"y":0},
                        {"name":"gloss","shape":{"type":"stroke","points":[[80,124,0.4],[88,106,1],[104,94,0.5]],"width":8,"taper_start":0.25,"taper_end":0.35},"style":{"fill":"#ffffff","opacity":0.9},"x":0,"y":0}
                    ]))?;
                }
                "portal" => {
                    let col = c(params, "color", "#7a3cff");
                    let l = layer(p, &sid, "vortex", json!({"effects":[{"type":"glow","color": col.shade(0.2),"radius":14,"strength":1.2}]}))?;
                    put(p, &l, json!([
                        {"shape":{"type":"swirl","radius":92,"width":30,"arms":4,"turns":0.9},"style":{"fill": col}},
                        {"shape":{"type":"swirl","radius":70,"width":18,"arms":3,"turns":1.1},"style":{"fill": col.shade(0.45),"opacity":0.9},"rotation":40},
                        {"shape":{"type":"ring","radius":104,"thickness":7},"style":{"fill": col.shade(0.7)}},
                        {"shape":{"type":"ring","radius":116,"thickness":5,"sweep":120,"start":200},"style":{"fill": col.shade(0.85)}},
                        {"shape":{"type":"ring","radius":116,"thickness":5,"sweep":120,"start":20},"style":{"fill": col.shade(0.85)}},
                        {"name":"core","shape":{"type":"ellipse","rx":16,"ry":16},"style":{"fill":"#ffffff","stroke":null,"texture":"soft"}}
                    ]))?;
                    let sp = layer(p, &sid, "sparks", json!({"effects":[{"type":"glow","color": col.shade(0.75),"radius":5}]}))?;
                    put(p, &sp, json!([{"shape":{"type":"sparks","count":28,"rx":118,"ry":118,"size":8,"kind":"diamond","seed":7},"style":{"fill":"#ffffff"}}]))?;
                    p.sprite_mut(&sid)?.tags.push("vfx".into());
                }
                "slot_symbol" => {
                    let (sides, rot, fr) = match s(params, "shape", "rhombus") {
                        "triangle" => (3u32, 180.0f32, 112.0f32),
                        "triangle_up" => (3, 0.0, 112.0),
                        "hexagon" => (6, 0.0, 100.0),
                        "hexagon_flat" => (6, 30.0, 100.0),
                        "square" => (4, 45.0, 112.0),
                        "octagon" => (8, 22.5, 100.0),
                        _ => (4, 0.0, 104.0),
                    };
                    let col = c(params, "color", "#f2c01c");
                    let frame_metal = s(params, "frame", "gold").to_string();
                    let k = 1.0 / (std::f32::consts::PI / sides as f32).cos();
                    let thick = 16.0;
                    // gem face: vivid radial body, soft pillow edge, deep inner shade, gloss
                    let seed0 = u(params, "seed", 7);
                    let face = layer(p, &sid, "face", json!({"effects": [
                        {"type": "gemstone", "angle": 120, "glow": 1.25, "sparkles": 4, "seed": seed0},
                        {"type": "emboss", "profile": "smooth", "size": 4, "depth": 0.5, "specular": 0.6, "shininess": 40, "highlight": "#ffffff50", "shadow": "#00000050"},
                        {"type": "inner_glow", "color": col.deepen(0.9).with_alpha(0.5), "radius": 6}]}))?;
                    put(p, &face, json!([{"name":"face","shape":{"type":"facet","sides":sides,"radius":fr - thick * k * 0.55,"table":0.5,"contrast":1.3,"rotate":rot},
                        "style":{"fill":{"radial":{"center":[-fr * 0.1, -fr * 0.2],"radius":fr * 0.95,"stops":[[0, col.brighten(0.3)],[0.4, col],[0.8, col.deepen(0.3)],[1, col.deepen(0.55)]]}},"stroke":null}}]))?;
                    let is_painted = s(params, "style", "painted") != "clean";
                    let seed = u(params, "seed", 7);
                    if is_painted {
                        // brushwork only as texture: the gemstone effect does the lighting
                        let fp = crate::paint::FormParams { shadow: col.deepen(0.6), light: col.brighten(0.5), highlight: col.brighten(0.9), brush: "oil".into(), direction: "cross".into(), density: 0.6, blend: 0.9, seed, base: false, stroke_opacity: 0.1, shadow_amount: 0.45, ..Default::default() };
                        p.paint_form(&face, None, &fp)?;
                    }
                    // emblem: engraved into the gem (or raised metal)
                    let icon = s(params, "icon", "bolt").to_string();
                    let im = s(params, "icon_metal", "none").to_string();
                    let (isz, iy) = match sides {
                        3 => (62.0, if rot > 90.0 { -18.0 } else { 18.0 }),
                        4 if rot == 0.0 => (86.0, 0.0),
                        _ => (80.0, 0.0),
                    };
                    if im == "none" {
                        let em = layer(p, &sid, "emblem", json!({"effects": [
                            {"type": "inner_shadow", "color": "#000000c0", "dx": 1.5, "dy": 3, "blur": 3},
                            {"type": "emboss", "profile": "chisel", "size": 2.5, "inset": true, "specular": 0.2, "highlight": "#ffffffc0", "shadow": "#000000a0"}]}))?;
                        put(p, &em, json!([{"name":"emblem","shape":{"type":"icon","name":icon,"size":isz},"style":{"fill": s(params,"icon_color", &col.deepen(0.62).to_hex()),"stroke":null},"y":128.0 + iy}]))?;
                    } else {
                        let em = layer(p, &sid, "emblem", json!({"effects": [
                            {"type": "metal", "preset": im, "size": 3, "profile": "chisel"},
                            {"type": "outline", "color": col.shade(-0.85), "width": 1.2},
                            {"type": "drop_shadow", "color": "#000000a0", "dx": 1.5, "dy": 3, "blur": 2.5}]}))?;
                        put(p, &em, json!([{"name":"emblem","shape":{"type":"icon","name":icon,"size":isz},"style":{"fill": s(params,"icon_color","#e0b040"),"stroke":null},"y":128.0 + iy}]))?;
                    }
                    // frame: thick ridged metal, thin dark contact line, shadow
                    let frame = layer(p, &sid, "frame", json!({"effects": [
                        {"type": "metal", "preset": frame_metal, "size": 6.5, "profile": "chisel", "specular": 1.1},
                        {"type": "outline", "color": "#2c1a06", "width": 1.2},
                        {"type": "drop_shadow", "color": "#00000090", "dx": 0, "dy": 5, "blur": 5}]}))?;
                    put(p, &frame, json!([{"name":"frame","shape":{"type":"badge","sides":sides,"radius":fr,"thickness":thick,"corner":5,"ornaments":false},"style":{"fill":"#c89030","stroke":null},"rotation":rot}]))?;
                    if is_painted {
                        // brushwork over the metal: worn lights and warm darks, kept inside the frame
                        let ramp = crate::effects::metal_ramp(&frame_metal);
                        let pick = |t: f32| Color::from_f32(crate::effects::sample_stops(&ramp, t));
                        let fp = crate::paint::FormParams { shadow: pick(0.12), light: pick(0.74), highlight: pick(1.0), brush: "gouache".into(), direction: "contour".into(), density: 0.6, blend: 0.2, seed: seed + 1, size: 5.0, length: 2.2, ..Default::default() };
                        let (pl, _, _) = p.paint_form(&frame, None, &fp)?;
                        p.patch(&pl, &json!({"opacity": 0.4}))?;
                    }
                    // ornamental clasp under the bottom of the frame, with a small jewel
                    let ymax = (0..sides).map(|i| {
                        let a = (-90.0 + rot + i as f32 * 360.0 / sides as f32).to_radians();
                        128.0 + a.sin() * fr
                    }).fold(f32::MIN, f32::max);
                    let ymin = (0..sides).map(|i| {
                        let a = (-90.0 + rot + i as f32 * 360.0 / sides as f32).to_radians();
                        128.0 + a.sin() * fr
                    }).fold(f32::MAX, f32::min);
                    // does the outline end in a corner (vs a flat edge) at the bottom / top?
                    let corner_at = |target: f32| (0..sides).any(|i| {
                        let a = (-90.0 + rot + i as f32 * 360.0 / sides as f32 - target).rem_euclid(360.0);
                        !(1.0..=359.0).contains(&a)
                    });
                    let corner_spread = 90.0 - 90.0 * (sides as f32 - 2.0) / sides as f32;
                    let scroll_fx = json!([
                        {"type": "metal", "preset": frame_metal, "size": 2.6, "profile": "smooth", "specular": 1.1},
                        {"type": "outline", "color": "#2c1a06", "width": 1.1},
                        {"type": "drop_shadow", "color": "#00000080", "dx": 0, "dy": 3, "blur": 3}]);
                    if b(params, "flourish", true) {
                        // small crest of scrollwork on top of the frame
                        let spread = if corner_at(-90.0) { corner_spread } else { 0.0 };
                        let kk = ((ymin + 3.0 - 6.0) / 30.0).clamp(0.3, 0.62);
                        let tl = layer(p, &sid, "crest", json!({"effects": scroll_fx.clone()}))?;
                        put(p, &tl, json!([{"name":"crest","shape":{"type":"scroll","w":100.0 * kk,"h":36.0 * kk,"style":"corner","curl":1.25,"leaves":1,"spread":spread,"weight":1.25},"style":{"fill":"#d8a030","stroke":null},"y":ymin + 3.0,"rotation":180}]))?;
                    }
                    if b(params, "clasp", true) {
                        // scrollwork clasp hugging the bottom of the frame, with a small jewel
                        let spread = if corner_at(90.0) { corner_spread } else { 0.0 };
                        // on a corner the jewel sits on the tip and the wings climb the two edges
                        let y0 = if spread > 0.0 { ymax - 10.0 } else { ymax - 8.0 };
                        let kk = ((251.0 - y0) / 36.0).clamp(0.5, 1.1);
                        let tl = layer(p, &sid, "clasp", json!({"effects": scroll_fx}))?;
                        put(p, &tl, json!([{"name":"clasp","shape":{"type":"scroll","w":100.0 * kk,"h":36.0 * kk,"style":"clasp","curl":1.5,"leaves":2,"spread":spread,"weight":1.15},"style":{"fill":"#d8a030","stroke":null},"y":y0}]))?;
                        let gl = layer(p, &sid, "clasp_jewel", json!({"effects":[{"type":"emboss","profile":"dome","size":4,"specular":1.4},{"type":"outline","color":"#1a0a04","width":1}]}))?;
                        put(p, &gl, json!([{"name":"jewel","shape":{"type":"ellipse","rx":5.0 * kk,"ry":5.0 * kk},"style":{"fill": col.deepen(0.15),"stroke":null},"y":y0 + 13.0 * kk}]))?;
                    }
                    let gl = layer(p, &sid, "glint", json!({"effects":[{"type":"glow","color":"#fff6c8","radius":5}]}))?;
                    put(p, &gl, json!([{"name":"glint","shape":{"type":"glint","size":22,"rays":8},"x":128.0 + fr * 0.4,"y":128.0 - fr * 0.55}]))?;
                    p.patch(&sid, &json!({"post": [{"type":"bloom","threshold":0.8,"radius":5,"strength":0.45},{"type":"sharpen","amount":0.4,"radius":1.0}]}))?;
                    p.patch(&sid, &json!({"post": [{"type":"bloom","threshold":0.8,"radius":5,"strength":0.4},{"type":"sharpen","amount":0.4,"radius":1.0}]}))?;
                    p.sprite_mut(&sid)?.tags.push("symbol".into());
                }
                "jewel_cushion" => {
                    let velvet = s(params, "velvet", "#6a1f9e").to_string();
                    let trim = s(params, "trim", "#e8b84a").to_string();
                    let metal = s(params, "metal", "gold").to_string();
                    let sh = layer(p, &sid, "shadow", json!({"opacity":0.45,"effects":[{"type":"blur","radius":6}]}))?;
                    put(p, &sh, json!([{"shape":{"type":"ellipse","rx":104,"ry":18},"style":{"fill":"#000000","stroke":null},"y":222}]))?;
                    let vcol = Color::parse(&velvet).unwrap_or(Color::BLACK);
                    let cu = layer(p, &sid, "cushion", json!({"effects":[
                        {"type":"emboss","profile":"dome","size":30,"depth":0.55,"specular":0.15,"shininess":10,"highlight":"#ffffff40","shadow":"#00000090"},
                        {"type":"inner_glow","color": vcol.deepen(0.9).with_alpha(0.7),"radius":10},
                        {"type":"noise","amount":0.14,"scale":1.2},
                        {"type":"outline","color": vcol.deepen(0.9),"width":1.2}]}))?;
                    let is_painted = s(params, "style", "painted") != "clean";
                    let seed = u(params, "seed", 3);
                    if is_painted {
                        // velvet body painted loosely; trim drawn on its own metal layer above
                        put(p, &cu, json!([{"name":"cushion","shape":{"type":"cushion","w":196,"h":104,"tassels":false},"style":{"fill":velvet,"stroke":null,"details":false},"y":172}]))?;
                        let fp = crate::paint::FormParams { shadow: vcol.deepen(0.78), light: vcol.brighten(0.38), highlight: vcol.brighten(0.8), brush: "oil".into(), direction: "loose".into(), density: 1.1, blend: 0.9, seed, shadow_amount: 0.45, highlights: false, ..Default::default() };
                        let (pl, _, _) = p.paint_form(&cu, None, &fp)?;
                        // contact shadow where the treasure sits in the velvet
                        let mut glaze = crate::paint::BrushSpec::preset("glaze");
                        glaze.size = 46.0;
                        glaze.flow = 0.16;
                        let st = Style { fill: Some(Paint::Solid(vcol.deepen(0.9))), ..Default::default() };
                        p.add_item(&pl, "contact_shadow", Shape::Brush { strokes: vec![vec![[78.0, 150.0, 0.8], [128.0, 156.0, 1.0], [178.0, 150.0, 0.8]]], brush: glaze }, Some(st), Transform::default())?;
                        let tl = layer(p, &sid, "trim", json!({"effects":[{"type":"metal","preset":metal,"size":3,"profile":"smooth"},{"type":"outline","color":"#3a2206","width":1}]}))?;
                        put(p, &tl, json!([{"name":"trim","shape":{"type":"cushion","w":196,"h":104,"trim":trim,"tassels":true},"style":{"fill":"#00000000","stroke":null},"y":172}]))?;
                    } else {
                        put(p, &cu, json!([{"name":"cushion","shape":{"type":"cushion","w":196,"h":104,"trim":trim},"style":{"fill":velvet,"stroke":null,"wobble":0.6},"y":172}]))?;
                    }
                    // metal stays crisply rendered; brushwork is glazed over it at partial opacity
                    let gold_paint = |p: &mut Project, l: &str, dir: &str, sd: u32| -> R<()> {
                        if is_painted {
                            let ramp = crate::effects::metal_ramp(&metal);
                            let pick = |t: f32| Color::from_f32(crate::effects::sample_stops(&ramp, t));
                            let fp = crate::paint::FormParams { shadow: pick(0.12), light: pick(0.72), highlight: pick(1.0), brush: "gouache".into(), direction: dir.into(), density: 0.9, blend: 0.7, seed: sd, shadow_amount: 0.45, ..Default::default() };
                            let (pl, _, _) = p.paint_form(l, None, &fp)?;
                            p.patch(&pl, &json!({"opacity": 0.5}))?;
                        }
                        Ok(())
                    };
                    let metal_fx = |size: f32| json!({"effects":[{"type":"metal","preset":metal,"size":size,"profile":"smooth","specular":1.1},{"type":"outline","color":"#2a1500","width":1.2},{"type":"drop_shadow","color":"#00000080","dx":0,"dy":6,"blur":5}]});
                    match s(params, "object", "diamond") {
                        "diamond" => {
                            let l = layer(p, &sid, "diamond", json!({"effects":[{"type":"gemstone","angle":120,"glow":0.9,"sparkles":6,"seed":seed},{"type":"outline","color":"#0a1f44","width":1.2},{"type":"drop_shadow","color":"#00000080","dx":0,"dy":8,"blur":6}]}))?;
                            put(p, &l, json!([{"name":"diamond","shape":{"type":"diamond","width":150,"seed":2},"style":{"fill": s(params,"color","#9fdcff"),"stroke":null},"y":112}]))?;
                            let g = layer(p, &sid, "glints", json!({"effects":[{"type":"glow","color":"#cdf0ff","radius":6}]}))?;
                            put(p, &g, json!([{"shape":{"type":"glint","size":34,"rays":8},"x":92,"y":56},{"shape":{"type":"glint","size":20},"x":172,"y":110}]))?;
                        }
                        "goblet" => {
                            let l = layer(p, &sid, "goblet", metal_fx(5.0))?;
                            put(p, &l, json!([{"name":"goblet","shape":{"type":"icon","name":"goblet","size":150},"style":{"fill":"#d8a030","stroke":null},"y":102},
                                {"name":"rim","shape":{"type":"ellipse","rx":46,"ry":9},"style":{"fill":"#f0c860","stroke":null},"y":34}]))?;
                            gold_paint(p, &l, "cross", seed + 2)?;
                            let g = layer(p, &sid, "gems", json!({"effects":[{"type":"emboss","profile":"dome","size":6,"specular":1.2,"highlight":"#ffffff90"},{"type":"outline","color":"#2a0a3a","width":1}]}))?;
                            put(p, &g, json!([{"name":"wine","shape":{"type":"ellipse","rx":40,"ry":6},"style":{"fill": s(params,"color","#7a1aa8"),"stroke":null},"y":35},
                                {"name":"gem","shape":{"type":"facet","sides":8,"radius":15,"table":0.5},"style":{"fill":"#c040ff","stroke":null},"y":70},
                                {"name":"gem2","shape":{"type":"facet","sides":6,"radius":8,"table":0.5},"style":{"fill":"#ff3355","stroke":null},"y":152}]))?;
                        }
                        "crown" => {
                            let l = layer(p, &sid, "crown", metal_fx(5.0))?;
                            let mut items = vec![json!({"name":"crown","shape":{"type":"svg","d":"M10 74 L4 24 L24 44 L30 14 L44 40 L50 8 L56 40 L70 14 L76 44 L96 24 L90 74 Z M8 74 H92 V90 H8 Z"},"style":{"fill":"#d8a030","stroke":null},"y":118,"scale":1.6})];
                            for (x, y) in [(54, 78), (96, 62), (128, 52), (160, 62), (202, 78)] {
                                items.push(json!({"name":"pearl","shape":{"type":"ellipse","rx":7,"ry":7},"style":{"fill":"#e8c060","stroke":null},"x":x,"y":y}));
                            }
                            put(p, &l, json!(items))?;
                            gold_paint(p, &l, "cross", seed + 4)?;
                            let g = layer(p, &sid, "jewels", json!({"effects":[{"type":"emboss","profile":"dome","size":6,"specular":1.3,"highlight":"#ffffff90"},{"type":"outline","color":"#1a0606","width":1}]}))?;
                            put(p, &g, json!([
                                {"shape":{"type":"facet","sides":6,"radius":11,"table":0.45},"style":{"fill":"#2f7cff","stroke":null},"x":88,"y":145},
                                {"shape":{"type":"facet","sides":6,"radius":11,"table":0.45},"style":{"fill":"#ff2a3a","stroke":null},"x":128,"y":145},
                                {"shape":{"type":"facet","sides":6,"radius":11,"table":0.45},"style":{"fill":"#2fbf6a","stroke":null},"x":168,"y":145}]))?;
                        }
                        "apple" => {
                            let l = if is_painted { layer(p, &sid, "apple", json!({"effects":[{"type":"outline","color":"#2a1500","width":1.2},{"type":"drop_shadow","color":"#00000080","dx":0,"dy":6,"blur":5}]}))? } else {
                                layer(p, &sid, "apple", json!({"effects":[{"type":"metal","preset":metal,"size":46,"profile":"dome","specular":1.2},{"type":"outline","color":"#2a1500","width":1.2},{"type":"drop_shadow","color":"#00000080","dx":0,"dy":6,"blur":5}]}))?
                            };
                            put(p, &l, json!([{"name":"apple","shape":{"type":"icon","name":"apple","size":140},"style":{"fill":"#d39a22","stroke":null},"y":108}]))?;
                            if is_painted {
                                painted(p, &l, Color::parse("#6b3206").unwrap(), Color::parse("#ffd65a").unwrap(), Color::parse("#fffbe6").unwrap(), "oil", "contour", 1.0, 0.7, seed + 5)?;
                            }
                            let lf = layer(p, &sid, "leaf", json!({"effects":[{"type":"emboss","profile":"smooth","size":5,"specular":0.6},{"type":"outline","color":"#0e2a10","width":1.2}]}))?;
                            put(p, &lf, json!([{"name":"leaf","shape":{"type":"leaf","length":52,"width":24,"curve":0.3},"style":{"fill":"#5cc040","stroke":null},"x":152,"y":44,"rotation":-30}]))?;
                        }
                        other => {
                            crate::svg::icon_path(other).ok_or_else(|| format!("unknown object '{other}': use diamond, goblet, apple, crown or an icon ({})", crate::svg::ICONS))?;
                            let l = layer(p, &sid, "object", metal_fx(6.0))?;
                            put(p, &l, json!([{"name": other,"shape":{"type":"icon","name":other,"size":130},"style":{"fill":"#d8a030","stroke":null},"y":108}]))?;
                            gold_paint(p, &l, "contour", seed + 6)?;
                        }
                    }
                    p.sprite_mut(&sid)?.tags.push("symbol".into());
                }
                _ => {
                    let col = c(params, "color", "#ffd23f");
                    let edge = c(params, "edge", "#ff5a1a");
                    let ink = edge.deepen(0.9);
                    let shock = layer(p, &sid, "shockwave", json!({"opacity":0.85,"effects":[{"type":"glow","color": col,"radius":10,"strength":0.9}]}))?;
                    put_clean(p, &shock, json!([
                        {"name":"ring","shape":{"type":"ring","radius":104,"thickness":5},"style":{"fill": col.brighten(0.75)}},
                        {"name":"arc","shape":{"type":"ring","radius":118,"thickness":6,"sweep":70,"start":200},"style":{"fill": col.brighten(0.85)}},
                        {"name":"arc","shape":{"type":"ring","radius":118,"thickness":6,"sweep":55,"start":20},"style":{"fill": col.brighten(0.85)}}]))?;
                    let shards = layer(p, &sid, "shards", json!({"effects":[
                        {"type":"outline_stack","rings":[{"color": ink,"width":2}]},
                        {"type":"glow","color": edge.with_alpha(0.8),"radius":6}]}))?;
                    put_clean(p, &shards, json!([
                        {"name":"shards","shape":{"type":"sparks","count":12,"rx":118,"ry":118,"size":15,"kind":"shard","seed":4},"style":{"fill": col}},
                        {"name":"dots","shape":{"type":"sparks","count":16,"rx":112,"ry":112,"size":7,"kind":"dot","seed":8},"style":{"fill": col.brighten(0.7)}}]))?;
                    let outer = layer(p, &sid, "burst_outer", json!({"effects":[
                        {"type":"core","color": col,"width":26,"strength":0.8},
                        {"type":"outline_stack","light":0.6,"rings":[{"color": ink,"width":4}]},
                        {"type":"glow","color": edge.with_alpha(0.7),"radius":14,"strength":0.8}]}))?;
                    put_clean(p, &outer, json!([{"name":"burst","shape":{"type":"burst","radius":96,"inner_radius":58,"spikes":11,"seed":2},"style":{"fill": edge}}]))?;
                    let mid = layer(p, &sid, "burst", json!({"effects":[
                        {"type":"core","color": col.brighten(0.75),"width":30,"strength":0.7},
                        {"type":"outline_stack","rings":[{"color": col.brighten(0.8),"width":2,"inner":true},{"color": ink,"width":3}]}]}))?;
                    put_clean(p, &mid, json!([{"name":"burst","shape":{"type":"burst","radius":68,"inner_radius":40,"spikes":9,"seed":5},"style":{"fill": col},"rotation":17}]))?;
                    let core = layer(p, &sid, "core", json!({"effects":[{"type":"glow","color":"#ffffff","radius":10,"strength":1.2}]}))?;
                    put_clean(p, &core, json!([{"shape":{"type":"burst","radius":26,"inner_radius":16,"spikes":7,"seed":9},"style":{"fill":"#ffffff"},"rotation":8}]))?;
                    p.sprite_mut(&sid)?.post = crate::styles::finish_effects("warm")?;
                    p.sprite_mut(&sid)?.tags.push("vfx".into());
                }
            }
            if size != design {
                p.resize_sprite(&sid, size, size, true)?;
            }
        }
        other => {
            let names: Vec<&str> = RECIPES.iter().map(|r| r.name).collect();
            return Err(format!("unknown recipe '{other}'. Available: {}", names.join(", ")));
        }
    }
    Ok(sid)
}


/// `put` for the premium recipes: their edges come from outline stacks, so items never inherit
/// a shape's default ink stroke unless they ask for one.
fn put_clean(p: &mut Project, layer: &str, items: Value) -> R<Vec<String>> {
    let mut items = items;
    if let Some(arr) = items.as_array_mut() {
        for it in arr {
            if it.get("style").is_none() {
                it["style"] = json!({});
            }
            if it["style"].get("stroke").is_none() {
                it["style"]["stroke"] = Value::Null;
            }
        }
    }
    put(p, layer, items)
}

/// Metal style name for a `metal`/`setting` param.
fn metal_style(m: &str) -> &'static str {
    match m {
        "silver" | "platinum" | "steel" => "silver",
        "pink_gold" | "rose_gold" | "pink" => "pink_gold",
        _ => "gold",
    }
}

fn styled(name: &str, color: Option<Color>, size: f32) -> R<Value> {
    Ok(serde_json::to_value(crate::styles::style_effects(name, color, size)?).unwrap())
}

/// The premium_* recipes, designed on a 256 × 256 canvas.
fn premium(p: &mut Project, sid: &str, recipe: &str, params: &Value) -> R<()> {
    let seed = u(params, "seed", 3);
    match recipe {
        "premium_gem" => {
            let cut = s(params, "cut", "oval").to_string();
            if !crate::geom::JEWEL_CUTS.contains(&cut.as_str()) {
                return Err(format!("unknown cut '{cut}'. Cuts: {}", crate::geom::JEWEL_CUTS.join(", ")));
            }
            let col = c(params, "color", "#2a6bff");
            let setting = s(params, "setting", "gold").to_string();
            // fit the cut into the canvas: elongated cuts get a narrower girdle
            let h0 = crate::geom::jewel_default_h(&cut, 1.0);
            let gw = (150.0f32).min(150.0 / h0);
            let gh = gw * h0;
            let cy = 128.0;
            if setting != "none" {
                let ms = metal_style(&setting);
                let bez = layer(p, sid, "bezel", json!({}))?;
                let mut fxs = styled(ms, None, 5.0)?;
                fxs[0]["profile"] = json!("ridge");
                fxs[0]["size"] = json!(9.0);
                p.patch(&bez, &json!({"effects": fxs}))?;
                let (bw, bh) = (gw + 30.0, gh + 30.0);
                let mut items = vec![json!({"name":"bezel","shape":{"type":"jewel","cut":cut,"w":bw,"h":bh},"style":{"fill":"#d8a030","details":false},"y":cy})];
                // granulated beads around the bezel
                let n = 28;
                for k in 0..n {
                    let a = k as f32 / n as f32 * std::f32::consts::TAU;
                    let r = crate::geom::jewel_point(&cut, gw + 41.0, Some(gh + 41.0), a);
                    items.push(json!({"name":"bead","shape":{"type":"ellipse","rx":3.6,"ry":3.6},"style":{"fill":"#e0b040"},"x":128.0 + r[0],"y":cy + r[1]}));
                }
                put_clean(p, &bez, json!(items))?;
            }
            let g = layer(p, sid, "gem", json!({}))?;
            let mut gfx = styled("gem", Some(col), 5.0)?;
            if cut == "emerald" {
                // a step cut is all reflections: less inner glow keeps its steps from washing out
                gfx[0]["glow"] = json!(0.55);
            }
            p.patch(&g, &json!({"effects": gfx}))?;
            put_clean(p, &g, json!([{"name":"jewel","shape":{"type":"jewel","cut":cut,"w":gw,"h":gh,"contrast":1.15,"fire":0.6,"seed":seed},"style":{"fill": col},"y":cy}]))?;
            if setting != "none" {
                // four rounded claw prongs gripping the girdle on the diagonals
                let pr = layer(p, sid, "prongs", json!({}))?;
                let mut pfx = styled(metal_style(&setting), None, 3.0)?;
                pfx[0]["profile"] = json!("dome");
                pfx[0]["size"] = json!(6.0);
                p.patch(&pr, &json!({"effects": pfx}))?;
                let items: Vec<Value> = (0..4).map(|k| {
                    let deg = 45.0 + 90.0 * k as f32;
                    let q = crate::geom::jewel_point(&cut, gw * 1.02, Some(gh * 1.02), deg.to_radians());
                    json!({"name":"prong","shape":{"type":"path","smooth":true,"points":[[0,-11],[6,-4],[6.5,4],[0,10],[-6.5,4],[-6,-4]]},"style":{"fill":"#e0b040"},"x":128.0 + q[0],"y":cy + q[1],"rotation":deg - 90.0})
                }).collect();
                put_clean(p, &pr, json!(items))?;
            }
            let gl = layer(p, sid, "glints", json!({"effects":[{"type":"glow","color":"#ffffffc0","radius":4}]}))?;
            put_clean(p, &gl, json!([{"shape":{"type":"glint","size":34,"rays":8},"x":128.0 - gw * 0.22,"y":cy - gh * 0.3},
                {"shape":{"type":"glint","size":16},"x":128.0 + gw * 0.3,"y":cy + gh * 0.24}]))?;
            p.sprite_mut(sid)?.post = crate::styles::finish_effects("premium")?;
        }
        "premium_coin" => {
            let ms = metal_style(s(params, "metal", "gold"));
            let tilt = f(params, "tilt", 0.0).clamp(0.0, 1.2);
            let kx = tilt.cos();
            let r = 104.0;
            let ex = r * tilt.sin() * 0.2;
            let cx = 128.0 + ex * 0.5;
            if tilt > 0.02 {
                // the coin's thickness: a darker reeded edge peeking out on the right
                let ed = layer(p, sid, "edge", json!({}))?;
                let mut fxs = styled(ms, None, 4.0)?;
                if let Some(a) = fxs.as_array_mut() {
                    a.insert(1, json!({"type":"texture","kind":"brushed","angle":0,"scale":1.5,"amount":0.6,"color":"#4a1600"}));
                    a.insert(2, json!({"type":"color_adjust","brightness":-0.12}));
                }
                p.patch(&ed, &json!({"effects": fxs}))?;
                put_clean(p, &ed, json!([{"shape":{"type":"ellipse","rx":r * kx,"ry":r},"style":{"fill":"#c88a20"},"x":cx - ex,"y":128}]))?;
                // reeding: fine grooves across the edge band, dark lines with a lit ridge beside each
                let reeds = layer(p, sid, "reeding", json!({"clip":true}))?;
                let mut lines = vec![];
                let mut x = cx - ex - r * kx;
                while x < cx - ex + r * kx {
                    lines.push(json!({"shape":{"type":"rect","w":1.3,"h":2.0 * r},"style":{"fill":"#5a1c00b0"},"x":x,"y":128}));
                    lines.push(json!({"shape":{"type":"rect","w":1.0,"h":2.0 * r},"style":{"fill":"#fff0a070"},"x":x + 1.6,"y":128}));
                    x += 3.4;
                }
                put_clean(p, &reeds, json!(lines))?;
            }
            let disc = layer(p, sid, "rim", json!({}))?;
            let mut fxs = styled(ms, None, 6.0)?;
            fxs[0]["profile"] = json!("ridge");
            fxs[0]["size"] = json!(r * 0.2);
            p.patch(&disc, &json!({"effects": fxs}))?;
            put_clean(p, &disc, json!([{"shape":{"type":"ellipse","rx":r * kx,"ry":r},"style":{"fill":"#e0a020"},"x":cx,"y":128}]))?;
            // recessed field: a gentle cushion set below the rim
            let field = layer(p, sid, "field", json!({"effects":[
                {"type":"metal","preset": if ms == "gold" { "slot_gold" } else { ms },"size":30,"profile":"dome","specular":0.6,"detail":0.2},
                {"type":"inner_shadow","color":"#3a0e00d8","dx":2.5,"dy":5,"blur":6},
                {"type":"emboss","profile":"chisel","size":2,"inset":true,"specular":0.3,"highlight":"#fff6c070","shadow":"#3a0e0090"},
                {"type":"noise","amount":0.05,"scale":3}]}))?;
            put_clean(p, &field, json!([{"shape":{"type":"ellipse","rx":r * 0.7 * kx,"ry":r * 0.7},"style":{"fill":"#e0a020"},"x":cx,"y":128}]))?;
            // dentils around the field
            let beads = layer(p, sid, "dentils", json!({"effects":[
                {"type":"metal","preset": if ms == "gold" { "slot_gold" } else { ms },"size":2.5,"profile":"dome","specular":1.2},
                {"type":"outline","color":"#5a1800a0","width":0.6}]}))?;
            let n = 40;
            let items: Vec<Value> = (0..n).map(|k| {
                let a = k as f32 / n as f32 * std::f32::consts::TAU;
                json!({"shape":{"type":"ellipse","rx":2.8 * kx,"ry":2.8},"style":{"fill":"#e0a020"},"x":cx + a.cos() * r * 0.765 * kx,"y":128.0 + a.sin() * r * 0.765})
            }).collect();
            put_clean(p, &beads, json!(items))?;
            // relief emblem
            let em = layer(p, sid, "emblem", json!({"effects":[
                {"type":"metal","preset": if ms == "gold" { "slot_gold" } else { ms },"size":8,"profile":"smooth","specular":1.3,"detail":0.2},
                {"type":"emboss","profile":"smooth","size":4,"depth":1.4,"elevation":30,"specular":0.9,"shininess":30,"highlight":"#fffbe0e8","shadow":"#4a1400d0"},
                {"type":"outline_stack","rings":[{"color":"#fff8c0a0","width":0.8,"inner":true},{"color":"#5a1800d0","width":1.2}]},
                {"type":"drop_shadow","color":"#2a0800c0","dx":3,"dy":4.5,"blur":2.5}]}))?;
            let icon = s(params, "icon", "star").to_string();
            crate::svg::icon_path(&icon).ok_or_else(|| format!("unknown icon '{icon}'. Icons: {}", crate::svg::ICONS))?;
            let mut it = json!({"shape":{"type":"icon","name":icon,"size":r * 0.95},"style":{"fill":"#e0a020"},"x":cx,"y":128});
            it["scale"] = json!(1.0);
            let ids = put_clean(p, &em, json!([it]))?;
            p.patch(&ids[0], &json!({"transform":{"scale_x": kx}}))?;
            p.sprite_mut(sid)?.post = crate::styles::finish_effects("warm")?;
        }
        "premium_crown" => {
            let ms = metal_style(s(params, "metal", "gold"));
            let preset = match ms { "gold" => "slot_gold", m => m };
            let velvet = c(params, "velvet", "#b0122e");
            // every gold part is its own lit volume (per-item metal), so the crown reads as many
            // bevelled pieces instead of one flat plate; the layer adds the shared outline stack
            let metal_item = |size: f32, profile: &str| json!([{"type":"metal","preset":preset,"size":size,"profile":profile,"specular":1.3,"detail":0.25}]);
            let ink = if ms == "gold" { "#4a1200" } else if ms == "silver" { "#18202c" } else { "#46163e" };
            let lip = if ms == "silver" { "#ffffffb0" } else { "#fff4b0b0" };
            let gold_layer = |p: &mut Project, name: &str, shadow: bool| -> R<String> {
                let mut fx = vec![json!({"type":"outline_stack","rings":[{"color":lip,"width":0.9,"inner":true},{"color":ink,"width":1.6}]})];
                if shadow {
                    fx.push(json!({"type":"drop_shadow","color":"#00000080","dx":0,"dy":4,"blur":4}));
                }
                layer(p, sid, name, json!({"effects": fx}))
            };
            let with_fx = |p: &mut Project, ids: &[String], fx: Value| -> R<()> {
                for id in ids {
                    p.patch(id, &json!({"effects": fx}))?;
                }
                Ok(())
            };
            // band: the front of a ring seen slightly from above, so both edges sag in the middle
            let band_y = |x: f32, y0: f32| y0 + 9.0 * (1.0 - (x / 96.0).powi(2));
            let curve = |y0: f32, y1: f32, hw: f32| -> Value {
                let mut pts: Vec<[f32; 2]> = (0..=20).map(|i| { let x = -hw + 2.0 * hw * i as f32 / 20.0; [x, band_y(x, y0)] }).collect();
                pts.extend((0..=20).rev().map(|i| { let x = -hw + 2.0 * hw * i as f32 / 20.0; [x, band_y(x, y1)] }));
                json!(pts)
            };
            // velvet cap inside the crown: a soft dome with folds gathering to the top
            let cap = layer(p, sid, "velvet", json!({"effects":[
                {"type":"form_light","shadow": velvet.deepen(0.88).to_hex(),"light": velvet.brighten(0.5).to_hex(),"highlight": velvet.brighten(0.85).to_hex(),"occlusion":0.8,"specular":0.35,"shininess":9},
                {"type":"rim_light","color":"#ff9ab8a0","width":7,"angle":320,"softness":0.85},
                {"type":"noise","amount":0.1,"scale":1.2},
                {"type":"outline","color": velvet.deepen(0.95).to_hex(),"width":1.2}]}))?;
            put_clean(p, &cap, json!([{"name":"cap","shape":{"type":"path","smooth":true,"points":[[-84,160],[-80,110],[-58,78],[-28,62],[0,58],[28,62],[58,78],[80,110],[84,160]]},"style":{"fill": velvet},"x":128,"y":0}]))?;
            let folds = layer(p, sid, "velvet_folds", json!({"clip":true,"blend":"multiply","opacity":0.8,"effects":[{"type":"blur","radius":2.5}]}))?;
            let dark = velvet.deepen(0.7).to_hex();
            let mut fold_items = vec![];
            for (x0, x1) in [(-62.0f32, -10.0f32), (-30.0, -4.0), (30.0, 4.0), (62.0, 10.0)] {
                fold_items.push(json!({"shape":{"type":"stroke","points":[[x0 + 128.0, 150.0, 1.0],[(x0 + x1) * 0.5 + 128.0, 108.0, 0.8],[x1 + 128.0, 66.0, 0.2]],"width":7,"taper_end":0.6},"style":{"fill": dark},"x":0,"y":0}));
            }
            put_clean(p, &folds, json!(fold_items))?;
            // sheen on the crests between the folds
            let sheen = layer(p, sid, "velvet_sheen", json!({"clip":true,"blend":"screen","opacity":0.45,"effects":[{"type":"blur","radius":3}]}))?;
            let lite = velvet.brighten(0.55).to_hex();
            let mut sheen_items = vec![];
            for (x0, x1) in [(-46.0f32, -8.0f32), (-14.0, -2.0), (14.0, 2.0), (46.0, 8.0)] {
                sheen_items.push(json!({"shape":{"type":"stroke","points":[[x0 + 128.0, 150.0, 1.0],[(x0 + x1) * 0.5 + 128.0, 106.0, 0.7],[x1 + 128.0, 68.0, 0.2]],"width":6,"taper_end":0.6},"style":{"fill": lite},"x":0,"y":0}));
            }
            put_clean(p, &sheen, json!(sheen_items))?;
            // spires: outer ones behind, the tall center one in front
            let sp = gold_layer(p, "spires", false)?;
            let spire = |tx: f32, ty: f32, hw: f32| json!([[tx - hw, 156.0],[tx - hw * 0.45, 128.0],[tx - hw * 0.12, ty + 22.0],[tx, ty],[tx + hw * 0.12, ty + 22.0],[tx + hw * 0.45, 128.0],[tx + hw, 156.0]]);
            let tips: [(f32, f32, f32); 5] = [(-84.0, 74.0, 18.0), (84.0, 74.0, 18.0), (-46.0, 60.0, 26.0), (46.0, 60.0, 26.0), (0.0, 40.0, 30.0)];
            for (tx, ty, hw) in tips {
                let ids = put_clean(p, &sp, json!([{"name":"spire","shape":{"type":"path","points": spire(tx, ty, hw),"closed":true},"style":{"fill":"#e0a020"},"x":128,"y":0}]))?;
                with_fx(p, &ids, metal_item(hw * 0.55, "dome"))?;
            }
            // band body + rolled top and bottom edges
            let band = gold_layer(p, "band", true)?;
            let body = put_clean(p, &band, json!([{"name":"band","shape":{"type":"path","points": curve(146.0, 192.0, 96.0),"closed":true},"style":{"fill":"#e0a020"},"x":128,"y":0}]))?;
            with_fx(p, &body, metal_item(24.0, "dome"))?;
            let rolls = put_clean(p, &band, json!([
                {"name":"top_roll","shape":{"type":"path","points": curve(142.0, 152.0, 99.0),"closed":true},"style":{"fill":"#e0a020"},"x":128,"y":0},
                {"name":"bottom_roll","shape":{"type":"path","points": curve(186.0, 197.0, 99.0),"closed":true},"style":{"fill":"#e0a020"},"x":128,"y":0}]))?;
            with_fx(p, &rolls, metal_item(5.0, "dome"))?;
            // a row of granulated beads along each roll
            let beads = layer(p, sid, "beads", json!({"effects":[
                {"type":"metal","preset":preset,"size":2.6,"profile":"dome","specular":1.4},
                {"type":"outline","color": format!("{ink}c0"),"width":0.6}]}))?;
            let mut bead_items = vec![];
            for k in 0..19 {
                let x = -90.0 + k as f32 * 10.0;
                for y0 in [147.0f32, 191.5] {
                    bead_items.push(json!({"shape":{"type":"ellipse","rx":2.4,"ry":2.4},"style":{"fill":"#e0a020"},"x":128.0 + x,"y":band_y(x, y0)}));
                }
            }
            put_clean(p, &beads, json!(bead_items))?;
            // cut jewels, each in its own gold bezel, each lit on its own
            let jw = layer(p, sid, "jewels", json!({}))?;
            let stones = [("sapphire", "round", -58.0f32, 24.0f32, 24.0f32, "#1f5cff"), ("emerald", "round", 58.0, 24.0, 24.0, "#12b060"), ("ruby", "oval", 0.0, 28.0, 34.0, "#e0102a")];
            for (name, cut, x, w, hh, col) in stones {
                let y = band_y(x, 169.0);
                let bz = put_clean(p, &jw, json!([{"name": format!("{name}_bezel"),"shape":{"type":"jewel","cut":cut,"w":w + 8.0,"h":hh + 8.0},"style":{"fill":"#e0a020","details":false},"x":128.0 + x,"y":y}]))?;
                with_fx(p, &bz, json!([{"type":"metal","preset":preset,"size":4,"profile":"ridge","specular":1.3},
                    {"type":"outline_stack","rings":[{"color":lip,"width":0.7,"inner":true},{"color":ink,"width":1.2}]},
                    {"type":"drop_shadow","color":"#3a0e00a0","dx":0,"dy":2,"blur":2}]))?;
                let ids = put_clean(p, &jw, json!([{"name":name,"shape":{"type":"jewel","cut":cut,"w":w,"h":hh,"seed":seed,"fire":0.5,"contrast":1.2},"style":{"fill":col},"x":128.0 + x,"y":y}]))?;
                p.patch(&ids[0], &json!({"effects": styled("gem", Color::parse(col), 2.0)?}))?;
            }
            // small pear amethyst in a bezel on the center spire
            let bz = put_clean(p, &jw, json!([{"name":"amethyst_bezel","shape":{"type":"jewel","cut":"pear","w":22,"h":30},"style":{"fill":"#e0a020","details":false},"x":128,"y":96}]))?;
            with_fx(p, &bz, json!([{"type":"metal","preset":preset,"size":3,"profile":"ridge","specular":1.3},{"type":"outline","color":ink,"width":1.0}]))?;
            let am = put_clean(p, &jw, json!([{"name":"amethyst","shape":{"type":"jewel","cut":"pear","w":15,"h":22,"seed":seed + 1,"fire":0.4},"style":{"fill":"#9a3cff"},"x":128,"y":97}]))?;
            p.patch(&am[0], &json!({"effects": styled("gem", Color::parse("#9a3cff"), 1.6)?}))?;
            // pearls: warm white with cool iridescent kicker and a crisp highlight
            let pe = layer(p, sid, "pearls", json!({"effects":[
                {"type":"form_light","shadow":"#7a6672","light":"#fffaf2","highlight":"#ffffff","occlusion":0.45,"specular":1.4,"shininess":40},
                {"type":"rim_light","color":"#b8d0ffc0","width":3,"angle":300,"softness":0.7},
                {"type":"outline_stack","rings":[{"color":"#3a2a2ad0","width":1.0}]},
                {"type":"drop_shadow","color":"#00000070","dx":0,"dy":2,"blur":2}]}))?;
            let items: Vec<Value> = tips.iter().map(|(x, y, _)| json!({"shape":{"type":"ellipse","rx":9.5,"ry":9.5},"style":{"fill":"#efe6ea"},"x":128.0 + x,"y":y - 6.0})).collect();
            put_clean(p, &pe, json!(items))?;
            let gl = layer(p, sid, "glints", json!({"effects":[{"type":"glow","color":"#fff4c0","radius":4}]}))?;
            put_clean(p, &gl, json!([{"shape":{"type":"glint","size":30,"rays":8},"x":84,"y":62},{"shape":{"type":"glint","size":18},"x":190,"y":150}]))?;
            p.sprite_mut(sid)?.post = crate::styles::finish_effects("warm")?;
        }
        "premium_orb" => {
            let col = c(params, "color", "#7a2cff");
            let glow = c(params, "glow", "#ff7ad8");
            let ms = metal_style(s(params, "metal", "gold"));
            let preset = match ms { "gold" => "slot_gold", m => m };
            let (ox, oy, r) = (128.0f32, 100.0f32, 78.0f32);
            let sh = layer(p, sid, "shadow", json!({"opacity":0.5,"effects":[{"type":"blur","radius":6}]}))?;
            put_clean(p, &sh, json!([{"shape":{"type":"ellipse","rx":70,"ry":8},"style":{"fill":"#000000"},"x":128,"y":236}]))?;
            // sphere body: deep glass, lighter where light passes through to the far side
            let orb = layer(p, sid, "orb", json!({"effects":[
                {"type":"glow","color": glow.with_alpha(0.5).to_hex(),"radius":6,"strength":0.45},
                {"type":"outline_stack","rings":[{"color": col.deepen(0.95).to_hex(),"width":1.6}]}]}))?;
            put_clean(p, &orb, json!([{"name":"sphere","shape":{"type":"ellipse","rx":r,"ry":r},"style":{"fill":{"radial":{"center":[r * 0.22, r * 0.3],"radius":r * 1.25,"stops":[[0.0, col.brighten(0.45)],[0.5, col.brighten(0.05)],[0.85, col.deepen(0.5)],[1.0, col.deepen(0.72)]]}}},"x":ox,"y":oy}]))?;
            // nebula inside: swirl arms, a hot core and stars, added light
            let neb = layer(p, sid, "nebula", json!({"clip":true,"blend":"screen","effects":[{"type":"blur","radius":2.2},{"type":"glow","color": glow.with_alpha(0.6).to_hex(),"radius":6,"strength":0.6}]}))?;
            put_clean(p, &neb, json!([
                {"shape":{"type":"swirl","radius":60,"width":22,"arms":3,"turns":0.85},"style":{"fill": col.brighten(0.45).with_alpha(0.75)},"x":ox + 4.0,"y":oy + 6.0,"rotation":20},
                {"shape":{"type":"swirl","radius":40,"width":12,"arms":2,"turns":1.1},"style":{"fill": glow.with_alpha(0.8)},"x":ox + 4.0,"y":oy + 6.0,"rotation":110},
                {"shape":{"type":"ellipse","rx":15,"ry":15},"style":{"fill":"#fff4ff","texture":"soft"},"x":ox + 4.0,"y":oy + 6.0}]))?;
            let stars = layer(p, sid, "stars", json!({"clip":true,"blend":"add","effects":[{"type":"glow","color":"#ffffffa0","radius":2}]}))?;
            put_clean(p, &stars, json!([{"shape":{"type":"sparks","count":26,"rx":58,"ry":58,"size":4,"kind":"diamond","seed":seed},"style":{"fill":"#ffffff"},"x":ox,"y":oy + 4.0}]))?;
            // refraction: the glass edge bends the dark surroundings in
            let edge = layer(p, sid, "refraction", json!({"clip":true,"blend":"multiply","opacity":0.8,"effects":[{"type":"blur","radius":6}]}))?;
            put_clean(p, &edge, json!([{"shape":{"type":"ring","radius":r - 2.0,"thickness":16},"style":{"fill": col.deepen(0.6),"details":false},"x":ox,"y":oy}]))?;
            // bounce light along the lower-right rim, and the specular window + hot spot
            let bounce = layer(p, sid, "bounce", json!({"clip":true,"blend":"add","effects":[{"type":"blur","radius":3}]}))?;
            put_clean(p, &bounce, json!([{"shape":{"type":"ring","radius":r - 8.0,"thickness":12,"sweep":110,"start":-10},"style":{"fill": glow.brighten(0.4).with_alpha(0.85),"details":false},"x":ox,"y":oy}]))?;
            let spec = layer(p, sid, "specular", json!({"clip":true}))?;
            put_clean(p, &spec, json!([
                {"shape":{"type":"ellipse","rx":34,"ry":17},"style":{"fill":"#ffffff8c","texture":"soft"},"x":ox - 30.0,"y":oy - 42.0,"rotation":-32},
                {"shape":{"type":"ellipse","rx":10,"ry":6},"style":{"fill":"#ffffff"},"x":ox - 38.0,"y":oy - 46.0,"rotation":-32},
                {"shape":{"type":"ring","radius":r - 6.0,"thickness":3,"sweep":70,"start":195},"style":{"fill":"#ffffffb0","details":false},"x":ox,"y":oy}]))?;
            // gold claw stand: collar, three claws gripping the ball, flared body and foot
            let mfx = |size: f32, prof: &str| json!([{"type":"metal","preset":preset,"size":size,"profile":prof,"specular":1.3,"detail":0.25}]);
            let ink = if ms == "silver" { "#0e141c" } else if ms == "pink_gold" { "#3a0a30" } else { "#4a1200" };
            let st_l = layer(p, sid, "stand", json!({"effects":[
                {"type":"outline_stack","rings":[{"color":"#fff4b0a0","width":0.9,"inner":true},{"color":ink,"width":1.6}]},
                {"type":"drop_shadow","color":"#00000080","dx":0,"dy":4,"blur":4}]}))?;
            let body = put_clean(p, &st_l, json!([
                {"name":"foot","shape":{"type":"rect","w":150,"h":18,"radius":8},"style":{"fill":"#e0a020"},"x":128,"y":228},
                {"name":"body","shape":{"type":"path","smooth":true,"points":[[-44,0],[-36,14],[-44,30],[-66,44],[66,44],[44,30],[36,14],[44,0]]},"style":{"fill":"#e0a020"},"x":128,"y":176}]))?;
            p.patch(&body[0], &json!({"effects": mfx(9.0, "dome")}))?;
            p.patch(&body[1], &json!({"effects": mfx(16.0, "dome")}))?;
            let collar = put_clean(p, &st_l, json!([{"name":"collar","shape":{"type":"ellipse","rx":52,"ry":11},"style":{"fill":"#e0a020"},"x":128,"y":176}]))?;
            p.patch(&collar[0], &json!({"effects": mfx(6.0, "ridge")}))?;
            for (x, rot) in [(-50.0f32, -28.0f32), (50.0, 28.0), (0.0, 0.0)] {
                let ids = put_clean(p, &st_l, json!([{"name":"claw","shape":{"type":"path","smooth":true,"points":[[-7,10],[-6,-6],[0,-22],[6,-6],[7,10]]},"style":{"fill":"#e0a020"},"x":128.0 + x,"y":if x == 0.0 { 172.0 } else { 162.0 },"rotation":rot}]))?;
                p.patch(&ids[0], &json!({"effects": mfx(5.0, "dome")}))?;
            }
            let gem = put_clean(p, &st_l, json!([{"name":"stand_gem","shape":{"type":"jewel","cut":"round","w":18,"seed":seed},"style":{"fill": glow.deepen(0.2)},"x":128,"y":202}]))?;
            p.patch(&gem[0], &json!({"effects": styled("gem", Some(glow.deepen(0.2)), 1.6)?}))?;
            let gl = layer(p, sid, "glints", json!({"effects":[{"type":"glow","color":"#ffffffc0","radius":4}]}))?;
            put_clean(p, &gl, json!([{"shape":{"type":"glint","size":26,"rays":8},"x":ox - 40.0,"y":oy - 48.0},{"shape":{"type":"glint","size":14},"x":178,"y":178}]))?;
            p.sprite_mut(sid)?.post = crate::styles::finish_effects("magic")?;
        }
        _ => unreachable!(),
    }
    p.sprite_mut(sid)?.tags.push("symbol".into());
    Ok(())
}
