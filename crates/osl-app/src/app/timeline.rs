//! Animation tools: the Timeline panel (frames of `<base>_NN` sprites with thumbnails, holds,
//! playback, add / duplicate / delete / drag-to-reorder), onion skin and light table under the
//! canvas, and File › Export animation (GIF / APNG).
//!
//! A child module of `app`, so `app.rs` only carries a few hooks: the panel, [`EditorApp::anim_tick`],
//! [`EditorApp::draw_underlays`] and the export menu entry.

use super::*;
use osl_core::anim::{self, LoopMode};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

const BEFORE_TINT: [f32; 3] = [235.0, 50.0, 50.0];
const AFTER_TINT: [f32; 3] = [40.0, 185.0, 80.0];
const THUMB: f32 = 46.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tint {
    Before,
    After,
    Plain,
}

/// A deferred edit from the frame strip, run after the strip has drawn.
type FrameAction = Box<dyn FnOnce(&mut EditorApp)>;

/// A faint copy of a sprite drawn under the canvas (onion skin / light table).
struct Ghost {
    hash: u64,
    scale: u32,
    tex: egui::TextureHandle,
}

struct GhostJob {
    hash: u64,
    scale: u32,
    rx: Receiver<tiny_skia::Pixmap>,
}

pub struct AnimState {
    playing: bool,
    /// Index into the playback sequence and when it started.
    step: usize,
    step_start: f64,
    pub onion: bool,
    pub onion_before: u32,
    pub onion_after: u32,
    pub onion_opacity: f32,
    /// Sprites pinned under the canvas as a faint reference (light table).
    pub light_table: Vec<String>,
    pub light_opacity: f32,
    thumbs: HashMap<String, (u64, egui::TextureHandle)>,
    ghosts: HashMap<(String, Tint), Ghost>,
    jobs: HashMap<(String, Tint), GhostJob>,
    /// Content hashes of sprites, valid for `hash_rev`.
    hashes: HashMap<String, u64>,
    hash_rev: u64,
    /// Frame being dragged in the strip (index).
    drag_from: Option<usize>,
}

impl Default for AnimState {
    fn default() -> Self {
        AnimState {
            playing: false,
            step: 0,
            step_start: 0.0,
            onion: true,
            onion_before: 1,
            onion_after: 1,
            onion_opacity: 0.35,
            light_table: vec![],
            light_opacity: 0.3,
            thumbs: HashMap::new(),
            ghosts: HashMap::new(),
            jobs: HashMap::new(),
            hashes: HashMap::new(),
            hash_rev: 0,
            drag_from: None,
        }
    }
}

fn content_hash(s: &Sprite) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_vec(s).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Mix the art toward a tint colour (premultiplied pixels), keeping its shape and some shading.
fn tint_pixmap(pm: &mut tiny_skia::Pixmap, tint: Tint) {
    let t = match tint {
        Tint::Before => BEFORE_TINT,
        Tint::After => AFTER_TINT,
        Tint::Plain => return,
    };
    let k = 0.7;
    for px in pm.data_mut().chunks_exact_mut(4) {
        let a = px[3] as f32 / 255.0;
        for c in 0..3 {
            px[c] = (px[c] as f32 * (1.0 - k) + t[c] * a * k).round().min(px[3] as f32) as u8;
        }
    }
}

impl EditorApp {
    /// Content hash of a sprite, cached per revision. While playing or dragging the old
    /// hashes are kept: nothing a ghost shows changes then, and hashing every frame is waste.
    fn sprite_hash(&mut self, id: &str, ui: &Ui) -> Option<u64> {
        let busy = self.anim.playing || ui.input(|i| i.pointer.any_down());
        if self.anim.hash_rev != self.rev && !busy {
            self.anim.hashes.clear();
            self.anim.hash_rev = self.rev;
        }
        if let Some(h) = self.anim.hashes.get(id) {
            return Some(*h);
        }
        let h = content_hash(self.project.sprite(id).ok()?);
        self.anim.hashes.insert(id.to_string(), h);
        Some(h)
    }

