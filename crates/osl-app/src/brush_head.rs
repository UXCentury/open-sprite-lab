//! Animated brush-head cursor for the brush and eraser tools.
//!
//! A small paintbrush (handle, metal ferrule, bristle tuft loaded with the current colour)
//! rides on the pointer with its tip on the hotspot, over the outline of the real dab. On
//! press the tuft squashes and splays like bristles pushed into paper, harder with more
//! pressure (pen tablets report it; with a mouse the stroke's simulated pressure is used).
//! While drawing, the bristles drag behind the motion and the handle leans ahead. Springs
//! drive both, so a click bounces and a lift springs back.

use eframe::egui::{epaint::PathShape, Color32, Painter, Pos2, Shape, Stroke, Vec2};

/// How the head should look this frame.
pub struct Look {
    /// Dab footprint radius in screen px.
    pub radius: f32,
    /// Dab roundness (1 = circle) and angle in degrees; `follow` turns it with the stroke.
    pub roundness: f32,
    pub angle: f32,
    pub follow: bool,
    /// Paint on the tip.
    pub paint: Color32,
    pub eraser: bool,
}

#[derive(Default)]
pub struct BrushHead {
    pos: Option<Pos2>,
    squash: f32,
    squash_v: f32,
    bend: Vec2,
    bend_v: Vec2,
    /// Smoothed direction of motion (for flat brushes that follow the stroke).
    dir: Vec2,
}

/// Damped spring step; returns how far the value still is from rest.
fn spring(x: &mut f32, v: &mut f32, target: f32, dt: f32, k: f32, c: f32) -> f32 {
    // a few sub-steps keep stiff springs stable at low frame rates
    let n = (dt / (1.0 / 240.0)).ceil().clamp(1.0, 8.0) as usize;
    let h = dt / n as f32;
    for _ in 0..n {
        *v += ((target - *x) * k - *v * c) * h;
        *x += *v * h;
    }
    (target - *x).abs() + v.abs() * 0.05
}

impl BrushHead {
    /// The pointer left the canvas: start fresh next time (no jump from the old spot).
    pub fn leave(&mut self) {
        self.pos = None;
        self.squash = 0.0;
        self.squash_v = 0.0;
        self.bend = Vec2::ZERO;
        self.bend_v = Vec2::ZERO;
    }

    /// Advance the springs for this frame. `pressure` is 0..1 while `pressing`.
    /// Returns true while the head is still moving (keep repainting).
    pub fn update(&mut self, at: Pos2, pressing: bool, pressure: f32, dt: f32) -> bool {
        let dt = dt.clamp(1.0 / 480.0, 1.0 / 15.0);
        let vel = self.pos.map(|p| (at - p) / dt).unwrap_or(Vec2::ZERO);
        self.pos = Some(at);
        if vel.length() > 40.0 {
            self.dir = (self.dir * 0.75 + vel.normalized() * 0.25).normalized();
        }
        // pressed: bristles squash with pressure, a little even at a feather touch
        let target = if pressing { 0.3 + 0.7 * pressure.clamp(0.0, 1.0) } else { 0.0 };
        let mut rest = spring(&mut self.squash, &mut self.squash_v, target, dt, 520.0, 15.0);
        // bristles drag behind the motion (much more when they touch the paper)
        let drag = if pressing { 1.0 } else { 0.22 };
        let mut tb = -vel * 0.0014 * drag;
        if tb.length() > 1.0 {
            tb = tb.normalized();
        }
        rest += spring(&mut self.bend.x, &mut self.bend_v.x, tb.x, dt, 300.0, 13.0);
        rest += spring(&mut self.bend.y, &mut self.bend_v.y, tb.y, dt, 300.0, 13.0);
        rest > 0.004 || vel.length() > 1.0
    }

