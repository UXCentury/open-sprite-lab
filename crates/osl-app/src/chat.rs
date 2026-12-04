//! The chat panel: tell an AI what to make or change, and it does it with tools.
//!
//! A worker thread runs the conversation. Each turn goes to the active AI connection (Claude
//! through the Messages API, or any OpenAI-compatible chat-completions endpoint); when the AI
//! asks for tools, the worker runs them and loops until it answers in words. Tools come from:
//! - the editor itself: the same tool set agents get over MCP, run in-process on the open
//!   project file (the editor live-reloads it, and each change can be undone there);
//! - ElevenLabs image generation (`generate_image`), when enabled and a key is set;
//! - external MCP servers from Connections (asking before each call unless turned off).
//!
//! Claude is called over plain HTTP (Rust has no official Anthropic SDK): `anthropic-version`
//! 2026-10-21, adaptive thinking (the default) with an explicit effort, server-side refusal
//! fallbacks, prompt caching, and each assistant turn's content echoed back unchanged.

use crate::connections::{Connections, McpConn};
use crate::mcp_client::McpClient;
use base64::Engine as _;
use eframe::egui::{self, Color32, RichText};
use egui_lucide::Lucide;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const SYSTEM: &str = "You are the assistant inside OpenSpriteLab, a desktop editor for hand-drawn 2D game sprites. \
The user tells you what to make or change; do it with your tools, which edit the project open in the editor (the user watches every change live and can undo it). \
Before your first edit in a conversation, call get_guide once to learn how sprites are built here. \
After making something, check it with render and fix what looks wrong. \
Work in the user's current sprite unless they ask for a new one. \
Keep replies short: say what you did and anything worth a look. If a request is ambiguous, make a sensible choice and say what you chose.";

/// Editor tools the chat must not use (they would switch the editor's file under it).
const HIDDEN_TOOLS: &[&str] = &["open_project", "new_project", "save_project"];
const MAX_STEPS: usize = 40;

/// What the editor knows when the user sends a message.
pub struct Context {
    pub file: PathBuf,
    pub assets: PathBuf,
    pub sprite: Option<String>,
    pub summary: String,
}

#[allow(clippy::large_enum_variant)] // one message per user turn
enum Cmd {
    Send { text: String, ctx: Context, conns: Connections },
    /// Continue this conversation (empty: start a new one).
    Load(History),
}

enum Ev {
    Text(String),
    Tool { id: usize, name: String, args: String },
    ToolDone { id: usize, ok: bool, text: String, image: Option<Vec<u8>> },
    Ask { name: String, args: String, reply: mpsc::Sender<bool> },
    Note(String),
    Error(String),
    /// The turn is over; the conversation as the AI sees it now.
    Done(History),
}

/// Provider-native conversation: which connection it's for, and its messages.
type History = (String, Vec<Value>);

/// An earlier conversation of this session, to go back to.
struct Past {
    title: String,
    items: Vec<Item>,
    history: History,
}

enum Item {
    /// What the user wrote, with the project as it was before (to restore it).
    User { text: String, checkpoint: Option<String> },
    Assistant(String),
    Tool { id: usize, name: String, args: String, state: Option<(bool, String)>, image: Option<egui::TextureHandle>, open: bool },
    Ask { name: String, args: String, reply: Option<mpsc::Sender<bool>> },
    /// End of a turn that changed the project: keep the changes or undo them all.
    Review { checkpoint: Option<String>, edits: usize, done: Option<bool> },
    Note(String),
    Error(String),
}

/// What the chat panel asks of the editor this frame.
pub enum ChatAction {
    None,
    /// Hide the chat pane.
    Close,
    /// Put the project back to this saved state (JSON).
    Restore(String),
}

const ACCENT: Color32 = Color32::from_rgb(240, 138, 75);
const RED: Color32 = Color32::from_rgb(235, 110, 95);
const GREEN: Color32 = Color32::from_rgb(120, 200, 120);

/// Editor tools that only look: a turn that ran only these changed nothing.
fn read_only(tool: &str) -> bool {
    tool.contains("__") || tool.starts_with("get_") || matches!(tool, "render" | "render_sheet" | "critique_sprite" | "export_png" | "export_atlas" | "generate_image")
}

fn icon(l: Lucide, size: f32, color: Color32) -> egui::Image<'static> {
    l.size(size).stroke_width(1.75).color(color).image()
}

fn icon_button(ui: &mut egui::Ui, l: Lucide, tip: &str) -> egui::Response {
    ui.add(egui::Button::image(icon(l, 15.0, Color32::from_gray(190))).frame_when_inactive(false).min_size(egui::vec2(24.0, 22.0))).on_hover_text(tip)
}

/// "add_shape" → "Add shape"; "server__tool" → "server · tool".
fn tool_title(name: &str) -> String {
    if let Some((server, tool)) = name.split_once("__") {
        return format!("{server} · {}", tool.replace('_', " "));
    }
    let s = name.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// The most telling argument of a tool call, for its row.
fn tool_hint(args: &str) -> String {
    let Ok(Value::Object(o)) = serde_json::from_str::<Value>(args) else { return String::new() };
    for k in ["name", "prompt", "recipe", "text", "sprite", "layer", "id", "item", "node"] {
        if let Some(v) = o.get(k) {
            let s = match v {
                Value::String(s) => s.clone(),
                Value::Number(_) | Value::Bool(_) => v.to_string(),
                _ => continue,
            };
            let s: String = s.chars().take(48).collect();
            return s;
        }
    }
    String::new()
}

/// A line of text with `code` and **bold** spans.
fn inline(ui: &egui::Ui, line: &str) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let normal = TextFormat { font_id: body.clone(), color: ui.visuals().text_color(), ..Default::default() };
    let bold = TextFormat { font_id: body, color: ui.visuals().strong_text_color(), ..Default::default() };
    let code = TextFormat { font_id: mono, color: Color32::from_rgb(235, 190, 150), background: Color32::from_gray(45), ..Default::default() };
    let mut job = LayoutJob::default();
    let mut rest = line;
    while !rest.is_empty() {
        let next_code = rest.find('`');
        let next_bold = rest.find("**");
        let (at, marker) = match (next_code, next_bold) {
            (Some(c), Some(b)) if b < c => (b, "**"),
            (Some(c), _) => (c, "`"),
            (None, Some(b)) => (b, "**"),
            (None, None) => (rest.len(), ""),
        };
        if at > 0 {
            job.append(&rest[..at], 0.0, normal.clone());
        }
        if marker.is_empty() {
            break;
        }
        let after = &rest[at + marker.len()..];
        match after.find(marker) {
            Some(end) => {
                job.append(&after[..end], 0.0, if marker == "`" { code.clone() } else { bold.clone() });
                rest = &after[end + marker.len()..];
            }
            None => {
                job.append(&rest[at..], 0.0, normal.clone());
                break;
            }
        }
    }
    job.wrap.max_width = ui.available_width();
    job
}

