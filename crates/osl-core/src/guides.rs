//! Drawing guides that belong to a sprite: a symmetry ruler and snapping rulers (straight line,
//! curve, concentric ellipse, 1- and 2-point perspective), like the special rulers of
//! Clip Studio Paint.
//!
//! Everything here is pure math on sprite coordinates, shared by the editor (live snapping while
//! drawing, overlays) and the MCP server (`paint {symmetry}`).
//!
//! - [`Symmetry`] turns one stroke into its mirrored / rotated copies ([`Symmetry::apply`]).
//! - [`Ruler`] is one ruler; [`Snapper`] snaps the points of one stroke to the ruler picked when
//!   the stroke starts ([`Guides::begin_snap`]).

use serde::{Deserialize, Serialize};

use crate::geom::P;

fn t() -> bool {
    true
}
fn one() -> f32 {
    1.0
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: P, k: f32) -> P {
    [a[0] * k, a[1] * k]
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: P) -> f32 {
    dot(a, a).sqrt()
}
fn dist(a: P, b: P) -> f32 {
    len(sub(a, b))
}
fn rot(a: P, ang: f32) -> P {
    let (s, c) = ang.sin_cos();
    [a[0] * c - a[1] * s, a[0] * s + a[1] * c]
}
fn norm(a: P) -> P {
    let l = len(a);
    if l < 1e-6 {
        [1.0, 0.0]
    } else {
        mul(a, 1.0 / l)
    }
}

/// Closest point to `p` on segment `a`-`b` and its parameter `t` in 0..=1.
pub fn closest_on_segment(p: P, a: P, b: P) -> (P, f32) {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    if l2 < 1e-9 {
        return (a, 0.0);
    }
    let t = (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0);
    (add(a, mul(ab, t)), t)
}

/// Closest point to `p` on an infinite line through `origin` along `dir`.
pub fn project_on_line(p: P, origin: P, dir: P) -> P {
    let d = norm(dir);
    add(origin, mul(d, dot(sub(p, origin), d)))
}

/// Closest point on a polyline: (point, unit left normal of that segment, signed distance along
/// the normal from the polyline to `p`).
pub fn closest_on_polyline(p: P, pts: &[P]) -> Option<(P, P, f32)> {
    match pts.len() {
        0 => None,
        1 => Some((pts[0], [0.0, 1.0], dist(p, pts[0]))),
        _ => {
            let mut best: Option<(f32, P, P)> = None;
            for w in pts.windows(2) {
                let (c, _) = closest_on_segment(p, w[0], w[1]);
                let d = dist(p, c);
                if best.is_none_or(|b| d < b.0) {
                    let dir = norm(sub(w[1], w[0]));
                    best = Some((d, c, [-dir[1], dir[0]]));
                }
            }
            let (_, c, n) = best?;
            Some((c, n, dot(sub(p, c), n)))
        }
    }
}

// ------------------------------------------------------------------ symmetry

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymmetryMode {
    #[default]
    Off,
    /// Mirror across one axis (vertical by default, turned by `angle`).
    Mirror,
    /// Mirror across the axis and the one perpendicular to it: 4 copies.
    #[serde(alias = "both")]
    MirrorBoth,
    /// `segments` rotated copies around the centre (kaleidoscope with `mirror`).
    Radial,
}

impl SymmetryMode {
    pub const ALL: [SymmetryMode; 4] = [SymmetryMode::Off, SymmetryMode::Mirror, SymmetryMode::MirrorBoth, SymmetryMode::Radial];

    pub fn label(self) -> &'static str {
        match self {
            SymmetryMode::Off => "off",
            SymmetryMode::Mirror => "mirror",
            SymmetryMode::MirrorBoth => "mirror both",
            SymmetryMode::Radial => "radial",
        }
    }
}

/// Symmetry ruler: every stroke is repeated mirrored / rotated around `center`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Symmetry {
    pub mode: SymmetryMode,
    /// Radial: number of segments, 2..=32.
    pub segments: u32,
    /// Radial: also mirror inside each segment (kaleidoscope).
    pub mirror: bool,
    /// Centre in sprite px; None = the middle of the sprite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center: Option<P>,
    /// Axis rotation in degrees (0 = vertical mirror axis).
    pub angle: f32,
}