    // ------------------------------------------------------------ playback

    /// Advance playback (call once per UI frame).
    pub(super) fn anim_tick(&mut self, ui: &Ui) {
        if !self.anim.playing {
            return;
        }
        let Some((base, ids, cur)) = self.sprite.as_deref().and_then(|s| anim::frame_of(&self.project, s)) else {
            self.anim.playing = false;
            return;
        };
        let seq = anim::sequence(&self.project, &base);
        let now = ui.input(|i| i.time);
        if self.anim.step >= seq.len() || seq[self.anim.step].frame != cur {
            // started, or the user picked another frame: continue from there
            self.anim.step = seq.iter().position(|s| s.frame == cur).unwrap_or(0);
            self.anim.step_start = now;
        }
        let st = seq[self.anim.step];
        if now - self.anim.step_start >= st.ms / 1000.0 {
            let mut next = self.anim.step + 1;
            if next >= seq.len() {
                if anim::settings(&self.project, &base).mode == LoopMode::Once {
                    self.anim.playing = false;
                    return;
                }
                next = 0;
            }
            self.anim.step = next;
            // keep time exact (no drift) unless we fell far behind
            self.anim.step_start = if now - self.anim.step_start > 0.5 { now } else { self.anim.step_start + st.ms / 1000.0 };
            self.show_frame(&ids[seq[next].frame]);
        }
        let wait = (seq[self.anim.step].ms / 1000.0 - (now - self.anim.step_start)).max(0.0);
        ui.ctx().request_repaint_after(Duration::from_secs_f64(wait));
    }

    fn show_frame(&mut self, id: &str) {
        if self.sprite.as_deref() == Some(id) {
            return;
        }
        self.sprite = Some(id.to_string());
        self.layer = None;
        self.selected = None;
        self.fix_selection();
        self.rev += 1;
    }

    fn toggle_play(&mut self) {
        self.anim.playing = !self.anim.playing;
        // restart from the current frame
        self.anim.step = usize::MAX;
    }

    /// Play button + fps for the Sprites panel (shown when the sprite is an animation frame).
    pub(super) fn play_controls(&mut self, ui: &mut Ui) {
        let Some((base, _, _)) = self.sprite.as_deref().and_then(|s| anim::frame_of(&self.project, s)) else { return };
        ui.horizontal(|ui| {
            let b = if self.anim.playing { icon_text_button(Lucide::Pause, "stop") } else { icon_text_button(Lucide::Play, "play") };
            if ui.add(b).on_hover_text(format!("preview the {base}_NN frames (Timeline panel for more)")).clicked() {
                self.toggle_play();
            }
            self.fps_control(ui, &base);
        });
    }

    fn fps_control(&mut self, ui: &mut Ui, base: &str) {
        let mut st = anim::settings(&self.project, base);
        let r = ui.add(egui::DragValue::new(&mut st.fps).range(1.0..=60.0).speed(0.2).max_decimals(1).suffix(" fps"));
        if r.changed() {
            self.begin_edit();
            self.project.animations.insert(base.to_string(), st);
            self.changed();
        }
    }

    // ------------------------------------------------------------ edits

    /// Run a frame edit as one undo step; select `select` (or keep the selection) afterwards.
    fn frame_edit(&mut self, f: impl FnOnce(&mut Project) -> Result<Option<String>, String>) {
        self.history.checkpoint(&self.project);
        match f(&mut self.project) {
            Ok(sel) => {
                if let Some(id) = sel {
                    self.sprite = Some(id);
                    self.layer = None;
                    self.selected = None;
                }
                self.fix_selection();
                self.changed();
            }
            Err(e) => {
                self.history.undo(&mut self.project);
                self.status = e;
            }
        }
    }

