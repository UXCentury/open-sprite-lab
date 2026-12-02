//! The canvas view transform: sprite space → screen space with zoom, pan, rotation and a
//! horizontal flip. Only the view turns; the art is untouched.
//!
//! `screen = center + zoom · R(rotation) · F · (p − size/2)`, where `center` is where the
//! sprite's middle lands (viewport centre + pan) and `F` mirrors x when the view is flipped.

use eframe::egui::{self, Color32, Mesh, Painter, Pos2, Rect, Stroke, TextureId, Vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Screen position of the sprite's centre.
    pub center: Pos2,
    /// Sprite size in sprite pixels.
    pub size: Vec2,
    pub zoom: f32,
    /// View rotation in degrees, clockwise on screen.
    pub rotation: f32,
    /// Mirror the view left ↔ right.
    pub flip: bool,
}

impl View {
    pub fn new(viewport_center: Pos2, pan: Vec2, size: Vec2, zoom: f32, rotation: f32, flip: bool) -> Self {
        View { center: viewport_center + pan, size, zoom, rotation, flip }
    }

    /// The linear part `zoom · R · F` as `[a, b, c, d]`: `x' = a x + c y`, `y' = b x + d y`.
    fn linear(&self) -> [f32; 4] {
        let (s, c) = self.rotation.to_radians().sin_cos();
        let fx = if self.flip { -1.0 } else { 1.0 };
        let z = self.zoom;
        [z * c * fx, z * s * fx, -z * s, z * c]
    }

    pub fn to_screen(self, p: [f32; 2]) -> Pos2 {
        let [a, b, c, d] = self.linear();
        let (x, y) = (p[0] - self.size.x / 2.0, p[1] - self.size.y / 2.0);
        Pos2::new(self.center.x + a * x + c * y, self.center.y + b * x + d * y)
    }

    pub fn to_sprite(self, p: Pos2) -> [f32; 2] {
        let [a, b, c, d] = self.linear();
        let det = a * d - b * c;
        let (x, y) = (p.x - self.center.x, p.y - self.center.y);
        [(d * x - c * y) / det + self.size.x / 2.0, (-b * x + a * y) / det + self.size.y / 2.0]
    }

    /// Screen direction of a sprite-space vector, scaled by the zoom.
    pub fn vec_to_screen(&self, v: [f32; 2]) -> Vec2 {
        let [a, b, c, d] = self.linear();
        Vec2::new(a * v[0] + c * v[1], b * v[0] + d * v[1])
    }

    /// Unit screen direction of the sprite's "up" (−y).
    pub fn up(&self) -> Vec2 {
        self.vec_to_screen([0.0, -1.0]).normalized()
    }

    /// A sprite-space box `[x0, y0, x1, y1]` on screen: its top-left, top-right, bottom-right
    /// and bottom-left corners (as seen in sprite space).
    pub fn quad(&self, b: [f32; 4]) -> [Pos2; 4] {
        [self.to_screen([b[0], b[1]]), self.to_screen([b[2], b[1]]), self.to_screen([b[2], b[3]]), self.to_screen([b[0], b[3]])]
    }

    /// For a box from [`View::quad`]: the middle of its top edge and the rotate knob `dist`
    /// screen px above it (along the sprite's up).
    pub fn knob(&self, q: &[Pos2; 4], dist: f32) -> (Pos2, Pos2) {
        let top = q[0] + (q[1] - q[0]) / 2.0;
        (top, top + self.up() * dist)
    }

    /// The whole sprite on screen.
    pub fn sprite_quad(&self) -> [Pos2; 4] {
        self.quad([0.0, 0.0, self.size.x, self.size.y])
    }

    /// Screen bounding box of the sprite.
    pub fn bounds(&self) -> Rect {
        Rect::from_points(&self.sprite_quad())
    }

    /// Sprite-space bounding box `[x0, y0, x1, y1]` of a screen rect.
    pub fn sprite_bounds_of(&self, r: Rect) -> [f32; 4] {
        let ps = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.to_sprite(p));
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in ps {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        [lo[0], lo[1], hi[0], hi[1]]
    }

    /// No rotation and no flip: the sprite is an upright screen rect (fast, pixel-snapped paths).
    pub fn is_upright(&self) -> bool {
        !self.flip && normalize_deg(self.rotation) == 0.0
    }

    /// The full sprite → screen affine in kurbo order `[a, b, c, d, e, f]`
    /// (`x' = a x + c y + e`, `y' = b x + d y + f`).
    pub fn affine(&self) -> [f64; 6] {
        let [a, b, c, d] = self.linear();
        let o = self.to_screen([0.0, 0.0]);
        [a as f64, b as f64, c as f64, d as f64, o.x as f64, o.y as f64]
    }