impl Default for Symmetry {
    fn default() -> Self {
        Symmetry { mode: SymmetryMode::Off, segments: 6, mirror: false, center: None, angle: 0.0 }
    }
}

/// 2x2 linear map `[a, b, c, d]`: x' = a x + b y, y' = c x + d y.
pub type Mat2 = [f32; 4];

fn mat_mul(m: Mat2, n: Mat2) -> Mat2 {
    [m[0] * n[0] + m[1] * n[2], m[0] * n[1] + m[1] * n[3], m[2] * n[0] + m[3] * n[2], m[2] * n[1] + m[3] * n[3]]
}
/// Exact 0 / ±1 for right angles, so mirrored copies land on the same pixels.
fn clean(m: Mat2) -> Mat2 {
    m.map(|v| if (v - v.round()).abs() < 1e-5 { v.round() } else { v })
}
fn rotation(a: f32) -> Mat2 {
    let (s, c) = a.sin_cos();
    clean([c, -s, s, c])
}
/// Reflection across a line through the origin pointing at angle `phi`.
fn reflection(phi: f32) -> Mat2 {
    let (s, c) = (2.0 * phi).sin_cos();
    clean([c, s, s, -c])
}

impl Symmetry {
    pub fn is_on(&self) -> bool {
        self.mode != SymmetryMode::Off
    }

    pub fn center_in(&self, w: f32, h: f32) -> P {
        self.center.unwrap_or([w / 2.0, h / 2.0])
    }

    /// Direction of the main axis (unit vector; (0,1) = vertical).
    pub fn axis(&self) -> P {
        rot([0.0, 1.0], self.angle.to_radians())
    }

    /// Linear maps (about the centre) that make every copy, identity first.
    pub fn maps(&self) -> Vec<Mat2> {
        let phi = std::f32::consts::FRAC_PI_2 + self.angle.to_radians();
        let id = [1.0, 0.0, 0.0, 1.0];
        match self.mode {
            SymmetryMode::Off => vec![id],
            SymmetryMode::Mirror => vec![id, reflection(phi)],
            SymmetryMode::MirrorBoth => vec![id, reflection(phi), reflection(phi + std::f32::consts::FRAC_PI_2), [-1.0, 0.0, 0.0, -1.0]],
            SymmetryMode::Radial => {
                let n = self.segments.clamp(2, 32);
                let step = std::f32::consts::TAU / n as f32;
                let mut v: Vec<Mat2> = (0..n).map(|k| if k == 0 { id } else { rotation(step * k as f32) }).collect();
                if self.mirror {
                    let m = reflection(phi);
                    v.extend((0..n).map(|k| clean(mat_mul(rotation(step * k as f32), m))));
                }
                v
            }
        }
    }

    /// Number of copies a stroke turns into (1 when off).
    pub fn copies(&self) -> usize {
        self.maps().len()
    }

    /// Every copy of a point, the original first.
    pub fn apply_point(&self, p: P, w: f32, h: f32) -> Vec<P> {
        let c = self.center_in(w, h);
        let d = sub(p, c);
        self.maps().into_iter().map(|m| [c[0] + m[0] * d[0] + m[1] * d[1], c[1] + m[2] * d[0] + m[3] * d[1]]).collect()
    }

    /// Every copy of a stroke `[x, y, pressure]` on a `w`×`h` sprite, the original first.
    pub fn apply(&self, stroke: &[[f32; 3]], w: f32, h: f32) -> Vec<Vec<[f32; 3]>> {
        let c = self.center_in(w, h);
        self.maps()
            .into_iter()
            .map(|m| {
                stroke
                    .iter()
                    .map(|q| {
                        let d = [q[0] - c[0], q[1] - c[1]];
                        [c[0] + m[0] * d[0] + m[1] * d[1], c[1] + m[2] * d[0] + m[3] * d[1], q[2]]
                    })
                    .collect()
            })
            .collect()
    }
}

// ------------------------------------------------------------------ rulers

