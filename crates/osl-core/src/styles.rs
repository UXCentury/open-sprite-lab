//! Premium style presets: art-directed effect stacks for the polished, rendered look of
//! slot-machine and casual-game symbols (see `docs/premium-style-notes.md`).
//!
//! A preset is just a list of ordinary effects, so everything it sets up stays editable.
//! `color` tints the preset (the gem body, the letter face, the magic hue); `size` is the
//! feature size in sprite px (bevel width, outline weight, glint size scale from it).

use crate::model::{Color, Effect};
use serde_json::{json, Value};

pub struct StyleInfo {
    pub name: &'static str,
    pub about: &'static str,
}

pub const STYLES: &[StyleInfo] = &[
    StyleInfo { name: "gold", about: "slot gold: lemon-to-orange banded metal, cream specular, thin dark-amber outline with a bright inner lip, sparkles, soft shadow" },
    StyleInfo { name: "silver", about: "chunky polished silver: blue-black troughs, hard white crests, white glints" },
    StyleInfo { name: "pink_gold", about: "pink / lavender gold for fantasy and candy themes" },
    StyleInfo { name: "metal", about: "multi-band metal generated from `color` (any hue: emerald bronze, violet chrome…)" },
    StyleInfo { name: "gem", about: "transparent gemstone body in `color`: light through the stone, far-side kicker, deep outline, glow and glints (use on jewel/facet/diamond shapes)" },
    StyleInfo { name: "letter", about: "chunky title lettering in `color`: bright-to-deep face gradient, rounded bevel, light inner line + colored band + dark ink outline stack, 3D extrusion" },
    StyleInfo { name: "candy", about: "glossy pop/candy look in `color`: domed bevel, gloss band, warm outline stack, 3D extrusion" },
    StyleInfo { name: "magic", about: "soft painterly airbrushed volume in `color` with a pink kicker rim, mottled paint and an aura (clouds, capes, orbs)" },
    StyleInfo { name: "enamel", about: "flat colored enamel inlay in `color` set into metal: inner shadow, soft gloss" },
];

/// Finishing (sprite `post`) presets.
pub const FINISHES: &[StyleInfo] = &[
    StyleInfo { name: "premium", about: "bloom on the hot highlights, crisp sharpen, slight saturation lift" },
    StyleInfo { name: "warm", about: "premium + warm golden bloom" },
    StyleInfo { name: "magic", about: "premium + violet bloom, softer" },
];

fn fx(v: Value) -> Effect {
    serde_json::from_value(v).expect("style effect")
}

fn hx(c: Color) -> String {
    c.to_hex()
}

