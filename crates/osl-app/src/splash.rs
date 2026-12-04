//! Loading screen shown while the project opens: the app name and a brush painting a swoosh
//! (the same animated brush head as the canvas cursor), with the file being opened under it.
//! The project loads on a worker thread, so the window is up and animating at once.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Shape, Stroke, Vec2};
use osl_core::model::Project;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Instant, SystemTime};

const ACCENT: Color32 = Color32::from_rgb(240, 138, 75);
/// Shown at least this long, so a fast load doesn't flash.
const MIN_SECS: f32 = 0.9;

pub type Loaded = Result<(Project, Option<SystemTime>), String>;

pub struct Splash {
    rx: Option<mpsc::Receiver<Loaded>>,
    loaded: Option<Loaded>,
    started: Instant,
    file: String,
    head: crate::brush_head::BrushHead,
}

impl Splash {
    /// Start loading `path` (if it exists) in the background.
    pub fn start(path: Option<&Path>) -> Self {
        let file = path.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let rx = path.filter(|p| p.exists()).map(|p| {
            let p: PathBuf = p.to_path_buf();
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let r = osl_core::load(&p).map(|pr| (pr, std::fs::metadata(&p).and_then(|m| m.modified()).ok()));
                let _ = tx.send(r);
            });
            rx
        });
        Splash { rx, loaded: None, started: Instant::now(), file, head: Default::default() }
    }

    /// Draw a frame. Returns the load result once it's done (and the splash has had its moment):
    /// `Some(None)` when there was no file to load.
    pub fn poll(&mut self, ui: &mut egui::Ui) -> Option<Option<Loaded>> {
        if let Some(rx) = &self.rx {
            if let Ok(r) = rx.try_recv() {
                self.loaded = Some(r);
                self.rx = None;
            }
        }
        let t = self.started.elapsed().as_secs_f32();
        if self.rx.is_none() && t >= MIN_SECS {
            return Some(self.loaded.take());
        }
        self.draw(ui, t);
        ui.ctx().request_repaint();
        None
    }

    fn draw(&mut self, ui: &mut egui::Ui, t: f32) {
        let rect = ui.max_rect();
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, Color32::from_rgb(24, 24, 28));
        let c = rect.center();
        painter.text(c + Vec2::new(0.0, -70.0), Align2::CENTER_CENTER, "OpenSpriteLab", FontId::proportional(38.0), ACCENT);
        painter.text(c + Vec2::new(0.0, -36.0), Align2::CENTER_CENTER, "hand-drawn game sprites", FontId::proportional(15.0), Color32::from_gray(150));

        // a brush paints a swoosh under the title, over and over
        let w = 260.0;
        let cycle = 1.6;
        let u = (t % cycle) / cycle;
        let draw_u = (u / 0.8).min(1.0);
        let fade = if u > 0.8 { 1.0 - (u - 0.8) / 0.2 } else { 1.0 };
        let at = |s: f32| Pos2::new(c.x - w / 2.0 + s * w, c.y + 28.0 + (s * std::f32::consts::TAU).sin() * 12.0);
        let n = 48;
        let pts: Vec<Pos2> = (0..=n).map(|i| at(draw_u * i as f32 / n as f32)).collect();
        for (i, seg) in pts.windows(2).enumerate() {
            let s = i as f32 / n as f32;
            let width = 2.0 + 6.0 * (s * std::f32::consts::PI).sin().max(0.0);
            painter.add(Shape::line_segment([seg[0], seg[1]], Stroke::new(width, ACCENT.gamma_multiply(fade))));
        }
        let tip = *pts.last().unwrap_or(&at(0.0));
        let dt = ui.input(|i| i.stable_dt);
        self.head.update(tip, draw_u < 1.0, 0.8, dt);
        self.head.draw(painter, &crate::brush_head::Look { radius: 4.0, roundness: 1.0, angle: 0.0, follow: false, paint: ACCENT, eraser: false });

        let label = if self.file.is_empty() { "starting…".to_string() } else { format!("opening {}…", self.file) };
        painter.text(c + Vec2::new(0.0, 86.0), Align2::CENTER_CENTER, label, FontId::proportional(13.0), Color32::from_gray(130));
        // thin indeterminate bar
        let bar = egui::Rect::from_center_size(c + Vec2::new(0.0, 108.0), Vec2::new(200.0, 3.0));
        painter.rect_filled(bar, 1.5, Color32::from_gray(45));
        let k = (t * 0.9).fract();
        let x0 = bar.left() + bar.width() * (k * 1.3 - 0.3).max(0.0);
        let x1 = bar.left() + bar.width() * (k * 1.3).min(1.0);
        painter.rect_filled(egui::Rect::from_x_y_ranges(x0..=x1, bar.y_range()), 1.5, ACCENT);
    }
}
