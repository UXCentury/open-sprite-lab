//! The Layers panel, laid out like a paint program's: the selected layer's blend mode and
//! opacity on top; one row per layer with visibility, lock, a thumbnail, its name (double-click
//! to rename) and badges for effects / mask / clipping; folders for groups; the layer's items
//! under it (fold with the arrow); action buttons along the bottom. Layers, groups and items
//! move by drag and drop, into and out of groups and between layers.

use super::{sticky_context_menu, EditorApp, Panel, Tool, ACCENT};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;
use osl_core::ops::NodeRef;
use osl_core::*;
use serde_json::{json, Value};

const ROW_H: f32 = 30.0;
const ITEM_H: f32 = 22.0;
const THUMB: f32 = 24.0;
const INDENT: f32 = 16.0;

/// What is being dragged in the panel.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum LayerDrag {
    Layer(String),
    Group(String),
    Item(String),
}

/// A row on screen this frame, for finding where a drag would land.
#[derive(Clone)]
enum Row {
    Group { id: String, top: String },
    Layer { id: String, group: Option<String> },
    Item { id: String, layer: String, group: Option<String> },
}

/// One change asked for by the panel, applied after drawing it.
enum Act {
    Select(String),
    SelectItem(String),
    Layer(String, Value),
    Group(String, Value),
    Item(String, Value),
    Rename(String, String),
    New,
    NewGroup,
    Duplicate,
    Delete(String),
    AddMask,
    Effects,
    Leave(String),
    GroupOne(String),
    Ungroup(String),
    DeleteGroup(String),
    Drop(LayerDrag, Row, bool),
}

const BLENDS: [(BlendMode, &str); 8] = [
    (BlendMode::Normal, "Normal"),
    (BlendMode::Multiply, "Multiply"),
    (BlendMode::Screen, "Screen"),
    (BlendMode::Overlay, "Overlay"),
    (BlendMode::Add, "Add"),
    (BlendMode::Darken, "Darken"),
    (BlendMode::Lighten, "Lighten"),
    (BlendMode::ColorDodge, "Color dodge"),
];

fn toggle_icon(ui: &mut Ui, rect: Rect, icon: Lucide, on: bool, tip: &str) -> bool {
    let r = ui.interact(rect, ui.scope_id().with(("lt", rect.min.x as i32, rect.min.y as i32)), Sense::click()).on_hover_text(tip);
    if r.hovered() {
        ui.painter().rect_filled(rect.shrink(1.0), 4.0, Color32::from_white_alpha(14));
    }
    let col = if on { Color32::from_gray(215) } else { Color32::from_gray(95) };
    icon.size(14.0).stroke_width(1.75).color(col).image().paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(14.0)));
    r.clicked()
}

fn badge(ui: &Ui, at: Pos2, text: &str, tip_col: Color32) -> f32 {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(10.5), tip_col);
    let w = galley.size().x + 8.0;
    let r = Rect::from_min_size(Pos2::new(at.x - w, at.y - 8.0), Vec2::new(w, 16.0));
    ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, tip_col.linear_multiply(0.6)), egui::StrokeKind::Inside);
    ui.painter().galley(r.center() - galley.size() / 2.0, galley, tip_col);
    w + 4.0
}

impl EditorApp {
    /// A small render of one layer (its effects included), refreshed a couple per frame.
    fn layer_thumb(&mut self, ui: &Ui, sprite: &Sprite, layer: &Layer, budget: &mut u32) -> Option<egui::TextureId> {
        let fresh = self.layer_thumbs.get(&layer.id).is_some_and(|(rev, _)| *rev == self.rev);
        if !fresh && *budget > 0 && !self.stroking && self.layer_drag.is_none() {
            *budget -= 1;
            let mut s = sprite.clone();
            s.post.clear();
            s.background = None;
            s.layers.retain(|l| l.id == layer.id);
            if let Some(l) = s.layers.first_mut() {
                l.clip = false;
                l.visible = true;
                l.group = None;
            }
            s.groups.clear();
            let scale = (THUMB * 2.0) / sprite.width.max(sprite.height).max(1) as f32;
            let pm = osl_core::render::render_sprite(&s, scale);
            let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
            match self.layer_thumbs.get_mut(&layer.id) {
                Some((rev, tex)) => {
                    tex.set(img, egui::TextureOptions::LINEAR);
                    *rev = self.rev;
                }
                None => {
                    let tex = ui.ctx().load_texture(format!("layer_thumb_{}", layer.id), img, egui::TextureOptions::LINEAR);
                    self.layer_thumbs.insert(layer.id.clone(), (self.rev, tex));
                }
            }
        }
        if !fresh {
            ui.ctx().request_repaint();
        }
        self.layer_thumbs.get(&layer.id).map(|(_, t)| t.id())
    }