/// The geometry of a ruler, in sprite px.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RulerShape {
    /// Straight ruler through `a` and `b` (strokes run along the line, extended past the ends).
    Line { a: P, b: P },
    /// Curve ruler: a Catmull-Rom spline through `points`.
    Curve { points: Vec<P> },
    /// Concentric ellipses around `center`: the ruler itself has `radius` (major half-axis),
    /// `aspect` = minor / major, `angle` in degrees.
    Concentric {
        center: P,
        radius: f32,
        #[serde(default = "one")]
        aspect: f32,
        #[serde(default)]
        angle: f32,
    },
    /// Perspective: 1 or 2 vanishing points. Strokes run toward a vanishing point, or (with
    /// `grid`) straight up/down, plus horizontally for 1-point perspective.
    Perspective {
        vps: Vec<P>,
        #[serde(default = "t")]
        grid: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ruler {
    #[serde(flatten)]
    pub shape: RulerShape,
    #[serde(default = "t")]
    pub visible: bool,
}

impl Ruler {
    pub fn new(shape: RulerShape) -> Self {
        Ruler { shape, visible: true }
    }

    pub fn kind(&self) -> &'static str {
        match &self.shape {
            RulerShape::Line { .. } => "line",
            RulerShape::Curve { .. } => "curve",
            RulerShape::Concentric { .. } => "concentric",
            RulerShape::Perspective { vps, .. } if vps.len() >= 2 => "2-point perspective",
            RulerShape::Perspective { .. } => "1-point perspective",
        }
    }

    /// The spline of a curve ruler as a polyline.
    pub fn curve_polyline(points: &[P]) -> Vec<P> {
        crate::geom::catmull_rom(points, false, 16)
    }

    /// Point on the concentric ellipse of half-axis `r` at parameter `a` (radians).
    pub fn ellipse_point(center: P, r: f32, aspect: f32, angle: f32, a: f32) -> P {
        add(center, rot([r * a.cos(), r * aspect * a.sin()], angle.to_radians()))
    }

    /// Editable handles (sprite px), in the order `set_handle` expects.
    pub fn handles(&self) -> Vec<P> {
        match &self.shape {
            RulerShape::Line { a, b } => vec![*a, *b],
            RulerShape::Curve { points } => points.clone(),
            RulerShape::Concentric { center, radius, aspect, angle } => vec![
                *center,
                Self::ellipse_point(*center, *radius, *aspect, *angle, 0.0),
                Self::ellipse_point(*center, *radius, *aspect, *angle, std::f32::consts::FRAC_PI_2),
            ],
            RulerShape::Perspective { vps, .. } => vps.clone(),
        }
    }

    /// Move handle `i` to `p`. The centre of a concentric ruler moves the whole ruler; its other
    /// two handles set the radius + rotation and the aspect.
    pub fn set_handle(&mut self, i: usize, p: P) {
        match &mut self.shape {
            RulerShape::Line { a, b } => {
                if i == 0 {
                    *a = p
                } else {
                    *b = p
                }
            }
            RulerShape::Curve { points } | RulerShape::Perspective { vps: points, .. } => {
                if let Some(q) = points.get_mut(i) {
                    *q = p;
                }
            }
            RulerShape::Concentric { center, radius, aspect, angle } => match i {
                0 => *center = p,
                1 => {
                    let d = sub(p, *center);
                    *radius = len(d).max(1.0);
                    *angle = d[1].atan2(d[0]).to_degrees();
                }
                _ => {
                    let d = rot(sub(p, *center), -angle.to_radians());
                    *aspect = (d[1].abs() / radius.max(1.0)).clamp(0.05, 20.0);
                }
            },
        }
    }

    /// Move the whole ruler by `d`.
    pub fn translate(&mut self, d: P) {
        match &mut self.shape {
            RulerShape::Line { a, b } => {
                *a = add(*a, d);
                *b = add(*b, d);
            }
            RulerShape::Curve { points } | RulerShape::Perspective { vps: points, .. } => {
                for q in points {
                    *q = add(*q, d);
                }
            }
            RulerShape::Concentric { center, .. } => *center = add(*center, d),
        }
    }

    /// Distance from `p` to the ruler itself: to the segment, the curve, the ruler's ellipse, or
    /// (perspective) the horizon through the vanishing points.
    pub fn distance(&self, p: P) -> f32 {
        match &self.shape {
            RulerShape::Line { a, b } => dist(p, closest_on_segment(p, *a, *b).0),
            RulerShape::Curve { points } => closest_on_polyline(p, &Self::curve_polyline(points)).map(|(_, _, d)| d.abs()).unwrap_or(f32::INFINITY),
            RulerShape::Concentric { center, radius, aspect, angle } => {
                let q = ellipse_norm(sub(p, *center), *aspect, *angle);
                (len(q) - radius).abs()
            }
            RulerShape::Perspective { vps, .. } => match vps.as_slice() {
                [] => f32::INFINITY,
                [v] => (p[1] - v[1]).abs(),
                [a, b, ..] => dist(p, project_on_line(p, *a, sub(*b, *a))),
            },
        }
    }

    /// The guides a stroke starting at `start` may follow. `exact`: the stroke starts on the
    /// ruler, so it follows the ruler itself instead of a parallel / concentric copy.
    pub fn guides_from(&self, start: P, exact: bool) -> Vec<Guide> {
        match &self.shape {
            RulerShape::Line { a, b } => {
                let dir = sub(*b, *a);
                let origin = if exact { project_on_line(start, *a, dir) } else { start };
                vec![Guide::Line { origin, dir }]
            }
            RulerShape::Curve { points } => {
                let pts = Self::curve_polyline(points);
                let offset = if exact { 0.0 } else { closest_on_polyline(start, &pts).map(|(_, _, d)| d).unwrap_or(0.0) };
                vec![Guide::Path { pts, offset }]
            }
            RulerShape::Concentric { center, radius, aspect, angle } => {
                let r = if exact { *radius } else { len(ellipse_norm(sub(start, *center), *aspect, *angle)) };
                vec![Guide::Ellipse { center: *center, radius: r, aspect: *aspect, angle: *angle }]
            }
            RulerShape::Perspective { vps, grid } => {
                let mut v: Vec<Guide> = vps.iter().filter(|vp| dist(**vp, start) > 1e-3).map(|vp| Guide::Line { origin: start, dir: sub(*vp, start) }).collect();
                if *grid {
                    v.push(Guide::Line { origin: start, dir: [0.0, 1.0] });
                    if vps.len() == 1 {
                        v.push(Guide::Line { origin: start, dir: [1.0, 0.0] });
                    }
                }
                v
            }
        }
    }
}

