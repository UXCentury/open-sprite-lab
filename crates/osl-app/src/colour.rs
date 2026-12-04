//! Colour tools in the style of a paint app's colour palettes: an HSV wheel with a
//! saturation/value triangle, HSV / RGB / alpha sliders, a hex field, main and sub colours
//! (main = brush colour, sub = shape fill), saved swatch sets, recent colours and the canvas
//! colour sampler used by the Eyedropper tool and Alt-picking.
//!
//! Swatch sets and recent colours are per user, not per project: they live in
//! `<config dir>/openspritelab/colours.json` (see [`config_path`]).

use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;
use osl_core::tiny_skia::Pixmap;
use osl_core::Color;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const ACCENT: Color32 = Color32::from_rgb(240, 138, 75);
/// How many recently used colours are kept.
pub const RECENT_MAX: usize = 16;

// ------------------------------------------------------------ conversions

/// RGB (0..=1 each) to HSV: hue in degrees 0..360, saturation and value 0..=1.
/// Greys get hue 0 and saturation 0.
pub fn rgb_to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    [h.rem_euclid(360.0), s, max]
}

/// HSV (hue in degrees, any range; s, v 0..=1) to RGB 0..=1.
pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let h6 = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// Strict hex parser for the hex field: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, the `#` optional.
pub fn parse_hex(s: &str) -> Option<Color> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let nib = |i: usize| u8::from_str_radix(&s[i..i + 1], 16).ok().map(|v| v * 17);
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    match s.len() {
        3 => Some(Color([nib(0)?, nib(1)?, nib(2)?, 255])),
        4 => Some(Color([nib(0)?, nib(1)?, nib(2)?, nib(3)?])),
        6 => Some(Color([byte(0)?, byte(2)?, byte(4)?, 255])),
        8 => Some(Color([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
        _ => None,
    }
}

/// Hex field parser that also accepts the colour names `Color::parse` knows.
fn parse_any(s: &str) -> Option<Color> {
    parse_hex(s).or_else(|| Color::parse(s))
}

/// A colour in HSV with alpha. Kept as HSV so the hue survives greys and black while editing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsva {
    /// degrees 0..360
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: f32,
}

impl Hsva {
    pub fn from_color(c: Color) -> Self {
        let [r, g, b, a] = c.f32();
        let [h, s, v] = rgb_to_hsv([r, g, b]);
        Hsva { h, s, v, a }
    }

    pub fn to_color(self) -> Color {
        let [r, g, b] = hsv_to_rgb([self.h, self.s, self.v]);
        let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color([q(r), q(g), q(b), q(self.a)])
    }

    pub fn hex(self) -> String {
        self.to_color().to_hex()
    }

    pub fn color32(self) -> Color32 {
        let [r, g, b, a] = self.to_color().0;
        Color32::from_rgba_unmultiplied(r, g, b, a)
    }

    /// Take on colour `c`, keeping the current hue when `c` is a grey (and the saturation
    /// when it is black) so the wheel doesn't jump back to red.
    pub fn adopt(&mut self, c: Color) {
        let n = Hsva::from_color(c);
        if n.to_color() == self.to_color() {
            return;
        }
        let grey = n.s <= 0.0;
        let black = n.v <= 0.0;
        self.h = if grey { self.h } else { n.h };
        self.s = if black { self.s } else { n.s };
        self.v = n.v;
        self.a = n.a;
    }
}


fn hue32(h: f32) -> Color32 {
    Hsva { h, s: 1.0, v: 1.0, a: 1.0 }.color32()
}

// ------------------------------------------------------------ canvas sampling

/// The colour of the rendered sprite at sprite coordinate `sp` (opaque, un-premultiplied), or
/// None outside the sprite or on fully transparent pixels. `scale` is the render's pixels per
/// sprite unit.
pub fn sample(pm: &Pixmap, scale: f32, sp: [f32; 2]) -> Option<String> {
    let (x, y) = ((sp[0] * scale).floor() as i64, (sp[1] * scale).floor() as i64);
    if x < 0 || y < 0 || x as u32 >= pm.width() || y as u32 >= pm.height() {
        return None;
    }
    let i = ((y as u32 * pm.width() + x as u32) * 4) as usize;
    let d = &pm.data()[i..i + 4];
    if d[3] == 0 {
        return None;
    }
    let un = |v: u8| ((v as f32 * 255.0 / d[3] as f32).round().min(255.0)) as u8;
    Some(Color([un(d[0]), un(d[1]), un(d[2]), 255]).to_hex())
}

/// The rendered sprite's pixel at sprite coordinate `sp`, un-premultiplied RGBA (alpha kept),
/// or None outside the sprite.
pub fn sample_rgba(pm: &Pixmap, scale: f32, sp: [f32; 2]) -> Option<[u8; 4]> {
    let (x, y) = ((sp[0] * scale).floor() as i64, (sp[1] * scale).floor() as i64);
    if x < 0 || y < 0 || x as u32 >= pm.width() || y as u32 >= pm.height() {
        return None;
    }
    let i = ((y as u32 * pm.width() + x as u32) * 4) as usize;
    let d = &pm.data()[i..i + 4];
    if d[3] == 0 {
        return Some([0, 0, 0, 0]);
    }
    let un = |v: u8| ((v as f32 * 255.0 / d[3] as f32).round().min(255.0)) as u8;
    Some([un(d[0]), un(d[1]), un(d[2]), d[3]])
}

/// Cells across the loupe (odd: the middle one is the pixel that gets picked).
const LOUPE_CELLS: i32 = 11;
const LOUPE_CELL: f32 = 10.0;

/// Colour-picking loupe: the sprite pixels around the cursor magnified in a ring, a grid, the
/// picked pixel outlined in the middle, and its hex under it. `pixel(dx, dy)` gives the sprite
/// pixel that many pixels away from the one under the cursor (None: outside the sprite).
pub fn draw_loupe(painter: &egui::Painter, at: Pos2, pixel: impl Fn(i32, i32) -> Option<[u8; 4]>) {
    let half = LOUPE_CELLS / 2;
    let r = LOUPE_CELLS as f32 * LOUPE_CELL / 2.0;
    // up and to the right of the cursor, flipped when it would leave the canvas
    let clip = painter.clip_rect();
    let mut c = at + Vec2::new(r + 22.0, -(r + 22.0));
    if c.x + r + 4.0 > clip.right() {
        c.x = at.x - r - 22.0;
    }
    if c.y - r - 4.0 < clip.top() {
        c.y = at.y + r + 22.0;
    }
    painter.circle_filled(c + Vec2::new(0.0, 3.0), r + 3.0, Color32::from_black_alpha(90));
    let checker = |x: i32, y: i32| if (x + y) % 2 == 0 { Color32::from_gray(204) } else { Color32::from_gray(255) };
    for dy in -half..=half {
        for dx in -half..=half {
            let cell = Rect::from_min_size(c + Vec2::new((dx as f32 - 0.5) * LOUPE_CELL, (dy as f32 - 0.5) * LOUPE_CELL), Vec2::splat(LOUPE_CELL));
            // only cells inside the ring
            if cell.center().distance(c) > r - 1.0 {
                continue;
            }
            let col = match pixel(dx, dy) {
                None => Color32::from_gray(38),
                Some([r_, g, b, a]) => {
                    let bg = checker(dx, dy);
                    let mix = |f: u8, k: u8| ((f as u32 * a as u32 + k as u32 * (255 - a as u32)) / 255) as u8;
                    Color32::from_rgb(mix(r_, bg.r()), mix(g, bg.g()), mix(b, bg.b()))
                }
            };
            painter.rect_filled(cell, 0.0, col);
            painter.rect_stroke(cell, 0.0, Stroke::new(0.5, Color32::from_black_alpha(40)), egui::StrokeKind::Inside);
        }
    }
    // the picked pixel
    let mid = Rect::from_center_size(c, Vec2::splat(LOUPE_CELL));
    painter.rect_stroke(mid, 0.0, Stroke::new(1.5, Color32::BLACK), egui::StrokeKind::Outside);
    painter.rect_stroke(mid.expand(1.5), 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Outside);
    painter.circle_stroke(c, r, Stroke::new(3.0, Color32::WHITE));
    painter.circle_stroke(c, r + 1.5, Stroke::new(1.0, Color32::BLACK));
    // the colour and its hex
    let label = match pixel(0, 0) {
        Some([_, _, _, 0]) => "transparent".to_string(),
        Some([r_, g, b, _]) => format!("#{r_:02x}{g:02x}{b:02x}"),
        None => "outside".to_string(),
    };
    let tag = Rect::from_center_size(c + Vec2::new(0.0, r + 14.0), Vec2::new(92.0, 20.0));
    painter.rect_filled(tag, 5.0, Color32::from_gray(28));
    painter.rect_stroke(tag, 5.0, Stroke::new(1.0, Color32::from_gray(80)), egui::StrokeKind::Inside);
    if let Some([r_, g, b, _]) = pixel(0, 0).filter(|p| p[3] > 0) {
        let sw = Rect::from_center_size(tag.left_center() + Vec2::new(12.0, 0.0), Vec2::splat(12.0));
        painter.rect_filled(sw, 2.0, Color32::from_rgb(r_, g, b));
    }
    painter.text(tag.center() + Vec2::new(8.0, 0.0), egui::Align2::CENTER_CENTER, label, egui::FontId::monospace(11.5), Color32::from_gray(225));
    // crosshair at the hotspot
    for (d0, d1) in [(Vec2::new(-9.0, 0.0), Vec2::new(-3.0, 0.0)), (Vec2::new(3.0, 0.0), Vec2::new(9.0, 0.0)), (Vec2::new(0.0, -9.0), Vec2::new(0.0, -3.0)), (Vec2::new(0.0, 3.0), Vec2::new(0.0, 9.0))] {
        painter.line_segment([at + d0, at + d1], Stroke::new(3.0, Color32::BLACK));
        painter.line_segment([at + d0, at + d1], Stroke::new(1.5, Color32::WHITE));
    }
}

// ------------------------------------------------------------ swatches + persistence

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SwatchSet {
    pub name: String,
    pub colors: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Config {
    #[serde(default)]
    sets: Vec<SwatchSet>,
    #[serde(default)]
    recent: Vec<String>,
    #[serde(default)]
    current_set: usize,
}

fn set(name: &str, colors: &[&str]) -> SwatchSet {
    SwatchSet { name: name.into(), colors: colors.iter().map(|s| s.to_string()).collect() }
}

/// Built-in swatch sets for game art: hue-shifted ramps (shadows lean cool/purple, lights lean
/// warm/yellow), metals, gems, skin tones and neutrals.
pub fn default_sets() -> Vec<SwatchSet> {
    vec![
        set("Game art", &[
            // warm ramp: deep red-brown → orange → cream
            "#2b0f1e", "#5a1a2a", "#8c2e2a", "#c04a2a", "#e07a35", "#f2a94a", "#f9d27a", "#fff1c4",
            // cool ramp: ink navy → teal → ice
            "#0f1030", "#1d2457", "#24438a", "#2a6fb0", "#3a9ecf", "#5fcbe0", "#a2ecef", "#e6fbff",
            // greens: forest → leaf → lime
            "#12261c", "#1d4a2c", "#2c6e35", "#4b9a3a", "#7cc24a", "#b6e06a", "#e6f7a8",
            // gold
            "#3e2408", "#6e4210", "#a8701c", "#d9a42c", "#f3cf4e", "#fff0a0",
            // gems: ruby, sapphire, emerald, amethyst, topaz, aquamarine, diamond
            "#b01a3c", "#2045c0", "#139a5a", "#7d36c4", "#f09a1e", "#4ad6c8", "#e4f6ff",
            // skin tones, deep → light
            "#3b2219", "#5e3826", "#8a5235", "#b07448", "#d39a6a", "#eab98d", "#f6d7b8", "#fde9d9",
            // neutrals
            "#0e0e12", "#2a2a33", "#4a4a55", "#76767f", "#a6a6ad", "#d4d4d8", "#f4f4f5", "#ffffff",
        ]),
        set("Warm ramp", &["#2b0f1e", "#5a1a2a", "#8c2e2a", "#c04a2a", "#e07a35", "#f2a94a", "#f9d27a", "#fff1c4"]),
        set("Cool ramp", &["#0f1030", "#1d2457", "#24438a", "#2a6fb0", "#3a9ecf", "#5fcbe0", "#a2ecef", "#e6fbff"]),
        set("Gold & gems", &[
            "#3e2408", "#6e4210", "#a8701c", "#d9a42c", "#f3cf4e", "#fff0a0",
            "#5e0a1e", "#b01a3c", "#ff5a78", "#0e1f6a", "#2045c0", "#6a9cff",
            "#08452a", "#139a5a", "#5ee09a", "#3a1466", "#7d36c4", "#c48aff",
        ]),
        set("Skin tones", &["#3b2219", "#5e3826", "#8a5235", "#b07448", "#d39a6a", "#eab98d", "#f6d7b8", "#fde9d9"]),
    ]
}

/// Where swatch sets and recent colours are saved: `$OSL_COLOURS` if set, else
/// `<config dir>/openspritelab/colours.json` (XDG_CONFIG_HOME or ~/.config on Linux,
/// ~/Library/Application Support on macOS, %APPDATA% on Windows).
pub fn config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("OSL_COLOURS") {
        return Some(p.into());
    }
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    }?;
    Some(dir.join("openspritelab").join("colours.json"))
}

