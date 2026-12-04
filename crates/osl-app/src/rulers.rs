//! Rulers & symmetry in the editor (Clip Studio-style special rulers).
//!
//! The guides themselves live in the sprite (`Sprite::guides`, math in `osl_core::guides`);
//! this module draws them over the canvas, edits them (Rulers tool, and handles with the
//! Select tool), snaps brush strokes while drawing and hosts the Rulers panel.
//! It is a child module of `app`, so `app.rs` only carries one-line hooks.

use super::{EditorApp, Tool, ACCENT};
use eframe::egui::{self, Color32, Key, Pos2, Rect, Response, Stroke, Ui, Vec2};
use egui_lucide::Lucide;
use osl_core::geom::P;
use osl_core::guides::{Guide, Guides, Ruler, RulerShape, Snapper, Symmetry, SymmetryMode};

const RULER: Color32 = Color32::from_rgb(96, 196, 255);
const SYM: Color32 = Color32::from_rgb(232, 112, 214);
/// Screen px: how close a press must be to a handle / ruler to grab it, or to snap a stroke.
const GRAB: f32 = 9.0;
const NEAR: f32 = 12.0;
/// Screen px from the symmetry centre to its rotation knob.
const KNOB: f32 = 46.0;

/// The kind of ruler the Rulers tool creates.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NewRuler {
    #[default]
    Line,
    Curve,
    Concentric,
    Perspective1,
    Perspective2,
}

impl NewRuler {
    const ALL: [(NewRuler, Lucide, &'static str); 5] = [
        (NewRuler::Line, Lucide::RulerDimensionLine, "Straight ruler: drag from one end to the other"),
        (NewRuler::Curve, Lucide::Spline, "Curve ruler: click points, double-click or Enter to finish, Esc cancels"),
        (NewRuler::Concentric, Lucide::CircleDashed, "Concentric circle ruler: drag from the centre to the rim (the side handles set ellipse aspect and angle)"),
        (NewRuler::Perspective1, Lucide::Triangle, "1-point perspective: click the vanishing point"),
        (NewRuler::Perspective2, Lucide::Box, "2-point perspective: drag from one vanishing point to the other"),
    ];
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    Handle(usize, usize),
    Body(usize, P),
    SymCenter,
    SymKnob,
}

/// Editor-side ruler state (not saved): tool options, the ruler being drawn, the grabbed
/// handle and the snapper of the stroke in progress.
#[derive(Default)]
pub struct RulerUi {
    pub new_kind: NewRuler,
    pub selected: Option<usize>,
    draft: Vec<P>,
    drag_from: Option<P>,
    grab: Option<Grab>,
    snapper: Option<Snapper>,
}

impl RulerUi {
    /// A brush stroke starts at `start` (sprite px): pick the ruler it snaps to, if any.
    pub fn begin_stroke(&mut self, g: &Guides, start: P, zoom: f32) {
        self.snapper = g.begin_snap(start, NEAR / zoom.max(0.01));
    }

    /// Snap one stroke point (pressure kept). Identity when the stroke is free.
    pub fn snap(&mut self, q: [f32; 3]) -> [f32; 3] {
        match &mut self.snapper {
            Some(s) => s.snap3(q),
            None => q,
        }
    }

    pub fn end_stroke(&mut self) {
        self.snapper = None;
    }
}

fn icon(i: Lucide, size: f32, on: bool) -> egui::Image<'static> {
    i.size(size).stroke_width(1.75).color(if on { Color32::WHITE } else { Color32::from_gray(185) }).image()
}

