//! The parametric document model.
//!
//! A [`Project`] holds sprites. A [`Sprite`] is a canvas with a stack of [`Layer`]s.
//! A layer holds parametric [`Item`]s (shapes, brush strokes, generators) and a list of
//! non-destructive [`Effect`]s. Nothing is ever baked: every parameter can be changed
//! later and the sprite re-renders, like a feature tree in a CAD program.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const FORMAT_VERSION: u32 = 1;

// ---------------------------------------------------------------- color

/// RGBA color, straight (not premultiplied) alpha, 0..=255.
/// Serialized as a hex string: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const WHITE: Color = Color([255, 255, 255, 255]);
    pub const BLACK: Color = Color([0, 0, 0, 255]);
    pub const TRANSPARENT: Color = Color([0, 0, 0, 0]);

    pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color([r, g, b, a])
    }

    pub fn parse(s: &str) -> Option<Color> {
        let s = s.trim();
        let named = match s.to_ascii_lowercase().as_str() {
            "white" => Some("#ffffff"),
            "black" => Some("#000000"),
            "transparent" | "none" => Some("#00000000"),
            "red" => Some("#ff2a2a"),
            "green" => Some("#2ecc40"),
            "blue" => Some("#2a6bff"),
            "yellow" => Some("#ffd23f"),
            "orange" => Some("#ff8c2a"),
            "purple" => Some("#9b4dff"),
            "cyan" => Some("#3fe0ff"),
            "gray" | "grey" => Some("#808080"),
            _ => None,
        };
        let s = named.unwrap_or(s);
        let h = s.strip_prefix('#')?;
        let nib = |c: u8| -> Option<u8> { (c as char).to_digit(16).map(|d| d as u8) };
        let b = h.as_bytes();
        let byte = |i: usize| -> Option<u8> { Some(nib(b[i])? * 16 + nib(b[i + 1])?) };
        match b.len() {
            3 | 4 => {
                let mut c = [255u8; 4];
                for i in 0..b.len() {
                    let v = nib(b[i])?;
                    c[i] = v * 17;
                }
                Some(Color(c))
            }
            6 => Some(Color([byte(0)?, byte(2)?, byte(4)?, 255])),
            8 => Some(Color([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
            _ => None,
        }
    }

    pub fn to_hex(&self) -> String {
        let [r, g, b, a] = self.0;
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    pub fn f32(&self) -> [f32; 4] {
        let [r, g, b, a] = self.0;
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]
    }

    pub fn from_f32(c: [f32; 4]) -> Self {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color([q(c[0]), q(c[1]), q(c[2]), q(c[3])])
    }

    /// Lighten (`amount > 0`, toward white) or darken (`amount < 0`, toward black).
    pub fn shade(&self, amount: f32) -> Color {
        if amount == 0.0 {
            return *self;
        }
        let chromatic = {
            let [r, g, b, _] = self.0;
            r.max(g).max(b) - r.min(g).min(b) > 24
        };
        if amount < 0.0 && self.0[..3].iter().any(|&c| c > 12) {
            // shadows deepen in hue and saturation instead of going gray/muddy
            return self.deepen(-amount * 0.92);
        }
        if amount > 0.0 && amount < 0.85 && chromatic {
            // lights stay saturated (gems, enamel) instead of washing out to pastel
            return self.brighten(amount);
        }
        let mut c = self.f32();
        let t = amount.abs().min(1.0);
        let target = if amount > 0.0 { 1.0 } else { 0.0 };
        for v in c.iter_mut().take(3) {
            *v += (target - *v) * t;
        }
        Color::from_f32(c)
    }

    /// Painterly darkening: lower value, raise saturation and shift the hue toward red
    /// (warm colors) / violet (cool colors) instead of mixing with gray. 0..1.
    pub fn deepen(&self, amount: f32) -> Color {
        self.hsv_shift(-amount)
    }
    /// Painterly lightening: raise value, drop saturation and shift the hue toward yellow. 0..1.
    pub fn brighten(&self, amount: f32) -> Color {
        self.hsv_shift(amount)
    }
    fn hsv_shift(&self, amount: f32) -> Color {
        let [r, g, b, a] = self.f32();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let mut h = if d == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        let mut s = if max == 0.0 { 0.0 } else { d / max };
        let mut v = max;
        let t = amount.abs().min(1.0);
        // shadows drift toward red-violet, lights toward yellow (as painters do)
        let warm = !(150.0..=300.0).contains(&h);
        if amount < 0.0 {
            v *= 1.0 - 0.82 * t;
            s = (s + (1.0 - s) * 0.55 * t).min(1.0);
            h += if warm { -14.0 * t } else { 16.0 * t };
        } else {
            v = v + (1.0 - v) * t;
            s *= 1.0 - 0.4 * t;
            let toward = 55.0;
            let dh = ((toward - h + 540.0) % 360.0) - 180.0;
            h += dh * 0.18 * t;
        }
        let h = h.rem_euclid(360.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let (r1, g1, b1) = match (h / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Color::from_f32([r1 + m, g1 + m, b1 + m, a])
    }

    pub fn with_alpha(&self, a: f32) -> Color {
        let mut c = *self;
        c.0[3] = (self.0[3] as f32 * a.clamp(0.0, 1.0)).round() as u8;
        c
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            S(String),
            A(Vec<f64>),
        }
        match Raw::deserialize(d)? {
            Raw::S(s) => Color::parse(&s)
                .ok_or_else(|| serde::de::Error::custom(format!("invalid color '{s}', use #rrggbb or #rrggbbaa"))),
            Raw::A(v) if v.len() == 3 || v.len() == 4 => {
                let f = |x: f64| x.clamp(0.0, 255.0).round() as u8;
                Ok(Color([f(v[0]), f(v[1]), f(v[2]), if v.len() == 4 { f(v[3]) } else { 255 }]))
            }
            Raw::A(_) => Err(serde::de::Error::custom("color array must have 3 or 4 numbers")),
        }
    }
}

// ---------------------------------------------------------------- paint

/// A fill: a solid color (`"#ff0000"`), or a gradient object.
/// Gradient coordinates are in the item's local space (origin = item position).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Paint {
    Solid(Color),
    Linear { linear: LinearGradient },
    Radial { radial: RadialGradient },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinearGradient {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// `[[offset 0..1, "#color"], ...]`
    pub stops: Vec<(f32, Color)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadialGradient {
    #[serde(default)]
    pub center: [f32; 2],
    pub radius: f32,
    pub stops: Vec<(f32, Color)>,
}

impl Paint {
    pub fn solid(c: Color) -> Self {
        Paint::Solid(c)
    }
    /// The representative color (first stop for gradients).
    pub fn base_color(&self) -> Color {
        match self {
            Paint::Solid(c) => *c,
            Paint::Linear { linear } => linear.stops.first().map(|s| s.1).unwrap_or(Color::WHITE),
            Paint::Radial { radial } => radial.stops.first().map(|s| s.1).unwrap_or(Color::WHITE),
        }
    }
    pub fn shaded(&self, amount: f32) -> Paint {
        if amount == 0.0 {
            return self.clone();
        }
        let sh = |stops: &Vec<(f32, Color)>| stops.iter().map(|(t, c)| (*t, c.shade(amount))).collect();
        match self {
            Paint::Solid(c) => Paint::Solid(c.shade(amount)),
            Paint::Linear { linear } => Paint::Linear {
                linear: LinearGradient { stops: sh(&linear.stops), ..linear.clone() },
            },
            Paint::Radial { radial } => Paint::Radial {
                radial: RadialGradient { stops: sh(&radial.stops), ..radial.clone() },
            },
        }
    }
}

// ---------------------------------------------------------------- style

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokeStyle {
    pub color: Color,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// Fill paint. `null` for no fill.
    pub fill: Option<Paint>,
    /// Ink outline drawn around the outside of the silhouette.
    pub stroke: Option<StrokeStyle>,
    /// Hand-drawn wobble amplitude in pixels (0 = perfectly clean vector).
    pub wobble: f32,
    /// Seed for the wobble; change it to "re-draw" the line (line boil for animation frames).
    pub seed: u32,
    /// Item opacity 0..1.
    pub opacity: f32,
    /// Draw the built-in detail/shading parts of generator shapes (highlights, facets...).
    pub details: bool,
    /// Media texture: "" (clean), "pencil", "chalk", "charcoal", "soft" (airbrush), "marker", "watercolor".
    pub texture: String,
    /// Erase what's under this item on the same layer instead of painting.
    pub erase: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style { fill: Some(Paint::Solid(Color::WHITE)), stroke: None, wobble: 0.0, seed: 0, opacity: 1.0, details: true, texture: String::new(), erase: false }
    }
}

impl Style {
    pub fn filled(c: &str) -> Self {
        Style { fill: Some(Paint::Solid(Color::parse(c).unwrap_or(Color::WHITE))), ..Default::default() }
    }
    pub fn inked(fill: &str, ink: &str, width: f32) -> Self {
        Style {
            fill: Some(Paint::Solid(Color::parse(fill).unwrap_or(Color::WHITE))),
            stroke: Some(StrokeStyle { color: Color::parse(ink).unwrap_or(Color::BLACK), width }),
            ..Default::default()
        }
    }
    pub fn wobbly(mut self, w: f32) -> Self {
        self.wobble = w;
        self
    }
}

// ---------------------------------------------------------------- transform

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    /// Degrees, clockwise (y points down).
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { x: 0.0, y: 0.0, rotation: 0.0, scale_x: 1.0, scale_y: 1.0 }
    }
}

impl Transform {
    pub fn at(x: f32, y: f32) -> Self {
        Transform { x, y, ..Default::default() }
    }
    pub fn rot(mut self, deg: f32) -> Self {
        self.rotation = deg;
        self
    }
    pub fn scaled(mut self, s: f32) -> Self {
        self.scale_x = s;
        self.scale_y = s;
        self
    }
    pub fn to_skia(&self) -> tiny_skia::Transform {
        tiny_skia::Transform::from_translate(self.x, self.y)
            .pre_concat(tiny_skia::Transform::from_rotate(self.rotation))
            .pre_scale(self.scale_x, self.scale_y)
    }
    /// Map a local point to sprite space.
    pub fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.rotation.to_radians().sin_cos();
        let x = p[0] * self.scale_x;
        let y = p[1] * self.scale_y;
        [self.x + x * c - y * s, self.y + x * s + y * c]
    }
    /// Map a sprite-space point to local space.
    pub fn inverse_apply(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.rotation.to_radians().sin_cos();
        let dx = p[0] - self.x;
        let dy = p[1] - self.y;
        let x = dx * c + dy * s;
        let y = -dx * s + dy * c;
        [x / self.scale_x.max(1e-6), y / self.scale_y.max(1e-6)]
    }
}

