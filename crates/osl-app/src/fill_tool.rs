//! Fill (paint bucket) and Gradient tools: their settings, toolbar row and canvas interaction.
//! A child module of `app` so it can reach the editor's state; `app.rs` only routes to it.

use super::{sprite_to_screen, EditorApp, ACCENT};
use eframe::egui::{self, Color32, Pos2, Stroke, Ui};
use osl_core::fill::{even_stops, FillParams, GradientKind, Refer};
use osl_core::ops::NodeRef;
use osl_core::*;

pub struct FillTool {
    tolerance: f32,
    gap: f32,
    expand: f32,
    leftovers: f32,
    /// "layer", "all" or a layer id.
    refer: String,
    kind: GradientKind,
    /// Fade from the fill colour to transparent instead of fill → ink colour.
    to_transparent: bool,
    /// Put the gradient on the selected item's fill instead of a new clipped layer.
    on_selected: bool,
    drag: Option<[f32; 2]>,
}

impl Default for FillTool {
    fn default() -> Self {
        FillTool {
            tolerance: 0.1,
            gap: 2.0,
            expand: 1.0,
            leftovers: 12.0,
            refer: "all".into(),
            kind: GradientKind::Linear,
            to_transparent: false,
            on_selected: false,
            drag: None,
        }
    }
}

/// Toolbar row for the Fill tool.
pub(super) fn fill_toolbar(app: &mut EditorApp, ui: &mut Ui) {
    ui.label("fill");
    super::inspector::color_button(ui, &mut app.fill_color);
    let layers: Vec<(String, String)> = app.current_sprite().map(|s| s.layers.iter().rev().map(|l| (l.id.clone(), l.name.clone())).collect()).unwrap_or_default();
    let t = &mut app.fill_tool;
    let label = match t.refer.as_str() {
        "layer" => "this layer".to_string(),
        "all" => "all layers".to_string(),
        id => layers.iter().find(|(l, _)| l == id).map(|(_, n)| format!("ref: {n}")).unwrap_or_else(|| "all layers".into()),
    };
    egui::ComboBox::from_id_salt("fill_refer").width(110.0).selected_text(label).show_ui(ui, |ui| {
        ui.selectable_value(&mut t.refer, "layer".into(), "this layer");
        ui.selectable_value(&mut t.refer, "all".into(), "all layers");
        ui.separator();
        for (id, name) in &layers {
            ui.selectable_value(&mut t.refer, id.clone(), format!("ref: {name}"));
        }
    }).response.on_hover_text("Refer to: which pixels define the region's edges. Put line art on its own layer and pick it here to fill on another layer.");
    ui.add(egui::DragValue::new(&mut t.tolerance).range(0.0..=1.0).speed(0.005).prefix("tolerance ").fixed_decimals(2))
        .on_hover_text("How different a colour may be and still count as inside");
    ui.add(egui::DragValue::new(&mut t.gap).range(0.0..=20.0).speed(0.1).prefix("close gaps ").suffix(" px"))
        .on_hover_text("Close openings in the line art up to this wide");
    ui.add(egui::DragValue::new(&mut t.expand).range(-10.0..=10.0).speed(0.05).prefix("area scaling ").suffix(" px"))
        .on_hover_text("Grow the fill under the lines' soft edge (negative shrinks it)");
    ui.add(egui::DragValue::new(&mut t.leftovers).range(0.0..=200.0).speed(0.5).prefix("leftovers ").suffix(" px²"))
        .on_hover_text("Also fill unfilled specks up to this size");
}

/// Toolbar row for the Gradient tool.
pub(super) fn gradient_toolbar(app: &mut EditorApp, ui: &mut Ui) {
    let t = &mut app.fill_tool;
    ui.selectable_value(&mut t.kind, GradientKind::Linear, "linear");
    ui.selectable_value(&mut t.kind, GradientKind::Radial, "radial");
    ui.separator();
    super::inspector::color_button(ui, &mut app.fill_color);
    ui.label("→");
    if !t.to_transparent {
        super::inspector::color_button(ui, &mut app.ink_color);
    }
    ui.checkbox(&mut t.to_transparent, "to transparent");
    ui.checkbox(&mut t.on_selected, "on selected shape")
        .on_hover_text("On: the gradient becomes the selected shape's fill. Off: a new clipping layer above the current layer.");
    ui.weak("drag on the canvas");
}

