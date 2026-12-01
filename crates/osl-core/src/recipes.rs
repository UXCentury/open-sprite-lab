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
    RecipeInfo { name: "bone", about: "Cartoon bone item with ink outline, shading and optional rope wraps", params: "color, ink, length, angle, rope (bool), size" },
    RecipeInfo { name: "claw_slash", about: "Glowing claw/blade slash VFX with white-hot core and sparks", params: "color, count, length, angle, sparks (int), size" },
    RecipeInfo { name: "icon_tile", about: "Chamfered card/inventory tile: nebula background + beveled metal frame", params: "color (bg), frame_color, size, bg (bool)" },
    RecipeInfo { name: "rune_stone", about: "Faceted crystal with a carved rune", params: "color, rune (ᚠ ᛏ ᚢ ᛉ ᚱ ᛟ or a letter), sides, size, seed" },
    RecipeInfo { name: "score_digits", about: "Carved gradient display text for scores/counters", params: "text, top (color), bottom (color), ink, size (px glyph height)" },
    RecipeInfo { name: "chain", about: "Sagging metal chain", params: "color, length, sag, link (px), angle, size" },
    RecipeInfo { name: "smoke_puff", about: "Soft painterly smoke/dust cloud", params: "color, size, seed" },
    RecipeInfo { name: "potion", about: "Round potion flask with liquid, cork and glass highlight", params: "color, size" },
];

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
        "score_digits" => 0,
        _ => 256,
    });
    let name = s(params, "name", recipe).to_string();
    let sid = match sprite {
        Some(id) => p.sprite(id)?.id.clone(),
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
        "bone" => {
            let l = p.add_layer(&sid, "bone")?;
            let len = f(params, "length", 200.0) * k;
            let ink = s(params, "ink", "#241a12");
            let bone = p.add_item(&l, "bone", sh(json!({"type":"bone","length":len,"thickness":len*0.19})),
                Some(st(json!({"fill": s(params,"color","#e9dcbd"), "stroke": {"color": ink, "width": 3.0*k}, "wobble": 0.8*k}))),
                center.rot(f(params, "angle", -35.0)))?;
            if b(params, "rope", true) {
                let tr = p.item(&bone)?.transform;
                for (i, at) in [-0.18f32, -0.1, 0.12].iter().enumerate() {
                    let x = at * len;
                    let t = len * 0.12;
                    let pts = json!([[x - t*0.25, -t*0.95, 0.6], [x, 0.0, 1.0], [x + t*0.25, t*0.95, 0.6]]);
                    p.add_item(&l, &format!("rope{}", i + 1), sh(json!({"type":"stroke","points":pts,"width":t*0.55,"taper_start":0.2,"taper_end":0.2})),
                        Some(st(json!({"fill":"#1d1d24","stroke":{"color":"#0c0c10","width":1.0*k},"wobble":0.6*k}))), tr)?;
                }
            }
            let lid = l.clone();
            p.layer_mut(&lid)?.effects = vec![
                fx(json!({"type":"drop_shadow","color":"#00000055","dx":4.0*k,"dy":6.0*k,"blur":6.0*k})),
            ];
        }
        "claw_slash" => {
            let color = s(params, "color", "#ff2333").to_string();
            let glow = p.add_layer(&sid, "slash")?;
            p.add_item(&glow, "slash", sh(json!({"type":"slash","length":w*0.78,"width":w*0.07,"count":u(params,"count",3),"curve":0.35})),
                Some(st(json!({"fill": color}))), center.rot(f(params, "angle", -30.0)))?;
            p.layer_mut(&glow)?.effects = vec![
                fx(json!({"type":"glow","color": color,"radius": w*0.05,"strength":1.4})),
                fx(json!({"type":"glow","color": format!("{}88", &color[..7.min(color.len())]),"radius": w*0.12,"strength":0.8})),
            ];
            let n = u(params, "sparks", 26);
            if n > 0 {
                let sp = p.add_layer(&sid, "sparks")?;
                p.add_item(&sp, "sparks", sh(json!({"type":"sparks","count":n,"rx":w*0.42,"ry":h*0.3,"size":w*0.035,"kind":"diamond"})),
                    Some(st(json!({"fill": color}))), center.rot(f(params, "angle", -30.0)))?;
                p.layer_mut(&sp)?.effects = vec![fx(json!({"type":"glow","color": color,"radius":w*0.02,"strength":1.0}))];
            }
            p.sprite_mut(&sid)?.tags.push("vfx".into());
        }
        "icon_tile" => {
            let bgc = c(params, "color", "#1d3f8c");
            if b(params, "bg", true) {
                let bg = p.add_layer(&sid, "background")?;
                let hi = bgc.shade(0.35);
                let lo = bgc.shade(-0.65);
                p.add_item(&bg, "tile", sh(json!({"type":"rect","w":w*0.86,"h":h*0.86,"chamfer":w*0.1})),
                    Some(st(json!({"fill": {"radial": {"center":[-w*0.08,-h*0.12],"radius":w*0.62,"stops":[[0.0, hi],[0.55, bgc],[1.0, lo]]}}}))), center)?;
                p.layer_mut(&bg)?.effects = vec![
                    fx(json!({"type":"noise","amount":0.22,"scale":14.0*k,"seed":3})),
                    fx(json!({"type":"inner_glow","color":"#000000aa","radius":14.0*k})),
                ];
            }
            let fr = p.add_layer(&sid, "frame")?;
            let fc = s(params, "frame_color", "#3b4056").to_string();
            p.add_item(&fr, "frame", sh(json!({"type":"frame","w":w*0.9,"h":h*0.9,"thickness":w*0.045,"chamfer":w*0.12})),
                Some(st(json!({"fill": fc, "stroke": {"color":"#0d0e14","width":2.0*k}}))), center)?;
            p.layer_mut(&fr)?.effects = vec![
                fx(json!({"type":"bevel","size":5.0*k,"strength":1.2})),
                fx(json!({"type":"drop_shadow","color":"#00000080","dx":0,"dy":4.0*k,"blur":6.0*k})),
            ];
            p.sprite_mut(&sid)?.tags.push("ui".into());
        }
        "rune_stone" => {
            let col = s(params, "color", "#21b394").to_string();
            let g = p.add_layer(&sid, "stone")?;
            p.add_item(&g, "gem", sh(json!({"type":"gem","radius":w*0.36,"sides":u(params,"sides",7),"irregularity":0.3,"aspect":1.12,"seed":u(params,"seed",1)})),
                Some(st(json!({"fill": col, "stroke": {"color": Color::parse(&col).unwrap_or(Color::BLACK).shade(-0.75), "width": 2.5*k}}))), center)?;
            p.layer_mut(&g)?.effects = vec![
                fx(json!({"type":"bevel","size":6.0*k,"strength":0.8})),
                fx(json!({"type":"drop_shadow","color":"#00000066","dx":3.0*k,"dy":6.0*k,"blur":5.0*k})),
            ];
            let r = p.add_layer(&sid, "rune")?;
            let dark = Color::parse(&col).unwrap_or(Color::BLACK).shade(-0.7);
            p.add_item(&r, "rune", sh(json!({"type":"text","text": s(params,"rune","ᚠ"),"size":h*0.36,"weight":0.16})),
                Some(st(json!({"fill": dark, "wobble": 0.6*k}))), Transform::at(w / 2.0, h / 2.0 + h * 0.02))?;
            p.layer_mut(&r)?.effects = vec![fx(json!({"type":"bevel","size":2.0*k,"angle":300.0,"strength":0.9,"highlight":"#ffffff70"}))];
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
        "chain" => {
            let l = p.add_layer(&sid, "chain")?;
            let len = f(params, "length", w * 0.8);
            let sag = f(params, "sag", h * 0.25);
            let link = f(params, "link", 28.0 * k);
            let pts: Vec<[f32; 2]> = (0..=8).map(|i| { let t = i as f32 / 8.0; [-len/2.0 + len*t, sag * (1.0 - (2.0*t-1.0).powi(2)) - sag*0.5] }).collect();
            p.add_item(&l, "chain", sh(json!({"type":"chain","points":pts,"link_length":link,"link_width":link*0.62,"thickness":link*0.17,"smooth":true})),
                Some(st(json!({"fill": s(params,"color","#8d99a6"), "stroke":{"color":"#15191e","width":1.6*k}}))), center.rot(f(params,"angle",0.0)))?;
            p.layer_mut(&l)?.effects = vec![
                fx(json!({"type":"bevel","size":2.0*k,"strength":0.9})),
                fx(json!({"type":"drop_shadow","color":"#00000060","dx":2.0*k,"dy":4.0*k,"blur":3.0*k})),
            ];
        }
        "smoke_puff" => {
            let col = c(params, "color", "#f08a5d");
            let l0 = p.add_layer(&sid, "shadow")?;
            p.add_item(&l0, "shade", sh(json!({"type":"cloud","w":w*0.8,"h":h*0.5,"lumps":6,"seed":u(params,"seed",1)+1})),
                Some(st(json!({"fill": col.shade(-0.25), "details": false}))), Transform::at(w/2.0 + w*0.03, h/2.0 + h*0.06))?;
            let l = p.add_layer(&sid, "puff")?;
            p.add_item(&l, "puff", sh(json!({"type":"cloud","w":w*0.78,"h":h*0.48,"lumps":7,"seed":u(params,"seed",1)})),
                Some(st(json!({"fill": col}))), center)?;
            for lid in [&l0, &l] {
                p.layer_mut(lid)?.effects = vec![fx(json!({"type":"blur","radius":3.0*k}))];
            }
            p.layer_mut(&l)?.effects.push(fx(json!({"type":"noise","amount":0.25,"scale":3.0*k})));
            p.layer_mut(&l)?.opacity = 0.92;
        }
        "potion" => {
            let col = c(params, "color", "#e0334f");
            let glass = p.add_layer(&sid, "flask")?;
            let r = w * 0.3;
            p.add_item(&glass, "neck", sh(json!({"type":"rect","w":r*0.55,"h":r*0.7,"radius":r*0.08})),
                Some(st(json!({"fill":"#bfe3f2","stroke":{"color":"#1a2230","width":3.0*k}}))), Transform::at(w/2.0, h/2.0 - r*0.95))?;
            p.add_item(&glass, "body", sh(json!({"type":"ellipse","rx":r,"ry":r*0.95})),
                Some(st(json!({"fill":"#bfe3f2","stroke":{"color":"#1a2230","width":3.0*k}}))), Transform::at(w/2.0, h/2.0 + r*0.15))?;
            let liq = p.add_layer(&sid, "liquid")?;
            p.add_item(&liq, "liquid", sh(json!({"type":"path","closed":true,"smooth":true,"points":[[-r*0.86,-r*0.05],[-r*0.3,r*0.06],[r*0.3,-r*0.06],[r*0.86,r*0.04],[r*0.7,r*0.55],[0,r*0.84],[-r*0.7,r*0.55]]})),
                Some(st(json!({"fill":{"linear":{"from":[0,-r*0.1],"to":[0,r*0.9],"stops":[[0.0, col.shade(0.25)],[1.0, col.shade(-0.45)]]}}, "wobble": 0.6*k}))), Transform::at(w/2.0, h/2.0 + r*0.15))?;
            p.layer_mut(&liq)?.effects = vec![fx(json!({"type":"inner_glow","color": col.shade(-0.7).with_alpha(0.6),"radius":8.0*k}))];
            let top = p.add_layer(&sid, "details")?;
            p.add_item(&top, "cork", sh(json!({"type":"rect","w":r*0.62,"h":r*0.36,"radius":r*0.08})),
                Some(st(json!({"fill":"#9a6a3c","stroke":{"color":"#2a1a0e","width":2.5*k}}))), Transform::at(w/2.0, h/2.0 - r*1.38))?;
            p.add_item(&top, "glint", sh(json!({"type":"stroke","points":[[-r*0.62,-r*0.1,0.6],[-r*0.5,-r*0.45,1.0],[-r*0.2,-r*0.7,0.5]],"width":r*0.14,"taper_start":0.3,"taper_end":0.5})),
                Some(st(json!({"fill":"#ffffffd0"}))), Transform::at(w/2.0, h/2.0 + r*0.15))?;
            p.layer_mut(&glass)?.effects = vec![fx(json!({"type":"drop_shadow","color":"#00000055","dx":3.0*k,"dy":6.0*k,"blur":6.0*k}))];
        }
        other => {
            let names: Vec<&str> = RECIPES.iter().map(|r| r.name).collect();
            return Err(format!("unknown recipe '{other}'. Available: {}", names.join(", ")));
        }
    }
    Ok(sid)
}