// ---------------------------------------------------------------- shapes

fn d_true() -> bool {
    true
}
fn d_one() -> f32 {
    1.0
}

/// Every shape is parametric. All coordinates are local to the item's transform.
/// Generator shapes (bone, chain, slash, frame, gem, cloud, sparks, text) are
/// designed for game art and come with shading details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape {
    /// Rectangle centered on the origin.
    Rect {
        w: f32,
        h: f32,
        #[serde(default)]
        radius: f32,
        /// Cut corners diagonally instead of rounding (card/icon tiles).
        #[serde(default)]
        chamfer: f32,
    },
    /// Ellipse centered on the origin.
    Ellipse { rx: f32, ry: f32 },
    /// Regular polygon, or a star when `inner_radius` is set.
    Polygon {
        sides: u32,
        radius: f32,
        #[serde(default)]
        inner_radius: Option<f32>,
    },
    /// Free path through points. `smooth` turns it into a Catmull-Rom curve.
    Path {
        points: Vec<[f32; 2]>,
        #[serde(default = "d_true")]
        closed: bool,
        #[serde(default)]
        smooth: bool,
    },
    /// Hand-drawn brush stroke: `[x, y, pressure]` points, variable width ribbon.
    /// Fill paint is the ink color.
    Stroke {
        points: Vec<[f32; 3]>,
        width: f32,
        /// 0..1, fraction of the length that tapers in at the start.
        #[serde(default)]
        taper_start: f32,
        #[serde(default)]
        taper_end: f32,
        #[serde(default = "d_true")]
        smooth: bool,
    },
    /// Cartoon bone, horizontal, centered.
    Bone {
        length: f32,
        thickness: f32,
        /// Radius of the end knobs (default ≈ 0.75 × thickness).
        #[serde(default)]
        knob: Option<f32>,
    },
    /// Chain of links following a polyline.
    Chain {
        points: Vec<[f32; 2]>,
        link_length: f32,
        link_width: f32,
        thickness: f32,
        #[serde(default)]
        smooth: bool,
    },
    /// Claw/blade slash marks (VFX): `count` crescent blades.
    Slash {
        length: f32,
        width: f32,
        #[serde(default = "d_count3")]
        count: u32,
        /// Distance between blades.
        #[serde(default)]
        spacing: Option<f32>,
        /// Bend of each blade (-1..1).
        #[serde(default = "d_curve")]
        curve: f32,
    },
    /// Chamfered card/icon frame ring with corner ornaments.
    Frame {
        w: f32,
        h: f32,
        thickness: f32,
        #[serde(default)]
        chamfer: Option<f32>,
        #[serde(default = "d_true")]
        ornaments: bool,
    },
    /// Faceted crystal / rune stone.
    Gem {
        radius: f32,
        #[serde(default = "d_sides7")]
        sides: u32,
        /// 0..1 random variation of the outline.
        #[serde(default = "d_irr")]
        irregularity: f32,
        /// Vertical stretch.
        #[serde(default = "d_one")]
        aspect: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Puffy cloud / smoke puff.
    Cloud {
        w: f32,
        h: f32,
        #[serde(default = "d_lumps")]
        lumps: u32,
        #[serde(default)]
        seed: u32,
    },
    /// Scattered particles (sparks, debris, blood drops, magic dust).
    Sparks {
        count: u32,
        /// Scatter area (ellipse radii).
        rx: f32,
        ry: f32,
        size: f32,
        #[serde(default)]
        seed: u32,
        /// "diamond" | "dot" | "shard"
        #[serde(default = "d_spark_kind")]
        kind: String,
    },
    /// Chunky hand-cut display text (digits 0-9, A-Z, : x + - . / % !), for scores and counters.
    Text {
        text: String,
        size: f32,
        /// Stroke weight as fraction of size.
        #[serde(default = "d_weight")]
        weight: f32,
        #[serde(default)]
        spacing: f32,
    },
    /// Stylized fire: several swaying tongues with hot cores. Base at the origin, grows up.
    Flame {
        w: f32,
        h: f32,
        #[serde(default = "d_tongues")]
        tongues: u32,
        #[serde(default)]
        seed: u32,
    },
    /// Jagged lightning bolt from the top to the bottom, with forks.
    Lightning {
        length: f32,
        width: f32,
        #[serde(default = "d_branches")]
        branches: u32,
        #[serde(default)]
        seed: u32,
    },
    /// Comic impact burst / starburst with irregular spikes.
    Burst {
        radius: f32,
        #[serde(default)]
        inner_radius: Option<f32>,
        #[serde(default = "d_spikes")]
        spikes: u32,
        #[serde(default)]
        seed: u32,
    },
    /// Ring or arc (shockwaves, halos, magic circles). `sweep` < 360 makes a tapered crescent arc.
    Ring {
        radius: f32,
        thickness: f32,
        #[serde(default = "d_sweep")]
        sweep: f32,
        #[serde(default)]
        start: f32,
    },
    /// Circle of round beads: the beaded border inside a coin's rim, pearl strings, rivet
    /// circles. `count` beads `size` across, centered on `radius`.
    Beads {
        radius: f32,
        size: f32,
        count: u32,
        #[serde(default = "d_sweep")]
        sweep: f32,
        #[serde(default)]
        start: f32,
    },
    /// Spiral vortex arms (magic, portals, wind).
    Swirl {
        radius: f32,
        width: f32,
        #[serde(default = "d_arms")]
        arms: u32,
        #[serde(default = "d_turns")]
        turns: f32,
    },
    /// Leaf / feather / petal / blade: pointed lens shape with a center vein.
    Leaf {
        length: f32,
        width: f32,
        /// Bend (-1..1).
        #[serde(default)]
        curve: f32,
        #[serde(default = "d_true")]
        vein: bool,
    },
    /// Any vector drawing as SVG path data (M L H V C S Q T A Z, absolute or relative).
    /// With `center` (default) the path's bounding box is centered on the item origin.
    Svg {
        d: String,
        #[serde(default = "d_true")]
        center: bool,
        /// Even-odd fill: overlapping subpaths cut holes.
        #[serde(default)]
        even_odd: bool,
        /// Uniform scale applied to the path coordinates.
        #[serde(default = "d_one")]
        scale: f32,
    },
    /// Built-in emblem: bolt, moon, star, heart, trident, crown, sword, shield, bell, cherry, seven,
    /// apple, leaf, drop, coin, skull, eye, diamond, horseshoe, clover, spiral, flame, key, gem, rune.
    Icon { name: String, size: f32 },
    /// Polygonal symbol frame ring (3 = triangle, 4 = rhombus, 6 = hexagon...), with
    /// inner bevel line and ornament spikes. Rotate with the transform.
    Badge {
        #[serde(default = "d_four")]
        sides: u32,
        radius: f32,
        thickness: f32,
        /// Rounds the corners (px).
        #[serde(default)]
        corner: f32,
        #[serde(default = "d_true")]
        ornaments: bool,
    },
    /// Brilliant-cut diamond (side view): table, crown and pavilion facets, sparkle.
    Diamond {
        width: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Velvet cushion / pillow with folds, center tuft, piping and corner tassels in `trim` color.
    Cushion {
        w: f32,
        h: f32,
        #[serde(default)]
        trim: Option<Color>,
        #[serde(default = "d_true")]
        tassels: bool,
    },
    /// Carved gem face: regular polygon with beveled facets rising to a flat table, lit from
    /// the top-left. The face of a framed symbol, a cut stone, a beveled button.
    Facet {
        sides: u32,
        radius: f32,
        /// Size of the flat table relative to the radius (0..1).
        #[serde(default = "d_table")]
        table: f32,
        /// Facet contrast.
        #[serde(default = "d_one")]
        contrast: f32,
        /// Turn the outline (degrees clockwise) while the light stays top-left. Prefer this to
        /// the item's `rotation`, which would turn the lighting with it.
        #[serde(default)]
        rotate: f32,
    },
    /// Ornamental scrollwork / filigree: tapered spiral volutes (S- and C-scrolls) with
    /// acanthus-like leaf lobes, mirrored around a center piece. Origin = the attachment point
    /// (top center, where the wings meet); the design hangs below it. Designed on a 100 × 36
    /// grid and scaled uniformly to fit `w` × `h`. Put a `metal` effect on its layer for gold.
    Scroll {
        w: f32,
        h: f32,
        /// Turns of each spiral volute (0.5 = hook, 1.5 = classic scroll, 2+ = tight coil).
        #[serde(default = "d_scroll_curl")]
        curl: f32,
        /// Mirror the wing to both sides of the center (false = one wing to the right).
        #[serde(default = "d_true")]
        mirror: bool,
        /// Center piece: `clasp` (jewel bezel + drop), `corner` (leaf palmette), `flourish` (small diamond).
        #[serde(default = "d_scroll_style")]
        style: String,
        /// Leaf lobes per wing (0..6).
        #[serde(default = "d_scroll_leaves")]
        leaves: u32,
        /// Degrees each wing is raised: 0 hugs a flat edge, 45 hugs a 90° corner.
        #[serde(default)]
        spread: f32,
        /// Line weight multiplier.
        #[serde(default = "d_one")]
        weight: f32,
    },
    /// Gold coin with raised rim, inner field, emblem ring and its own lighting, so piles of
    /// coins stay distinct. Tilt it with `tilt` (0 = face-on, 0.8 = nearly edge-on).
    Coin {
        radius: f32,
        #[serde(default)]
        tilt: f32,
        /// Edge thickness visible when tilted (px).
        #[serde(default)]
        thickness: Option<f32>,
    },
    /// Front-view cut gemstone with a full facet map: table, star, kite (bezel) and upper-girdle
    /// facets, plus the pavilion reflected through the table (arrows / bow-tie) and spectral fire.
    /// `cut`: round | oval | cushion | marquise | pear | heart | trillion | emerald (step cut).
    /// `w` × `h` is the girdle size; the facets are shaded from the fill color, lit from the top-left.
    Jewel {
        #[serde(default = "d_round")]
        cut: String,
        w: f32,
        #[serde(default)]
        h: Option<f32>,
        /// Table size relative to the girdle (0..1).
        #[serde(default = "d_jtable")]
        table: f32,
        /// Facet contrast (0 = flat, 1 = default, 1.5 = punchy).
        #[serde(default = "d_one")]
        contrast: f32,
        /// Spectral fire flashes (0..1).
        #[serde(default = "d_half")]
        fire: f32,
        #[serde(default)]
        seed: u32,
        /// Main facets around the table (default 8). Fewer = bigger, bolder facets that still
        /// read at 64 px; more = a busier, finer stone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mains: Option<u32>,
    },
    /// Box seen in 3/4 view (chests, crates, blocks): front face `w` × `h` centered on the origin,
    /// a receding right side face `depth` px deep, and an optional lid on top: `flat` or `dome`
    /// (barrel vault: front surface plus the arched end cap). `planks` draws seams on the faces.
    /// Faces are pre-shaded (top light, side darker), so a material keeps them readable.
    Box3 {
        w: f32,
        h: f32,
        #[serde(default = "d_box_depth")]
        depth: f32,
        /// none | flat | dome
        #[serde(default = "d_none")]
        lid: String,
        /// Lid height in px (default 0.45 × h).
        #[serde(default)]
        lid_h: Option<f32>,
        #[serde(default)]
        planks: u32,
        /// Metal straps for `part: bands`: x positions across the front as fractions of `w`
        /// (-0.5 = left edge, 0 = center). Each runs down the front and over the vault.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        bands: Vec<f32>,
        /// Strap width (default 0.12 × w).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        band_w: Option<f32>,
        /// body (the wooden box) | bands (straps following the lid curve, a rim band along
        /// the lid seam and an arched band around the end cap; give it a metal material).
        #[serde(default = "d_body", skip_serializing_if = "is_body")]
        part: String,
    },
    /// Cylinder / disc seen from slightly above: elliptical top face (`rx` × `ry`) and a body
    /// `h` tall. With rotation 90 it is a coin seen at an angle (face + thick edge); `ridges`
    /// draws reeding on the side.
    Cylinder {
        rx: f32,
        ry: f32,
        h: f32,
        #[serde(default)]
        ridges: u32,
        /// Bottom radius relative to the top (1 = straight; <1 = cup / flared top, >1 = pedestal).
        #[serde(default = "d_one")]
        taper: f32,
        /// Open cup: no top face, and the body's top edge follows the front rim, so whatever
        /// sits in the cup (an orb, a gem, liquid on a layer below) shows above that rim.
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    /// Round-bottomed potion flask, origin at the bulb center. One shape gives every part, so
    /// a potion is the same spec repeated with a different `part`: `glass` (bulb + neck flowing
    /// into it through a smooth fillet), `lip` (thick rolled rim at the mouth), `liquid` (the
    /// inside, filled to `level`, with the back edge of the surface ellipse on top), `surface`
    /// (the liquid's top ellipse, for a lighter disc and a bright meniscus), `cork` (seated in
    /// the neck, sticking out above the lip), `shine` (the curved window reflection inside the
    /// upper-left of the bulb: fill it white, semi-transparent, on a layer above the glass).
    Flask {
        /// Bulb half-width.
        r: f32,
        /// Bulb height / width.
        #[serde(default = "d_flask_squash")]
        squash: f32,
        /// Neck outer width (default 0.62 r).
        #[serde(default)]
        neck_w: Option<f32>,
        /// Neck height above the bulb (default 0.42 r).
        #[serde(default)]
        neck_h: Option<f32>,
        /// Rim thickness (default 0.11 r).
        #[serde(default)]
        lip: Option<f32>,
        /// Glass wall thickness, the gap between glass and liquid (default 0.06 r).
        #[serde(default)]
        wall: Option<f32>,
        /// Liquid fill as a fraction of the bulb height.
        #[serde(default = "d_flask_level")]
        level: f32,
        /// glass | lip | liquid | surface | cork | shine
        #[serde(default = "d_glass_part")]
        part: String,
    },
    /// Royal crown emblem (coin stamps, badges, icons), centered on the origin: `points` peaks
    /// joined by smooth concave sweeps, ball tips, and a curved band under it. `part` picks
    /// body | band | tips | all, so each can carry its own material and emboss.
    Crown {
        w: f32,
        h: f32,
        #[serde(default = "d_count3")]
        points: u32,
        /// Ball tip radius (default 0.075 w; 0 = pointed tips).
        #[serde(default)]
        tips: Option<f32>,
        /// Band height (default 0.2 h).
        #[serde(default)]
        band: Option<f32>,
        /// How far the band's ends lift, as a fraction of h (a smile).
        #[serde(default = "d_crown_curve")]
        curve: f32,
        /// Depth of the valleys between peaks, as a fraction of the body height.
        #[serde(default = "d_crown_dip")]
        dip: f32,
        #[serde(default = "d_all")]
        part: String,
    },
    /// Curled scroll / bracket: a tapered ribbon running down `h`, bowed sideways by `bend`
    /// (`wave` 1 = a C, 2 = an S), optionally winding into spiral volutes at either end and
    /// finished with ball knobs. Stand legs, brackets, handles, filigree, hooks.
    Curl {
        h: f32,
        /// Sideways bow as a fraction of h (negative bows left).
        #[serde(default = "d_curl_bend")]
        bend: f32,
        #[serde(default = "d_one")]
        wave: f32,
        /// Volute turns at the bottom end (negative winds the other way).
        #[serde(default)]
        curl: f32,
        /// Volute turns at the top end.
        #[serde(default)]
        start_curl: f32,
        /// Ribbon width at its thickest (default 0.1 h).
        #[serde(default)]
        width: Option<f32>,
        /// Width at the ends relative to the middle.
        #[serde(default = "d_curl_taper")]
        taper: f32,
        /// Ball knob radius at the top end (0 = none).
        #[serde(default)]
        ball_start: f32,
        /// Ball knob radius at the bottom end (0 = none).
        #[serde(default)]
        ball_end: f32,
    },
    /// Glowing swirl streak: an S-shaped ribbon winding up through a `w` × `h` box, tapered at
    /// both ends (potion swirls, magic trails, energy wisps). Give it the `energy` material, on a
    /// clip layer above the form it lives in.
    Streak {
        w: f32,
        h: f32,
        /// Half-waves of the S (1 = a C, 2 = an S, 3+ = a snake).
        #[serde(default = "d_streak_turns")]
        turns: f32,
        /// Ribbon width at its widest (default 7% of `w`).
        #[serde(default)]
        width: Option<f32>,
        #[serde(default)]
        seed: u32,
    },
    /// Sparkle / lens glint: thin 4-ray (or 8-ray) star.
    Glint {
        size: f32,
        #[serde(default = "d_four")]
        rays: u32,
    },
    /// Painted brush strokes (raster dabs): pressure, texture, wet paint that mixes with what's
    /// already on the layer, smudge/blend/glaze modes. Color = style.fill. Points [x, y, pressure].
    Brush {
        strokes: Vec<Vec<[f32; 3]>>,
        #[serde(default)]
        brush: crate::paint::BrushSpec,
    },
    /// Placed raster image (PNG path), w/h in pixels, centered.
    Image { path: String, w: f32, h: f32 },
}

fn d_streak_turns() -> f32 {
    2.0
}
fn d_flask_squash() -> f32 {
    0.86
}
fn d_flask_level() -> f32 {
    0.62
}
fn d_glass_part() -> String {
    "glass".into()
}
fn d_crown_curve() -> f32 {
    0.08
}
fn d_crown_dip() -> f32 {
    0.55
}
fn d_all() -> String {
    "all".into()
}
fn d_curl_bend() -> f32 {
    0.25
}
fn d_curl_taper() -> f32 {
    0.55
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn d_body() -> String {
    "body".into()
}
fn is_body(s: &str) -> bool {
    s == "body"
}
fn d_box_depth() -> f32 {
    24.0
}
fn d_none() -> String {
    "none".into()
}
fn d_two() -> u32 {
    2
}
fn d_round() -> String {
    "round".into()
}
fn d_jtable() -> f32 {
    0.52
}
fn d_count3() -> u32 {
    3
}
fn d_curve() -> f32 {
    0.35
}
fn d_sides7() -> u32 {
    7
}
fn d_irr() -> f32 {
    0.25
}
fn d_lumps() -> u32 {
    7
}
fn d_spark_kind() -> String {
    "diamond".into()
}
fn d_weight() -> f32 {
    0.2
}
fn d_scroll_curl() -> f32 {
    1.5
}
fn d_scroll_style() -> String {
    "clasp".into()
}
fn d_scroll_leaves() -> u32 {
    2
}
fn d_table() -> f32 {
    0.55
}
fn d_four() -> u32 {
    4
}
fn d_tongues() -> u32 {
    5
}
fn d_branches() -> u32 {
    3
}
fn d_spikes() -> u32 {
    14
}
fn d_sweep() -> f32 {
    360.0
}
fn d_arms() -> u32 {
    3
}
fn d_turns() -> f32 {
    0.8
}

impl Shape {
    pub fn type_name(&self) -> &'static str {
        match self {
            Shape::Rect { .. } => "rect",
            Shape::Ellipse { .. } => "ellipse",
            Shape::Polygon { .. } => "polygon",
            Shape::Path { .. } => "path",
            Shape::Stroke { .. } => "stroke",
            Shape::Bone { .. } => "bone",
            Shape::Chain { .. } => "chain",
            Shape::Slash { .. } => "slash",
            Shape::Frame { .. } => "frame",
            Shape::Gem { .. } => "gem",
            Shape::Cloud { .. } => "cloud",
            Shape::Sparks { .. } => "sparks",
            Shape::Text { .. } => "text",
            Shape::Flame { .. } => "flame",
            Shape::Lightning { .. } => "lightning",
            Shape::Burst { .. } => "burst",
            Shape::Ring { .. } => "ring",
            Shape::Swirl { .. } => "swirl",
            Shape::Leaf { .. } => "leaf",
            Shape::Svg { .. } => "svg",
            Shape::Icon { .. } => "icon",
            Shape::Badge { .. } => "badge",
            Shape::Diamond { .. } => "diamond",
            Shape::Cushion { .. } => "cushion",
            Shape::Glint { .. } => "glint",
            Shape::Jewel { .. } => "jewel",
            Shape::Box3 { .. } => "box3",
            Shape::Streak { .. } => "streak",
            Shape::Cylinder { .. } => "cylinder",
            Shape::Flask { .. } => "flask",
            Shape::Beads { .. } => "beads",
            Shape::Crown { .. } => "crown",
            Shape::Curl { .. } => "curl",
            Shape::Coin { .. } => "coin",
            Shape::Scroll { .. } => "scroll",
            Shape::Facet { .. } => "facet",
            Shape::Brush { .. } => "brush",
            Shape::Image { .. } => "image",
        }
    }

    /// Check parameters that can't be expressed in the type system (path data, icon names).
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Shape::Svg { d, .. } => {
                let cs = crate::svg::parse(d).map_err(|e| format!("svg path: {e}"))?;
                if cs.is_empty() {
                    return Err("svg path has no drawable subpaths".into());
                }
                Ok(())
            }
            Shape::Brush { strokes, .. } => {
                if strokes.iter().flatten().any(|p| p.iter().any(|v| !v.is_finite())) {
                    return Err("brush stroke has non-finite coordinates".into());
                }
                Ok(())
            }
            Shape::Stroke { points, .. } if points.iter().any(|p| p.iter().any(|v| !v.is_finite())) => {
                Err("stroke has non-finite coordinates".into())
            }
            Shape::Scroll { w, h, curl, spread, weight, style, .. } => {
                if ![*w, *h, *curl, *spread, *weight].iter().all(|v| v.is_finite()) {
                    return Err("scroll has non-finite parameters".into());
                }
                if !matches!(style.as_str(), "" | "clasp" | "corner" | "flourish") {
                    return Err(format!("unknown scroll style '{style}'. Styles: clasp, corner, flourish"));
                }
                Ok(())
            }
            Shape::Box3 { lid, .. } if !matches!(lid.as_str(), "none" | "flat" | "dome") => Err(format!("unknown box3 lid '{lid}': none, flat or dome")),
            Shape::Jewel { cut, w, h, .. } => {
                if !w.is_finite() || h.is_some_and(|h| !h.is_finite()) {
                    return Err("jewel has non-finite size".into());
                }
                if !crate::geom::JEWEL_CUTS.contains(&cut.as_str()) {
                    return Err(format!("unknown jewel cut '{cut}'. Cuts: {}", crate::geom::JEWEL_CUTS.join(", ")));
                }
                Ok(())
            }
            Shape::Icon { name, .. } => crate::svg::icon_path(name)
                .map(|_| ())
                .ok_or_else(|| format!("unknown icon '{name}'. Icons: {}", crate::svg::ICONS)),
            _ => Ok(()),
        }
    }

    /// Art-directed default look for each shape type, used when no style is given.
    pub fn default_style(&self) -> Style {
        match self {
            Shape::Bone { .. } => Style::inked("#e8dcc0", "#2a2018", 3.0),
            Shape::Chain { .. } => Style::inked("#8a96a3", "#1c2229", 2.0),
            Shape::Slash { .. } => Style::filled("#ff2d3a"),
            Shape::Frame { .. } => Style::inked("#3a3f52", "#14161f", 2.0),
            Shape::Gem { .. } => Style::inked("#2fb59a", "#0d2a2a", 2.5),
            Shape::Cloud { .. } => Style::filled("#f08a5d"),
            Shape::Sparks { .. } => Style::filled("#ff3b3b"),
            Shape::Text { .. } => Style::inked("#c77dff", "#3c0f5c", 4.0),
            Shape::Stroke { .. } => Style::filled("#1b1b22"),
            Shape::Flame { .. } => Style::filled("#ff6a1f"),
            Shape::Lightning { .. } => Style::filled("#7fd8ff"),
            Shape::Burst { .. } => Style::inked("#ffd23f", "#2a1606", 3.0),
            Shape::Ring { .. } => Style::filled("#9fe8ff"),
            Shape::Swirl { .. } => Style::filled("#b46bff"),
            Shape::Leaf { .. } => Style::inked("#5fbf4a", "#163010", 2.0),
            Shape::Badge { .. } => Style::inked("#e0b040", "#3a2206", 2.0),
            Shape::Diamond { .. } => Style::inked("#8fd8ff", "#0d2a4a", 2.0),
            Shape::Cushion { .. } => Style::inked("#5b2a9c", "#1c0b30", 2.0),
            Shape::Glint { .. } => Style::filled("#ffffff"),
            Shape::Coin { .. } => Style::inked("#f0b420", "#5a2c02", 1.2),
            Shape::Scroll { .. } => Style::inked("#e0b040", "#3a2206", 1.5),
            Shape::Facet { .. } => Style::filled("#2f9cf0"),
            Shape::Jewel { .. } => Style::filled("#2a6bff"),
            Shape::Box3 { .. } => Style::filled("#9a5a2c"),
            Shape::Streak { .. } => Style::filled("#ff60c0"),
            Shape::Cylinder { .. } => Style::filled("#e0a020"),
            Shape::Flask { .. } => Style::filled("#d8f0ff"),
            Shape::Beads { .. } => Style::filled("#f0b420"),
            Shape::Crown { .. } => Style::filled("#f0b420"),
            Shape::Curl { .. } => Style::filled("#e0a020"),
            Shape::Icon { .. } => Style::inked("#ffd23f", "#2a1606", 2.5),
            Shape::Path { closed: false, .. } => Style {
                fill: None,
                stroke: Some(StrokeStyle { color: Color::parse("#1b1b22").unwrap(), width: 3.0 }),
                ..Default::default()
            },
            Shape::Image { .. } => Style { fill: None, ..Default::default() },
            Shape::Brush { .. } => Style::filled("#1b1b22"),
            _ => Style::inked("#7aa2ff", "#1b1b22", 2.0),
        }
    }
}

