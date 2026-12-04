#![recursion_limit = "512"]
//! OpenSpriteLab MCP server (JSON-RPC 2.0 over stdio).
//!
//! Every edit an agent makes goes through the same [`osl_core::ops`] API as the
//! editor, and is written to the live project file so the editor shows it live.

use base64::Engine;
use osl_core::ops::{History, Track};
use osl_core::*;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const GUIDE: &str = include_str!("guide.md");

pub struct Server {
    pub project: Project,
    pub history: History,
    pub path: Option<PathBuf>,
    last_mtime: Option<SystemTime>,
}

/// Optional `symmetry` argument (paint): a [`guides::Symmetry`] object, or None when absent / off.
fn symmetry_arg(a: &Value) -> R<Option<guides::Symmetry>> {
    match a.get("symmetry") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let s: guides::Symmetry = serde_json::from_value(v.clone()).map_err(|e| format!("symmetry: {e}"))?;
            Ok(s.is_on().then_some(s))
        }
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

type R<T> = Result<T, String>;

enum Out {
    Text(String),
    Json(Value),
    Image { png: Vec<u8>, note: String },
}

impl Server {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut s = Server { project: Project::new("Untitled"), history: History::default(), path, last_mtime: None };
        if let Some(p) = s.path.clone() {
            if p.exists() {
                if let Ok(pr) = osl_core::load(&p) {
                    s.project = pr;
                    s.last_mtime = mtime(&p);
                }
            } else {
                let _ = s.persist();
            }
        }
        s
    }

    fn persist(&mut self) -> R<()> {
        if let Some(p) = &self.path {
            osl_core::save(&self.project, p)?;
            self.last_mtime = mtime(p);
        }
        Ok(())
    }

    /// Pick up edits made in the editor since our last write.
    fn sync_from_disk(&mut self) {
        let Some(p) = self.path.clone() else { return };
        let m = mtime(&p);
        if m.is_some() && m != self.last_mtime {
            if let Ok(pr) = osl_core::load(&p) {
                if pr != self.project {
                    self.history.checkpoint(&self.project);
                    self.project = pr;
                }
                self.last_mtime = m;
            }
        }
    }

    pub fn tools() -> Value {
        let shape_desc = "Shape object with a \"type\": rect{w,h,radius?,chamfer?} | ellipse{rx,ry} | polygon{sides,radius,inner_radius?} | path{points:[[x,y]],closed?,smooth?} | stroke{points:[[x,y,pressure]],width,taper_start?,taper_end?} | bone{length,thickness,knob?} | chain{points,link_length,link_width,thickness,smooth?} | slash{length,width,count?,spacing?,curve?} | frame{w,h,thickness,chamfer?,ornaments?} | gem{radius,sides?,irregularity?,aspect?,seed?} | cloud{w,h,lumps?,seed?} | sparks{count,rx,ry,size,kind?:diamond|dot|shard,seed?} | text{text,size,weight?,spacing?} | flame{w,h,tongues?,seed?} (base at origin, grows up) | lightning{length,width,branches?,seed?} | burst{radius,inner_radius?,spikes?,seed?} | ring{radius,thickness,sweep?=360,start?} | beads{radius,size,count,sweep?=360,start?} (circle of round beads: beaded coin borders, pearl strings, rivet circles) | swirl{radius,width,arms?,turns?} | leaf{length,width,curve?,vein?} | svg{d (SVG path data: M L H V C S Q T A Z), center?=true, even_odd?, scale?} (draw ANY outline with curves) | icon{name,size} (bolt, moon, star, heart, trident, crown, sword, shield, bell, cherry, seven, apple, goblet, leaf, drop, coin, skull, eye, diamond, horseshoe, clover, spiral, flame, key, gem, rune) | facet{sides,radius,table?,contrast?,rotate?} (brilliant-cut gem face; rotate turns the outline but not the light) | jewel{cut: round|oval|cushion|marquise|pear|heart|trillion|emerald, w, h?, table?=0.52, contrast?=1, fire?=0.5, seed?, mains?=8} (S-grade cut gemstone seen from the front: table, star, kite and upper-girdle facets, the pavilion reflected through the table (arrows, bow-tie), spectral fire; shaded from the fill color — put the `gem` style on it; mains 6 = fewer, bigger, bolder facets that still read at 64 px) | badge{sides,radius,thickness,corner?,ornaments?} (symbol frame) | diamond{width,seed?} (brilliant cut) | cushion{w,h,trim?,tassels?} (velvet pillow) | glint{size,rays?} | coin{radius,tilt?,thickness?} (self-lit coins; piles stay distinct) | scroll{w,h,curl?=1.5,mirror?=true,style?:clasp|corner|flourish,leaves?=2,spread?=0,weight?=1} (gold scrollwork/filigree: spiral volutes + leaf lobes; origin = top-center attachment point; put a metal effect on its layer) | box3{w,h,depth?=24,lid?:none|flat|dome,lid_h?,planks?,part?:body|bands,bands?:[x fractions],band_w?} (box in 3/4 view: front face centered on the origin, side face receding up-right by depth×(0.62,-0.5), flat or barrel-vault lid; faces pre-shaded; with planks every plank is its own tone with dark gaps, a light catch line and grain, and the dome vault is shaded band by band ; part bands = metal straps at the given x fractions of w that run down the front and curve over the vault band by band, plus a rim band on the lid seam and an arched band round the end cap (same spec as the body, gold material) — chests, crates, blocks, heel caps) | streak{w,h,turns?=2,width?,seed?} (glowing S-swirl ribbon, tapered ends: potion swirls, magic trails — give it the energy material on a clip layer with blend screen) | cylinder{rx,ry,h,ridges?,taper?=1,open?} (cylinder from slightly above: top ellipse at y=-h/2; rotate -90 for a coin seen at an angle with a thick reeded edge on the right; also cork, pedestal, collar; taper = bottom radius / top radius: <1 cup or bowl, >1 flared foot; open = no top face, the body's top edge follows the front rim, so an orb or gem on a layer below sits inside the cup) | flask{r,squash?=0.86,neck_w?,neck_h?,lip?,wall?,level?=0.62,part?:glass|lip|liquid|surface|cork|shine} (round potion flask, origin = bulb center: neck flows into the bulb through a fillet; repeat the same spec per part — liquid (layer under the glass, liquid material), surface (top ellipse of the liquid: lighter disc + bright meniscus), glass (glass material), lip (thick rim), cork (seated in the neck, wood material), shine (window reflection: white ~70% fill on a layer above the glass)) | crown{w,h,points?=3,tips?,band?,curve?=0.08,dip?=0.55,part?:all|body|band|tips} (royal crown emblem: triangular points with slightly concave flanks and V valleys, ball tips, curved band; give each part its own item for separate emboss — coin stamps, badges) | curl{h,bend?=0.25,wave?=1,curl?,start_curl?,width?,taper?=0.55,ball_start?,ball_end?} (curled scroll / bracket ribbon running down h, bowed by bend×h (wave 1 = C, 2 = S), spiral volutes of curl turns at either end, ball knobs — stand legs, brackets, handles, filigree) | image{path,w,h}. Coordinates are local to the item's transform (shapes are centered on 0,0). Items can carry their own `effects` (same objects as layer effects), applied to that item alone before it joins the layer.";
        let style_desc = "Style: {fill: \"#rrggbb[aa]\" | {linear:{from:[x,y],to:[x,y],stops:[[0,\"#c\"],[1,\"#c\"]]}} | {radial:{center:[x,y],radius,stops}} | null, stroke: {color,width} | null (outside ink outline), wobble: px of hand-drawn jitter (0 = clean, 1-3 = hand-inked), seed, opacity, details: bool (generator shading), texture: \"\"|pencil|chalk|charcoal|soft|marker|watercolor (traditional media look), erase: bool (cut a hole in the layer)}. Omit style to get the shape's art-directed default look; a given style is merged onto it, but the ink outline is only kept if you pass \"stroke\".";
        let effect_desc = "Effect objects with \"type\": outline{color,width} | glow{color,radius,strength?} | inner_glow{color,radius,strength?} | drop_shadow{color,dx,dy,blur?} | bevel{size,angle?=120,strength?,highlight?,shadow?} | color_overlay{paint,mode?:normal|multiply|screen|overlay|add|soft_light,opacity?,fit?} (paint in sprite coords; fit=true → 0..1 across the layer's visible bounds) | noise{amount,scale?,seed?} | hatch{color?,spacing?,angle?,coverage?} | color_adjust{hue?,saturation?,brightness?,contrast?} | cel_shade{shadow?,highlight?,angle?,amount?,softness?} (toon shading) | rim_light{color,width,angle?,softness? 0..1,strength?} (angle opposite the key light = colored kicker on the shadow side; softness fades it into the form) | outline_stack{rings:[{color,width,inner?,bottom?}],light?=0,angle?=120} (several outlines in one pass, listed from the silhouette outward: e.g. light inner line (inner:true), saturated band, dark ink; `bottom` = vertical gradient; `light` 0..1 makes the outer rings thin on the lit side and heavy on the shadow side) | nebula{color?,core?,arms?=2,twist?=1,scale?=1,amount?=1,seed?} (spiral galaxy / swirling wisps added as light inside the form: crystal balls, potions, magic; arms 0 = loose wisps) | core{color?,width?=3,strength?=1} (white-hot middle of a form: beams, streaks, lightning) | glitter{count?=12,size?=6,color?,seed?} (scattered tiny stars and dots inside the form) | extrude{dx?,dy?=6,color,far?} (solid 3D block depth behind the form, for title letters and chunky badges) | sparkle{count?=4,size?=14,color?,threshold?=0.78,seed?} (4-ray star glints on the hottest highlights) | fresnel{center?=0.25,width?=16} (see-through middle, dense rim: glass, bubbles, ice) | gradient_map{stops} (recolor by brightness: draw grays, map to fire) | emboss{size, profile?: chisel|smooth|dome|ridge, depth?, angle?, elevation?, highlight?, shadow?, specular?, shininess?, inset?} (rendered 3D bevel with specular; inset engraves) | relief{size, depth?, angle?, elevation?, highlight?, shadow?, specular?=0.8, width?, wall?, blur?, soft?} (stamped relief raised off a metal field — coin crowns, medal portraits, embossed logos: lit rounded bevel + a tight dark side wall and a soft shadow cast away from the light; set_light turns it all) | inner_shadow{color,dx?,dy?,blur?} | form_light{shadow?,light?,highlight?,angle?,elevation?,size?,occlusion?,specular?,amount?} (smooth rendered volume) | gemstone{angle?,glow?,sparkles?,seed?} (light through a transparent stone) | bloom{threshold?,radius?,strength?,tint?} | texture{kind: wood|stone|fabric|leather|brushed, scale?, angle?, amount?, color?} | sharpen{amount?,radius?} | metal{preset: gold|slot_gold|pale_gold|silver|polished_silver|bronze|copper|steel|rose_gold|pink_gold|obsidian, color? + bands? (generate a banded ramp from any color), profile?: chisel|smooth|dome|ridge, size?, specular?, angle?, ramp?, detail?} (polished metal reflections) | gloss{opacity?,inset?,height?} (glassy top highlight) | blur{radius} | pixelate{size,colors?}. Applied in order.";
        let transform = json!({"type":"object","description":"{x,y,rotation (deg, clockwise),scale_x,scale_y}. You can also pass x, y, rotation, scale at the top level.","properties":{"x":{"type":"number"},"y":{"type":"number"},"rotation":{"type":"number"},"scale_x":{"type":"number"},"scale_y":{"type":"number"}}});
        json!([
            {"name":"get_guide","description":"Read this first: how OpenSpriteLab works, every shape/effect/recipe, and a good workflow for drawing game sprites.","inputSchema":{"type":"object","properties":{}}},
            {"name":"new_project","description":"Start a fresh project (replaces the open one; undo restores it).","inputSchema":{"type":"object","properties":{"name":{"type":"string"},"path":{"type":"string","description":"Optional .osl path to save to (default: the live file the editor watches)"}}}},
            {"name":"open_project","description":"Open a .osl project file.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}},
            {"name":"save_project","description":"Save the project (to `path`, or its current file). Later edits auto-save there.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}}}},
            {"name":"get_project","description":"Compact tree: sprites → layers (with effect names) → items (id, type, position).","inputSchema":{"type":"object","properties":{}}},
            {"name":"get_node","description":"Full JSON of a sprite, layer or item, including every parameter you can patch. Brush stroke point lists are summarized unless full=true.","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"full":{"type":"boolean"}},"required":["id"]}},
            {"name":"add_sprite","description":"Add a sprite canvas (one game asset / one animation frame). Transparent by default.","inputSchema":{"type":"object","properties":{"name":{"type":"string"},"width":{"type":"integer"},"height":{"type":"integer"},"background":{"type":"string","description":"Hex color; omit for transparent"},"pivot":{"type":"array","items":{"type":"number"},"description":"[x,y] px, exported to the atlas"},"tags":{"type":"array","items":{"type":"string"}}},"required":["name","width","height"]}},
            {"name":"add_layer","description":format!("Add a layer on top of a sprite (or directly `above` / `below` a given layer id). clip=true makes it a clipping mask (only paints inside the layer below: shading, patterns, highlights). {effect_desc}"),"inputSchema":{"type":"object","properties":{"sprite":{"type":"string"},"name":{"type":"string"},"clip":{"type":"boolean"},"above":{"type":"string"},"below":{"type":"string"},"blend":{"type":"string","enum":["normal","multiply","screen","overlay","add","darken","lighten","color_dodge"]},"opacity":{"type":"number"},"effects":{"type":"array","items":{"type":"object"}}},"required":["sprite"]}},
            {"name":"add_shape","description":format!("Add a parametric shape to a layer (or to a sprite's top layer). {shape_desc} {style_desc} Optional `effects`: an effect stack for this item alone. Optional `material`: \"gold\" or {{name, color?, size?, outline?, shadow?, sparkle?}} ({}) — owns the fill and lights the item.", osl_core::materials::names()),"inputSchema":{"type":"object","properties":{"target":{"type":"string","description":"layer id (or sprite id → top layer)"},"name":{"type":"string"},"shape":{"type":"object"},"style":{"type":"object"},"effects":{"type":"array","items":{"type":"object"}},"material":{},"clip":{"description":"only show inside this region: {rect:[x,y,w,h]} | {ellipse:[cx,cy,rx,ry]} | {polygon:[[x,y],...]} | {polygons:[...]}"},"transform":transform,"x":{"type":"number"},"y":{"type":"number"},"rotation":{"type":"number"},"scale":{"type":"number"}},"required":["target","shape"]}},
            {"name":"add_shapes","description":"Batch version of add_shape: `items` is an array of {name?, shape, style?, effects?, material?, transform? | x,y,rotation,scale}. Returns the new ids in order.","inputSchema":{"type":"object","properties":{"target":{"type":"string"},"items":{"type":"array","items":{"type":"object"}}},"required":["target","items"]}},
            {"name":"draw_stroke","description":"Hand-drawn brush stroke in sprite coordinates, like a pen on a tablet. points: [[x,y,pressure 0..1], ...] (pressure optional). Smooth, tapered, variable width ink.","inputSchema":{"type":"object","properties":{"target":{"type":"string"},"points":{"type":"array","items":{"type":"array","items":{"type":"number"}}},"width":{"type":"number"},"color":{"type":"string"},"taper_start":{"type":"number"},"taper_end":{"type":"number"},"outline":{"type":"object","description":"optional {color,width} ink around the stroke"},"texture":{"type":"string","enum":["","pencil","chalk","charcoal","soft","marker","watercolor"]},"erase":{"type":"boolean","description":"eraser stroke"},"opacity":{"type":"number"},"wobble":{"type":"number"},"name":{"type":"string"}},"required":["target","points","width"]}},
            {"name":"paint","description":format!("Paint like a human with a raster brush: strokes are [[x,y,pressure?],...] in sprite px. Dabs have pressure, texture and WET paint that mixes with what's already on the layer; modes smudge, blend, glaze (multiply), light, glow, erase. brush = preset name ({}) or {{preset, size, hardness, opacity, flow, spacing, texture, wet, mode, color_jitter, taper, roundness, follow, ...}}. humanize (default 1) adds a natural pressure curve, taper and slight wobble; stabilize (0..1) smooths shaky points like a paint app's stabilizer. symmetry {{mode: mirror|mirror_both|radial, segments, center}} repeats every stroke like a symmetry ruler. For many colors/brushes in one call pass batch: [{{color, brush, strokes, humanize?, name?}}, ...] (top-level color/brush/humanize are defaults). Typical: block in with gouache/oil, model with oil strokes following the form, blend with 'blender', accent with small hard highlights. Paint on a clip layer above a base shape to stay inside it.", osl_core::paint::PRESETS),"inputSchema":{"type":"object","properties":{"target":{"type":"string","description":"layer id (or sprite → top layer)"},"color":{"type":"string"},"brush":{},"strokes":{"type":"array","items":{"type":"array","items":{"type":"array","items":{"type":"number"}}}},"humanize":{"type":"number","description":"0 = exact, 1 = natural (default), 2 = loose"},"stabilize":{"type":"number","description":"0 (off, default) .. 1: smooths shaky or noisy points like a paint app's stabilizer (lazy rope ~ brush size); the stroke still ends at its last point"},"clip":{"description":"keep the paint inside this region (same format as mask regions)"},"name":{"type":"string"},"symmetry":{"type":"object","description":"symmetry ruler: every stroke is repeated mirrored / rotated around center. {mode: off|mirror|mirror_both|radial, segments?: 2..32 (radial, default 6), mirror?: bool (radial: also mirror inside each segment = kaleidoscope), center?: [x,y] (default = sprite middle), angle?: axis rotation in degrees (0 = vertical mirror axis)}","properties":{"mode":{"type":"string","enum":["off","mirror","mirror_both","radial"]},"segments":{"type":"integer"},"mirror":{"type":"boolean"},"center":{"type":"array","items":{"type":"number"}},"angle":{"type":"number"}}},"batch":{"type":"array","items":{"type":"object"}}},"required":["target"]}},
            {"name":"paint_form","description":"Paint a form like an artist: reads the silhouette of `mask` (a layer or item), works out its volume and the light, then paints strokes that follow the form in passes — shadow mass, core shadow, reflected light, light planes, blending, highlights. First lays a smooth rendered value base (form_light) on the mask layer, then strokes on `target` (default: a new clipping layer above the mask, so paint stays inside). Use it on any base shape (svg, path, ellipse...) filled with the midtone, then refine with `paint`. Params: shadow, light, highlight, reflect (colors), angle (120 = light from top-left), elevation, brush (oil|gouache|watercolor|chalk|soft), size (px, 0 = auto), density, length, direction (contour|cross|loose), blend (0..1), shadow_amount (0..1), seed.","inputSchema":{"type":"object","properties":{"mask":{"type":"string"},"target":{"type":"string"},"shadow":{"type":"string"},"light":{"type":"string"},"highlight":{"type":"string"},"reflect":{"type":"string"},"angle":{"type":"number"},"elevation":{"type":"number"},"brush":{"type":"string"},"size":{"type":"number"},"density":{"type":"number"},"length":{"type":"number"},"direction":{"type":"string","enum":["contour","cross","loose"]},"blend":{"type":"number"},"shadow_amount":{"type":"number"},"seed":{"type":"integer"},"base":{"type":"boolean","description":"smooth rendered value base under the strokes (default true)"},"stroke_opacity":{"type":"number","description":"0..1, default 0.55"}},"required":["mask"]}},
            {"name":"fill","description":"Paint-bucket fill, like Clip Studio's: floods the region around (x, y) and adds it as an editable vector item (an even-odd svg path traced from the region) on `target`. The fill goes under line art on the same layer (directly above whatever filled shape is under the point). refer: \"layer\" (default: the target layer's own pixels), \"all\" (everything visible) or a layer id (line art on its own layer, colour on another). tolerance 0..1 (0.1): colour difference that still counts as inside. gap px (0): close gaps in the lines up to this wide. expand px (1): grow (or, negative, shrink) the fill so it tucks under the lines' soft edge. leftovers px² (12): also fill small specks the flood skipped. color: hex, or `paint` = any fill paint (gradient object). Returns {id, area, contours, bounds}.","inputSchema":{"type":"object","properties":{"target":{"type":"string","description":"layer id to add the fill to (or sprite id → top layer)"},"x":{"type":"number"},"y":{"type":"number"},"color":{"type":"string"},"paint":{"description":"fill paint: hex or {linear|radial} gradient (overrides color)"},"tolerance":{"type":"number"},"gap":{"type":"number"},"refer":{"type":"string","description":"layer | all | <layer id>"},"expand":{"type":"number"},"leftovers":{"type":"number"},"scale":{"type":"number","description":"trace resolution (default auto, ~512 px)"},"name":{"type":"string"}},"required":["target","x","y"]}},
            {"name":"gradient","description":"Gradient tool: drag from `from` to `to` (sprite px). kind linear (default) or radial (centred on `from`, radius to `to`). colors: 2+ hex colours spread evenly (one colour = colour → transparent), or stops [[offset 0..1, hex], ...]. target = item: becomes that item's fill. target = layer: a new clipping layer right above it with a full-canvas gradient rect (only shows where the layer has pixels: shading over a fill). target = sprite: a new top layer. Returns {id} of the item carrying the gradient; edit it later with update_node style.fill.","inputSchema":{"type":"object","properties":{"target":{"type":"string"},"kind":{"type":"string","enum":["linear","radial"]},"from":{"type":"array","items":{"type":"number"}},"to":{"type":"array","items":{"type":"number"}},"colors":{"type":"array","items":{"type":"string"}},"stops":{"type":"array","items":{"type":"array"}},"opacity":{"type":"number","description":"item opacity (default 1)"},"blend":{"type":"string","description":"blend mode of the new layer (layer/sprite targets)"}},"required":["target","from","to"]}},
            {"name":"update_node","description":"Change any parameter of a sprite, layer or item with a JSON merge patch, e.g. {\"transform\":{\"rotation\":30}}, {\"shape\":{\"count\":4}}, {\"style\":{\"fill\":\"#ff0\",\"wobble\":2}}, {\"opacity\":0.5,\"blend\":\"add\"}. null clears an optional value (\"stroke\": null). Arrays replace.","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"patch":{"type":"object"}},"required":["id","patch"]}},
            {"name":"mask","description":"Non-destructive layer mask: hide or reveal parts of a layer without touching its items (applied before the layer's effects, so outlines follow the cut). action: hide | reveal (need `region`), new (start: visible|hidden), invert, enable, disable, clear, remove. region: {rect: [x,y,w,h]} | {ellipse: [cx,cy,rx,ry]} | {polygon: [[x,y],...]} | {polygons: [...]} (even-odd, sprite px). feather: soft edge px. To keep paint inside an area instead, give `clip` (same region format) to add_shape or paint.","inputSchema":{"type":"object","properties":{"layer":{"type":"string"},"action":{"type":"string","enum":["hide","reveal","new","invert","enable","disable","clear","remove"]},"region":{},"feather":{"type":"number"},"start":{"type":"string","enum":["visible","hidden"]}},"required":["layer"]}},
            {"name":"set_effects","description":format!("Replace a layer's effect stack. {effect_desc}"),"inputSchema":{"type":"object","properties":{"layer":{"type":"string"},"effects":{"type":"array","items":{"type":"object"}}},"required":["layer","effects"]}},
            {"name":"apply_style","description":format!("Premium one-call look: set an art-directed effect stack on a layer or item (`target`), tuned for polished slot / casual-game art. Styles: {}. `color` tints it, `size` is the feature size in px (bevel, outline weight; default 6, ~2.5% of the sprite). mode: replace (default) or append. On a sprite target, `finish` sets the post stack instead: {}. Everything stays editable afterwards.", osl_core::styles::STYLES.iter().map(|s| format!("{} ({})", s.name, s.about)).collect::<Vec<_>>().join("; "), osl_core::styles::FINISHES.iter().map(|s| format!("{} ({})", s.name, s.about)).collect::<Vec<_>>().join("; ")),"inputSchema":{"type":"object","properties":{"target":{"type":"string","description":"layer or item id (or sprite id with `finish`)"},"style":{"type":"string","enum": osl_core::styles::STYLES.iter().map(|s| s.name).collect::<Vec<_>>()},"color":{"type":"string"},"size":{"type":"number"},"mode":{"type":"string","enum":["replace","append"]},"finish":{"type":"string","enum": osl_core::styles::FINISHES.iter().map(|s| s.name).collect::<Vec<_>>()}},"required":["target"]}},
            {"name":"set_material","description":format!("Give an item (or every item of a layer) a named material that owns its fill and lights it: ramp, bevel/volume, outline stack (light lip + dark ink), specular, texture, contact shadow — consistent with the sprite's light. Materials: {}. Overrides: color (tint), size (feature px, default ≈7% of the item), outline, shadow, sparkle (bools). material \"none\" removes it. Item `effects` still apply after the material's.", osl_core::materials::MATERIALS.iter().map(|m| format!("{} ({})", m.name, m.about)).collect::<Vec<_>>().join("; ")),"inputSchema":{"type":"object","properties":{"target":{"type":"string","description":"item or layer id"},"material":{"type":"string","enum": osl_core::materials::MATERIALS.iter().map(|m| m.name).chain(["none"]).collect::<Vec<_>>()},"color":{"type":"string"},"size":{"type":"number"},"outline":{"type":"boolean"},"shadow":{"type":"boolean"},"sparkle":{"type":"boolean"}},"required":["target","material"]}},
            {"name":"set_light","description":"Set the sprite's key light: every bevel, emboss, form light, metal, gem, rim light and cast shadow (layer, item, material and post effects) re-aims at it, so the whole sprite stays consistently lit. angle in degrees the light comes FROM (0 right, 90 top, 120 top-left = how effects are authored), elevation optional (degrees, for rendered bevels). clear=true removes it.","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"},"angle":{"type":"number"},"elevation":{"type":"number"},"clear":{"type":"boolean"}},"required":["sprite"]}},
            {"name":"critique_sprite","description":"Art-direct yourself: renders the sprite full size and at 64 px (on dark and light backgrounds) and scores it 0-100 from weighted sub-scores (`parts`): values (range + hierarchy), speculars (present, 1–10 confident hot spots, on the side facing the sprite's light), darks + outline consistency, focal point (contrast and hue contrast concentrated, not spread evenly), silhouette distinctiveness (IoU against a plain circle / rect / diamond / triangle / U), 64 px read on dark and light backgrounds, 64 px detail vs full size, edges + canvas use, color harmony. Flat clip-art lands around 50–70, premium symbols 80–92; 100 is rare. Every issue has a fix naming the tool and the item/layer to change. Loop: critique → fix the named items → critique, until ≥ 85 or only deliberate trade-offs remain (e.g. coins are circles).","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"}},"required":["sprite"]}},
            {"name":"delete_node","description":"Delete a sprite, layer or item.","inputSchema":{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}},
            {"name":"reorder_node","description":"Move a node among its siblings (index 0 = bottom). Items can move to another layer with `parent`.","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"index":{"type":"integer"},"parent":{"type":"string"}},"required":["id"]}},
            {"name":"duplicate_node","description":"Duplicate a sprite, layer or item (items offset by dx, dy).","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"dx":{"type":"number"},"dy":{"type":"number"}},"required":["id"]}},
            {"name":"apply_recipe","description":format!("Build a complete sprite in one call, from ordinary editable layers/shapes/effects. Recipes: {}. Creates a new sprite unless `sprite` is given.", osl_core::recipes::RECIPES.iter().map(|r| format!("{} ({}; params: {})", r.name, r.about, r.params)).collect::<Vec<_>>().join("; ")),"inputSchema":{"type":"object","properties":{"recipe":{"type":"string","enum": osl_core::recipes::RECIPES.iter().map(|r| r.name).collect::<Vec<_>>()},"sprite":{"type":"string"},"params":{"type":"object"}},"required":["recipe"]}},
            {"name":"make_frames","description":"Turn a sprite into an animation: `count` copies named <name>_01.. . boil=true redraws the hand-drawn lines each frame (lively line boil). tracks animate any numeric field of nodes inside the sprite: [{node:\"item_3\", field:\"transform.rotation\", from:0, to:90}, {node:\"layer_2\", field:\"opacity\", from:1, to:0}]. ease: linear|in|out|in_out|back_out. The atlas groups frames into animations.","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"},"count":{"type":"integer"},"boil":{"type":"boolean"},"tracks":{"type":"array","items":{"type":"object"}},"ease":{"type":"string"}},"required":["sprite","count"]}},
            {"name":"get_animations","description":"List the frame-by-frame animations: every set of sprites named <base>_NN, in playback order, with each frame's id, name and hold (timeline frames it stays on screen), plus fps and loop mode.","inputSchema":{"type":"object","properties":{}}},
            {"name":"add_frame","description":"Add a frame to an animation (`animation` = base name, e.g. \"walk\" for walk_01, walk_02…). Blank by default (one empty layer, the size of the first frame or width/height); copy_of = a sprite id duplicates that drawing (the usual way: copy the previous frame, then change the pose). at = 0-based position (default: after copy_of if it is a frame of this animation, else at the end). Frames are renamed so numbers follow the order. To turn a single sprite into an animation, pass its id as copy_of with a new base name, or rename it <base>_01.","inputSchema":{"type":"object","properties":{"animation":{"type":"string"},"copy_of":{"type":"string"},"at":{"type":"integer"},"width":{"type":"integer"},"height":{"type":"integer"},"count":{"type":"integer","description":"add this many (default 1); copies chain, each from the previous new frame"}},"required":["animation"]}},
            {"name":"set_animation","description":"Change an animation's timing and order: fps, loop (loop | ping_pong | once), holds ({sprite_id: n} = show that frame for n timeline frames, 1 = normal), order (all or some frame ids in the new order; frames are renamed <base>_01.. to match), move ({from, to} 0-based).","inputSchema":{"type":"object","properties":{"animation":{"type":"string"},"fps":{"type":"number"},"loop":{"type":"string","enum":["loop","ping_pong","once"]},"holds":{"type":"object"},"order":{"type":"array","items":{"type":"string"}},"move":{"type":"object","properties":{"from":{"type":"integer"},"to":{"type":"integer"}}}},"required":["animation"]}},
            {"name":"delete_frame","description":"Delete an animation frame (sprite id) and renumber the remaining frames.","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"}},"required":["sprite"]}},
            {"name":"export_animation","description":"Export an animation as an animated GIF (.gif) or APNG (.png, full alpha), by the path's extension. Respects fps, loop mode and per-frame holds. GIF transparency is 1-bit: pass background (hex) for soft glows/edges. fps / loop override the stored settings for this export only.","inputSchema":{"type":"object","properties":{"animation":{"type":"string"},"path":{"type":"string"},"scale":{"type":"number"},"background":{"type":"string"},"fps":{"type":"number"},"loop":{"type":"string","enum":["loop","ping_pong","once"]}},"required":["animation","path"]}},
            {"name":"render","description":"Render a sprite and look at it (PNG, transparency shown as a checkerboard). Always check your work with this. grid=true overlays a labelled coordinate grid in sprite pixels; highlight=[item ids] draws their bounding boxes (and returns the bounds) so you can position precisely.","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"},"scale":{"type":"number","description":"default fits ~512px"},"checker":{"type":"boolean"},"grid":{"type":"boolean"},"highlight":{"type":"array","items":{"type":"string"}}},"required":["sprite"]}},
            {"name":"render_sheet","description":"Render several sprites (default: all) side by side, to review a set or an animation.","inputSchema":{"type":"object","properties":{"sprites":{"type":"array","items":{"type":"string"}},"cell":{"type":"integer","description":"cell size px, default 160"}}}},
            {"name":"export_png","description":"Export a sprite as a transparent PNG.","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"},"path":{"type":"string"},"scale":{"type":"number"}},"required":["sprite","path"]}},
            {"name":"export_atlas","description":"Pack sprites into a texture atlas PNG + TexturePacker-style JSON (Phaser, PixiJS, Godot, Unity importers; frames named <anim>_NN become `animations`).","inputSchema":{"type":"object","properties":{"path":{"type":"string","description":"PNG path; the .json is written next to it"},"sprites":{"type":"array","items":{"type":"string"}},"scale":{"type":"number"},"padding":{"type":"integer"},"trim":{"type":"boolean"},"power_of_two":{"type":"boolean"},"extrude":{"type":"integer"}},"required":["path"]}},
            {"name":"import_image","description":"Place a PNG (reference, texture, or art from another tool) as an item. clean: true removes a flat, gradient or checkerboard background first (use it for AI-generated art).","inputSchema":{"type":"object","properties":{"target":{"type":"string"},"path":{"type":"string"},"x":{"type":"number"},"y":{"type":"number"},"width":{"type":"number"},"height":{"type":"number"},"clean":{"type":"boolean"}},"required":["target","path"]}},
            {"name":"clean_image","description":"Remove the background of an image item (or a PNG file): finds the background colour(s) from the border (flat colour, gradient or a baked-in transparency checkerboard), makes it transparent with soft halo-free edges, drops stray specks and crops to the art. Writes <name>.clean.png next to the original (kept) and points the item at it, keeping the art in place. Render afterwards to check; raise tolerance if background is left, lower it if the art gets eaten.","inputSchema":{"type":"object","properties":{"item":{"type":"string","description":"image item id"},"path":{"type":"string","description":"or a PNG file to clean"},"tolerance":{"type":"number","description":"0..1 colour distance counted as background (default 0.1)"},"softness":{"type":"number","description":"edge fade width (default 0.08)"},"mode":{"type":"string","enum":["edges","everywhere"],"description":"edges (default): only background touching the border; everywhere: also enclosed holes"},"trim":{"type":"boolean","description":"crop to the art (default true)"},"force":{"type":"boolean","description":"clean even if the border is already transparent"}}}},
            {"name":"resize_sprite","description":"Change a sprite's canvas size. scale_content=true (default) scales the whole design with it (item positions/sizes, ink, effect radii): use it for @2x/@0.5x exports or to fit a target size.","inputSchema":{"type":"object","properties":{"sprite":{"type":"string"},"width":{"type":"integer"},"height":{"type":"integer"},"scale_content":{"type":"boolean"}},"required":["sprite","width","height"]}},
            {"name":"group_layers","description":"Put layers (all in one sprite) into a new layer group (folder). The layers gather next to the topmost of them. Hiding, locking or fading the group applies to all its layers. Returns the group id.","inputSchema":{"type":"object","properties":{"layers":{"type":"array","items":{"type":"string"}},"name":{"type":"string"}},"required":["layers"]}},
            {"name":"update_group","description":"Change a layer group: name, visible, locked, opacity (multiplies its layers'), collapsed. Or ungroup=true to dissolve it (layers stay), delete=true to delete it with its layers. Add or remove a single layer with update_node on the layer: {\"group\": \"<group id>\"} or {\"group\": null}.","inputSchema":{"type":"object","properties":{"group":{"type":"string"},"name":{"type":"string"},"visible":{"type":"boolean"},"locked":{"type":"boolean"},"opacity":{"type":"number"},"collapsed":{"type":"boolean"},"ungroup":{"type":"boolean"},"delete":{"type":"boolean"}},"required":["group"]}},
            {"name":"undo","description":"Undo the last change.","inputSchema":{"type":"object","properties":{}}},
            {"name":"redo","description":"Redo.","inputSchema":{"type":"object","properties":{}}}
        ])
    }

    fn mutating(name: &str) -> bool {
        !matches!(name, "get_guide" | "get_project" | "get_node" | "render" | "render_sheet" | "critique_sprite" | "export_png" | "export_atlas" | "get_animations" | "export_animation" | "save_project" | "open_project" | "undo" | "redo")
    }

    fn call(&mut self, name: &str, a: &Value) -> R<Out> {
        self.sync_from_disk();
        if Self::mutating(name) {
            self.history.checkpoint(&self.project);
        }
        // a bug in one tool must never take the server (and the agent's session) down
        let out = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.dispatch(name, a))) {
            Ok(r) => r,
            Err(e) => {
                let msg = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown".into());
                Err(format!("internal error in '{name}' (the change was rolled back): {msg}"))
            }
        };
        if out.is_err() && Self::mutating(name) {
            // roll back partial edits
            self.history.undo(&mut self.project);
        } else if Self::mutating(name) || matches!(name, "undo" | "redo" | "open_project") {
            self.persist()?;
        }
        out
    }

    fn dispatch(&mut self, name: &str, a: &Value) -> R<Out> {
        let p = &mut self.project;
        let st = |k: &str| a.get(k).and_then(|v| v.as_str());
        let req = |k: &str| a.get(k).and_then(|v| v.as_str()).ok_or_else(|| format!("missing '{k}'"));
        let num = |k: &str| a.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        match name {
            "get_guide" => Ok(Out::Text(GUIDE.to_string())),
            "new_project" => {
                *p = Project::new(st("name").unwrap_or("Untitled"));
                if let Some(path) = st("path") {
                    self.path = Some(PathBuf::from(path));
                }
                Ok(Out::Text(format!("New project. Saving to {}", self.path.as_ref().map(|p| p.display().to_string()).unwrap_or("(memory)".into()))))
            }
            "open_project" => {
                let path = PathBuf::from(req("path")?);
                let pr = osl_core::load(&path)?;
                self.history.checkpoint(&self.project);
                self.project = pr;
                self.path = Some(path);
                Ok(Out::Json(self.project.summary()))
            }
            "save_project" => {
                if let Some(path) = st("path") {
                    self.path = Some(PathBuf::from(path));
                }
                self.persist()?;
                Ok(Out::Text(format!("Saved {}", self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default())))
            }
            "get_project" => Ok(Out::Json(p.summary())),
            "get_node" => {
                let mut v = p.node_json(req("id")?)?;
                if !a.get("full").and_then(|v| v.as_bool()).unwrap_or(false) {
                    summarize_strokes(&mut v);
                }
                Ok(Out::Json(v))
            }
            "add_sprite" => {
                let id = p.add_sprite(st("name").unwrap_or(""), num("width").unwrap_or(256.0) as u32, num("height").unwrap_or(256.0) as u32);
                let mut patch = json!({});
                for k in ["background", "pivot", "tags"] {
                    if let Some(v) = a.get(k) {
                        patch[k] = v.clone();
                    }
                }
                p.patch(&id, &patch)?;
                Ok(Out::Json(json!({"id": id})))
            }
            "add_layer" => {
                let id = p.add_layer(req("sprite")?, st("name").unwrap_or(""))?;
                // insert directly above / below an existing layer
                for (key, off) in [("above", 1usize), ("below", 0usize)] {
                    if let Some(rel) = st(key) {
                        match p.locate(rel) {
                            Some(osl_core::ops::NodeRef::Layer(_, li)) => p.reorder(&id, Some(li + off), None)?,
                            _ => return Err(format!("'{key}': no layer '{rel}'")),
                        }
                    }
                }
                let mut patch = json!({});
                for k in ["blend", "opacity", "effects", "clip"] {
                    if let Some(v) = a.get(k) {
                        patch[k] = v.clone();
                    }
                }
                p.patch(&id, &patch)?;
                Ok(Out::Json(json!({"id": id})))
            }
            "add_shape" => {
                let id = add_one(p, req("target")?, a)?;
                Ok(Out::Json(json!({"id": id})))
            }
            "add_shapes" => {
                let target = req("target")?;
                let items = a.get("items").and_then(|v| v.as_array()).ok_or("missing 'items'")?;
                let mut ids = vec![];
                for (i, it) in items.iter().enumerate() {
                    ids.push(add_one(p, target, it).map_err(|e| format!("items[{i}]: {e}"))?);
                }
                Ok(Out::Json(json!({"ids": ids})))
            }
            "draw_stroke" => {
                let pts: Vec<[f32; 3]> = a.get("points").and_then(|v| v.as_array()).ok_or("missing 'points'")?
                    .iter()
                    .map(|q| {
                        let q = q.as_array().cloned().unwrap_or_default();
                        let g = |i: usize, d: f64| q.get(i).and_then(|v| v.as_f64()).unwrap_or(d) as f32;
                        [g(0, 0.0), g(1, 0.0), g(2, 1.0)]
                    })
                    .collect();
                if pts.is_empty() {
                    return Err("points is empty".into());
                }
                let shape = Shape::Stroke {
                    points: pts,
                    width: num("width").unwrap_or(6.0),
                    taper_start: num("taper_start").unwrap_or(0.25),
                    taper_end: num("taper_end").unwrap_or(0.35),
                    smooth: true,
                };
                let mut style = Style::filled(st("color").unwrap_or("#1b1b22"));
                style.wobble = num("wobble").unwrap_or(0.0);
                style.texture = st("texture").unwrap_or("").to_string();
                style.erase = a.get("erase").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(o) = num("opacity") {
                    style.opacity = o;
                }
                if let Some(o) = a.get("outline") {
                    style.stroke = Some(serde_json::from_value(o.clone()).map_err(|e| format!("outline: {e}"))?);
                }
                let id = p.add_item(req("target")?, st("name").unwrap_or("stroke"), shape, Some(style), Transform::default())?;
                Ok(Out::Json(json!({"id": id})))
            }
            "paint" if a.get("batch").is_some() => {
                // many color/brush groups in one call
                let target = req("target")?.to_string();
                let mut ids = vec![];
                for (i, g) in a["batch"].as_array().ok_or("'batch' must be an array")?.iter().enumerate() {
                    let mut g = g.clone();
                    g["target"] = json!(target);
                    for k in ["brush", "humanize", "stabilize", "color", "clip", "symmetry"] {
                        if g.get(k).is_none() {
                            if let Some(v) = a.get(k) {
                                g[k] = v.clone();
                            }
                        }
                    }
                    match self.dispatch("paint", &g)? {
                        Out::Json(v) => ids.push(v["id"].clone()),
                        _ => return Err(format!("batch[{i}]: unexpected result")),
                    }
                }
                Ok(Out::Json(json!({"ids": ids})))
            }
            "paint" => {
                let mut strokes: Vec<Vec<[f32; 3]>> = vec![];
                for s in a.get("strokes").and_then(|v| v.as_array()).ok_or("missing 'strokes'")? {
                    let pts: Vec<[f32; 3]> = s.as_array().ok_or("each stroke is an array of points")?.iter().map(|q| {
                        let q = q.as_array().cloned().unwrap_or_default();
                        let g = |i: usize, d: f64| q.get(i).and_then(|v| v.as_f64()).unwrap_or(d) as f32;
                        [g(0, 0.0), g(1, 0.0), g(2, 1.0)]
                    }).collect();
                    if !pts.is_empty() {
                        strokes.push(pts);
                    }
                }
                if strokes.is_empty() {
                    return Err("no strokes".into());
                }
                let brush = osl_core::paint::BrushSpec::resolve(a.get("brush").unwrap_or(&Value::Null))?;
                // stabilizer: same lazy-rope smoothing as the editor's slider, rope ~ brush size
                let stab = num("stabilize").unwrap_or(0.0);
                if stab > 0.0 {
                    for s in &mut strokes {
                        *s = osl_core::paint::stabilize_stroke(s, stab, brush.size.max(4.0));
                    }
                }
                let hz = num("humanize").unwrap_or(1.0);
                if hz > 0.0 {
                    osl_core::paint::humanize(&mut strokes, hz, p.next_id as u32);
                }
                // symmetry after humanize, so the copies are exact mirror images
                if let Some(sym) = symmetry_arg(a)? {
                    let (w, h) = p.sprite_of(req("target")?).map(|s| (s.width as f32, s.height as f32)).ok_or("unknown target")?;
                    strokes = strokes.iter().flat_map(|s| sym.apply(s, w, h)).collect();
                }
                let style = Style::filled(st("color").unwrap_or("#1b1b22"));
                let id = p.add_item(req("target")?, st("name").unwrap_or("paint"), Shape::Brush { strokes, brush }, Some(style), Transform::default())?;
                if let Some(c) = a.get("clip").filter(|c| !c.is_null()) {
                    p.item_mut(&id)?.clip = Some(region_arg(c).map_err(|e| format!("clip: {e}"))?);
                }
                Ok(Out::Json(json!({"id": id})))
            }
            "paint_form" => {
                let mask = req("mask")?.to_string();
                let sprite_id = p.sprite_of(&mask).map(|s| s.id.clone()).ok_or_else(|| format!("no mask '{mask}'"))?;
                let mut fp = osl_core::paint::FormParams::default();
                let col = |k: &str| a.get(k).and_then(|v| v.as_str()).and_then(Color::parse);
                if let Some(c) = col("shadow") { fp.shadow = c; }
                if let Some(c) = col("light") { fp.light = c; }
                if let Some(c) = col("highlight") { fp.highlight = c; }
                fp.reflect = col("reflect");
                if let Some(v) = num("angle") { fp.angle = v; }
                if let Some(v) = num("elevation") { fp.elevation = v; }
                if let Some(v) = num("size") { fp.size = v; }
                if let Some(v) = num("density") { fp.density = v; }
                if let Some(v) = num("length") { fp.length = v; }
                if let Some(v) = num("blend") { fp.blend = v; }
                if let Some(v) = num("shadow_amount") { fp.shadow_amount = v; }
                if let Some(v) = num("seed") { fp.seed = v as u32; }
                if let Some(v) = st("direction") { fp.direction = v.into(); }
                if let Some(v) = st("brush") { fp.brush = v.into(); }
                if let Some(v) = a.get("base").and_then(|v| v.as_bool()) { fp.base = v; }
                if let Some(v) = num("stroke_opacity") { fp.stroke_opacity = v; }
                let (target, ids, counts) = p.paint_form(&mask, st("target"), &fp)?;
                let sprite = p.sprite(&sprite_id)?.clone();
                let s = p.sprite(&sprite.id)?;
                let png = render::render_preview_png(s, fit_scale(s, 512.0), true)?;
                Ok(Out::Image { png, note: format!("painted on {target}: {} (items {})", counts.join(", "), ids.join(", ")) })
            }
            "update_node" => {
                let id = req("id")?;
                p.patch(id, a.get("patch").ok_or("missing 'patch'")?)?;
                // a layer may have joined or left a group
                p.tidy_groups();
                Ok(Out::Json(p.node_json(id)?))
            }
            "mask" => {
                let lid = req("layer")?;
                let action = st("action").unwrap_or("hide");
                let region = match a.get("region").filter(|r| !r.is_null()) {
                    Some(r) => Some(region_arg(r).map_err(|e| format!("region: {e}"))?),
                    None => None,
                };
                let l = p.layer_mut(lid)?;
                match action {
                    "hide" | "reveal" => {
                        let region = region.ok_or("hide/reveal need a 'region'")?;
                        let m = l.mask.get_or_insert_with(|| LayerMask { reveal_all: st_start(a), ..LayerMask::default() });
                        m.enabled = true;
                        m.edits.push(MaskEdit { hide: action == "hide", region, strokes: vec![], brush: None, feather: num("feather").unwrap_or(0.0) });
                    }
                    "new" => l.mask = Some(LayerMask { reveal_all: st_start(a), ..LayerMask::default() }),
                    "invert" => {
                        let m = l.mask.get_or_insert_with(LayerMask::default);
                        m.reveal_all = !m.reveal_all;
                        for e in &mut m.edits {
                            e.hide = !e.hide;
                        }
                    }
                    "enable" | "disable" => l.mask.get_or_insert_with(LayerMask::default).enabled = action == "enable",
                    "clear" => {
                        if let Some(m) = l.mask.as_mut() {
                            m.edits.clear();
                        }
                    }
                    "remove" => l.mask = None,
                    _ => return Err(format!("unknown action '{action}' (hide, reveal, new, invert, enable, disable, clear, remove)")),
                }
                let n = l.mask.as_ref().map(|m| m.edits.len()).unwrap_or(0);
                Ok(Out::Text(format!("mask on {lid}: {}", if l.mask.is_some() { format!("{n} edit(s)") } else { "none".into() })))
            }
            "set_effects" => {
                let id = req("layer")?;
                let fx = a.get("effects").cloned().unwrap_or(json!([]));
                p.patch(id, &json!({"effects": fx}))?;
                Ok(Out::Text("ok".into()))
            }
            "apply_style" => {
                let target = req("target")?;
                if let Some(fin) = st("finish") {
                    let post = osl_core::styles::finish_effects(fin)?;
                    let sid = p.sprite(target)?.id.clone();
                    p.patch(&sid, &json!({"post": post}))?;
                    return Ok(Out::Text(format!("finish '{fin}' set on {sid}")));
                }
                if p.node_json(target)?.get("layers").is_some() {
                    return Err("apply_style on a sprite sets its finish: pass `finish` (or target a layer / item with `style`)".into());
                }
                let style = req("style")?;
                let color = match st("color") {
                    Some(c) => Some(Color::parse(c).ok_or_else(|| format!("bad color '{c}'"))?),
                    None => None,
                };
                let mut fx = osl_core::styles::style_effects(style, color, num("size").unwrap_or(0.0))?;
                let cur: Vec<osl_core::Effect> = serde_json::from_value(p.node_json(target)?.get("effects").cloned().unwrap_or(json!([]))).unwrap_or_default();
                if st("mode") == Some("append") {
                    let mut all = cur;
                    all.append(&mut fx);
                    fx = all;
                }
                let names: Vec<&str> = fx.iter().map(|e| e.type_name()).collect();
                let note = format!("{target}: {}", names.join(", "));
                p.patch(target, &json!({"effects": fx}))?;
                Ok(Out::Text(note))
            }
            "set_material" => {
                let target = req("target")?;
                let name = req("material")?;
                let m = if name == "none" {
                    Value::Null
                } else {
                    let mut m = json!({"name": name});
                    for k in ["color", "size", "outline", "shadow", "sparkle"] {
                        if let Some(v) = a.get(k) {
                            m[k] = v.clone();
                        }
                    }
                    m
                };
                let node = p.node_json(target)?;
                let ids: Vec<String> = if let Some(items) = node.get("items").and_then(|v| v.as_array()) {
                    items.iter().filter_map(|i| i["id"].as_str().map(String::from)).collect()
                } else if node.get("shape").is_some() {
                    vec![target.to_string()]
                } else {
                    return Err("set_material targets an item or a layer".into());
                };
                for id in &ids {
                    p.patch(id, &json!({ "material": m }))?;
                }
                Ok(Out::Text(format!("{name} on {} item(s)", ids.len())))
            }
            "set_light" => {
                let sid = p.sprite(req("sprite")?)?.id.clone();
                let light = if a.get("clear").and_then(|v| v.as_bool()).unwrap_or(false) {
                    Value::Null
                } else {
                    let mut l = json!({"angle": num("angle").unwrap_or(120.0)});
                    if let Some(e) = num("elevation") {
                        l["elevation"] = json!(e);
                    }
                    l
                };
                p.patch(&sid, &json!({ "light": light }))?;
                Ok(Out::Text(format!("light on {sid}: {light}")))
            }
            "critique_sprite" => {
                let s = p.sprite(req("sprite")?)?;
                let c = osl_core::critique::critique(s);
                let png = osl_core::critique::preview_png(s)?;
                Ok(Out::Image { png, note: serde_json::to_string_pretty(&c).unwrap() })
            }
            "delete_node" => {
                p.delete(req("id")?)?;
                Ok(Out::Text("deleted".into()))
            }
            "reorder_node" => {
                p.reorder(req("id")?, a.get("index").and_then(|v| v.as_u64()).map(|v| v as usize), st("parent"))?;
                Ok(Out::Text("ok".into()))
            }
            "duplicate_node" => {
                let (id, _) = p.duplicate(req("id")?, [num("dx").unwrap_or(0.0), num("dy").unwrap_or(0.0)])?;
                Ok(Out::Json(json!({"id": id})))
            }
            "apply_recipe" => {
                let params = a.get("params").cloned().unwrap_or(json!({}));
                let sid = osl_core::recipes::run(p, req("recipe")?, st("sprite"), &params)?;
                let s = p.sprite(&sid)?;
                let png = render::render_preview_png(s, fit_scale(s, 512.0), true)?;
                Ok(Out::Image { png, note: serde_json::to_string(&json!({"id": sid, "sprite": sid, "tree": sprite_tree(s)})).unwrap() })
            }
            "make_frames" => {
                let tracks: Vec<Track> = match a.get("tracks") {
                    Some(t) => serde_json::from_value(t.clone()).map_err(|e| format!("tracks: {e}"))?,
                    None => vec![],
                };
                let ids = p.make_frames(req("sprite")?, num("count").unwrap_or(6.0) as u32, a.get("boil").and_then(|v| v.as_bool()).unwrap_or(false), &tracks, st("ease").unwrap_or("linear"))?;
                let png = sheet(p, &ids, 128)?;
                Ok(Out::Image { png, note: serde_json::to_string(&json!({"frames": ids})).unwrap() })
            }
            "get_animations" => Ok(Out::Json(animations_json(p))),
            "add_frame" => {
                let base = req("animation")?;
                let size = match (num("width"), num("height")) {
                    (Some(w), Some(h)) => Some((w as u32, h as u32)),
                    _ => None,
                };
                let mut src = st("copy_of").map(String::from);
                let at = a.get("at").and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or_else(|| {
                    let ids = anim::frame_ids(p, base);
                    src.as_ref().and_then(|s| ids.iter().position(|x| x == s)).map(|i| i + 1).unwrap_or(ids.len())
                });
                let mut made = vec![];
                for k in 0..(num("count").unwrap_or(1.0) as usize).clamp(1, 120) {
                    let id = anim::insert_frame(p, base, at + k, src.as_deref(), size)?;
                    if src.is_some() {
                        src = Some(id.clone());
                    }
                    made.push(id);
                }
                let ids = anim::frame_ids(p, base);
                let png = sheet(p, &ids, 128)?;
                Ok(Out::Image { png, note: serde_json::to_string(&json!({"added": made, "frames": frames_json(p, base)})).unwrap() })
            }
            "set_animation" => {
                let base = req("animation")?.to_string();
                if anim::frame_ids(p, &base).is_empty() {
                    return Err(format!("no frames named {base}_NN (get_animations lists them)"));
                }
                if let Some(o) = a.get("order").and_then(|v| v.as_array()) {
                    let ids: Vec<String> = o.iter().filter_map(|x| x.as_str().map(String::from)).collect();
                    anim::set_order(p, &base, &ids)?;
                }
                if let Some(m) = a.get("move") {
                    let g = |k: &str| m.get(k).and_then(|v| v.as_u64()).map(|v| v as usize).ok_or_else(|| format!("move.{k} missing"));
                    anim::move_frame(p, &base, g("from")?, g("to")?)?;
                }
                if let Some(h) = a.get("holds").and_then(|v| v.as_object()) {
                    for (id, n) in h {
                        anim::set_hold(p, id, n.as_u64().ok_or_else(|| format!("holds.{id}: expected a whole number"))? as u32)?;
                    }
                }
                if num("fps").is_some() || st("loop").is_some() {
                    let mut set = anim::settings(p, &base);
                    if let Some(f) = num("fps") {
                        set.fps = f.clamp(0.1, 240.0);
                    }
                    if let Some(l) = st("loop") {
                        set.mode = anim::LoopMode::parse(l).ok_or_else(|| format!("loop: unknown mode '{l}'"))?;
                    }
                    p.animations.insert(base.clone(), set);
                }
                Ok(Out::Json(frames_json(p, &base)))
            }
            "delete_frame" => {
                anim::delete_frame(p, req("sprite")?)?;
                Ok(Out::Text("deleted".into()))
            }
            "export_animation" => {
                let base = req("animation")?;
                let path = PathBuf::from(req("path")?);
                let mut o = anim::ExportOptions { scale: num("scale").unwrap_or(1.0), fps: num("fps"), ..Default::default() };
                if let Some(bg) = st("background") {
                    o.background = Some(Color::parse(bg).ok_or_else(|| format!("background: bad color '{bg}'"))?);
                }
                if let Some(l) = st("loop") {
                    o.mode = Some(anim::LoopMode::parse(l).ok_or_else(|| format!("loop: unknown mode '{l}'"))?);
                }
                let n = anim::export_file(p, base, &path, &o)?;
                Ok(Out::Text(format!("wrote {} ({n} frames)", path.display())))
            }
            "render" => {
                let s = p.sprite(req("sprite")?)?;
                let scale = num("scale").unwrap_or_else(|| fit_scale(s, 512.0));
                let hl: Vec<String> = a.get("highlight").and_then(|v| v.as_array()).map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                let grid = a.get("grid").and_then(|v| v.as_bool()).unwrap_or(false);
                let png = render::render_annotated_png(s, scale, a.get("checker").and_then(|v| v.as_bool()).unwrap_or(true), grid, &hl)?;
                let bounds: Vec<Value> = hl.iter().filter_map(|id| p.item(id).ok().and_then(|i| render::item_bounds(i).map(|b| json!({"id": id, "bounds": [b[0].round(), b[1].round(), b[2].round(), b[3].round()]})))).collect();
                let mut note = format!("{} ({}x{} px, shown at {:.2}x)", s.name, s.width, s.height, scale);
                if !bounds.is_empty() {
                    note.push_str(&format!(" highlighted: {}", serde_json::to_string(&bounds).unwrap()));
                }
                Ok(Out::Image { png, note })
            }
            "render_sheet" => {
                let ids: Vec<String> = match a.get("sprites").and_then(|v| v.as_array()) {
                    Some(v) => v.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                    None => p.sprites.iter().map(|s| s.id.clone()).collect(),
                };
                let png = sheet(p, &ids, num("cell").unwrap_or(160.0) as u32)?;
                Ok(Out::Image { png, note: format!("{} sprites", ids.len()) })
            }
            "export_png" => {
                let s = p.sprite(req("sprite")?)?;
                let path = req("path")?;
                let png = render::render_sprite_png(s, num("scale").unwrap_or(1.0))?;
                write_file(path, &png)?;
                Ok(Out::Text(format!("wrote {path}")))
            }
            "export_atlas" => {
                let path = PathBuf::from(req("path")?);
                let ids: Option<Vec<String>> = a.get("sprites").and_then(|v| v.as_array()).map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect());
                let mut o = osl_core::atlas::AtlasOptions::default();
                if let Some(v) = num("scale") { o.scale = v; }
                if let Some(v) = num("padding") { o.padding = v as u32; }
                if let Some(v) = num("extrude") { o.extrude = v as u32; }
                if let Some(v) = a.get("trim").and_then(|v| v.as_bool()) { o.trim = v; }
                if let Some(v) = a.get("power_of_two").and_then(|v| v.as_bool()) { o.power_of_two = v; }
                let img_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or("atlas.png".into());
                let at = osl_core::atlas::pack(p, ids.as_deref(), &img_name, &o)?;
                let png = at.image.encode_png().map_err(|e| e.to_string())?;
                write_file(&path.to_string_lossy(), &png)?;
                let jp = path.with_extension("json");
                write_file(&jp.to_string_lossy(), serde_json::to_string_pretty(&at.json).unwrap().as_bytes())?;
                Ok(Out::Text(format!("wrote {} ({}x{}) and {}", path.display(), at.image.width(), at.image.height(), jp.display())))
            }
            "import_image" => {
                let path = req("path")?;
                let img = tiny_skia::Pixmap::load_png(path).map_err(|e| format!("{path}: {e}"))?;
                let w = num("width").unwrap_or(img.width() as f32);
                let h = num("height").unwrap_or(img.height() as f32);
                let abs = std::fs::canonicalize(path).map(|p| p.to_string_lossy().to_string()).unwrap_or(path.to_string());
                let id = p.add_item(req("target")?, "image", Shape::Image { path: abs, w, h }, None, Transform::at(num("x").unwrap_or(w / 2.0), num("y").unwrap_or(h / 2.0)))?;
                if a.get("clean").and_then(|v| v.as_bool()) == Some(true) {
                    let r = p.clean_image_item(&id, &osl_core::cleanup::CleanOptions::default())?;
                    return Ok(Out::Json(json!({"id": id, "cleaned": r})));
                }
                Ok(Out::Json(json!({"id": id})))
            }
            "clean_image" => {
                let mut o = osl_core::cleanup::CleanOptions::default();
                if let Some(v) = num("tolerance") { o.tolerance = v; }
                if let Some(v) = num("softness") { o.softness = v; }
                if let Some(v) = a.get("trim").and_then(|v| v.as_bool()) { o.trim = v; }
                if let Some(v) = a.get("force").and_then(|v| v.as_bool()) { o.force = v; }
                if a.get("mode").and_then(|v| v.as_str()) == Some("everywhere") { o.mode = osl_core::cleanup::CleanMode::Everywhere; }
                if let Some(item) = a.get("item").and_then(|v| v.as_str()) {
                    let r = p.clean_image_item(item, &o)?;
                    return Ok(Out::Json(json!({"item": item, "report": r})));
                }
                let (dest, r) = osl_core::cleanup::clean_file(std::path::Path::new(req("path")?), &o)?;
                Ok(Out::Json(json!({"path": dest, "report": r})))
            }
            "group_layers" => {
                let layers: Vec<String> = a.get("layers").and_then(|v| v.as_array()).ok_or("layers: list of layer ids")?.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
                let id = p.group_layers(&layers, a.get("name").and_then(|v| v.as_str()).unwrap_or(""))?;
                Ok(Out::Json(json!({"id": id})))
            }
            "update_group" => {
                let g = req("group")?;
                if a.get("delete").and_then(|v| v.as_bool()) == Some(true) {
                    p.delete_group(g)?;
                    return Ok(Out::Text("group deleted with its layers".into()));
                }
                if a.get("ungroup").and_then(|v| v.as_bool()) == Some(true) {
                    p.ungroup(g)?;
                    return Ok(Out::Text("ungrouped".into()));
                }
                let mut patch = a.clone();
                if let Value::Object(o) = &mut patch {
                    o.retain(|k, _| matches!(k.as_str(), "name" | "visible" | "locked" | "opacity" | "collapsed"));
                }
                p.update_group(g, &patch)?;
                Ok(Out::Json(serde_json::to_value(p.group(g)?).unwrap_or_default()))
            }
            "resize_sprite" => {
                let id = req("sprite")?;
                p.resize_sprite(id, num("width").unwrap_or(256.0) as u32, num("height").unwrap_or(256.0) as u32, a.get("scale_content").and_then(|v| v.as_bool()).unwrap_or(true))?;
                Ok(Out::Text("resized".into()))
            }
            "fill" => {
                let target = req("target")?;
                let (x, y) = (num("x").ok_or("missing 'x'")?, num("y").ok_or("missing 'y'")?);
                let paint: Paint = match a.get("paint") {
                    Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| format!("paint: {e}"))?,
                    _ => Paint::Solid(Color::parse(st("color").unwrap_or("#ffffff")).ok_or("color: bad hex")?),
                };
                let d = osl_core::fill::FillParams::default();
                let fp = osl_core::fill::FillParams {
                    tolerance: num("tolerance").unwrap_or(d.tolerance),
                    gap: num("gap").unwrap_or(d.gap),
                    expand: num("expand").unwrap_or(d.expand),
                    leftovers: num("leftovers").unwrap_or(d.leftovers),
                    refer: osl_core::fill::Refer::parse(st("refer").unwrap_or("layer")),
                    scale: num("scale"),
                };
                let r = p.fill(target, [x, y], paint, &fp)?;
                if let Some(n) = st("name") {
                    p.item_mut(&r.item)?.name = n.to_string();
                }
                Ok(Out::Json(json!({"id": r.item, "area": r.area.round(), "contours": r.contours, "bounds": r.bounds.map(|v| v.round())})))
            }
            "gradient" => {
                use osl_core::fill::{even_stops, GradientKind};
                let pt = |k: &str| -> R<[f32; 2]> {
                    let v = a.get(k).and_then(|v| v.as_array()).ok_or_else(|| format!("missing '{k}' [x, y]"))?;
                    match (v.first().and_then(|x| x.as_f64()), v.get(1).and_then(|x| x.as_f64())) {
                        (Some(x), Some(y)) => Ok([x as f32, y as f32]),
                        _ => Err(format!("'{k}' must be [x, y]")),
                    }
                };
                let kind = match st("kind") {
                    None => GradientKind::Linear,
                    Some(k) => GradientKind::parse(k).ok_or_else(|| format!("kind '{k}': linear | radial"))?,
                };
                let stops: Vec<(f32, Color)> = if let Some(v) = a.get("stops").filter(|v| !v.is_null()) {
                    serde_json::from_value(v.clone()).map_err(|e| format!("stops: {e}"))?
                } else {
                    let cols: Vec<Color> = match a.get("colors").and_then(|v| v.as_array()) {
                        Some(cs) => cs.iter().map(|c| c.as_str().and_then(Color::parse).ok_or_else(|| format!("bad colour {c}"))).collect::<R<_>>()?,
                        None => vec![Color::BLACK, Color::WHITE],
                    };
                    even_stops(&cols)
                };
                let target = req("target")?;
                let new_layer = !matches!(p.locate(target), Some(osl_core::ops::NodeRef::Item(..)));
                let id = p.gradient(target, kind, pt("from")?, pt("to")?, stops)?;
                if let Some(o) = num("opacity") {
                    p.item_mut(&id)?.style.opacity = o.clamp(0.0, 1.0);
                }
                let mut out = json!({"id": id});
                if new_layer {
                    if let Some(osl_core::ops::NodeRef::Item(si, li, _)) = p.locate(&id) {
                        let lid = p.sprites[si].layers[li].id.clone();
                        if let Some(b) = st("blend") {
                            p.patch(&lid, &json!({"blend": b}))?;
                        }
                        out["layer"] = json!(lid);
                    }
                }
                Ok(Out::Json(out))
            }
            "undo" => Ok(Out::Text(if self.history.undo(&mut self.project) { "undone" } else { "nothing to undo" }.into())),
            "redo" => Ok(Out::Text(if self.history.redo(&mut self.project) { "redone" } else { "nothing to redo" }.into())),
            other => Err(format!("unknown tool '{other}'")),
        }
    }

    /// Handle one JSON-RPC message; returns the response (None for notifications).
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let pv = params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or("2025-06-18");
                Ok(json!({
                    "protocolVersion": pv,
                    "capabilities": {"tools": {"listChanged": false}, "resources": {}},
                    "serverInfo": {"name": "openspritelab", "title": "OpenSpriteLab", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "OpenSpriteLab: parametric hand-drawn 2D game sprites. Call get_guide first. Build sprites from shapes/strokes + layer effects (or apply_recipe), check with render, then export_png / export_atlas. The editor shows your edits live."
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": Self::tools()})),
            "resources/list" => Ok(json!({"resources": [{"uri": "openspritelab://guide", "name": "guide", "title": "OpenSpriteLab guide", "mimeType": "text/markdown"}]})),
            "resources/read" => Ok(json!({"contents": [{"uri": "openspritelab://guide", "mimeType": "text/markdown", "text": GUIDE}]})),
            "prompts/list" => Ok(json!({"prompts": []})),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                Ok(match self.call(name, &args) {
                    Ok(Out::Text(t)) => json!({"content": [{"type": "text", "text": t}]}),
                    Ok(Out::Json(v)) => json!({"content": [{"type": "text", "text": serde_json::to_string(&clean(v)).unwrap()}]}),
                    Ok(Out::Image { png, note }) => json!({"content": [
                        {"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(&png), "mimeType": "image/png"},
                        {"type": "text", "text": note}
                    ]}),
                    Err(e) => json!({"content": [{"type": "text", "text": format!("Error: {e}")}], "isError": true}),
                })
            }
            m if m.starts_with("notifications/") => return None,
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        let id = id?;
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
        })
    }
}

