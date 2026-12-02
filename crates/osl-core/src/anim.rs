//! Frame-by-frame animation.
//!
//! An animation is the set of sprites named `<base>_NN` (`walk_01`, `walk_02`, …), the same
//! grouping the atlas packer writes to `animations`. Each frame (a drawing) can be held for
//! several timeline frames ([`Sprite::hold`]); the timeline runs at the animation's
//! [`AnimSettings::fps`]. Reordering renames the frames so the numbers always match the order.
//!
//! Export: [`encode_gif`] / [`encode_apng`] (or [`export`], which picks by file extension).

use crate::model::*;
use crate::render;
use serde::{Deserialize, Serialize};
use tiny_skia as sk;

type R<T> = Result<T, String>;

/// How playback continues after the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    #[default]
    Loop,
    /// 1 2 3 4 3 2 1 2 …
    PingPong,
    /// Play once and stop on the last frame.
    Once,
}

impl LoopMode {
    pub const ALL: [LoopMode; 3] = [LoopMode::Loop, LoopMode::PingPong, LoopMode::Once];
    pub fn label(self) -> &'static str {
        match self {
            LoopMode::Loop => "Loop",
            LoopMode::PingPong => "Ping-pong",
            LoopMode::Once => "Once",
        }
    }
    pub fn parse(s: &str) -> Option<LoopMode> {
        match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "loop" | "repeat" => Some(LoopMode::Loop),
            "ping_pong" | "pingpong" | "bounce" => Some(LoopMode::PingPong),
            "once" | "none" => Some(LoopMode::Once),
            _ => None,
        }
    }
}

/// Playback settings of one animation, stored in [`Project::animations`] by base name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimSettings {
    #[serde(default = "default_fps")]
    pub fps: f32,
    #[serde(default, rename = "loop")]
    pub mode: LoopMode,
}

fn default_fps() -> f32 {
    12.0
}

impl Default for AnimSettings {
    fn default() -> Self {
        AnimSettings { fps: default_fps(), mode: LoopMode::Loop }
    }
}

/// `walk_07` → `("walk", 7, 2)`: base, frame number, digit count. None if the name has no
/// `_<digits>` suffix.
pub fn split_frame_name(name: &str) -> Option<(&str, u32, usize)> {
    let (base, num) = name.rsplit_once('_')?;
    if base.is_empty() || num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((base, num.parse().unwrap_or(u32::MAX), num.len()))
}

/// The animation a sprite name belongs to: `walk_07` → `walk`.
pub fn frame_base(name: &str) -> Option<&str> {
    split_frame_name(name).map(|(b, _, _)| b)
}

/// `walk`, 3 of 12 frames → `walk_03` (at least two digits, more for 100+ frames).
pub fn frame_name(base: &str, number: usize, total: usize) -> String {
    let digits = total.max(number).to_string().len().max(2);
    format!("{base}_{number:0digits$}")
}

/// Ids of the frames of `base`, in playback order (by frame number; ties keep project order).
pub fn frame_ids(p: &Project, base: &str) -> Vec<String> {
    let mut v: Vec<(u32, usize, &str)> = p
        .sprites
        .iter()
        .enumerate()
        .filter_map(|(i, s)| split_frame_name(&s.name).filter(|(b, _, _)| *b == base).map(|(_, n, _)| (n, i, s.id.as_str())))
        .collect();
    v.sort();
    v.into_iter().map(|(_, _, id)| id.to_string()).collect()
}

/// Every animation in the project: (base, frame ids), ordered by where its first frame is.
pub fn animations(p: &Project) -> Vec<(String, Vec<String>)> {
    let mut bases: Vec<&str> = vec![];
    for s in &p.sprites {
        if let Some(b) = frame_base(&s.name) {
            if !bases.contains(&b) {
                bases.push(b);
            }
        }
    }
    bases.into_iter().map(|b| (b.to_string(), frame_ids(p, b))).collect()
}

/// The animation (base, frame ids, index of this sprite) a sprite is a frame of.
pub fn frame_of(p: &Project, sprite_id: &str) -> Option<(String, Vec<String>, usize)> {
    let s = p.sprite(sprite_id).ok()?;
    let base = frame_base(&s.name)?.to_string();
    let ids = frame_ids(p, &base);
    let i = ids.iter().position(|x| x == sprite_id)?;
    Some((base, ids, i))
}

