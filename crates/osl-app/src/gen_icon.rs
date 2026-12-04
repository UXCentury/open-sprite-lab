//! "Generate icon with ElevenLabs": a prompt window (opened from the canvas right-click menu)
//! that asks ElevenLabs' image API for an icon and hands the saved PNG back to the editor,
//! which places it on a new layer of the current sprite.
//!
//! API (https://elevenlabs.io/docs/api-reference/flows/image/create): `POST /v1/flows/image`
//! with `xi-api-key` starts a generation and returns its id; `GET /v1/flows/image/{id}` reports
//! `pending | generating | completed | failed`, and when completed a signed `content_url` to
//! download. It needs a plan with Image & Video and a key with that permission.
//!
//! The API key comes from `ELEVENLABS_API_KEY`, or is typed into the window and (if "remember"
//! is ticked) kept in a private file in the user's config folder, never in the project.

use eframe::egui::{self, Color32, RichText};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const API: &str = "https://api.elevenlabs.io/v1/flows/image";

/// (model id, label). The first one can render a transparent background, which suits icons.
const MODELS: &[(&str, &str)] = &[
    ("gpt-image-2.5-sunburst", "GPT Image 2.5 (transparent background)"),
    ("gemini-3.1-flash-image", "Gemini 3.1 Flash Image"),
    ("gemini-2.5-flash-image", "Gemini 2.5 Flash Image"),
];

/// (label, text appended to the prompt)
const STYLES: &[(&str, &str)] = &[
    ("game icon", "Game item icon: one object, centered, filling most of the square, clear readable silhouette, hand-painted stylized game art, soft form lighting with a rim light, clean dark outline, no text, no frame, plain empty background."),
    ("flat icon", "Flat vector-style icon: one object, centered, bold simple shapes, limited palette, clean outline, no text, no frame, plain empty background."),
    ("pixel art", "Pixel art game icon, 32x32 look scaled up, one object, centered, crisp pixels, limited palette, dark outline, no text, plain empty background."),
    ("as typed", ""),
];

enum Msg {
    Status(String),
    Done(Result<PathBuf, String>),
}

struct Job {
    rx: mpsc::Receiver<Msg>,
    started: Instant,
    status: String,
}

pub struct GenIcon {
    pub open: bool,
    prompt: String,
    style: usize,
    model: usize,
    key: String,
    key_from_env: bool,
    remember: bool,
    job: Option<Job>,
    error: Option<String>,
    /// The window was showing last frame (the prompt gets focus once, when it opens).
    was_open: bool,
}

impl Default for GenIcon {
    fn default() -> Self {
        let env = std::env::var("ELEVENLABS_API_KEY").ok().filter(|k| !k.trim().is_empty());
        let saved = key_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        GenIcon {
            open: false,
            prompt: String::new(),
            style: 0,
            model: 0,
            key_from_env: env.is_some(),
            remember: saved.is_some(),
            key: env.or(saved).unwrap_or_default(),
            job: None,
            error: None,
            was_open: false,
        }
    }
}

