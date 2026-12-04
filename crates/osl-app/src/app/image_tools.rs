//! Bringing pictures in and cleaning them up: File › Import image… and drag-and-drop (PNG,
//! JPEG, WebP…), and background removal for AI-generated art (on import, or later from the
//! image's Properties or the canvas menu). See `osl_core::cleanup`.

use super::EditorApp;
use eframe::egui::{self, Ui};
use osl_core::cleanup::{CleanMode, CleanOptions};
use osl_core::*;
use std::path::{Path, PathBuf};

const IMAGE_EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

impl EditorApp {
    /// A picture file as a PNG the renderer can use: PNGs as they are, anything else converted
    /// into the project's assets folder.
    fn as_png(&self, src: &Path) -> Result<PathBuf, String> {
        let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "png" {
            return Ok(src.to_path_buf());
        }
        let img = image::open(src).map_err(|e| format!("{}: {e}", src.display()))?;
        let dir = self.assets_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("image".into());
        let dest = dir.join(format!("{stem}.png"));
        img.to_rgba8().save(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        Ok(dest)
    }

    /// Put a picture on a new layer above the current one, centred, at up to 80% of the sprite.
    /// `clean`: remove its background first (kept as `<name>.clean.png`; the original stays).
    pub(super) fn place_image(&mut self, src: &Path, name: &str, clean: bool) {
        let Some(sid) = self.sprite.clone() else {
            self.status = "pick a sprite to put the picture in".into();
            return;
        };
        let png = match self.as_png(src) {
            Ok(p) => p,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let mut note = String::new();
        let png = if clean {
            match osl_core::cleanup::clean_file(&png, &self.clean_opts) {
                Ok((p, r)) if r.already_clean => {
                    note = " (already transparent)".into();
                    p
                }
                Ok((p, r)) => {
                    note = format!(" · background {} removed", r.background.join(" + "));
                    p
                }
                Err(e) => {
                    note = format!(" · couldn't remove the background: {e}");
                    png
                }
            }
        } else {
            png
        };
        let Ok(img) = tiny_skia::Pixmap::load_png(&png) else {
            self.status = format!("couldn't open {}", png.display());
            return;
        };
        let Some((sw, sh)) = self.current_sprite().map(|s| (s.width as f32, s.height as f32)) else { return };
        let k = (0.8 * sw.min(sh) / (img.width().max(img.height()) as f32)).min(1.0);
        let (w, h) = (img.width() as f32 * k, img.height() as f32 * k);
        self.begin_edit();
        let Ok(lid) = self.project.add_layer(&sid, name) else { return };
        let below = self.layer.clone();
        if let (Some(below), Ok(s)) = (below, self.project.sprite_mut(&sid)) {
            if let (Some(from), Some(at)) = (s.layers.iter().position(|l| l.id == lid), s.layers.iter().position(|l| l.id == below)) {
                let mut l = s.layers.remove(from);
                l.group = s.layers[at].group.clone();
                s.layers.insert(at + 1, l);
            }
        }
        let path = std::fs::canonicalize(&png).unwrap_or(png.clone()).to_string_lossy().to_string();
        match self.project.add_item(&lid, name, Shape::Image { path, w, h }, None, Transform::at(sw / 2.0, sh / 2.0)) {
            Ok(id) => {
                self.layer = Some(lid);
                self.selected = Some(id);
                self.status = format!("{name} added: {}{note}", src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            }
            Err(e) => self.status = e,
        }
        self.editing = false;
        self.changed();
    }

    pub(super) fn import_image_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Images", &IMAGE_EXTS).pick_file() {
            let clean = self.import_clean;
            self.place_image(&p, "image", clean);
        }
    }

    /// Picture files dropped on the window come in as images.
    pub(super) fn take_dropped_files(&mut self, ui: &Ui) {
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for p in dropped {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ext == osl_core::EXTENSION {
                self.open_path(p);
            } else if IMAGE_EXTS.contains(&ext.as_str()) {
                let clean = self.import_clean;
                self.place_image(&p, "image", clean);
            }
        }
    }

    pub(super) fn selected_is_image(&self) -> bool {
        self.selected.as_ref().and_then(|id| self.project.item(id).ok()).is_some_and(|i| matches!(i.shape, Shape::Image { .. }))
    }

    /// Remove the background of the selected image item.
    pub(super) fn clean_selected(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.begin_edit();
        match self.project.clean_image_item(&id, &self.clean_opts) {
            Ok(r) if r.already_clean => self.status = "already transparent around the edges (tick \"even if transparent\" to clean anyway)".into(),
            Ok(r) => {
                self.status = format!("background {} removed ({:.0}% of the picture){} · Ctrl+Z undoes it", r.background.join(" + "), r.removed * 100.0, if r.specks_removed > 0 { format!(", {} specks", r.specks_removed) } else { String::new() });
            }
            Err(e) => self.status = e,
        }
        self.editing = false;
        self.changed();
    }

    /// Background removal settings; `apply`: also the button that runs it on the selection.
    pub(super) fn clean_controls(&mut self, ui: &mut Ui, apply: bool) {
        let o = &mut self.clean_opts;
        ui.spacing_mut().slider_width = 140.0;
        ui.add(egui::Slider::new(&mut o.tolerance, 0.0..=0.5).fixed_decimals(2).text("tolerance")).on_hover_text("How far a colour may be from the background and still go. Raise it if background is left; lower it if the art gets eaten.");
        ui.add(egui::Slider::new(&mut o.softness, 0.0..=0.3).fixed_decimals(2).text("edge softness"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut o.mode, CleanMode::Edges, "Outside only").on_hover_text("Only background connected to the picture's border: colours like it inside the art stay");
            ui.selectable_value(&mut o.mode, CleanMode::Everywhere, "Everywhere").on_hover_text("Also holes enclosed by the art");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut o.trim, "crop to the art");
            ui.checkbox(&mut o.gradients, "follow gradients");
        });
        ui.checkbox(&mut o.force, "even if transparent");
        if apply {
            ui.horizontal(|ui| {
                if ui.add(super::icon_text_button(egui_lucide::Lucide::Eraser, "Remove background")).clicked() {
                    self.clean_selected();
                    ui.close();
                }
                if ui.small_button("defaults").clicked() {
                    self.clean_opts = CleanOptions::default();
                }
            });
            ui.weak("Writes a .clean.png next to the picture; the original file is kept.");
        }
    }
}