/// Round floats so agents read `1.2`, not `1.2000000476837158` (f32 → JSON noise).
fn clean(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap();
            let r = (f * 1000.0).round() / 1000.0;
            if r.fract() == 0.0 && r.abs() < 1e15 { json!(r as i64) } else { json!(r) }
        }
        Value::Array(a) => Value::Array(a.into_iter().map(clean).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, clean(v))).collect()),
        v => v,
    }
}

/// One animation's frames and timing, for agents.
fn frames_json(p: &Project, base: &str) -> Value {
    let st = anim::settings(p, base);
    let frames: Vec<Value> = anim::frame_ids(p, base)
        .iter()
        .filter_map(|id| p.sprite(id).ok())
        .map(|s| json!({"id": s.id, "name": s.name, "hold": anim::hold(s)}))
        .collect();
    json!({"animation": base, "fps": st.fps, "loop": st.mode, "frames": frames})
}

fn animations_json(p: &Project) -> Value {
    json!(anim::animations(p).iter().map(|(b, _)| frames_json(p, b)).collect::<Vec<_>>())
}

fn write_file(path: &str, bytes: &[u8]) -> R<()> {
    let p = Path::new(path);
    if let Some(d) = p.parent() {
        if !d.as_os_str().is_empty() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(p, bytes).map_err(|e| format!("{path}: {e}"))
}

fn fit_scale(s: &Sprite, target: f32) -> f32 {
    let m = s.width.max(s.height) as f32;
    if m <= 0.0 {
        1.0
    } else {
        (target / m).clamp(0.25, 8.0)
    }
}

fn sprite_tree(s: &Sprite) -> Value {
    json!(s.layers.iter().map(|l| json!({"layer": l.id, "name": l.name, "items": l.items.iter().map(|i| json!({"id": i.id, "name": i.name, "type": i.shape.type_name()})).collect::<Vec<_>>()})).collect::<Vec<_>>())
}

/// Replace big point lists (painted strokes) with a short summary.
fn summarize_strokes(v: &mut Value) {
    match v {
        Value::Object(o) => {
            if o.get("type").and_then(|t| t.as_str()) == Some("brush") {
                if let Some(Value::Array(st)) = o.get("strokes") {
                    let pts: usize = st.iter().map(|s| s.as_array().map(|a| a.len()).unwrap_or(0)).sum();
                    o.insert("strokes".into(), json!(format!("{} strokes, {} points (get_node full=true to see them)", st.len(), pts)));
                }
            }
            for (_, c) in o.iter_mut() {
                summarize_strokes(c);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(summarize_strokes),
        _ => {}
    }
}

fn add_one(p: &mut Project, target: &str, a: &Value) -> R<String> {
    let shape: Shape = serde_json::from_value(a.get("shape").cloned().ok_or("missing 'shape'")?).map_err(|e| format!("shape: {e}"))?;
    let style: Option<Style> = match a.get("style") {
        Some(v) if !v.is_null() => {
            // start from the shape's default look, then apply what the agent gave. The default
            // ink outline is only kept when the agent asks for a stroke: a style without
            // "stroke" must not silently add a dark line (pearls looked like eyeballs).
            let mut base = serde_json::to_value(shape.default_style()).unwrap();
            if v.get("stroke").is_none() {
                base["stroke"] = Value::Null;
            }
            osl_core::ops::merge(&mut base, v);
            Some(serde_json::from_value(base).map_err(|e| format!("style: {e}"))?)
        }
        _ => None,
    };
    let mut tv = serde_json::to_value(Transform::default()).unwrap();
    if let Some(t) = a.get("transform") {
        osl_core::ops::merge(&mut tv, t);
    }
    let t_has = |k: &str| a.get("transform").and_then(|t| t.get(k)).is_some();
    for k in ["x", "y", "rotation"] {
        if let Some(v) = a.get(k) {
            if t_has(k) {
                return Err(format!("'{k}' given both at the top level and in 'transform': use one"));
            }
            tv[k] = v.clone();
        }
    }
    if let Some(v) = a.get("scale") {
        if t_has("scale_x") || t_has("scale_y") {
            return Err("'scale' given both at the top level and in 'transform': use one".into());
        }
        tv["scale_x"] = v.clone();
        tv["scale_y"] = v.clone();
    }
    let transform: Transform = serde_json::from_value(tv).map_err(|e| format!("transform: {e}"))?;
    let effects: Vec<osl_core::Effect> = match a.get("effects") {
        Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| format!("effects: {e}"))?,
        _ => vec![],
    };
    let id = p.add_item(target, a.get("name").and_then(|v| v.as_str()).unwrap_or(""), shape, style, transform)?;
    if !effects.is_empty() {
        p.item_mut(&id)?.effects = effects;
    }
    if let Some(m) = a.get("material").filter(|m| !m.is_null()) {
        p.patch(&id, &json!({ "material": m }))?;
    }
    if let Some(c) = a.get("clip").filter(|c| !c.is_null()) {
        p.item_mut(&id)?.clip = Some(region_arg(c).map_err(|e| format!("clip: {e}"))?);
    }
    Ok(id)
}

/// `start: "hidden"` makes a new mask hide everything until revealed (default: visible).
fn st_start(a: &Value) -> bool {
    a.get("start").and_then(|v| v.as_str()) != Some("hidden")
}

/// A region (sprite px, even-odd) from `{rect: [x,y,w,h]}`, `{ellipse: [cx,cy,rx,ry]}`,
/// `{polygon: [[x,y],...]}`, `{polygons: [[[x,y],...], ...]}` or a bare list of polygons.
fn region_arg(v: &Value) -> R<Vec<Vec<[f32; 2]>>> {
    let nums = |v: &Value| -> Vec<f32> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()).unwrap_or_default() };
    let poly = |v: &Value| -> Vec<[f32; 2]> {
        v.as_array().map(|a| a.iter().map(|q| { let n = nums(q); [n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0)] }).collect()).unwrap_or_default()
    };
    let out: Vec<Vec<[f32; 2]>> = if let Some(r) = v.get("rect") {
        let n = nums(r);
        if n.len() < 4 {
            return Err("rect needs [x, y, w, h]".into());
        }
        vec![vec![[n[0], n[1]], [n[0] + n[2], n[1]], [n[0] + n[2], n[1] + n[3]], [n[0], n[1] + n[3]]]]
    } else if let Some(e) = v.get("ellipse") {
        let n = nums(e);
        if n.len() < 4 {
            return Err("ellipse needs [cx, cy, rx, ry]".into());
        }
        vec![osl_core::selection::ellipse_polygon([n[0] - n[2], n[1] - n[3]], [n[0] + n[2], n[1] + n[3]])]
    } else if let Some(pg) = v.get("polygon") {
        vec![poly(pg)]
    } else if let Some(pgs) = v.get("polygons").or(v.as_array().map(|_| v)) {
        pgs.as_array().map(|a| a.iter().map(poly).collect()).unwrap_or_default()
    } else {
        return Err("expected {rect}, {ellipse}, {polygon} or {polygons}".into());
    };
    let out: Vec<Vec<[f32; 2]>> = out.into_iter().filter(|c| c.len() >= 3).collect();
    if out.is_empty() {
        return Err("region has no polygon with 3+ points".into());
    }
    Ok(out)
}