impl GenIcon {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Draw the window (when open) and poll the running job. Returns the PNG of a finished
    /// generation once, for the editor to place. `out_dir` is where generated files are kept.
    pub fn show(&mut self, ctx: &egui::Context, out_dir: &Path) -> Option<PathBuf> {
        let mut result = None;
        if let Some(job) = &mut self.job {
            loop {
                match job.rx.try_recv() {
                    Ok(Msg::Status(s)) => job.status = s,
                    Ok(Msg::Done(r)) => {
                        self.job = None;
                        match r {
                            Ok(p) => {
                                result = Some(p);
                                self.open = false;
                            }
                            Err(e) => self.error = Some(e),
                        }
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(250));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.job = None;
                        self.error = Some("the generation stopped unexpectedly".into());
                        break;
                    }
                }
            }
        }
        if !self.open {
            self.was_open = false;
            return result;
        }
        let just_opened = !self.was_open;
        self.was_open = true;
        let mut open = true;
        egui::Window::new("Generate icon with ElevenLabs")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
            let busy = self.job.is_some();
            ui.add_enabled_ui(!busy, |ui| {
                ui.label("Describe the icon");
                let r = ui.add(egui::TextEdit::multiline(&mut self.prompt).hint_text("e.g. a glowing blue mana potion with a cork").desired_rows(3).desired_width(f32::INFINITY));
                if just_opened && !busy {
                    r.request_focus();
                }
                egui::Grid::new("gen_icon_opts").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("style");
                    egui::ComboBox::from_id_salt("gen_style").width(240.0).selected_text(STYLES[self.style].0).show_ui(ui, |ui| {
                        for (i, (name, _)) in STYLES.iter().enumerate() {
                            ui.selectable_value(&mut self.style, i, *name);
                        }
                    });
                    ui.end_row();
                    ui.label("model");
                    egui::ComboBox::from_id_salt("gen_model").width(240.0).selected_text(MODELS[self.model].1).show_ui(ui, |ui| {
                        for (i, (_, label)) in MODELS.iter().enumerate() {
                            ui.selectable_value(&mut self.model, i, *label);
                        }
                    });
                    ui.end_row();
                    ui.label("API key");
                    if self.key_from_env {
                        ui.weak("from ELEVENLABS_API_KEY");
                    } else {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.key).password(true).desired_width(170.0).hint_text("xi-api-key"));
                            ui.checkbox(&mut self.remember, "remember").on_hover_text("Keep the key in a private file in your config folder (not in the project)");
                        });
                    }
                    ui.end_row();
                });
            });
            ui.add_space(6.0);
            if let Some(line) = self.job.as_ref().map(|j| format!("{} · {}s", j.status, j.started.elapsed().as_secs())) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(line);
                    if ui.button("Cancel").clicked() {
                        self.job = None;
                    }
                });
            } else {
                if let Some(e) = &self.error {
                    ui.label(RichText::new(e).color(Color32::from_rgb(235, 110, 95)));
                }
                let ready = !self.prompt.trim().is_empty() && !self.key.trim().is_empty();
                ui.horizontal(|ui| {
                    if ui.add_enabled(ready, egui::Button::new("Generate")).clicked() {
                        self.start(out_dir);
                    }
                    ui.weak("uses ElevenLabs credits");
                });
            }
        });
        if !open {
            self.open = false;
        }
        result
    }

    fn start(&mut self, out_dir: &Path) {
        self.error = None;
        let key = self.key.trim().to_string();
        if !self.key_from_env {
            save_key(if self.remember { Some(&key) } else { None });
        }
        let style = STYLES[self.style].1;
        let prompt = if style.is_empty() { self.prompt.trim().to_string() } else { format!("{} {style}", self.prompt.trim()) };
        let model = MODELS[self.model].0.to_string();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let out = out_dir.join(format!("icon_{}_{stamp}.png", slug(&self.prompt)));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = generate(&key, &model, &prompt, &out, &tx);
            let _ = tx.send(Msg::Done(r));
        });
        self.job = Some(Job { rx, started: Instant::now(), status: "sending".into() });
    }
}

/// The ElevenLabs key: `ELEVENLABS_API_KEY`, else the one remembered by the window.
pub fn api_key() -> Option<String> {
    std::env::var("ELEVENLABS_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| key_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
}

/// Style names the chat's image tool accepts.
pub fn style_names() -> Vec<&'static str> {
    STYLES.iter().map(|s| s.0).collect()
}

/// Generate an image for the chat: blocking (seconds to a minute), saved under `out_dir`.
pub fn generate_for_chat(key: &str, prompt: &str, style: &str, out_dir: &Path) -> Result<PathBuf, String> {
    let extra = STYLES.iter().find(|s| s.0 == style).map(|s| s.1).unwrap_or(STYLES[0].1);
    let full = if extra.is_empty() { prompt.trim().to_string() } else { format!("{} {extra}", prompt.trim()) };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let out = out_dir.join(format!("icon_{}_{stamp}.png", slug(prompt)));
    let (tx, _rx) = mpsc::channel();
    generate(key, MODELS[0].0, &full, &out, &tx)
}

/// First few words of the prompt, for the file name.
fn slug(s: &str) -> String {
    let w: Vec<String> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(4).map(|w| w.to_lowercase()).collect();
    if w.is_empty() {
        "icon".into()
    } else {
        w.join("_")
    }
}

/// The request body for a model (only fields that model accepts; unknown ones are rejected).
fn request_body(model: &str, prompt: &str) -> Value {
    let mut b = json!({"model_id": model, "prompt": prompt, "aspect_ratio": "1:1"});
    if model.starts_with("gpt-image-2.5") || model.starts_with("gpt-image-2.6") {
        b["background"] = json!("transparent");
        b["resolution"] = json!("1K");
        b["quality"] = json!("high");
    } else if model == "gemini-3.1-flash-image" {
        b["resolution"] = json!("1K");
    }
    b
}