/// Effect stack for a style preset.
pub fn style_effects(name: &str, color: Option<Color>, size: f32) -> Result<Vec<Effect>, String> {
    let s = if size > 0.0 { size } else { 6.0 };
    let def = |d: &str| color.unwrap_or_else(|| Color::parse(d).unwrap());
    let v: Vec<Value> = match name {
        "gold" | "silver" | "pink_gold" | "metal" => {
            let (metal, ink, lip, glint) = match name {
                "silver" => (json!({"preset": "polished_silver"}), "#0e141c", "#ffffff", "#ffffff"),
                "pink_gold" => (json!({"preset": "pink_gold"}), "#3a0a30", "#fff0f6", "#fff4fa"),
                "metal" => {
                    let c = def("#3fbf7f");
                    (json!({"color": hx(c), "bands": 3}), "", "", "#ffffff")
                }
                _ => (json!({"preset": "slot_gold"}), "#5a1800", "#fff6b0", "#fffbe0"),
            };
            let (ink, lip) = if name == "metal" {
                let c = def("#3fbf7f");
                (hx(c.deepen(0.92)), hx(c.brighten(0.85)))
            } else {
                (ink.to_string(), lip.to_string())
            };
            let mut m = json!({"type": "metal", "size": s, "profile": "smooth", "specular": 1.2, "detail": 0.3});
            for (k, val) in metal.as_object().unwrap() {
                m[k] = val.clone();
            }
            vec![
                m,
                json!({"type": "outline_stack", "rings": [
                    {"color": format!("{lip}b0"), "width": (s * 0.14).max(0.6), "inner": true},
                    {"color": ink, "width": (s * 0.24).max(1.0)}]}),
                json!({"type": "sparkle", "count": 3, "size": s * 2.6, "color": glint, "threshold": 0.86}),
                json!({"type": "drop_shadow", "color": "#00000070", "dx": 0, "dy": s * 0.7, "blur": s * 0.8}),
            ]
        }
        "gem" => {
            let c = def("#2a6bff");
            vec![
                json!({"type": "gemstone", "angle": 120, "glow": 1.1, "sparkles": 3}),
                json!({"type": "rim_light", "color": hx(c.brighten(0.75).with_alpha(0.85)), "width": s * 0.9, "angle": 300, "softness": 0.7}),
                json!({"type": "rim_light", "color": "#ffffffcc", "width": (s * 0.2).max(0.8), "angle": 120}),
                json!({"type": "outline_stack", "rings": [{"color": hx(c.deepen(0.88)), "width": (s * 0.22).max(1.0)}]}),
                json!({"type": "glow", "color": hx(c.brighten(0.3).with_alpha(0.55)), "radius": s * 1.6, "strength": 0.6}),
                json!({"type": "sparkle", "count": 2, "size": s * 2.4, "threshold": 0.88}),
            ]
        }
        "letter" => {
            let c = def("#ffb400");
            vec![
                json!({"type": "color_overlay", "fit": true, "paint": {"linear": {"from": [0, 0], "to": [0, 1], "stops": [
                    [0.0, hx(c.brighten(0.82))], [0.38, hx(c.brighten(0.35))], [0.52, hx(c)], [1.0, hx(c.deepen(0.45))]]}}}),
                json!({"type": "emboss", "profile": "smooth", "size": s * 0.9, "depth": 0.8, "specular": 1.0, "shininess": 34, "highlight": "#ffffffb0", "shadow": "#00000060"}),
                json!({"type": "outline_stack", "rings": [
                    {"color": "#fffbe0e0", "width": (s * 0.22).max(0.8), "inner": true},
                    {"color": hx(c.deepen(0.12)), "bottom": hx(c.deepen(0.5)), "width": s * 0.7},
                    {"color": hx(c.deepen(0.95)), "width": s * 0.38}]}),
                json!({"type": "extrude", "dx": 0, "dy": s * 1.7, "color": "#a0146e", "far": "#3a0630"}),
                // a warm halo hugging the ink so the title still reads on dark reels
                json!({"type": "glow", "color": hx(c.brighten(0.3).with_alpha(0.75)), "radius": s * 0.45, "strength": 1.3}),
                json!({"type": "drop_shadow", "color": "#00000080", "dx": 0, "dy": s * 0.6, "blur": s * 0.6}),
            ]
        }
        "candy" => {
            // same build as `letter` (smooth bevel, lip / band / ink stack, deep extrusion),
            // in candy colors with an orange band and a glossy top half
            let c = def("#ff2fa8");
            vec![
                json!({"type": "color_overlay", "fit": true, "paint": {"linear": {"from": [0, 0], "to": [0, 1], "stops": [
                    [0.0, hx(c.brighten(0.6))], [0.4, hx(c.brighten(0.15))], [0.6, hx(c)], [1.0, hx(c.deepen(0.45))]]}}}),
                json!({"type": "emboss", "profile": "smooth", "size": s * 0.9, "depth": 0.8, "specular": 1.1, "shininess": 34, "highlight": "#ffffffb0", "shadow": "#00000060"}),
                json!({"type": "gloss", "opacity": 0.5, "inset": s * 0.5, "height": 0.45}),
                json!({"type": "outline_stack", "rings": [
                    {"color": "#fff0f8e0", "width": (s * 0.22).max(0.8), "inner": true},
                    {"color": "#ffb040", "bottom": "#ff5a10", "width": s * 0.7},
                    {"color": hx(c.deepen(0.95)), "width": s * 0.38}]}),
                json!({"type": "extrude", "dx": 0, "dy": s * 1.7, "color": "#6a0a7e", "far": "#26032e"}),
                json!({"type": "glow", "color": "#ffb04090", "radius": s * 0.45, "strength": 1.3}),
                json!({"type": "drop_shadow", "color": "#00000080", "dx": 0, "dy": s * 0.6, "blur": s * 0.6}),
            ]
        }
        "magic" => {
            let c = def("#9a4cff");
            vec![
                json!({"type": "form_light", "shadow": hx(c.deepen(0.8)), "light": hx(c.brighten(0.65)), "highlight": hx(c.brighten(0.92)), "occlusion": 0.35, "specular": 0.25, "shininess": 12}),
                // painter's temperature shift: peach lights, blue-violet shadows
                json!({"type": "color_overlay", "fit": true, "mode": "soft_light", "opacity": 0.75, "paint": {"radial": {"center": [0.32, 0.18], "radius": 1.05, "stops": [
                    [0.0, "#ffd2b4"], [0.45, hx(c.brighten(0.2))], [1.0, "#3a2aa8"]]}}}),
                json!({"type": "noise", "amount": 0.08, "scale": s * 1.6, "seed": 5}),
                json!({"type": "rim_light", "color": "#ffb0e8c0", "width": s * 1.2, "angle": 320, "softness": 0.85}),
                json!({"type": "rim_light", "color": hx(c.brighten(0.9).with_alpha(0.8)), "width": (s * 0.3).max(0.8), "angle": 120, "softness": 0.3}),
                json!({"type": "glow", "color": hx(c.brighten(0.4).with_alpha(0.6)), "radius": s * 2.0, "strength": 0.55}),
            ]
        }
        "enamel" => {
            let c = def("#d0203a");
            vec![
                json!({"type": "form_light", "shadow": hx(c.deepen(0.7)), "light": hx(c.brighten(0.5)), "occlusion": 0.6, "specular": 0.8, "shininess": 40}),
                json!({"type": "inner_shadow", "color": "#000000a0", "dx": 0, "dy": s * 0.4, "blur": s * 0.5}),
                json!({"type": "gloss", "opacity": 0.35, "inset": s * 0.4, "height": 0.4}),
            ]
        }
        other => {
            let names: Vec<&str> = STYLES.iter().map(|s| s.name).collect();
            return Err(format!("unknown style '{other}'. Styles: {}", names.join(", ")));
        }
    };
    v.into_iter().map(|e| serde_json::from_value::<Effect>(e).map_err(|e| e.to_string())).collect()
}

/// Sprite finishing (`post`) stack for a finish preset.
pub fn finish_effects(name: &str) -> Result<Vec<Effect>, String> {
    let bloom = match name {
        "premium" | "" => json!({"type": "bloom", "threshold": 0.8, "radius": 6, "strength": 0.45}),
        "warm" => json!({"type": "bloom", "threshold": 0.76, "radius": 7, "strength": 0.55, "tint": "#ffd27a"}),
        "magic" => json!({"type": "bloom", "threshold": 0.7, "radius": 9, "strength": 0.5, "tint": "#d9a6ff"}),
        other => {
            let names: Vec<&str> = FINISHES.iter().map(|s| s.name).collect();
            return Err(format!("unknown finish '{other}'. Finishes: {}", names.join(", ")));
        }
    };
    Ok(vec![
        fx(bloom),
        fx(json!({"type": "sharpen", "amount": 0.45, "radius": 1.0})),
        fx(json!({"type": "color_adjust", "saturation": 1.08, "contrast": 1.04})),
    ])
}