/// Canvas interaction for both tools.
pub(super) fn canvas(app: &mut EditorApp, resp: &egui::Response, painter: &egui::Painter, origin: Pos2, pointer: Option<Pos2>, space: bool) {
    let zoom = app.zoom;
    let to_sprite = |p: Pos2| [(p.x - origin.x) / zoom, (p.y - origin.y) / zoom];
    match app.tool {
        super::Tool::Fill if resp.clicked() && !space => {
            if let Some(p) = pointer {
                do_fill(app, to_sprite(p));
            }
        }
        super::Tool::Gradient => {
            if resp.drag_started_by(egui::PointerButton::Primary) && !space {
                app.fill_tool.drag = pointer.map(to_sprite);
            }
            if let (Some(a), Some(p)) = (app.fill_tool.drag, pointer) {
                let (sa, sb) = (sprite_to_screen(origin, zoom, a), p);
                let st = Stroke::new(1.5, ACCENT);
                painter.line_segment([sa, sb], st);
                painter.circle_stroke(sa, 4.0, st);
                painter.circle_filled(sb, 3.0, ACCENT);
                if app.fill_tool.kind == GradientKind::Radial {
                    painter.circle_stroke(sa, sa.distance(sb), Stroke::new(1.0, ACCENT.linear_multiply(0.5)));
                }
                if resp.drag_stopped() {
                    let b = to_sprite(p);
                    app.fill_tool.drag = None;
                    if (b[0] - a[0]).hypot(b[1] - a[1]) >= 1.0 {
                        do_gradient(app, a, b);
                    }
                }
            }
            if !resp.dragged() && !resp.drag_stopped() && !resp.is_pointer_button_down_on() {
                app.fill_tool.drag = None;
            }
        }
        _ => {}
    }
    if app.tool == super::Tool::Fill {
        if let Some(hp) = resp.hover_pos() {
            painter.circle_stroke(hp, 5.0, Stroke::new(1.5, Color32::WHITE));
            painter.circle_stroke(hp, 6.5, Stroke::new(1.0, Color32::BLACK));
        }
    }
}

fn do_fill(app: &mut EditorApp, pt: [f32; 2]) {
    let Some(layer) = app.target_layer() else { return };
    let t = &app.fill_tool;
    let fp = FillParams { tolerance: t.tolerance, gap: t.gap, expand: t.expand, leftovers: t.leftovers, refer: Refer::parse(&t.refer), scale: None };
    let paint = Paint::Solid(Color::parse(&app.fill_color).unwrap_or(Color::WHITE));
    // run on a copy so a miss leaves no empty undo step
    let mut p = app.project.clone();
    match p.fill(&layer, pt, paint, &fp) {
        Ok(r) => {
            app.history.checkpoint(&app.project);
            app.project = p;
            app.status = format!("filled {:.0} px² ({} contour{})", r.area, r.contours, if r.contours == 1 { "" } else { "s" });
            app.changed();
        }
        Err(e) => app.status = format!("fill: {e}"),
    }
}

fn do_gradient(app: &mut EditorApp, a: [f32; 2], b: [f32; 2]) {
    let c0 = Color::parse(&app.fill_color).unwrap_or(Color::WHITE);
    let t = &app.fill_tool;
    let stops = if t.to_transparent { even_stops(&[c0]) } else { even_stops(&[c0, Color::parse(&app.ink_color).unwrap_or(Color::BLACK)]) };
    let (kind, on_selected) = (t.kind, t.on_selected);
    let target = match (on_selected, app.selected.clone()) {
        (true, Some(id)) => id,
        _ => match app.target_layer() {
            Some(l) => l,
            None => return,
        },
    };
    let mut p = app.project.clone();
    match p.gradient(&target, kind, a, b, stops) {
        Ok(id) => {
            app.history.checkpoint(&app.project);
            app.project = p;
            if let Some(NodeRef::Item(si, li, _)) = app.project.locate(&id) {
                if id != target {
                    // a new gradient layer: make it the current one
                    app.layer = Some(app.project.sprites[si].layers[li].id.clone());
                }
            }
            app.status = if id == target { "gradient fill set".into() } else { "gradient on a new clipping layer".into() };
            app.changed();
        }
        Err(e) => app.status = format!("gradient: {e}"),
    }
}
