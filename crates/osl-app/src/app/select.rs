//! Selection tools (rectangle, ellipse, lasso, magic wand), marching ants, the Select menu and
//! layer-mask controls. Lives in its own module so `app.rs` only carries small hooks.

use super::*;
use osl_core::selection::{SelMask, SelOp};

/// Selection grid cells per sprite pixel (2× for smooth outlines, less for huge sprites).
fn sel_scale(sprite: &Sprite) -> f32 {
    (2048.0 / sprite.width.max(sprite.height).max(1) as f32).clamp(1.0, 2.0)
}

/// Editor-side selection state.
#[derive(Default)]
pub struct SelectionState {
    /// Sprite the mask belongs to (a selection never carries over to another sprite).
    pub sprite: Option<String>,
    pub mask: Option<SelMask>,
    /// Traced outline of `mask` (sprite px, even-odd), used for ants, clips and masks.
    pub contours: Vec<Vec<[f32; 2]>>,
    /// Default combine mode from the tool options (Shift / Alt override it).
    pub op: SelOp,
    pub drag_start: Option<[f32; 2]>,
    pub lasso: Vec<[f32; 2]>,
    pub wand_tolerance: f32,
    pub wand_contiguous: bool,
    pub wand_all_layers: bool,
    /// Brush and eraser strokes go into the target layer's mask (brush reveals, eraser hides).
    pub paint_on_mask: bool,
}

impl SelectionState {
    pub fn new() -> Self {
        SelectionState { wand_tolerance: 0.12, wand_contiguous: true, wand_all_layers: true, ..Default::default() }
    }
}

impl EditorApp {
    /// Is there an active selection on the sprite being edited?
    pub(super) fn has_selection(&self) -> bool {
        !self.sel.contours.is_empty() && self.sel.sprite == self.sprite
    }

    /// The selection as an even-odd clip region, if any.
    pub(super) fn selection_region(&self) -> Option<Vec<Vec<[f32; 2]>>> {
        self.has_selection().then(|| self.sel.contours.clone())
    }

    /// Mutable selection mask for the current sprite (fresh and empty if stale).
    fn sel_mask(&mut self) -> Option<&mut SelMask> {
        let sprite = self.current_sprite()?.clone();
        let fresh = self.sel.sprite.as_deref() != Some(sprite.id.as_str())
            || self.sel.mask.as_ref().is_none_or(|m| (m.w, m.h) != (SelMask::new(sprite.width, sprite.height, sel_scale(&sprite)).w, SelMask::new(sprite.width, sprite.height, sel_scale(&sprite)).h));
        if fresh {
            self.sel.sprite = Some(sprite.id.clone());
            self.sel.mask = Some(SelMask::new(sprite.width, sprite.height, sel_scale(&sprite)));
            self.sel.contours.clear();
        }
        self.sel.mask.as_mut()
    }

    /// Re-trace the outline after the mask changed.
    fn selection_changed(&mut self) {
        self.sel.contours = self.sel.mask.as_ref().filter(|m| !m.is_empty()).map(|m| m.contours()).unwrap_or_default();
        self.status = match self.sel.mask.as_ref().filter(|_| !self.sel.contours.is_empty()) {
            Some(m) => format!("selection: {:.0} px²", m.area()),
            None => "selection cleared".into(),
        };
    }

    pub(super) fn select_all(&mut self) {
        if let Some(m) = self.sel_mask() {
            m.select_all();
        }
        self.selection_changed();
    }

    pub(super) fn deselect(&mut self) {
        if let Some(m) = self.sel.mask.as_mut() {
            m.clear();
        }
        self.sel.contours.clear();
    }

    pub(super) fn invert_selection(&mut self) {
        if let Some(m) = self.sel_mask() {
            m.invert();
        }
        self.selection_changed();
    }