// ---------------------------------------------------------------- effects

/// Non-destructive layer effects, applied in order to the layer's pixels.
/// All sizes are in sprite pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// Solid ink outline around the layer silhouette (unifies overlapping shapes).
    Outline { color: Color, width: f32 },
    /// Soft glow behind the layer (VFX, magic, neon).
    Glow {
        color: Color,
        radius: f32,
        #[serde(default = "d_one")]
        strength: f32,
    },
    /// Glow inside the edges.
    InnerGlow {
        color: Color,
        radius: f32,
        #[serde(default = "d_one")]
        strength: f32,
    },
    DropShadow {
        color: Color,
        dx: f32,
        dy: f32,
        #[serde(default)]
        blur: f32,
    },
    /// Emboss lighting from the silhouette: gives volume to icons, gems, digits.
    Bevel {
        /// Bevel width in px.
        size: f32,
        /// Light direction in degrees (0 = from right, 90 = from top). Default 120 (top-left).
        #[serde(default = "d_angle")]
        angle: f32,
        #[serde(default = "d_one")]
        strength: f32,
        #[serde(default = "d_hl")]
        highlight: Color,
        #[serde(default = "d_sh")]
        shadow: Color,
    },
    /// Rendered bevel & emboss: crisp height field from the silhouette (chisel, smooth, dome or
    /// ridge profile), lit with diffuse + specular. The main tool for a "rendered", 3D look.
    Emboss {
        /// Bevel width in px (for `dome`: how far in the dome rises).
        size: f32,
        /// chisel (hard cut planes) | smooth (rounded edge) | dome (fully curved, e.g. apples, orbs) | ridge (raised rim with a groove)
        #[serde(default = "d_chisel")]
        profile: String,
        #[serde(default = "d_one")]
        depth: f32,
        #[serde(default = "d_angle")]
        angle: f32,
        /// Light elevation in degrees (low = dramatic).
        #[serde(default = "d_elev")]
        elevation: f32,
        #[serde(default = "d_emb_hl")]
        highlight: Color,
        #[serde(default = "d_emb_sh")]
        shadow: Color,
        /// Specular hot-spot strength (0..2).
        #[serde(default = "d_spec")]
        specular: f32,
        #[serde(default = "d_shiny")]
        shininess: f32,
        /// Push inward instead of outward (engraved / debossed).
        #[serde(default)]
        inset: bool,
    },
    /// Stamped relief: a motif raised off a metal field (coin crowns, medal portraits, embossed
    /// logos). Rounded bevel lit from the light (bright lit bevel, warm dark far bevel, a
    /// specular streak), plus what a real relief casts onto the field: a tight dark side wall
    /// and a soft shadow, both on the side away from the light. `set_light` turns all of it.
    Relief {
        /// Bevel width in px.
        size: f32,
        #[serde(default = "d_one")]
        depth: f32,
        #[serde(default = "d_angle")]
        angle: f32,
        #[serde(default = "d_elev")]
        elevation: f32,
        #[serde(default = "d_relief_hl")]
        highlight: Color,
        #[serde(default = "d_relief_sh")]
        shadow: Color,
        #[serde(default = "d_relief_spec")]
        specular: f32,
        /// Side wall width in px (default 0.45 × size).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f32>,
        #[serde(default = "d_relief_wall")]
        wall: Color,
        /// Soft shadow blur in px (default 1.2 × size).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blur: Option<f32>,
        #[serde(default = "d_relief_soft")]
        soft: Color,
    },
    /// Smooth volumetric lighting of the silhouette, like a painter's rendered base: wraps the
    /// form with shadow → midtone (the painted colors) → light, plus edge occlusion and a specular.
    FormLight {
        #[serde(default = "d_fl_shadow")]
        shadow: Color,
        #[serde(default = "d_fl_light")]
        light: Color,
        #[serde(default = "d_white")]
        highlight: Color,
        #[serde(default = "d_angle")]
        angle: f32,
        #[serde(default = "d_elev")]
        elevation: f32,
        /// Roundness depth in px (0 = auto from the form).
        #[serde(default)]
        size: f32,
        /// Darken the edges on the shadow side (0..1).
        #[serde(default = "d_half")]
        occlusion: f32,
        /// Specular strength (0..2) and tightness.
        #[serde(default = "d_half")]
        specular: f32,
        #[serde(default = "d_shiny")]
        shininess: f32,
        #[serde(default = "d_one")]
        amount: f32,
    },
    /// Transparent gemstone: light enters on the lit side and glows out the far side, dark
    /// outer facets, caustic sparkles, white specular glints.
    Gemstone {
        #[serde(default = "d_angle")]
        angle: f32,
        /// Inner glow strength (0..2).
        #[serde(default = "d_one")]
        glow: f32,
        /// Number of caustic sparkles.
        #[serde(default = "d_sparkle")]
        sparkles: u32,
        #[serde(default)]
        seed: u32,
    },
    /// Light bloom: bright pixels glow beyond themselves (polish, magic, metal glints).
    Bloom {
        #[serde(default = "d_bloom_t")]
        threshold: f32,
        #[serde(default = "d_bloom_r")]
        radius: f32,
        #[serde(default = "d_half")]
        strength: f32,
        /// Tint the bloom light (warm gold, magic violet…); default keeps the source color.
        #[serde(default)]
        tint: Option<Color>,
    },
    /// Unsharp-mask sharpening for crisp, finished edges and texture.
    Sharpen {
        #[serde(default = "d_half")]
        amount: f32,
        #[serde(default = "d_sharp_r")]
        radius: f32,
    },
    /// Procedural material texture inside the silhouette: wood | stone | fabric | leather | brushed.
    Texture {
        #[serde(default = "d_wood")]
        kind: String,
        /// Feature size in px.
        #[serde(default = "d_tex_scale")]
        scale: f32,
        /// Grain direction in degrees.
        #[serde(default)]
        angle: f32,
        /// Strength 0..1.
        #[serde(default = "d_half")]
        amount: f32,
        /// Color the dark grain moves toward.
        #[serde(default = "d_tex_color")]
        color: Color,
        #[serde(default)]
        seed: u32,
    },
    /// Shadow cast inside the silhouette from its edge (engraved emblems, sockets, recesses).
    InnerShadow {
        color: Color,
        #[serde(default)]
        dx: f32,
        #[serde(default = "d_three")]
        dy: f32,
        #[serde(default = "d_three")]
        blur: f32,
    },
    /// Paint a fill over the layer's pixels (sprite-space coordinates), e.g. a gradient.
    /// With `fit: true` the paint's coordinates are 0..1 across the layer's visible bounds
    /// instead (`from:[0,0], to:[0,1]` = top-to-bottom gradient whatever the layout).
    ColorOverlay {
        paint: Paint,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fit: bool,
        /// "normal" | "multiply" | "screen" | "overlay" | "add"
        #[serde(default = "d_normal")]
        mode: String,
        #[serde(default = "d_one")]
        opacity: f32,
    },
    /// Painterly grain inside the silhouette.
    Noise {
        amount: f32,
        /// Feature size in px (1 = fine grain).
        #[serde(default = "d_one")]
        scale: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Hand-drawn hatching shadow on the side away from the light.
    Hatch {
        #[serde(default = "d_hatch_color")]
        color: Color,
        #[serde(default = "d_hatch_spacing")]
        spacing: f32,
        #[serde(default = "d_angle")]
        angle: f32,
        #[serde(default = "d_hatch_cov")]
        coverage: f32,
    },
    ColorAdjust {
        #[serde(default)]
        hue: f32,
        #[serde(default = "d_one")]
        saturation: f32,
        #[serde(default)]
        brightness: f32,
        #[serde(default = "d_one")]
        contrast: f32,
    },
    /// Toon / cel shading: hard-edged shadow and highlight bands from the silhouette's volume.
    CelShade {
        #[serde(default = "d_cel_shadow")]
        shadow: Color,
        #[serde(default = "d_cel_hl")]
        highlight: Color,
        #[serde(default = "d_angle")]
        angle: f32,
        /// How much of the form falls in shadow (0..1).
        #[serde(default = "d_half")]
        amount: f32,
        /// Edge softness (0 = razor sharp).
        #[serde(default = "d_soft")]
        softness: f32,
    },
    /// Bright line along the edges that face the light. `softness` (0..1) turns the hard line
    /// into a soft falloff into the form; an `angle` opposite the key light makes a colored
    /// kicker / back light on the shadow side.
    RimLight {
        color: Color,
        width: f32,
        #[serde(default = "d_angle")]
        angle: f32,
        #[serde(default)]
        softness: f32,
        #[serde(default = "d_one")]
        strength: f32,
    },
    /// Several outline rings in one pass, the slot-art "outline stack": `rings` are listed from
    /// the silhouette outward, e.g. a light inner line, a saturated band and a dark outer ink.
    /// `inner: true` rings are drawn inside the edge instead (a bright lip just inside the form).
    /// A ring with `bottom` fades vertically from `color` (top) to `bottom`.
    /// `light` (0..1) varies the outer rings' weight with the key light: thinner on the lit
    /// side, up to (1 + light) × thicker on the shadow side, like a confident inked line.
    OutlineStack {
        rings: Vec<OutlineRing>,
        #[serde(default, skip_serializing_if = "is_zero")]
        light: f32,
        #[serde(default = "d_angle")]
        angle: f32,
    },
    /// Solid 3D extrusion behind the silhouette (block letters, chunky badges): `dx`,`dy` is the
    /// depth direction and length, shaded from `color` (near) to `far`.
    Extrude {
        #[serde(default)]
        dx: f32,
        #[serde(default = "d_six")]
        dy: f32,
        color: Color,
        #[serde(default)]
        far: Option<Color>,
    },
    /// Fresnel transparency (glass, bubbles, ice, soap film): the form becomes see-through in
    /// the middle (`center` opacity, 0..1) and stays dense over `width` px toward its rim.
    Fresnel {
        #[serde(default = "d_fresnel_c")]
        center: f32,
        #[serde(default = "d_fresnel_w")]
        width: f32,
    },
    /// Procedural swirling nebula / galaxy / liquid wisps inside the form (crystal balls, potions,
    /// magic): spiral arms warped by noise, brightest toward a hot core, added as light.
    Nebula {
        #[serde(default = "d_white")]
        color: Color,
        /// Core color (default: a lighter `color`).
        #[serde(default)]
        core: Option<Color>,
        /// Spiral arms (0 = loose wisps only).
        #[serde(default = "d_two")]
        arms: u32,
        /// How tightly the arms wind.
        #[serde(default = "d_one")]
        twist: f32,
        /// Feature scale relative to the form (1 = default).
        #[serde(default = "d_neb_scale")]
        scale: f32,
        #[serde(default = "d_one")]
        amount: f32,
        #[serde(default)]
        seed: u32,
    },
    /// White-hot core: paints `color` into the middle of the form, strongest farthest from its
    /// edges (`width` px to full strength) — beams, streaks, lightning, glowing ribbons.
    Core {
        #[serde(default = "d_white")]
        color: Color,
        #[serde(default = "d_three")]
        width: f32,
        #[serde(default = "d_one")]
        strength: f32,
    },
    /// Scattered tiny stars and dots inside the form (potion glitter, starfields in orbs).
    Glitter {
        #[serde(default = "d_twelve")]
        count: u32,
        /// Largest star size in px.
        #[serde(default = "d_six")]
        size: f32,
        #[serde(default = "d_white")]
        color: Color,
        #[serde(default)]
        seed: u32,
    },
    /// Star glints on the brightest highlights (polished gold, gems): `count` 4-ray sparkles,
    /// biggest on the hottest pixels.
    Sparkle {
        #[serde(default = "d_four")]
        count: u32,
        #[serde(default = "d_sparkle_size")]
        size: f32,
        #[serde(default = "d_white")]
        color: Color,
        /// Brightness (0..1) a pixel needs to carry a glint.
        #[serde(default = "d_bloom_t")]
        threshold: f32,
        #[serde(default)]
        seed: u32,
    },
    /// Recolor by brightness through a gradient (draw in grays, map to fire/ice/poison).
    GradientMap {
        /// `[[0,"#dark"],[0.5,"#mid"],[1,"#bright"]]`
        stops: Vec<(f32, Color)>,
        #[serde(default = "d_one")]
        opacity: f32,
    },
    /// Polished metal: re-lights the layer as gold/silver/bronze… with multi-band reflections
    /// that follow the form. Painted darker details stay visible.
    Metal {
        /// gold | slot_gold | pale_gold | silver | polished_silver | bronze | copper | steel | rose_gold | pink_gold |
        /// obsidian, or give `ramp`, or `color` to build a banded ramp from any base color.
        #[serde(default = "d_gold")]
        preset: String,
        /// Generate a multi-band reflection ramp from this base color (overrides `preset`).
        #[serde(default)]
        color: Option<Color>,
        /// Number of light/dark reflection bands in a generated ramp (2..5, default 3).
        #[serde(default)]
        bands: u32,
        /// Bevel width in px for the reflections.
        #[serde(default = "d_metal_size")]
        size: f32,
        #[serde(default = "d_angle")]
        angle: f32,
        /// Custom reflection ramp `[[t, "#color"], ...]` (dark → bright bands).
        #[serde(default)]
        ramp: Option<Vec<(f32, Color)>>,
        /// How much painted luminance shows through (0..1).
        #[serde(default = "d_detail")]
        detail: f32,
        /// Bevel profile for the reflections: chisel | smooth | dome | ridge.
        #[serde(default = "d_chisel")]
        profile: String,
        /// Specular hot-spot strength.
        #[serde(default = "d_spec")]
        specular: f32,
    },
    /// Glossy highlight on the upper part of the silhouette (gems, glass, candy, eyes).
    Gloss {
        #[serde(default = "d_gloss")]
        opacity: f32,
        /// Inset from the edge in px.
        #[serde(default = "d_inset")]
        inset: f32,
        /// Portion of the height covered (0..1).
        #[serde(default = "d_half")]
        height: f32,
    },
    /// Gaussian-ish blur of the whole layer (smoke, motion, depth of field).
    Blur { radius: f32 },
    /// Pixel-art look: average into blocks, hard alpha, optional palette size.
    Pixelate {
        size: f32,
        #[serde(default)]
        colors: u32,
    },
}