/// Contact sheet of sprites, each fitted in a cell, with checkerboard.
fn sheet(p: &Project, ids: &[String], cell: u32) -> R<Vec<u8>> {
    use tiny_skia as sk;
    let cell = cell.clamp(32, 512);
    let n = ids.len().max(1) as u32;
    let cols = n.min(((n as f32).sqrt().ceil() as u32).max(1).max(if n <= 8 { n } else { 0 }));
    let rows = n.div_ceil(cols);
    let mut pm = sk::Pixmap::new(cols * cell, rows * cell).ok_or("sheet too large")?;
    for (i, px) in pm.pixels_mut().iter_mut().enumerate() {
        let x = i as u32 % (cols * cell);
        let y = i as u32 / (cols * cell);
        let v = if ((x / 8) + (y / 8)).is_multiple_of(2) { 236 } else { 214 };
        *px = sk::PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
    }
    for (i, id) in ids.iter().enumerate() {
        let s = p.sprite(id)?;
        let sc = (cell as f32 - 8.0) / s.width.max(s.height) as f32;
        let img = render::render_sprite_hq(s, sc);
        let (cx, cy) = ((i as u32 % cols) * cell, (i as u32 / cols) * cell);
        let ox = cx as i32 + (cell as i32 - img.width() as i32) / 2;
        let oy = cy as i32 + (cell as i32 - img.height() as i32) / 2;
        pm.draw_pixmap(ox, oy, img.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
    }
    pm.encode_png().map_err(|e| e.to_string())
}

/// Run the server on stdin/stdout until EOF.
pub fn run_stdio(path: Option<PathBuf>) {
    let mut server = Server::new(path);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch.iter().filter_map(|m| server.handle(m)).collect();
                (!r.is_empty()).then_some(Value::Array(r))
            }
            Ok(msg) => server.handle(&msg),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}})),
        };
        if let Some(r) = resp {
            let _ = writeln!(out, "{}", serde_json::to_string(&r).unwrap());
            let _ = out.flush();
        }
    }
}

