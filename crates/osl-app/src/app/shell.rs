//! The window around the canvas, laid out like a paint program: a tool strip on the left
//! (related tools share a slot, with a flyout for the rest), the current tool's options in a
//! bar along the top, a status bar along the bottom, and the AI chat as a pane on the right.

use super::{ico, EditorApp, Panel, Tool, ACCENT};
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, Ui, Vec2};
use egui_lucide::Lucide;

/// Tool slots, top to bottom. A slot shows the last tool used from its group.
pub(super) const GROUPS: [(&str, &[Tool]); 14] = [
    ("Move", &[Tool::Select]),
    ("Marquee", &[Tool::SelRect, Tool::SelEllipse]),
    ("Lasso", &[Tool::Lasso, Tool::Wand]),
    ("Brush", &[Tool::Brush]),
    ("Eraser", &[Tool::Eraser]),
    ("Fill", &[Tool::Fill, Tool::Gradient]),
    ("Eyedropper", &[Tool::Eyedropper]),
    ("Pen", &[Tool::Pen]),
    ("Shapes", &[Tool::Rect, Tool::Ellipse, Tool::Polygon]),
    ("Text", &[Tool::Text]),
    ("Props", &[Tool::Gem, Tool::Bone, Tool::Chain, Tool::Frame, Tool::Cloud, Tool::Leaf]),
    ("Effects", &[Tool::Sparks, Tool::Flame, Tool::Lightning, Tool::Burst, Tool::Ring, Tool::Swirl, Tool::Slash]),
    ("Stamp", &[Tool::Stamp]),
    ("Rulers", &[Tool::Ruler]),
];

/// A thin line goes above these slots.
const SECTION_STARTS: [usize; 3] = [3, 7, 13];

const STRIP_W: f32 = 40.0;
const SLOT: f32 = 32.0;

fn info(t: Tool) -> (Lucide, &'static str) {
    Tool::ALL.iter().find(|x| x.0 == t).map(|x| (x.1, x.2)).unwrap_or((Lucide::Circle, ""))
}

/// "Brush: pressure ink (B)" → "Brush"
pub(super) fn tool_name(t: Tool) -> String {
    let tip = info(t).1;
    let end = tip.find([':', '(']).unwrap_or(tip.len());
    tip[..end].trim().to_string()
}

/// The how-to part of a tool's tooltip, for the status bar.
fn tool_help(t: Tool) -> &'static str {
    let tip = info(t).1;
    match tip.find(':') {
        Some(i) => tip[i + 1..].trim(),
        None => tip,
    }
}

fn group_of(t: Tool) -> usize {
    GROUPS.iter().position(|g| g.1.contains(&t)).unwrap_or(0)
}

impl EditorApp {
    pub(super) fn set_tool(&mut self, t: Tool) {
        self.tool = t;
        self.tool_last[group_of(t)] = t;
        self.show_tool_panel();
        self.pen_pts.clear();
    }