fn icon_toggle(ui: &mut Ui, on: bool, i: Lucide, tip: &str) -> bool {
    ui.add(egui::Button::selectable(on, icon(i, 16.0, on)).min_size(Vec2::splat(26.0))).on_hover_text(tip).clicked()
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

/// The canvas view (rotation / flip aware), with short names for the two mappings.
struct View {
    v: crate::view::View,
    zoom: f32,
}

impl View {
    fn s(&self, p: P) -> Pos2 {
        self.v.to_screen(p)
    }
    fn p(&self, s: Pos2) -> P {
        self.v.to_sprite(s)
    }
}

/// Points of an infinite line through `o` along `d`, long enough to cross any canvas.
fn long_line(v: &View, o: P, d: P) -> [Pos2; 2] {
    let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
    let k = 1e5 / l;
    [v.s([o[0] - d[0] * k, o[1] - d[1] * k]), v.s([o[0] + d[0] * k, o[1] + d[1] * k])]
}

fn ellipse_pts(v: &View, c: P, r: f32, aspect: f32, angle: f32) -> Vec<Pos2> {
    (0..=96).map(|i| v.s(Ruler::ellipse_point(c, r, aspect, angle, i as f32 / 96.0 * std::f32::consts::TAU))).collect()
}

fn handle(painter: &egui::Painter, p: Pos2, col: Color32, hot: bool) {
    painter.circle_filled(p, if hot { 6.0 } else { 4.5 }, Color32::from_gray(20));
    painter.circle_stroke(p, if hot { 6.0 } else { 4.5 }, Stroke::new(1.8, col));
}

impl EditorApp {
    /// The current sprite's guides (default when there is no sprite).
    pub(super) fn guides(&self) -> Guides {
        self.current_sprite().map(|s| s.guides.clone()).unwrap_or_default()
    }

    /// Store edited guides on the current sprite: one undo step per interaction, saved with the
    /// file, no re-render (guides are never drawn into the art).
    pub(super) fn set_guides(&mut self, g: Guides) {
        if self.guides() == g {
            return;
        }
        self.begin_edit();
        if let Some(s) = self.sprite.clone().and_then(|id| self.project.sprite_mut(&id).ok()) {
            s.guides = g;
            self.dirty = true;
        }
    }

    // ---------------------------------------------------------------- toolbar & panel

    /// Tool bar for the Rulers tool: ruler kind, show / snap toggles.
    pub(super) fn rulers_toolbar(&mut self, ui: &mut Ui) {
        for (k, i, tip) in NewRuler::ALL {
            if icon_toggle(ui, self.rulers.new_kind == k, i, tip) {
                self.rulers.new_kind = k;
                self.rulers.draft.clear();
            }
        }
        ui.separator();
        let mut g = self.guides();
        show_snap_toggles(ui, &mut g);
        self.set_guides(g);
        ui.weak(match self.rulers.new_kind {
            NewRuler::Curve if !self.rulers.draft.is_empty() => "click more points · double-click / Enter finishes · Esc cancels",
            _ => "drag handles to edit · drag a ruler to move it · right-click deletes",
        });
    }

    /// Compact symmetry picker for the brush tool bar and Brush panel (replaces "mirror").
    pub(super) fn symmetry_quick(&mut self, ui: &mut Ui) {
        let mut g = self.guides();
        let s = &mut g.symmetry;
        let label = match s.mode {
            SymmetryMode::Radial => format!("radial {}", s.segments),
            m => m.label().to_string(),
        };
        ui.add(icon(Lucide::TrianglesCenterlineDashedVertical, 16.0, s.is_on()));
        egui::ComboBox::from_id_salt(("symmetry", ui.scope_id())).width(86.0).selected_text(label).show_ui(ui, |ui| {
            for m in SymmetryMode::ALL {
                if ui.selectable_label(s.mode == m, m.label()).clicked() {
                    s.mode = m;
                    if m != SymmetryMode::Off {
                        g.hidden = false;
                    }
                }
            }
        }).response.on_hover_text("Symmetry ruler: strokes are mirrored / repeated around its centre. Move the centre with the Rulers or Select tool; more in the Rulers panel.");
        if g.symmetry.mode == SymmetryMode::Radial {
            ui.add(egui::DragValue::new(&mut g.symmetry.segments).range(2..=32).prefix("× "));
        }
        self.set_guides(g);
    }

    /// The Rulers panel: show / snap, symmetry settings, the list of rulers.
    pub(super) fn rulers_panel(&mut self, ui: &mut Ui) {
        if self.current_sprite().is_none() {
            ui.weak("No sprite");
            return;
        }
        let mut g = self.guides();
        egui::ScrollArea::vertical().id_salt("rulers_panel").show(ui, |ui| {
            ui.horizontal(|ui| show_snap_toggles(ui, &mut g));
            ui.add_space(4.0);
            egui::CollapsingHeader::new("Symmetry").default_open(true).show(ui, |ui| symmetry_settings(ui, &mut g.symmetry));
            egui::CollapsingHeader::new("Rulers").default_open(true).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("new:");
                    for (k, i, tip) in NewRuler::ALL {
                        if icon_toggle(ui, self.tool == Tool::Ruler && self.rulers.new_kind == k, i, tip) {
                            self.rulers.new_kind = k;
                            self.rulers.draft.clear();
                            self.tool = Tool::Ruler;
                        }
                    }
                });
                if g.rulers.is_empty() {
                    ui.weak("No rulers yet: pick a kind and draw it on the canvas.");
                }
                let mut remove = None;
                for (i, r) in g.rulers.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::image(icon(if r.visible { Lucide::Eye } else { Lucide::EyeOff }, 14.0, false)).min_size(Vec2::new(22.0, 20.0))).on_hover_text("show / hide (hidden rulers don't snap)").clicked() {
                            r.visible = !r.visible;
                        }
                        if ui.selectable_label(self.rulers.selected == Some(i), format!("{} {}", i + 1, r.kind())).clicked() {
                            self.rulers.selected = Some(i);
                        }
                        if ui.add(egui::Button::image(icon(Lucide::Trash, 14.0, false)).min_size(Vec2::new(22.0, 20.0))).on_hover_text("delete ruler").clicked() {
                            remove = Some(i);
                        }
                    });
                    if self.rulers.selected == Some(i) {
                        ruler_settings(ui, r);
                    }
                }
                if let Some(i) = remove {
                    g.rulers.remove(i);
                    self.rulers.selected = None;
                }
            });
            ui.add_space(6.0);
            ui.weak("Strokes that start on a ruler follow it; with snap on, every stroke follows the nearest ruler (parallel / concentric / toward a vanishing point). Rulers and symmetry are saved with the sprite and never rendered.");
        });
        self.set_guides(g);
    }

    // ---------------------------------------------------------------- canvas

    /// Canvas input for rulers. Rulers tool: create rulers and edit them. Select tool: only
    /// grabs ruler / symmetry handles. Returns true when the pointer is busy with a ruler (the
    /// tool's own handling must be skipped).
    pub(super) fn rulers_input(&mut self, ui: &Ui, resp: &Response, view: &crate::view::View) -> bool {
        let zoom = view.zoom;
        let creating = self.tool == Tool::Ruler;
        let Some((w, h)) = self.current_sprite().map(|s| (s.width as f32, s.height as f32)) else { return false };
        let mut g = self.guides();
        if g.hidden && !creating {
            self.rulers.grab = None;
            return false;
        }
        let v = View { v: *view, zoom };
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let st = &mut self.rulers;
        let mut busy = st.grab.is_some();

        if resp.drag_started_by(egui::PointerButton::Primary) || (resp.clicked() && !creating) || resp.secondary_clicked() {
            // a drag is only reported after the pointer moved a few px: hit-test where it was pressed
            let press = ui.input(|i| i.pointer.press_origin()).filter(|_| resp.drag_started());
            if let Some(p) = press.or(pointer) {
                st.grab = hit(&g, w, h, &v, p, creating);
                if let Some(Grab::Handle(i, _) | Grab::Body(i, _)) = st.grab {
                    st.selected = Some(i);
                }
                if resp.secondary_clicked() {
                    // right-click on a ruler deletes it; anywhere else is the canvas menu's
                    busy = false;
                    if let Some(Grab::Handle(i, _) | Grab::Body(i, _)) = st.grab {
                        g.rulers.remove(i);
                        st.selected = None;
                        busy = true;
                    }
                    st.grab = None;
                } else if resp.clicked() {
                    // a click (no drag) just selects
                    busy = st.grab.is_some();
                    st.grab = None;
                } else {
                    busy = st.grab.is_some();
                }
                if creating && !busy && !resp.secondary_clicked() && st.new_kind != NewRuler::Curve {
                    st.drag_from = Some(v.p(p));
                }
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let (Some(grab), Some(p)) = (st.grab, pointer) {
                let sp = v.p(p);
                let c = g.symmetry.center_in(w, h);
                match grab {
                    Grab::Handle(i, k) => g.rulers[i].set_handle(k, sp),
                    Grab::Body(i, last) => {
                        g.rulers[i].translate(sub(sp, last));
                        st.grab = Some(Grab::Body(i, sp));
                    }
                    Grab::SymCenter => g.symmetry.center = Some([sp[0].round(), sp[1].round()]),
                    Grab::SymKnob => {
                        let d = sub(sp, c);
                        // knob sits on the axis "above" the centre: angle 0 = straight up
                        let mut a = d[0].atan2(-d[1]).to_degrees();
                        if ui.input(|i| i.modifiers.shift) {
                            a = (a / 15.0).round() * 15.0;
                        }
                        g.symmetry.angle = a;
                    }
                }
            }
        }
        if resp.drag_stopped() {
            st.grab = None;
            if let (Some(a), Some(p)) = (st.drag_from.take(), pointer) {
                let b = v.p(p);
                let far = (b[0] - a[0]).hypot(b[1] - a[1]) * zoom > 4.0;
                let shape = match st.new_kind {
                    NewRuler::Line if far => Some(RulerShape::Line { a, b }),
                    NewRuler::Concentric if far => Some(RulerShape::Concentric { center: a, radius: (b[0] - a[0]).hypot(b[1] - a[1]), aspect: 1.0, angle: 0.0 }),
                    NewRuler::Perspective2 if far => Some(RulerShape::Perspective { vps: vec![a, b], grid: true }),
                    NewRuler::Perspective1 => Some(RulerShape::Perspective { vps: vec![a], grid: true }),
                    _ => None,
                };
                if let Some(s) = shape {
                    g.rulers.push(Ruler::new(s));
                    st.selected = Some(g.rulers.len() - 1);
                    g.hidden = false;
                }
            }
        }
        if creating {
            // clicks: 1-point vanishing point, curve points
            if resp.clicked() && !busy {
                if let Some(p) = pointer {
                    match st.new_kind {
                        NewRuler::Curve => st.draft.push(v.p(p)),
                        NewRuler::Perspective1 => {
                            g.rulers.push(Ruler::new(RulerShape::Perspective { vps: vec![v.p(p)], grid: true }));
                            st.selected = Some(g.rulers.len() - 1);
                            g.hidden = false;
                        }
                        _ => {}
                    }
                }
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            if resp.double_clicked() {
                st.draft.pop();
            }
            if (resp.double_clicked() || enter) && st.draft.len() >= 2 {
                g.rulers.push(Ruler::new(RulerShape::Curve { points: std::mem::take(&mut st.draft) }));
                st.selected = Some(g.rulers.len() - 1);
                g.hidden = false;
            }
            if esc {
                st.draft.clear();
                st.drag_from = None;
            }
            // a right-click that missed every ruler still opens the canvas menu
            if !resp.secondary_clicked() {
                busy = true;
            }
        }
        self.set_guides(g);
        busy
    }

    /// Draw rulers, the symmetry axes, the ruler being created and the guide the current stroke
    /// snaps to.
    pub(super) fn rulers_overlay(&self, painter: &egui::Painter, resp: &Response, view: &crate::view::View, canvas: Rect) {
        let zoom = view.zoom;
        let Some(sprite) = self.current_sprite() else { return };
        let (w, h) = (sprite.width as f32, sprite.height as f32);
        let g = &sprite.guides;
        let v = View { v: *view, zoom };
        let st = &self.rulers;
        let editing = matches!(self.tool, Tool::Ruler | Tool::Select);
        let hover = resp.hover_pos();
        let hot = hover.and_then(|p| hit(g, w, h, &v, p, self.tool == Tool::Ruler)).filter(|_| st.grab.is_none()).or(st.grab);

        if !g.hidden {
            // symmetry
            let s = &g.symmetry;
            if s.is_on() {
                let c = s.center_in(w, h);
                let ax = s.axis();
                let faint = Stroke::new(1.0, SYM.linear_multiply(0.75));
                let canvas_painter = painter.with_clip_rect(canvas.expand(1.0).intersect(painter.clip_rect()));
                match s.mode {
                    SymmetryMode::Mirror => canvas_painter.extend(egui::Shape::dashed_line(&long_line(&v, c, ax), faint, 7.0, 4.0)),
                    SymmetryMode::MirrorBoth => {
                        canvas_painter.extend(egui::Shape::dashed_line(&long_line(&v, c, ax), faint, 7.0, 4.0));
                        canvas_painter.extend(egui::Shape::dashed_line(&long_line(&v, c, [-ax[1], ax[0]]), faint, 7.0, 4.0));
                    }
                    SymmetryMode::Radial => {
                        let n = s.segments.clamp(2, 32);
                        for k in 0..n {
                            let a = std::f32::consts::TAU * k as f32 / n as f32;
                            let (sn, cs) = a.sin_cos();
                            let d = [-(ax[0] * cs - ax[1] * sn), -(ax[0] * sn + ax[1] * cs)];
                            let end = [c[0] + d[0] * 1e5, c[1] + d[1] * 1e5];
                            canvas_painter.extend(egui::Shape::dashed_line(&[v.s(c), v.s(end)], faint, 7.0, 4.0));
                            if s.mirror {
                                // the in-segment mirror line, halfway to the next spoke
                                let a2 = a + std::f32::consts::PI / n as f32;
                                let (sn, cs) = a2.sin_cos();
                                let d = [-(ax[0] * cs - ax[1] * sn), -(ax[0] * sn + ax[1] * cs)];
                                canvas_painter.line_segment([v.s(c), v.s([c[0] + d[0] * 1e5, c[1] + d[1] * 1e5])], Stroke::new(1.0, SYM.linear_multiply(0.3)));
                            }
                        }
                    }
                    SymmetryMode::Off => {}
                }
                if editing {
                    let cs = v.s(c);
                    let knob = cs + Vec2::new(-ax[0], -ax[1]) * KNOB;
                    painter.line_segment([cs, knob], Stroke::new(1.0, SYM));
                    handle(painter, knob, SYM, hot == Some(Grab::SymKnob));
                    let r = if hot == Some(Grab::SymCenter) { 7.0 } else { 5.5 };
                    let dia = vec![cs + Vec2::new(0.0, -r), cs + Vec2::new(r, 0.0), cs + Vec2::new(0.0, r), cs + Vec2::new(-r, 0.0)];
                    painter.add(egui::Shape::convex_polygon(dia, Color32::from_gray(20), Stroke::new(1.8, SYM)));
                }
            }

            // rulers
            for (i, r) in g.rulers.iter().enumerate().filter(|(_, r)| r.visible) {
                let sel = st.selected == Some(i) && editing;
                let col = if sel { RULER } else { RULER.linear_multiply(0.8) };
                let main = Stroke::new(if sel { 2.0 } else { 1.5 }, col);
                let faint = Stroke::new(1.0, RULER.linear_multiply(0.3));
                match &r.shape {
                    RulerShape::Line { a, b } => {
                        painter.extend(egui::Shape::dashed_line(&long_line(&v, *a, sub(*b, *a)), faint, 6.0, 5.0));
                        painter.line_segment([v.s(*a), v.s(*b)], main);
                    }
                    RulerShape::Curve { points } => {
                        let pts: Vec<Pos2> = Ruler::curve_polyline(points).into_iter().map(|p| v.s(p)).collect();
                        painter.add(egui::Shape::line(pts, main));
                    }
                    RulerShape::Concentric { center, radius, aspect, angle } => {
                        for k in [0.5, 1.5] {
                            painter.add(egui::Shape::closed_line(ellipse_pts(&v, *center, radius * k, *aspect, *angle), faint));
                        }
                        painter.add(egui::Shape::closed_line(ellipse_pts(&v, *center, *radius, *aspect, *angle), main));
                        let c = v.s(*center);
                        painter.line_segment([c - Vec2::X * 5.0, c + Vec2::X * 5.0], main);
                        painter.line_segment([c - Vec2::Y * 5.0, c + Vec2::Y * 5.0], main);
                    }
                    RulerShape::Perspective { vps, .. } => {
                        if vps.len() >= 2 {
                            painter.line_segment(long_line(&v, vps[0], sub(vps[1], vps[0])), main);
                        } else if let Some(vp) = vps.first() {
                            painter.line_segment(long_line(&v, *vp, [1.0, 0.0]), main);
                        }
                        let faint = Stroke::new(1.0, RULER.linear_multiply(if sel { 0.3 } else { 0.14 }));
                        for vp in vps {
                            for k in 0..24 {
                                let a = std::f32::consts::TAU * k as f32 / 24.0;
                                painter.line_segment([v.s(*vp), v.s([vp[0] + a.cos() * 1e5, vp[1] + a.sin() * 1e5])], faint);
                            }
                        }
                    }
                }
                if editing {
                    for (k, p) in r.handles().into_iter().enumerate() {
                        handle(painter, v.s(p), col, hot == Some(Grab::Handle(i, k)));
                    }
                }
            }
        }

        // ruler being created
        if self.tool == Tool::Ruler {
            let ink = Stroke::new(1.5, ACCENT);
            if let (Some(a), Some(p)) = (st.drag_from, hover.or(resp.interact_pointer_pos())) {
                let (a, b) = (v.s(a), p);
                match st.new_kind {
                    NewRuler::Concentric => {
                        painter.circle_stroke(a, a.distance(b), ink);
                    }
                    NewRuler::Perspective1 => {}
                    _ => {
                        painter.line_segment([a, b], ink);
                    }
                }
                handle(painter, a, ACCENT, false);
            }
            if !st.draft.is_empty() {
                let mut pts = st.draft.clone();
                if let Some(hp) = hover {
                    pts.push(v.p(hp));
                }
                let line: Vec<Pos2> = Ruler::curve_polyline(&pts).into_iter().map(|p| v.s(p)).collect();
                painter.add(egui::Shape::line(line, ink));
                for p in &st.draft {
                    handle(painter, v.s(*p), ACCENT, false);
                }
            }
        }

        // the guide the stroke in progress follows
        if let Some(sn) = &st.snapper {
            let hi = Stroke::new(1.5, Color32::from_rgb(140, 255, 170).linear_multiply(0.85));
            match sn.guide() {
                Some(Guide::Line { origin, dir }) => {
                    painter.line_segment(long_line(&v, *origin, *dir), hi);
                }
                Some(Guide::Ellipse { center, radius, aspect, angle }) => {
                    painter.add(egui::Shape::closed_line(ellipse_pts(&v, *center, *radius, *aspect, *angle), hi));
                }
                Some(Guide::Path { pts, offset }) => {
                    let line: Vec<Pos2> = pts
                        .windows(2)
                        .map(|w| {
                            let d = sub(w[1], w[0]);
                            let l = d[0].hypot(d[1]).max(1e-6);
                            v.s([w[0][0] - d[1] / l * offset, w[0][1] + d[0] / l * offset])
                        })
                        .collect();
                    painter.add(egui::Shape::line(line, hi));
                }
                None => {
                    painter.circle_stroke(v.s(sn.start()), 6.0, hi);
                }
            }
        }

        // live symmetric copies of the stroke being drawn
        if matches!(self.tool, Tool::Brush | Tool::Eraser) && self.stroke_pts.len() >= 2 && !g.hidden && g.symmetry.is_on() {
            let c = osl_core::Color::parse(&self.brush.color).unwrap_or(osl_core::Color::BLACK).0;
            let col = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 150);
            for copy in g.symmetry.apply(&self.stroke_pts, w, h).into_iter().skip(1) {
                for seg in copy.windows(2) {
                    painter.line_segment([v.s([seg[0][0], seg[0][1]]), v.s([seg[1][0], seg[1][1]])], Stroke::new((self.brush.width * seg[0][2] * zoom).max(1.0), col));
                }
            }
        }
    }
}

