//! Editing operations on a project. The editor UI and the MCP server both use these,
//! so a human and an agent always speak the same language.

use crate::model::*;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRef {
    Sprite(usize),
    Layer(usize, usize),
    Item(usize, usize, usize),
}

pub type R<T> = Result<T, String>;

/// JSON merge where `null` sets the value to null (so `"fill": null` removes a fill)
/// and arrays replace.
pub fn merge(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t), Value::Object(p)) => {
            for (k, v) in p {
                match t.get_mut(k) {
                    Some(existing) if v.is_object() && existing.is_object() => merge(existing, v),
                    _ => {
                        t.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

impl Project {
    pub fn locate(&self, id: &str) -> Option<NodeRef> {
        for (si, s) in self.sprites.iter().enumerate() {
            if s.id == id {
                return Some(NodeRef::Sprite(si));
            }
            for (li, l) in s.layers.iter().enumerate() {
                if l.id == id {
                    return Some(NodeRef::Layer(si, li));
                }
                for (ii, it) in l.items.iter().enumerate() {
                    if it.id == id {
                        return Some(NodeRef::Item(si, li, ii));
                    }
                }
            }
        }
        // allow addressing a sprite by its name too
        self.sprites.iter().position(|s| s.name == id).map(NodeRef::Sprite)
    }

    pub fn sprite(&self, id: &str) -> R<&Sprite> {
        match self.locate(id) {
            Some(NodeRef::Sprite(i)) => Ok(&self.sprites[i]),
            _ => Err(format!("no sprite '{id}'")),
        }
    }
    pub fn sprite_mut(&mut self, id: &str) -> R<&mut Sprite> {
        match self.locate(id) {
            Some(NodeRef::Sprite(i)) => Ok(&mut self.sprites[i]),
            _ => Err(format!("no sprite '{id}'")),
        }
    }
    pub fn layer_mut(&mut self, id: &str) -> R<&mut Layer> {
        match self.locate(id) {
            Some(NodeRef::Layer(s, l)) => Ok(&mut self.sprites[s].layers[l]),
            _ => Err(format!("no layer '{id}'")),
        }
    }
    pub fn item(&self, id: &str) -> R<&Item> {
        match self.locate(id) {
            Some(NodeRef::Item(s, l, i)) => Ok(&self.sprites[s].layers[l].items[i]),
            _ => Err(format!("no item '{id}'")),
        }
    }
    pub fn item_mut(&mut self, id: &str) -> R<&mut Item> {
        match self.locate(id) {
            Some(NodeRef::Item(s, l, i)) => Ok(&mut self.sprites[s].layers[l].items[i]),
            _ => Err(format!("no item '{id}'")),
        }
    }
    /// The sprite that contains a node.
    pub fn sprite_of(&self, id: &str) -> Option<&Sprite> {
        match self.locate(id)? {
            NodeRef::Sprite(s) | NodeRef::Layer(s, _) | NodeRef::Item(s, _, _) => self.sprites.get(s),
        }
    }

    pub fn add_sprite(&mut self, name: &str, w: u32, h: u32) -> String {
        let id = self.gen_id("sprite");
        let name = if name.is_empty() { format!("sprite{}", self.sprites.len() + 1) } else { name.to_string() };
        self.sprites.push(Sprite {
            id: id.clone(),
            name,
            width: w.clamp(1, 8192),
            height: h.clamp(1, 8192),
            background: None,
            pivot: None,
            layers: vec![],
            groups: vec![],
            tags: vec![],
            post: vec![],
            light: None,
            guides: Default::default(),
            hold: None,
        });
        id
    }

    pub fn add_layer(&mut self, sprite: &str, name: &str) -> R<String> {
        let id = self.gen_id("layer");
        let s = self.sprite_mut(sprite)?;
        let name = if name.is_empty() { format!("Layer {}", s.layers.len() + 1) } else { name.to_string() };
        s.layers.push(Layer {
            id: id.clone(),
            name,
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: false,
            items: vec![],
            effects: vec![],
            mask: None,
            group: None,
        });
        Ok(id)
    }

    /// Add an item to a layer. If `target` is a sprite, uses its top layer (creating one if needed).
    pub fn add_item(&mut self, target: &str, name: &str, shape: Shape, style: Option<Style>, transform: Transform) -> R<String> {
        let layer_id = match self.locate(target) {
            Some(NodeRef::Layer(..)) => target.to_string(),
            Some(NodeRef::Sprite(si)) => match self.sprites[si].layers.last() {
                Some(l) => l.id.clone(),
                None => {
                    let sid = self.sprites[si].id.clone();
                    self.add_layer(&sid, "Layer 1")?
                }
            },
            Some(NodeRef::Item(s, l, _)) => self.sprites[s].layers[l].id.clone(),
            None => return Err(format!("no layer or sprite '{target}'")),
        };
        shape.validate()?;
        let id = self.gen_id("item");
        let style = style.unwrap_or_else(|| shape.default_style());
        let name = if name.is_empty() { shape.type_name().to_string() } else { name.to_string() };
        let item = Item { id: id.clone(), name, visible: true, transform, shape, style, effects: vec![], material: None, clip: None };
        self.layer_mut(&layer_id)?.items.push(item);
        Ok(id)
    }

    /// Merge-patch any node (sprite, layer or item). Ids can't be changed.
    pub fn patch(&mut self, id: &str, patch: &Value) -> R<()> {
        fn apply<T: serde::Serialize + serde::de::DeserializeOwned>(node: &mut T, patch: &Value, id: &str) -> R<()> {
            let mut v = serde_json::to_value(&*node).map_err(|e| e.to_string())?;
            // changing a shape's type replaces the whole shape object
            if let (Some(new_shape), Some(old)) = (patch.get("shape"), v.get("shape")) {
                if new_shape.get("type").is_some() && new_shape.get("type") != old.get("type") {
                    v["shape"] = new_shape.clone();
                }
            }
            merge(&mut v, patch);
            v["id"] = json!(id);
            *node = serde_json::from_value(v).map_err(|e| format!("invalid patch: {e}"))?;
            Ok(())
        }
        match self.locate(id).ok_or_else(|| format!("no node '{id}'"))? {
            NodeRef::Sprite(s) => {
                let mut p = patch.clone();
                // layers are edited individually
                if let Some(o) = p.as_object_mut() {
                    o.remove("layers");
                }
                apply(&mut self.sprites[s], &p, id)
            }
            NodeRef::Layer(s, l) => apply(&mut self.sprites[s].layers[l], patch, id),
            NodeRef::Item(s, l, i) => {
                let before = self.sprites[s].layers[l].items[i].clone();
                apply(&mut self.sprites[s].layers[l].items[i], patch, id)?;
                let it = &self.sprites[s].layers[l].items[i];
                let bad_material = it.material.as_ref().filter(|m| crate::materials::info(&m.name).is_none()).map(|m| format!("unknown material '{}'. Materials: {}", m.name, crate::materials::names()));
                if let Some(e) = bad_material.map(Err).unwrap_or_else(|| it.shape.validate()).err() {
                    self.sprites[s].layers[l].items[i] = before;
                    return Err(e);
                }
                Ok(())
            }
        }
    }

    pub fn delete(&mut self, id: &str) -> R<()> {
        match self.locate(id).ok_or_else(|| format!("no node '{id}'"))? {
            NodeRef::Sprite(s) => {
                self.sprites.remove(s);
            }
            NodeRef::Layer(s, l) => {
                self.sprites[s].layers.remove(l);
                crate::groups::tidy(&mut self.sprites[s]);
            }
            NodeRef::Item(s, l, i) => {
                self.sprites[s].layers[l].items.remove(i);
            }
        }
        Ok(())
    }

    /// Move a node to `index` among its siblings (0 = bottom/first). Items can move to another layer.
    pub fn reorder(&mut self, id: &str, index: Option<usize>, new_parent: Option<&str>) -> R<()> {
        match self.locate(id).ok_or_else(|| format!("no node '{id}'"))? {
            NodeRef::Sprite(s) => {
                let n = self.sprites.remove(s);
                let i = index.unwrap_or(self.sprites.len()).min(self.sprites.len());
                self.sprites.insert(i, n);
            }
            NodeRef::Layer(s, l) => {
                let n = self.sprites[s].layers.remove(l);
                let v = &mut self.sprites[s].layers;
                let i = index.unwrap_or(v.len()).min(v.len());
                v.insert(i, n);
                crate::groups::tidy(&mut self.sprites[s]);
            }
            NodeRef::Item(s, l, i) => {
                let dest = match new_parent {
                    Some(p) => match self.locate(p) {
                        Some(NodeRef::Layer(ds, dl)) => (ds, dl),
                        _ => return Err(format!("'{p}' is not a layer")),
                    },
                    None => (s, l),
                };
                let n = self.sprites[s].layers[l].items.remove(i);
                let v = &mut self.sprites[dest.0].layers[dest.1].items;
                let i = index.unwrap_or(v.len()).min(v.len());
                v.insert(i, n);
            }
        }
        Ok(())
    }

    fn reid_layer(&mut self, l: &mut Layer, map: &mut Vec<(String, String)>) {
        let nl = self.gen_id("layer");
        map.push((l.id.clone(), nl.clone()));
        l.id = nl;
        for it in &mut l.items {
            let ni = self.gen_id("item");
            map.push((it.id.clone(), ni.clone()));
            it.id = ni;
        }
    }

    /// Duplicate a node next to the original; returns the new id and an old→new id map.
    pub fn duplicate(&mut self, id: &str, offset: [f32; 2]) -> R<(String, Vec<(String, String)>)> {
        let mut map = vec![];
        match self.locate(id).ok_or_else(|| format!("no node '{id}'"))? {
            NodeRef::Sprite(s) => {
                let mut c = self.sprites[s].clone();
                let ns = self.gen_id("sprite");
                map.push((c.id.clone(), ns.clone()));
                c.id = ns.clone();
                c.name = format!("{} copy", c.name);
                let mut layers = std::mem::take(&mut c.layers);
                for l in &mut layers {
                    self.reid_layer(l, &mut map);
                }
                c.layers = layers;
                self.sprites.insert(s + 1, c);
                Ok((ns, map))
            }
            NodeRef::Layer(s, l) => {
                let mut c = self.sprites[s].layers[l].clone();
                self.reid_layer(&mut c, &mut map);
                c.name = format!("{} copy", c.name);
                let nid = c.id.clone();
                self.sprites[s].layers.insert(l + 1, c);
                Ok((nid, map))
            }
            NodeRef::Item(s, l, i) => {
                let mut c = self.sprites[s].layers[l].items[i].clone();
                let ni = self.gen_id("item");
                map.push((c.id.clone(), ni.clone()));
                c.id = ni.clone();
                c.transform.x += offset[0];
                c.transform.y += offset[1];
                self.sprites[s].layers[l].items.insert(i + 1, c);
                Ok((ni, map))
            }
        }
    }

    /// Compact tree for agents and the UI.
    pub fn summary(&self) -> Value {
        json!({
            "name": self.name,
            "sprites": self.sprites.iter().map(|s| json!({
                "id": s.id, "name": s.name, "width": s.width, "height": s.height,
                "background": s.background, "tags": s.tags,
                "groups": s.groups,
                "layers": s.layers.iter().map(|l| json!({
                    "id": l.id, "name": l.name, "visible": l.visible, "opacity": l.opacity, "blend": l.blend, "group": l.group,
                    "effects": l.effects.iter().map(|e| e.type_name()).collect::<Vec<_>>(),
                    "items": l.items.iter().map(|i| json!({
                        "id": i.id, "name": i.name, "type": i.shape.type_name(),
                        "x": i.transform.x, "y": i.transform.y, "rotation": i.transform.rotation,
                        "visible": i.visible,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }

    pub fn node_json(&self, id: &str) -> R<Value> {
        let v = match self.locate(id).ok_or_else(|| format!("no node '{id}'"))? {
            NodeRef::Sprite(s) => serde_json::to_value(&self.sprites[s]),
            NodeRef::Layer(s, l) => serde_json::to_value(&self.sprites[s].layers[l]),
            NodeRef::Item(s, l, i) => serde_json::to_value(&self.sprites[s].layers[l].items[i]),
        };
        v.map_err(|e| e.to_string())
    }

    /// Make an animation: `count` copies of a sprite named `<name>_01..`, with
    /// optional per-frame line boil (new wobble seeds) and numeric tracks
    /// that interpolate any field of any node, e.g. `{"node": "item_3", "field": "transform.rotation", "from": 0, "to": 90}`.
    pub fn make_frames(&mut self, sprite: &str, count: u32, boil: bool, tracks: &[Track], ease: &str) -> R<Vec<String>> {
        let si = match self.locate(sprite) {
            Some(NodeRef::Sprite(i)) => i,
            _ => return Err(format!("no sprite '{sprite}'")),
        };
        let count = count.clamp(1, 240);
        let base_name = self.sprites[si].name.clone();
        let src_id = self.sprites[si].id.clone();
        let mut ids = vec![];
        for f in 0..count {
            let (nid, map) = self.duplicate(&src_id, [0.0, 0.0])?;
            let t = if count > 1 { f as f32 / (count - 1) as f32 } else { 0.0 };
            let te = ease_fn(ease, t);
            {
                let s = self.sprite_mut(&nid)?;
                s.name = format!("{base_name}_{:02}", f + 1);
                if !s.tags.iter().any(|t| t.starts_with("anim:")) {
                    s.tags.push(format!("anim:{base_name}"));
                }
                if boil {
                    for l in &mut s.layers {
                        for it in &mut l.items {
                            it.style.seed = it.style.seed.wrapping_add(f * 7919 + 1);
                        }
                    }
                }
            }
            for tr in tracks {
                let target = map.iter().find(|(o, _)| *o == tr.node).map(|(_, n)| n.clone())
                    .ok_or_else(|| format!("track node '{}' is not inside sprite '{sprite}'", tr.node))?;
                let v = tr.from + (tr.to - tr.from) * te;
                let mut patch = json!(v);
                for key in tr.field.split('.').rev() {
                    patch = json!({ key: patch });
                }
                self.patch(&target, &patch)?;
            }
            ids.push(nid);
        }
        // move frames after the source, keep source as the "master"
        Ok(ids)
    }
}

/// Scale every pixel-sized parameter of an effect stack (radii, widths, offsets, ring widths,
/// gradient overlay coordinates).
fn scale_effects(fxs: &[Effect], k: f32, kx: f32, ky: f32) -> R<Vec<Effect>> {
    let mut fx = serde_json::to_value(fxs).map_err(|e| e.to_string())?;
    if let Some(arr) = fx.as_array_mut() {
        for e in arr {
            for key in ["width", "radius", "size", "dx", "dy", "blur", "spacing"] {
                if let Some(v) = e.get(key).and_then(|v| v.as_f64()) {
                    e[key] = json!(v * k as f64);
                }
            }
            if let Some(rings) = e.get_mut("rings").and_then(|r| r.as_array_mut()) {
                for r in rings {
                    if let Some(v) = r.get("width").and_then(|v| v.as_f64()) {
                        r["width"] = json!(v * k as f64);
                    }
                }
            }
            // gradient overlays are in sprite coordinates
            if let Some(paint) = e.get_mut("paint") {
                scale_paint(paint, kx, ky);
            }
        }
    }
    serde_json::from_value(fx).map_err(|e| e.to_string())
}

impl Project {
    /// Resize a sprite. With `scale_content`, every item position/scale and every
    /// pixel-sized effect parameter scales too, so the art stays the same design (e.g. @2x exports).
    pub fn resize_sprite(&mut self, id: &str, width: u32, height: u32, scale_content: bool) -> R<()> {
        let s = self.sprite_mut(id)?;
        let (kx, ky) = (width as f32 / s.width as f32, height as f32 / s.height as f32);
        s.width = width.clamp(1, 8192);
        s.height = height.clamp(1, 8192);
        if !scale_content {
            return Ok(());
        }
        let k = (kx * ky).sqrt();
        if let Some(pv) = &mut s.pivot {
            pv[0] *= kx;
            pv[1] *= ky;
        }
        for l in &mut s.layers {
            for it in &mut l.items {
                it.transform.x *= kx;
                it.transform.y *= ky;
                it.transform.scale_x *= kx;
                it.transform.scale_y *= ky;
                if let Some(st) = &mut it.style.stroke {
                    st.width *= k;
                }
                it.style.wobble *= k;
            }
            for it in &mut l.items {
                it.effects = scale_effects(&it.effects, k, kx, ky)?;
                if let Some(m) = &mut it.material {
                    m.size = m.size.map(|v| v * k);
                }
            }
            l.effects = scale_effects(&l.effects, k, kx, ky)?;
        }
        s.post = scale_effects(&s.post, k, kx, ky)?;
        Ok(())
    }
}

impl Project {
    /// Paint a form like an artist (see `paint::form_passes`). `mask` is a layer or item whose
    /// silhouette is painted; strokes go on `target` or on a new clipping layer above the mask.
    /// Returns (target layer id, created item ids, "pass count" summaries).
    pub fn paint_form(&mut self, mask: &str, target: Option<&str>, fp: &crate::paint::FormParams) -> R<(String, Vec<String>, Vec<String>)> {
        let (si, li, only_item) = match self.locate(mask) {
            Some(NodeRef::Layer(s, l)) => (s, l, None),
            Some(NodeRef::Item(s, l, i)) => (s, l, Some(i)),
            _ => return Err(format!("mask '{mask}' must be a layer or item")),
        };
        let sprite = self.sprites[si].clone();
        if fp.base {
            // smooth rendered value base on the form itself (replaces a previous one)
            let fl = Effect::FormLight {
                shadow: fp.shadow,
                light: fp.light,
                highlight: fp.highlight,
                angle: fp.angle,
                elevation: fp.elevation,
                size: 0.0,
                occlusion: 0.5,
                specular: 0.45,
                shininess: 28.0,
                amount: 1.0,
            };
            let effs = &mut self.sprites[si].layers[li].effects;
            effs.retain(|e| !matches!(e, Effect::FormLight { .. }));
            effs.insert(0, fl);
        }
        let mut ml = sprite.layers[li].clone();
        ml.effects.clear();
        if let Some(i) = only_item {
            ml.items = vec![ml.items[i].clone()];
        }
        let (w, h) = (sprite.width, sprite.height);
        let pm = crate::render::render_layer(&ml, w, h, 1.0);
        let alpha: Vec<f32> = pm.data().chunks(4).map(|c| c[3] as f32 / 255.0).collect();
        let target = match target {
            Some(t) => t.to_string(),
            None => {
                let lid = self.add_layer(&sprite.id, &format!("{} paint", sprite.layers[li].name))?;
                self.reorder(&lid, Some(li + 1), None)?;
                self.patch(&lid, &json!({"clip": true}))?;
                lid
            }
        };
        let mut ids = vec![];
        let mut counts = vec![];
        for pass in crate::paint::form_passes(&alpha, w as usize, h as usize, fp) {
            if pass.strokes.is_empty() {
                continue;
            }
            counts.push(format!("{} {}", pass.name, pass.strokes.len()));
            let style = Style { fill: Some(Paint::Solid(pass.color)), ..Default::default() };
            ids.push(self.add_item(&target, pass.name, Shape::Brush { strokes: pass.strokes, brush: pass.brush }, Some(style), Transform::default())?);
        }
        Ok((target, ids, counts))
    }
}

fn scale_paint(v: &mut Value, kx: f32, ky: f32) {
    for g in ["linear", "radial"] {
        if let Some(o) = v.get_mut(g) {
            for key in ["from", "to", "center"] {
                if let Some(a) = o.get_mut(key).and_then(|a| a.as_array_mut()) {
                    if a.len() == 2 {
                        a[0] = json!(a[0].as_f64().unwrap_or(0.0) * kx as f64);
                        a[1] = json!(a[1].as_f64().unwrap_or(0.0) * ky as f64);
                    }
                }
            }
            if let Some(r) = o.get("radius").and_then(|r| r.as_f64()) {
                o["radius"] = json!(r * ((kx * ky).sqrt()) as f64);
            }
        }
    }
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Track {
    pub node: String,
    pub field: String,
    pub from: f32,
    pub to: f32,
}

pub fn ease_fn(kind: &str, t: f32) -> f32 {
    match kind {
        "in" => t * t,
        "out" => 1.0 - (1.0 - t) * (1.0 - t),
        "in_out" => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            }
        }
        "back_out" => {
            let c1 = 1.70158;
            let c3 = c1 + 1.0;
            1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
        }
        _ => t,
    }
}

/// Undo/redo by snapshots (projects are small: shapes are parametric).
#[derive(Default)]
pub struct History {
    undo: Vec<String>,
    redo: Vec<String>,
}

impl History {
    pub fn checkpoint(&mut self, p: &Project) {
        if let Ok(snap) = serde_json::to_string(p) {
            self.undo.push(snap);
        }
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn undo(&mut self, p: &mut Project) -> bool {
        while let Some(s) = self.undo.pop() {
            // never panic on a bad snapshot: skip it
            if let Ok(prev) = serde_json::from_str::<Project>(&s) {
                if let Ok(cur) = serde_json::to_string(p) {
                    self.redo.push(cur);
                }
                *p = prev;
                return true;
            }
        }
        false
    }
    pub fn redo(&mut self, p: &mut Project) -> bool {
        while let Some(s) = self.redo.pop() {
            if let Ok(next) = serde_json::from_str::<Project>(&s) {
                if let Ok(cur) = serde_json::to_string(p) {
                    self.undo.push(cur);
                }
                *p = next;
                return true;
            }
        }
        false
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}