    /// Draw a texture covering the sprite (uv 0..1 over the sprite rect).
    pub fn image(&self, painter: &Painter, tex: TextureId) {
        self.image_tinted(painter, tex, Color32::WHITE);
    }

    /// [`View::image`] multiplied by `tint` (e.g. a faint onion-skin frame).
    pub fn image_tinted(&self, painter: &Painter, tex: TextureId, tint: Color32) {
        let q = self.sprite_quad();
        let mut mesh = Mesh::with_texture(tex);
        let uv = [Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)];
        for (p, t) in q.iter().zip(uv) {
            mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: t, color: tint });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
    }

    /// The transparency checkerboard under the sprite: cells of `cell` screen px, only where
    /// they can be seen in `clip`.
    pub fn checkerboard(&self, painter: &Painter, clip: Rect, cell: f32, light: Color32, dark: Color32) {
        let mut mesh = Mesh::default();
        let fill = |mesh: &mut Mesh, q: [Pos2; 4], col: Color32| {
            let i = mesh.vertices.len() as u32;
            for p in q {
                mesh.colored_vertex(p, col);
            }
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        };
        fill(&mut mesh, self.sprite_quad(), light);
        let cs = cell / self.zoom.max(1e-4);
        let vb = self.sprite_bounds_of(clip);
        let (w, h) = (self.size.x, self.size.y);
        let gx0 = (vb[0].max(0.0) / cs).floor() as i64;
        let gy0 = (vb[1].max(0.0) / cs).floor() as i64;
        let gx1 = (vb[2].min(w) / cs).ceil() as i64;
        let gy1 = (vb[3].min(h) / cs).ceil() as i64;
        // a pathological view (huge zoom-out, tiny cells) can't flood the mesh
        if (gx1 - gx0).saturating_mul(gy1 - gy0) <= 200_000 {
            for gy in gy0..gy1 {
                for gx in gx0..gx1 {
                    if (gx + gy) % 2 == 1 {
                        let b = [gx as f32 * cs, gy as f32 * cs, ((gx + 1) as f32 * cs).min(w), ((gy + 1) as f32 * cs).min(h)];
                        fill(&mut mesh, self.quad(b), dark);
                    }
                }
            }
        }
        painter.add(mesh);
    }
}

/// A closed outline through screen points.
pub fn outline(painter: &Painter, pts: &[Pos2], stroke: Stroke) {
    painter.add(egui::Shape::closed_line(pts.to_vec(), stroke));
}

/// Degrees in (−180, 180].
pub fn normalize_deg(d: f32) -> f32 {
    let r = d.rem_euclid(360.0);
    if r > 180.0 {
        r - 360.0
    } else {
        r
    }
}

/// Snap to multiples of `step` degrees.
pub fn snap_deg(d: f32, step: f32) -> f32 {
    (d / step).round() * step
}

/// Rotate a screen vector clockwise by `deg` (screen y points down).
pub fn rotate_vec(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(c * v.x - s * v.y, s * v.x + c * v.y)
}

/// The pan that puts sprite point `p` in the middle of the viewport.
pub fn pan_centering(size: Vec2, zoom: f32, rotation: f32, flip: bool, p: [f32; 2]) -> Vec2 {
    let v = View { center: Pos2::ZERO, size, zoom, rotation, flip };
    -v.to_screen(p).to_vec2()
}