/// Light markdown: headings, bullets, numbered lists, code blocks, `code` and **bold**.
fn markdown(ui: &mut egui::Ui, text: &str) {
    let mut code: Option<Vec<&str>> = None;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            match code.take() {
                Some(lines) => {
                    egui::Frame::new().fill(Color32::from_gray(30)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(lines.join("\n")).monospace().size(12.0));
                    });
                }
                None => code = Some(vec![]),
            }
            continue;
        }
        if let Some(lines) = &mut code {
            lines.push(line);
            continue;
        }
        let t = line.trim_start();
        if t.is_empty() {
            ui.add_space(4.0);
        } else if let Some(h) = t.strip_prefix("### ").or_else(|| t.strip_prefix("## ")).or_else(|| t.strip_prefix("# ")) {
            ui.add_space(2.0);
            ui.label(RichText::new(h).strong().size(14.5));
        } else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("•").weak());
                let job = inline(ui, b);
                ui.label(job);
            });
        } else if let Some((n, rest)) = t.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit())) {
            ui.horizontal_top(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{n}.")).weak());
                let job = inline(ui, rest);
                ui.label(job);
            });
        } else {
            let job = inline(ui, t);
            ui.label(job);
        }
    }
    if let Some(lines) = code {
        ui.label(RichText::new(lines.join("\n")).monospace().size(12.0));
    }
}

/// One tool call: status, what it did, its main argument; click to see input and result.
fn tool_row(ui: &mut egui::Ui, it: &mut Item) {
    let Item::Tool { id, name, args, state, image, open } = it else { return };
    let r = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        match state {
            None => {
                ui.add(egui::Spinner::new().size(13.0));
            }
            Some((true, _)) => {
                ui.add(icon(Lucide::Check, 13.0, GREEN));
            }
            Some((false, _)) => {
                ui.add(icon(Lucide::CircleX, 13.0, RED));
            }
        }
        ui.label(RichText::new(tool_title(name)).size(12.5).color(Color32::from_gray(205)));
        let hint = tool_hint(args);
        if !hint.is_empty() {
            ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(Color32::from_gray(130))).truncate());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(icon(if *open { Lucide::ChevronDown } else { Lucide::ChevronRight }, 12.0, Color32::from_gray(130)));
        });
    });
    // keyed by the call, so the row stays clickable while the log scrolls under it
    let row = ui.interact(r.response.rect, egui::Id::NULL.with(("chat_tool_row", *id)), egui::Sense::click());
    if row.hovered() {
        ui.painter().rect_filled(r.response.rect.expand(2.0), 4.0, Color32::from_white_alpha(6));
    }
    if row.clicked() {
        *open = !*open;
    }
    if *open {
        egui::Frame::new().fill(Color32::from_gray(28)).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("input  {args}")).monospace().size(11.0).color(Color32::from_gray(160)));
            if let Some((_, t)) = state {
                ui.label(RichText::new(format!("result {t}")).monospace().size(11.0).color(Color32::from_gray(160)));
            }
        });
    }
    if let Some(tex) = image {
        ui.add_space(2.0);
        ui.add(egui::Image::new(&*tex).max_width(ui.available_width().min(220.0)).corner_radius(6.0));
        ui.add_space(2.0);
    }
}

pub struct Chat {
    tx: mpsc::Sender<Cmd>,
    rx: mpsc::Receiver<Ev>,
    stop: Arc<AtomicBool>,
    busy: bool,
    items: Vec<Item>,
    /// The current conversation as the worker has it (kept to switch back to it later).
    history: History,
    past: Vec<Past>,
    input: String,
    /// Put the cursor in the message box next frame (Ctrl+L).
    pub focus: bool,
    pub conns: Connections,
    pub window: crate::connections::ConnectionsWindow,
}