fn d_angle() -> f32 {
    120.0
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn d_neb_scale() -> f32 {
    1.0
}
fn d_twelve() -> u32 {
    12
}
fn d_fresnel_c() -> f32 {
    0.25
}
fn d_fresnel_w() -> f32 {
    16.0
}
fn d_six() -> f32 {
    6.0
}
fn d_sparkle_size() -> f32 {
    14.0
}

/// One ring of an `outline_stack`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutlineRing {
    pub color: Color,
    pub width: f32,
    /// Draw inside the silhouette edge instead of outside.
    #[serde(default)]
    pub inner: bool,
    /// Vertical gradient: `color` at the top of the form, `bottom` at its bottom.
    #[serde(default)]
    pub bottom: Option<Color>,
}
fn d_hl() -> Color {
    Color([255, 255, 255, 200])
}
fn d_sh() -> Color {
    Color([0, 0, 0, 160])
}
fn d_normal() -> String {
    "normal".into()
}
fn d_hatch_color() -> Color {
    Color([20, 20, 30, 150])
}
fn d_hatch_spacing() -> f32 {
    5.0
}
fn d_hatch_cov() -> f32 {
    0.45
}
fn d_fl_shadow() -> Color {
    Color([40, 16, 60, 255])
}
fn d_fl_light() -> Color {
    Color([255, 244, 214, 255])
}
fn d_white() -> Color {
    Color::WHITE
}
fn d_sparkle() -> u32 {
    9
}
fn d_bloom_t() -> f32 {
    0.78
}
fn d_bloom_r() -> f32 {
    6.0
}
fn d_sharp_r() -> f32 {
    1.2
}
fn d_wood() -> String {
    "wood".into()
}
fn d_tex_scale() -> f32 {
    4.0
}
fn d_tex_color() -> Color {
    Color([40, 18, 6, 255])
}
fn d_chisel() -> String {
    "chisel".into()
}
fn d_relief_hl() -> Color {
    Color([255, 248, 214, 235])
}
fn d_relief_sh() -> Color {
    Color([110, 40, 0, 190])
}
fn d_relief_spec() -> f32 {
    0.8
}
fn d_relief_wall() -> Color {
    Color([84, 30, 0, 225])
}
fn d_relief_soft() -> Color {
    Color([50, 18, 0, 120])
}
fn d_elev() -> f32 {
    35.0
}
fn d_emb_hl() -> Color {
    Color([255, 255, 255, 230])
}
fn d_emb_sh() -> Color {
    Color([0, 0, 0, 170])
}
fn d_spec() -> f32 {
    0.8
}
fn d_shiny() -> f32 {
    28.0
}
fn d_three() -> f32 {
    3.0
}
fn d_gold() -> String {
    "gold".into()
}
fn d_metal_size() -> f32 {
    6.0
}
fn d_detail() -> f32 {
    0.35
}
fn d_gloss() -> f32 {
    0.55
}
fn d_inset() -> f32 {
    4.0
}
fn d_cel_shadow() -> Color {
    Color([40, 20, 70, 110])
}
fn d_cel_hl() -> Color {
    Color([255, 255, 255, 90])
}
fn d_half() -> f32 {
    0.5
}
fn d_soft() -> f32 {
    0.15
}

