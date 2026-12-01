//! Named, reusable materials. A material owns an item's fill color and expands into a lit
//! effect stack: fill ramp, bevel / volume, outline stack, specular, texture and contact shadow.
//! Every angle is authored for the default top-left light and follows the sprite's [`Light`].
//!
//! [`Light`]: crate::model::Light

use crate::model::{Color, Effect, MaterialRef};
use serde_json::{json, Value};

pub struct MaterialInfo {
    pub name: &'static str,
    pub about: &'static str,
    /// Default base color.
    pub color: &'static str,
}

pub const MATERIALS: &[MaterialInfo] = &[
    MaterialInfo { name: "gold", about: "satin slot gold: broad warm faces from orange-brown to lemon, chunky bevels, soft brushed grain, cream speculars, warm ink", color: "#f0b020" },
    MaterialInfo { name: "silver", about: "satin polished silver, blue-grey shadows, white crests", color: "#c8d0da" },
    MaterialInfo { name: "pink_gold", about: "pink / lavender gold", color: "#e8a0c0" },
    MaterialInfo { name: "bronze", about: "warm bronze with brown troughs", color: "#c08040" },
    MaterialInfo { name: "metal", about: "banded polished metal generated from `color` (any hue)", color: "#40c080" },
    MaterialInfo { name: "gem", about: "transparent stone: light through the body, far-side kicker, deep outline, glints (best on jewel / facet / diamond)", color: "#2a6bff" },
    MaterialInfo { name: "glass", about: "clear tinted glass: see-through middle (fresnel), dense refraction rim, bounce light, hard specular, gloss — put contents on a layer below", color: "#8fdcff" },
    MaterialInfo { name: "liquid", about: "potion liquid: depth gradient, swirling wisps, glitter, bright meniscus line on top — put it on a layer below a glass item", color: "#ff2a8a" },
    MaterialInfo { name: "energy", about: "emissive light: white-hot core, tight bright halo plus a wide soft glow, glitter — streaks, beams, magic wisps (no outline or shadow; on a clip layer above what it glows inside; normal blend keeps its color, screen/add make it whiter)", color: "#ff60c0" },
    MaterialInfo { name: "crystal", about: "magic crystal ball / orb: deep glassy body with a spiral nebula, starfield, refraction-dark rim, window highlight", color: "#7a2cff" },
    MaterialInfo { name: "jelly", about: "candy / jelly: saturated gradient body, glowing inner light, domed bevel, gloss band", color: "#ff2fa8" },
    MaterialInfo { name: "velvet", about: "velvet / cloth: soft rendered volume, edge sheen, fine fiber noise", color: "#b0122e" },
    MaterialInfo { name: "wood", about: "varnished wood: grain texture, rounded edges, soft specular", color: "#9a5a2c" },
    MaterialInfo { name: "stone", about: "carved stone: chiselled bevel, speckled texture, matte", color: "#8a8478" },
    MaterialInfo { name: "pearl", about: "pearl / porcelain: warm white, iridescent cool rim, crisp highlight", color: "#efe6ea" },
    MaterialInfo { name: "enamel", about: "glossy colored enamel inlay", color: "#d0203a" },
];

pub fn info(name: &str) -> Option<&'static MaterialInfo> {
    MATERIALS.iter().find(|m| m.name == name)
}

pub fn names() -> String {
    MATERIALS.iter().map(|m| m.name).collect::<Vec<_>>().join(", ")
}

/// Base color a material paints the item with.
pub fn base_color(m: &MaterialRef) -> Color {
    m.color.or_else(|| info(&m.name).and_then(|i| Color::parse(i.color))).unwrap_or(Color::WHITE)
}

fn hx(c: Color) -> String {
    c.to_hex()
}

