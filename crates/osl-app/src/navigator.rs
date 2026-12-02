//! Navigator panel: a thumbnail of the sprite with the visible part of the canvas outlined
//! (drag it to pan), zoom presets, and a rotation dial.

use crate::view::{self, View};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;

/// What the canvas currently shows.
pub struct NavState<'a> {
    pub thumb: Option<&'a egui::TextureHandle>,
    pub view: View,
    /// The canvas viewport on screen (last frame).
    pub viewport: Rect,
}

/// A change asked for in the navigator.
pub enum NavCmd {
    /// Put this sprite point in the middle of the canvas.
    CenterOn([f32; 2]),
    Fit,
    Zoom(f32),
    Rotation(f32),
    Flip,
    Reset,
}

const ACCENT: Color32 = Color32::from_rgb(240, 138, 75);

pub fn show(ui: &mut Ui, st: &NavState) -> Vec<NavCmd> {
    let mut out = vec![];
    let v = st.view;
    let size = v.size;

    // thumbnail + viewport outline
    let avail = ui.available_width().max(60.0);
    let box_h = (avail * 0.75).clamp(80.0, 260.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(avail, box_h), Sense::click_and_drag());
    let area = resp.rect.shrink(6.0);
    painter.rect_filled(resp.rect, 4.0, Color32::from_rgb(28, 30, 36));
    let k = (area.width() / size.x.max(1.0)).min(area.height() / size.y.max(1.0));
    let thumb = Rect::from_center_size(area.center(), size * k);
    let thumb_view = View::new(thumb.center(), Vec2::ZERO, size, k, 0.0, false);
    thumb_view.checkerboard(&painter, resp.rect, 6.0, Color32::from_gray(235), Color32::from_gray(212));
    if let Some(t) = st.thumb {
        painter.image(t.id(), thumb, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
    painter.rect_stroke(thumb, 0.0, Stroke::new(1.0, Color32::from_gray(90)), egui::StrokeKind::Outside);
    if st.viewport.is_positive() {
        let vp = st.viewport;
        let corners: Vec<Pos2> = [vp.left_top(), vp.right_top(), vp.right_bottom(), vp.left_bottom()]
            .iter()
            .map(|p| thumb_view.to_screen(v.to_sprite(*p)))
            .collect();
        let clip = painter.with_clip_rect(resp.rect);
        clip.add(egui::Shape::convex_polygon(corners.clone(), ACCENT.linear_multiply(0.12), Stroke::NONE));
        view::outline(&clip, &corners, Stroke::new(1.5, ACCENT));
        // the sprite's "up" as seen on the canvas
        let top = thumb_view.to_screen(v.to_sprite(Pos2::new(vp.center().x, vp.min.y)));
        clip.circle_filled(top, 2.5, ACCENT);
    }
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            out.push(NavCmd::CenterOn(thumb_view.to_sprite(p)));
        }
    }
    resp.on_hover_text("Drag to move around the canvas");

    // zoom
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if ui.add(crate::app::icon_text_button(Lucide::Maximize, "Fit")).on_hover_text("Fit the sprite in the window").clicked() {
            out.push(NavCmd::Fit);
        }
        for z in [1.0f32, 2.0, 4.0] {
            if ui.add(egui::Button::selectable((v.zoom - z).abs() < 1e-3, format!("{:.0}%", z * 100.0))).clicked() {
                out.push(NavCmd::Zoom(z));
            }
        }
    });
    let mut zoom = v.zoom;
    if ui.add(egui::Slider::new(&mut zoom, 0.1..=32.0).logarithmic(true).custom_formatter(|z, _| format!("{:.0}%", z * 100.0)).text("zoom")).changed() {
        out.push(NavCmd::Zoom(zoom));
    }

    // rotation
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if let Some(r) = dial(ui, v.rotation) {
            out.push(NavCmd::Rotation(r));
        }
        ui.vertical(|ui| {
            let mut r = view::normalize_deg(v.rotation);
            if ui.add(egui::Slider::new(&mut r, -180.0..=180.0).step_by(1.0).suffix("°").text("rotate")).changed() {
                out.push(NavCmd::Rotation(r));
            }
            ui.horizontal(|ui| {
                if crate::app::small_icon_button(ui, Lucide::RotateCcw, "Rotate left 15°").clicked() {
                    out.push(NavCmd::Rotation(view::snap_deg(v.rotation - 15.0, 15.0)));
                }
                if crate::app::small_icon_button(ui, Lucide::RotateCw, "Rotate right 15°").clicked() {
                    out.push(NavCmd::Rotation(view::snap_deg(v.rotation + 15.0, 15.0)));
                }
                let flip = egui::Button::selectable(v.flip, Lucide::ArrowLeftRight.size(16.0).stroke_width(1.75).color(Color32::from_gray(210)).image());
                if ui.add(flip).on_hover_text("Flip the view horizontally").clicked() {
                    out.push(NavCmd::Flip);
                }
                if ui.add(crate::app::icon_text_button(Lucide::LocateFixed, "Reset")).on_hover_text("No rotation, no flip, fit to window").clicked() {
                    out.push(NavCmd::Reset);
                }
            });
        });
    });
    out
}

/// A round dial showing the view rotation; drag to turn (Shift snaps to 15°).
fn dial(ui: &mut Ui, rotation: f32) -> Option<f32> {
    let (resp, painter) = ui.allocate_painter(Vec2::splat(56.0), Sense::click_and_drag());
    let c = resp.rect.center();
    let r = 24.0;
    let vis = ui.style().interact(&resp);
    painter.circle(c, r, ui.visuals().extreme_bg_color, vis.fg_stroke);
    for i in 0..24 {
        let a = (i as f32 * 15.0).to_radians();
        let d = Vec2::new(a.sin(), -a.cos());
        let inner = if i % 6 == 0 { r - 6.0 } else { r - 3.0 };
        painter.line_segment([c + d * inner, c + d * r], Stroke::new(1.0, Color32::from_gray(110)));
    }
    let a = rotation.to_radians();
    let d = Vec2::new(a.sin(), -a.cos());
    painter.line_segment([c, c + d * (r - 2.0)], Stroke::new(2.0, ACCENT));
    painter.circle_filled(c + d * (r - 2.0), 3.0, ACCENT);
    let resp = resp.on_hover_text("Drag to rotate the view (Shift snaps to 15°), double-click to reset");
    if resp.double_clicked() {
        return Some(0.0);
    }
    if resp.dragged() || resp.clicked() {
        let p = resp.interact_pointer_pos()?;
        let v = p - c;
        if v.length() < 3.0 {
            return None;
        }
        let mut deg = v.x.atan2(-v.y).to_degrees();
        if ui.input(|i| i.modifiers.shift) {
            deg = view::snap_deg(deg, 15.0);
        }
        return Some(view::normalize_deg(deg));
    }
    None
}