impl Default for Chat {
    fn default() -> Self {
        let (tx, crx) = mpsc::channel();
        let (etx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        std::thread::Builder::new().name("chat".into()).spawn(move || Worker::new(etx, st).run(crx)).expect("chat thread");
        Chat { tx, rx, stop, busy: false, items: vec![], history: (String::new(), vec![]), past: vec![], input: String::new(), focus: false, conns: Connections::load(), window: Default::default() }
    }
}

impl Chat {
    /// Poll the worker and draw the Connections window; call every frame.
    pub fn tick(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Ev::Text(t) => self.items.push(Item::Assistant(t)),
                Ev::Tool { id, name, args } => self.items.push(Item::Tool { id, name, args, state: None, image: None, open: false }),
                Ev::ToolDone { id, ok, text, image } => {
                    let tex = image.and_then(|png| image::load_from_memory(&png).ok()).map(|img| {
                        let img = img.thumbnail(320, 320).to_rgba8();
                        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                        ctx.load_texture(format!("chat_img_{id}"), ci, egui::TextureOptions::LINEAR)
                    });
                    for it in self.items.iter_mut().rev() {
                        if let Item::Tool { id: i, state, image, .. } = it {
                            if *i == id {
                                *state = Some((ok, text));
                                *image = tex;
                                break;
                            }
                        }
                    }
                }
                Ev::Ask { name, args, reply } => self.items.push(Item::Ask { name, args, reply: Some(reply) }),
                Ev::Note(n) => self.items.push(Item::Note(n)),
                Ev::Error(e) => self.items.push(Item::Error(e)),
                Ev::Done(h) => {
                    self.history = h;
                    self.busy = false;
                    self.review_turn();
                }
            }
        }
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        if let Some(c) = self.window.show(ctx, &self.conns) {
            self.conns = c;
        }
    }

    /// After a turn: if it changed the project, offer to keep or undo its changes.
    fn review_turn(&mut self) {
        let Some(start) = self.items.iter().rposition(|i| matches!(i, Item::User { .. })) else { return };
        let edits = self.items[start..].iter().filter(|i| matches!(i, Item::Tool { name, state: Some((true, _)), .. } if !read_only(name))).count();
        if edits > 0 {
            let checkpoint = match &self.items[start] {
                Item::User { checkpoint, .. } => checkpoint.clone(),
                _ => None,
            };
            self.items.push(Item::Review { checkpoint, edits, done: None });
        }
    }

    /// Put the current conversation in the history list (if it has anything) and start an
    /// empty one.
    fn new_chat(&mut self) {
        self.shelve();
        let _ = self.tx.send(Cmd::Load((String::new(), vec![])));
        self.focus = true;
    }

    fn shelve(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let title = self.items.iter().find_map(|i| if let Item::User { text, .. } = i { Some(text.lines().next().unwrap_or("").chars().take(60).collect::<String>()) } else { None }).unwrap_or_else(|| "Chat".into());
        let items = std::mem::take(&mut self.items);
        let history = std::mem::take(&mut self.history);
        self.past.insert(0, Past { title, items, history });
        self.past.truncate(30);
    }

    /// Go back to an earlier conversation; the current one goes into the list.
    fn reopen(&mut self, i: usize) {
        if i >= self.past.len() {
            return;
        }
        let p = self.past.remove(i);
        self.shelve();
        self.items = p.items;
        self.history = p.history.clone();
        let _ = self.tx.send(Cmd::Load(p.history));
        self.focus = true;
    }

    /// The chat pane. `chips` name what the message will be about (sprite, layer);
    /// `context` is called when a message is sent and gives the editor state plus the project
    /// as it is now (the checkpoint).
    pub fn panel(&mut self, ui: &mut egui::Ui, chips: &[(Lucide, String)], context: impl FnOnce() -> Option<(Context, String)>) -> ChatAction {
        let mut act = ChatAction::None;
        // header
        egui::Panel::top("chat_head").frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(4, 4))).show_separator_line(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(icon(Lucide::Sparkles, 15.0, ACCENT));
                ui.label(RichText::new("Chat").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Lucide::X, "Hide chat (Ctrl+L)").clicked() {
                        act = ChatAction::Close;
                    }
                    if icon_button(ui, Lucide::Settings, "Connections: AI providers, image generation, MCP servers").clicked() {
                        self.window.open = true;
                    }
                    let mut open = None;
                    ui.add_enabled_ui(!self.busy && !self.past.is_empty(), |ui| {
                        let b = egui::Button::image(icon(Lucide::Clock, 15.0, Color32::from_gray(190))).frame_when_inactive(false).min_size(egui::vec2(24.0, 22.0));
                        let (r, _) = egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
                            ui.set_min_width(240.0);
                            ui.label(RichText::new("Earlier chats").weak());
                            for (i, p) in self.past.iter().enumerate() {
                                if ui.button(p.title.as_str()).clicked() {
                                    open = Some(i);
                                    ui.close();
                                }
                            }
                        });
                        r.on_hover_text("Earlier chats");
                    });
                    if let Some(i) = open {
                        self.reopen(i);
                    }
                    let new = ui.add_enabled_ui(!self.busy && !self.items.is_empty(), |ui| icon_button(ui, Lucide::Plus, "New chat: this one moves to Earlier chats")).inner;
                    if new.clicked() {
                        self.new_chat();
                    }
                });
            });
        });
        // composer
        egui::Panel::bottom("chat_composer").frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 6, right: 6, top: 6, bottom: 8 })).show_separator_line(false).show(ui, |ui| {
            if let Some(why) = self.not_ready() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, why);
                    if ui.link("Open Connections").clicked() {
                        self.window.open = true;
                    }
                });
                ui.add_space(4.0);
            }
            let focused = ui.memory(|m| m.focused() == Some(egui::Id::NULL.with("chat_input")));
            let stroke = if focused { Color32::from_rgb(150, 105, 75) } else { Color32::from_gray(64) };
            egui::Frame::new().fill(Color32::from_gray(30)).stroke(egui::Stroke::new(1.0, stroke)).corner_radius(10.0).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if !chips.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (l, c) in chips {
                            egui::Frame::new().fill(Color32::from_gray(48)).corner_radius(5.0).inner_margin(egui::Margin::symmetric(5, 1)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    ui.add(icon(*l, 11.0, Color32::from_gray(170)));
                                    ui.label(RichText::new(c).size(11.5).color(Color32::from_gray(200)));
                                });
                            });
                        }
                    });
                    ui.add_space(2.0);
                }
                let r = ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .id(egui::Id::NULL.with("chat_input"))
                        .frame(egui::Frame::NONE)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                        .hint_text("Describe what to draw or change…"),
                );
                if self.focus {
                    r.request_focus();
                    self.focus = false;
                }
                let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                let mut send = false;
                ui.horizontal(|ui| {
                    let label = self.conns.ai_label(&self.conns.active);
                    let mut changed = false;
                    ui.spacing_mut().button_padding = egui::vec2(4.0, 1.0);
                    egui::ComboBox::from_id_salt("chat_ai").selected_text(RichText::new(label).size(11.5).color(Color32::from_gray(170))).width(0.0).show_ui(ui, |ui| {
                        for n in self.conns.ai_names() {
                            let l = self.conns.ai_label(&n);
                            if ui.selectable_value(&mut self.conns.active, n, l).changed() {
                                changed = true;
                            }
                        }
                        ui.separator();
                        if ui.button("Connections…").clicked() {
                            self.window.open = true;
                        }
                    });
                    if changed {
                        let _ = self.conns.save();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.busy {
                            let b = egui::Button::image(icon(Lucide::Square, 12.0, Color32::WHITE)).fill(Color32::from_gray(80)).corner_radius(12.0).min_size(egui::vec2(24.0, 24.0));
                            if ui.add(b).on_hover_text("Stop").clicked() {
                                self.stop.store(true, Ordering::Relaxed);
                            }
                            ui.spinner();
                        } else {
                            let can = !self.input.trim().is_empty() && self.not_ready().is_none();
                            let b = egui::Button::image(icon(Lucide::ArrowUp, 15.0, if can { Color32::WHITE } else { Color32::from_gray(140) }))
                                .fill(if can { ACCENT } else { Color32::from_gray(60) })
                                .corner_radius(12.0)
                                .min_size(egui::vec2(24.0, 24.0));
                            send = ui.add_enabled(can, b).on_hover_text("Send (Enter)").clicked();
                        }
                    });
                });
                if enter {
                    while self.input.ends_with('\n') {
                        self.input.pop();
                    }
                }
                if (send || enter) && !self.busy && !self.input.trim().is_empty() && self.not_ready().is_none() {
                    let text = self.input.trim().to_string();
                    self.input.clear();
                    match context() {
                        Some((ctx, checkpoint)) => {
                            self.items.push(Item::User { text: text.clone(), checkpoint: Some(checkpoint) });
                            self.stop.store(false, Ordering::Relaxed);
                            self.busy = true;
                            let _ = self.tx.send(Cmd::Send { text, ctx, conns: self.conns.clone() });
                        }
                        None => self.items.push(Item::Error("Open or save a project first.".into())),
                    }
                }
            });
        });
        // conversation
        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 4, top: 6, bottom: 0 })).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("chat_log").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                if self.items.is_empty() {
                    self.empty_state(ui);
                }
                if let Some(a) = self.log(ui) {
                    act = a;
                }
            });
        });
        act
    }

    /// Before the first message: what the chat can do, with a few starters.
    fn empty_state(&mut self, ui: &mut egui::Ui) {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.add(icon(Lucide::Sparkles, 28.0, ACCENT));
            ui.add_space(6.0);
            ui.label(RichText::new("What should we make?").size(16.0).strong());
            ui.add_space(2.0);
            ui.weak("The AI edits the open project with the editor's own tools. You watch it live and can undo anything.");
        });
        ui.add_space(14.0);
        for s in [
            "Add a glowing blue gem in the middle of this sprite",
            "Make this sprite read better at small size",
            "Critique this sprite and fix the worst problem",
            "Make a new 256×256 sprite: a wooden shield with iron rim",
        ] {
            let b = egui::Button::new(RichText::new(s).size(12.5)).frame(true).fill(Color32::from_gray(36)).corner_radius(8.0).min_size(egui::vec2(ui.available_width(), 30.0));
            if ui.add(b).clicked() {
                self.input = s.to_string();
                self.focus = true;
            }
            ui.add_space(2.0);
        }
    }

    /// The messages, tool calls and prompts so far.
    fn log(&mut self, ui: &mut egui::Ui) -> Option<ChatAction> {
        let mut act = None;
        let busy = self.busy;
        let mut i = 0;
        while i < self.items.len() {
            // consecutive tool calls share one box
            if matches!(self.items[i], Item::Tool { .. }) {
                let end = (i..self.items.len()).find(|&j| !matches!(self.items[j], Item::Tool { .. })).unwrap_or(self.items.len());
                let items = &mut self.items[i..end];
                egui::Frame::new().stroke(egui::Stroke::new(1.0, Color32::from_gray(52))).corner_radius(8.0).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for it in items {
                        tool_row(ui, it);
                    }
                });
                ui.add_space(6.0);
                i = end;
                continue;
            }
            match &mut self.items[i] {
                Item::User { text, checkpoint } => {
                    ui.add_space(4.0);
                    let r = egui::Frame::new().fill(Color32::from_gray(40)).stroke(egui::Stroke::new(1.0, Color32::from_gray(58))).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(text.as_str());
                    });
                    if let Some(cp) = checkpoint {
                        let hovered = ui.rect_contains_pointer(r.response.rect);
                        if hovered && !busy {
                            let at = egui::Rect::from_min_size(r.response.rect.right_top() + egui::vec2(-28.0, 4.0), egui::vec2(24.0, 22.0));
                            let b = ui.put(at, egui::Button::image(icon(Lucide::RotateCcw, 13.0, Color32::from_gray(200))).fill(Color32::from_gray(52)));
                            if b.on_hover_text("Restore checkpoint: put the project back to how it was before this message").clicked() {
                                act = Some(ChatAction::Restore(cp.clone()));
                            }
                        }
                    }
                    ui.add_space(6.0);
                }
                Item::Assistant(t) => {
                    markdown(ui, t);
                    ui.add_space(6.0);
                }
                Item::Ask { name, args, reply } => {
                    egui::Frame::new().fill(Color32::from_gray(36)).stroke(egui::Stroke::new(1.0, ui.visuals().warn_fg_color)).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(format!("Run {}?", tool_title(name))).strong());
                        ui.label(RichText::new(args.as_str()).monospace().size(11.0).weak());
                        match reply {
                            Some(_) => {
                                ui.horizontal(|ui| {
                                    let yes = ui.add(egui::Button::new(RichText::new("Allow").color(Color32::WHITE)).fill(ACCENT)).clicked();
                                    let no = ui.button("Deny").clicked();
                                    if yes || no {
                                        if let Some(r) = reply.take() {
                                            let _ = r.send(yes);
                                        }
                                    }
                                });
                            }
                            None => {
                                ui.weak("answered");
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
                Item::Review { checkpoint, edits, done } => {
                    egui::Frame::new().fill(Color32::from_gray(34)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let n = *edits;
                            ui.label(RichText::new(format!("{n} change{}", if n == 1 { "" } else { "s" })).color(Color32::from_gray(200)));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match done {
                                None => {
                                    if ui.add(egui::Button::image_and_text(icon(Lucide::Check, 13.0, Color32::WHITE), "Keep").fill(Color32::from_rgb(62, 120, 70))).clicked() {
                                        *done = Some(true);
                                    }
                                    let undo = ui.add_enabled(!busy && checkpoint.is_some(), egui::Button::image_and_text(icon(Lucide::Undo2, 13.0, Color32::from_gray(220)), "Undo all"));
                                    if undo.on_hover_text("Put the project back to how it was before this request").clicked() {
                                        if let Some(cp) = checkpoint {
                                            act = Some(ChatAction::Restore(cp.clone()));
                                        }
                                        *done = Some(false);
                                    }
                                }
                                Some(true) => {
                                    ui.label(RichText::new("kept").color(GREEN).size(11.5));
                                }
                                Some(false) => {
                                    ui.label(RichText::new("undone").color(RED).size(11.5));
                                }
                            });
                        });
                    });
                    ui.add_space(6.0);
                }
                Item::Note(n) => {
                    ui.label(RichText::new(n.as_str()).size(11.5).weak().italics());
                    ui.add_space(4.0);
                }
                Item::Error(e) => {
                    egui::Frame::new().fill(Color32::from_rgb(60, 32, 30)).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            ui.add(icon(Lucide::CircleX, 14.0, RED));
                            ui.label(RichText::new(e.as_str()).color(Color32::from_rgb(245, 180, 170)));
                        });
                    });
                    ui.add_space(6.0);
                }
                Item::Tool { .. } => {}
            }
            i += 1;
        }
        if busy && !matches!(self.items.last(), Some(Item::Tool { state: None, .. })) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Thinking…");
            });
        }
        if let Some(ChatAction::Restore(_)) = act {
            self.items.push(Item::Note("Restored the project to before that message.".into()));
        }
        act
    }

    fn not_ready(&self) -> Option<String> {
        if self.conns.active == "claude" {
            if self.conns.claude.api_key().is_none() {
                return Some("Add your Anthropic API key (or set ANTHROPIC_API_KEY).".into());
            }
        } else {
            match self.conns.openai.iter().find(|o| o.name == self.conns.active) {
                Some(o) if o.base_url.trim().is_empty() || o.model.trim().is_empty() => return Some(format!("Set the base URL and model of \"{}\".", o.name)),
                None => return Some("Pick an AI connection.".into()),
                _ => {}
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------- worker

/// A tool's result: text, plus PNGs the AI can look at.
struct ToolOut {
    text: String,
    images: Vec<Vec<u8>>,
    error: bool,
}

/// Where a tool name the AI sees leads.
enum Route {
    Editor(String),
    Image,
    Mcp(usize, String),
}

struct Worker {
    tx: mpsc::Sender<Ev>,
    stop: Arc<AtomicBool>,
    editor: Option<(PathBuf, osl_mcp::Server)>,
    mcp: Vec<(McpConn, Option<McpClient>, Option<String>)>,
    history: History,
    tool_seq: usize,
    agent: ureq::Agent,
    /// Claude's API address (`ANTHROPIC_BASE_URL` overrides it, e.g. for a proxy).
    claude_base: String,
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

fn short(v: &Value, n: usize) -> String {
    let s = v.to_string();
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s
    }
}

impl Worker {
    fn new(tx: mpsc::Sender<Ev>, stop: Arc<AtomicBool>) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(600))).build().into();
        let claude_base = std::env::var("ANTHROPIC_BASE_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| "https://api.anthropic.com".into());
        Worker { tx, stop, editor: None, mcp: vec![], history: (String::new(), vec![]), tool_seq: 0, agent, claude_base: claude_base.trim_end_matches('/').to_string() }
    }

    fn emit(&self, e: Ev) {
        let _ = self.tx.send(e);
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        for cmd in rx {
            match cmd {
                Cmd::Load(h) => self.history = h,
                Cmd::Send { text, ctx, conns } => {
                    if let Err(e) = self.turn(&text, &ctx, &conns) {
                        self.emit(Ev::Error(e));
                    }
                    self.emit(Ev::Done(self.history.clone()));
                }
            }
        }
    }

    /// Keep the editor tools on the open file and the MCP servers in line with the settings.
    fn prepare(&mut self, ctx: &Context, conns: &Connections) {
        if self.editor.as_ref().map(|(p, _)| p != &ctx.file).unwrap_or(true) {
            self.editor = Some((ctx.file.clone(), osl_mcp::Server::new(Some(ctx.file.clone()))));
        }
        let wanted: Vec<McpConn> = conns.mcp.iter().filter(|m| m.enabled && !m.command.trim().is_empty()).cloned().collect();
        let have: Vec<McpConn> = self.mcp.iter().map(|m| m.0.clone()).collect();
        if wanted != have {
            self.mcp = wanted.into_iter().map(|m| (m, None, None)).collect();
        }
        for (conf, client, err) in &mut self.mcp {
            if client.is_none() && err.is_none() {
                match McpClient::start(conf.command.trim(), &conf.arg_list()) {
                    Ok(c) => *client = Some(c),
                    Err(e) => {
                        let _ = self.tx.send(Ev::Note(format!("MCP server \"{}\" unavailable: {e}", conf.name)));
                        *err = Some(e);
                    }
                }
            }
        }
    }

    /// All tools as (name the AI sees, description, JSON schema, route).
    fn tools(&self, conns: &Connections) -> Vec<(String, String, Value, Route)> {
        let mut out = vec![];
        if let Some(list) = osl_mcp::Server::tools().as_array() {
            for t in list {
                let name = t["name"].as_str().unwrap_or_default().to_string();
                if HIDDEN_TOOLS.contains(&name.as_str()) {
                    continue;
                }
                out.push((name.clone(), t["description"].as_str().unwrap_or_default().to_string(), t["inputSchema"].clone(), Route::Editor(name)));
            }
        }
        if conns.elevenlabs && crate::gen_icon::api_key().is_some() {
            out.push((
                "generate_image".into(),
                "Generate a picture with ElevenLabs (an AI image model) from a description and place it on a new \"icon\" layer of a sprite, centred and sized to `size` (fraction of the sprite, default 0.8). Good for icons, items and props; takes up to a minute and uses the user's ElevenLabs credits, so only use it when asked for a generated image or when hand-building would clearly fall short.".into(),
                json!({"type": "object", "properties": {
                    "prompt": {"type": "string", "description": "what to draw"},
                    "style": {"type": "string", "enum": crate::gen_icon::style_names()},
                    "sprite": {"type": "string", "description": "sprite id (default: the user's current sprite)"},
                    "size": {"type": "number"}
                }, "required": ["prompt"]}),
                Route::Image,
            ));
        }
        for (i, (conf, client, _)) in self.mcp.iter().enumerate() {
            let Some(c) = client else { continue };
            for t in &c.tools {
                let orig = t["name"].as_str().unwrap_or_default().to_string();
                let mut name = format!("{}__{}", sanitize(&conf.name), sanitize(&orig));
                name.truncate(64);
                let mut schema = t.get("inputSchema").cloned().unwrap_or(json!({"type": "object"}));
                if schema.get("type").is_none() {
                    schema["type"] = json!("object");
                }
                let desc = format!("[{}] {}", conf.name, t["description"].as_str().unwrap_or_default());
                out.push((name, desc, schema, Route::Mcp(i, orig)));
            }
        }
        out
    }

    fn run_tool(&mut self, route: &Route, name: &str, args: &Value, ctx: &Context) -> ToolOut {
        match route {
            Route::Editor(tool) => self.editor_call(tool, args),
            Route::Image => self.generate_image(args, ctx),
            Route::Mcp(i, orig) => {
                let confirm = self.mcp.get(*i).map(|m| m.0.confirm).unwrap_or(true);
                if confirm {
                    let (rtx, rrx) = mpsc::channel();
                    self.emit(Ev::Ask { name: name.to_string(), args: short(args, 400), reply: rtx });
                    let allowed = loop {
                        if self.stop.load(Ordering::Relaxed) {
                            break false;
                        }
                        match rrx.recv_timeout(Duration::from_millis(200)) {
                            Ok(a) => break a,
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(_) => break false,
                        }
                    };
                    if !allowed {
                        return ToolOut { text: "The user denied this tool call.".into(), images: vec![], error: true };
                    }
                }
                match self.mcp.get_mut(*i).and_then(|m| m.1.as_mut()) {
                    Some(c) => match c.call(orig, args) {
                        Ok(r) => mcp_content(&r),
                        Err(e) => ToolOut { text: e, images: vec![], error: true },
                    },
                    None => ToolOut { text: "that server isn't running".into(), images: vec![], error: true },
                }
            }
        }
    }

    fn editor_call(&mut self, tool: &str, args: &Value) -> ToolOut {
        let Some((_, srv)) = self.editor.as_mut() else { return ToolOut { text: "no project open".into(), images: vec![], error: true } };
        let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        match srv.handle(&msg).and_then(|r| r.get("result").cloned()) {
            Some(r) => mcp_content(&r),
            None => ToolOut { text: "no result".into(), images: vec![], error: true },
        }
    }

    fn generate_image(&mut self, args: &Value, ctx: &Context) -> ToolOut {
        let err = |t: String| ToolOut { text: t, images: vec![], error: true };
        let Some(key) = crate::gen_icon::api_key() else { return err("no ElevenLabs key".into()) };
        let prompt = args["prompt"].as_str().unwrap_or_default();
        let style = args["style"].as_str().unwrap_or("game icon");
        let Some(sid) = args["sprite"].as_str().map(str::to_string).or(ctx.sprite.clone()) else { return err("no sprite to place it in".into()) };
        let png = match crate::gen_icon::generate_for_chat(&key, prompt, style, &ctx.assets) {
            Ok(p) => p,
            Err(e) => return err(e),
        };
        let layer = self.editor_call("add_layer", &json!({"sprite": sid, "name": "icon"}));
        let lid = serde_json::from_str::<Value>(&layer.text).ok().and_then(|v| v["id"].as_str().map(str::to_string));
        let Some(lid) = lid else { return err(format!("couldn't add a layer: {}", layer.text)) };
        let dims = self.editor.as_ref().and_then(|(_, s)| s.project.sprite(&sid).ok().map(|s| (s.width as f32, s.height as f32)));
        let bytes = std::fs::read(&png).unwrap_or_default();
        let (iw, ih) = image::load_from_memory(&bytes).map(|i| (i.width() as f32, i.height() as f32)).unwrap_or((1.0, 1.0));
        let (sw, sh) = dims.unwrap_or((256.0, 256.0));
        let k = args["size"].as_f64().unwrap_or(0.8).clamp(0.05, 2.0) as f32 * sw.min(sh) / iw.max(ih);
        let r = self.editor_call("import_image", &json!({"target": lid, "path": png.to_string_lossy(), "x": sw / 2.0, "y": sh / 2.0, "width": iw * k, "height": ih * k, "clean": true}));
        if r.error {
            return r;
        }
        ToolOut { text: format!("placed the generated image on layer {lid} of {sid} ({}); item: {}", png.display(), r.text), images: vec![bytes], error: false }
    }

    /// One user message: loop AI ↔ tools until the AI answers in words.
    fn turn(&mut self, text: &str, ctx: &Context, conns: &Connections) -> Result<(), String> {
        self.prepare(ctx, conns);
        let tools = self.tools(conns);
        let provider = conns.active.clone();
        if self.history.0 != provider {
            // a different AI: start its own conversation
            self.history = (provider.clone(), vec![]);
        }
        let start_len = self.history.1.len();
        let content = format!("{text}\n\n<editor_state>\n{}\n</editor_state>", ctx.summary);
        let r = if provider == "claude" { self.claude_loop(&content, &tools, ctx, conns) } else { self.openai_loop(&content, &tools, ctx, conns) };
        if r.is_err() {
            // keep the conversation well-formed for the next message
            self.history.1.truncate(start_len);
        }
        r
    }

    fn post(&self, url: &str, headers: &[(&str, String)], body: &Value) -> Result<Value, String> {
        let mut wait = 2.0f32;
        for attempt in 0..4 {
            let mut req = self.agent.post(url);
            for (k, v) in headers {
                req = req.header(*k, v);
            }
            let mut r = req.send_json(body).map_err(|e| format!("network error: {e}"))?;
            let status = r.status().as_u16();
            let retry_after = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<f32>().ok());
            let v: Value = r.body_mut().with_config().limit(64 << 20).read_json().unwrap_or(Value::Null);
            if status == 200 {
                return Ok(v);
            }
            let retryable = matches!(status, 408 | 409 | 429 | 500 | 502 | 503 | 504 | 529);
            if retryable && attempt < 3 && !self.stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs_f32(retry_after.unwrap_or(wait).min(30.0)));
                wait *= 2.0;
                continue;
            }
            let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("").to_string();
            let hint = match status {
                401 => "the API key was rejected",
                403 => "this key isn't allowed to do that",
                404 => "not found (check the model name / base URL)",
                429 => "rate limited",
                _ => "request failed",
            };
            return Err(if msg.is_empty() { format!("{hint} ({status})") } else { format!("{hint} ({status}): {msg}") });
        }
        Err("gave up after retries".into())
    }

    fn claude_loop(&mut self, content: &str, tools: &[(String, String, Value, Route)], ctx: &Context, conns: &Connections) -> Result<(), String> {
        let c = &conns.claude;
        let key = c.api_key().ok_or("no Anthropic API key")?;
        let defs: Vec<Value> = tools.iter().map(|(n, d, s, _)| json!({"name": n, "description": d, "input_schema": s})).collect();
        // Haiku has no server-side refusal fallback
        let fallbacks = !c.model.starts_with("claude-haiku");
        let mut headers = vec![("x-api-key", key), ("anthropic-version", "2026-10-21".to_string())];
        if fallbacks {
            headers.push(("anthropic-beta", "server-side-fallback-2026-07-01".to_string()));
        }
        self.history.1.push(json!({"role": "user", "content": content}));
        for _ in 0..MAX_STEPS {
            if self.stop.load(Ordering::Relaxed) {
                return Err("stopped".into());
            }
            let mut body = json!({
                "model": c.model,
                "max_tokens": 16000,
                "system": SYSTEM,
                "tools": defs,
                "messages": self.history.1,
                "output_config": {"effort": c.effort},
                "cache_control": {"type": "ephemeral"},
            });
            if fallbacks {
                body["fallbacks"] = json!("default");
            }
            let resp = self.post(&format!("{}/v1/messages", self.claude_base), &headers, &body)?;
            let stop = resp["stop_reason"].as_str().unwrap_or("").to_string();
            if stop == "refusal" {
                let why = resp.pointer("/stop_details/explanation").and_then(|v| v.as_str()).unwrap_or("");
                return Err(format!("Claude declined this request. {why}"));
            }
            let blocks = resp["content"].as_array().cloned().unwrap_or_default();
            for b in &blocks {
                if b["type"].as_str() == Some("text") {
                    let t = b["text"].as_str().unwrap_or_default().trim();
                    if !t.is_empty() {
                        self.emit(Ev::Text(t.to_string()));
                    }
                }
            }
            if stop == "max_tokens" {
                // a cut-off turn may hold half-written tool calls: don't run them, and leave it
                // out of the conversation (pairs of tool calls and results must stay complete)
                self.history.1.pop();
                return Err("the reply hit its length limit; try asking for less at once".into());
            }
            // echo the whole turn back unchanged (thinking blocks included)
            self.history.1.push(json!({"role": "assistant", "content": blocks}));
            if stop != "tool_use" {
                return Ok(());
            }
            let mut results = vec![];
            for b in blocks.iter().filter(|b| b["type"].as_str() == Some("tool_use")) {
                let (id, name) = (b["id"].as_str().unwrap_or_default().to_string(), b["name"].as_str().unwrap_or_default().to_string());
                let input = b["input"].clone();
                let out = self.dispatch(&name, &input, tools, ctx);
                let mut content = vec![json!({"type": "text", "text": if out.text.is_empty() { "ok".to_string() } else { out.text.clone() }})];
                for png in out.images.iter().take(1) {
                    content.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(png)}}));
                }
                results.push(json!({"type": "tool_result", "tool_use_id": id, "content": content, "is_error": out.error}));
            }
            self.history.1.push(json!({"role": "user", "content": results}));
        }
        self.emit(Ev::Note(format!("stopped after {MAX_STEPS} steps")));
        Ok(())
    }

    fn openai_loop(&mut self, content: &str, tools: &[(String, String, Value, Route)], ctx: &Context, conns: &Connections) -> Result<(), String> {
        let o = conns.openai.iter().find(|o| o.name == conns.active).ok_or("unknown connection")?.clone();
        let url = format!("{}/chat/completions", o.base_url.trim().trim_end_matches('/'));
        let mut headers = vec![];
        if let Some(k) = o.api_key() {
            headers.push(("Authorization", format!("Bearer {k}")));
        }
        let defs: Vec<Value> = tools.iter().map(|(n, d, s, _)| json!({"type": "function", "function": {"name": n, "description": d, "parameters": s}})).collect();
        self.history.1.push(json!({"role": "user", "content": content}));
        for _ in 0..MAX_STEPS {
            if self.stop.load(Ordering::Relaxed) {
                return Err("stopped".into());
            }
            let mut msgs = vec![json!({"role": "system", "content": SYSTEM})];
            msgs.extend(self.history.1.iter().cloned());
            let body = json!({"model": o.model.trim(), "messages": msgs, "tools": defs, "tool_choice": "auto"});
            let resp = self.post(&url, &headers, &body)?;
            let msg = resp.pointer("/choices/0/message").cloned().ok_or_else(|| format!("unexpected reply: {}", short(&resp, 300)))?;
            self.history.1.push(msg.clone());
            if let Some(t) = msg["content"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                self.emit(Ev::Text(t.to_string()));
            }
            let calls = msg["tool_calls"].as_array().cloned().unwrap_or_default();
            if calls.is_empty() {
                return Ok(());
            }
            let mut images = vec![];
            for call in calls {
                let id = call["id"].as_str().unwrap_or_default().to_string();
                let name = call.pointer("/function/name").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                let raw = call.pointer("/function/arguments").and_then(|v| v.as_str()).unwrap_or("{}");
                let out = match serde_json::from_str::<Value>(if raw.trim().is_empty() { "{}" } else { raw }) {
                    Ok(args) => self.dispatch(&name, &args, tools, ctx),
                    Err(e) => ToolOut { text: format!("invalid JSON arguments: {e}"), images: vec![], error: true },
                };
                let text = if out.error { format!("Error: {}", out.text) } else if out.text.is_empty() { "ok".into() } else { out.text.clone() };
                self.history.1.push(json!({"role": "tool", "tool_call_id": id, "content": text}));
                if o.vision {
                    images.extend(out.images.into_iter().take(1).map(|png| (name.clone(), png)));
                }
            }
            if !images.is_empty() {
                let mut parts = vec![json!({"type": "text", "text": "Images from the tool calls above:"})];
                for (n, png) in images {
                    parts.push(json!({"type": "text", "text": n}));
                    parts.push(json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))}}));
                }
                self.history.1.push(json!({"role": "user", "content": parts}));
            }
        }
        self.emit(Ev::Note(format!("stopped after {MAX_STEPS} steps")));
        Ok(())
    }

    /// Run one tool the AI asked for, showing it in the chat.
    fn dispatch(&mut self, name: &str, args: &Value, tools: &[(String, String, Value, Route)], ctx: &Context) -> ToolOut {
        self.tool_seq += 1;
        let id = self.tool_seq;
        self.emit(Ev::Tool { id, name: name.to_string(), args: short(args, 600) });
        let out = match tools.iter().find(|t| t.0 == name) {
            Some((_, _, _, route)) => self.run_tool(route, name, args, ctx),
            None => ToolOut { text: format!("unknown tool '{name}'"), images: vec![], error: true },
        };
        let summary: String = out.text.chars().take(600).collect();
        self.emit(Ev::ToolDone { id, ok: !out.error, text: summary, image: out.images.first().cloned() });
        out
    }
}