pub fn settings(p: &Project, base: &str) -> AnimSettings {
    p.animations.get(base).cloned().unwrap_or_default()
}

/// How many timeline frames a drawing is held for (≥ 1).
pub fn hold(s: &Sprite) -> u32 {
    s.hold.unwrap_or(1).max(1)
}

pub fn set_hold(p: &mut Project, sprite_id: &str, hold: u32) -> R<()> {
    let s = p.sprite_mut(sprite_id)?;
    s.hold = (hold > 1).then_some(hold.min(999));
    Ok(())
}

/// Make `ids` the frames of `base` in this order: renames them `<base>_01..` and moves them
/// into the project slots the frames already used, so the sprite list reads in order too.
/// Sprites in `ids` that were not frames of `base` yet join it.
pub fn set_order(p: &mut Project, base: &str, ids: &[String]) -> R<()> {
    for id in ids {
        p.sprite(id)?;
    }
    let mut slots: Vec<usize> = p
        .sprites
        .iter()
        .enumerate()
        .filter(|(_, s)| ids.contains(&s.id) || frame_base(&s.name) == Some(base))
        .map(|(i, _)| i)
        .collect();
    slots.sort_unstable();
    // frames of `base` not listed keep their place after the listed ones
    let mut order: Vec<String> = ids.to_vec();
    for id in frame_ids(p, base) {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    let total = order.len();
    let mut moved: Vec<Sprite> = order.iter().map(|id| p.sprite(id).cloned()).collect::<R<_>>()?;
    for (n, s) in moved.iter_mut().enumerate() {
        s.name = frame_name(base, n + 1, total);
    }
    for (slot, s) in slots.into_iter().zip(moved) {
        p.sprites[slot] = s;
    }
    Ok(())
}

/// Renumber `base`'s frames 01.. in their current order (closes gaps after a delete).
pub fn renumber(p: &mut Project, base: &str) -> R<()> {
    let ids = frame_ids(p, base);
    set_order(p, base, &ids)
}

/// Move the frame at `from` to `to` (indices in playback order) and renumber.
pub fn move_frame(p: &mut Project, base: &str, from: usize, to: usize) -> R<()> {
    let mut ids = frame_ids(p, base);
    if from >= ids.len() {
        return Err(format!("'{base}' has no frame {}", from + 1));
    }
    let id = ids.remove(from);
    ids.insert(to.min(ids.len()), id);
    set_order(p, base, &ids)
}

/// Insert a frame into `base` at playback index `at` (clamped; `usize::MAX` = at the end).
/// `copy_of` duplicates that sprite (any sprite, fresh ids); None adds a blank frame the size
/// of the animation's first frame (or `size`) with one empty layer. Returns the new sprite id.
pub fn insert_frame(p: &mut Project, base: &str, at: usize, copy_of: Option<&str>, size: Option<(u32, u32)>) -> R<String> {
    if base.trim().is_empty() {
        return Err("animation name is empty".into());
    }
    let mut ids = frame_ids(p, base);
    let new_id = match copy_of {
        Some(src) => {
            let (nid, _) = p.duplicate(src, [0.0, 0.0])?;
            nid
        }
        None => {
            let (w, h) = match ids.first() {
                Some(f) => p.sprite(f).map(|s| (s.width, s.height))?,
                None => size.unwrap_or((256, 256)),
            };
            let nid = p.add_sprite("frame", w, h);
            p.add_layer(&nid, "Layer 1")?;
            // keep the frames together: right after the last one
            if let Some(last) = ids.last() {
                let li = p.sprites.iter().position(|s| &s.id == last).unwrap();
                let s = p.sprites.pop().unwrap();
                p.sprites.insert(li + 1, s);
            }
            nid
        }
    };
    // a copy may come from another animation; it takes the hold of its source, nothing else
    ids.insert(at.min(ids.len()), new_id.clone());
    set_order(p, base, &ids)?;
    Ok(new_id)
}

/// Delete a frame and renumber the rest.
pub fn delete_frame(p: &mut Project, sprite_id: &str) -> R<()> {
    let base = p.sprite(sprite_id)?.name.clone();
    p.delete(sprite_id)?;
    if let Some(b) = frame_base(&base) {
        let b = b.to_string();
        renumber(p, &b)?;
    }
    Ok(())
}

/// Turn a single sprite into frame 1 of an animation named after it (`hero` → `hero_01`).
/// Returns the base name.
pub fn start_animation(p: &mut Project, sprite_id: &str) -> R<String> {
    let s = p.sprite_mut(sprite_id)?;
    if let Some(b) = frame_base(&s.name) {
        return Ok(b.to_string());
    }
    let base = s.name.trim().replace(char::is_whitespace, "_");
    let base = if base.is_empty() { "anim".to_string() } else { base };
    s.name = frame_name(&base, 1, 1);
    Ok(base)
}

// ---------------------------------------------------------------- playback

/// One step of playback: which frame (index into the frame list) and for how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub frame: usize,
    pub ms: f64,
}