/// Push `hex` to the front of `recent`, dropping duplicates and keeping at most [`RECENT_MAX`].
pub fn push_recent(recent: &mut Vec<String>, hex: &str) {
    let Some(c) = Color::parse(hex) else { return };
    let hex = c.to_hex();
    recent.retain(|h| Color::parse(h) != Some(c));
    recent.insert(0, hex);
    recent.truncate(RECENT_MAX);
}

// ------------------------------------------------------------ state

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    /// the brush colour
    Main,
    /// the shape fill colour
    Sub,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WheelPart {
    Ring,
    Triangle,
}

pub struct ColourState {
    pub main: Hsva,
    pub sub: Hsva,
    /// which of main/sub the wheel, sliders and swatches edit
    pub active: Slot,
    /// brush / fill strings as last synced, to notice edits made elsewhere (toolbar, eyedropper)
    seen: [String; 2],
    /// main/sub changed here: write them to the brush / fill on the next sync
    push: bool,
    pub recent: Vec<String>,
    pub sets: Vec<SwatchSet>,
    pub current_set: usize,
    renaming: Option<String>,
    hex_text: String,
    drag: Option<WheelPart>,
    path: Option<PathBuf>,
}

impl ColourState {
    /// Start from the editor's brush (main) and fill (sub) colours; loads the swatch config.
    pub fn new(brush: &str, fill: &str) -> Self {
        let path = config_path();
        let cfg: Config = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let sets = if cfg.sets.is_empty() { default_sets() } else { cfg.sets };
        let current_set = cfg.current_set.min(sets.len() - 1);
        let hsva = |s: &str| Hsva::from_color(Color::parse(s).unwrap_or(Color::BLACK));
        ColourState {
            main: hsva(brush),
            sub: hsva(fill),
            active: Slot::Main,
            seen: [brush.to_string(), fill.to_string()],
            push: false,
            recent: cfg.recent,
            sets,
            current_set,
            renaming: None,
            hex_text: String::new(),
            drag: None,
            path,
        }
    }