/// What a press at screen point `p` grabs. Handles first, then the symmetry centre / knob,
/// then (Rulers tool only) a ruler's body.
fn hit(g: &Guides, w: f32, h: f32, v: &View, p: Pos2, bodies: bool) -> Option<Grab> {
    if g.hidden {
        return None;
    }
    let mut best: Option<(f32, Grab)> = None;
    let consider = |best: &mut Option<(f32, Grab)>, d: f32, gr: Grab| {
        if d < GRAB && best.is_none_or(|b| d < b.0) {
            *best = Some((d, gr));
        }
    };
    for (i, r) in g.rulers.iter().enumerate().filter(|(_, r)| r.visible) {
        for (k, q) in r.handles().into_iter().enumerate() {
            consider(&mut best, v.s(q).distance(p), Grab::Handle(i, k));
        }
    }
    if g.symmetry.is_on() {
        let c = v.s(g.symmetry.center_in(w, h));
        let ax = g.symmetry.axis();
        consider(&mut best, c.distance(p), Grab::SymCenter);
        consider(&mut best, (c + Vec2::new(-ax[0], -ax[1]) * KNOB).distance(p), Grab::SymKnob);
    }
    if best.is_none() && bodies {
        let sp = v.p(p);
        for (i, r) in g.rulers.iter().enumerate().filter(|(_, r)| r.visible) {
            // perspective rulers are moved by their vanishing points only
            if !matches!(r.shape, RulerShape::Perspective { .. }) {
                consider(&mut best, r.distance(sp) * v.zoom, Grab::Body(i, sp));
            }
        }
    }
    best.map(|b| b.1)
}