/// Undo an ellipse's rotation and aspect so it becomes a circle.
fn ellipse_norm(d: P, aspect: f32, angle: f32) -> P {
    let q = rot(d, -angle.to_radians());
    [q[0], q[1] / aspect.max(1e-3)]
}

/// One concrete path a stroke is snapped to.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    /// Infinite line.
    Line { origin: P, dir: P },
    /// Polyline offset sideways by `offset` (parallel curve).
    Path { pts: Vec<P>, offset: f32 },
    /// Ellipse of half-axis `radius`.
    Ellipse { center: P, radius: f32, aspect: f32, angle: f32 },
}

impl Guide {
    /// The point of the guide closest to `p` (approximately, for ellipses: along the ray from
    /// the centre).
    pub fn project(&self, p: P) -> P {
        match self {
            Guide::Line { origin, dir } => project_on_line(p, *origin, *dir),
            Guide::Path { pts, offset } => match closest_on_polyline(p, pts) {
                Some((c, n, _)) => add(c, mul(n, *offset)),
                None => p,
            },
            Guide::Ellipse { center, radius, aspect, angle } => {
                let q = ellipse_norm(sub(p, *center), *aspect, *angle);
                let l = len(q);
                if l < 1e-4 {
                    return Ruler::ellipse_point(*center, *radius, *aspect, *angle, 0.0);
                }
                Ruler::ellipse_point(*center, *radius, *aspect, *angle, q[1].atan2(q[0]))
            }
        }
    }

    /// Direction the guide runs at the start (for picking among perspective lines).
    fn direction(&self) -> Option<P> {
        match self {
            Guide::Line { dir, .. } => Some(norm(*dir)),
            _ => None,
        }
    }
}