    fn save(&self) {
        let Some(p) = &self.path else { return };
        let cfg = Config { sets: self.sets.clone(), recent: self.recent.clone(), current_set: self.current_set };
        let r = p.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| std::fs::write(p, serde_json::to_string_pretty(&cfg).unwrap_or_default()));
        if let Err(e) = r {
            eprintln!("colours: can't save {}: {e}", p.display());
        }
    }

    pub fn get(&self, slot: Slot) -> Hsva {
        match slot {
            Slot::Main => self.main,
            Slot::Sub => self.sub,
        }
    }

    fn get_mut(&mut self, slot: Slot) -> &mut Hsva {
        match slot {
            Slot::Main => &mut self.main,
            Slot::Sub => &mut self.sub,
        }
    }

    /// Set a slot to a colour (hex or name); written to the brush / fill on the next sync.
    pub fn set(&mut self, slot: Slot, s: &str) {
        if let Some(c) = parse_any(s) {
            self.get_mut(slot).adopt(c);
            self.push = true;
        }
    }

    /// Swap main and sub (X).
    pub fn swap(&mut self) {
        std::mem::swap(&mut self.main, &mut self.sub);
        self.push = true;
    }

    /// A stroke or shape was committed with this colour: remember it in the recent colours.
    pub fn used(&mut self, hex: &str) {
        let before = self.recent.clone();
        push_recent(&mut self.recent, hex);
        if self.recent != before {
            self.save();
        }
    }

    /// Keep the brush colour = main and the fill colour = sub. Edits made here win; otherwise
    /// a brush / fill changed elsewhere (toolbar, eyedropper, palette) is adopted.
    pub fn sync(&mut self, brush: &mut String, fill: &mut String) {
        if self.push {
            self.push = false;
            *brush = self.main.hex();
            *fill = self.sub.hex();
        } else {
            if *brush != self.seen[0] {
                if let Some(c) = Color::parse(brush) {
                    self.main.adopt(c);
                }
            }
            if *fill != self.seen[1] {
                if let Some(c) = Color::parse(fill) {
                    self.sub.adopt(c);
                }
            }
        }
        self.seen = [brush.clone(), fill.clone()];
    }

    // -------------------------------------------------------- panel

    /// The dockable Colour panel.
    pub fn panel(&mut self, ui: &mut Ui, brush: &mut String, fill: &mut String) {
        self.sync(brush, fill);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            self.main_sub_row(ui);
            ui.add_space(2.0);
            let size = ui.available_width().clamp(120.0, 240.0);
            ui.vertical_centered(|ui| self.wheel(ui, size));
            ui.add_space(2.0);
            self.sliders(ui);
            ui.separator();
            self.recent_ui(ui);
            ui.separator();
            self.swatches_ui(ui);
        });
        self.sync(brush, fill);
    }

    fn main_sub_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
            let sub_r = Rect::from_min_size(rect.min + Vec2::splat(18.0), Vec2::splat(34.0));
            let main_r = Rect::from_min_size(rect.min, Vec2::splat(34.0));
            for (slot, r, tip) in [(Slot::Sub, sub_r, "Sub colour: shape fill (click to edit)"), (Slot::Main, main_r, "Main colour: brush (click to edit)")] {
                let resp = ui.interact(r, ui.scope_id().with(("slot", tip)), Sense::click()).on_hover_text(tip);
                if resp.clicked() {
                    self.active = slot;
                }
                checker(ui.painter(), r, 6.0);
                ui.painter().rect_filled(r, 3.0, self.get(slot).color32());
                let st = if self.active == slot { Stroke::new(2.0, ACCENT) } else { Stroke::new(1.5, Color32::from_gray(20)) };
                ui.painter().rect_stroke(r, 3.0, st, egui::StrokeKind::Outside);
            }
            ui.vertical(|ui| {
                if ui.add(egui::Button::image_and_text(ico(Lucide::ArrowLeftRight, 14.0), "Swap")).on_hover_text("Swap main and sub colours (X)").clicked() {
                    self.swap();
                }
                let what = match self.active {
                    Slot::Main => "Editing main · brush",
                    Slot::Sub => "Editing sub · fill",
                };
                ui.label(egui::RichText::new(what).small().weak());
                ui.label(egui::RichText::new("Alt+click canvas: pick").small().weak())
                    .on_hover_text("Hold Alt with the brush, pen or a shape tool to sample the canvas: brush → main colour, shapes → sub colour");
            });
        });
    }

    fn wheel(&mut self, ui: &mut Ui, size: f32) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
        let c = rect.center();
        let outer = size / 2.0 - 2.0;
        let inner = outer * 0.8;
        let tri_r = inner - 4.0;
        let cur = self.get(self.active);
        // hue increases counter-clockwise from the right (screen y points down)
        let dir = |deg: f32| Vec2::new(deg.to_radians().cos(), -deg.to_radians().sin());
        let verts = [c + dir(cur.h) * tri_r, c + dir(cur.h + 120.0) * tri_r, c + dir(cur.h + 240.0) * tri_r];

        // interaction
        if resp.is_pointer_button_down_on() {
            if let Some(p) = resp.interact_pointer_pos() {
                if self.drag.is_none() {
                    let d = (p - c).length();
                    self.drag = if d >= inner - 1.0 && d <= outer + 3.0 {
                        Some(WheelPart::Ring)
                    } else if barycentric(p, verts).iter().all(|w| *w >= -0.05) {
                        Some(WheelPart::Triangle)
                    } else {
                        None
                    };
                }
                let part = self.drag;
                let hsva = self.get_mut(self.active);
                match part {
                    Some(WheelPart::Ring) => {
                        let v = p - c;
                        hsva.h = (-v.y).atan2(v.x).to_degrees().rem_euclid(360.0);
                        self.push = true;
                    }
                    Some(WheelPart::Triangle) => {
                        let [a, b, _] = clamp_bary(barycentric(p, verts));
                        let v = (a + b).clamp(0.0, 1.0);
                        hsva.v = v;
                        if v > 1e-4 {
                            hsva.s = (a / v).clamp(0.0, 1.0);
                        }
                        self.push = true;
                    }
                    None => {}
                }
            }
        } else {
            self.drag = None;
        }

        // ring
        let painter = ui.painter_at(rect.expand(2.0));
        let n = 120;
        let mut mesh = Mesh::default();
        for i in 0..=n {
            let h = i as f32 * 360.0 / n as f32;
            let col = hue32(h);
            mesh.colored_vertex(c + dir(h) * inner, col);
            mesh.colored_vertex(c + dir(h) * outer, col);
            if i > 0 {
                let k = (i * 2) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
        }
        painter.add(mesh);
        painter.circle_stroke(c, outer, Stroke::new(1.0, Color32::from_gray(20)));
        painter.circle_stroke(c, inner, Stroke::new(1.0, Color32::from_gray(20)));
        // triangle: pure hue, white, black — barycentric weights (s·v, (1-s)·v, 1-v)
        let cur = self.get(self.active);
        let verts = [c + dir(cur.h) * tri_r, c + dir(cur.h + 120.0) * tri_r, c + dir(cur.h + 240.0) * tri_r];
        let mut tri = Mesh::default();
        tri.colored_vertex(verts[0], hue32(cur.h));
        tri.colored_vertex(verts[1], Color32::WHITE);
        tri.colored_vertex(verts[2], Color32::BLACK);
        tri.add_triangle(0, 1, 2);
        painter.add(tri);
        // markers
        let hm = c + dir(cur.h) * (inner + outer) / 2.0;
        painter.circle_stroke(hm, (outer - inner) / 2.0, Stroke::new(2.0, Color32::WHITE));
        painter.circle_stroke(hm, (outer - inner) / 2.0 + 1.5, Stroke::new(1.0, Color32::BLACK));
        let (a, b, k) = (cur.s * cur.v, (1.0 - cur.s) * cur.v, 1.0 - cur.v);
        let sv = Pos2::new(verts[0].x * a + verts[1].x * b + verts[2].x * k, verts[0].y * a + verts[1].y * b + verts[2].y * k);
        let mark = if cur.v > 0.6 && cur.s < 0.5 { Color32::BLACK } else { Color32::WHITE };
        painter.circle_stroke(sv, 5.0, Stroke::new(1.5, mark));
        resp.on_hover_text("Drag the ring for hue, the triangle for saturation / value");
    }

    fn sliders(&mut self, ui: &mut Ui) {
        let slot = self.active;
        let mut h = self.get(slot);
        let before = h;
        let [r0, g0, b0, _] = h.to_color().0;
        let (mut r, mut g, mut b) = (r0 as f32, g0 as f32, b0 as f32);
        let mut a = h.a * 100.0;
        let (mut s, mut v) = (h.s * 100.0, h.v * 100.0);
        let base = h;
        grad_slider(ui, "H", &mut h.h, 0.0..=359.0, |t| hue32(t * 359.0), false);
        grad_slider(ui, "S", &mut s, 0.0..=100.0, |t| Hsva { s: t, a: 1.0, ..base }.color32(), false);
        grad_slider(ui, "V", &mut v, 0.0..=100.0, |t| Hsva { v: t, a: 1.0, ..base }.color32(), false);
        h.s = s / 100.0;
        h.v = v / 100.0;
        ui.add_space(2.0);
        let rgb = |r: f32, g: f32, b: f32| Color32::from_rgb(r as u8, g as u8, b as u8);
        let rc = grad_slider(ui, "R", &mut r, 0.0..=255.0, |t| rgb(t * 255.0, g, b), false);
        let gc = grad_slider(ui, "G", &mut g, 0.0..=255.0, |t| rgb(r, t * 255.0, b), false);
        let bc = grad_slider(ui, "B", &mut b, 0.0..=255.0, |t| rgb(r, g, t * 255.0), false);
        grad_slider(ui, "A", &mut a, 0.0..=100.0, |t| Hsva { a: t, ..base }.color32(), true);
        h.a = a / 100.0;
        if rc || gc || bc {
            h.adopt(Color([r.round() as u8, g.round() as u8, b.round() as u8, (h.a * 255.0).round() as u8]));
        }
        // hex
        ui.horizontal(|ui| {
            ui.label("Hex");
            let te = ui.add(egui::TextEdit::singleline(&mut self.hex_text).desired_width(90.0).font(egui::TextStyle::Monospace));
            if te.changed() {
                if let Some(c) = parse_any(&self.hex_text) {
                    h.adopt(c);
                }
            }
            if !te.has_focus() {
                self.hex_text = h.hex();
            }
            checker(ui.painter(), te.rect.with_min_x(te.rect.max.x + 6.0).with_max_x(te.rect.max.x + 30.0), 5.0);
            let (sw, _) = ui.allocate_exact_size(Vec2::new(24.0, te.rect.height()), Sense::hover());
            ui.painter().rect_filled(sw, 2.0, h.color32());
        });
        if h != before {
            *self.get_mut(slot) = h;
            self.push = true;
        }
    }

    fn pick_ui(&mut self, ui: &mut Ui, hex: &str, tip: &str) -> egui::Response {
        let c = Color::parse(hex).unwrap_or(Color::BLACK);
        let resp = crate::inspector::swatch(ui, c, self.get(self.active).to_color() == c).on_hover_text(format!("{hex}\n{tip}"));
        if resp.clicked() {
            self.set(self.active, hex);
        }
        resp
    }

    fn recent_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(ico(Lucide::Clock, 14.0));
            ui.label(egui::RichText::new("Recent").strong());
        });
        if self.recent.is_empty() {
            ui.weak("Colours you paint or fill with show up here");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(3.0);
            for hex in self.recent.clone() {
                self.pick_ui(ui, &hex, "click: use");
            }
        });
    }

    fn swatches_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add(ico(Lucide::SwatchBook, 14.0));
            ui.label(egui::RichText::new("Swatches").strong());
        });
        let mut save = false;
        ui.horizontal(|ui| {
            if let Some(name) = &mut self.renaming {
                let te = ui.add(egui::TextEdit::singleline(name).desired_width(ui.available_width() - 60.0));
                te.request_focus();
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                let ok = icon_button(ui, Lucide::Check, "Rename").clicked() || (te.lost_focus() && enter);
                if ok {
                    let n = name.trim().to_string();
                    if !n.is_empty() {
                        self.sets[self.current_set].name = n;
                        save = true;
                    }
                    self.renaming = None;
                } else if icon_button(ui, Lucide::X, "Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.renaming = None;
                }
                return;
            }
            let names: Vec<String> = self.sets.iter().map(|s| s.name.clone()).collect();
            egui::ComboBox::from_id_salt("swatch_set").width(ui.available_width() - 100.0).selected_text(names[self.current_set].clone()).show_ui(ui, |ui| {
                for (i, n) in names.iter().enumerate() {
                    if ui.selectable_label(i == self.current_set, n).clicked() {
                        self.current_set = i;
                        save = true;
                    }
                }
                ui.separator();
                if ui.button("Add the default sets").on_hover_text("Adds the built-in game-art sets again (keeps yours)").clicked() {
                    for d in default_sets() {
                        if !self.sets.contains(&d) {
                            self.sets.push(d);
                        }
                    }
                    save = true;
                }
            });
            if icon_button(ui, Lucide::Pencil, "Rename this set").clicked() {
                self.renaming = Some(self.sets[self.current_set].name.clone());
            }
            if icon_button(ui, Lucide::FolderPlus, "New swatch set").clicked() {
                self.sets.push(SwatchSet { name: format!("Set {}", self.sets.len() + 1), colors: vec![] });
                self.current_set = self.sets.len() - 1;
                self.renaming = Some(self.sets[self.current_set].name.clone());
                save = true;
            }
            if ui.add_enabled(self.sets.len() > 1, egui::Button::image(ico(Lucide::Trash, 14.0)).min_size(Vec2::new(22.0, 20.0))).on_hover_text("Delete this set").clicked() {
                self.sets.remove(self.current_set);
                self.current_set = self.current_set.min(self.sets.len() - 1);
                save = true;
            }
        });
        let si = self.current_set;
        let mut remove = None;
        let mut replace = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(3.0);
            for (i, hex) in self.sets[si].colors.clone().into_iter().enumerate() {
                let resp = self.pick_ui(ui, &hex, "click: use · right-click: edit");
                resp.context_menu(|ui| {
                    if ui.button("Replace with current colour").clicked() {
                        replace = Some(i);
                        ui.close();
                    }
                    if ui.button("Remove swatch").clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
            }
            if ui.add(egui::Button::image(ico(Lucide::Plus, 12.0)).min_size(Vec2::splat(18.0))).on_hover_text("Add the current colour to this set").clicked() {
                let hex = self.get(self.active).hex();
                self.sets[si].colors.push(hex);
                save = true;
            }
        });
        if let Some(i) = replace {
            self.sets[si].colors[i] = self.get(self.active).hex();
            save = true;
        }
        if let Some(i) = remove {
            self.sets[si].colors.remove(i);
            save = true;
        }
        if save {
            self.save();
        }
    }
}