impl Effect {
    pub fn type_name(&self) -> &'static str {
        match self {
            Effect::Outline { .. } => "outline",
            Effect::Glow { .. } => "glow",
            Effect::InnerGlow { .. } => "inner_glow",
            Effect::DropShadow { .. } => "drop_shadow",
            Effect::Bevel { .. } => "bevel",
            Effect::Emboss { .. } => "emboss",
            Effect::Relief { .. } => "relief",
            Effect::FormLight { .. } => "form_light",
            Effect::Texture { .. } => "texture",
            Effect::Gemstone { .. } => "gemstone",
            Effect::Bloom { .. } => "bloom",
            Effect::Sharpen { .. } => "sharpen",
            Effect::InnerShadow { .. } => "inner_shadow",
            Effect::ColorOverlay { .. } => "color_overlay",
            Effect::Noise { .. } => "noise",
            Effect::Hatch { .. } => "hatch",
            Effect::ColorAdjust { .. } => "color_adjust",
            Effect::CelShade { .. } => "cel_shade",
            Effect::Metal { .. } => "metal",
            Effect::Gloss { .. } => "gloss",
            Effect::RimLight { .. } => "rim_light",
            Effect::OutlineStack { .. } => "outline_stack",
            Effect::Extrude { .. } => "extrude",
            Effect::Sparkle { .. } => "sparkle",
            Effect::Fresnel { .. } => "fresnel",
            Effect::Nebula { .. } => "nebula",
            Effect::Core { .. } => "core",
            Effect::Glitter { .. } => "glitter",
            Effect::GradientMap { .. } => "gradient_map",
            Effect::Blur { .. } => "blur",
            Effect::Pixelate { .. } => "pixelate",
        }
    }
}