fn show_snap_toggles(ui: &mut Ui, g: &mut Guides) {
    if icon_toggle(ui, !g.hidden, if g.hidden { Lucide::EyeOff } else { Lucide::Eye }, "Show rulers and symmetry (hidden ones don't snap or mirror)") {
        g.hidden = !g.hidden;
    }
    if icon_toggle(ui, g.snap, Lucide::Magnet, "Snap every stroke to the nearest ruler (off: only strokes that start on a ruler)") {
        g.snap = !g.snap;
    }
}

fn symmetry_settings(ui: &mut Ui, s: &mut Symmetry) {
    ui.horizontal_wrapped(|ui| {
        for (m, i) in [
            (SymmetryMode::Off, Lucide::Minus),
            (SymmetryMode::Mirror, Lucide::TrianglesCenterlineDashedVertical),
            (SymmetryMode::MirrorBoth, Lucide::Columns2),
            (SymmetryMode::Radial, Lucide::Snowflake),
        ] {
            if icon_toggle(ui, s.mode == m, i, m.label()) {
                s.mode = m;
            }
        }
        ui.label(s.mode.label());
    });
    if !s.is_on() {
        return;
    }
    if s.mode == SymmetryMode::Radial {
        ui.add(egui::Slider::new(&mut s.segments, 2..=32).text("segments"));
        ui.checkbox(&mut s.mirror, "mirror in each segment (kaleidoscope)");
    }
    ui.add(egui::Slider::new(&mut s.angle, -180.0..=180.0).suffix("°").text("axis angle"));
    ui.horizontal(|ui| {
        ui.label("centre");
        match &mut s.center {
            Some(c) => {
                ui.add(egui::DragValue::new(&mut c[0]).speed(0.5).prefix("x "));
                ui.add(egui::DragValue::new(&mut c[1]).speed(0.5).prefix("y "));
                if ui.add(egui::Button::image(icon(Lucide::Crosshair, 14.0, false))).on_hover_text("back to the middle of the sprite").clicked() {
                    s.center = None;
                }
            }
            None => {
                ui.weak("sprite middle (drag the ◆ handle to move)");
            }
        }
    });
}

fn ruler_settings(ui: &mut Ui, r: &mut Ruler) {
    ui.indent("ruler_settings", |ui| match &mut r.shape {
        RulerShape::Line { a, b } => {
            for (n, p) in [("a", a), ("b", b)] {
                ui.horizontal(|ui| {
                    ui.label(n);
                    ui.add(egui::DragValue::new(&mut p[0]).speed(0.5).prefix("x "));
                    ui.add(egui::DragValue::new(&mut p[1]).speed(0.5).prefix("y "));
                });
            }
        }
        RulerShape::Curve { points } => {
            ui.weak(format!("{} points · drag them on the canvas", points.len()));
        }
        RulerShape::Concentric { radius, aspect, angle, .. } => {
            ui.add(egui::DragValue::new(radius).range(1.0..=10000.0).speed(0.5).prefix("radius "));
            ui.add(egui::Slider::new(aspect, 0.05..=1.0).text("aspect"));
            ui.add(egui::Slider::new(angle, -180.0..=180.0).suffix("°").text("angle"));
        }
        RulerShape::Perspective { grid, .. } => {
            ui.checkbox(grid, "also vertical (and horizontal for 1-point) lines");
        }
    });
}