/// The effect stack of a material for an item whose feature size is `s` px.
pub fn effects(m: &MaterialRef, s: f32) -> Result<Vec<Effect>, String> {
    let i = info(&m.name).ok_or_else(|| format!("unknown material '{}'. Materials: {}", m.name, names()))?;
    let s = m.size.unwrap_or(s).max(1.0);
    let c = base_color(m);
    let metal = |preset: &str| -> Value {
        if m.color.is_some() || preset.is_empty() {
            json!({"type": "metal", "color": hx(c), "bands": 3, "size": s * 1.2, "profile": "smooth", "specular": 1.3, "detail": 0.25})
        } else {
            json!({"type": "metal", "preset": preset, "size": s * 1.2, "profile": "smooth", "specular": 1.3, "detail": 0.25})
        }
    };
    // satin metal: broad reflections, a crisp lit edge bevel, faint brushed grain
    let satin = |preset: &str| -> Vec<Value> {
        let mut v = vec![if m.color.is_some() {
            json!({"type": "metal", "color": hx(c), "bands": 2, "size": s * 1.4, "profile": "smooth", "specular": 1.4, "detail": 0.3})
        } else {
            json!({"type": "metal", "preset": preset, "size": s * 1.4, "profile": "smooth", "specular": 1.4, "detail": 0.3})
        }];
        v.push(json!({"type": "emboss", "profile": "chisel", "size": (s * 0.35).max(1.0), "depth": 0.8, "specular": 0.6, "highlight": "#fffbe8b0", "shadow": "#40180060"}));
        v.push(json!({"type": "texture", "kind": "brushed", "scale": (s * 0.4).max(1.0), "angle": 25, "amount": 0.1, "color": hx(c.deepen(0.6))}));
        v
    };
    // (body effects, ink color, lip color, sparkle by default)
    let (mut v, ink, lip, glints): (Vec<Value>, Color, Color, bool) = match i.name {
        "gold" => (satin("satin_gold"), Color::parse("#3e1a02").unwrap(), Color::parse("#fff4b0c0").unwrap(), true),
        "silver" => (satin("satin_silver"), Color::parse("#1a202a").unwrap(), Color::parse("#ffffffc0").unwrap(), true),
        "pink_gold" => (vec![metal("pink_gold")], Color::parse("#3a0a30").unwrap(), Color::parse("#fff0f6b0").unwrap(), true),
        "bronze" => (vec![metal("bronze")], Color::parse("#2a1004").unwrap(), Color::parse("#ffe0b090").unwrap(), false),
        "metal" => (vec![metal("")], c.deepen(0.92), c.brighten(0.85).with_alpha(0.7), true),
        "gem" => (
            vec![
                json!({"type": "gemstone", "angle": 120, "glow": 1.1, "sparkles": 3}),
                json!({"type": "rim_light", "color": hx(c.brighten(0.75).with_alpha(0.85)), "width": s * 0.9, "angle": 300, "softness": 0.7}),
                json!({"type": "rim_light", "color": "#ffffffcc", "width": (s * 0.2).max(0.8), "angle": 120}),
            ],
            c.deepen(0.9),
            c.brighten(0.9).with_alpha(0.6),
            true,
        ),
        "glass" => (
            vec![
                json!({"type": "form_light", "shadow": hx(c.deepen(0.55)), "light": hx(c.brighten(0.6)), "highlight": "#ffffff", "occlusion": 0.3, "specular": 1.5, "shininess": 60, "amount": 0.85}),
                json!({"type": "inner_glow", "color": hx(c.deepen(0.75).with_alpha(0.85)), "radius": s * 1.4, "strength": 0.9}),
                json!({"type": "rim_light", "color": hx(c.brighten(0.85).with_alpha(0.9)), "width": s * 0.9, "angle": 300, "softness": 0.6}),
                // clear in the middle, dense at the rim: what makes it read as glass
                json!({"type": "fresnel", "center": 0.08, "width": s * 2.0}),
                json!({"type": "gloss", "opacity": 0.75, "inset": s * 0.45, "height": 0.38}),
            ],
            c.deepen(0.9),
            Color::parse("#ffffffc0").unwrap(),
            true,
        ),
        "liquid" => (
            vec![
                json!({"type": "color_overlay", "fit": true, "paint": {"linear": {"from": [0, 0], "to": [0, 1], "stops": [[0.0, hx(c.brighten(0.4))], [0.45, hx(c)], [1.0, hx(c.deepen(0.55))]]}}}),
                json!({"type": "nebula", "color": hx(c.brighten(0.8)), "core": "#ffffff", "arms": 1, "twist": 1.1, "scale": 0.9, "amount": 1.15, "seed": 3}),
                json!({"type": "glitter", "count": 22, "size": s * 1.1, "color": "#fff6ffe8", "seed": 5}),
                json!({"type": "inner_glow", "color": hx(c.deepen(0.7).with_alpha(0.7)), "radius": s * 1.2, "strength": 0.6}),
                // the meniscus: a bright line along the surface
                json!({"type": "rim_light", "color": hx(c.brighten(0.9)), "width": (s * 0.45).max(1.0), "angle": 90, "softness": 0.2, "strength": 1.6}),
            ],
            c.deepen(0.9),
            c.brighten(0.7).with_alpha(0.0),
            false,
        ),
        "energy" => (
            vec![
                // a thin white-hot line down the middle, the body stays saturated
                json!({"type": "core", "color": "#fff6fc", "width": s * 0.6, "strength": 0.92}),
                json!({"type": "glow", "color": hx(c), "radius": s * 1.0, "strength": 1.7}),
                json!({"type": "glow", "color": hx(c.with_alpha(0.8)), "radius": s * 3.2, "strength": 1.0}),
                json!({"type": "glitter", "count": 10, "size": s * 1.3, "color": "#ffffff", "seed": 9}),
            ],
            c,
            c.with_alpha(0.0),
            false,
        ),
        "crystal" => (
            vec![
                json!({"type": "form_light", "shadow": hx(c.deepen(0.9)), "light": hx(c.brighten(0.45)), "highlight": "#ffffff", "occlusion": 0.6, "specular": 0.2, "shininess": 20}),
                json!({"type": "nebula", "color": hx(c.brighten(0.7)), "core": "#ffd0ff", "arms": 2, "twist": 1.0, "scale": 1.0, "amount": 1.35, "seed": 7}),
                json!({"type": "glitter", "count": 36, "size": s * 0.9, "color": "#ffffffe8", "seed": 11}),
                json!({"type": "inner_glow", "color": hx(c.deepen(0.85).with_alpha(0.8)), "radius": s * 1.6, "strength": 0.8}),
                json!({"type": "rim_light", "color": hx(c.brighten(0.8).with_alpha(0.9)), "width": s * 0.9, "angle": 300, "softness": 0.6}),
                json!({"type": "gloss", "opacity": 0.7, "inset": s * 0.5, "height": 0.34}),
            ],
            c.deepen(0.92),
            c.brighten(0.8).with_alpha(0.6),
            true,
        ),
        "jelly" => (
            vec![
                json!({"type": "color_overlay", "fit": true, "paint": {"linear": {"from": [0, 0], "to": [0.25, 1], "stops": [[0.0, hx(c.brighten(0.45))], [0.55, hx(c)], [1.0, hx(c.deepen(0.5))]]}}}),
                json!({"type": "inner_glow", "color": hx(c.brighten(0.55).with_alpha(0.7)), "radius": s * 1.6, "strength": 0.5}),
                json!({"type": "emboss", "profile": "dome", "size": s * 2.2, "depth": 0.85, "specular": 1.1, "shininess": 26, "highlight": "#ffffffa0", "shadow": "#00000060"}),
                json!({"type": "gloss", "opacity": 0.6, "inset": s * 0.45, "height": 0.46}),
            ],
            c.deepen(0.9),
            c.brighten(0.7).with_alpha(0.8),
            false,
        ),
        "velvet" => (
            vec![
                json!({"type": "form_light", "shadow": hx(c.deepen(0.88)), "light": hx(c.brighten(0.5)), "highlight": hx(c.brighten(0.85)), "occlusion": 0.8, "specular": 0.3, "shininess": 9}),
                json!({"type": "rim_light", "color": hx(c.brighten(0.65).with_alpha(0.7)), "width": s * 1.2, "angle": 300, "softness": 0.85}),
                json!({"type": "noise", "amount": 0.1, "scale": 1.2}),
            ],
            c.deepen(0.95),
            c.brighten(0.5).with_alpha(0.4),
            false,
        ),
        "wood" => (
            vec![
                json!({"type": "texture", "kind": "wood", "scale": s * 0.7, "angle": 0, "amount": 0.55, "color": hx(c.deepen(0.85))}),
                json!({"type": "form_light", "shadow": hx(c.deepen(0.8)), "light": hx(c.brighten(0.4)), "occlusion": 0.6, "specular": 0.4, "shininess": 20, "amount": 0.8}),
                json!({"type": "emboss", "profile": "smooth", "size": s * 0.9, "depth": 0.8, "specular": 0.3, "highlight": "#ffe8c070", "shadow": "#2a100080"}),
            ],
            c.deepen(0.92),
            c.brighten(0.55).with_alpha(0.6),
            false,
        ),
        "stone" => (
            vec![
                json!({"type": "texture", "kind": "stone", "scale": s * 0.8, "amount": 0.45, "color": hx(c.deepen(0.8))}),
                json!({"type": "emboss", "profile": "chisel", "size": s * 1.1, "depth": 1.0, "specular": 0.15, "highlight": "#ffffff70", "shadow": "#00000090"}),
                json!({"type": "noise", "amount": 0.12, "scale": 1.0}),
            ],
            c.deepen(0.9),
            c.brighten(0.6).with_alpha(0.5),
            false,
        ),
        "pearl" => (
            vec![
                json!({"type": "form_light", "shadow": "#7a6672", "light": "#fffaf2", "highlight": "#ffffff", "occlusion": 0.45, "specular": 1.4, "shininess": 40}),
                json!({"type": "rim_light", "color": "#b8d0ffc0", "width": s * 0.6, "angle": 300, "softness": 0.7}),
            ],
            Color::parse("#3a2a2a").unwrap(),
            Color::parse("#ffffff80").unwrap(),
            false,
        ),
        _ => (
            // enamel
            vec![
                json!({"type": "form_light", "shadow": hx(c.deepen(0.7)), "light": hx(c.brighten(0.5)), "occlusion": 0.6, "specular": 0.9, "shininess": 40}),
                json!({"type": "gloss", "opacity": 0.4, "inset": s * 0.4, "height": 0.4}),
            ],
            c.deepen(0.9),
            c.brighten(0.7).with_alpha(0.6),
            false,
        ),
    };
    // light has no ink and casts no shadow
    let emissive = i.name == "energy";
    if m.outline && !emissive {
        // warm ink from the material's own darkest shade, heavier on the shadow side
        let ink = Color::from_f32([0, 1, 2, 3].map(|k| ink.f32()[k] * 0.7 + c.deepen(0.9).f32()[k] * 0.3));
        let mut rings = vec![];
        if lip.0[3] > 0 {
            rings.push(json!({"color": hx(lip), "width": (s * 0.14).max(0.6), "inner": true}));
        }
        rings.push(json!({"color": hx(ink), "width": (s * 0.26).max(1.0)}));
        v.push(json!({"type": "outline_stack", "rings": rings, "light": 0.5, "angle": 120}));
    }
    if m.sparkle.unwrap_or(glints) {
        v.push(json!({"type": "sparkle", "count": 2, "size": s * 2.4, "threshold": 0.88}));
    }
    if m.shadow && !emissive {
        v.push(json!({"type": "drop_shadow", "color": "#00000070", "dx": 0, "dy": s * 0.6, "blur": s * 0.7}));
    }
    v.into_iter().map(|e| serde_json::from_value::<Effect>(e).map_err(|e| e.to_string())).collect()
}
