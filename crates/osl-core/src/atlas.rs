//! Sprite sheet / texture atlas packing with a TexturePacker-compatible JSON
//! ("JSON hash" format, loads in Phaser, PixiJS, Godot importers, Unity plugins...).

use crate::model::*;
use crate::render;
use serde_json::{json, Map, Value};
use tiny_skia as sk;

#[derive(Clone, Debug)]
pub struct AtlasOptions {
    pub padding: u32,
    pub scale: f32,
    pub trim: bool,
    pub power_of_two: bool,
    pub max_width: u32,
    /// Extrude edge pixels by this many px (prevents bleeding with linear filtering).
    pub extrude: u32,
}

impl Default for AtlasOptions {
    fn default() -> Self {
        AtlasOptions { padding: 2, scale: 1.0, trim: true, power_of_two: false, max_width: 4096, extrude: 0 }
    }
}

pub struct Atlas {
    pub image: sk::Pixmap,
    pub json: Value,
}

struct Entry {
    name: String,
    px: sk::Pixmap,
    trim: (u32, u32, u32, u32),
    source: (u32, u32),
    pivot: [f32; 2],
    pos: (u32, u32),
}

fn frame_base(name: &str) -> Option<String> {
    let (base, num) = name.rsplit_once('_')?;
    (!num.is_empty() && num.chars().all(|c| c.is_ascii_digit())).then(|| base.to_string())
}

pub fn pack(project: &Project, sprite_ids: Option<&[String]>, image_name: &str, opts: &AtlasOptions) -> Result<Atlas, String> {
    let sprites: Vec<&Sprite> = match sprite_ids {
        Some(ids) if !ids.is_empty() => ids.iter().map(|id| project.sprite(id)).collect::<Result<_, _>>()?,
        _ => project.sprites.iter().collect(),
    };
    if sprites.is_empty() {
        return Err("no sprites to pack".into());
    }
    let mut entries = vec![];
    let mut used = std::collections::HashSet::new();
    for s in &sprites {
        let full = render::render_sprite_hq(s, opts.scale);
        let (fw, fh) = (full.width(), full.height());
        let trim = if opts.trim { render::alpha_bounds(&full).unwrap_or((0, 0, 1, 1)) } else { (0, 0, fw, fh) };
        let mut px = sk::Pixmap::new(trim.2, trim.3).unwrap();
        px.draw_pixmap(-(trim.0 as i32), -(trim.1 as i32), full.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
        let mut name = s.name.clone();
        let mut k = 2;
        while !used.insert(name.clone()) {
            name = format!("{}-{k}", s.name);
            k += 1;
        }
        let pivot = s.pivot.map(|p| [p[0] / s.width as f32, p[1] / s.height as f32]).unwrap_or([0.5, 0.5]);
        entries.push(Entry { name, px, trim, source: (fw, fh), pivot, pos: (0, 0) });
    }

    // shelf packing, tallest first
    let pad = opts.padding + opts.extrude * 2;
    let area: u64 = entries.iter().map(|e| ((e.px.width() + pad) * (e.px.height() + pad)) as u64).sum();
    let widest = entries.iter().map(|e| e.px.width() + pad).max().unwrap_or(1);
    let mut width = ((area as f64).sqrt() * 1.15) as u32;
    width = width.max(widest).min(opts.max_width.max(widest));
    if opts.power_of_two {
        width = width.next_power_of_two();
    }
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(entries[i].px.height()));
    let (mut x, mut y, mut shelf) = (opts.padding, opts.padding, 0u32);
    for &i in &order {
        let (w, h) = (entries[i].px.width() + opts.extrude * 2, entries[i].px.height() + opts.extrude * 2);
        if x + w + opts.padding > width && x > opts.padding {
            x = opts.padding;
            y += shelf + opts.padding;
            shelf = 0;
        }
        entries[i].pos = (x + opts.extrude, y + opts.extrude);
        x += w + opts.padding;
        shelf = shelf.max(h);
    }
    let mut height = y + shelf + opts.padding;
    if opts.power_of_two {
        height = height.next_power_of_two();
    }
    let mut image = sk::Pixmap::new(width.max(1), height.max(1)).ok_or("atlas too large")?;
    let mut frames = Map::new();
    let mut anims: Map<String, Value> = Map::new();
    for e in &entries {
        let (px, py) = e.pos;
        if opts.extrude > 0 {
            // smear border pixels outward
            let ex = opts.extrude as i32;
            for (dx, dy) in [(-ex, 0), (ex, 0), (0, -ex), (0, ex), (-ex, -ex), (ex, ex), (-ex, ex), (ex, -ex)] {
                image.draw_pixmap(px as i32 + dx, py as i32 + dy, e.px.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
            }
        }
        image.draw_pixmap(px as i32, py as i32, e.px.as_ref(), &sk::PixmapPaint { blend_mode: sk::BlendMode::Source, ..Default::default() }, sk::Transform::identity(), None);
        let (tw, th) = (e.px.width(), e.px.height());
        frames.insert(
            e.name.clone(),
            json!({
                "frame": {"x": px, "y": py, "w": tw, "h": th},
                "rotated": false,
                "trimmed": tw != e.source.0 || th != e.source.1,
                "spriteSourceSize": {"x": e.trim.0, "y": e.trim.1, "w": tw, "h": th},
                "sourceSize": {"w": e.source.0, "h": e.source.1},
                "pivot": {"x": e.pivot[0], "y": e.pivot[1]},
            }),
        );
        if let Some(b) = frame_base(&e.name) {
            anims.entry(b).or_insert_with(|| json!([])).as_array_mut().unwrap().push(json!(e.name));
        }
    }
    for v in anims.values_mut() {
        v.as_array_mut().unwrap().sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    let json = json!({
        "frames": frames,
        "animations": anims,
        "meta": {
            "app": "https://github.com/UXCentury/open-sprite-lab",
            "version": env!("CARGO_PKG_VERSION"),
            "image": image_name,
            "format": "RGBA8888",
            "size": {"w": width, "h": height},
            "scale": opts.scale.to_string(),
        }
    });
    Ok(Atlas { image, json })
}
