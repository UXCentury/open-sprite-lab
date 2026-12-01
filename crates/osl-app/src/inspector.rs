//! Generic parametric inspector: edits any node through its JSON form, so every
//! parameter of every shape and effect is editable without per-type UI code.

use eframe::egui::{self, Color32, Ui};
use osl_core::Color;
use serde_json::{json, Value};

fn is_color(s: &str) -> bool {
    s.starts_with('#') && Color::parse(s).is_some()
}

fn speed_for(key: &str, v: f64) -> f64 {
    match key {
        "opacity" | "strength" | "irregularity" | "taper_start" | "taper_end" | "curve" | "amount" | "coverage" | "saturation" | "contrast" | "brightness" | "weight" | "aspect" | "scale_x" | "scale_y" => 0.01,
        "rotation" | "angle" | "hue" => 0.5,
        _ => (v.abs() * 0.01).clamp(0.1, 2.0),
    }
}

fn nice(key: &str) -> String {
    key.replace('_', " ")
}

/// Default values for optional style fields when toggled on.
fn default_for(key: &str) -> Option<Value> {
    match key {
        "fill" => Some(json!("#ffffff")),
        "stroke" => Some(json!({"color": "#1b1b22", "width": 3.0})),
        "background" => Some(json!("#20232b")),
        "pivot" => Some(json!([0.0, 0.0])),
        "knob" | "spacing" | "chamfer" | "inner_radius" => Some(json!(10.0)),
        _ => None,
    }
}

pub fn color_button(ui: &mut Ui, s: &mut String) -> bool {
    let c = Color::parse(s).unwrap_or(Color::WHITE);
    let mut rgba = c.0;
    let changed = ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed();
    if changed {
        *s = Color(rgba).to_hex();
    }
    changed
}