    pub(super) fn layers_panel(&mut self, ui: &mut Ui) {
        let Some(sprite) = self.current_sprite().cloned() else {
            ui.weak("No sprite selected");
            return;
        };
        let mut acts: Vec<Act> = vec![];
        let selected_layer = self.layer.as_ref().and_then(|l| sprite.layers.iter().find(|x| &x.id == l)).cloned();

        // ---- top: blend mode and opacity of the selected layer
        ui.add_enabled_ui(selected_layer.is_some(), |ui| {
            ui.horizontal(|ui| {
                let (blend, opacity, id) = selected_layer.as_ref().map(|l| (l.blend, l.opacity, l.id.clone())).unwrap_or((BlendMode::Normal, 1.0, String::new()));
                let name = BLENDS.iter().find(|b| b.0 == blend).map(|b| b.1).unwrap_or("Normal");
                egui::ComboBox::from_id_salt("layer_blend").width(110.0).selected_text(name).show_ui(ui, |ui| {
                    for (b, n) in BLENDS {
                        if ui.selectable_label(b == blend, n).clicked() {
                            acts.push(Act::Layer(id.clone(), json!({ "blend": b })));
                        }
                    }
                })
                .response
                .on_hover_text("Blend mode of the selected layer");
                ui.label(RichText::new("Opacity").weak());
                let mut pct = opacity * 100.0;
                let r = ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).speed(0.5).suffix("%").max_decimals(0));
                if r.changed() {
                    acts.push(Act::Layer(id.clone(), json!({ "opacity": pct / 100.0 })));
                }
            });
        });
        ui.add_space(2.0);

        // ---- bottom: actions
        let bottom_h = 30.0;
        let list_h = (ui.available_height() - bottom_h - 4.0).max(40.0);

        let mut rows: Vec<(Row, Rect)> = vec![];
        let mut budget = 2u32;
        let mut shown_groups: Vec<String> = vec![];
        let accent_bg = Color32::from_rgba_unmultiplied(ACCENT.r(), ACCENT.g(), ACCENT.b(), 46);

        let scroll = egui::ScrollArea::vertical().id_salt("layers").max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for layer in sprite.layers.iter().rev() {
                let group = sprite.group_of(layer).cloned();
                if let Some(g) = &group {
                    if !shown_groups.contains(&g.id) {
                        shown_groups.push(g.id.clone());
                        let top = sprite.layers.iter().rev().find(|l| l.group.as_deref() == Some(&g.id)).map(|l| l.id.clone()).unwrap_or_default();
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click_and_drag());
                        rows.push((Row::Group { id: g.id.clone(), top }, rect));
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, 4.0, Color32::from_white_alpha(8));
                        }
                        let mut x = rect.left() + 2.0;
                        if toggle_icon(ui, Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(22.0, ROW_H)), if g.visible { Lucide::Eye } else { Lucide::EyeOff }, g.visible, "Show / hide the group") {
                            acts.push(Act::Group(g.id.clone(), json!({"visible": !g.visible})));
                        }
                        x += 22.0;
                        if toggle_icon(ui, Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(22.0, ROW_H)), if g.locked { Lucide::Lock } else { Lucide::LockOpen }, g.locked, "Lock the group") {
                            acts.push(Act::Group(g.id.clone(), json!({"locked": !g.locked})));
                        }
                        x += 24.0;
                        let fold = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(18.0, ROW_H));
                        if toggle_icon(ui, fold, if g.collapsed { Lucide::ChevronRight } else { Lucide::ChevronDown }, true, if g.collapsed { "Open the group" } else { "Fold the group" }) {
                            acts.push(Act::Group(g.id.clone(), json!({"collapsed": !g.collapsed})));
                        }
                        x += 20.0;
                        Lucide::Folder.size(16.0).stroke_width(1.75).color(Color32::from_rgb(230, 180, 110)).image().paint_at(ui, Rect::from_center_size(Pos2::new(x + 10.0, rect.center().y), Vec2::splat(16.0)));
                        x += 26.0;
                        let name_rect = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(rect.right() - 50.0, rect.bottom()));
                        if self.layer_rename.as_ref().is_some_and(|(id, _)| id == &g.id) {
                            self.rename_field(ui, name_rect, &mut acts);
                        } else {
                            ui.painter().text(Pos2::new(x, rect.center().y), egui::Align2::LEFT_CENTER, &g.name, egui::FontId::proportional(13.5), Color32::from_gray(225));
                        }
                        if g.opacity < 0.999 {
                            ui.painter().text(Pos2::new(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, format!("{:.0}%", g.opacity * 100.0), egui::FontId::proportional(11.0), Color32::from_gray(140));
                        }
                        if resp.double_clicked() {
                            self.layer_rename = Some((g.id.clone(), g.name.clone()));
                        } else if resp.clicked() {
                            acts.push(Act::Group(g.id.clone(), json!({"collapsed": !g.collapsed})));
                        }
                        if resp.drag_started() {
                            self.layer_drag = Some(LayerDrag::Group(g.id.clone()));
                        }
                        let gid = g.id.clone();
                        let gname = g.name.clone();
                        let gop = g.opacity;
                        sticky_context_menu(&resp, |ui| {
                            ui.label(RichText::new(&gname).strong());
                            let mut op = gop;
                            if ui.add(egui::Slider::new(&mut op, 0.0..=1.0).fixed_decimals(2).text("opacity")).changed() {
                                acts.push(Act::Group(gid.clone(), json!({"opacity": op})));
                            }
                            if ui.button("Rename").clicked() {
                                self.layer_rename = Some((gid.clone(), gname.clone()));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Ungroup (keep layers)").clicked() {
                                acts.push(Act::Ungroup(gid.clone()));
                                ui.close();
                            }
                            if ui.button("Delete group and its layers").clicked() {
                                acts.push(Act::DeleteGroup(gid.clone()));
                                ui.close();
                            }
                        });
                    }
                    if g.collapsed {
                        continue;
                    }
                }

                // ---- layer row
                let indent = if group.is_some() { INDENT } else { 0.0 };
                let sel = self.layer.as_deref() == Some(&layer.id) && self.selected.is_none();
                let in_sel = self.layer.as_deref() == Some(&layer.id);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click_and_drag());
                rows.push((Row::Layer { id: layer.id.clone(), group: layer.group.clone() }, rect));
                if sel {
                    ui.painter().rect_filled(rect, 4.0, accent_bg);
                    ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, ACCENT.linear_multiply(0.7)), egui::StrokeKind::Inside);
                } else if in_sel {
                    ui.painter().rect_filled(rect, 4.0, Color32::from_white_alpha(10));
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 4.0, Color32::from_white_alpha(8));
                }
                let mut x = rect.left() + 2.0;
                if toggle_icon(ui, Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(22.0, ROW_H)), if layer.visible { Lucide::Eye } else { Lucide::EyeOff }, layer.visible, "Show / hide") {
                    acts.push(Act::Layer(layer.id.clone(), json!({"visible": !layer.visible})));
                }
                x += 22.0;
                if toggle_icon(ui, Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(22.0, ROW_H)), if layer.locked { Lucide::Lock } else { Lucide::LockOpen }, layer.locked, "Lock: no painting, shapes or selecting on this layer") {
                    acts.push(Act::Layer(layer.id.clone(), json!({"locked": !layer.locked})));
                }
                x += 24.0 + indent;
                let has_items = !layer.items.is_empty();
                let folded = self.folded_layers.contains(&layer.id);
                if has_items && toggle_icon(ui, Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(16.0, ROW_H)), if folded { Lucide::ChevronRight } else { Lucide::ChevronDown }, true, "Show / hide the layer's items") {
                    if folded {
                        self.folded_layers.remove(&layer.id);
                    } else {
                        self.folded_layers.insert(layer.id.clone());
                    }
                }
                x += 18.0;
                let thumb = Rect::from_min_size(Pos2::new(x, rect.center().y - THUMB / 2.0), Vec2::splat(THUMB));
                {
                    let p = ui.painter();
                    let cell = THUMB / 4.0;
                    for cy in 0..4 {
                        for cx in 0..4 {
                            let c = if (cx + cy) % 2 == 0 { Color32::from_gray(200) } else { Color32::from_gray(160) };
                            p.rect_filled(Rect::from_min_size(thumb.min + Vec2::new(cx as f32 * cell, cy as f32 * cell), Vec2::splat(cell)), 0.0, c);
                        }
                    }
                }
                if let Some(t) = self.layer_thumb(ui, &sprite, layer, &mut budget) {
                    ui.painter().image(t, thumb, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                ui.painter().rect_stroke(thumb, 2.0, Stroke::new(1.0, if sel { ACCENT } else { Color32::from_gray(70) }), egui::StrokeKind::Outside);
                x += THUMB + 8.0;
                // badges, right to left
                let mut rx = rect.right() - 6.0;
                if layer.clip {
                    rx -= badge(ui, Pos2::new(rx, rect.center().y), "clip", Color32::from_rgb(150, 190, 240));
                }
                if layer.mask.is_some() {
                    rx -= badge(ui, Pos2::new(rx, rect.center().y), "mask", Color32::from_gray(190));
                }
                if !layer.effects.is_empty() {
                    rx -= badge(ui, Pos2::new(rx, rect.center().y), "fx", ACCENT);
                }
                if layer.opacity < 0.999 {
                    let t = format!("{:.0}%", layer.opacity * 100.0);
                    ui.painter().text(Pos2::new(rx - 2.0, rect.center().y), egui::Align2::RIGHT_CENTER, &t, egui::FontId::proportional(11.0), Color32::from_gray(140));
                    rx -= 34.0;
                }
                let name_rect = Rect::from_min_max(Pos2::new(x, rect.top() + 3.0), Pos2::new(rx - 4.0, rect.bottom() - 3.0));
                if self.layer_rename.as_ref().is_some_and(|(id, _)| id == &layer.id) {
                    self.rename_field(ui, name_rect, &mut acts);
                } else {
                    let col = if layer.visible { Color32::from_gray(if sel { 245 } else { 215 }) } else { Color32::from_gray(120) };
                    let galley = ui.painter().layout(layer.name.clone(), egui::FontId::proportional(13.5), col, name_rect.width().max(10.0));
                    let y = rect.center().y - galley.size().y / 2.0;
                    ui.painter().with_clip_rect(name_rect).galley(Pos2::new(x, y), galley, col);
                }
                let resp = resp.on_hover_text("Double-click to rename · drag to move");
                if resp.double_clicked() {
                    self.layer_rename = Some((layer.id.clone(), layer.name.clone()));
                } else if resp.clicked() {
                    acts.push(Act::Select(layer.id.clone()));
                }
                if resp.drag_started() {
                    self.layer_drag = Some(LayerDrag::Layer(layer.id.clone()));
                }
                let (lid, lname, in_group) = (layer.id.clone(), layer.name.clone(), layer.group.is_some());
                sticky_context_menu(&resp, |ui| {
                    if ui.button("Rename").clicked() {
                        self.layer_rename = Some((lid.clone(), lname.clone()));
                        ui.close();
                    }
                    if ui.button("Duplicate").clicked() {
                        acts.push(Act::Select(lid.clone()));
                        acts.push(Act::Duplicate);
                        ui.close();
                    }
                    if in_group {
                        if ui.button("Remove from group").clicked() {
                            acts.push(Act::Leave(lid.clone()));
                            ui.close();
                        }
                    } else if ui.button("New group with this layer").clicked() {
                        acts.push(Act::GroupOne(lid.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Delete layer").clicked() {
                        acts.push(Act::Delete(lid.clone()));
                        ui.close();
                    }
                });

                // ---- its items
                if folded {
                    continue;
                }
                for item in layer.items.iter().rev() {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ITEM_H), Sense::click_and_drag());
                    rows.push((Row::Item { id: item.id.clone(), layer: layer.id.clone(), group: layer.group.clone() }, rect));
                    let s = self.selected.as_deref() == Some(&item.id);
                    if s {
                        ui.painter().rect_filled(rect, 4.0, accent_bg);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 4.0, Color32::from_white_alpha(8));
                    }
                    let x0 = rect.left() + 2.0;
                    if toggle_icon(ui, Rect::from_min_size(Pos2::new(x0, rect.top()), Vec2::new(22.0, ITEM_H)), if item.visible { Lucide::Eye } else { Lucide::EyeOff }, item.visible, "Show / hide this item") {
                        acts.push(Act::Item(item.id.clone(), json!({"visible": !item.visible})));
                    }
                    let x = x0 + 46.0 + indent + 18.0;
                    ui.painter().circle_filled(Pos2::new(x + 4.0, rect.center().y), 2.5, Color32::from_gray(120));
                    let col = if item.visible { Color32::from_gray(if s { 240 } else { 190 }) } else { Color32::from_gray(110) };
                    ui.painter().text(Pos2::new(x + 14.0, rect.center().y), egui::Align2::LEFT_CENTER, &item.name, egui::FontId::proportional(12.5), col);
                    let nw = ui.painter().layout_no_wrap(item.name.clone(), egui::FontId::proportional(12.5), col).size().x;
                    ui.painter().text(Pos2::new(x + 20.0 + nw, rect.center().y), egui::Align2::LEFT_CENTER, item.shape.type_name(), egui::FontId::proportional(11.0), Color32::from_gray(110));
                    if resp.clicked() {
                        acts.push(Act::SelectItem(item.id.clone()));
                    }
                    if resp.drag_started() {
                        self.layer_drag = Some(LayerDrag::Item(item.id.clone()));
                    }
                }
            }
            if sprite.layers.is_empty() {
                ui.add_space(8.0);
                ui.weak("No layers yet: add one below.");
            }
        });

        // ---- drag and drop
        if let Some(drag) = self.layer_drag.clone() {
            let pointer = ui.input(|i| i.pointer.hover_pos());
            let released = ui.input(|i| i.pointer.any_released() || !i.pointer.any_down());
            let target = pointer.filter(|p| scroll.inner_rect.contains(*p)).and_then(|p| {
                rows.iter().find(|(_, r)| r.y_range().contains(p.y)).map(|(row, r)| (row.clone(), *r, p.y < r.center().y))
            });
            if let Some(p) = pointer {
                // what is being carried, next to the pointer
                let label = match &drag {
                    LayerDrag::Layer(id) => sprite.layers.iter().find(|l| &l.id == id).map(|l| l.name.clone()),
                    LayerDrag::Group(id) => sprite.groups.iter().find(|g| &g.id == id).map(|g| format!("▸ {}", g.name)),
                    LayerDrag::Item(id) => sprite.layers.iter().flat_map(|l| &l.items).find(|i| &i.id == id).map(|i| i.name.clone()),
                };
                if let Some(label) = label {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::NULL.with("layer_drag")));
                    let galley = painter.layout_no_wrap(label, egui::FontId::proportional(12.5), Color32::WHITE);
                    let r = Rect::from_min_size(p + Vec2::new(14.0, 6.0), galley.size() + Vec2::new(14.0, 8.0));
                    painter.rect_filled(r, 5.0, ACCENT.linear_multiply(0.9));
                    painter.galley(r.min + Vec2::new(7.0, 4.0), galley, Color32::WHITE);
                }
            }
            if let Some((row, r, upper)) = &target {
                let valid = match (&drag, row) {
                    (LayerDrag::Item(_), _) => true,
                    (LayerDrag::Layer(d), Row::Layer { id, .. }) => d != id,
                    (LayerDrag::Group(d), Row::Group { id, .. }) => d != id,
                    (LayerDrag::Group(d), Row::Layer { group, .. } | Row::Item { group, .. }) => group.as_deref() != Some(d.as_str()),
                    _ => true,
                };
                if valid {
                    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL.with("layer_drop")));
                    // dropping a layer onto a group's lower half (or a layer onto a layer's own
                    // items) puts it inside; show the line where it lands, indented when inside
                    let into_group = matches!((&drag, row), (LayerDrag::Layer(_), Row::Group { .. })) && !upper;
                    let into_layer = matches!((&drag, row), (LayerDrag::Item(_), Row::Layer { .. }));
                    if into_layer {
                        p.rect_stroke(*r, 4.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                    } else {
                        let y = if *upper && !into_group { r.top() } else { r.bottom() };
                        let inset = if into_group || matches!(row, Row::Layer { group: Some(_), .. }) { INDENT + 48.0 } else { 46.0 };
                        p.line_segment([Pos2::new(r.left() + inset, y), Pos2::new(r.right() - 4.0, y)], Stroke::new(2.5, ACCENT));
                        p.circle_filled(Pos2::new(r.left() + inset, y), 3.5, ACCENT);
                    }
                    if released {
                        acts.push(Act::Drop(drag.clone(), row.clone(), *upper));
                    }
                }
            }
            if released {
                self.layer_drag = None;
            } else {
                ui.ctx().request_repaint();
            }
        }

        // ---- bottom bar
        ui.separator();
        ui.horizontal(|ui| {
            let has = selected_layer.is_some();
            let b = |ui: &mut Ui, icon: Lucide, tip: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::image(icon.size(15.0).stroke_width(1.75).color(Color32::from_gray(210)).image()).min_size(Vec2::new(28.0, 24.0))).on_hover_text(tip).on_disabled_hover_text(tip).clicked();
            if b(ui, Lucide::Sparkles, "Effects of the selected layer (Properties)", has) {
                acts.push(Act::Effects);
            }
            if b(ui, Lucide::SquareDashed, "Add a layer mask", has && selected_layer.as_ref().is_some_and(|l| l.mask.is_none())) {
                acts.push(Act::AddMask);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if b(ui, Lucide::Trash, "Delete the selected layer", has) {
                    if let Some(l) = &selected_layer {
                        acts.push(Act::Delete(l.id.clone()));
                    }
                }
                if b(ui, Lucide::Copy, "Duplicate the selected layer", has) {
                    acts.push(Act::Duplicate);
                }
                if b(ui, Lucide::FolderPlus, "New group (with the selected layer)", true) {
                    acts.push(Act::NewGroup);
                }
                if b(ui, Lucide::Plus, "New layer above the selected one", true) {
                    acts.push(Act::New);
                }
            });
        });

        if !acts.is_empty() {
            self.apply_layer_acts(&sprite, acts);
        }
    }

    /// The inline rename box; Enter or clicking away keeps the name, Escape cancels.
    fn rename_field(&mut self, ui: &mut Ui, rect: Rect, acts: &mut Vec<Act>) {
        let Some((id, text)) = self.layer_rename.as_mut() else { return };
        let r = ui.put(rect, egui::TextEdit::singleline(text).font(egui::FontId::proportional(13.5)).margin(egui::vec2(4.0, 2.0)));
        if !r.has_focus() && !r.lost_focus() {
            r.request_focus();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.layer_rename = None;
        } else if r.lost_focus() {
            acts.push(Act::Rename(id.clone(), text.trim().to_string()));
            self.layer_rename = None;
        }
    }

    fn apply_layer_acts(&mut self, sprite: &Sprite, acts: Vec<Act>) {
        let sid = sprite.id.clone();
        self.begin_edit();
        let mut changed = false;
        for a in acts {
            changed = true;
            let r: Result<(), String> = match a {
                Act::Select(id) => {
                    self.layer = Some(id);
                    self.selected = None;
                    changed = false;
                    Ok(())
                }
                Act::SelectItem(id) => {
                    if let Some(NodeRef::Item(s, l, _)) = self.project.locate(&id) {
                        self.layer = Some(self.project.sprites[s].layers[l].id.clone());
                    }
                    self.selected = Some(id);
                    self.tool = Tool::Select;
                    changed = false;
                    Ok(())
                }
                Act::Layer(id, patch) | Act::Item(id, patch) => self.project.patch(&id, &patch),
                Act::Group(id, patch) => self.project.update_group(&id, &patch),
                Act::Rename(id, name) if !name.is_empty() => {
                    if sprite.groups.iter().any(|g| g.id == id) {
                        self.project.update_group(&id, &json!({ "name": name }))
                    } else {
                        self.project.patch(&id, &json!({ "name": name }))
                    }
                }
                Act::Rename(..) => Ok(()),
                Act::New => {
                    self.new_layer_here(&sid);
                    Ok(())
                }
                Act::NewGroup => {
                    match self.layer.clone() {
                        Some(l) => self.project.group_layers(&[l], "").map(|_| ()),
                        None => self.project.add_layer(&sid, "").and_then(|l| {
                            self.layer = Some(l.clone());
                            self.project.group_layers(&[l], "").map(|_| ())
                        }),
                    }
                }
                Act::Duplicate => match self.layer.clone() {
                    Some(l) => self.project.duplicate(&l, [0.0, 0.0]).map(|(id, _)| {
                        self.layer = Some(id);
                        self.selected = None;
                    }),
                    None => Ok(()),
                },
                Act::Delete(id) => {
                    let r = self.project.delete(&id);
                    self.fix_selection();
                    r
                }
                Act::AddMask => match self.layer.clone() {
                    Some(l) => self.project.layer_mut(&l).map(|l| l.mask = Some(LayerMask::default())),
                    None => Ok(()),
                },
                Act::Effects => {
                    self.selected = None;
                    self.open_panel(Panel::Inspector);
                    changed = false;
                    Ok(())
                }
                Act::Leave(id) => {
                    if let Ok(l) = self.project.layer_mut(&id) {
                        l.group = None;
                    }
                    self.project.tidy_groups();
                    Ok(())
                }
                Act::GroupOne(id) => self.project.group_layers(&[id], "").map(|_| ()),
                Act::Ungroup(id) => self.project.ungroup(&id),
                Act::DeleteGroup(id) => {
                    let r = self.project.delete_group(&id);
                    self.fix_selection();
                    r
                }
                Act::Drop(drag, row, upper) => self.drop_in_layers(sprite, drag, row, upper),
            };
            if let Err(e) = r {
                self.status = e;
            }
        }
        if changed {
            self.changed();
        }
        // (the undo step closes when the pointer is released, so an opacity drag is one step)
    }

    fn drop_in_layers(&mut self, sprite: &Sprite, drag: LayerDrag, row: Row, upper: bool) -> Result<(), String> {
        let top_of = |g: &str| sprite.layers.iter().rev().find(|l| l.group.as_deref() == Some(g)).map(|l| l.id.clone());
        let bottom_of = |g: &str| sprite.layers.iter().find(|l| l.group.as_deref() == Some(g)).map(|l| l.id.clone());
        match drag {
            LayerDrag::Layer(l) => match row {
                Row::Layer { id, group } => self.project.move_layer(&l, &id, upper, group),
                // upper half: above the folder (outside it); lower half: first thing inside it
                Row::Group { id, top } => self.project.move_layer(&l, &top, true, if upper { None } else { Some(id) }),
                Row::Item { layer, group, .. } => self.project.move_layer(&l, &layer, false, group),
            },
            LayerDrag::Group(g) => match row {
                Row::Layer { id, .. } => self.project.move_group(&g, &id, upper),
                Row::Item { layer, .. } => self.project.move_group(&g, &layer, false),
                Row::Group { id, .. } => {
                    let anchor = if upper { top_of(&id) } else { bottom_of(&id) };
                    match anchor {
                        Some(a) => self.project.move_group(&g, &a, upper),
                        None => Ok(()),
                    }
                }
            },
            LayerDrag::Item(i) => match row {
                // onto a layer: to the top of that layer
                Row::Layer { id, .. } => self.project.reorder(&i, None, Some(&id)),
                Row::Group { .. } => Ok(()),
                Row::Item { id, layer, .. } => {
                    if id == i {
                        return Ok(());
                    }
                    let items = &sprite.layers.iter().find(|l| l.id == layer).ok_or("layer")?.items;
                    let j = items.iter().position(|x| x.id == id).ok_or("item")?;
                    let from = items.iter().position(|x| x.id == i);
                    // the list shows the top item first: the upper half means "in front of it"
                    let mut at = if upper { j + 1 } else { j };
                    if from.is_some_and(|f| f < at) {
                        at -= 1;
                    }
                    self.project.reorder(&i, Some(at), Some(&layer))
                }
            },
        }
    }
}