// ------------------------------------------------------------ widgets

fn ico(icon: Lucide, size: f32) -> egui::Image<'static> {
    icon.size(size).stroke_width(1.75).color(Color32::from_gray(205)).image()
}

fn icon_button(ui: &mut Ui, icon: Lucide, tip: &str) -> egui::Response {
    ui.add(egui::Button::image(ico(icon, 14.0)).min_size(Vec2::new(22.0, 20.0))).on_hover_text(tip)
}

fn checker(painter: &egui::Painter, r: Rect, cell: f32) {
    painter.rect_filled(r, 2.0, Color32::from_gray(200));
    let (nx, ny) = ((r.width() / cell).ceil() as i32, (r.height() / cell).ceil() as i32);
    for y in 0..ny {
        for x in 0..nx {
            if (x + y) % 2 == 0 {
                let min = r.min + Vec2::new(x as f32 * cell, y as f32 * cell);
                painter.rect_filled(Rect::from_min_max(min, (min + Vec2::splat(cell)).min(r.max)), 0.0, Color32::from_gray(140));
            }
        }
    }
}

/// Label, a gradient bar showing what each value would look like (drag / click it), and a
/// number field. Returns true when the value changed.
fn grad_slider(ui: &mut Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, color_at: impl Fn(f32) -> Color32, alpha: bool) -> bool {
    let (lo, hi) = (*range.start(), *range.end());
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized([12.0, 16.0], egui::Label::new(egui::RichText::new(label).monospace()));
        let w = (ui.available_width() - 58.0).max(40.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 14.0), Sense::click_and_drag());
        if alpha {
            checker(ui.painter(), rect, 7.0);
        }
        let n = 24;
        let mut mesh = Mesh::default();
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let x = rect.min.x + rect.width() * t;
            let col = color_at(t);
            mesh.colored_vertex(Pos2::new(x, rect.min.y), col);
            mesh.colored_vertex(Pos2::new(x, rect.max.y), col);
            if i > 0 {
                let k = (i * 2) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
        }
        ui.painter().add(mesh);
        ui.painter().rect_stroke(rect, 2.0, Stroke::new(1.0, Color32::from_gray(20)), egui::StrokeKind::Outside);
        if resp.is_pointer_button_down_on() {
            if let Some(p) = resp.interact_pointer_pos() {
                let t = ((p.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                let nv = lo + (hi - lo) * t;
                if (nv - *value).abs() > f32::EPSILON {
                    *value = nv;
                    changed = true;
                }
            }
        }
        let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
        let x = rect.min.x + rect.width() * t;
        let m = Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::new(4.0, rect.height() + 4.0));
        ui.painter().rect_filled(m, 1.0, Color32::WHITE);
        ui.painter().rect_stroke(m, 1.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
        let mut shown = value.round();
        if ui.add(egui::DragValue::new(&mut shown).range(lo..=hi).fixed_decimals(0).speed(0.5)).changed() {
            *value = shown;
            changed = true;
        }
    });
    changed
}