/// The playback sequence of an animation: frames with their hold times, ping-pong expanded
/// (`1 2 3 4` → `1 2 3 4 3 2`). Loops end where they restart.
pub fn sequence(p: &Project, base: &str) -> Vec<Step> {
    let ids = frame_ids(p, base);
    let holds: Vec<u32> = ids.iter().map(|id| p.sprite(id).map(hold).unwrap_or(1)).collect();
    sequence_of(&holds, &settings(p, base))
}

/// [`sequence`] from hold counts.
pub fn sequence_of(holds: &[u32], st: &AnimSettings) -> Vec<Step> {
    let frame_ms = 1000.0 / st.fps.clamp(0.1, 240.0) as f64;
    let mut order: Vec<usize> = (0..holds.len()).collect();
    if st.mode == LoopMode::PingPong && holds.len() > 2 {
        order.extend((1..holds.len() - 1).rev());
    }
    order.into_iter().map(|i| Step { frame: i, ms: holds[i].max(1) as f64 * frame_ms }).collect()
}

/// GIF frame delays (centiseconds) for step durations in ms. Rounds on the running total so a
/// 12 fps loop doesn't drift (8, 9, 8, …), and keeps every delay ≥ 2 cs: browsers play
/// shorter delays at 10 cs.
pub fn gif_delays(ms: &[f64]) -> Vec<u16> {
    let mut t = 0.0;
    let mut prev = 0i64;
    ms.iter()
        .map(|d| {
            t += d;
            let end = (t / 10.0).round() as i64;
            let cs = (end - prev).max(2);
            prev += cs;
            cs.min(u16::MAX as i64) as u16
        })
        .collect()
}

// ---------------------------------------------------------------- export

/// One rendered frame: straight-alpha RGBA, all frames the same size.
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub ms: f64,
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub scale: f32,
    /// Matte under every frame. GIF has 1-bit transparency, so soft edges (glows, AA) need one
    /// to look right on a known background; None keeps it transparent.
    pub background: Option<Color>,
    /// Override the animation's stored fps / loop mode.
    pub fps: Option<f32>,
    pub mode: Option<LoopMode>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { scale: 1.0, background: None, fps: None, mode: None }
    }
}