// ---------------------------------------------------------------- tree

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "d_true")]
    pub visible: bool,
    #[serde(default)]
    pub transform: Transform,
    pub shape: Shape,
    #[serde(default)]
    pub style: Style,
    /// Effects on this item alone, applied before it joins its layer (a gem's glow that
    /// shouldn't light the frame next to it, a single jewel's sparkle…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    /// Named material (gold, glass, velvet…): owns the item's fill and puts a lit effect stack
    /// (ramp, bevel, outline stack, specular, texture) in front of `effects`.
    /// `"gold"` or `{name, color?, size?, outline?, shadow?, sparkle?}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
    /// Clip path: the item only shows inside this even-odd region (sprite px), e.g. strokes
    /// painted while a selection was active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Vec<Vec<[f32; 2]>>>,
}

/// A material assignment with optional overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "MaterialIn")]
pub struct MaterialRef {
    pub name: String,
    /// Tint / base color (default: the material's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Feature size in sprite px (bevel width, outline weight). Default: from the item's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// Outline stack (light lip + dark ink).
    #[serde(default = "d_true")]
    pub outline: bool,
    /// Contact drop shadow.
    #[serde(default = "d_true")]
    pub shadow: bool,
    /// Star glints on the highlights (default: on for metals and gems).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sparkle: Option<bool>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MaterialIn {
    Name(String),
    Full {
        name: String,
        #[serde(default)]
        color: Option<Color>,
        #[serde(default)]
        size: Option<f32>,
        #[serde(default = "d_true")]
        outline: bool,
        #[serde(default = "d_true")]
        shadow: bool,
        #[serde(default)]
        sparkle: Option<bool>,
    },
}