/// The zoom that fits the whole (rotated) sprite in a viewport, with a small margin.
pub fn fit_zoom(size: Vec2, rotation: f32, viewport: Vec2) -> f32 {
    let (s, c) = rotation.to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    let bw = c * size.x + s * size.y;
    let bh = s * size.x + c * size.y;
    ((viewport.x / bw.max(1.0)).min(viewport.y / bh.max(1.0)) * 0.92).clamp(0.05, 32.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Pos2, b: Pos2) -> bool {
        (a - b).length() < 1e-3
    }

    fn views() -> Vec<View> {
        let mut out = vec![];
        for rot in [0.0, 15.0, 33.3, 90.0, -45.0, 180.0, 271.0] {
            for flip in [false, true] {
                for zoom in [0.25, 1.0, 3.7, 16.0] {
                    out.push(View::new(Pos2::new(640.0, 400.0), Vec2::new(-37.0, 12.5), Vec2::new(256.0, 192.0), zoom, rot, flip));
                }
            }
        }
        out
    }

    #[test]
    fn screen_sprite_screen_round_trip() {
        for v in views() {
            for p in [Pos2::new(0.0, 0.0), Pos2::new(640.0, 400.0), Pos2::new(123.4, 777.7), Pos2::new(1500.0, -20.0)] {
                let back = v.to_screen(v.to_sprite(p));
                assert!(close(back, p), "{v:?}: {p:?} -> {back:?}");
            }
            for s in [[0.0, 0.0], [256.0, 192.0], [17.5, 140.25]] {
                let back = v.to_sprite(v.to_screen(s));
                assert!((back[0] - s[0]).abs() < 1e-3 && (back[1] - s[1]).abs() < 1e-3, "{v:?}: {s:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn upright_view_matches_the_old_mapping() {
        let v = View::new(Pos2::new(500.0, 300.0), Vec2::new(10.0, -4.0), Vec2::new(200.0, 100.0), 2.0, 0.0, false);
        let origin = Pos2::new(500.0 + 10.0 - 200.0, 300.0 - 4.0 - 100.0);
        assert!(close(v.to_screen([0.0, 0.0]), origin));
        assert!(close(v.to_screen([30.0, 7.0]), origin + Vec2::new(60.0, 14.0)));
        assert!(v.is_upright());
        assert!(close(v.bounds().min, origin));
    }

    #[test]
    fn rotation_and_flip_turn_the_view() {
        let base = View::new(Pos2::new(0.0, 0.0), Vec2::ZERO, Vec2::new(100.0, 100.0), 1.0, 0.0, false);
        // sprite centre stays put whatever the rotation or flip
        for rot in [0.0, 90.0, 200.0] {
            for flip in [false, true] {
                let v = View { rotation: rot, flip, ..base };
                assert!(close(v.to_screen([50.0, 50.0]), Pos2::ZERO));
            }
        }
        // 90° clockwise: the sprite's right (+x) points down the screen
        let v = View { rotation: 90.0, ..base };
        assert!(close(v.to_screen([60.0, 50.0]), Pos2::new(0.0, 10.0)));
        assert!((v.up() - Vec2::new(1.0, 0.0)).length() < 1e-5);
        // flipped: the sprite's right is on the left
        let v = View { flip: true, ..base };
        assert!(close(v.to_screen([60.0, 50.0]), Pos2::new(-10.0, 0.0)));
        assert!(!v.is_upright());
        assert!(close(v.to_screen([50.0, 40.0]), Pos2::new(0.0, -10.0)));
    }

    #[test]
    fn affine_matches_to_screen() {
        for v in views() {
            let [a, b, c, d, e, f] = v.affine();
            for s in [[0.0f32, 0.0], [256.0, 0.0], [31.0, 170.0]] {
                let (x, y) = (s[0] as f64, s[1] as f64);
                let p = Pos2::new((a * x + c * y + e) as f32, (b * x + d * y + f) as f32);
                assert!((p - v.to_screen(s)).length() < 1e-2);
            }
        }
    }

    #[test]
    fn pan_centering_centres_the_point() {
        for v in views() {
            let target = [40.0, 150.0];
            let pan = pan_centering(v.size, v.zoom, v.rotation, v.flip, target);
            let vc = Pos2::new(640.0, 400.0);
            let w = View::new(vc, pan, v.size, v.zoom, v.rotation, v.flip);
            assert!(close(w.to_screen(target), vc));
        }
    }

    #[test]
    fn rotating_the_pan_keeps_the_viewport_centre_fixed() {
        // what is under the viewport centre must stay there when the view turns about it
        let vc = Pos2::new(640.0, 400.0);
        let v0 = View::new(vc, Vec2::new(80.0, -30.0), Vec2::new(256.0, 256.0), 2.0, 10.0, false);
        let under = v0.to_sprite(vc);
        let pan1 = rotate_vec(Vec2::new(80.0, -30.0), 25.0);
        let v1 = View::new(vc, pan1, v0.size, 2.0, 35.0, false);
        assert!(close(v1.to_screen(under), vc));
        // flipping about the viewport centre: mirror the pan, negate the rotation
        let v2 = View::new(vc, Vec2::new(-80.0, -30.0), v0.size, 2.0, -10.0, true);
        let p = [10.0, 20.0];
        let (a, b) = (v0.to_screen(p), v2.to_screen(p));
        assert!((a.x - vc.x + (b.x - vc.x)).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3);
    }

    #[test]
    fn angles() {
        assert_eq!(normalize_deg(190.0), -170.0);
        assert_eq!(normalize_deg(-180.0), 180.0);
        assert_eq!(normalize_deg(360.0), 0.0);
        assert_eq!(snap_deg(22.0, 15.0), 15.0);
        assert_eq!(snap_deg(23.0, 15.0), 30.0);
        let f = fit_zoom(Vec2::new(100.0, 50.0), 90.0, Vec2::new(500.0, 400.0));
        assert!((f - 3.68).abs() < 1e-3, "{f}");
    }
}