    // ------------------------------------------------------------ the panel

    pub(super) fn timeline_panel(&mut self, ui: &mut Ui) {
        let cur = self.sprite.clone();
        let frame = cur.as_deref().and_then(|s| anim::frame_of(&self.project, s));
        let anims = anim::animations(&self.project);
        ui.horizontal_wrapped(|ui| {
            let label = frame.as_ref().map(|f| f.0.clone()).unwrap_or_else(|| "—".into());
            egui::ComboBox::from_id_salt("osl_anim_pick").selected_text(label).width(110.0).show_ui(ui, |ui| {
                for (b, ids) in &anims {
                    let on = frame.as_ref().is_some_and(|f| &f.0 == b);
                    if ui.selectable_label(on, format!("{b}  ({})", ids.len())).clicked() && !on {
                        if let Some(id) = ids.first() {
                            self.show_frame(&id.clone());
                        }
                    }
                }
                if anims.is_empty() {
                    ui.weak("no sprites named <name>_01, _02…");
                }
            });
            let Some((base, ids, idx)) = frame.clone() else {
                if let Some(sid) = cur.clone() {
                    if ui.add(icon_text_button(Lucide::Clapperboard, "Animate this sprite")).on_hover_text("rename it <name>_01: the first frame of a new animation").clicked() {
                        self.frame_edit(|p| anim::start_animation(p, &sid).map(|_| None));
                    }
                }
                return;
            };
            ui.separator();
            let n = ids.len();
            if small_icon_button(ui, Lucide::StepBack, "previous frame").clicked() {
                self.anim.playing = false;
                self.show_frame(&ids[(idx + n - 1) % n]);
            }
            let (icon, tip) = if self.anim.playing { (Lucide::Pause, "pause") } else { (Lucide::Play, "play") };
            if ui.add(egui::Button::image(ico(icon, 16.0, Some(ACCENT))).min_size(Vec2::new(28.0, 22.0))).on_hover_text(tip).clicked() {
                self.toggle_play();
            }
            if small_icon_button(ui, Lucide::StepForward, "next frame").clicked() {
                self.anim.playing = false;
                self.show_frame(&ids[(idx + 1) % n]);
            }
            self.fps_control(ui, &base);
            let mut st = anim::settings(&self.project, &base);
            let before = st.mode;
            egui::ComboBox::from_id_salt("osl_anim_loop").selected_text(st.mode.label()).width(84.0).show_ui(ui, |ui| {
                for m in LoopMode::ALL {
                    ui.selectable_value(&mut st.mode, m, m.label());
                }
            });
            if st.mode != before {
                self.begin_edit();
                self.project.animations.insert(base.clone(), st.clone());
                self.changed();
            }
            let total: f64 = anim::sequence(&self.project, &base).iter().map(|s| s.ms).sum();
            ui.weak(format!("{n} frames · {:.2} s", total / 1000.0));
            ui.separator();
            ui.checkbox(&mut self.anim.onion, "Onion skin").on_hover_text("previous frames in red, next frames in green, under the canvas");
            ui.add_enabled_ui(self.anim.onion, |ui| {
                ui.add(egui::DragValue::new(&mut self.anim.onion_before).range(0..=5).prefix("◀ ")).on_hover_text("frames before");
                ui.add(egui::DragValue::new(&mut self.anim.onion_after).range(0..=5).prefix("▶ ")).on_hover_text("frames after");
                ui.add(egui::Slider::new(&mut self.anim.onion_opacity, 0.05..=1.0).show_value(false).text("opacity")).on_hover_text("onion skin opacity");
            });
        });
        ui.horizontal(|ui| self.light_table_controls(ui));
        ui.separator();
        let Some((base, ids, idx)) = frame else {
            ui.weak("Animations are sprites named <name>_01, <name>_02, … Pick one above, or turn this sprite into frame 1.");
            return;
        };
        self.frame_strip(ui, &base, &ids, idx);
    }