/// Snaps the points of one stroke to the guide chosen when it started.
#[derive(Clone, Debug)]
pub struct Snapper {
    start: P,
    choices: Vec<Guide>,
    guide: Option<Guide>,
    /// How far the pen must move before a direction is picked among several guides.
    decide: f32,
}

impl Snapper {
    pub fn new(start: P, choices: Vec<Guide>, decide: f32) -> Option<Snapper> {
        if choices.is_empty() {
            return None;
        }
        let guide = (choices.len() == 1).then(|| choices[0].clone());
        Some(Snapper { start, choices, guide, decide })
    }

    /// The guide in use, once picked.
    pub fn guide(&self) -> Option<&Guide> {
        self.guide.as_ref()
    }

    pub fn start(&self) -> P {
        self.start
    }

    /// Snap one point. With several candidate directions (perspective) the stroke stays at its
    /// start until the pen has moved `decide` px, then follows the closest direction.
    pub fn snap(&mut self, p: P) -> P {
        if self.guide.is_none() {
            let d = sub(p, self.start);
            if len(d) < self.decide {
                return self.start;
            }
            let m = norm(d);
            self.guide = self.choices.iter().max_by(|a, b| {
                let ka = a.direction().map(|v| dot(v, m).abs()).unwrap_or(0.0);
                let kb = b.direction().map(|v| dot(v, m).abs()).unwrap_or(0.0);
                ka.total_cmp(&kb)
            }).cloned();
        }
        match &self.guide {
            Some(g) => g.project(p),
            None => p,
        }
    }

    /// Snap a pressure point, keeping its pressure.
    pub fn snap3(&mut self, q: [f32; 3]) -> [f32; 3] {
        let p = self.snap([q[0], q[1]]);
        [p[0], p[1], q[2]]
    }
}

/// All the guides of a sprite.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guides {
    pub symmetry: Symmetry,
    pub rulers: Vec<Ruler>,
    /// Hide every ruler and the symmetry axis (they stop snapping too).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Snap every stroke to the nearest ruler, not only strokes that start on one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub snap: bool,
}

impl Guides {
    pub fn is_empty(&self) -> bool {
        *self == Guides::default()
    }

    /// The copies a finished stroke turns into under the symmetry ruler (just the stroke when
    /// symmetry is off or the guides are hidden).
    pub fn stroke_copies(&self, stroke: &[[f32; 3]], w: f32, h: f32) -> Vec<Vec<[f32; 3]>> {
        if self.hidden {
            vec![stroke.to_vec()]
        } else {
            self.symmetry.apply(stroke, w, h)
        }
    }