    /// The vertical tool strip with the main / sub colour swatches under it.
    pub(super) fn tool_strip(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (gi, (gname, tools)) in GROUPS.iter().enumerate() {
                if SECTION_STARTS.contains(&gi) {
                    ui.add_space(3.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(STRIP_W - 14.0, 1.0), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, Color32::from_gray(58));
                    ui.add_space(3.0);
                }
                if !tools.contains(&self.tool_last[gi]) {
                    self.tool_last[gi] = tools[0];
                }
                let shown = if tools.contains(&self.tool) { self.tool } else { self.tool_last[gi] };
                let on = tools.contains(&self.tool);
                let (icon, _) = info(shown);
                let img = icon.size(18.0).stroke_width(1.75).color(if on { Color32::WHITE } else { Color32::from_gray(180) }).image();
                let b = egui::Button::selectable(on, img).min_size(Vec2::splat(SLOT));
                let resp = ui.add(b);
                // the small corner mark of a slot with more tools
                if tools.len() > 1 {
                    let c = resp.rect.right_bottom() + Vec2::new(-4.0, -4.0);
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![c, c + Vec2::new(-5.0, 0.0), c + Vec2::new(0.0, -5.0)],
                        if on { Color32::WHITE } else { Color32::from_gray(140) },
                        Stroke::NONE,
                    ));
                }
                let held = resp.is_pointer_button_down_on();
                if held {
                    // keep frames coming so the hold is noticed on time
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                }
                let long_press = held && self.flyout.is_none() && ui.input(|i| i.pointer.press_start_time().is_some_and(|t| i.time - t > 0.35));
                // a click on the corner mark opens the list too
                let corner = Rect::from_min_max(resp.rect.right_bottom() - Vec2::splat(13.0), resp.rect.right_bottom());
                let corner_click = resp.clicked() && resp.interact_pointer_pos().is_some_and(|p| corner.contains(p));
                if tools.len() > 1 && (resp.secondary_clicked() || long_press || corner_click) {
                    self.flyout = Some((gi, resp.rect.right_top()));
                } else if resp.clicked() {
                    self.set_tool(shown);
                }
                if self.flyout.is_none() {
                    let more = if tools.len() > 1 { format!("\n{gname}: click the corner, right-click or hold for {} more", tools.len() - 1) } else { String::new() };
                    resp.on_hover_text(format!("{}{more}", info(shown).1));
                }
            }
            ui.add_space(10.0);
            self.colour_swatches(ui);
        });
        self.tool_flyout(ui.ctx());
    }

    /// The tools of one slot, next to it.
    fn tool_flyout(&mut self, ctx: &egui::Context) {
        let Some((gi, at)) = self.flyout else { return };
        let area = egui::Area::new(egui::Id::NULL.with("tool_flyout")).order(egui::Order::Foreground).fixed_pos(at + Vec2::new(6.0, 0.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(210.0);
                for &t in GROUPS[gi].1 {
                    let (icon, _) = info(t);
                    let key = Tool::ALL.iter().find(|x| x.0 == t).and_then(|x| x.3).map(|k| k.name().to_string()).unwrap_or_default();
                    let on = self.tool == t;
                    let r = ui.horizontal(|ui| {
                        ui.add(ico(icon, 16.0, Some(if on { ACCENT } else { Color32::from_gray(205) })));
                        ui.label(RichText::new(tool_name(t)).color(if on { Color32::WHITE } else { Color32::from_gray(215) }));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(key);
                        });
                    });
                    let row = ui.interact(r.response.rect.expand2(Vec2::new(4.0, 2.0)), ui.scope_id().with(("fly", t as usize)), Sense::click());
                    if row.hovered() {
                        ui.painter().rect_filled(row.rect, 3.0, Color32::from_white_alpha(14));
                    }
                    // a click, or letting go here after holding the slot open
                    if row.clicked() || (row.hovered() && ui.input(|i| i.pointer.primary_released())) {
                        self.set_tool(t);
                        self.flyout = None;
                    }
                }
            });
        });
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // a press on the slot that opened it is its own (re)open; anything else closes
            self.flyout = None;
        }
    }

    /// Main (brush) over sub (fill) colour, like foreground / background swatches.
    fn colour_swatches(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(STRIP_W - 4.0, 40.0), Sense::hover());
        let main = Rect::from_min_size(rect.min + Vec2::new(3.0, 2.0), Vec2::splat(22.0));
        let sub = Rect::from_min_size(rect.min + Vec2::new(13.0, 14.0), Vec2::splat(22.0));
        let p = ui.painter();
        for (r, c) in [(sub, self.colour.sub.color32()), (main, self.colour.main.color32())] {
            p.rect_filled(r, 2.0, c);
            p.rect_stroke(r, 2.0, Stroke::new(1.0, Color32::from_gray(20)), egui::StrokeKind::Outside);
            p.rect_stroke(r.shrink(1.0), 2.0, Stroke::new(1.0, Color32::from_gray(200)), egui::StrokeKind::Inside);
        }
        // main sits on top of sub, so it is registered last
        let sub_r = ui.interact(sub, ui.scope_id().with("sw_sub"), Sense::click()).on_hover_text("Sub colour (fill): click to edit · X swaps");
        let main_r = ui.interact(main, ui.scope_id().with("sw_main"), Sense::click()).on_hover_text("Main colour (brush): click to edit · X swaps");
        if main_r.clicked() {
            self.colour.active = crate::colour::Slot::Main;
            self.open_panel(Panel::Colour);
        }
        if sub_r.clicked() {
            self.colour.active = crate::colour::Slot::Sub;
            self.open_panel(Panel::Colour);
        }
        let swap = ui.put(Rect::from_min_size(rect.min + Vec2::new(26.0, -1.0), Vec2::splat(13.0)), egui::Button::image(ico(Lucide::ArrowLeftRight, 10.0, None)).frame(false));
        if swap.on_hover_text("Swap colours (X)").clicked() {
            self.colour.swap();
        }
    }

    /// The current tool's name and options in one row.
    pub(super) fn options_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            let (icon, _) = info(self.tool);
            ui.add(ico(icon, 16.0, Some(ACCENT)));
            ui.label(RichText::new(tool_name(self.tool)).strong());
            ui.add_space(4.0);
            ui.separator();
            egui::ScrollArea::horizontal().id_salt("options_bar").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| self.tool_options(ui, false));
            });
        });
    }

    /// Tool help on the left; sprite, cursor, zoom and messages on the right.
    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(20.0);
            let small = |s: String| RichText::new(s).size(11.5).color(Color32::from_gray(150));
            ui.add(egui::Label::new(small(tool_help(self.tool).to_string())).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                if !self.chat_open {
                    let b = egui::Button::image_and_text(ico(Lucide::MessageSquareText, 12.0, Some(ACCENT)), RichText::new("Chat").size(11.5)).frame(false);
                    if ui.add(b).on_hover_text("Open the AI chat (Ctrl+L)").clicked() {
                        self.toggle_chat();
                    }
                }
                ui.label(small(format!("{:.0}%{}", self.zoom * 100.0, self.view_label())));
                if let Some([x, y]) = self.cursor_sprite {
                    ui.label(small(format!("x {x:.0}  y {y:.0}")));
                }
                if let Some(s) = self.current_sprite() {
                    ui.label(small(format!("{}  {}×{}", s.name, s.width, s.height)));
                }
                if !self.status.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&self.status).size(11.5).color(Color32::from_gray(200))).truncate());
                }
            });
        });
    }

    pub(super) fn toggle_chat(&mut self) {
        self.chat_open = !self.chat_open;
        self.chat.focus = self.chat_open;
    }

    /// The AI chat pane on the right.
    pub(super) fn chat_pane(&mut self, ui: &mut Ui) {
        let mut chips = vec![];
        if let Some(s) = self.current_sprite() {
            chips.push((Lucide::Image, s.name.clone()));
            if let Some(l) = self.layer.as_ref().and_then(|l| s.layers.iter().find(|x| &x.id == l)) {
                chips.push((Lucide::Layers, l.name.clone()));
            }
            if let Some(i) = self.selected.as_ref().and_then(|id| s.layers.iter().flat_map(|l| &l.items).find(|i| &i.id == id)) {
                chips.push((Lucide::MousePointer2, i.name.clone()));
            }
        }
        let ctx = self.chat_context();
        let project = &self.project;
        // the checkpoint is taken only when a message is sent
        match self.chat.panel(ui, &chips, move || ctx.map(|c| (c, serde_json::to_string(project).unwrap_or_default()))) {
            crate::chat::ChatAction::None => {}
            crate::chat::ChatAction::Close => self.chat_open = false,
            crate::chat::ChatAction::Restore(json) => match serde_json::from_str(&json) {
                Ok(p) => {
                    self.history.checkpoint(&self.project);
                    self.project = p;
                    self.fix_selection();
                    self.changed();
                    self.save_now();
                    self.status = "Restored the checkpoint (Ctrl+Z brings the changes back)".into();
                }
                Err(e) => self.status = format!("couldn't restore: {e}"),
            },
        }
    }
}