/// Edit a JSON value in place. Returns true if it changed.
pub fn edit(ui: &mut Ui, key: &str, v: &mut Value, id: egui::Id) -> bool {
    let mut changed = false;
    match v {
        Value::Number(n) => {
            let mut f = n.as_f64().unwrap_or(0.0);
            let int = n.is_u64() || n.is_i64();
            ui.horizontal(|ui| {
                ui.label(nice(key));
                let sp = speed_for(key, f);
                let mut dv = egui::DragValue::new(&mut f).speed(sp);
                if int {
                    dv = dv.fixed_decimals(0);
                } else {
                    dv = dv.max_decimals(2);
                }
                if ui.add(dv).changed() {
                    changed = true;
                }
            });
            if changed {
                *v = if int { json!(f.round() as i64) } else { json!(f) };
            }
        }
        Value::Bool(b) => {
            changed |= ui.checkbox(b, nice(key)).changed();
        }
        Value::String(s) => {
            ui.horizontal(|ui| {
                ui.label(nice(key));
                if is_color(s) {
                    changed |= color_button(ui, s);
                    changed |= ui.add(egui::TextEdit::singleline(s).desired_width(80.0)).changed();
                } else if let Some(opts) = match key {
                    "texture" => Some(&["", "pencil", "chalk", "charcoal", "soft", "marker", "watercolor"][..]),
                    "kind" => Some(&["diamond", "dot", "shard"][..]),
                    "mode" => Some(&["normal", "multiply", "screen", "overlay", "add", "soft_light"][..]),
                    "preset" => Some(&["gold", "silver", "bronze", "copper", "steel", "rose_gold", "obsidian"][..]),
                    "profile" => Some(&["chisel", "smooth", "dome", "ridge"][..]),
                    _ => None,
                } {
                    egui::ComboBox::from_id_salt(id.with(key)).selected_text(if s.is_empty() { "none" } else { s.as_str() }).show_ui(ui, |ui| {
                        for o in opts {
                            if ui.selectable_label(s == o, if o.is_empty() { "none" } else { o }).clicked() {
                                *s = o.to_string();
                                changed = true;
                            }
                        }
                    });
                } else if key == "type" {
                    ui.monospace(s.as_str());
                } else {
                    let multiline = key == "text";
                    let te = if multiline { egui::TextEdit::multiline(s).desired_rows(1) } else { egui::TextEdit::singleline(s) };
                    changed |= ui.add(te.desired_width(140.0)).changed();
                }
            });
            if matches!(key, "fill" | "color") && !is_color(s) && Color::parse(s).is_some() {
                // allow named colors
            }
        }
        Value::Null => {
            ui.horizontal(|ui| {
                ui.label(nice(key));
                ui.weak("none");
                if let Some(d) = default_for(key) {
                    if ui.small_button("+").on_hover_text(format!("add {key}")).clicked() {
                        *v = d;
                        changed = true;
                    }
                }
            });
        }
        Value::Array(a) => {
            let all_num = a.iter().all(|x| x.is_number());
            if all_num && a.len() <= 4 {
                ui.horizontal(|ui| {
                    ui.label(nice(key));
                    for x in a.iter_mut() {
                        let mut f = x.as_f64().unwrap_or(0.0);
                        let sp = speed_for(key, f);
                        if ui.add(egui::DragValue::new(&mut f).speed(sp).max_decimals(2)).changed() {
                            *x = json!(f);
                            changed = true;
                        }
                    }
                });
            } else if a.iter().all(|x| x.as_array().map(|p| p.iter().all(|q| q.is_number())).unwrap_or(false)) {
                // point lists
                egui::CollapsingHeader::new(format!("{} ({} points)", nice(key), a.len())).id_salt(id.with(key)).show(ui, |ui| {
                    for (i, p) in a.iter_mut().enumerate() {
                        changed |= edit(ui, &format!("#{i}"), p, id.with(i));
                    }
                });
            } else {
                // gradient stops etc: [[t, "#color"], ...]
                egui::CollapsingHeader::new(nice(key)).id_salt(id.with(key)).default_open(true).show(ui, |ui| {
                    for (i, x) in a.iter_mut().enumerate() {
                        if let Some(pair) = x.as_array_mut() {
                            ui.horizontal(|ui| {
                                for (j, y) in pair.iter_mut().enumerate() {
                                    match y {
                                        Value::Number(n) => {
                                            let mut f = n.as_f64().unwrap_or(0.0);
                                            if ui.add(egui::DragValue::new(&mut f).speed(0.01).range(0.0..=1.0).max_decimals(2)).changed() {
                                                *y = json!(f);
                                                changed = true;
                                            }
                                        }
                                        Value::String(s) if is_color(s) => changed |= color_button(ui, s),
                                        _ => {
                                            ui.label(format!("{i}.{j}"));
                                        }
                                    }
                                }
                            });
                        } else {
                            changed |= edit(ui, &format!("#{i}"), x, id.with(i));
                        }
                    }
                });
            }
        }
        Value::Object(o) => {
            let removable = matches!(key, "fill" | "stroke" | "background");
            let mut remove = false;
            let header = egui::CollapsingHeader::new(nice(key)).id_salt(id.with(key)).default_open(true);
            header.show(ui, |ui| {
                let mut keys: Vec<String> = o.keys().cloned().collect();
                // show type first, then the rest in a stable order
                const ORDER: [&str; 12] = ["type", "x", "y", "rotation", "scale_x", "scale_y", "text", "fill", "stroke", "color", "width", "wobble"];
                keys.sort_by_key(|k| (ORDER.iter().position(|o| o == k).unwrap_or(ORDER.len()), k.clone()));
                for k in keys {
                    if let Some(child) = o.get_mut(&k) {
                        changed |= edit(ui, &k, child, id.with(key));
                    }
                }
                if removable && ui.small_button(format!("remove {key}")).clicked() {
                    remove = true;
                }
            });
            if remove {
                *v = Value::Null;
                changed = true;
            }
        }
    }
    changed
}

pub fn swatch(ui: &mut Ui, c: Color, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    let [r, g, b, a] = c.0;
    ui.painter().rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(r, g, b, a));
    if selected {
        ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
    }
    resp
}