impl From<MaterialIn> for MaterialRef {
    fn from(m: MaterialIn) -> Self {
        match m {
            MaterialIn::Name(name) => MaterialRef { name, color: None, size: None, outline: true, shadow: true, sparkle: None },
            MaterialIn::Full { name, color, size, outline, shadow, sparkle } => MaterialRef { name, color, size, outline, shadow, sparkle },
        }
    }
}

/// The sprite's key light. Every effect angle (bevels, speculars, rims, metal, gems) and every
/// cast shadow offset is authored for the default light from the top-left (120°) and rotated to
/// this one, so the whole sprite stays consistently lit when it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    /// Direction the light comes from, degrees (0 = right, 90 = top, 120 = top-left).
    #[serde(default = "d_angle")]
    pub angle: f32,
    /// Elevation in degrees for rendered bevels and form light (default: each effect's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Add,
    Darken,
    Lighten,
    ColorDodge,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "d_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "d_one")]
    pub opacity: f32,
    #[serde(default)]
    pub blend: BlendMode,
    /// Clipping mask: only paint where the layer below (the nearest non-clipped one) has pixels.
    #[serde(default)]
    pub clip: bool,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    /// Layer mask: hides parts of the layer without touching its items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<LayerMask>,
    /// The group (folder) this layer belongs to: an id in the sprite's `groups`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A folder of layers. A group's layers sit next to each other in the layer order; hiding,