    /// Pick the ruler a stroke starting at `start` snaps to: the nearest visible ruler within
    /// `near` px, or (with `snap` on) the nearest one at any distance. None = draw freely.
    pub fn begin_snap(&self, start: P, near: f32) -> Option<Snapper> {
        if self.hidden {
            return None;
        }
        let (d, r) = self
            .rulers
            .iter()
            .filter(|r| r.visible)
            .map(|r| (r.distance(start), r))
            .filter(|(d, _)| d.is_finite())
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let exact = d <= near;
        if !exact && !self.snap {
            return None;
        }
        Snapper::new(start, r.guides_from(start, exact), near.max(2.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P, b: P) -> bool {
        dist(a, b) < 1e-3
    }

    #[test]
    fn mirror_copies_across_the_centre() {
        let s = Symmetry { mode: SymmetryMode::Mirror, ..Default::default() };
        let c = s.apply_point([10.0, 20.0], 100.0, 50.0);
        assert_eq!(c.len(), 2);
        assert!(close(c[0], [10.0, 20.0]));
        assert!(close(c[1], [90.0, 20.0]));
        // a moved centre
        let s = Symmetry { center: Some([30.0, 0.0]), ..s };
        assert!(close(s.apply_point([10.0, 5.0], 100.0, 50.0)[1], [50.0, 5.0]));
        // a 90° axis mirrors top/bottom
        let s = Symmetry { mode: SymmetryMode::Mirror, angle: 90.0, ..Default::default() };
        assert!(close(s.apply_point([10.0, 20.0], 100.0, 100.0)[1], [10.0, 80.0]));
    }

    #[test]
    fn mirror_both_gives_four_quadrants() {
        let s = Symmetry { mode: SymmetryMode::MirrorBoth, ..Default::default() };
        let mut c = s.apply_point([10.0, 20.0], 100.0, 100.0);
        c.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let want = [[10.0, 20.0], [10.0, 80.0], [90.0, 20.0], [90.0, 80.0]];
        for (a, b) in c.iter().zip(want) {
            assert!(close(*a, b), "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn radial_rotates_evenly_and_mirrors_within_segments() {
        let s = Symmetry { mode: SymmetryMode::Radial, segments: 4, center: Some([0.0, 0.0]), ..Default::default() };
        let c = s.apply_point([10.0, 0.0], 0.0, 0.0);
        assert_eq!(c.len(), 4);
        for (a, b) in c.iter().zip([[10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], [0.0, -10.0]]) {
            assert!(close(*a, b), "{a:?} vs {b:?}");
        }
        let k = Symmetry { mirror: true, segments: 6, ..s };
        let c = k.apply_point([10.0, 3.0], 0.0, 0.0);
        assert_eq!(c.len(), 12);
        // every copy keeps the distance to the centre, and the mirrored half includes x -> -x
        assert!(c.iter().all(|p| (len(*p) - len([10.0, 3.0])).abs() < 1e-3));
        assert!(c.iter().any(|p| close(*p, [-10.0, 3.0])));
        // segments are clamped to 2..=32
        assert_eq!(Symmetry { segments: 99, ..s.clone() }.copies(), 32);
        assert_eq!(Symmetry { segments: 0, ..s }.copies(), 2);
    }

    #[test]
    fn apply_keeps_pressure_and_off_is_identity() {
        let st = vec![[1.0, 2.0, 0.3], [4.0, 5.0, 0.9]];
        let off = Symmetry::default();
        assert_eq!(off.apply(&st, 10.0, 10.0), vec![st.clone()]);
        let m = Symmetry { mode: SymmetryMode::Mirror, ..Default::default() };
        let c = m.apply(&st, 10.0, 10.0);
        assert_eq!(c[1], vec![[9.0, 2.0, 0.3], [6.0, 5.0, 0.9]]);
    }

    #[test]
    fn line_ruler_snaps_exactly_or_parallel() {
        let g = Guides { rulers: vec![Ruler::new(RulerShape::Line { a: [0.0, 0.0], b: [100.0, 100.0] })], ..Default::default() };
        // near: onto the ruler itself
        let mut s = g.begin_snap([50.0, 52.0], 5.0).unwrap();
        let p = s.snap([80.0, 60.0]);
        assert!((p[0] - p[1]).abs() < 1e-3);
        // far and snap off: free
        assert!(g.begin_snap([50.0, 90.0], 5.0).is_none());
        // far and snap on: a parallel line through the start
        let g = Guides { snap: true, ..g };
        let mut s = g.begin_snap([50.0, 90.0], 5.0).unwrap();
        let p = s.snap([70.0, 90.0]);
        assert!(((p[1] - p[0]) - 40.0).abs() < 1e-3, "{p:?}");
        // hidden rulers never snap
        assert!(Guides { hidden: true, ..g }.begin_snap([50.0, 50.0], 5.0).is_none());
    }

    #[test]
    fn concentric_ruler_keeps_the_radius() {
        let g = Guides { snap: true, rulers: vec![Ruler::new(RulerShape::Concentric { center: [50.0, 50.0], radius: 20.0, aspect: 0.5, angle: 0.0 })], ..Default::default() };
        // starting on the ruler: follow the ruler's ellipse
        let mut s = g.begin_snap([70.0, 50.0], 3.0).unwrap();
        let p = s.snap([50.0, 80.0]);
        assert!(close(p, [50.0, 60.0]), "{p:?}");
        // starting outside: a concentric ellipse through the start (radius 30)
        let mut s = g.begin_snap([80.0, 50.0], 3.0).unwrap();
        let p = s.snap([50.0, 10.0]);
        assert!(close(p, [50.0, 35.0]), "{p:?}");
    }

    #[test]
    fn curve_ruler_follows_the_spline_with_an_offset() {
        let pts = vec![[0.0, 0.0], [50.0, 0.0], [100.0, 0.0]];
        let g = Guides { snap: true, rulers: vec![Ruler::new(RulerShape::Curve { points: pts })], ..Default::default() };
        let mut s = g.begin_snap([10.0, 1.0], 2.0).unwrap();
        assert!(close(s.snap([60.0, 7.0]), [60.0, 0.0]));
        let mut s = g.begin_snap([10.0, 10.0], 2.0).unwrap();
        let p = s.snap([60.0, 3.0]);
        assert!(close(p, [60.0, 10.0]), "{p:?}");
    }

    #[test]
    fn perspective_picks_the_direction_of_the_first_move() {
        let g = Guides { snap: true, rulers: vec![Ruler::new(RulerShape::Perspective { vps: vec![[0.0, 0.0], [200.0, 0.0]], grid: true })], ..Default::default() };
        let start = [100.0, 100.0];
        // toward the left vanishing point
        let mut s = g.begin_snap(start, 4.0).unwrap();
        assert!(close(s.snap([101.0, 101.0]), start), "holds until it knows the direction");
        let p = s.snap([90.0, 88.0]);
        assert!((p[0] - p[1]).abs() < 1e-3, "on the line to (0,0): {p:?}");
        // straight down: the vertical
        let mut s = g.begin_snap(start, 4.0).unwrap();
        let p = s.snap([103.0, 140.0]);
        assert!(close(p, [100.0, 140.0]), "{p:?}");
        // one-point perspective also offers horizontals
        let g1 = Guides { snap: true, rulers: vec![Ruler::new(RulerShape::Perspective { vps: vec![[0.0, 0.0]], grid: true })], ..Default::default() };
        let mut s = g1.begin_snap(start, 4.0).unwrap();
        assert!(close(s.snap([150.0, 103.0]), [150.0, 100.0]));
    }

    #[test]
    fn nearest_ruler_wins_and_handles_edit() {
        let mut g = Guides {
            snap: true,
            rulers: vec![Ruler::new(RulerShape::Line { a: [0.0, 0.0], b: [100.0, 0.0] }), Ruler::new(RulerShape::Line { a: [0.0, 50.0], b: [100.0, 50.0] })],
            ..Default::default()
        };
        let mut s = g.begin_snap([10.0, 45.0], 8.0).unwrap();
        assert!(close(s.snap([60.0, 30.0]), [60.0, 50.0]));
        g.rulers[1].visible = false;
        let mut s = g.begin_snap([10.0, 45.0], 8.0).unwrap();
        assert!(close(s.snap([60.0, 30.0]), [60.0, 45.0]), "parallel to the visible one");

        let mut c = Ruler::new(RulerShape::Concentric { center: [0.0, 0.0], radius: 10.0, aspect: 1.0, angle: 0.0 });
        c.set_handle(1, [0.0, 20.0]);
        c.set_handle(2, [-5.0, 0.0]);
        match c.shape {
            RulerShape::Concentric { radius, aspect, angle, .. } => {
                assert!((radius - 20.0).abs() < 1e-3 && (angle - 90.0).abs() < 1e-3 && (aspect - 0.25).abs() < 1e-3);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn guides_round_trip_and_default_is_omitted() {
        let g = Guides {
            symmetry: Symmetry { mode: SymmetryMode::Radial, segments: 8, mirror: true, center: Some([1.0, 2.0]), angle: 0.0 },
            rulers: vec![Ruler::new(RulerShape::Perspective { vps: vec![[0.0, 0.0]], grid: true }), Ruler::new(RulerShape::Concentric { center: [3.0, 4.0], radius: 5.0, aspect: 1.0, angle: 0.0 })],
            hidden: false,
            snap: true,
        };
        let s = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<Guides>(&s).unwrap(), g);
        let r: Ruler = serde_json::from_str(r#"{"type":"line","a":[0,0],"b":[1,1]}"#).unwrap();
        assert!(r.visible);
        assert!(Guides::default().is_empty());
    }
}