/// Barycentric weights of `p` in triangle `t`.
fn barycentric(p: Pos2, t: [Pos2; 3]) -> [f32; 3] {
    let (a, b, c) = (t[0], t[1], t[2]);
    let det = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if det.abs() < 1e-6 {
        return [1.0 / 3.0; 3];
    }
    let w0 = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / det;
    let w1 = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / det;
    [w0, w1, 1.0 - w0 - w1]
}

/// Pull barycentric weights back into the triangle.
fn clamp_bary(w: [f32; 3]) -> [f32; 3] {
    let w = w.map(|x| x.max(0.0));
    let sum: f32 = w.iter().sum();
    if sum <= 0.0 {
        [1.0 / 3.0; 3]
    } else {
        w.map(|x| x / sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn hsv_known_values() {
        assert!(close(rgb_to_hsv([1.0, 0.0, 0.0]), [0.0, 1.0, 1.0]));
        assert!(close(rgb_to_hsv([0.0, 1.0, 0.0]), [120.0, 1.0, 1.0]));
        assert!(close(rgb_to_hsv([0.0, 0.0, 1.0]), [240.0, 1.0, 1.0]));
        assert!(close(rgb_to_hsv([1.0, 0.0, 1.0]), [300.0, 1.0, 1.0]));
        assert!(close(rgb_to_hsv([0.5, 0.5, 0.5]), [0.0, 0.0, 0.5]));
        assert!(close(rgb_to_hsv([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]));
        assert!(close(hsv_to_rgb([60.0, 1.0, 1.0]), [1.0, 1.0, 0.0]));
        assert!(close(hsv_to_rgb([180.0, 0.5, 1.0]), [0.5, 1.0, 1.0]));
        assert!(close(hsv_to_rgb([360.0, 1.0, 1.0]), [1.0, 0.0, 0.0]));
        assert!(close(hsv_to_rgb([-120.0, 1.0, 1.0]), [0.0, 0.0, 1.0]));
        assert!(close(hsv_to_rgb([200.0, 0.0, 0.25]), [0.25, 0.25, 0.25]));
    }

    #[test]
    fn rgb_hsv_round_trip_all_8bit_steps() {
        for r in (0..=255).step_by(5) {
            for g in (0..=255).step_by(5) {
                for b in (0..=255).step_by(5) {
                    let c = Color([r as u8, g as u8, b as u8, 255]);
                    assert_eq!(Hsva::from_color(c).to_color(), c, "{c:?}");
                }
            }
        }
    }

    #[test]
    fn hex_parse_and_format() {
        assert_eq!(parse_hex("#ff8000"), Some(Color([255, 128, 0, 255])));
        assert_eq!(parse_hex("FF8000"), Some(Color([255, 128, 0, 255])));
        assert_eq!(parse_hex("#f80"), Some(Color([255, 136, 0, 255])));
        assert_eq!(parse_hex("#f808"), Some(Color([255, 136, 0, 136])));
        assert_eq!(parse_hex("#11223344"), Some(Color([0x11, 0x22, 0x33, 0x44])));
        for bad in ["", "#", "#12", "#12345", "#gg0000", "#1234567", "red", "#ff 000"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!(parse_any("red"), Color::parse("red"));
        let h = Hsva::from_color(parse_hex("#3a9ecf80").unwrap());
        assert_eq!(h.hex(), "#3a9ecf80");
        assert_eq!(Hsva::from_color(parse_hex("#3a9ecf").unwrap()).hex(), "#3a9ecf");
    }

    #[test]
    fn adopt_keeps_hue_on_greys() {
        let mut h = Hsva { h: 210.0, s: 0.7, v: 0.8, a: 1.0 };
        h.adopt(Color([128, 128, 128, 255]));
        assert_eq!((h.h, h.s), (210.0, 0.0));
        h.s = 0.6;
        h.adopt(Color::BLACK);
        assert_eq!((h.h, h.s, h.v), (210.0, 0.6, 0.0));
        h.adopt(Color([255, 0, 0, 255]));
        assert_eq!((h.h, h.s, h.v), (0.0, 1.0, 1.0));
    }

    #[test]
    fn recent_dedupes_and_caps() {
        let mut r = vec![];
        for i in 0..20u8 {
            push_recent(&mut r, &Color([i, 0, 0, 255]).to_hex());
        }
        assert_eq!(r.len(), RECENT_MAX);
        assert_eq!(r[0], "#130000");
        push_recent(&mut r, "#100000");
        assert_eq!(r[0], "#100000");
        assert_eq!(r.len(), RECENT_MAX);
        assert_eq!(r.iter().filter(|h| *h == "#100000").count(), 1);
        push_recent(&mut r, "not a colour");
        assert_eq!(r[0], "#100000");
    }

    #[test]
    fn sync_both_ways_and_swap() {
        let mut st = ColourState { path: None, ..ColourState::new("#1b1b22", "#e9dcbd") };
        let (mut brush, mut fill) = ("#1b1b22".to_string(), "#e9dcbd".to_string());
        st.sync(&mut brush, &mut fill);
        assert_eq!((brush.as_str(), fill.as_str()), ("#1b1b22", "#e9dcbd"));
        // edited elsewhere (toolbar / eyedropper) → adopted
        brush = "#ff0000".into();
        st.sync(&mut brush, &mut fill);
        assert_eq!(st.main.hex(), "#ff0000");
        // swap here → written out
        st.swap();
        st.sync(&mut brush, &mut fill);
        assert_eq!((brush.as_str(), fill.as_str()), ("#e9dcbd", "#ff0000"));
        st.set(Slot::Sub, "#00ff00");
        st.sync(&mut brush, &mut fill);
        assert_eq!(fill, "#00ff00");
    }

    #[test]
    fn sample_unpremultiplies() {
        let mut pm = Pixmap::new(4, 4).unwrap();
        // premultiplied 50% red
        pm.data_mut()[(4 + 1) * 4..(4 + 1) * 4 + 4].copy_from_slice(&[128, 0, 0, 128]);
        assert_eq!(sample(&pm, 1.0, [1.5, 1.2]).as_deref(), Some("#ff0000"));
        assert_eq!(sample(&pm, 2.0, [0.6, 0.6]).as_deref(), Some("#ff0000"));
        assert_eq!(sample(&pm, 1.0, [0.0, 0.0]), None);
        assert_eq!(sample(&pm, 1.0, [-1.0, 0.0]), None);
        assert_eq!(sample(&pm, 1.0, [4.0, 0.0]), None);
    }

    #[test]
    fn triangle_weights_round_trip() {
        let t = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(0.0, 10.0)];
        let w = barycentric(Pos2::new(2.0, 3.0), t);
        assert!((w[1] - 0.2).abs() < 1e-5 && (w[2] - 0.3).abs() < 1e-5 && (w[0] - 0.5).abs() < 1e-5);
        let c = clamp_bary(barycentric(Pos2::new(-5.0, 2.0), t));
        assert!(c.iter().all(|x| *x >= 0.0) && (c.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }
}