/// locking or fading the group applies to all of them.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LayerGroup {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "d_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Multiplies the opacity of every layer in the group.
    #[serde(default = "d_one")]
    pub opacity: f32,
    /// Folded shut in the editor's layer list.
    #[serde(default)]
    pub collapsed: bool,
}

/// Non-destructive layer mask: starts fully visible (or hidden), then each edit reveals or
/// hides a region or a brush stroke, in order. Applied to the layer's content before its
/// layer effects, so outlines and glows follow the masked shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerMask {
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// true: everything visible until hidden (Photoshop "reveal all"); false: "hide all".
    #[serde(default = "d_true")]
    pub reveal_all: bool,
    #[serde(default)]
    pub edits: Vec<MaskEdit>,
}

impl Default for LayerMask {
    fn default() -> Self {
        LayerMask { enabled: true, reveal_all: true, edits: vec![] }
    }
}

/// One mask edit: a region (even-odd polygons, sprite px) and/or brush strokes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaskEdit {
    /// true hides what it covers, false reveals it.
    pub hide: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub region: Vec<Vec<[f32; 2]>>,
    /// Brush strokes `[x, y, pressure]` painted into the mask.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Vec<[f32; 3]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<crate::paint::BrushSpec>,
    /// Soft edge radius in sprite px.
    #[serde(default)]
    pub feather: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sprite {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Background color (omit for transparent, which is what you want for game sprites).
    #[serde(default)]
    pub background: Option<Color>,
    /// Pivot in pixels, exported to the atlas JSON.
    #[serde(default)]
    pub pivot: Option<[f32; 2]>,
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// Layer groups (folders); layers point at them with `Layer::group`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<LayerGroup>,
    /// Free-form tags (e.g. "ui", "vfx", "anim:slash").
    #[serde(default)]
    pub tags: Vec<String>,
    /// Finishing effects applied to the whole composited sprite (bloom, sharpen, color_adjust…).
    #[serde(default)]
    pub post: Vec<Effect>,
    /// Global key light every effect follows (see [`Light`]). None = authored angles as-is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<Light>,
    /// Drawing aids: symmetry and snapping rulers (editor + `paint {symmetry}`); never rendered.
    #[serde(default, skip_serializing_if = "crate::guides::Guides::is_empty")]
    pub guides: crate::guides::Guides,
    /// Animation frames (`<base>_NN`): how many timeline frames this drawing is held for
    /// (None = 1). See [`crate::anim`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<u32>,
}

impl Sprite {
    /// The group a layer belongs to.
    pub fn group_of(&self, layer: &Layer) -> Option<&LayerGroup> {
        let g = layer.group.as_deref()?;
        self.groups.iter().find(|x| x.id == g)
    }

    /// Whether a layer shows: its own visibility and its group's.
    pub fn layer_shown(&self, layer: &Layer) -> bool {
        layer.visible && self.group_of(layer).is_none_or(|g| g.visible)
    }

    /// A layer's opacity times its group's.
    pub fn layer_opacity(&self, layer: &Layer) -> f32 {
        (layer.opacity * self.group_of(layer).map_or(1.0, |g| g.opacity)).clamp(0.0, 1.0)
    }

    /// Locked by itself or through its group.
    pub fn layer_locked(&self, layer: &Layer) -> bool {
        layer.locked || self.group_of(layer).is_some_and(|g| g.locked)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub sprites: Vec<Sprite>,
    /// Shared swatches.
    #[serde(default)]
    pub palette: Vec<Color>,
    #[serde(default)]
    pub next_id: u64,
    /// Playback settings per animation base name (`walk` for `walk_01`, `walk_02`, …).
    /// Animations without an entry play at [`crate::anim::AnimSettings::default`].
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub animations: std::collections::BTreeMap<String, crate::anim::AnimSettings>,
}

impl Default for Project {
    fn default() -> Self {
        Project::new("Untitled")
    }
}

impl Project {
    pub fn new(name: &str) -> Self {
        Project {
            format: FORMAT_VERSION,
            name: name.to_string(),
            sprites: vec![],
            palette: [
                "#1b1b22", "#f4efe6", "#e8dcc0", "#8a96a3", "#ff2d3a", "#f08a5d", "#ffd23f", "#2fb59a",
                "#2a6bff", "#c77dff", "#3a3f52", "#6b3a2a",
            ]
            .iter()
            .map(|c| Color::parse(c).unwrap())
            .collect(),
            next_id: 1,
            animations: Default::default(),
        }
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let mut p: Project = serde_json::from_str(s).map_err(|e| e.to_string())?;
        p.repair_ids();
        Ok(p)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("project serializes")
    }

    /// Make sure next_id is above every numeric id suffix in the file.
    pub fn repair_ids(&mut self) {
        let mut max = 0u64;
        let mut see = |id: &str| {
            if let Some(n) = id.rsplit('_').next().and_then(|n| n.parse::<u64>().ok()) {
                max = max.max(n);
            }
        };
        for s in &self.sprites {
            see(&s.id);
            for l in &s.layers {
                see(&l.id);
                for i in &l.items {
                    see(&i.id);
                }
            }
        }
        self.next_id = self.next_id.max(max + 1);
    }

    pub fn gen_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}_{}", self.next_id);
        self.next_id += 1;
        id
    }
}