/// Render the playback sequence of `base`: each step is a frame with its duration. Frames of
/// different sizes are centered on a canvas that fits them all.
pub fn render_frames(p: &Project, base: &str, opts: &ExportOptions) -> R<Vec<RgbaFrame>> {
    let ids = frame_ids(p, base);
    if ids.is_empty() {
        return Err(format!("no frames named {base}_NN"));
    }
    let mut st = settings(p, base);
    if let Some(f) = opts.fps {
        st.fps = f;
    }
    if let Some(m) = opts.mode {
        st.mode = m;
    }
    let sprites: Vec<&Sprite> = ids.iter().map(|id| p.sprite(id)).collect::<R<_>>()?;
    let holds: Vec<u32> = sprites.iter().map(|s| hold(s)).collect();
    let scale = opts.scale.clamp(0.05, 16.0);
    let pms: Vec<sk::Pixmap> = sprites.iter().map(|s| render::render_sprite_hq(s, scale)).collect();
    let w = pms.iter().map(|m| m.width()).max().unwrap_or(1);
    let h = pms.iter().map(|m| m.height()).max().unwrap_or(1);
    let rendered: Vec<Vec<u8>> = pms
        .iter()
        .map(|pm| {
            let mut canvas = sk::Pixmap::new(w, h).ok_or("frame too large")?;
            if let Some(bg) = opts.background {
                let c = bg.0;
                canvas.fill(sk::Color::from_rgba8(c[0], c[1], c[2], c[3]));
            }
            let (dx, dy) = (((w - pm.width()) / 2) as i32, ((h - pm.height()) / 2) as i32);
            canvas.draw_pixmap(dx, dy, pm.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
            Ok(canvas.pixels().iter().flat_map(|px| {
                let c = px.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            }).collect())
        })
        .collect::<R<_>>()?;
    Ok(sequence_of(&holds, &st)
        .into_iter()
        .map(|s| RgbaFrame { width: w, height: h, rgba: rendered[s.frame].clone(), ms: s.ms })
        .collect())
}

/// Animated GIF. `once` plays a single time; otherwise it loops forever.
pub fn encode_gif(frames: &[RgbaFrame], once: bool) -> R<Vec<u8>> {
    let f0 = frames.first().ok_or("no frames")?;
    let (w, h) = (u16::try_from(f0.width).map_err(|_| "GIF is limited to 65535 px")?, u16::try_from(f0.height).map_err(|_| "GIF is limited to 65535 px")?);
    let delays = gif_delays(&frames.iter().map(|f| f.ms).collect::<Vec<_>>());
    let mut out = vec![];
    {
        let mut enc = gif::Encoder::new(&mut out, w, h, &[]).map_err(|e| e.to_string())?;
        if !once {
            enc.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
        }
        for (f, delay) in frames.iter().zip(delays) {
            // 1-bit alpha: half-covered pixels count as opaque
            let mut px = f.rgba.clone();
            for c in px.chunks_exact_mut(4) {
                if c[3] < 128 {
                    c.copy_from_slice(&[0, 0, 0, 0]);
                }
            }
            let mut frame = gif::Frame::from_rgba_speed(w, h, &mut px, 10);
            frame.delay = delay;
            // clear to transparent between frames, or transparent areas would show the last one
            frame.dispose = gif::DisposalMethod::Background;
            enc.write_frame(&frame).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

/// Animated PNG (full 8-bit alpha). `once` plays a single time; otherwise it loops forever.
pub fn encode_apng(frames: &[RgbaFrame], once: bool) -> R<Vec<u8>> {
    let f0 = frames.first().ok_or("no frames")?;
    let mut out = vec![];
    {
        let mut enc = png::Encoder::new(&mut out, f0.width, f0.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(frames.len() as u32, if once { 1 } else { 0 }).map_err(|e| e.to_string())?;
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        for f in frames {
            let ms = f.ms.round().clamp(1.0, u16::MAX as f64) as u16;
            w.set_frame_delay(ms, 1000).map_err(|e| e.to_string())?;
            w.set_dispose_op(png::DisposeOp::Background).map_err(|e| e.to_string())?;
            w.set_blend_op(png::BlendOp::Source).map_err(|e| e.to_string())?;
            w.write_image_data(&f.rgba).map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Export `base` as an animated GIF (`.gif`) or APNG (`.png` / `.apng`), picked by extension.
/// Returns (bytes, number of frames written).
pub fn export(p: &Project, base: &str, path: &std::path::Path, opts: &ExportOptions) -> R<(Vec<u8>, usize)> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let frames = render_frames(p, base, opts)?;
    let once = opts.mode.unwrap_or(settings(p, base).mode) == LoopMode::Once;
    let bytes = match ext.as_str() {
        "gif" => encode_gif(&frames, once)?,
        "png" | "apng" => encode_apng(&frames, once)?,
        _ => return Err(format!("unknown animation format '.{ext}': use .gif or .png (APNG)")),
    };
    Ok((bytes, frames.len()))
}

/// [`export`] and write the file.
pub fn export_file(p: &Project, base: &str, path: &std::path::Path, opts: &ExportOptions) -> R<usize> {
    let (bytes, n) = export(p, base, path, opts)?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(p: &Project, base: &str) -> Vec<String> {
        frame_ids(p, base).iter().map(|id| p.sprite(id).unwrap().name.clone()).collect()
    }

    fn anim(n: usize) -> (Project, Vec<String>) {
        let mut p = Project::new("t");
        p.add_sprite("bg", 8, 8);
        let ids = (1..=n).map(|i| p.add_sprite(&format!("run_{i:02}"), 16, 16)).collect();
        (p, ids)
    }

    #[test]
    fn grouping() {
        let mut p = Project::new("t");
        for n in ["walk_02", "hero", "walk_10", "walk_01", "jump_1", "my_walk_03", "walk_", "_05"] {
            p.add_sprite(n, 8, 8);
        }
        assert_eq!(split_frame_name("walk_07"), Some(("walk", 7, 2)));
        assert_eq!(frame_base("my_walk_03"), Some("my_walk"));
        assert_eq!(frame_base("walk_"), None);
        assert_eq!(frame_base("_05"), None);
        assert_eq!(names(&p, "walk"), ["walk_01", "walk_02", "walk_10"]);
        let a = animations(&p);
        assert_eq!(a.iter().map(|(b, f)| (b.as_str(), f.len())).collect::<Vec<_>>(), [("walk", 3), ("jump", 1), ("my_walk", 1)]);
        assert_eq!(frame_name("x", 3, 120), "x_003");
    }

    #[test]
    fn reorder_renames_and_regroups() {
        let (mut p, ids) = anim(4);
        move_frame(&mut p, "run", 0, 3).unwrap();
        assert_eq!(frame_ids(&p, "run"), [ids[1].clone(), ids[2].clone(), ids[3].clone(), ids[0].clone()]);
        assert_eq!(names(&p, "run"), ["run_01", "run_02", "run_03", "run_04"]);
        // the sprite list follows the new order, in the same slots
        assert_eq!(p.sprites[0].name, "bg");
        assert_eq!(p.sprites.iter().skip(1).map(|s| s.id.clone()).collect::<Vec<_>>(), frame_ids(&p, "run"));
        move_frame(&mut p, "run", 3, 1).unwrap();
        assert_eq!(frame_ids(&p, "run"), [ids[1].clone(), ids[0].clone(), ids[2].clone(), ids[3].clone()]);
    }

    #[test]
    fn insert_duplicate_delete() {
        let (mut p, ids) = anim(3);
        let blank = insert_frame(&mut p, "run", 1, None, None).unwrap();
        assert_eq!(frame_ids(&p, "run"), [ids[0].clone(), blank.clone(), ids[1].clone(), ids[2].clone()]);
        assert_eq!(p.sprite(&blank).unwrap().layers.len(), 1);
        assert_eq!((p.sprite(&blank).unwrap().width, p.sprite(&blank).unwrap().height), (16, 16));
        set_hold(&mut p, &ids[2], 3).unwrap();
        let copy = insert_frame(&mut p, "run", usize::MAX, Some(&ids[2]), None).unwrap();
        assert_eq!(names(&p, "run"), ["run_01", "run_02", "run_03", "run_04", "run_05"]);
        assert_eq!(p.sprite(&copy).unwrap().hold, Some(3));
        delete_frame(&mut p, &blank).unwrap();
        assert_eq!(frame_ids(&p, "run"), [ids[0].clone(), ids[1].clone(), ids[2].clone(), copy.clone()]);
        assert_eq!(names(&p, "run"), ["run_01", "run_02", "run_03", "run_04"]);
        // ids stay unique
        let mut all: Vec<_> = p.sprites.iter().flat_map(|s| std::iter::once(s.id.clone()).chain(s.layers.iter().map(|l| l.id.clone()))).collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n);
        // a lone sprite starts an animation
        let solo = p.add_sprite("hero idle", 8, 8);
        assert_eq!(start_animation(&mut p, &solo).unwrap(), "hero_idle");
        assert_eq!(p.sprite(&solo).unwrap().name, "hero_idle_01");
    }

    #[test]
    fn sequence_and_delays() {
        let st = AnimSettings { fps: 10.0, mode: LoopMode::PingPong };
        let s = sequence_of(&[1, 2, 1, 1], &st);
        assert_eq!(s.iter().map(|s| s.frame).collect::<Vec<_>>(), [0, 1, 2, 3, 2, 1]);
        assert_eq!(s[1].ms, 200.0);
        // 12 fps: 83.3 ms → 8/9 cs alternating, total exact
        let d = gif_delays(&[1000.0 / 12.0; 12]);
        assert_eq!(d.iter().map(|&x| x as u32).sum::<u32>(), 100);
        assert!(d.iter().all(|&x| x == 8 || x == 9));
        assert_eq!(gif_delays(&[5.0, 5.0]), [2, 2]);
    }

    #[test]
    fn backward_compatible() {
        let (mut p, ids) = anim(2);
        let old = p.to_json();
        assert!(!old.contains("hold") && !old.contains("animations"));
        set_hold(&mut p, &ids[0], 2).unwrap();
        p.animations.insert("run".into(), AnimSettings { fps: 8.0, mode: LoopMode::Once });
        let back = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
        assert!(p.to_json().contains("\"loop\": \"once\""));
    }

    /// Decode a GIF: (frame count, delays, loops forever).
    fn read_gif(bytes: &[u8]) -> (usize, Vec<u16>, (u16, u16)) {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        let mut d = opts.read_info(bytes).unwrap();
        let size = (d.width(), d.height());
        let mut delays = vec![];
        while let Some(f) = d.read_next_frame().unwrap() {
            delays.push(f.delay);
        }
        (delays.len(), delays, size)
    }

    fn drawn(n: usize) -> Project {
        let (mut p, ids) = anim(n);
        for (i, id) in ids.iter().enumerate() {
            p.add_item(id, "dot", Shape::Ellipse { rx: 4.0, ry: 4.0 }, Some(Style { fill: Some(Paint::solid(Color::rgba(200, 40, 40, 255))), ..Default::default() }), Transform::at(4.0 + i as f32 * 2.0, 8.0)).unwrap();
        }
        p
    }

    #[test]
    fn gif_frames_and_delays() {
        let mut p = drawn(3);
        let ids = frame_ids(&p, "run");
        set_hold(&mut p, &ids[1], 3).unwrap();
        p.animations.insert("run".into(), AnimSettings { fps: 10.0, mode: LoopMode::Loop });
        let (bytes, n) = export(&p, "run", "a.gif".as_ref(), &ExportOptions::default()).unwrap();
        assert_eq!(n, 3);
        let (count, delays, size) = read_gif(&bytes);
        assert_eq!((count, delays, size), (3, vec![10, 30, 10], (16, 16)));
        // ping-pong at 2x, overriding the stored settings
        let opts = ExportOptions { scale: 2.0, mode: Some(LoopMode::PingPong), fps: Some(20.0), ..Default::default() };
        let (bytes, n) = export(&p, "run", "a.gif".as_ref(), &opts).unwrap();
        assert_eq!(n, 4);
        let (count, delays, size) = read_gif(&bytes);
        assert_eq!((count, delays, size), (4, vec![5, 15, 5, 15], (32, 32)));
        // the drawn dot shows, the corners stay transparent
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let mut d = o.read_info(&bytes[..]).unwrap();
        let f = d.read_next_frame().unwrap().unwrap();
        let px = |x: usize, y: usize| &f.buffer[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(px(0, 0)[3], 0);
        assert!(px(8, 16)[0] > 150 && px(8, 16)[3] == 255, "{:?}", px(8, 16));
    }

    #[test]
    fn apng_frames_and_delays() {
        let mut p = drawn(2);
        let ids = frame_ids(&p, "run");
        set_hold(&mut p, &ids[0], 2).unwrap();
        let (bytes, n) = export(&p, "run", "a.png".as_ref(), &ExportOptions { mode: Some(LoopMode::Once), ..Default::default() }).unwrap();
        assert_eq!(n, 2);
        let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let ac = r.info().animation_control.unwrap();
        assert_eq!((ac.num_frames, ac.num_plays), (2, 1));
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let mut delays = vec![];
        for _ in 0..2 {
            r.next_frame(&mut buf).unwrap();
            let fc = r.info().frame_control.unwrap();
            delays.push((fc.delay_num, fc.delay_den));
        }
        // 12 fps default: hold 2 → 167 ms, hold 1 → 83 ms
        assert_eq!(delays, [(167, 1000), (83, 1000)]);
        assert!(export(&p, "nope", "a.gif".as_ref(), &ExportOptions::default()).is_err());
        assert!(export(&p, "run", "a.webp".as_ref(), &ExportOptions::default()).is_err());
    }
}