    fn light_table_controls(&mut self, ui: &mut Ui) {
        ui.add(ico(Lucide::Lamp, 14.0, None));
        let label = match self.anim.light_table.len() {
            0 => "Light table: off".to_string(),
            n => format!("Light table: {n} pinned"),
        };
        let cur = self.sprite.clone();
        let sticky = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new(label).config(sticky).ui(ui, |ui| {
            ui.weak("Pin sprites as a faint reference under the canvas");
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for s in &self.project.sprites {
                    let mut on = self.anim.light_table.contains(&s.id);
                    if ui.checkbox(&mut on, &s.name).changed() {
                        if on {
                            self.anim.light_table.push(s.id.clone());
                        } else {
                            self.anim.light_table.retain(|x| x != &s.id);
                        }
                    }
                }
            });
            if !self.anim.light_table.is_empty() && ui.button("Unpin all").clicked() {
                self.anim.light_table.clear();
            }
        });
        if let Some(c) = cur {
            let pinned = self.anim.light_table.contains(&c);
            let (icon, tip) = if pinned { (Lucide::PinOff, "unpin this sprite from the light table") } else { (Lucide::Pin, "pin this sprite to the light table (stays visible on other sprites)") };
            if small_icon_button(ui, icon, tip).clicked() {
                if pinned {
                    self.anim.light_table.retain(|x| x != &c);
                } else {
                    self.anim.light_table.push(c);
                }
            }
        }
        ui.add_enabled(!self.anim.light_table.is_empty(), egui::Slider::new(&mut self.anim.light_opacity, 0.05..=1.0).show_value(false).text("opacity"));
    }

    fn thumb(&mut self, ui: &Ui, id: &str, budget: &mut u32) -> Option<egui::TextureId> {
        let hash = self.sprite_hash(id, ui)?;
        match self.anim.thumbs.get(id) {
            Some((h, t)) if *h == hash || *budget == 0 => return Some(t.id()),
            None if *budget == 0 => {
                ui.ctx().request_repaint();
                return None;
            }
            _ => {}
        }
        *budget -= 1;
        let s = self.project.sprite(id).ok()?;
        let sc = (THUMB * ui.ctx().pixels_per_point() / s.width.max(s.height) as f32).min(4.0);
        let pm = render::render_sprite(s, sc);
        let tex = to_texture(ui, &format!("osl_thumb_{id}"), &pm);
        let tid = tex.id();
        self.anim.thumbs.insert(id.to_string(), (hash, tex));
        ui.ctx().request_repaint();
        Some(tid)
    }

    fn frame_strip(&mut self, ui: &mut Ui, base: &str, ids: &[String], idx: usize) {
        let mut budget = 2; // thumbnails rendered per UI frame
        let mut cells: Vec<Rect> = vec![];
        let mut action: Option<FrameAction> = None;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        egui::ScrollArea::horizontal().id_salt("osl_frames").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, id) in ids.iter().enumerate() {
                    let Ok((hold, name)) = self.project.sprite(id).map(|s| (anim::hold(s), s.name.clone())) else { continue };
                    let w = 58.0 + (hold.min(12) - 1) as f32 * 18.0;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, THUMB + 24.0), Sense::click_and_drag());
                    cells.push(rect);
                    let tex = self.thumb(ui, id, &mut budget);
                    let p = ui.painter();
                    let sel = i == idx;
                    p.rect_filled(rect, 4.0, if sel { ACCENT.linear_multiply(0.25) } else { ui.visuals().extreme_bg_color });
                    let thumb = Rect::from_min_size(rect.min + Vec2::new(6.0, 4.0), Vec2::splat(THUMB));
                    p.rect_filled(thumb, 2.0, Color32::from_gray(210));
                    if let (Some(t), Ok(s)) = (tex, self.project.sprite(id)) {
                        let k = THUMB / s.width.max(s.height) as f32;
                        let r = Rect::from_center_size(thumb.center(), Vec2::new(s.width as f32 * k, s.height as f32 * k));
                        p.image(t, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    if hold > 1 {
                        // the held time: a bar through the extra cells, like a timeline exposure line
                        let y = thumb.center().y;
                        p.line_segment([Pos2::new(thumb.max.x + 4.0, y), Pos2::new(rect.max.x - 6.0, y)], Stroke::new(3.0, ACCENT.linear_multiply(0.7)));
                        p.text(Pos2::new(rect.max.x - 6.0, thumb.min.y), egui::Align2::RIGHT_TOP, format!("×{hold}"), egui::FontId::proportional(11.0), Color32::from_gray(200));
                    }
                    let num = anim::split_frame_name(&name).map(|(_, n, _)| n).unwrap_or(i as u32 + 1);
                    p.text(Pos2::new(thumb.min.x, rect.max.y - 3.0), egui::Align2::LEFT_BOTTOM, format!("{num:02}"), egui::FontId::monospace(12.0), if sel { ACCENT } else { Color32::from_gray(190) });
                    p.rect_stroke(rect, 4.0, Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { ACCENT } else { Color32::from_gray(70) }), egui::StrokeKind::Inside);
                    let resp = resp.on_hover_text(format!("{name}  ·  hold {hold}\nclick: show · drag: reorder · right-click: more"));
                    if resp.clicked() {
                        let id = id.clone();
                        action = Some(Box::new(move |a: &mut EditorApp| {
                            a.anim.playing = false;
                            a.show_frame(&id);
                        }));
                    }
                    if resp.drag_started() {
                        self.anim.drag_from = Some(i);
                    }
                    let id2 = id.clone();
                    let b = base.to_string();
                    resp.context_menu(|ui| {
                        if ui.add(icon_text_button(Lucide::CopyPlus, "Duplicate")).clicked() {
                            let (b, id) = (b.clone(), id2.clone());
                            action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::insert_frame(p, &b, i + 1, Some(&id), None).map(Some))));
                        }
                        if ui.add(icon_text_button(Lucide::Plus, "Insert blank after")).clicked() {
                            let b = b.clone();
                            action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::insert_frame(p, &b, i + 1, None, None).map(Some))));
                        }
                        ui.separator();
                        for (label, d) in [("Hold longer  (+1)", 1i32), ("Hold shorter  (−1)", -1)] {
                            if ui.add_enabled(d > 0 || hold > 1, egui::Button::new(label)).clicked() {
                                let id = id2.clone();
                                action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::set_hold(p, &id, (hold as i32 + d).max(1) as u32).map(|_| None))));
                            }
                        }
                        let pinned = self.anim.light_table.contains(&id2);
                        if ui.button(if pinned { "Unpin from light table" } else { "Pin to light table" }).clicked() {
                            let id = id2.clone();
                            action = Some(Box::new(move |a: &mut EditorApp| {
                                if pinned {
                                    a.anim.light_table.retain(|x| x != &id);
                                } else {
                                    a.anim.light_table.push(id);
                                }
                            }));
                        }
                        ui.separator();
                        if ui.add_enabled(ids.len() > 1, icon_text_button(Lucide::Trash, "Delete frame")).clicked() {
                            let id = id2.clone();
                            let next = ids.get(if i + 1 < ids.len() { i + 1 } else { i.saturating_sub(1) }).cloned();
                            action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::delete_frame(p, &id).map(|_| next))));
                        }
                    });
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    if small_icon_button(ui, Lucide::Plus, "new blank frame after this one").clicked() {
                        let b = base.to_string();
                        action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::insert_frame(p, &b, idx + 1, None, None).map(Some))));
                    }
                    if small_icon_button(ui, Lucide::CopyPlus, "duplicate this frame (draw the next pose on the copy)").clicked() {
                        let (b, id) = (base.to_string(), ids[idx].clone());
                        action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::insert_frame(p, &b, idx + 1, Some(&id), None).map(Some))));
                    }
                    if ui.add_enabled(ids.len() > 1, egui::Button::image(ico(Lucide::Trash, 14.0, None)).min_size(Vec2::new(22.0, 20.0))).on_hover_text("delete this frame").clicked() {
                        let id = ids[idx].clone();
                        let next = ids.get(if idx + 1 < ids.len() { idx + 1 } else { idx.saturating_sub(1) }).cloned();
                        action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::delete_frame(p, &id).map(|_| next))));
                    }
                });
                ui.vertical(|ui| {
                    let mut hold = self.project.sprite(&ids[idx]).map(anim::hold).unwrap_or(1);
                    ui.weak("hold");
                    if ui.add(egui::DragValue::new(&mut hold).range(1..=99).speed(0.1)).on_hover_text("timeline frames this drawing stays on screen").changed() {
                        self.begin_edit();
                        let _ = anim::set_hold(&mut self.project, &ids[idx], hold);
                        self.changed();
                    }
                });
            });
        });
        // drag to reorder: insertion marker while dragging, move on release
        if let (Some(from), Some(pos)) = (self.anim.drag_from, pointer) {
            let to = cells.iter().position(|r| pos.x < r.center().x).unwrap_or(cells.len());
            if let Some(x) = cells.get(to).map(|r| r.min.x - 2.0).or(cells.last().map(|r| r.max.x + 2.0)) {
                if let Some(r) = cells.first() {
                    ui.painter().line_segment([Pos2::new(x, r.min.y), Pos2::new(x, r.max.y)], Stroke::new(3.0, ACCENT));
                }
            }
            if released {
                self.anim.drag_from = None;
                let to = if to > from { to - 1 } else { to };
                if to != from {
                    let b = base.to_string();
                    let id = ids[from].clone();
                    action = Some(Box::new(move |a: &mut EditorApp| a.frame_edit(|p| anim::move_frame(p, &b, from, to).map(|_| Some(id)))));
                }
            }
        }
        if !ui.input(|i| i.pointer.any_down()) && !released {
            self.anim.drag_from = None;
        }
        if let Some(f) = action {
            f(self);
        }
    }

    // ------------------------------------------------------------ onion skin / light table

    /// Draw the light table and onion skin under the sprite (CPU and GPU canvas alike: the
    /// ghosts are egui textures painted before the art).
    pub(super) fn draw_underlays(&mut self, ui: &Ui, painter: &egui::Painter, sprite: &Sprite, view: &crate::view::View) {
        let mut want: Vec<(String, Tint, f32)> = vec![];
        for id in &self.anim.light_table {
            if id != &sprite.id && self.project.sprite(id).is_ok() {
                want.push((id.clone(), Tint::Plain, self.anim.light_opacity));
            }
        }
        if self.anim.onion && !self.anim.playing {
            if let Some((_, ids, i)) = anim::frame_of(&self.project, &sprite.id) {
                let (nb, na) = (self.anim.onion_before as usize, self.anim.onion_after as usize);
                // farthest first, so the nearest frames lie on top
                for d in (1..=nb).rev().filter(|d| *d <= i) {
                    want.push((ids[i - d].clone(), Tint::Before, self.anim.onion_opacity * (1.0 - (d - 1) as f32 / nb as f32 * 0.6)));
                }
                for d in (1..=na).rev().filter(|d| i + d < ids.len()) {
                    want.push((ids[i + d].clone(), Tint::After, self.anim.onion_opacity * (1.0 - (d - 1) as f32 / na as f32 * 0.6)));
                }
            }
        }
        // drop textures nobody shows any more
        self.anim.ghosts.retain(|k, _| want.iter().any(|(id, t, _)| &k.0 == id && k.1 == *t));
        self.anim.jobs.retain(|k, _| want.iter().any(|(id, t, _)| &k.0 == id && k.1 == *t));
        if want.is_empty() {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let zoom = view.zoom;
        for (id, tint, opacity) in want {
            let Some(hash) = self.sprite_hash(&id, ui) else { continue };
            let Ok(s) = self.project.sprite(&id) else { continue };
            // half-octave steps, capped: ghosts are faint, a little softness is fine
            let max_dim = s.width.max(s.height) as f32;
            let scale = 2f32.powf(((zoom * ppp).log2() * 2.0).ceil() / 2.0).min(3.0).min(2048.0 / max_dim).max(0.05);
            let sbits = (scale * 100.0) as u32;
            let key = (id.clone(), tint);
            if let Some(job) = self.anim.jobs.get(&key) {
                if let Ok(pm) = job.rx.try_recv() {
                    let (hash, scale) = (job.hash, job.scale);
                    self.anim.jobs.remove(&key);
                    let tex = to_texture(ui, &format!("osl_ghost_{id}"), &pm);
                    self.anim.ghosts.insert(key.clone(), Ghost { hash, scale, tex });
                } else {
                    ui.ctx().request_repaint_after(Duration::from_millis(30));
                }
            }
            let fresh = self.anim.ghosts.get(&key).is_some_and(|g| g.hash == hash && g.scale == sbits);
            let queued = self.anim.jobs.get(&key).is_some_and(|j| j.hash == hash && j.scale == sbits);
            if !fresh && !queued && self.anim.jobs.len() < 4 {
                let (tx, rx) = channel();
                let sc = s.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let mut pm = render::render_sprite(&sc, scale);
                    tint_pixmap(&mut pm, tint);
                    let _ = tx.send(pm);
                    ctx.request_repaint();
                });
                self.anim.jobs.insert(key.clone(), GhostJob { hash, scale: sbits, rx });
            }
            if let Some(g) = self.anim.ghosts.get(&key) {
                // other sizes are centred on the canvas, turned and flipped with the view
                let gv = crate::view::View { size: Vec2::new(s.width as f32, s.height as f32), ..*view };
                gv.image_tinted(painter, g.tex.id(), Color32::from_white_alpha((opacity.clamp(0.0, 1.0) * 255.0) as u8));
            }
        }
    }

    // ------------------------------------------------------------ export

    /// File › Export animation…: the current sprite's animation as GIF or APNG.
    pub(super) fn export_animation_dialog(&mut self) {
        let Some((base, ids, _)) = self.sprite.as_deref().and_then(|s| anim::frame_of(&self.project, s)) else {
            self.status = "select a frame of an animation (<name>_01, <name>_02, …) to export it".into();
            return;
        };
        let Some(p) = rfd::FileDialog::new().add_filter("Animated GIF", &["gif"]).add_filter("Animated PNG (APNG)", &["png", "apng"]).set_file_name(format!("{base}.gif")).save_file() else { return };
        let p = if p.extension().is_none() { p.with_extension("gif") } else { p };
        self.status = match anim::export_file(&self.project, &base, &p, &Default::default()) {
            Ok(n) => format!("animation → {} ({} drawings, {n} frames)", p.display(), ids.len()),
            Err(e) => e,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_keeps_alpha_and_premultiplication() {
        let mut pm = tiny_skia::Pixmap::new(2, 1).unwrap();
        pm.data_mut().copy_from_slice(&[255, 255, 255, 255, 40, 40, 40, 128]);
        tint_pixmap(&mut pm, Tint::Before);
        let d = pm.data();
        assert_eq!((d[3], d[7]), (255, 128));
        assert!(d[0] > d[1] && d[0] > d[2], "reddish: {:?}", &d[..4]);
        assert!(d[4..7].iter().all(|&c| c <= 128), "premultiplied: {:?}", &d[4..8]);
        tint_pixmap(&mut pm, Tint::Plain);
    }
}