pub fn parse_args(args: &[String]) -> Option<PathBuf> {
    let mut path = Some(osl_core::live_path());
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--file" | "-f" => {
                path = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--memory" => path = None,
            _ => {}
        }
        i += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(s: &mut Server, name: &str, args: Value) -> Value {
        let r = s.handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
        assert!(r["result"]["isError"] != json!(true), "{name}: {r}");
        r["result"]["content"][0]["text"].clone()
    }

    #[test]
    fn mask_and_clip_regions() {
        let mut s = Server::new(None);
        let sid: Value = serde_json::from_str(call(&mut s, "add_sprite", json!({"name":"m","width":64,"height":64})).as_str().unwrap()).unwrap();
        let sid = sid["id"].as_str().unwrap().to_string();
        let lid: Value = serde_json::from_str(call(&mut s, "add_layer", json!({"sprite":sid})).as_str().unwrap()).unwrap();
        let lid = lid["id"].as_str().unwrap().to_string();
        let it: Value = serde_json::from_str(call(&mut s, "add_shape", json!({"target":lid,"shape":{"type":"rect","w":64,"h":64},"x":32,"y":32,"style":{"fill":"#ff0000"},
            "clip":{"ellipse":[32,32,20,20]}})).as_str().unwrap()).unwrap();
        assert!(s.project.item(it["id"].as_str().unwrap()).unwrap().clip.is_some());
        call(&mut s, "mask", json!({"layer":lid,"action":"hide","region":{"rect":[0,0,32,64]}}));
        let l = s.project.sprites[0].layers.iter().find(|l| l.id == lid).unwrap();
        assert_eq!(l.mask.as_ref().unwrap().edits.len(), 1);
        let pm = osl_core::render::render_sprite(s.project.sprite(&sid).unwrap(), 1.0);
        let a = |x: u32, y: u32| pm.pixel(x, y).unwrap().alpha();
        assert_eq!(a(20, 32), 0, "hidden by the mask");
        assert_eq!(a(44, 32), 255, "inside the clip, right of the mask");
        assert_eq!(a(60, 4), 0, "outside the clip ellipse");
        let r = s.handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mask","arguments":{"layer":lid,"action":"hide"}}})).unwrap();
        assert_eq!(r["result"]["isError"], json!(true), "hide without region is an error");
        call(&mut s, "mask", json!({"layer":lid,"action":"remove"}));
        assert!(s.project.sprites[0].layers.iter().find(|l| l.id == lid).unwrap().mask.is_none());
    }

    #[test]
    fn paint_stabilize_smooths_shaky_strokes() {
        let mut s = Server::new(None);
        let sid: Value = serde_json::from_str(call(&mut s, "add_sprite", json!({"name":"p","width":128,"height":64})).as_str().unwrap()).unwrap();
        let sid = sid["id"].as_str().unwrap().to_string();
        let lid: Value = serde_json::from_str(call(&mut s, "add_layer", json!({"sprite":sid})).as_str().unwrap()).unwrap();
        let lid = lid["id"].as_str().unwrap().to_string();
        let shaky: Vec<Value> = (0..100).map(|i| json!([10 + i, 32 + if i % 2 == 0 { 3 } else { -3 }, 0.8])).collect();
        let mut ys = vec![];
        for stab in [0.0, 0.8] {
            let r: Value = serde_json::from_str(call(&mut s, "paint", json!({"target":lid,"brush":"ink","humanize":0,"stabilize":stab,"strokes":[shaky.clone()]})).as_str().unwrap()).unwrap();
            let it = s.project.item(r["id"].as_str().unwrap()).unwrap();
            let Shape::Brush { strokes, .. } = &it.shape else { panic!("brush item") };
            let rough: f32 = strokes[0].windows(3).map(|w| (w[0][1] - 2.0 * w[1][1] + w[2][1]).abs()).sum::<f32>() / strokes[0].len() as f32;
            ys.push(rough);
        }
        assert!(ys[1] < ys[0] * 0.2, "stabilize smooths: {ys:?}");
    }

    #[test]
    fn paint_symmetry_repeats_strokes() {
        let mut s = Server::new(None);
        let sid: Value = serde_json::from_str(call(&mut s, "add_sprite", json!({"name":"p","width":100,"height":100})).as_str().unwrap()).unwrap();
        let sid = sid["id"].as_str().unwrap().to_string();
        let lid: Value = serde_json::from_str(call(&mut s, "add_layer", json!({"sprite":sid})).as_str().unwrap()).unwrap();
        let lid = lid["id"].as_str().unwrap().to_string();
        let stroke = json!([[[10, 20, 1.0], [30, 25, 1.0]]]);
        let strokes_of = |s: &Server, r: &str| -> Vec<Vec<[f32; 3]>> {
            let r: Value = serde_json::from_str(r).unwrap();
            let Shape::Brush { strokes, .. } = &s.project.item(r["id"].as_str().unwrap()).unwrap().shape else { panic!("brush item") };
            strokes.clone()
        };
        let r = call(&mut s, "paint", json!({"target":lid,"brush":"ink","humanize":0,"strokes":stroke,"symmetry":{"mode":"mirror"}}));
        let st = strokes_of(&s, r.as_str().unwrap());
        assert_eq!(st.len(), 2);
        assert_eq!(st[1][0], [90.0, 20.0, 1.0]);
        let r = call(&mut s, "paint", json!({"target":lid,"brush":"ink","strokes":stroke,"symmetry":{"mode":"radial","segments":8,"mirror":true,"center":[40,40]}}));
        assert_eq!(strokes_of(&s, r.as_str().unwrap()).len(), 16);
        let r = call(&mut s, "paint", json!({"target":lid,"brush":"ink","strokes":stroke,"symmetry":{"mode":"off"}}));
        assert_eq!(strokes_of(&s, r.as_str().unwrap()).len(), 1);
        let bad = s.handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"paint","arguments":{"target":lid,"strokes":stroke,"symmetry":{"mode":"spiral"}}}})).unwrap();
        assert_eq!(bad["result"]["isError"], json!(true), "{bad}");
    }

    #[test]
    fn apply_style_and_item_effects() {
        let mut s = Server::new(None);
        let sid: Value = serde_json::from_str(call(&mut s, "add_sprite", json!({"name":"g","width":128,"height":128})).as_str().unwrap()).unwrap();
        let sid = sid["id"].as_str().unwrap().to_string();
        let lid: Value = serde_json::from_str(call(&mut s, "add_layer", json!({"sprite":sid})).as_str().unwrap()).unwrap();
        let lid = lid["id"].as_str().unwrap().to_string();
        let it: Value = serde_json::from_str(call(&mut s, "add_shape", json!({"target":lid,"shape":{"type":"jewel","cut":"pear","w":50},"x":64,"y":64,
            "effects":[{"type":"sparkle","count":2}]})).as_str().unwrap()).unwrap();
        let it = it["id"].as_str().unwrap().to_string();
        assert_eq!(s.project.item(&it).unwrap().effects.len(), 1);
        let note = call(&mut s, "apply_style", json!({"target":lid,"style":"gem","color":"#e0103a"}));
        assert!(note.as_str().unwrap().contains("gemstone"), "{note}");
        call(&mut s, "apply_style", json!({"target":it,"style":"gold","mode":"append"}));
        assert!(s.project.item(&it).unwrap().effects.len() > 2);
        call(&mut s, "apply_style", json!({"target":sid,"finish":"warm"}));
        assert_eq!(s.project.sprite(&sid).unwrap().post.len(), 3);
        // a sprite without `finish` is an error, not a silent no-op
        let r = s.handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"apply_style","arguments":{"target":sid,"style":"gem"}}})).unwrap();
        assert_eq!(r["result"]["isError"], json!(true));
        let tools = Server::tools();
        for t in ["apply_style", "set_material", "set_light", "critique_sprite"] {
            assert!(tools.as_array().unwrap().iter().any(|x| x["name"] == t), "{t}");
        }
        // materials on a whole layer, global light, critique
        call(&mut s, "set_material", json!({"target":lid,"material":"gem","color":"#e0103a"}));
        assert_eq!(s.project.item(&it).unwrap().material.as_ref().unwrap().name, "gem");
        let it2: Value = serde_json::from_str(call(&mut s, "add_shape", json!({"target":lid,"shape":{"type":"ellipse","rx":10,"ry":10},"x":20,"y":20,"material":"gold"})).as_str().unwrap()).unwrap();
        assert_eq!(s.project.item(it2["id"].as_str().unwrap()).unwrap().material.as_ref().unwrap().name, "gold");
        call(&mut s, "set_light", json!({"sprite":sid,"angle":45}));
        assert_eq!(s.project.sprite(&sid).unwrap().light.as_ref().unwrap().angle, 45.0);
        let r = s.handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"critique_sprite","arguments":{"sprite":sid}}})).unwrap();
        let content = r["result"]["content"].as_array().unwrap();
        assert!(content.iter().any(|c| c["type"] == "image"));
        let note = content.iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap();
        let c: Value = serde_json::from_str(note).unwrap();
        assert!(c["score"].as_u64().is_some() && c["metrics"]["value_range"].is_number(), "{c}");
        call(&mut s, "set_material", json!({"target":it,"material":"none"}));
        assert!(s.project.item(&it).unwrap().material.is_none());
    }

    #[test]
    fn fill_and_gradient_tools() {
        let mut s = Server::new(None);
        let sid: Value = serde_json::from_str(call(&mut s, "add_sprite", json!({"name":"f","width":100,"height":100})).as_str().unwrap()).unwrap();
        let sid = sid["id"].as_str().unwrap().to_string();
        let lines: Value = serde_json::from_str(call(&mut s, "add_layer", json!({"sprite":sid,"name":"lines"})).as_str().unwrap()).unwrap();
        let lines = lines["id"].as_str().unwrap().to_string();
        call(&mut s, "add_shape", json!({"target":lines,"shape":{"type":"ellipse","rx":30,"ry":30},"style":{"fill":null,"stroke":{"color":"#000000","width":3}},"x":50,"y":50}));
        let color: Value = serde_json::from_str(call(&mut s, "add_layer", json!({"sprite":sid,"name":"color","below":lines})).as_str().unwrap()).unwrap();
        let color = color["id"].as_str().unwrap().to_string();
        let r: Value = serde_json::from_str(call(&mut s, "fill", json!({"target":color,"x":50,"y":50,"color":"#ff0000","refer":lines,"gap":2})).as_str().unwrap()).unwrap();
        let area = r["area"].as_f64().unwrap();
        assert!((2600.0..3300.0).contains(&area), "{r}");
        let fid = r["id"].as_str().unwrap().to_string();
        assert_eq!(s.project.item(&fid).unwrap().shape.type_name(), "svg");
        // a missed point reports an error instead of adding an item
        let r = s.handle(&json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"fill","arguments":{"target":color,"x":500,"y":5}}})).unwrap();
        assert_eq!(r["result"]["isError"], true, "{r}");
        // gradient as the fill's paint, then as a clipped shading layer
        let g: Value = serde_json::from_str(call(&mut s, "gradient", json!({"target":fid,"from":[50,20],"to":[50,80],"colors":["#ffee88","#cc2200"]})).as_str().unwrap()).unwrap();
        assert_eq!(g["id"], fid.as_str());
        assert!(matches!(s.project.item(&fid).unwrap().style.fill, Some(Paint::Linear { .. })));
        let g: Value = serde_json::from_str(call(&mut s, "gradient", json!({"target":color,"kind":"radial","from":[40,40],"to":[80,80],"colors":["#000000"],"blend":"multiply"})).as_str().unwrap()).unwrap();
        let layer = s.project.sprite(&sid).unwrap().layers.iter().find(|l| l.id == g["layer"].as_str().unwrap()).unwrap();
        assert!(layer.clip && layer.blend == BlendMode::Multiply);
    }

    #[test]
    fn animation_tools() {
        let mut s = Server::new(None);
        let text = |r: &Value| -> Value {
            let c = r["result"]["content"].as_array().unwrap();
            let t = c.iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap();
            serde_json::from_str(t).unwrap_or(json!(t))
        };
        let tool = |s: &mut Server, name: &str, args: Value| -> Value {
            let r = s.handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
            assert!(r["result"]["isError"] != json!(true), "{name}: {r}");
            r
        };
        let r = tool(&mut s, "add_frame", json!({"animation":"blink","width":32,"height":24}));
        let first = text(&r)["added"][0].as_str().unwrap().to_string();
        call(&mut s, "add_shape", json!({"target":first,"shape":{"type":"ellipse","rx":6,"ry":6},"x":16,"y":12}));
        let r = tool(&mut s, "add_frame", json!({"animation":"blink","copy_of":first,"count":2}));
        let v = text(&r);
        assert_eq!(v["frames"]["frames"].as_array().unwrap().len(), 3);
        assert_eq!(s.project.sprites.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["blink_01", "blink_02", "blink_03"]);
        // copies have the drawing
        assert_eq!(s.project.sprites[2].layers[0].items.len(), 1);
        let ids = anim::frame_ids(&s.project, "blink");
        let r = tool(&mut s, "set_animation", json!({"animation":"blink","fps":8,"loop":"ping_pong","holds":{ids[0].clone(): 3},"move":{"from":2,"to":0}}));
        let v = text(&r);
        assert_eq!(v["fps"], 8.0);
        assert_eq!(v["loop"], "ping_pong");
        assert_eq!(v["frames"][0]["id"], ids[2]);
        assert_eq!(v["frames"][1]["hold"], 3);
        let all = text(&tool(&mut s, "get_animations", json!({})));
        assert_eq!(all[0]["animation"], "blink");
        let dir = std::env::temp_dir().join(format!("osl_anim_{}", std::process::id()));
        let gif = dir.join("blink.gif");
        let r = tool(&mut s, "export_animation", json!({"animation":"blink","path":gif.to_string_lossy(),"background":"#202020"}));
        assert!(text(&r).as_str().unwrap().contains("4 frames"), "{r}"); // ping-pong 1 2 3 2
        assert!(std::fs::read(&gif).unwrap().starts_with(b"GIF89a"));
        tool(&mut s, "delete_frame", json!({"sprite":ids[1]}));
        assert_eq!(anim::frame_ids(&s.project, "blink").len(), 2);
        assert_eq!(s.project.sprites.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["blink_01", "blink_02"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