    pub(super) fn grow_selection(&mut self, px: f32) {
        if !self.has_selection() {
            return;
        }
        if let Some(m) = self.sel.mask.as_mut() {
            m.grow(px);
        }
        self.selection_changed();
    }

    /// Shift adds, Alt subtracts, Shift+Alt intersects; otherwise the tool option.
    fn sel_op(&self, ui: &Ui) -> SelOp {
        let m = ui.input(|i| i.modifiers);
        match (m.shift, m.alt) {
            (true, true) => SelOp::Intersect,
            (true, false) => SelOp::Add,
            (false, true) => SelOp::Subtract,
            _ => self.sel.op,
        }
    }

    /// Canvas interaction for the four selection tools.
    pub(super) fn selection_tool(&mut self, ui: &Ui, resp: &egui::Response, painter: &egui::Painter, view: &crate::view::View, to_sprite: &dyn Fn(Pos2) -> [f32; 2]) {
        let zoom = self.zoom;
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let op = self.sel_op(ui);
        // a drag is only recognised after the pointer moves a few px: start where it was pressed
        let press = ui.input(|i| i.pointer.press_origin()).or(pointer);
        let preview = Stroke::new(1.0, Color32::WHITE);
        let shadow = Stroke::new(3.0, Color32::from_black_alpha(160));
        match self.tool {
            Tool::SelRect | Tool::SelEllipse => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.sel.drag_start = press.map(to_sprite);
                }
                if let (Some(a), Some(p)) = (self.sel.drag_start, pointer) {
                    let b = to_sprite(p);
                    if self.tool == Tool::SelRect {
                        // a sprite-space box: a rotated quad on screen when the view is turned
                        let q = view.quad([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
                        crate::view::outline(painter, &q, shadow);
                        crate::view::outline(painter, &q, preview);
                    } else {
                        let pts: Vec<Pos2> = osl_core::selection::ellipse_polygon(a, b).iter().map(|q| view.to_screen(*q)).collect();
                        painter.add(egui::Shape::closed_line(pts.clone(), shadow));
                        painter.add(egui::Shape::closed_line(pts, preview));
                    }
                    if resp.drag_stopped() {
                        let ellipse = self.tool == Tool::SelEllipse;
                        if let Some(m) = self.sel_mask() {
                            if ellipse {
                                m.ellipse(a, b, op);
                            } else {
                                m.rect(a, b, op);
                            }
                        }
                        self.sel.drag_start = None;
                        self.selection_changed();
                    }
                }
                if resp.clicked() && op == SelOp::Replace {
                    self.deselect();
                }
            }
            Tool::Lasso => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.sel.lasso = press.map(to_sprite).into_iter().collect();
                }
                if resp.dragged_by(egui::PointerButton::Primary) {
                    if let Some(p) = pointer.map(to_sprite) {
                        let far = self.sel.lasso.last().is_none_or(|l| ((l[0] - p[0]).powi(2) + (l[1] - p[1]).powi(2)).sqrt() * zoom >= 3.0);
                        if far {
                            self.sel.lasso.push(p);
                        }
                    }
                }
                if self.sel.lasso.len() >= 2 {
                    let pts: Vec<Pos2> = self.sel.lasso.iter().map(|q| view.to_screen(*q)).collect();
                    painter.add(egui::Shape::line(pts.clone(), shadow));
                    painter.add(egui::Shape::line(pts, preview));
                }
                if resp.drag_stopped() {
                    let pts = std::mem::take(&mut self.sel.lasso);
                    if pts.len() >= 3 {
                        if let Some(m) = self.sel_mask() {
                            m.polygon(&[pts], op);
                        }
                        self.selection_changed();
                    }
                }
                if resp.clicked() && op == SelOp::Replace {
                    self.deselect();
                }
            }
            Tool::Wand if resp.clicked() => {
                {
                    if let (Some(p), Some(sprite)) = (pointer.map(to_sprite), self.current_sprite().cloned()) {
                        let s = sel_scale(&sprite);
                        // sample everything, or only the layer being edited
                        let pm = if self.sel.wand_all_layers {
                            render::render_sprite(&sprite, s)
                        } else {
                            let (w, h) = render::canvas_size(&sprite, s);
                            match self.layer.as_ref().and_then(|l| sprite.layers.iter().find(|x| &x.id == l)) {
                                Some(l) => render::render_layer_lit(l, w, h, s, sprite.light.as_ref()),
                                None => render::render_sprite(&sprite, s),
                            }
                        };
                        let (tol, contiguous) = (self.sel.wand_tolerance, self.sel.wand_contiguous);
                        if let Some(m) = self.sel_mask() {
                            m.wand(pm.data(), p, tol, contiguous, op);
                        }
                        self.selection_changed();
                    }
                }
            }
            _ => {}
        }
    }

    /// Marching ants around the selection.
    pub(super) fn draw_selection(&self, ui: &Ui, painter: &egui::Painter, view: &crate::view::View) {
        if !self.has_selection() {
            return;
        }
        let phase = (ui.input(|i| i.time) * 14.0) as f32;
        let dash = 5.0;
        for c in &self.sel.contours {
            let pts: Vec<Pos2> = c.iter().chain(c.first()).map(|q| view.to_screen(*q)).collect();
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.0, Color32::BLACK)));
            // white dashes walking along the outline
            let mut along = phase % (dash * 2.0);
            for seg in pts.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let len = a.distance(b);
                let mut t = 0.0;
                while t < len {
                    let on = (along % (dash * 2.0)) < dash;
                    let step = if on { dash - along % (dash * 2.0) } else { dash * 2.0 - along % (dash * 2.0) }.min(len - t).max(0.25);
                    if on {
                        let (p, q) = (a + (b - a) * (t / len), a + (b - a) * ((t + step) / len));
                        painter.line_segment([p, q], Stroke::new(1.0, Color32::WHITE));
                    }
                    t += step;
                    along += step;
                }
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(70));
    }

    /// Tool options shown in the toolbar for the selection tools.
    pub(super) fn selection_options(&mut self, ui: &mut Ui) {
        for (op, label, tip) in [
            (SelOp::Replace, "New", "Replace the selection"),
            (SelOp::Add, "Add", "Add to the selection (or hold Shift)"),
            (SelOp::Subtract, "Subtract", "Subtract from the selection (or hold Alt)"),
            (SelOp::Intersect, "Intersect", "Keep only the overlap (or hold Shift+Alt)"),
        ] {
            ui.selectable_value(&mut self.sel.op, op, label).on_hover_text(tip);
        }
        if self.tool == Tool::Wand {
            ui.separator();
            ui.add(egui::DragValue::new(&mut self.sel.wand_tolerance).range(0.0..=1.0).speed(0.005).prefix("tolerance "));
            ui.checkbox(&mut self.sel.wand_contiguous, "contiguous");
            ui.checkbox(&mut self.sel.wand_all_layers, "all layers");
        }
        ui.separator();
        ui.weak("Select › for fill, mask and invert · Del hides the selection on the layer mask");
    }

    /// The Select menu.
    pub(super) fn select_menu(&mut self, ui: &mut Ui) {
        let has = self.has_selection();
        use crate::shortcuts::Action;
        let ctx = ui.ctx().clone();
        let key = |a: Action| self.keymap.text(&ctx, a);
        let (k_all, k_none, k_inv) = (key(Action::SelectAll), key(Action::Deselect), key(Action::InvertSelection));
        if ui.add(egui::Button::new("Select all").shortcut_text(k_all)).clicked() {
            self.select_all();
        }
        if ui.add_enabled(has, egui::Button::new("Deselect").shortcut_text(k_none)).clicked() {
            self.deselect();
        }
        if ui.add(egui::Button::new("Invert").shortcut_text(k_inv)).clicked() {
            self.invert_selection();
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(has, egui::Button::new("Grow 2 px")).clicked() {
                self.grow_selection(2.0);
            }
            if ui.add_enabled(has, egui::Button::new("Shrink 2 px")).clicked() {
                self.grow_selection(-2.0);
            }
        });
        if ui.button("Select layer content").on_hover_text("Everything painted on the current layer").clicked() {
            self.select_layer_content();
        }
        ui.separator();
        if ui.add_enabled(has, icon_text_button(Lucide::PaintBucket, "Fill selection")).on_hover_text("New item on the layer, filled with the brush colour").clicked() {
            self.fill_selection();
        }
        if ui.add_enabled(has, icon_text_button(Lucide::EyeOff, "Hide on layer mask").shortcut_text("Del")).clicked() {
            self.mask_selection(true);
        }
        if ui.add_enabled(has, icon_text_button(Lucide::Eye, "Mask layer to selection")).on_hover_text("Layer mask that shows only the selection").clicked() {
            self.mask_to_selection();
        }
        ui.separator();
        ui.checkbox(&mut self.sel.paint_on_mask, "Paint on layer mask").on_hover_text("Brush reveals, eraser hides; the layer's items are untouched");
    }

    fn select_layer_content(&mut self) {
        let Some(sprite) = self.current_sprite().cloned() else { return };
        let Some(layer) = self.layer.as_ref().and_then(|l| sprite.layers.iter().find(|x| &x.id == l)).cloned() else { return };
        let s = sel_scale(&sprite);
        let (w, h) = render::canvas_size(&sprite, s);
        let pm = render::render_layer_lit(&layer, w, h, s, sprite.light.as_ref());
        if let Some(m) = self.sel_mask() {
            m.clear();
            for (d, px) in m.a.iter_mut().zip(pm.data().chunks_exact(4)) {
                *d = if px[3] >= 128 { 255 } else { 0 };
            }
        }
        self.selection_changed();
    }

    fn fill_selection(&mut self) {
        let (Some(region), Some(sprite)) = (self.selection_region(), self.current_sprite().cloned()) else { return };
        let Some(b) = self.sel.mask.as_ref().and_then(|m| m.bounds()) else { return };
        self.begin_edit();
        if let Some(l) = self.target_layer() {
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            let shape = Shape::Rect { w: w + 2.0, h: h + 2.0, radius: 0.0, chamfer: 0.0 };
            if let Ok(id) = self.project.add_item(&l, "fill", shape, Some(Style::filled(&self.brush.color)), Transform::at(b[0] + w / 2.0, b[1] + h / 2.0)) {
                if let Ok(it) = self.project.item_mut(&id) {
                    it.clip = Some(region);
                }
                self.selected = Some(id);
            }
        }
        let _ = sprite;
        self.editing = false;
        self.changed();
    }

    /// Hide (or reveal) the selection on the target layer's mask, adding a mask if needed.
    pub(super) fn mask_selection(&mut self, hide: bool) {
        let Some(region) = self.selection_region() else { return };
        self.begin_edit();
        if let Some(lid) = self.target_layer() {
            if let Ok(l) = self.project.layer_mut(&lid) {
                let m = l.mask.get_or_insert_with(LayerMask::default);
                m.enabled = true;
                m.edits.push(MaskEdit { hide, region, strokes: vec![], brush: None, feather: 0.0 });
            }
        }
        self.editing = false;
        self.changed();
        self.status = if hide { "hidden on the layer mask".into() } else { "revealed on the layer mask".into() };
    }

    fn mask_to_selection(&mut self) {
        let Some(region) = self.selection_region() else { return };
        self.begin_edit();
        if let Some(lid) = self.target_layer() {
            if let Ok(l) = self.project.layer_mut(&lid) {
                l.mask = Some(LayerMask { enabled: true, reveal_all: false, edits: vec![MaskEdit { hide: false, region, strokes: vec![], brush: None, feather: 0.0 }] });
            }
        }
        self.editing = false;
        self.changed();
    }

    /// While "paint on mask" is on, a finished brush/eraser stroke becomes a mask edit.
    /// Returns true if it was taken.
    pub(super) fn stroke_into_mask(&mut self, layer: &str, strokes: &[Vec<[f32; 3]>], erase: bool) -> bool {
        if !self.sel.paint_on_mask {
            return false;
        }
        let mut brush = self.brush.spec.clone();
        brush.size = self.brush.width;
        let region = self.selection_region().unwrap_or_default();
        let Ok(l) = self.project.layer_mut(layer) else { return false };
        let m = l.mask.get_or_insert_with(LayerMask::default);
        m.enabled = true;
        // painting inside a selection: the stroke is limited to it by intersecting later edits
        m.edits.push(MaskEdit { hide: erase, region: vec![], strokes: strokes.to_vec(), brush: Some(brush), feather: 0.0 });
        if !region.is_empty() {
            self.status = "mask strokes ignore the selection".into();
        }
        true
    }

    /// Clip a newly painted item to the active selection.
    pub(super) fn clip_to_selection(&mut self, item: &str) {
        if let Some(region) = self.selection_region() {
            if let Ok(it) = self.project.item_mut(item) {
                it.clip = Some(region);
            }
        }
    }

    /// Layer mask section of the inspector.
    pub(super) fn mask_controls(&mut self, ui: &mut Ui, lid: &str) {
        let Some(mask) = self.project.sprites.iter().flat_map(|s| &s.layers).find(|l| l.id == lid).map(|l| l.mask.clone()) else { return };
        ui.horizontal(|ui| {
            ui.add(ico(Lucide::VenetianMask, 14.0, None));
            ui.label("Mask");
        });
        let mut edit: Option<Option<LayerMask>> = None;
        match mask {
            None => {
                ui.horizontal(|ui| {
                    if ui.add(icon_text_button(Lucide::Plus, "Add mask")).on_hover_text("Reveal-all mask: hide parts with the eraser or a selection").clicked() {
                        edit = Some(Some(LayerMask::default()));
                    }
                    if ui.add_enabled(self.has_selection(), icon_text_button(Lucide::SquareDashed, "From selection")).clicked() {
                        self.mask_to_selection();
                    }
                });
            }
            Some(mut m) => {
                let mut changed = false;
                ui.horizontal(|ui| {
                    changed |= ui.checkbox(&mut m.enabled, "enabled").changed();
                    ui.checkbox(&mut self.sel.paint_on_mask, "paint on mask").on_hover_text("Brush reveals, eraser hides");
                });
                ui.horizontal(|ui| {
                    if ui.add(icon_text_button(Lucide::Contrast, "Invert")).clicked() {
                        m.reveal_all = !m.reveal_all;
                        for e in &mut m.edits {
                            e.hide = !e.hide;
                        }
                        changed = true;
                    }
                    if ui.add_enabled(!m.edits.is_empty(), icon_text_button(Lucide::RotateCcw, "Clear")).on_hover_text("Remove all mask edits").clicked() {
                        m.edits.clear();
                        changed = true;
                    }
                    if ui.add(icon_text_button(Lucide::Trash, "Delete")).clicked() {
                        edit = Some(None);
                    }
                });
                ui.weak(format!("{} · {} edit{}", if m.reveal_all { "reveal all" } else { "hide all" }, m.edits.len(), if m.edits.len() == 1 { "" } else { "s" }));
                if changed && edit.is_none() {
                    edit = Some(Some(m));
                }
            }
        }
        if let Some(new) = edit {
            self.begin_edit();
            if let Ok(l) = self.project.layer_mut(lid) {
                l.mask = new;
            }
            self.editing = false;
            self.changed();
        }
    }
}
