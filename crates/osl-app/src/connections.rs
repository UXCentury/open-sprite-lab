//! Connections for the chat: which AI answers (Claude, or any OpenAI-compatible endpoint such
//! as OpenAI, OpenRouter, Ollama or LM Studio) and which tools it can use besides the editor's
//! own (ElevenLabs image generation, external MCP servers).
//!
//! Kept in `<config>/openspritelab/connections.json`, readable only by the user (it can hold
//! API keys), never in a project file. Keys left empty fall back to `ANTHROPIC_API_KEY` /
//! `OPENAI_API_KEY`.

use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc;

pub const CLAUDE_MODELS: &[&str] = &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-2"];
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh"];

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClaudeConn {
    pub key: String,
    pub model: String,
    pub effort: String,
}

impl Default for ClaudeConn {
    fn default() -> Self {
        ClaudeConn { key: String::new(), model: CLAUDE_MODELS[0].into(), effort: "medium".into() }
    }
}

impl ClaudeConn {
    pub fn api_key(&self) -> Option<String> {
        Some(self.key.trim().to_string()).filter(|k| !k.is_empty()).or_else(|| std::env::var("ANTHROPIC_API_KEY").ok().filter(|k| !k.trim().is_empty()))
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct OpenAiConn {
    pub name: String,
    /// e.g. https://api.openai.com/v1 (the chat goes to `<base>/chat/completions`)
    pub base_url: String,
    pub key: String,
    pub model: String,
    /// The model can look at images (renders are shown to it).
    pub vision: bool,
}

impl OpenAiConn {
    pub fn api_key(&self) -> Option<String> {
        if !self.key.trim().is_empty() {
            return Some(self.key.trim().to_string());
        }
        // only the real OpenAI endpoint falls back to OPENAI_API_KEY
        if self.base_url.contains("api.openai.com") {
            return std::env::var("OPENAI_API_KEY").ok().filter(|k| !k.trim().is_empty());
        }
        None
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct McpConn {
    pub name: String,
    pub command: String,
    /// Arguments, one per line.
    pub args: String,
    pub enabled: bool,
    /// Ask before every call of this server's tools.
    pub confirm: bool,
}

impl McpConn {
    pub fn arg_list(&self) -> Vec<String> {
        self.args.lines().map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect()
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Connections {
    /// "claude", or the name of an OpenAI-compatible connection
    pub active: String,
    pub claude: ClaudeConn,
    pub openai: Vec<OpenAiConn>,
    /// Let the chat generate images with ElevenLabs (key from the icon window / env).
    pub elevenlabs: bool,
    pub mcp: Vec<McpConn>,
}

impl Default for Connections {
    fn default() -> Self {
        Connections { active: "claude".into(), claude: Default::default(), openai: vec![], elevenlabs: true, mcp: vec![] }
    }
}

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("openspritelab").join("connections.json"))
}

impl Connections {
    pub fn load() -> Self {
        file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = file().ok_or("no config folder")?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p).map_err(|e| e.to_string())?;
            f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        }
        #[cfg(not(unix))]
        std::fs::write(&p, text).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Display names of the AI connections, in menu order.
    pub fn ai_names(&self) -> Vec<String> {
        let mut v = vec!["claude".to_string()];
        v.extend(self.openai.iter().map(|o| o.name.clone()));
        v
    }

    pub fn ai_label(&self, name: &str) -> String {
        if name == "claude" {
            format!("Claude · {}", self.claude.model)
        } else {
            self.openai.iter().find(|o| o.name == name).map(|o| format!("{} · {}", o.name, o.model)).unwrap_or_else(|| name.to_string())
        }
    }
}

/// (name, base url, needs a key, default vision)
const OPENAI_PRESETS: &[(&str, &str, bool, bool)] = &[
    ("OpenAI", "https://api.openai.com/v1", true, true),
    ("OpenRouter", "https://openrouter.ai/api/v1", true, true),
    ("Ollama (local)", "http://localhost:11434/v1", false, false),
    ("LM Studio (local)", "http://localhost:1234/v1", false, false),
];

/// The Connections window.
#[derive(Default)]
pub struct ConnectionsWindow {
    pub open: bool,
    draft: Option<Connections>,
    /// MCP server test results: index → message
    tests: Vec<(usize, mpsc::Receiver<Result<usize, String>>)>,
    test_text: std::collections::HashMap<usize, (bool, String)>,
    saved_note: Option<String>,
}

impl ConnectionsWindow {
    /// Returns the new settings when the user saved them.
    pub fn show(&mut self, ctx: &egui::Context, current: &Connections) -> Option<Connections> {
        if !self.open {
            self.draft = None;
            return None;
        }
        self.tests.retain(|(i, rx)| match rx.try_recv() {
            Ok(r) => {
                self.test_text.insert(*i, match r {
                    Ok(n) => (true, format!("connected · {n} tools")),
                    Err(e) => (false, e),
                });
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        if !self.tests.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        let mut d = self.draft.take().unwrap_or_else(|| current.clone());
        let mut saved = None;
        let mut open = true;
        egui::Window::new("Connections").open(&mut open).default_width(520.0).default_height(560.0).vscroll(true).show(ctx, |ui| {
            ui.weak("What the chat runs on and which tools it may use. Keys are stored in a private file in your config folder, never in projects.");
            ui.add_space(6.0);

            ui.heading("Claude (Anthropic)");
            egui::Grid::new("claude_conn").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("API key");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut d.claude.key).password(true).desired_width(240.0).hint_text("sk-ant-…"));
                    if d.claude.key.trim().is_empty() && std::env::var("ANTHROPIC_API_KEY").is_ok() {
                        ui.weak("using ANTHROPIC_API_KEY");
                    }
                });
                ui.end_row();
                ui.label("model");
                egui::ComboBox::from_id_salt("claude_model").selected_text(d.claude.model.as_str()).show_ui(ui, |ui| {
                    for m in CLAUDE_MODELS {
                        ui.selectable_value(&mut d.claude.model, m.to_string(), *m);
                    }
                });
                ui.end_row();
                ui.label("effort");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("claude_effort").selected_text(d.claude.effort.as_str()).show_ui(ui, |ui| {
                        for e in EFFORTS {
                            ui.selectable_value(&mut d.claude.effort, e.to_string(), *e);
                        }
                    });
                    ui.weak("higher = more careful, slower, more tokens");
                });
                ui.end_row();
            });

            ui.separator();
            ui.heading("OpenAI-compatible");
            ui.weak("OpenAI, OpenRouter, or a local model server. The model must support tool calling.");
            let mut remove = None;
            for (i, o) in d.openai.iter_mut().enumerate() {
                ui.push_id(("oa", i), |ui| {
                    ui.group(|ui| {
                        egui::Grid::new("oa_grid").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                            ui.label("name");
                            ui.horizontal(|ui| {
                                ui.text_edit_singleline(&mut o.name);
                                if ui.small_button("remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                            ui.end_row();
                            ui.label("base URL");
                            ui.add(egui::TextEdit::singleline(&mut o.base_url).desired_width(300.0));
                            ui.end_row();
                            ui.label("API key");
                            ui.add(egui::TextEdit::singleline(&mut o.key).password(true).desired_width(240.0).hint_text("none for local servers"));
                            ui.end_row();
                            ui.label("model");
                            ui.add(egui::TextEdit::singleline(&mut o.model).desired_width(240.0).hint_text("model name as the server knows it"));
                            ui.end_row();
                            ui.label("");
                            ui.checkbox(&mut o.vision, "can see images (send renders)");
                            ui.end_row();
                        });
                    });
                });
            }
            if let Some(i) = remove {
                d.openai.remove(i);
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("add:");
                for (name, url, _, vision) in OPENAI_PRESETS {
                    if ui.button(*name).clicked() {
                        let mut n = name.to_string();
                        let mut k = 2;
                        while d.openai.iter().any(|o| o.name == n) {
                            n = format!("{name} {k}");
                            k += 1;
                        }
                        d.openai.push(OpenAiConn { name: n, base_url: url.to_string(), key: String::new(), model: String::new(), vision: *vision });
                    }
                }
            });

            ui.separator();
            ui.heading("ElevenLabs images");
            ui.checkbox(&mut d.elevenlabs, "let the chat generate images and icons");
            match crate::gen_icon::api_key() {
                Some(_) => ui.weak("key found"),
                None => ui.colored_label(ui.visuals().warn_fg_color, "no key yet: set ELEVENLABS_API_KEY, or enter it once in right-click → Generate icon (tick remember)"),
            };

            ui.separator();
            ui.heading("MCP servers");
            ui.weak("Other tools the chat can use: a command that runs an MCP server over stdio (e.g. npx -y <package>).");
            let mut remove = None;
            for (i, m) in d.mcp.iter_mut().enumerate() {
                ui.push_id(("mcp", i), |ui| {
                    ui.group(|ui| {
                        egui::Grid::new("mcp_grid").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                            ui.label("name");
                            ui.horizontal(|ui| {
                                ui.text_edit_singleline(&mut m.name);
                                ui.checkbox(&mut m.enabled, "on");
                                if ui.small_button("remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                            ui.end_row();
                            ui.label("command");
                            ui.add(egui::TextEdit::singleline(&mut m.command).desired_width(300.0).hint_text("npx"));
                            ui.end_row();
                            ui.label("arguments");
                            ui.add(egui::TextEdit::multiline(&mut m.args).desired_rows(2).desired_width(300.0).hint_text("one per line"));
                            ui.end_row();
                            ui.label("");
                            ui.checkbox(&mut m.confirm, "ask me before each call");
                            ui.end_row();
                            ui.label("");
                            ui.horizontal(|ui| {
                                let testing = self.tests.iter().any(|(t, _)| *t == i);
                                if ui.add_enabled(!testing && !m.command.trim().is_empty(), egui::Button::new("Test")).clicked() {
                                    let (tx, rx) = mpsc::channel();
                                    let (cmd, args) = (m.command.trim().to_string(), m.arg_list());
                                    std::thread::spawn(move || {
                                        let _ = tx.send(crate::mcp_client::McpClient::start(&cmd, &args).map(|c| c.tools.len()));
                                    });
                                    self.tests.push((i, rx));
                                    self.test_text.remove(&i);
                                }
                                if testing {
                                    ui.spinner();
                                } else if let Some((ok, t)) = self.test_text.get(&i) {
                                    ui.label(RichText::new(t).color(if *ok { Color32::from_rgb(120, 200, 120) } else { Color32::from_rgb(235, 110, 95) }));
                                }
                            });
                            ui.end_row();
                        });
                    });
                });
            }
            if let Some(i) = remove {
                d.mcp.remove(i);
                // results are kept by row: drop them (and tests still running) so none lands on the wrong server
                self.test_text.clear();
                self.tests.clear();
            }
            if ui.button("Add MCP server").clicked() {
                d.mcp.push(McpConn { name: format!("server{}", d.mcp.len() + 1), enabled: true, confirm: true, ..Default::default() });
            }

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    if !d.ai_names().contains(&d.active) {
                        d.active = "claude".into();
                    }
                    match d.save() {
                        Ok(()) => {
                            saved = Some(d.clone());
                            self.saved_note = Some("saved".into());
                        }
                        Err(e) => self.saved_note = Some(format!("couldn't save: {e}")),
                    }
                }
                if let Some(n) = &self.saved_note {
                    ui.weak(n);
                }
            });
        });
        if !open {
            self.open = false;
            self.saved_note = None;
        } else {
            self.draft = Some(d);
        }
        saved
    }
}