/// An MCP `tools/call` result as text + PNGs.
fn mcp_content(r: &Value) -> ToolOut {
    let mut text = vec![];
    let mut images = vec![];
    for c in r["content"].as_array().into_iter().flatten() {
        match c["type"].as_str() {
            Some("text") => text.push(c["text"].as_str().unwrap_or_default().to_string()),
            Some("image") if c["mimeType"].as_str() == Some("image/png") => {
                if let Ok(b) = base64::engine::general_purpose::STANDARD.decode(c["data"].as_str().unwrap_or_default()) {
                    images.push(b);
                }
            }
            _ => {}
        }
    }
    ToolOut { text: text.join("\n"), images, error: r["isError"].as_bool().unwrap_or(false) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_tools_run_in_process_and_return_renders() {
        let dir = std::env::temp_dir().join(format!("osl_chat_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.osl");
        let (tx, _rx) = mpsc::channel();
        let mut w = Worker::new(tx, Arc::new(AtomicBool::new(false)));
        let ctx = Context { file: file.clone(), assets: dir.join("assets"), sprite: None, summary: String::new() };
        w.prepare(&ctx, &Connections::default());
        let sid = w.editor_call("add_sprite", &json!({"name": "gem", "width": 64, "height": 64}));
        assert!(!sid.error, "{}", sid.text);
        let sid = serde_json::from_str::<Value>(&sid.text).unwrap()["id"].as_str().unwrap().to_string();
        let r = w.editor_call("apply_recipe", &json!({"sprite": sid, "recipe": "potion"}));
        assert!(!r.error, "{}", r.text);
        let shot = w.editor_call("render", &json!({"sprite": sid}));
        assert!(!shot.images.is_empty(), "render returns a PNG");
        // the edits are on disk for the editor to pick up
        assert!(osl_core::load(&file).unwrap().sprites.iter().any(|s| s.id == sid));
        // hidden tools stay hidden, external names are safe
        let names: Vec<String> = w.tools(&Connections::default()).into_iter().map(|t| t.0).collect();
        assert!(names.contains(&"add_shape".to_string()) && !names.contains(&"open_project".to_string()));
        assert_eq!(sanitize("my server/x"), "my_server_x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A scripted HTTP server: answers each request with the next reply, records the requests.
    fn fake_api(replies: Vec<Value>) -> (String, std::thread::JoinHandle<Vec<(String, Value)>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let mut seen = vec![];
            for reply in replies {
                let (mut s, _) = l.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut head = String::new();
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                seen.push((head, serde_json::from_slice(&body).unwrap()));
                let out = reply.to_string();
                write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len()).unwrap();
            }
            seen
        });
        (url, h)
    }

    fn test_worker(tag: &str) -> (Worker, Context, mpsc::Receiver<Ev>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("osl_chat_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.osl");
        let _ = std::fs::remove_file(&file);
        let (tx, rx) = mpsc::channel();
        let w = Worker::new(tx, Arc::new(AtomicBool::new(false)));
        let ctx = Context { file, assets: dir.join("assets"), sprite: None, summary: "no sprite selected".into() };
        (w, ctx, rx, dir)
    }

    #[test]
    fn claude_turn_runs_tools_and_echoes_the_assistant_turn() {
        let (url, server) = fake_api(vec![
            json!({"id": "m1", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "stop_reason": "tool_use", "content": [
                {"type": "thinking", "thinking": "", "signature": "sig"},
                {"type": "text", "text": "Adding a sprite."},
                {"type": "tool_use", "id": "toolu_1", "name": "add_sprite", "input": {"name": "coin", "width": 32, "height": 32}}
            ]}),
            json!({"id": "m2", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "stop_reason": "end_turn", "content": [{"type": "text", "text": "Done."}]}),
        ]);
        let (mut w, ctx, rx, dir) = test_worker("claude");
        w.claude_base = url;
        let mut conns = Connections::default();
        conns.claude.key = "test-key".into();
        w.turn("make a coin", &ctx, &conns).unwrap();
        let reqs = server.join().unwrap();
        let (head, first) = &reqs[0];
        let head = head.to_ascii_lowercase();
        assert!(head.contains("x-api-key: test-key") && head.contains("anthropic-version: 2026-10-21") && head.contains("anthropic-beta: server-side-fallback-2026-07-01"));
        assert_eq!(first["model"], "claude-opus-5-5");
        assert_eq!(first["output_config"]["effort"], "medium");
        assert_eq!(first["fallbacks"], "default");
        assert!(first["tools"].as_array().unwrap().iter().any(|t| t["name"] == "add_sprite" && t["input_schema"]["type"] == "object"));
        assert!(first["messages"][0]["content"].as_str().unwrap().contains("<editor_state>"));
        // second request: the whole assistant turn (thinking block included) then the result
        let msgs = reqs[1].1["messages"].as_array().unwrap();
        assert_eq!(msgs[1]["content"][0]["type"], "thinking");
        assert_eq!(msgs[2]["content"][0]["type"], "tool_result");
        assert_eq!(msgs[2]["content"][0]["tool_use_id"], "toolu_1");
        assert!(osl_core::load(&ctx.file).unwrap().sprites.iter().any(|s| s.name == "coin"));
        let evs: Vec<Ev> = rx.try_iter().collect();
        assert!(evs.iter().any(|e| matches!(e, Ev::Text(t) if t == "Done.")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn openai_compatible_turn_runs_tools() {
        let (url, server) = fake_api(vec![
            json!({"choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call_1", "type": "function", "function": {"name": "add_sprite", "arguments": "{\"name\":\"orb\",\"width\":16,\"height\":16}"}}
            ]}}]}),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "Made an orb."}}]}),
        ]);
        let (mut w, ctx, _rx, dir) = test_worker("openai");
        let mut conns = Connections::default();
        conns.openai.push(crate::connections::OpenAiConn { name: "local".into(), base_url: format!("{url}/v1"), key: String::new(), model: "m".into(), vision: false });
        conns.active = "local".into();
        w.turn("make an orb", &ctx, &conns).unwrap();
        let reqs = server.join().unwrap();
        assert!(reqs[0].0.starts_with("POST /v1/chat/completions"));
        assert_eq!(reqs[0].1["messages"][0]["role"], "system");
        let msgs = reqs[1].1["messages"].as_array().unwrap();
        assert_eq!(msgs.last().unwrap()["role"], "tool");
        assert_eq!(msgs.last().unwrap()["tool_call_id"], "call_1");
        assert!(osl_core::load(&ctx.file).unwrap().sprites.iter().any(|s| s.name == "orb"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