    pub fn draw(&self, painter: &Painter, look: &Look) {
        let Some(tip) = self.pos else { return };
        let ink = Color32::from_rgba_unmultiplied(20, 20, 26, 210);

        // the real dab outline under the tip (light + dark ring reads on any colour)
        let ang = if look.follow && self.dir != Vec2::ZERO { self.dir.angle() } else { look.angle.to_radians() };
        let (rx, ry) = (look.radius.max(1.0), (look.radius * look.roundness.clamp(0.05, 1.0)).max(1.0));
        let ring: Vec<Pos2> = (0..48)
            .map(|i| {
                let t = i as f32 / 48.0 * std::f32::consts::TAU;
                let (x, y) = (t.cos() * rx, t.sin() * ry);
                tip + Vec2::new(x * ang.cos() - y * ang.sin(), x * ang.sin() + y * ang.cos())
            })
            .collect();
        painter.add(Shape::closed_line(ring.clone(), Stroke::new(2.5, Color32::from_black_alpha(110))));
        painter.add(Shape::closed_line(ring, Stroke::new(1.0, Color32::from_white_alpha(200))));

        // geometry: the hand holds the brush up and to the right; the tuft runs from the tip
        // to the ferrule and bends with `bend`, squashing shortens it and widens the belly
        let s = self.squash.clamp(-0.2, 1.2);
        let up = Vec2::new(0.5, -1.0).normalized();
        let wf = (look.radius * 0.9).clamp(6.0, 15.0);
        let tuft_len = 27.0 * (1.0 - 0.42 * s);
        let lean = self.bend * 16.0;
        let ferrule = tip + up * tuft_len + lean;
        let axis = (ferrule - tip).normalized();
        let n = axis.rot90();
        let handle_dir = (up + self.bend * 0.25).normalized();
        let hn = handle_dir.rot90();

        // soft shadow of the handle on the canvas
        let sh = Vec2::new(3.0, 4.0);
        let handle_start = ferrule + handle_dir * 9.0;
        let handle_end = handle_start + handle_dir * 44.0;
        let handle = |o: Vec2| {
            vec![
                handle_start + o + hn * wf * 0.45,
                handle_end + o + hn * wf * 0.28,
                handle_end + o - hn * wf * 0.28,
                handle_start + o - hn * wf * 0.45,
            ]
        };
        painter.add(Shape::convex_polygon(handle(sh), Color32::from_black_alpha(45), Stroke::NONE));
        painter.circle_filled(handle_end + sh, wf * 0.28, Color32::from_black_alpha(45));

        // handle: lacquered wood with a highlight down one side
        let wood = if look.eraser { Color32::from_rgb(70, 110, 160) } else { Color32::from_rgb(176, 62, 44) };
        painter.add(Shape::convex_polygon(handle(Vec2::ZERO), wood, Stroke::new(1.0, ink)));
        painter.circle(handle_end, wf * 0.28, wood, Stroke::new(1.0, ink));
        painter.line_segment([handle_start + hn * wf * 0.2, handle_end + hn * wf * 0.12], Stroke::new(1.5, Color32::from_white_alpha(90)));

        // ferrule: crimped metal band
        let f0 = ferrule;
        let f1 = ferrule + handle_dir * 9.5;
        let fw = wf * 0.5 + 1.0;
        let band = vec![f0 + n * fw, f1 + hn * (wf * 0.47), f1 - hn * (wf * 0.47), f0 - n * fw];
        painter.add(Shape::convex_polygon(band, Color32::from_rgb(196, 202, 212), Stroke::new(1.0, ink)));
        let mid = f0 + (f1 - f0) * 0.55;
        painter.line_segment([mid + n * fw * 0.95, mid - n * fw * 0.95], Stroke::new(1.0, Color32::from_rgb(120, 126, 138)));

        // tuft: belly bulges and the tip splays as the bristles are pushed down
        let belly_w = wf * (1.0 + 0.55 * s.max(0.0));
        let splay = (wf * 0.12 + s.max(0.0) * (look.radius * 0.9).clamp(wf * 0.3, wf * 1.1)).max(0.8);
        let at = |t: f32, w: f32| -> (Pos2, Pos2) {
            let c = f0 + (tip - f0) * t;
            (c + n * w * 0.5, c - n * w * 0.5)
        };
        let mut left = vec![];
        let mut right = vec![];
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            // width profile: ferrule → belly (at 40%) → tip
            let w = if t < 0.4 { wf + (belly_w - wf) * (t / 0.4).sqrt() } else { belly_w + (splay - belly_w) * ((t - 0.4) / 0.6).powf(1.6) };
            let (l, r) = at(t, w);
            left.push(l);
            right.push(r);
        }
        let mut outline = left.clone();
        outline.extend(right.iter().rev());
        let bristle = if look.eraser { Color32::from_rgb(240, 168, 180) } else { Color32::from_rgb(226, 196, 146) };
        painter.add(Shape::Path(PathShape::convex_polygon(outline, bristle, Stroke::new(1.2, ink))));
        if !look.eraser {
            // the paint-loaded tip (last 40%)
            let mut wet: Vec<Pos2> = left[6..].to_vec();
            wet.extend(right[6..].iter().rev());
            let paint = Color32::from_rgb(look.paint.r(), look.paint.g(), look.paint.b());
            painter.add(Shape::Path(PathShape::convex_polygon(wet, paint, Stroke::new(1.0, ink))));
            // a few bristle strands
            for k in [-0.25f32, 0.0, 0.25] {
                let a = f0 + n * wf * k;
                let b = f0 + (tip - f0) * 0.55 + n * belly_w * k;
                painter.line_segment([a, b], Stroke::new(0.8, Color32::from_rgba_unmultiplied(120, 90, 50, 140)));
            }
            // wet highlight
            let (hl, _) = at(0.72, belly_w * 0.55);
            painter.circle_filled(hl, (wf * 0.12).max(1.0), Color32::from_white_alpha(110));
        }
    }
}