/// A readable message for an API error response.
fn api_error(status: u16, v: &Value) -> String {
    let detail = v.get("detail");
    let msg = detail
        .and_then(|d| d.get("message").and_then(|m| m.as_str()).map(str::to_string))
        .or_else(|| detail.and_then(|d| d.as_array()).and_then(|a| a.first()).and_then(|e| e.get("msg")).and_then(|m| m.as_str()).map(str::to_string))
        .or_else(|| detail.and_then(|d| d.as_str()).map(str::to_string))
        .unwrap_or_default();
    let code = detail.and_then(|d| d.get("code")).and_then(|c| c.as_str()).unwrap_or("");
    let hint = match (status, code) {
        (_, "insufficient_credits") => "not enough ElevenLabs credits",
        (401, _) => "ElevenLabs didn't accept the API key",
        (402, _) => "image generation needs an ElevenLabs plan with Image & Video (Pro or above)",
        (403, _) => "this API key lacks the Image & Video permission",
        (429, _) => "ElevenLabs is rate limiting: try again in a moment",
        _ => "ElevenLabs returned an error",
    };
    if msg.is_empty() {
        format!("{hint} ({status})")
    } else {
        format!("{hint} ({status}): {msg}")
    }
}

fn generate(key: &str, model: &str, prompt: &str, out: &Path, tx: &mpsc::Sender<Msg>) -> Result<PathBuf, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(60))).build().into();
    let net = |e: ureq::Error| format!("couldn't reach ElevenLabs: {e}");
    let mut r = agent.post(API).header("xi-api-key", key).send_json(request_body(model, prompt)).map_err(net)?;
    let status = r.status().as_u16();
    let v: Value = r.body_mut().read_json().unwrap_or(Value::Null);
    if status != 200 {
        return Err(api_error(status, &v));
    }
    let id = v.get("id").and_then(|s| s.as_str()).ok_or("ElevenLabs sent no generation id")?.to_string();

    // poll: no faster than every 2 s, backing off on slow generations
    let started = Instant::now();
    let mut wait = 2.0f32;
    let url = loop {
        std::thread::sleep(Duration::from_secs_f32(wait));
        wait = (wait * 1.3).min(8.0);
        if started.elapsed() > Duration::from_secs(300) {
            return Err("gave up after 5 minutes without a result".into());
        }
        let mut r = agent.get(format!("{API}/{id}")).header("xi-api-key", key).call().map_err(net)?;
        let status = r.status().as_u16();
        let v: Value = r.body_mut().read_json().unwrap_or(Value::Null);
        if status == 429 {
            wait = (wait * 2.0).min(30.0);
            continue;
        }
        if status != 200 {
            return Err(api_error(status, &v));
        }
        match v.get("status").and_then(|s| s.as_str()).unwrap_or("") {
            "completed" => break v.get("content_url").and_then(|u| u.as_str()).ok_or("the finished generation had no download link")?.to_string(),
            "failed" => {
                let why = v.get("error_message").and_then(|m| m.as_str()).or(v.get("failure_reason").and_then(|m| m.as_str())).unwrap_or("unknown reason");
                return Err(format!("generation failed: {why}"));
            }
            "generating" => {
                let _ = tx.send(Msg::Status("generating".into()));
            }
            _ => {
                let _ = tx.send(Msg::Status("waiting in queue".into()));
            }
        }
    };

    let _ = tx.send(Msg::Status("downloading".into()));
    // the signed link carries its own access: no key on this request
    let mut r = agent.get(&url).call().map_err(net)?;
    if r.status().as_u16() != 200 {
        return Err(format!("download failed ({})", r.status().as_u16()));
    }
    let bytes = r.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(net)?;
    let img = image::load_from_memory(&bytes).map_err(|e| format!("couldn't read the image: {e}"))?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    img.to_rgba8().save_with_format(out, image::ImageFormat::Png).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out.to_path_buf())
}

/// `<config>/openspritelab/elevenlabs_key`
fn key_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("openspritelab").join("elevenlabs_key"))
}

fn save_key(key: Option<&str>) {
    let Some(p) = key_file() else { return };
    let Some(key) = key else {
        let _ = std::fs::remove_file(&p);
        return;
    };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p) {
            let _ = f.write_all(key.as_bytes());
        }
    }
    #[cfg(not(unix))]
    let _ = std::fs::write(&p, key);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_only_carry_fields_the_model_accepts() {
        let b = request_body("gpt-image-2.5-sunburst", "potion");
        assert_eq!(b["background"], "transparent");
        let g = request_body("gemini-2.5-flash-image", "potion");
        assert!(g.get("background").is_none() && g.get("resolution").is_none());
        assert_eq!(g["aspect_ratio"], "1:1");
    }

    #[test]
    fn errors_read_well() {
        let v = json!({"detail": {"type": "payment_required", "code": "insufficient_credits", "message": "Not enough credits"}});
        assert!(api_error(402, &v).starts_with("not enough ElevenLabs credits"));
        assert!(api_error(401, &Value::Null).contains("API key"));
        assert_eq!(slug("A glowing, blue mana potion!"), "a_glowing_blue_mana");
    }
}
