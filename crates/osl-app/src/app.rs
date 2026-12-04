use crate::inspector;

mod select;
#[path = "rulers.rs"]
mod rulers;
#[path = "fill_tool.rs"]
mod fill_tool;
mod timeline;
mod shell;
mod image_tools;
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use egui_lucide::Lucide;
use osl_core::ops::{History, NodeRef};
use osl_core::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// While an item is moved, scaled or rotated: the sprite without that item (rendered once when
/// the drag starts) plus the item alone (cheap, re-rendered as it moves), drawn on top.
struct DragPreview {
    item: String,
    base: egui::TextureHandle,
    solo: egui::TextureHandle,
    solo_rev: u64,
}

/// A background sprite render: result channel + the (revision, scale) it was started for.
type RenderJob = (std::sync::mpsc::Receiver<(tiny_skia::Pixmap, f32)>, (u64, u32));

const ACCENT: Color32 = Color32::from_rgb(240, 138, 75);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Brush,
    Pen,
    Rect,
    Ellipse,
    Polygon,
    Bone,
    Chain,
    Slash,
    Frame,
    Gem,
    Cloud,
    Sparks,
    Text,
    Flame,
    Lightning,
    Burst,
    Ring,
    Swirl,
    Leaf,
    Eraser,
    Eyedropper,
    Stamp,
    SelRect,
    SelEllipse,
    Lasso,
    Wand,
    Ruler,
    Fill,
    Gradient,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DragMode {
    Move,
    Scale,
    Rotate,
}

impl Tool {
    pub(crate) const ALL: [(Tool, Lucide, &'static str, Option<Key>); 30] = [
        (Tool::Select, Lucide::MousePointer2, "Select / move (V)", Some(Key::V)),
        (Tool::SelRect, Lucide::SquareDashed, "Rectangle selection (M) · Shift add · Alt subtract", Some(Key::M)),
        (Tool::SelEllipse, Lucide::CircleDashed, "Ellipse selection · Shift add · Alt subtract", None),
        (Tool::Lasso, Lucide::Lasso, "Lasso selection (L) · Shift add · Alt subtract", Some(Key::L)),
        (Tool::Wand, Lucide::Wand, "Magic wand: select similar colour (W) · Shift add · Alt subtract", Some(Key::W)),
        (Tool::Brush, Lucide::Brush, "Brush: pressure ink (B)", Some(Key::B)),
        (Tool::Eraser, Lucide::Eraser, "Eraser (Shift+X; X swaps main / sub colour)", None),
        (Tool::Fill, Lucide::PaintBucket, "Fill: paint bucket with gap closing (G)", Some(Key::G)),
        (Tool::Gradient, Lucide::Blend, "Gradient: drag for a linear / radial gradient", None),
        (Tool::Eyedropper, Lucide::Pipette, "Eyedropper: pick a color from the canvas (I)", Some(Key::I)),
        (Tool::Ruler, Lucide::Ruler, "Rulers & symmetry: line, curve, concentric and perspective rulers strokes snap to", None),
        (Tool::Pen, Lucide::PenTool, "Pen: click points, Enter = closed shape, Shift+Enter = open line (P)", Some(Key::P)),
        (Tool::Rect, Lucide::Square, "Rectangle (U)", Some(Key::U)),
        (Tool::Ellipse, Lucide::Circle, "Ellipse (E)", Some(Key::E)),
        (Tool::Polygon, Lucide::Star, "Star / polygon", None),
        (Tool::Bone, Lucide::Bone, "Bone", None),
        (Tool::Chain, Lucide::Link, "Chain (drag from start to end)", None),
        (Tool::Slash, Lucide::Swords, "Claw slash VFX", None),
        (Tool::Frame, Lucide::Frame, "Card frame", None),
        (Tool::Gem, Lucide::Gem, "Gem / crystal", None),
        (Tool::Cloud, Lucide::Cloud, "Cloud / smoke", None),
        (Tool::Sparks, Lucide::Sparkles, "Sparks / particles", None),
        (Tool::Text, Lucide::Type, "Carved text / digits (T)", Some(Key::T)),
        (Tool::Flame, Lucide::Flame, "Flame (drag up from the base)", None),
        (Tool::Lightning, Lucide::Zap, "Lightning bolt", None),
        (Tool::Burst, Lucide::Sun, "Impact burst", None),
        (Tool::Ring, Lucide::CircleDot, "Ring / shockwave / halo", None),
        (Tool::Swirl, Lucide::Tornado, "Swirl / vortex", None),
        (Tool::Leaf, Lucide::Leaf, "Leaf / feather / petal", None),
        (Tool::Stamp, Lucide::Stamp, "Stamp: icons, faceted gems, symbol frames, diamonds, cushions, glints (S)", Some(Key::S)),
    ];
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BrushSettings {
    color: String,
    width: f32,
    taper_start: f32,
    taper_end: f32,
    wobble: f32,
    outline: bool,
    outline_color: String,
    outline_width: f32,
    /// Stroke stabilizer 0 (off) ..= 1 (heavy), like the stabilization slider in paint apps.
    stabilizer: f32,
    /// Pen pressure curve: < 1 soft (light touch counts), > 1 hard (needs a firm press).
    pressure_gamma: f32,
    /// Speed response -1..1: < 0 fast strokes get thinner (ink), > 0 thicker.
    speed: f32,
    texture: String,
    opacity: f32,
    /// "vector" (ink ribbon) or a paint preset (oil, gouache, watercolor, ...)
    engine: String,
    /// Full settings of the raster brush (loaded from the preset named by `engine`).
    spec: osl_core::paint::BrushSpec,
    /// Paint straight into a layer that has effects (its lighting, outline... apply to the
    /// paint). Off: brush strokes on such a layer go onto a clean layer above it. Not saved, so
    /// a session that opted in doesn't bring the surprise back next time.
    #[serde(skip)]
    into_effects: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        BrushSettings {
            color: "#1b1b22".into(),
            width: 8.0,
            taper_start: 0.25,
            taper_end: 0.4,
            wobble: 0.0,
            outline: false,
            outline_color: "#1b1b22".into(),
            outline_width: 2.0,
            stabilizer: 0.35,
            pressure_gamma: 1.0,
            speed: -0.6,
            texture: String::new(),
            opacity: 1.0,
            engine: "oil".into(),
            spec: osl_core::paint::BrushSpec::preset("oil"),
            into_effects: false,
        }
    }
}

pub struct EditorApp {
    project: Project,
    history: History,
    path: Option<PathBuf>,
    last_mtime: Option<SystemTime>,
    last_poll: Instant,
    /// When an outside process (the MCP agent) last changed the open file.
    last_agent_edit: Option<Instant>,
    dirty: bool,
    status: String,

    sprite: Option<String>,
    layer: Option<String>,
    selected: Option<String>,

    tool: Tool,
    brush: BrushSettings,
    rulers: rulers::RulerUi,
    fill_color: String,
    ink_color: String,
    ink_width: f32,
    wobble: f32,
    text_value: String,

    zoom: f32,
    pan: Vec2,
    texture: Option<egui::TextureHandle>,
    rendered_key: Option<(u64, u32)>,
    rev: u64,

    // interaction state
    editing: bool,
    stroke_pts: Vec<[f32; 3]>,
    last_pt_time: f64,
    drag_start: Option<[f32; 2]>,
    drag_item_origin: Option<[f32; 2]>,
    pen_pts: Vec<[f32; 2]>,
    show_new_sprite: bool,
    new_sprite: (String, u32, u32),
    drag_mode: Option<DragMode>,
    drag_transform: Option<Transform>,
    last_render: Option<(tiny_skia::Pixmap, f32)>,
    render_job: Option<RenderJob>,
    /// rendered layers reused between canvas renders: an edit only re-renders its own layer
    layer_cache: std::sync::Arc<std::sync::Mutex<render::LayerCache>>,
    drag_preview: Option<DragPreview>,
    /// Brush stroke being drawn, rendered with the real brush engine on a worker: the job in
    /// flight (and how many stroke points it covers), and the last result with its point count.
    live_job: Option<(std::sync::mpsc::Receiver<(tiny_skia::Pixmap, f32)>, usize)>,
    live_tex: Option<(egui::TextureHandle, usize)>,
    /// Animated brush-head cursor.
    brush_head: crate::brush_head::BrushHead,
    stabilizer: Option<osl_core::paint::Stabilizer>,
    /// Last raw (pre-stabilizer) pen sample of the stroke being drawn.
    last_raw: Option<[f32; 3]>,
    /// Brush preset previews, by preset + color.
    brush_thumbs: std::collections::HashMap<(String, String), egui::TextureHandle>,
    dock: DockState<Panel>,
    /// Pixel selection, selection tool options and mask painting.
    sel: select::SelectionState,
    tablet_force: Option<f32>,
    /// A brush/eraser stroke is in progress (pen down on the canvas).
    stroking: bool,
    /// "Generate icon with ElevenLabs" window and its running job.
    gen_icon: crate::gen_icon::GenIcon,
    /// The AI chat and its connections.
    chat: crate::chat::Chat,
    /// The chat pane is showing (Ctrl+L).
    chat_open: bool,
    /// The tool each tool-strip slot shows (the last one used from its group).
    tool_last: Vec<Tool>,
    /// An open tool-strip flyout: the slot and where it opens.
    flyout: Option<(usize, Pos2)>,
    /// The pointer over the canvas, in sprite pixels (status bar).
    cursor_sprite: Option<[f32; 2]>,
    /// Background removal settings (image Properties, canvas menu, import).
    clean_opts: osl_core::cleanup::CleanOptions,
    /// File › Import image and dropped pictures lose their background.
    import_clean: bool,
    /// Loading screen, until the project has opened.
    splash: Option<crate::splash::Splash>,
    /// Pen pressure from drawing tablets (XInput2 on X11).
    tablet: crate::tablet::Tablet,
    /// Timeline, playback, onion skin and light table (see `app/timeline.rs`).
    anim: timeline::AnimState,
    stamp: String,
    stamp_icon: String,
    stamp_sides: u32,
    /// Vello-on-wgpu canvas (View › GPU canvas). Err: why it isn't available (CPU canvas is used).
    gpu: Result<crate::gpu_canvas::GpuCanvas, String>,
    gpu_on: bool,
    /// Colour panel: main (brush) / sub (fill) colours, swatches, recent colours.
    colour: crate::colour::ColourState,
    fill_tool: fill_tool::FillTool,
    // canvas comfort: view rotation/flip, keymap, recent files, navigator
    /// View rotation in degrees (the art is not rotated).
    view_rot: f32,
    view_flip: bool,
    /// The canvas viewport on screen, last frame.
    viewport: Rect,
    /// R-drag rotation in progress: (rotation at start, pointer angle at start).
    rot_drag: Option<(f32, f32)>,
    keymap: crate::shortcuts::Keymap,
    recent: Vec<PathBuf>,
    nav_thumb: Option<(u64, egui::TextureHandle)>,
    nav_job: Option<(std::sync::mpsc::Receiver<tiny_skia::Pixmap>, u64)>,
}

/// Editor settings kept between launches (eframe storage, ron). Read back as this; written
/// through [`SavedSettingsRef`], which has the same shape.
#[derive(serde::Deserialize)]
#[serde(default)]
struct SavedSettings {
    brush: BrushSettings,
    zoom: f32,
    recent: Vec<PathBuf>,
    shortcuts: crate::shortcuts::Saved,
    chat_open: bool,
}

impl Default for SavedSettings {
    fn default() -> Self {
        SavedSettings { brush: BrushSettings::default(), zoom: 1.5, recent: vec![], shortcuts: Default::default(), chat_open: false }
    }
}

#[derive(serde::Serialize)]
struct SavedSettingsRef<'a> {
    brush: &'a BrushSettings,
    zoom: f32,
    recent: &'a [PathBuf],
    shortcuts: crate::shortcuts::Saved,
    chat_open: bool,
}

const SETTINGS_KEY: &str = "osl_settings";
/// v2: the paint-program layout (older saved layouts are left behind).
const DOCK_KEY: &str = "osl_dock_v2";
const MAX_RECENT: usize = 10;

/// A top menu-bar entry. egui's own menu button opens a menu when the pointer slides onto it
/// from an open neighbour and then toggles it shut on the click that follows, so moving to
/// another menu and clicking it closed the menu. Here a click on a title always opens (or keeps open) its menu;
/// clicking outside, choosing an item or Escape closes it.
fn bar_menu(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    bar_menu_with(ui, title, egui::PopupCloseBehavior::CloseOnClick, content);
}

/// [`bar_menu`] with a chosen close behaviour (panels with buttons that shouldn't dismiss it).
fn bar_menu_with(ui: &mut Ui, title: &str, close: egui::PopupCloseBehavior, content: impl FnOnce(&mut Ui)) {
    let resp = ui.button(title);
    let bar_key = ui.scope_id().with("osl_open_bar_menu");
    let popup_id = egui::Popup::default_response_id(&resp);
    let open_in_bar: Option<egui::Id> = ui.data(|d| d.get_temp(bar_key));
    let neighbour_open = open_in_bar.is_some_and(|o| o != popup_id && egui::Popup::is_id_open(ui.ctx(), o));
    // The clicked title keeps keyboard focus, and egui spends Escape on dropping that focus
    // before the popup sees it, so read Escape from the raw events.
    let escape = ui.input(|i| i.raw.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Escape, pressed: true, .. })));
    if escape && egui::Popup::is_id_open(ui.ctx(), popup_id) {
        egui::Popup::close_id(ui.ctx(), popup_id);
        resp.surrender_focus();
    }
    let open = (resp.clicked() || (resp.hovered() && neighbour_open)).then_some(egui::SetOpenCommand::Bool(true));
    let shown = egui::Popup::menu(&resp)
        .open_memory(open)
        .close_behavior(close)
        .show(content);
    if shown.is_some() {
        ui.data_mut(|d| d.insert_temp(bar_key, popup_id));
    }
    // A menu opened by hovering counts the click on its own title as a click outside and
    // closes; reopen it so the click the user meant as "open" keeps it open.
    if resp.clicked() && !egui::Popup::is_id_open(ui.ctx(), popup_id) {
        egui::Popup::open_id(ui.ctx(), popup_id);
        ui.data_mut(|d| d.insert_temp(bar_key, popup_id));
        ui.ctx().request_repaint();
    }
}

/// Quote a path for a POSIX shell if it needs it.
fn shell_quote(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+:=@".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Shorten long text in the middle: `/home/…/scratchpad`.
fn middle_ellipsis(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.to_string();
    }
    let keep = (max - 1) / 2;
    let head: String = chars[..keep].iter().collect();
    let tail: String = chars[chars.len() - keep..].iter().collect();
    format!("{head}…{tail}")
}

/// Monospace text in a code-styled box with a Copy button that confirms the copy.
fn copy_block(ui: &mut Ui, id: &str, text: &str) {
    let copied_key = ui.scope_id().with(("osl_copied", id));
    let now = ui.input(|i| i.time);
    let copied_at: Option<f64> = ui.data(|d| d.get_temp(copied_key));
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let copy_w = 78.0;
                // a left-aligned (not justified) column, so wrapped lines keep normal spacing
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width() - copy_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).monospace().size(12.0)).wrap().selectable(true));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    let recent = copied_at.is_some_and(|t| now - t < 1.8);
                    let b = if recent { icon_text_button(Lucide::Check, "Copied") } else { icon_text_button(Lucide::Copy, "Copy") };
                    if ui.add(b.min_size(Vec2::new(copy_w - 8.0, 0.0))).clicked() {
                        ui.ctx().copy_text(text.to_string());
                        ui.data_mut(|d| d.insert_temp(copied_key, now));
                    }
                    if recent {
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                });
            });
        });
}

/// The sprite reduced to one item (with its layer's effects), for drag previews.
fn solo_sprite(sprite: &Sprite, item: &str) -> Sprite {
    let mut s = sprite.clone();
    s.post.clear();
    s.background = None;
    s.layers.retain(|l| l.items.iter().any(|i| i.id == item));
    for l in &mut s.layers {
        l.items.retain(|i| i.id == item);
        l.clip = false;
    }
    s
}

fn to_texture(ui: &Ui, name: &str, pm: &tiny_skia::Pixmap) -> egui::TextureHandle {
    let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
    ui.ctx().load_texture(name, img, egui::TextureOptions::LINEAR)
}

/// Dockable panels: drag a tab to rearrange, split or float it; View › Panels reopens closed ones.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Panel {
    Canvas,
    Sprites,
    Layers,
    Inspector,
    Brush,
    Rulers,
    Colour,
    Timeline,
    Navigator,
}

impl Panel {
    const TOOLS: [Panel; 8] = [Panel::Sprites, Panel::Layers, Panel::Inspector, Panel::Brush, Panel::Rulers, Panel::Colour, Panel::Timeline, Panel::Navigator];

    fn title(self) -> &'static str {
        match self {
            Panel::Canvas => "Canvas",
            Panel::Sprites => "Sprites",
            Panel::Layers => "Layers",
            Panel::Inspector => "Properties",
            Panel::Brush => "Brush",
            Panel::Rulers => "Rulers",
            Panel::Colour => "Colour",
            Panel::Timeline => "Timeline",
            Panel::Navigator => "Navigator",
        }
    }
}

/// Like a paint program: the canvas (timeline under it) fills the middle; on the right,
/// colour and navigator on top, properties / brush / rulers in the middle, layers and sprites
/// at the bottom. The tool strip and the chat are fixed panes outside the dock.
fn default_dock() -> DockState<Panel> {
    let mut dock = DockState::new(vec![Panel::Canvas]);
    let tree = dock.main_surface_mut();
    let [center, right] = tree.split_right(NodeIndex::root(), 0.75, vec![Panel::Colour, Panel::Navigator]);
    let [_, mid] = tree.split_below(right, 0.3, vec![Panel::Inspector, Panel::Brush, Panel::Rulers]);
    tree.split_below(mid, 0.45, vec![Panel::Layers, Panel::Sprites]);
    tree.split_below(center, 0.8, vec![Panel::Timeline]);
    dock
}

struct PanelViewer<'a>(&'a mut EditorApp);

impl TabViewer for PanelViewer<'_> {
    type Tab = Panel;

    fn id(&mut self, tab: &mut Panel) -> egui::Id {
        egui::Id::NULL.with(("osl_panel", tab.title()))
    }

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Panel) {
        match tab {
            Panel::Canvas => self.0.canvas(ui),
            Panel::Sprites => self.0.sprites_panel(ui),
            Panel::Layers => self.0.layers_panel(ui),
            Panel::Inspector => self.0.inspector_panel(ui),
            Panel::Brush => self.0.brush_panel(ui),
            Panel::Rulers => self.0.rulers_panel(ui),
            Panel::Colour => self.0.colour.panel(ui, &mut self.0.brush.color, &mut self.0.fill_color),
            Panel::Timeline => self.0.timeline_panel(ui),
            Panel::Navigator => self.0.navigator_panel(ui),
        }
    }

    fn is_closeable(&self, tab: &Panel) -> bool {
        *tab != Panel::Canvas
    }

    fn allowed_in_windows(&self, tab: &mut Panel) -> bool {
        *tab != Panel::Canvas
    }

    // every panel scrolls itself; the canvas must get the whole area
    fn scroll_bars(&self, _tab: &Panel) -> [bool; 2] {
        [false, false]
    }
}

/// Brush engines offered in the editor: "vector" is the clean ink ribbon, the rest are raster
/// paint presets (see `osl_core::paint::BrushSpec::preset`).
const BRUSH_ENGINES: [&str; 14] = ["vector", "ink", "pencil", "oil", "gouache", "watercolor", "soft", "chalk", "hair", "smudge", "blender", "glaze", "light", "glow"];

/// A sample S-stroke painted with a brush preset, for the Brush panel.
fn brush_thumb(engine: &str, color: &str) -> Result<tiny_skia::Pixmap, String> {
    let (w, h) = (132u32, 40u32);
    let mut p = Project::new("thumb");
    let sid = p.add_sprite("t", w, h);
    let lid = p.add_layer(&sid, "l")?;
    let pts: Vec<[f32; 3]> = (0..=48)
        .map(|i| {
            let t = i as f32 / 48.0;
            let pressure = (std::f32::consts::PI * t).sin().powf(0.7).max(0.15);
            [12.0 + t * (w as f32 - 24.0), h as f32 / 2.0 + (t * std::f32::consts::TAU).sin() * 9.0, pressure]
        })
        .collect();
    let fill = Color::parse(color).map(Paint::Solid);
    let (shape, style) = if engine == "vector" {
        (Shape::Stroke { points: pts, width: 9.0, taper_start: 0.3, taper_end: 0.4, smooth: true }, Style { fill, ..Default::default() })
    } else {
        let mut spec = osl_core::paint::BrushSpec::preset(engine);
        spec.size = 12.0;
        // glaze darkens and light/glow brighten what is already there: give them something to act on
        let under = match engine {
            "glaze" => Some("#e2b45a"),
            "light" | "glow" => Some("#2c3350"),
            _ => None,
        };
        if let Some(c) = under {
            let mut wash = osl_core::paint::BrushSpec::preset("gouache");
            wash.size = 30.0;
            let band = Shape::Brush { strokes: vec![(0..=12).map(|i| [6.0 + i as f32 * (w as f32 - 12.0) / 12.0, h as f32 / 2.0, 1.0]).collect()], brush: wash };
            p.add_item(&lid, "under", band, Some(Style { fill: Color::parse(c).map(Paint::Solid), ..Default::default() }), Transform::default())?;
        }
        if matches!(engine, "smudge" | "blender") {
            // blending tools need paint to push around
            let mut under = osl_core::paint::BrushSpec::preset("gouache");
            under.size = 14.0;
            let base = Shape::Brush { strokes: vec![pts.iter().map(|q| [q[0], q[1] - 5.0, 1.0]).collect(), pts.iter().map(|q| [q[0], q[1] + 6.0, 1.0]).collect()], brush: under };
            p.add_item(&lid, "under", base, Some(Style { fill: Color::parse("#5a7bd8").map(Paint::Solid), ..Default::default() }), Transform::default())?;
        }
        (Shape::Brush { strokes: vec![pts], brush: spec }, Style { fill, ..Default::default() })
    };
    p.add_item(&lid, "s", shape, Some(style), Transform::default())?;
    Ok(render::render_sprite(p.sprite(&sid)?, 2.0))
}

/// Tiny plot of the pen pressure curve.
fn pressure_curve_preview(ui: &mut Ui, gamma: f32) {
    let (r, painter) = ui.allocate_painter(Vec2::splat(28.0), Sense::hover());
    let r = r.rect.shrink(2.0);
    painter.rect_stroke(r, 2.0, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color), egui::StrokeKind::Inside);
    let pts: Vec<Pos2> = (0..=16)
        .map(|i| {
            let x = i as f32 / 16.0;
            Pos2::new(r.left() + x * r.width(), r.bottom() - osl_core::paint::pressure_curve(x, gamma) * r.height())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(1.5, ACCENT)));
}

/// Dock look: a solid, filled preview of where a dragged panel will land (egui_dock's
/// default drop buttons are thin outlines that are hard to see), the rest of the UI dimmed
/// while dragging, and clear active tabs.
fn dock_style(egui_style: &egui::Style) -> egui_dock::Style {
    let mut st = egui_dock::Style::from_egui(egui_style);
    let v = &egui_style.visuals;
    let panel = v.panel_fill;
    let bar = v.extreme_bg_color;

    st.tab_bar.fill_tab_bar = true;
    st.tab_bar.bg_fill = bar;
    st.tab_bar.height = 26.0;
    st.tab_bar.hline_color = Color32::from_gray(52);
    st.tab.tab_body.bg_fill = panel;
    st.tab.tab_body.stroke = Stroke::new(1.0, Color32::from_gray(52));
    st.tab.hline_below_active_tab_name = true;
    st.tab.active.bg_fill = panel;
    st.tab.active.text_color = Color32::from_gray(235);
    st.tab.active.outline_color = Color32::from_gray(60);
    st.tab.focused = st.tab.active.clone();
    st.tab.focused.text_color = Color32::WHITE;
    st.tab.inactive.bg_fill = bar;
    st.tab.inactive.text_color = Color32::from_gray(150);
    st.tab.inactive.outline_color = Color32::TRANSPARENT;
    st.tab.hovered.bg_fill = Color32::from_gray(44);
    st.tab.hovered.text_color = Color32::from_gray(225);

    st.separator.width = 2.0;
    st.separator.extra_interact_width = 4.0;
    st.separator.color_idle = Color32::from_gray(40);
    st.separator.color_hovered = ACCENT.linear_multiply(0.7);
    st.separator.color_dragged = ACCENT;

    let o = &mut st.overlay;
    // egui_dock's drop *buttons* are outline-only and can't be filled, so show filled areas
    // instead: the exact region the panel will take is tinted as you move over it
    o.overlay_type = egui_dock::OverlayType::HighlightedAreas;
    o.selection_color = ACCENT.linear_multiply(0.42);
    o.selection_stroke_width = 2.0;
    o.button_color = ACCENT;
    o.button_border_stroke = Stroke::new(1.5, ACCENT);
    o.max_button_size = 64.0;
    o.button_spacing = 8.0;
    o.surface_fade_opacity = 0.45;
    o.hovered_leaf_highlight = egui_dock::LeafHighlighting {
        color: ACCENT.linear_multiply(0.07),
        corner_radius: egui::CornerRadius::same(6),
        stroke: Stroke::new(2.0, ACCENT.linear_multiply(0.85)),
        expansion: -2.0,
    };
    o.feel.interact_expansion = 12.0;
    st
}

/// A right-click menu that stays open while its settings are changed (fields, sliders,
/// checkboxes); its action buttons close it with `ui.close()`, a click outside closes it too.
pub(crate) fn sticky_context_menu(resp: &egui::Response, content: impl FnOnce(&mut Ui)) {
    egui::Popup::context_menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(content);
}

/// Lucide line icon, sized and tinted for buttons (inherits the text colour when `color` is None).
fn ico(icon: Lucide, size: f32, color: Option<Color32>) -> egui::Image<'static> {
    let i = icon.size(size).stroke_width(1.75);
    match color {
        Some(c) => i.color(c).image(),
        None => i.color(Color32::from_gray(205)).image(),
    }
}

/// Icon + label button.
pub(crate) fn icon_text_button(icon: Lucide, text: &str) -> egui::Button<'static> {
    egui::Button::image_and_text(ico(icon, 14.0, None), text.to_string())
}

/// Small icon-only button (layer rows, effect rows).
pub(crate) fn small_icon_button(ui: &mut Ui, icon: Lucide, tip: &str) -> egui::Response {
    ui.add(egui::Button::image(ico(icon, 14.0, None)).min_size(Vec2::new(22.0, 20.0))).on_hover_text(tip)
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.selection.bg_fill = ACCENT.linear_multiply(0.6);
        visuals.hyperlink_color = ACCENT;
        cc.egui_ctx.set_visuals(visuals);
        // SVG loader for the Lucide icons
        egui_extras::install_image_loaders(&cc.egui_ctx);
        // Ctrl +/−/0 zoom the canvas (see shortcuts.rs), not the whole UI
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);

        // the project loads on a worker behind the splash screen (see `finish_open`)
        let splash = crate::splash::Splash::start(path.as_deref());
        let mut app = EditorApp {
            project: Project::new("Untitled"),
            history: History::default(),
            path,
            last_mtime: None,
            splash: Some(splash),
            last_poll: Instant::now(),
            last_agent_edit: None,
            dirty: false,
            status: String::new(),
            sprite: None,
            layer: None,
            selected: None,
            tool: Tool::Select,
            rulers: Default::default(),
            brush: BrushSettings::default(),
            fill_color: "#e9dcbd".into(),
            ink_color: "#1b1b22".into(),
            ink_width: 3.0,
            wobble: 1.0,
            text_value: "1234".into(),
            zoom: 1.5,
            pan: Vec2::ZERO,
            texture: None,
            rendered_key: None,
            rev: 1,
            editing: false,
            stroke_pts: vec![],
            last_pt_time: 0.0,
            drag_start: None,
            drag_item_origin: None,
            pen_pts: vec![],
            show_new_sprite: false,
            new_sprite: ("sprite".into(), 256, 256),
            drag_mode: None,
            drag_transform: None,
            last_render: None,
            render_job: None,
            layer_cache: Default::default(),
            drag_preview: None,
            live_job: None,
            live_tex: None,
            brush_head: Default::default(),
            stabilizer: None,
            last_raw: None,
            brush_thumbs: Default::default(),
            dock: default_dock(),
            sel: select::SelectionState::new(),
            tablet_force: None,
            stroking: false,
            gen_icon: Default::default(),
            chat: Default::default(),
            chat_open: false,
            tool_last: shell::GROUPS.iter().map(|g| g.1[0]).collect(),
            flyout: None,
            cursor_sprite: None,
            clean_opts: Default::default(),
            import_clean: true,
            tablet: crate::tablet::Tablet::start(),
            anim: Default::default(),
            stamp: "icon".into(),
            stamp_icon: "bolt".into(),
            stamp_sides: 6,
            gpu: crate::gpu_canvas::GpuCanvas::new(cc.wgpu_render_state.as_ref()),
            gpu_on: std::env::var_os("OSL_GPU_CANVAS").is_some(),
            colour: crate::colour::ColourState::new("#1b1b22", "#e9dcbd"),
            fill_tool: Default::default(),
            view_rot: 0.0,
            view_flip: false,
            viewport: Rect::NOTHING,
            rot_drag: None,
            keymap: Default::default(),
            recent: vec![],
            nav_thumb: None,
            nav_job: None,
        };
        app.load_settings(cc.storage);
        app
    }

    /// The splash screen's load finished: take the project and set up the selection.
    fn finish_open(&mut self, loaded: Option<crate::splash::Loaded>) {
        let mut failed = false;
        match loaded {
            Some(Ok((project, mtime))) => {
                self.project = project;
                self.last_mtime = mtime;
            }
            Some(Err(e)) => {
                self.status = format!("couldn't open the file: {e}");
                failed = true;
            }
            None => {}
        }
        if let Some(p) = self.path.clone().filter(|p| p.exists() && !failed) {
            self.push_recent(p);
        }
        if self.project.sprites.is_empty() {
            let id = self.project.add_sprite("sprite", 256, 256);
            let _ = self.project.add_layer(&id, "Layer 1");
            // don't save a blank project over a file that failed to load
            self.dirty = !failed;
        }
        self.fix_selection();
    }

    // ------------------------------------------------------------ state helpers

    fn changed(&mut self) {
        self.rev += 1;
        self.dirty = true;
    }

    /// Call before a mutation; groups continuous edits (drags) into one undo step.
    fn begin_edit(&mut self) {
        if !self.editing {
            self.history.checkpoint(&self.project);
            self.editing = true;
        }
    }

    fn fix_selection(&mut self) {
        let sid = match self.sprite.as_deref().and_then(|s| self.project.sprite(s).ok()) {
            Some(s) => Some(s.id.clone()),
            None => self.project.sprites.first().map(|s| s.id.clone()),
        };
        self.sprite = sid;
        if let Some(s) = self.sprite.as_deref().and_then(|s| self.project.sprite(s).ok()) {
            if !self.layer.as_ref().map(|l| s.layers.iter().any(|x| &x.id == l)).unwrap_or(false) {
                self.layer = s.layers.last().map(|l| l.id.clone());
            }
            if let Some(sel) = &self.selected {
                if !s.layers.iter().any(|l| l.items.iter().any(|i| &i.id == sel)) {
                    self.selected = None;
                }
            }
        } else {
            self.layer = None;
            self.selected = None;
        }
    }

    fn current_sprite(&self) -> Option<&Sprite> {
        self.sprite.as_deref().and_then(|s| self.project.sprite(s).ok())
    }

    fn target_layer(&mut self) -> Option<String> {
        if self.layer.is_none() {
            let sid = self.sprite.clone()?;
            self.layer = self.project.add_layer(&sid, "Layer 1").ok();
        }
        self.layer.clone()
    }

    fn save_now(&mut self) {
        if let Some(p) = self.path.clone() {
            match osl_core::save(&self.project, &p) {
                Ok(()) => {
                    self.last_mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
                    self.dirty = false;
                }
                Err(e) => self.status = format!("save failed: {e}"),
            }
        }
    }

    /// Live sync: reload when another process (the MCP server / an agent) wrote the file.
    fn poll_file(&mut self) {
        if self.last_poll.elapsed() < Duration::from_millis(300) || self.editing {
            return;
        }
        self.last_poll = Instant::now();
        let Some(p) = self.path.clone() else { return };
        let m = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        if m.is_some() && m != self.last_mtime {
            if let Ok(pr) = osl_core::load(&p) {
                if pr != self.project {
                    self.history.checkpoint(&self.project);
                    // follow the agent: jump to a newly created sprite
                    let new_sprite = pr.sprites.iter().find(|s| !self.project.sprites.iter().any(|o| o.id == s.id)).map(|s| s.id.clone());
                    self.project = pr;
                    if let Some(ns) = new_sprite {
                        self.sprite = Some(ns);
                        self.layer = None;
                    }
                    self.fix_selection();
                    self.rev += 1;
                    self.status = "updated by agent".into();
                    self.last_agent_edit = Some(Instant::now());
                }
                self.last_mtime = m;
            }
        }
    }

    fn undo(&mut self) {
        if self.history.undo(&mut self.project) {
            self.fix_selection();
            self.changed();
        }
    }
    fn redo(&mut self) {
        if self.history.redo(&mut self.project) {
            self.fix_selection();
            self.changed();
        }
    }

    // ------------------------------------------------------------ file ops

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("OpenSpriteLab", &["osl"]).pick_file() {
            self.open_path(p);
        }
    }

    fn open_path(&mut self, p: PathBuf) {
        match osl_core::load(&p) {
            Ok(pr) => {
                self.history.checkpoint(&self.project);
                self.project = pr;
                self.path = Some(p.clone());
                self.last_mtime = None;
                self.sprite = None;
                self.fix_selection();
                self.changed();
                self.save_now();
                self.push_recent(p);
            }
            Err(e) => self.status = e,
        }
    }

    fn save_as_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("OpenSpriteLab", &["osl"]).set_file_name(format!("{}.osl", self.project.name)).save_file() {
            self.path = Some(p.clone());
            self.save_now();
            self.push_recent(p);
            self.status = "saved".into();
        }
    }

    fn export_png_dialog(&mut self) {
        let Some(s) = self.current_sprite() else { return };
        let name = format!("{}.png", s.name);
        if let Some(p) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(name).save_file() {
            let res = render::render_sprite_png(s, 1.0).and_then(|png| std::fs::write(&p, png).map_err(|e| e.to_string()));
            self.status = match res {
                Ok(()) => format!("exported {}", p.display()),
                Err(e) => e,
            };
        }
    }

    fn export_atlas_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("atlas.png").save_file() {
            let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let res = atlas::pack(&self.project, None, &name, &Default::default()).and_then(|a| {
                a.image.save_png(&p).map_err(|e| e.to_string())?;
                std::fs::write(p.with_extension("json"), serde_json::to_string_pretty(&a.json).unwrap()).map_err(|e| e.to_string())
            });
            self.status = match res {
                Ok(()) => format!("atlas → {}", p.display()),
                Err(e) => e,
            };
        }
    }

    // ------------------------------------------------------------ UI: menus

    fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            bar_menu(ui, "File", |ui| {
                if ui.button("New project").clicked() {
                    self.history.checkpoint(&self.project);
                    self.project = Project::new("Untitled");
                    let id = self.project.add_sprite("sprite", 256, 256);
                    let _ = self.project.add_layer(&id, "Layer 1");
                    self.sprite = None;
                    self.fix_selection();
                    self.changed();
                }
                if ui.button("Open…").clicked() {
                    self.open_dialog();
                }
                if ui.button("Import image…").on_hover_text("PNG, JPEG or WebP onto a new layer (you can also drop files on the window)").clicked() {
                    self.import_image_dialog();
                    ui.close();
                }
                ui.checkbox(&mut self.import_clean, "Remove background on import").on_hover_text("For AI-generated art on a flat, gradient or checkerboard background");
                ui.add_enabled_ui(!self.recent.is_empty(), |ui| {
                    ui.menu_button("Open recent", |ui| {
                        for p in self.recent.clone() {
                            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            if ui.button(name).on_hover_text(p.display().to_string()).clicked() {
                                self.open_path(p);
                            }
                        }
                        ui.separator();
                        if ui.button("Clear list").clicked() {
                            self.recent.clear();
                        }
                    });
                });
                if ui.button("Save as…").clicked() {
                    self.save_as_dialog();
                }
                ui.separator();
                if ui.button("Export sprite PNG…").clicked() {
                    self.export_png_dialog();
                }
                if ui.button("Export atlas (PNG + JSON)…").clicked() {
                    self.export_atlas_dialog();
                }
                if ui.button("Export animation (GIF / APNG)…").clicked() {
                    self.export_animation_dialog();
                }
            });
            bar_menu(ui, "Edit", |ui| {
                let ctx = ui.ctx().clone();
                use crate::shortcuts::Action;
                let keymap = &self.keymap;
                let [k_undo, k_redo, k_dup] = [Action::Undo, Action::Redo, Action::Duplicate].map(|a| keymap.text(&ctx, a));
                if ui.add_enabled(self.history.can_undo(), egui::Button::new("Undo").shortcut_text(k_undo)).clicked() {
                    self.undo();
                }
                if ui.add_enabled(self.history.can_redo(), egui::Button::new("Redo").shortcut_text(k_redo)).clicked() {
                    self.redo();
                }
                ui.separator();
                if ui.add_enabled(self.selected.is_some(), egui::Button::new("Duplicate").shortcut_text(k_dup)).clicked() {
                    self.duplicate_selected();
                }
                // same rule as the Del key: with a pixel selection it hides that area on the mask
                let sel = self.has_selection();
                let label = if sel { "Delete selected area" } else { "Delete" };
                if ui.add_enabled(sel || self.selected.is_some(), egui::Button::new(label).shortcut_text("Del")).clicked() {
                    if sel {
                        self.mask_selection(true);
                    } else {
                        self.delete_selected();
                    }
                }
                ui.separator();
                if ui.add(icon_text_button(Lucide::Keyboard, "Keyboard shortcuts…")).clicked() {
                    self.keymap.open = true;
                }
            });
            bar_menu(ui, "Select", |ui| self.select_menu(ui));
            bar_menu(ui, "View", |ui| {
                ui.label(egui::RichText::new("Panels").weak());
                for p in Panel::TOOLS {
                    let open = self.dock.find_tab(&p);
                    let mut shown = open.is_some();
                    if ui.checkbox(&mut shown, p.title()).changed() {
                        match open {
                            Some(path) => {
                                self.dock.remove_tab(path);
                            }
                            None => self.open_panel(p),
                        }
                    }
                }
                let mut chat = self.chat_open;
                if ui.checkbox(&mut chat, "Chat (Ctrl+L)").changed() {
                    self.toggle_chat();
                }
                ui.separator();
                if ui.button("Reset layout").clicked() {
                    self.dock = default_dock();
                }
                ui.separator();
                self.view_menu(ui);
                ui.separator();
                self.gpu_menu(ui);
            });
            bar_menu(ui, "Recipes", |ui| {
                ui.label("Build a complete sprite:");
                for r in recipes::RECIPES {
                    if ui.button(r.name).on_hover_text(r.about).clicked() {
                        self.begin_edit();
                        match recipes::run(&mut self.project, r.name, None, &json!({})) {
                            Ok(sid) => {
                                self.sprite = Some(sid);
                                self.layer = None;
                                self.selected = None;
                                self.fix_selection();
                                self.changed();
                            }
                            Err(e) => self.status = e,
                        }
                        self.editing = false;
                    }
                }
            });
            // Copy buttons and the JSON section are used in place, so only a click outside closes it
            bar_menu_with(ui, "Agent", egui::PopupCloseBehavior::CloseOnClickOutside, |ui| self.agent_menu(ui));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = self.chat_open;
                let b = egui::Button::selectable(on, (ico(Lucide::Sparkles, 14.0, Some(ACCENT)), "Chat"));
                if ui.add(b).on_hover_text("Show or hide the AI chat (Ctrl+L)").clicked() {
                    self.toggle_chat();
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("OpenSpriteLab").color(Color32::from_gray(120)));
            });
        });
    }

    /// View › GPU canvas (experimental): Vello on the editor's wgpu device.
    fn gpu_menu(&mut self, ui: &mut Ui) {
        match &mut self.gpu {
            Ok(g) => {
                let tip = format!("Render the canvas on the GPU ({}). Effects without a GPU version yet are rendered on the CPU and cached per layer.", g.adapter_name());
                if ui.checkbox(&mut self.gpu_on, "GPU canvas (experimental)").on_hover_text(tip).changed() && !self.gpu_on {
                    g.clear();
                }
            }
            Err(e) => {
                let mut off = false;
                ui.add_enabled(false, egui::Checkbox::new(&mut off, "GPU canvas (experimental)")).on_disabled_hover_text(format!("Unavailable: {e}"));
            }
        }
    }

    /// Agent menu: how to connect an MCP client to the file open in this editor.
    fn agent_menu(&mut self, ui: &mut Ui) {
        // menus lay out justified, which letter-spaces wrapped labels; use a plain column
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.add(ico(Lucide::MessageSquare, 18.0, Some(ACCENT)));
                ui.label(egui::RichText::new("Chat here").strong().size(15.0));
            });
            ui.weak("Tell an AI what to make or change, right in the editor. It runs on Claude or any OpenAI-compatible model, and can use ElevenLabs images and other MCP tools you connect.");
            ui.horizontal(|ui| {
                if ui.button("Open chat (Ctrl+L)").clicked() {
                    self.chat_open = true;
                    self.chat.focus = true;
                    ui.close();
                }
                if ui.button("Connections…").clicked() {
                    self.chat.window.open = true;
                    ui.close();
                }
            });
            ui.separator();
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or("openspritelab".into());
            // point the agent at the file shown here, unless it is the default live file
            let file_arg = match &self.path {
                Some(p) if *p != osl_core::live_path() => format!(" --file {}", shell_quote(&p.display().to_string())),
                _ => String::new(),
            };
            let cmd = format!("claude mcp add openspritelab -- {} mcp{file_arg}", shell_quote(&exe));
            let mut args = vec![json!("mcp")];
            if let Some(p) = self.path.as_ref().filter(|p| **p != osl_core::live_path()) {
                args.push(json!("--file"));
                args.push(json!(p.display().to_string()));
            }
            let config = serde_json::to_string_pretty(&json!({"mcpServers": {"openspritelab": {"command": exe, "args": args}}})).unwrap_or_default();

            ui.horizontal(|ui| {
                ui.add(ico(Lucide::Bot, 18.0, Some(ACCENT)));
                ui.label(egui::RichText::new("Let an AI agent draw").strong().size(15.0));
            });
            ui.weak("Connect Claude Code, Cursor or any MCP client. Whatever the agent draws appears here live, and it sees your edits too.");

            // connection status
            ui.horizontal(|ui| {
                let (dot, text) = match self.last_agent_edit.map(|t| t.elapsed().as_secs()) {
                    Some(s) if s < 60 => (Color32::from_rgb(90, 200, 120), format!("Agent active · last edit {s}s ago")),
                    Some(s) => (Color32::from_rgb(200, 170, 80), format!("Agent connected earlier · last edit {} min ago", s / 60)),
                    None => (Color32::from_gray(110), "No agent edits yet this session".to_string()),
                };
                ui.label(egui::RichText::new("●").color(dot));
                ui.weak(text);
            });
            ui.separator();

            ui.label(egui::RichText::new("1  Add the server (Claude Code)").strong());
            copy_block(ui, "agent_cmd", &cmd);

            egui::CollapsingHeader::new(egui::RichText::new("Other clients: JSON config").weak())
                .id_salt("agent_json")
                .show(ui, |ui| {
                    ui.weak("Paste into your client's MCP settings (Cursor, Claude Desktop, …):");
                    copy_block(ui, "agent_json_cfg", &config);
                });

            ui.label(egui::RichText::new("2  Ask it to draw").strong());
            ui.weak("e.g. \u{201c}Draw a premium gold coin with a crown, check it with critique_sprite.\u{201d}");
            ui.separator();

            ui.label(egui::RichText::new("Live file").strong());
            match &self.path {
                Some(p) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.add(ico(Lucide::File, 14.0, None));
                        ui.label(egui::RichText::new(name).monospace());
                        if ui.small_button("Copy path").clicked() {
                            ui.ctx().copy_text(p.display().to_string());
                        }
                    });
                    ui.add(egui::Label::new(egui::RichText::new(middle_ellipsis(&dir, 64)).weak().small()).truncate())
                        .on_hover_text(p.display().to_string());
                }
                None => {
                    ui.weak("No file open — use File › Save as… so an agent can share it.");
                }
            }
        });
    }

    /// Switch brush engine: loads that preset's full settings (keeping the size).
    fn set_brush_engine(&mut self, engine: &str) {
        self.brush.engine = engine.to_string();
        if engine != "vector" {
            self.brush.spec = osl_core::paint::BrushSpec::preset(engine);
        }
    }

    /// Bring the panel for the active tool's settings forward (Brush panel for brush tools).
    /// Show a panel: bring its tab forward, or add it back if it was closed.
    /// Show a panel: bring its tab forward, or put it back where it lives in the default
    /// layout (next to its usual neighbours; the timeline under the canvas).
    fn open_panel(&mut self, p: Panel) {
        if let Some(path) = self.dock.find_tab(&p) {
            let _ = self.dock.set_active_tab(path);
            return;
        }
        let neighbours: &[Panel] = match p {
            Panel::Colour | Panel::Navigator => &[Panel::Colour, Panel::Navigator, Panel::Inspector, Panel::Brush, Panel::Rulers, Panel::Layers],
            Panel::Inspector | Panel::Brush | Panel::Rulers => &[Panel::Inspector, Panel::Brush, Panel::Rulers, Panel::Colour, Panel::Navigator, Panel::Layers],
            Panel::Layers | Panel::Sprites => &[Panel::Layers, Panel::Sprites, Panel::Inspector, Panel::Brush, Panel::Colour],
            Panel::Timeline | Panel::Canvas => &[],
        };
        let home = neighbours.iter().find_map(|n| self.dock.find_tab(n));
        let placed = match home {
            Some(path) => self.dock.leaf_mut(path.node_path()).map(|leaf| leaf.append_tab(p)).is_ok(),
            None => false,
        };
        if !placed {
            match self.dock.find_tab(&Panel::Canvas) {
                Some(c) if c.surface == egui_dock::SurfaceIndex::main() => {
                    let tree = self.dock.main_surface_mut();
                    if p == Panel::Timeline {
                        tree.split_below(c.node, 0.8, vec![p]);
                    } else {
                        tree.split_right(c.node, 0.75, vec![p]);
                    }
                }
                _ => self.dock.push_to_first_leaf(p),
            }
        }
        if let Some(path) = self.dock.find_tab(&p) {
            let _ = self.dock.set_active_tab(path);
        }
    }

    /// What the editor tells the chat with each message.
    fn chat_context(&self) -> Option<crate::chat::Context> {
        self.path.clone().map(|file| {
            let mut lines = vec![format!("file: {}", file.display())];
            match self.current_sprite() {
                Some(s) => {
                    lines.push(format!("current sprite: \"{}\" (id {}), {}x{}, {} layers", s.name, s.id, s.width, s.height, s.layers.len()));
                    if let Some(l) = self.layer.as_ref().and_then(|l| s.layers.iter().find(|x| &x.id == l)) {
                        lines.push(format!("selected layer: \"{}\" (id {})", l.name, l.id));
                    }
                    if let Some(i) = self.selected.as_ref().and_then(|id| s.layers.iter().flat_map(|l| &l.items).find(|i| &i.id == id)) {
                        lines.push(format!("selected item: \"{}\" (id {}, {})", i.name, i.id, i.shape.type_name()));
                    }
                }
                None => lines.push("no sprite selected".into()),
            }
            let others: Vec<String> = self.project.sprites.iter().take(40).map(|s| format!("{} ({})", s.name, s.id)).collect();
            lines.push(format!("sprites in the project: {}", others.join(", ")));
            crate::chat::Context { file, assets: self.assets_dir(), sprite: self.sprite.clone(), summary: lines.join("\n") }
        })
    }

    fn show_tool_panel(&mut self) {
        let panel = match self.tool {
            Tool::Brush | Tool::Eraser => Some(Panel::Brush),
            Tool::Ruler => Some(Panel::Rulers),
            _ => None,
        };
        if let Some(p) = panel {
            if let Some(path) = self.dock.find_tab(&p) {
                let _ = self.dock.set_active_tab(path);
            }
        }
    }

    /// Brush panel: preset gallery with live previews, stabilizer and pen response, and every
    /// setting of the raster brush engine.
    fn brush_panel(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().id_salt("brush_panel").show(ui, |ui| {
            // leave room for the value box and the label after each slider
            ui.spacing_mut().slider_width = (ui.available_width() - 170.0).max(60.0);
            ui.horizontal(|ui| {
                inspector::color_button(ui, &mut self.brush.color);
                ui.add(egui::Slider::new(&mut self.brush.width, 0.5..=200.0).logarithmic(true).text("size"));
            });
            ui.add(egui::Slider::new(&mut self.brush.opacity, 0.05..=1.0).text("opacity"));

            // preset gallery
            ui.add_space(4.0);
            let cols = ((ui.available_width() + 6.0) / 120.0).floor().max(1.0) as usize;
            let cell = ((ui.available_width() - 6.0 * (cols as f32 - 1.0)) / cols as f32 - 2.0).floor();
            let color = self.brush.color.clone();
            // previews sit on paper that contrasts with the brush colour
            let lum = Color::parse(&color).map(|c| (0.3 * c.0[0] as f32 + 0.59 * c.0[1] as f32 + 0.11 * c.0[2] as f32) / 255.0).unwrap_or(0.0);
            let paper = if lum < 0.55 { Color32::from_rgb(236, 231, 220) } else { Color32::from_rgb(38, 40, 48) };
            let ink = if lum < 0.55 { Color32::from_gray(60) } else { Color32::from_gray(200) };
            egui::Grid::new("brush_presets").spacing([6.0, 6.0]).show(ui, |ui| {
                for (i, e) in BRUSH_ENGINES.iter().enumerate() {
                    let key = (e.to_string(), color.clone());
                    if !self.brush_thumbs.contains_key(&key) {
                        if let Ok(pm) = brush_thumb(e, &color) {
                            self.brush_thumbs.insert(key.clone(), to_texture(ui, &format!("brush_{e}"), &pm));
                        }
                    }
                    let selected = self.brush.engine == *e;
                    let frame = egui::Frame::new()
                        .fill(paper)
                        .stroke(Stroke::new(if selected { 2.5 } else { 1.0 }, if selected { ACCENT } else { ui.visuals().widgets.noninteractive.bg_stroke.color }))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::same(4));
                    let r = frame
                        .show(ui, |ui| {
                            ui.set_width(cell - 10.0);
                            ui.vertical_centered(|ui| {
                                if let Some(t) = self.brush_thumbs.get(&key) {
                                    ui.add(egui::Image::new(t).fit_to_exact_size(Vec2::new(cell - 10.0, (cell - 10.0) * 40.0 / 132.0)));
                                }
                                ui.label(egui::RichText::new(*e).small().color(ink));
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.clicked() {
                        self.set_brush_engine(e);
                    }
                    if (i + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
            if self.brush_thumbs.len() > 64 {
                // colors changed a lot: drop old previews
                self.brush_thumbs.retain(|k, _| k.1 == color);
            }

            ui.add_space(6.0);
            egui::CollapsingHeader::new("Stabilizer & pen").default_open(true).show(ui, |ui| {
                ui.add(egui::Slider::new(&mut self.brush.stabilizer, 0.0..=1.0).text("smoothing")).on_hover_text("Smooths shaky hands: the stroke trails the pen on a short rope (shown while drawing).");
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut self.brush.pressure_gamma, 0.3..=3.0).logarithmic(true).text("pressure curve")).on_hover_text("< 1 soft: a light touch already paints fully · > 1 hard: needs a firm press");
                    match (self.tablet.devices(), self.tablet.pressure(Duration::from_secs(2))) {
                        (_, Some(p)) => ui.weak(format!("tablet pen pressure: {:.0}%", p * 100.0)),
                        (0, None) => ui.weak("no drawing tablet found (mouse: pressure from speed)"),
                        (n, None) => ui.weak(format!("drawing tablet ready ({n} pressure device{})", if n == 1 { "" } else { "s" })),
                    };
                    pressure_curve_preview(ui, self.brush.pressure_gamma);
                });
                ui.add(egui::Slider::new(&mut self.brush.speed, -1.0..=1.0).text("speed")).on_hover_text("< 0: fast strokes get thinner (ink) · > 0: thicker · 0: off");
                ui.horizontal(|ui| self.symmetry_quick(ui));
            });

            if self.brush.engine == "vector" {
                egui::CollapsingHeader::new("Ink ribbon").default_open(true).show(ui, |ui| {
                    ui.add(egui::Slider::new(&mut self.brush.taper_start, 0.0..=1.0).text("taper in"));
                    ui.add(egui::Slider::new(&mut self.brush.taper_end, 0.0..=1.0).text("taper out"));
                    ui.add(egui::Slider::new(&mut self.brush.wobble, 0.0..=10.0).text("hand wobble"));
                    egui::ComboBox::from_label("texture").selected_text(if self.brush.texture.is_empty() { "ink" } else { self.brush.texture.as_str() }).show_ui(ui, |ui| {
                        for t in ["", "pencil", "chalk", "charcoal", "soft", "marker", "watercolor"] {
                            ui.selectable_value(&mut self.brush.texture, t.to_string(), if t.is_empty() { "ink" } else { t });
                        }
                    });
                });
                return;
            }
            let b = &mut self.brush.spec;
            egui::CollapsingHeader::new("Tip").default_open(true).show(ui, |ui| {
                ui.add(egui::Slider::new(&mut b.hardness, 0.0..=1.0).text("hardness"));
                ui.add(egui::Slider::new(&mut b.roundness, 0.05..=1.0).text("roundness"));
                ui.add(egui::Slider::new(&mut b.angle, -90.0..=90.0).suffix("°").text("angle"));
                ui.checkbox(&mut b.follow, "rotate with the stroke");
                ui.add(egui::Slider::new(&mut b.spacing, 0.02..=1.0).logarithmic(true).text("spacing"));
            });
            egui::CollapsingHeader::new("Paint").default_open(true).show(ui, |ui| {
                egui::ComboBox::from_label("mode").selected_text(b.mode.as_str()).show_ui(ui, |ui| {
                    for m in ["paint", "smudge", "blend", "glaze", "light", "glow", "erase"] {
                        ui.selectable_value(&mut b.mode, m.to_string(), m);
                    }
                });
                ui.add(egui::Slider::new(&mut b.flow, 0.02..=1.0).text("flow"));
                ui.add(egui::Slider::new(&mut b.wet, 0.0..=1.0).text("wet mix")).on_hover_text("How much colour the brush picks up from the canvas and mixes in");
                egui::ComboBox::from_label("texture").selected_text(if b.texture.is_empty() { "none" } else { b.texture.as_str() }).show_ui(ui, |ui| {
                    for t in ["", "bristle", "canvas", "chalk", "grain"] {
                        ui.selectable_value(&mut b.texture, t.to_string(), if t.is_empty() { "none" } else { t });
                    }
                });
                if !b.texture.is_empty() {
                    ui.add(egui::Slider::new(&mut b.texture_amount, 0.0..=1.0).text("texture amount"));
                }
            });
            egui::CollapsingHeader::new("Pressure").show(ui, |ui| {
                ui.add(egui::Slider::new(&mut b.size_pressure, 0.0..=1.0).text("→ size"));
                ui.add(egui::Slider::new(&mut b.opacity_pressure, 0.0..=1.0).text("→ opacity"));
            });
            egui::CollapsingHeader::new("Variation").show(ui, |ui| {
                ui.add(egui::Slider::new(&mut b.jitter, 0.0..=1.0).text("scatter"));
                ui.add(egui::Slider::new(&mut b.size_jitter, 0.0..=1.0).text("size jitter"));
                ui.add(egui::Slider::new(&mut b.color_jitter, 0.0..=0.2).text("colour jitter"));
            });
            egui::CollapsingHeader::new("Stroke").show(ui, |ui| {
                ui.add(egui::Slider::new(&mut b.taper, 0.0..=0.5).text("taper"));
                ui.checkbox(&mut b.smooth, "smooth path");
            });
            ui.add_space(4.0);
            if ui.add(icon_text_button(Lucide::RotateCcw, "Reset to preset")).clicked() {
                let e = self.brush.engine.clone();
                self.set_brush_engine(&e);
            }
        });
    }

    fn duplicate_selected(&mut self) {
        if let Some(id) = self.selected.clone() {
            self.begin_edit();
            if let Ok((nid, _)) = self.project.duplicate(&id, [12.0, 12.0]) {
                self.selected = Some(nid);
            }
            self.editing = false;
            self.changed();
        }
    }

    fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            self.begin_edit();
            let _ = self.project.delete(&id);
            self.editing = false;
            self.changed();
        }
    }

    // ------------------------------------------------------------ UI: tool options

    /// The current tool's options: in the tool bar, and again in the canvas right-click menu.
    /// `in_menu`: the right-click menu, which has its own big size / opacity / smoothing sliders.
    fn tool_options(&mut self, ui: &mut Ui, in_menu: bool) {
        match self.tool {
            Tool::Brush | Tool::Eraser => {
                if self.tool == Tool::Brush {
                    inspector::color_button(ui, &mut self.brush.color);
                }
                if !in_menu {
                    ui.add(egui::DragValue::new(&mut self.brush.width).range(0.5..=200.0).speed(0.2).prefix("size "));
                }
                ui.add(egui::DragValue::new(&mut self.brush.taper_start).range(0.0..=1.0).speed(0.01).prefix("taper in "));
                ui.add(egui::DragValue::new(&mut self.brush.taper_end).range(0.0..=1.0).speed(0.01).prefix("out "));
                ui.add(egui::DragValue::new(&mut self.brush.wobble).range(0.0..=10.0).speed(0.05).prefix("wobble "));
                ui.spacing_mut().slider_width = 90.0;
                if !in_menu {
                    ui.add(egui::Slider::new(&mut self.brush.stabilizer, 0.0..=1.0).fixed_decimals(2).text("smoothing")).on_hover_text("Smooths shaky hands: the stroke trails the pen on a rope (shown while drawing). 0 = off. More options in the Brush panel.");
                }
                if self.tool == Tool::Brush {
                    egui::ComboBox::from_id_salt("engine").width(100.0).selected_text(self.brush.engine.as_str()).show_ui(ui, |ui| {
                        for e in BRUSH_ENGINES {
                            if ui.selectable_label(self.brush.engine == e, e).clicked() {
                                self.set_brush_engine(e);
                            }
                        }
                    }).response.on_hover_text("vector = clean ink ribbon; the rest are raster paint brushes with wet mixing");
                }
                if self.brush.engine == "vector" || self.tool == Tool::Eraser {
                egui::ComboBox::from_id_salt("tex").width(90.0).selected_text(if self.brush.texture.is_empty() { "ink" } else { self.brush.texture.as_str() }).show_ui(ui, |ui| {
                    for t in ["", "pencil", "chalk", "charcoal", "soft", "marker", "watercolor"] {
                        ui.selectable_value(&mut self.brush.texture, t.to_string(), if t.is_empty() { "ink" } else { t });
                    }
                });
                }
                if !in_menu {
                    ui.add(egui::DragValue::new(&mut self.brush.opacity).range(0.05..=1.0).speed(0.01).prefix("opacity "));
                }
                self.symmetry_quick(ui);
                ui.checkbox(&mut self.brush.outline, "ink");
                if self.brush.outline {
                    inspector::color_button(ui, &mut self.brush.outline_color);
                    ui.add(egui::DragValue::new(&mut self.brush.outline_width).range(0.5..=20.0).speed(0.1));
                }
                if self.tool == Tool::Brush {
                    self.layer_effects_warning(ui);
                }
            }
            Tool::SelRect | Tool::SelEllipse | Tool::Lasso | Tool::Wand => self.selection_options(ui),
            Tool::Ruler => self.rulers_toolbar(ui),
            Tool::Select => {
                ui.weak("drag to move · corner handles scale · top knob rotates (Shift snaps 15°) · arrows nudge · Ctrl+D duplicates · Del deletes");
            }
            Tool::Fill => fill_tool::fill_toolbar(self, ui),
            Tool::Gradient => fill_tool::gradient_toolbar(self, ui),
            Tool::Eyedropper => {
                ui.weak("click the canvas: picks into the main colour (brush) · Alt+click with any tool picks too");
            }
            Tool::Stamp => {
                egui::ComboBox::from_id_salt("stamp").selected_text(self.stamp.as_str()).show_ui(ui, |ui| {
                    for k in ["icon", "facet", "badge", "diamond", "cushion", "glint", "scroll"] {
                        ui.selectable_value(&mut self.stamp, k.to_string(), k);
                    }
                });
                if self.stamp == "icon" {
                    egui::ComboBox::from_id_salt("icon").selected_text(self.stamp_icon.as_str()).show_ui(ui, |ui| {
                        for k in osl_core::svg::ICONS.split(", ") {
                            ui.selectable_value(&mut self.stamp_icon, k.to_string(), k);
                        }
                    });
                }
                if matches!(self.stamp.as_str(), "facet" | "badge") {
                    ui.add(egui::DragValue::new(&mut self.stamp_sides).range(3..=12).prefix("sides "));
                }
                ui.label("fill");
                inspector::color_button(ui, &mut self.fill_color);
                ui.weak("drag a box · tip: add a Metal effect on the layer for gold");
            }
            _ => {
                ui.label("fill");
                inspector::color_button(ui, &mut self.fill_color);
                ui.label("ink");
                inspector::color_button(ui, &mut self.ink_color);
                ui.add(egui::DragValue::new(&mut self.ink_width).range(0.0..=30.0).speed(0.1));
                ui.add(egui::DragValue::new(&mut self.wobble).range(0.0..=10.0).speed(0.05).prefix("hand-drawn "));
                if self.tool == Tool::Text {
                    ui.add(egui::TextEdit::singleline(&mut self.text_value).desired_width(90.0));
                }
                if self.tool == Tool::Pen && !self.pen_pts.is_empty() {
                    ui.weak(format!("{} points · Enter closes · Shift+Enter open line · Esc cancel", self.pen_pts.len()));
                }
            }
        }
    }

    // ------------------------------------------------------------ UI: left panel (tree)

    fn sprites_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // the tab title already says "Sprites"
            if ui.add(icon_text_button(Lucide::Plus, "New sprite")).clicked() {
                self.show_new_sprite = true;
            }
        });
        if self.show_new_sprite {
            ui.group(|ui| {
                ui.text_edit_singleline(&mut self.new_sprite.0);
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.new_sprite.1).range(8..=4096).prefix("w "));
                    ui.add(egui::DragValue::new(&mut self.new_sprite.2).range(8..=4096).prefix("h "));
                });
                ui.horizontal(|ui| {
                    for (w, h) in [(64, 64), (128, 128), (256, 256), (512, 512)] {
                        if ui.small_button(format!("{w}")).clicked() {
                            self.new_sprite.1 = w;
                            self.new_sprite.2 = h;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Create").clicked() {
                        self.begin_edit();
                        let (n, w, h) = self.new_sprite.clone();
                        let id = self.project.add_sprite(&n, w, h);
                        let _ = self.project.add_layer(&id, "Layer 1");
                        self.sprite = Some(id);
                        self.layer = None;
                        self.fix_selection();
                        self.editing = false;
                        self.show_new_sprite = false;
                        self.changed();
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_new_sprite = false;
                    }
                });
            });
        }
        // animation preview for frame sequences named <base>_NN
        self.play_controls(ui);
        egui::ScrollArea::vertical().id_salt("sprites").show(ui, |ui| {
            let mut pick = None;
            for s in &self.project.sprites {
                let sel = self.sprite.as_deref() == Some(&s.id);
                if ui.selectable_label(sel, format!("{}  {}×{}", s.name, s.width, s.height)).clicked() {
                    pick = Some(s.id.clone());
                }
            }
            if let Some(p) = pick {
                self.sprite = Some(p);
                self.layer = None;
                self.selected = None;
                self.fix_selection();
                self.rev += 1;
            }
        });
    }

    /// Painting onto a layer that has effects (a recipe's lighting, outline, glow...) runs the
    /// paint through them: a faint wash grows dark outline blobs where it builds up. So brush
    /// strokes on such a layer go onto a clean layer above it, unless "paint into effects" is on.
    /// Shown next to the brush options while the selected layer has effects.
    fn layer_effects_warning(&mut self, ui: &mut Ui) {
        let Some(lid) = self.layer.clone() else { return };
        let Some(layer) = self.current_sprite().and_then(|s| s.layers.iter().find(|l| l.id == lid)) else { return };
        if layer.effects.is_empty() {
            return;
        }
        let mut names: Vec<&str> = layer.effects.iter().map(|e| e.type_name()).collect();
        names.dedup();
        let effects = names.join(", ").replace('_', " ");
        ui.separator();
        let (label, tip) = if self.brush.into_effects {
            ("⚠ painting into layer effects", format!("Layer \"{}\" has effects ({effects}). Your paint goes through them, so a light wash can turn into dark outlined blobs.", layer.name))
        } else {
            ("layer has effects: strokes go on a new layer", format!("Layer \"{}\" has effects ({effects}) that would change your paint, so brush strokes go on a clean \"paint\" layer right above it.", layer.name))
        };
        ui.colored_label(if self.brush.into_effects { ui.visuals().warn_fg_color } else { ui.visuals().weak_text_color() }, label).on_hover_text(tip);
        ui.checkbox(&mut self.brush.into_effects, "paint into effects").on_hover_text("Paint straight onto this layer, through its effects (lighting, outline, glow...)");
    }

    /// Before a brush stroke: pick the layer it goes on. With no layer yet, or on a layer whose
    /// effects would change the paint (unless the user asked to paint into them), that is a clean
    /// "paint" layer: the one already sitting right above, or a new one. Made now rather than on
    /// release so the live preview draws on it; it joins the stroke's undo step.
    fn paint_layer_for_stroke(&mut self) {
        let Some(sid) = self.sprite.clone() else { return };
        let Some(s) = self.current_sprite() else { return };
        let at = match self.layer.as_deref().and_then(|lid| s.layers.iter().position(|l| l.id == lid)) {
            Some(i) if s.layers[i].effects.is_empty() || self.brush.into_effects => return,
            Some(i) => Some(i),
            None => None,
        };
        if let Some(i) = at {
            // reuse a clean paint layer made earlier straight above this one
            if let Some(up) = s.layers.get(i + 1).filter(|l| l.name.starts_with("paint") && l.effects.is_empty() && l.mask.is_none() && l.visible && !l.locked) {
                self.layer = Some(up.id.clone());
                return;
            }
        }
        let from = at.map(|i| s.layers[i].name.clone());
        self.begin_edit();
        let Ok(new) = self.project.add_layer(&sid, "paint") else { return };
        if let (Some(i), Ok(s)) = (at, self.project.sprite_mut(&sid)) {
            if let Some(pos) = s.layers.iter().position(|l| l.id == new) {
                let mut l = s.layers.remove(pos);
                l.group = s.layers[i].group.clone();
                s.layers.insert(i + 1, l);
            }
        }
        self.layer = Some(new);
        self.status = match from {
            Some(n) => format!("\"{n}\" has effects: painting on a new layer above it"),
            None => "painting on a new layer".into(),
        };
        self.changed();
    }

    /// Canvas right-click menu: the current tool's own settings first (size, colour, engine,
    /// shape options...), then actions for the selection, then general ones.
    fn canvas_menu(&mut self, ui: &mut Ui) {
        ui.set_max_width(340.0);
        let (icon, tip) = Tool::ALL.iter().find(|t| t.0 == self.tool).map(|t| (t.1, t.2)).unwrap_or((Lucide::MousePointer2, ""));
        let name = tip.split([':', '(', '/']).next().unwrap_or(tip).trim().to_string();
        ui.horizontal(|ui| {
            ui.add(icon.size(15.0).stroke_width(1.75).color(Color32::from_gray(220)).image());
            ui.strong(name);
        });
        if matches!(self.tool, Tool::Brush | Tool::Eraser) {
            // big, easy size and opacity sliders first: the things changed most mid-painting
            ui.spacing_mut().slider_width = 200.0;
            ui.add(egui::Slider::new(&mut self.brush.width, 0.5..=200.0).logarithmic(true).fixed_decimals(1).text("size"));
            ui.add(egui::Slider::new(&mut self.brush.opacity, 0.05..=1.0).fixed_decimals(2).text("opacity"));
            ui.add(egui::Slider::new(&mut self.brush.stabilizer, 0.0..=1.0).fixed_decimals(2).text("smoothing"));
        }
        ui.horizontal_wrapped(|ui| self.tool_options(ui, true));
        if self.tool == Tool::Select {
            if let Some(id) = self.selected.clone() {
                ui.separator();
                if ui.button("Duplicate").clicked() {
                    self.duplicate_selected();
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    self.delete_selected();
                    ui.close();
                }
                if self.selected_is_image() {
                    ui.menu_button("Remove background", |ui| self.clean_controls(ui, true));
                }
                let pos = self.current_sprite().and_then(|s| s.layers.iter().find_map(|l| l.items.iter().position(|i| i.id == id).map(|p| (p, l.items.len()))));
                if let Some((p, n)) = pos {
                    ui.horizontal(|ui| {
                        for (label, to) in [("Bring to front", n - 1), ("Send to back", 0)] {
                            if ui.add_enabled(p != to, egui::Button::new(label)).clicked() {
                                self.begin_edit();
                                let _ = self.project.reorder(&id, Some(to), None);
                                self.editing = false;
                                self.changed();
                                ui.close();
                            }
                        }
                    });
                }
            }
        }
        ui.separator();
        let busy = self.gen_icon.busy();
        if ui.add_enabled(!busy && self.sprite.is_some(), egui::Button::new("Generate icon with ElevenLabs…")).clicked() {
            self.gen_icon.open = true;
            ui.close();
        }
        if busy {
            ui.weak("an icon is being generated…");
        }
        if ui.button("New layer").clicked() {
            if let Some(sid) = self.sprite.clone() {
                self.begin_edit();
                self.layer = self.project.add_layer(&sid, "").ok();
                self.editing = false;
                self.changed();
            }
            ui.close();
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(self.history.can_undo(), egui::Button::new("Undo")).clicked() {
                self.undo();
                ui.close();
            }
            if ui.add_enabled(self.history.can_redo(), egui::Button::new("Redo")).clicked() {
                self.redo();
                ui.close();
            }
        });
    }

    /// Where generated icons are saved: `<project>_assets/` next to the file, or the app's folder.
    fn assets_dir(&self) -> PathBuf {
        match &self.path {
            Some(p) => {
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
                p.with_file_name(format!("{stem}_assets"))
            }
            None => osl_core::live_path().with_file_name("assets"),
        }
    }

    /// A new layer above the current one, in the same group (or on top when nothing's selected).
    fn new_layer_here(&mut self, sid: &str) {
        self.begin_edit();
        if let Ok(new) = self.project.add_layer(sid, "") {
            if let (Some(cur), Ok(s)) = (self.layer.clone(), self.project.sprite_mut(sid)) {
                if let (Some(from), Some(at)) = (s.layers.iter().position(|l| l.id == new), s.layers.iter().position(|l| l.id == cur)) {
                    let mut l = s.layers.remove(from);
                    l.group = s.layers[at].group.clone();
                    s.layers.insert(at + 1, l);
                }
            }
            self.layer = Some(new);
        }
        self.editing = false;
        self.changed();
    }

    fn layers_panel(&mut self, ui: &mut Ui) {
        let Some(sid) = self.sprite.clone() else {
            ui.weak("No sprite selected");
            return;
        };
        let mut action: Option<(&str, String)> = None;
        ui.horizontal(|ui| {
            if ui.add(icon_text_button(Lucide::Plus, "New layer")).on_hover_text("Add a layer above the selected one (in its group)").clicked() {
                action = Some(("new", String::new()));
            }
            if ui.add(icon_text_button(Lucide::FolderPlus, "Group")).on_hover_text("Put the selected layer in a new group (folder). Move other layers in with the arrows, or right-click a layer.").clicked() {
                action = Some(("group", String::new()));
            }
        });
        let Some(sprite) = self.current_sprite().cloned() else { return };
        let mut group_edit: Option<(String, Value)> = None;
        let mut shown_groups: Vec<String> = vec![];
        egui::ScrollArea::vertical().id_salt("layers").show(ui, |ui| {
            for (li, layer) in sprite.layers.iter().enumerate().rev() {
                let group = sprite.group_of(layer);
                if let Some(g) = group {
                    if !shown_groups.contains(&g.id) {
                        shown_groups.push(g.id.clone());
                        // group (folder) row
                        let r = ui.horizontal(|ui| {
                            if small_icon_button(ui, if g.visible { Lucide::Eye } else { Lucide::EyeOff }, "show / hide the group").clicked() {
                                group_edit = Some((g.id.clone(), serde_json::json!({"visible": !g.visible})));
                            }
                            let fold = if g.collapsed { Lucide::ChevronRight } else { Lucide::ChevronDown };
                            if small_icon_button(ui, fold, if g.collapsed { "open the group" } else { "fold the group" }).clicked() {
                                group_edit = Some((g.id.clone(), serde_json::json!({"collapsed": !g.collapsed})));
                            }
                            ui.add(Lucide::Folder.size(14.0).stroke_width(1.75).color(Color32::from_gray(200)).image());
                            let mut label = egui::RichText::new(&g.name).strong();
                            if g.opacity < 0.999 {
                                label = egui::RichText::new(format!("{} · {:.0}%", g.name, g.opacity * 100.0)).strong();
                            }
                            let name_resp = ui.add(egui::Label::new(label).sense(egui::Sense::click())).on_hover_text("click: fold / open · right-click: group options");
                            if name_resp.clicked() {
                                group_edit = Some((g.id.clone(), serde_json::json!({"collapsed": !g.collapsed})));
                            }
                            if g.locked {
                                ui.add(Lucide::Lock.size(12.0).color(Color32::from_gray(160)).image());
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if small_icon_button(ui, Lucide::ChevronDown, "move the group down").clicked() {
                                    action = Some(("gdown", g.id.clone()));
                                }
                                if small_icon_button(ui, Lucide::ChevronUp, "move the group up").clicked() {
                                    action = Some(("gup", g.id.clone()));
                                }
                            });
                            name_resp
                        });
                        sticky_context_menu(&r.inner, |ui| {
                            let mut name = g.name.clone();
                            ui.horizontal(|ui| {
                                ui.label("name");
                                if ui.text_edit_singleline(&mut name).changed() {
                                    group_edit = Some((g.id.clone(), serde_json::json!({"name": name})));
                                }
                            });
                            let mut op = g.opacity;
                            if ui.add(egui::Slider::new(&mut op, 0.0..=1.0).fixed_decimals(2).text("opacity")).changed() {
                                group_edit = Some((g.id.clone(), serde_json::json!({"opacity": op})));
                            }
                            let mut locked = g.locked;
                            if ui.checkbox(&mut locked, "locked").changed() {
                                group_edit = Some((g.id.clone(), serde_json::json!({"locked": locked})));
                            }
                            ui.separator();
                            if ui.button("Ungroup (keep layers)").clicked() {
                                action = Some(("ungroup", g.id.clone()));
                                ui.close();
                            }
                            if ui.button("Delete group and its layers").clicked() {
                                action = Some(("gdel", g.id.clone()));
                                ui.close();
                            }
                        });
                    }
                    if g.collapsed {
                        continue;
                    }
                }
                let indent = if group.is_some() { 18.0 } else { 0.0 };
                let lid = &layer.id;
                let sel = self.layer.as_deref() == Some(lid);
                let r = ui.horizontal(|ui| {
                    ui.add_space(indent);
                    if small_icon_button(ui, if layer.visible { Lucide::Eye } else { Lucide::EyeOff }, "visibility").clicked() {
                        action = Some(("toggle", lid.clone()));
                    }
                    let name_resp = ui.selectable_label(sel, egui::RichText::new(&layer.name).strong()).on_hover_text("right-click: group options");
                    if name_resp.clicked() {
                        action = Some(("layer", lid.clone()));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if small_icon_button(ui, Lucide::Trash, "delete layer").clicked() {
                            action = Some(("del", lid.clone()));
                        }
                        if small_icon_button(ui, Lucide::ChevronDown, "move down (steps into / out of groups)").clicked() {
                            action = Some(("down", lid.clone()));
                        }
                        if small_icon_button(ui, Lucide::ChevronUp, "move up (steps into / out of groups)").clicked() {
                            action = Some(("up", lid.clone()));
                        }
                    });
                    name_resp
                });
                sticky_context_menu(&r.inner, |ui| {
                    if layer.group.is_some() {
                        if ui.button("Remove from group").clicked() {
                            action = Some(("leave", lid.clone()));
                            ui.close();
                        }
                    } else {
                        if ui.button("New group with this layer").clicked() {
                            action = Some(("group_one", lid.clone()));
                            ui.close();
                        }
                        if let Some(below) = li.checked_sub(1).map(|i| &sprite.layers[i]) {
                            let label = match sprite.group_of(below) {
                                Some(g) => format!("Move into group \"{}\" below", g.name),
                                None => format!("Group with \"{}\" below", below.name),
                            };
                            if ui.button(label).clicked() {
                                action = Some(("group_below", lid.clone()));
                                ui.close();
                            }
                        }
                    }
                    if ui.button("Delete layer").clicked() {
                        action = Some(("del", lid.clone()));
                        ui.close();
                    }
                });
                for item in layer.items.iter().rev() {
                    ui.horizontal(|ui| {
                        ui.add_space(22.0 + indent);
                        let s = self.selected.as_deref() == Some(&item.id);
                        if ui.selectable_label(s, format!("{} · {}", item.name, item.shape.type_name())).clicked() {
                            action = Some(("item", item.id.clone()));
                        }
                    });
                }
            }
        });
        if let Some((g, patch)) = group_edit {
            self.begin_edit();
            if let Err(e) = self.project.update_group(&g, &patch) {
                self.status = e;
            }
            // (the edit group closes when the pointer is released, so a slider drag is one undo)
            self.changed();
        }
        if let Some((a, id)) = action {
            self.begin_edit();
            match a {
                "new" => self.new_layer_here(&sid),
                "group" | "group_one" => {
                    let lid = if a == "group" { self.layer.clone() } else { Some(id) };
                    match lid {
                        Some(l) => {
                            let _ = self.project.group_layers(&[l], "");
                        }
                        None => {
                            // nothing selected: a new layer in a new group
                            if let Ok(l) = self.project.add_layer(&sid, "") {
                                let _ = self.project.group_layers(std::slice::from_ref(&l), "");
                                self.layer = Some(l);
                            }
                        }
                    }
                }
                "group_below" => {
                    let below = sprite.layers.iter().position(|l| l.id == id).and_then(|i| i.checked_sub(1)).map(|i| sprite.layers[i].clone());
                    if let Some(b) = below {
                        match b.group {
                            Some(g) => {
                                if let Ok(l) = self.project.layer_mut(&id) {
                                    l.group = Some(g);
                                }
                                self.project.tidy_groups();
                            }
                            None => {
                                let _ = self.project.group_layers(&[b.id, id], "");
                            }
                        }
                    }
                }
                "leave" => {
                    if let Ok(l) = self.project.layer_mut(&id) {
                        l.group = None;
                    }
                    self.project.tidy_groups();
                }
                "ungroup" => {
                    let _ = self.project.ungroup(&id);
                }
                "gdel" => {
                    let _ = self.project.delete_group(&id);
                    self.fix_selection();
                }
                "gup" | "gdown" => {
                    let _ = self.project.step_group(&id, a == "gup");
                }
                "layer" => {
                    self.layer = Some(id);
                    self.selected = None;
                }
                "item" => {
                    if let Some(NodeRef::Item(s, l, _)) = self.project.locate(&id) {
                        self.layer = Some(self.project.sprites[s].layers[l].id.clone());
                    }
                    self.selected = Some(id);
                    self.tool = Tool::Select;
                }
                "toggle" => {
                    if let Ok(l) = self.project.layer_mut(&id) {
                        l.visible = !l.visible;
                    }
                }
                "del" => {
                    let _ = self.project.delete(&id);
                    self.fix_selection();
                }
                "up" | "down" => {
                    let _ = self.project.step_layer(&id, a == "up");
                }
                _ => {}
            }
            self.editing = false;
            self.changed();
        }
    }

    // ------------------------------------------------------------ UI: right panel (inspector)

    fn inspector_panel(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(id) = self.selected.clone() {
                ui.heading("Item");
                self.material_picker(ui, &id);
                if self.selected_is_image() {
                    egui::CollapsingHeader::new(egui::RichText::new("Remove background").strong()).id_salt("clean_bg").default_open(true).show(ui, |ui| self.clean_controls(ui, true));
                    ui.separator();
                }
                self.edit_node(ui, &id, &["id", "effects"]);
                self.effects_editor(ui, &id);
                ui.horizontal(|ui| {
                    if ui.button("Duplicate").clicked() {
                        self.duplicate_selected();
                    }
                    if ui.button("Delete").clicked() {
                        self.delete_selected();
                    }
                });
                ui.separator();
            }
            if let Some(lid) = self.layer.clone() {
                ui.heading("Layer");
                self.edit_node(ui, &lid, &["id", "items", "effects", "mask"]);
                ui.separator();
                self.mask_controls(ui, &lid);
                if ui.add(icon_text_button(Lucide::Paintbrush, "Paint form")).on_hover_text("Paint this layer's shape with shadow / light / highlight brush strokes on a clipping layer above (uses the fill and brush colors)").clicked() {
                    let base = Color::parse(&self.fill_color).unwrap_or(Color::WHITE);
                    let fp = osl_core::paint::FormParams {
                        shadow: base.deepen(0.65),
                        light: base.brighten(0.45),
                        highlight: base.brighten(0.9),
                        brush: if self.brush.engine == "vector" { "oil".into() } else { self.brush.engine.clone() },
                        seed: (self.rev % 1000) as u32,
                        ..Default::default()
                    };
                    self.begin_edit();
                    match self.project.paint_form(&lid, None, &fp) {
                        Ok(_) => self.status = "painted form".into(),
                        Err(e) => self.status = e,
                    }
                    self.editing = false;
                    self.changed();
                }
                self.effects_editor(ui, &lid);
                ui.separator();
            }
            if let Some(sid) = self.sprite.clone() {
                ui.heading("Sprite");
                self.edit_node(ui, &sid, &["id", "layers", "groups", "light"]);
                self.light_control(ui, &sid);
                ui.horizontal_wrapped(|ui| {
                    ui.label("finish");
                    for f in osl_core::styles::FINISHES {
                        if ui.small_button(f.name).on_hover_text(f.about).clicked() {
                            if let Ok(post) = osl_core::styles::finish_effects(f.name) {
                                self.begin_edit();
                                if self.project.patch(&sid, &json!({ "post": post })).is_ok() {
                                    self.changed();
                                }
                            }
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("palette");
                    let pal = self.project.palette.clone();
                    for c in pal {
                        let r = inspector::swatch(ui, c, false).on_hover_text("click: fill colour · right-click: brush colour");
                        if r.clicked() {
                            self.fill_color = c.to_hex();
                        } else if r.secondary_clicked() {
                            self.brush.color = c.to_hex();
                        }
                    }
                });
            }
        });
    }

    /// Generic node editor; `hide` lists keys not shown.
    fn edit_node(&mut self, ui: &mut Ui, id: &str, hide: &[&str]) {
        let Ok(mut v) = self.project.node_json(id) else { return };
        let mut changed = false;
        if let Value::Object(o) = &mut v {
            let mut keys: Vec<String> = o.keys().filter(|k| !hide.contains(&k.as_str())).cloned().collect();
            let order = ["name", "visible", "locked", "opacity", "blend", "width", "height", "background", "pivot", "tags", "transform", "shape", "style"];
            keys.sort_by_key(|k| order.iter().position(|x| x == k).unwrap_or(99));
            for k in keys {
                let child = o.get_mut(&k).unwrap();
                if k == "blend" {
                    let mut cur = child.as_str().unwrap_or("normal").to_string();
                    egui::ComboBox::from_label("blend").selected_text(&cur).show_ui(ui, |ui| {
                        for b in ["normal", "multiply", "screen", "overlay", "add", "darken", "lighten", "color_dodge"] {
                            if ui.selectable_value(&mut cur, b.to_string(), b).changed() {
                                changed = true;
                            }
                        }
                    });
                    *child = json!(cur);
                    continue;
                }
                if k == "tags" {
                    continue;
                }
                changed |= inspector::edit(ui, &k, child, egui::Id::unique(id));
            }
        }
        if changed {
            self.begin_edit();
            if self.project.patch(id, &v).is_ok() {
                self.changed();
            }
        }
    }

    /// Material combo for an item: picking one sets `material` (tinted with the fill color
    /// when shift is held), "none" clears it.
    fn material_picker(&mut self, ui: &mut Ui, id: &str) {
        let Ok(v) = self.project.node_json(id) else { return };
        let cur = v.get("material").and_then(|m| m.get("name").or(Some(m))).and_then(|n| n.as_str()).unwrap_or("none").to_string();
        let mut pick = None;
        egui::ComboBox::from_label("material").selected_text(&cur).show_ui(ui, |ui| {
            if ui.selectable_label(cur == "none", "none").clicked() {
                pick = Some("none".to_string());
            }
            for m in osl_core::materials::MATERIALS {
                if ui.selectable_label(cur == m.name, m.name).on_hover_text(m.about).clicked() {
                    pick = Some(m.name.to_string());
                }
            }
        });
        if let Some(name) = pick {
            let tint = ui.input(|i| i.modifiers.shift);
            let m = if name == "none" {
                Value::Null
            } else if tint {
                json!({"name": name, "color": self.fill_color})
            } else {
                json!(name)
            };
            self.begin_edit();
            if self.project.patch(id, &json!({ "material": Value::Null })).is_ok() && self.project.patch(id, &json!({ "material": m })).is_ok() {
                self.changed();
            }
        }
    }

    /// Global key light: a checkbox and an angle dial every effect follows.
    fn light_control(&mut self, ui: &mut Ui, sid: &str) {
        let Ok(v) = self.project.node_json(sid) else { return };
        let light = v.get("light").filter(|l| !l.is_null()).cloned();
        let mut on = light.is_some();
        let mut angle = light.as_ref().and_then(|l| l["angle"].as_f64()).unwrap_or(120.0) as f32;
        let mut changed = false;
        ui.horizontal(|ui| {
            changed |= ui.checkbox(&mut on, "key light").on_hover_text("one light direction for every bevel, specular, metal, gem and shadow in this sprite").changed();
            if on {
                changed |= ui.add(egui::Slider::new(&mut angle, 0.0..=360.0).suffix("°")).changed();
            }
        });
        if changed {
            let l = if on { json!({"angle": angle}) } else { Value::Null };
            self.begin_edit();
            if self.project.patch(sid, &json!({ "light": l })).is_ok() {
                self.changed();
            }
        }
    }

    fn effects_editor(&mut self, ui: &mut Ui, lid: &str) {
        let Ok(v) = self.project.node_json(lid) else { return };
        let mut effects = v.get("effects").cloned().unwrap_or(json!([]));
        let mut changed = false;
        let mut remove = None;
        let mut swap = None;
        ui.horizontal(|ui| {
            ui.strong("Effects");
            egui::containers::menu::MenuButton::from_button(icon_text_button(Lucide::Plus, "add")).ui(ui, |ui| {
                let (w, h) = self.current_sprite().map(|s| (s.width as f32, s.height as f32)).unwrap_or((256.0, 256.0));
                let presets = [
                    ("outline", json!({"type":"outline","color":"#1b1b22","width":3})),
                    ("glow", json!({"type":"glow","color":"#ff3355","radius":12,"strength":1})),
                    ("inner glow", json!({"type":"inner_glow","color":"#ffffff80","radius":8,"strength":1})),
                    ("drop shadow", json!({"type":"drop_shadow","color":"#00000066","dx":3,"dy":5,"blur":4})),
                    ("bevel", json!({"type":"bevel","size":4,"angle":120,"strength":1})),
                    ("metal (gold, silver…)", json!({"type":"metal","preset":"gold","size":5,"angle":120,"detail":0.35})),
                    ("gloss", json!({"type":"gloss","opacity":0.55,"inset":4,"height":0.5})),
                    ("emboss (3D bevel)", json!({"type":"emboss","size":6,"profile":"chisel","depth":1,"angle":120,"elevation":35,"specular":0.8,"shininess":28,"inset":false})),
                    ("inner shadow", json!({"type":"inner_shadow","color":"#000000a0","dx":1.5,"dy":3,"blur":3})),
                    ("form light (rendered volume)", json!({"type":"form_light","shadow":"#28103c","light":"#fff4d6","highlight":"#ffffff","angle":120,"elevation":35,"size":0,"occlusion":0.5,"specular":0.5,"shininess":28,"amount":1})),
                    ("gemstone (inner light)", json!({"type":"gemstone","angle":120,"glow":1,"sparkles":4,"seed":0})),
                    ("bloom", json!({"type":"bloom","threshold":0.78,"radius":6,"strength":0.5})),
                    ("sharpen", json!({"type":"sharpen","amount":0.5,"radius":1.2})),
                    ("cel shade", json!({"type":"cel_shade","amount":0.5,"softness":0.15})),
                    ("rim light", json!({"type":"rim_light","color":"#ffffffaa","width":3,"angle":120,"softness":0,"strength":1})),
                    ("kicker (soft back rim)", json!({"type":"rim_light","color":"#ffb0e8c0","width":8,"angle":320,"softness":0.8,"strength":1})),
                    ("outline stack (light / color / ink)", json!({"type":"outline_stack","rings":[{"color":"#fff6c0e0","width":1.2,"inner":true},{"color":"#ff8a1c","bottom":"#c83a00","width":4},{"color":"#3a0a00","width":2.5}]})),
                    ("extrude (3D depth)", json!({"type":"extrude","dx":0,"dy":8,"color":"#a0146e","far":"#3a0630"})),
                    ("sparkle (star glints)", json!({"type":"sparkle","count":4,"size":14,"color":"#ffffff","threshold":0.8,"seed":0})),
                    ("gradient overlay", json!({"type":"color_overlay","paint":{"linear":{"from":[0,0],"to":[0,h],"stops":[[0,"#ffffff"],[1,"#5a2ca0"]]}},"mode":"multiply","opacity":1})),
                    ("noise / grain", json!({"type":"noise","amount":0.2,"scale":2})),
                    ("hatching", json!({"type":"hatch","color":"#14141e96","spacing":5,"angle":120,"coverage":0.45})),
                    ("color adjust", json!({"type":"color_adjust","hue":0,"saturation":1,"brightness":0,"contrast":1})),
                    ("blur", json!({"type":"blur","radius":3})),
                    ("pixelate", json!({"type":"pixelate","size":(w.max(h)/64.0).max(2.0).round(),"colors":0})),
                ];
                for (n, e) in presets {
                    if ui.button(n).clicked() {
                        effects.as_array_mut().unwrap().push(e);
                        changed = true;
                    }
                }
            });
            egui::containers::menu::MenuButton::from_button(icon_text_button(Lucide::WandSparkles, "style")).ui(ui, |ui| {
                // premium presets replace the stack; tinted with the current fill color
                let tint = Color::parse(&self.fill_color);
                let size = self.current_sprite().map(|s| (s.width.min(s.height) as f32 * 0.024).max(2.0)).unwrap_or(6.0);
                for st in osl_core::styles::STYLES {
                    if ui.button(st.name).on_hover_text(st.about).clicked() {
                        if let Ok(fx) = osl_core::styles::style_effects(st.name, tint, size) {
                            effects = serde_json::to_value(fx).unwrap_or(json!([]));
                            changed = true;
                        }
                    }
                }
            });
        });
        let n = effects.as_array().map(|a| a.len()).unwrap_or(0);
        for i in 0..n {
            let e = &mut effects[i];
            let name = e.get("type").and_then(|t| t.as_str()).unwrap_or("?").to_string();
            ui.push_id(i, |ui| {
                egui::CollapsingHeader::new(&name).id_salt(egui::Id::unique(lid).with(i)).default_open(false).show(ui, |ui| {
                    if let Value::Object(o) = e {
                        let keys: Vec<String> = o.keys().filter(|k| *k != "type").cloned().collect();
                        for k in keys {
                            changed |= inspector::edit(ui, &k, o.get_mut(&k).unwrap(), egui::Id::unique(lid).with(i));
                        }
                    }
                    ui.horizontal(|ui| {
                        if small_icon_button(ui, Lucide::ChevronUp, "move up").clicked() && i > 0 {
                            swap = Some((i, i - 1));
                        }
                        if small_icon_button(ui, Lucide::ChevronDown, "move down").clicked() && i + 1 < n {
                            swap = Some((i, i + 1));
                        }
                        if ui.small_button("remove").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            });
        }
        if let Some(i) = remove {
            effects.as_array_mut().unwrap().remove(i);
            changed = true;
        }
        if let Some((a, b)) = swap {
            effects.as_array_mut().unwrap().swap(a, b);
            changed = true;
        }
        if changed {
            self.begin_edit();
            if self.project.patch(lid, &json!({ "effects": effects })).is_ok() {
                self.changed();
            }
        }
    }

    // ------------------------------------------------------------ canvas

    fn shape_style(&self) -> Style {
        Style {
            fill: Color::parse(&self.fill_color).map(Paint::Solid),
            stroke: (self.ink_width > 0.0).then(|| StrokeStyle { color: Color::parse(&self.ink_color).unwrap_or(Color::BLACK), width: self.ink_width }),
            wobble: self.wobble,
            ..Default::default()
        }
    }

    /// Create the shape for a drag from a to b (sprite coords).
    fn create_from_drag(&mut self, a: [f32; 2], b: [f32; 2]) {
        let (mut w, mut h) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
        let clicked = w < 4.0 && h < 4.0;
        if clicked {
            w = 96.0;
            h = 96.0;
        }
        let c = if clicked { a } else { [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0] };
        let mut style = self.shape_style();
        let shape = match self.tool {
            Tool::Rect => Shape::Rect { w, h, radius: 0.0, chamfer: 0.0 },
            Tool::Ellipse => Shape::Ellipse { rx: w / 2.0, ry: h / 2.0 },
            Tool::Polygon => Shape::Polygon { sides: 5, radius: w.min(h) / 2.0, inner_radius: Some(w.min(h) / 4.5) },
            Tool::Bone => Shape::Bone { length: w.max(h), thickness: w.max(h) * 0.2, knob: None },
            Tool::Chain => {
                let (len, ang) = if clicked { (160.0, 0.0) } else { (((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt(), (b[1] - a[1]).atan2(b[0] - a[0])) };
                let sag = len * 0.18;
                let pts: Vec<[f32; 2]> = (0..=6).map(|i| { let t = i as f32 / 6.0; [-len / 2.0 + len * t, sag * (1.0 - (2.0 * t - 1.0).powi(2))] }).collect();
                let id = self.project.add_item(&self.layer.clone().unwrap(), "chain",
                    Shape::Chain { points: pts, link_length: 26.0, link_width: 16.0, thickness: 4.5, smooth: true },
                    Some(Style { fill: Color::parse("#8d99a6").map(Paint::Solid), ..style.clone() }),
                    Transform { x: c[0], y: c[1], rotation: ang.to_degrees(), ..Default::default() });
                self.selected = id.ok();
                return;
            }
            Tool::Slash => {
                style.stroke = None;
                Shape::Slash { length: w.max(h), width: w.max(h) * 0.09, count: 3, spacing: None, curve: 0.35 }
            }
            Tool::Frame => Shape::Frame { w, h, thickness: w.min(h) * 0.06, chamfer: None, ornaments: true },
            Tool::Gem => Shape::Gem { radius: w.min(h) / 2.0, sides: 7, irregularity: 0.25, aspect: (h / w.max(1.0)).clamp(0.6, 1.6), seed: (self.rev % 97) as u32 },
            Tool::Cloud => Shape::Cloud { w, h, lumps: 7, seed: (self.rev % 97) as u32 },
            Tool::Sparks => {
                style.stroke = None;
                Shape::Sparks { count: 20, rx: w / 2.0, ry: h / 2.0, size: (w.max(h) * 0.06).max(4.0), seed: (self.rev % 97) as u32, kind: "diamond".into() }
            }
            Tool::Text => Shape::Text { text: self.text_value.clone(), size: if clicked { 64.0 } else { h }, weight: 0.2, spacing: 0.0 },
            Tool::Flame => {
                style.stroke = None;
                style.fill = Color::parse("#ff6a1f").map(Paint::Solid);
                let base = if clicked { [a[0], a[1] + 48.0] } else { [c[0], a[1].max(b[1])] };
                let id = self.project.add_item(&self.layer.clone().unwrap(), "flame", Shape::Flame { w, h, tongues: 5, seed: (self.rev % 97) as u32 }, Some(style), Transform::at(base[0], base[1]));
                self.selected = id.ok();
                return;
            }
            Tool::Lightning => {
                style.stroke = None;
                style.fill = Color::parse("#7fd8ff").map(Paint::Solid);
                Shape::Lightning { length: h.max(w), width: (w.min(h) * 0.12).clamp(4.0, 40.0), branches: 3, seed: (self.rev % 97) as u32 }
            }
            Tool::Burst => Shape::Burst { radius: w.min(h) / 2.0, inner_radius: None, spikes: 14, seed: (self.rev % 97) as u32 },
            Tool::Ring => {
                style.stroke = None;
                Shape::Ring { radius: w.min(h) / 2.0, thickness: (w.min(h) * 0.08).max(2.0), sweep: 360.0, start: 0.0 }
            }
            Tool::Swirl => {
                style.stroke = None;
                Shape::Swirl { radius: w.min(h) / 2.0, width: w.min(h) * 0.16, arms: 3, turns: 0.8 }
            }
            Tool::Leaf => Shape::Leaf { length: w.max(h), width: w.min(h) * 0.5, curve: 0.25, vein: true },
            Tool::Stamp => {
                let m = w.min(h);
                match self.stamp.as_str() {
                    "facet" => {
                        style.stroke = None;
                        Shape::Facet { sides: self.stamp_sides, radius: m / 2.0, table: 0.5, contrast: 1.0, rotate: 0.0 }
                    }
                    "badge" => Shape::Badge { sides: self.stamp_sides, radius: m / 2.0, thickness: m * 0.08, corner: m * 0.04, ornaments: true },
                    "diamond" => Shape::Diamond { width: w, seed: (self.rev % 97) as u32 },
                    "cushion" => Shape::Cushion { w, h, trim: None, tassels: true },
                    "glint" => {
                        style.stroke = None;
                        style.fill = Some(Paint::Solid(Color::WHITE));
                        Shape::Glint { size: m, rays: 8 }
                    }
                    "scroll" => {
                        // the shape hangs below its origin: lift it so it fills the dragged box
                        let id = self.project.add_item(&self.layer.clone().unwrap(), "scroll", Shape::Scroll { w, h, curl: 1.5, mirror: true, style: "clasp".into(), leaves: 2, spread: 0.0, weight: 1.0 }, Some(style), Transform::at(c[0], c[1] - h / 2.0));
                        self.selected = id.ok();
                        return;
                    }
                    _ => Shape::Icon { name: self.stamp_icon.clone(), size: m },
                }
            }
            _ => return,
        };
        let rot = if matches!(self.tool, Tool::Leaf) && h > w { 90.0 } else { 0.0 };
        let name = shape.type_name().to_string();
        if let Some(l) = self.layer.clone() {
            self.selected = self.project.add_item(&l, &name, shape, Some(style), Transform::at(c[0], c[1]).rot(rot)).ok();
        }
    }

    fn finish_pen(&mut self, closed: bool) {
        if self.pen_pts.len() >= 2 {
            self.begin_edit();
            if let Some(l) = self.target_layer() {
                let style = if closed {
                    self.shape_style()
                } else {
                    Style { fill: None, stroke: Some(StrokeStyle { color: Color::parse(&self.ink_color).unwrap_or(Color::BLACK), width: self.ink_width.max(1.0) }), wobble: self.wobble, ..Default::default() }
                };
                self.selected = self.project.add_item(&l, "path", Shape::Path { points: self.pen_pts.clone(), closed, smooth: true }, Some(style), Transform::default()).ok();
                self.colour.used(if closed { &self.fill_color } else { &self.ink_color });
            }
            self.editing = false;
            self.changed();
        }
        self.pen_pts.clear();
    }

    fn upload_render(&mut self, ui: &Ui, pm: tiny_skia::Pixmap, scale: f32, key: (u64, u32)) {
        let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
        self.last_render = Some((pm, scale));
        match &mut self.texture {
            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
            None => self.texture = Some(ui.ctx().load_texture("sprite", img, egui::TextureOptions::LINEAR)),
        }
        self.rendered_key = Some(key);
    }

    /// The items a brush or eraser stroke becomes (one per mirror copy for vector strokes, one
    /// brush item holding every copy for raster paint). Used both for the live render while
    /// painting and for the stroke committed on release, so the two always match.
    fn stroke_items(&self, strokes: &[Vec<[f32; 3]>], erase: bool) -> Vec<(String, Shape, Style)> {
        if !erase && self.brush.engine != "vector" {
            let mut spec = self.brush.spec.clone();
            spec.size = self.brush.width;
            spec.opacity *= self.brush.opacity;
            let st = Style { fill: Color::parse(&self.brush.color).map(Paint::Solid), ..Default::default() };
            return vec![(self.brush.engine.clone(), Shape::Brush { strokes: strokes.to_vec(), brush: spec }, st)];
        }
        let style = Style {
            fill: Color::parse(&self.brush.color).map(Paint::Solid),
            stroke: (self.brush.outline && !erase).then(|| StrokeStyle { color: Color::parse(&self.brush.outline_color).unwrap_or(Color::BLACK), width: self.brush.outline_width }),
            wobble: self.brush.wobble,
            texture: self.brush.texture.clone(),
            opacity: self.brush.opacity,
            erase,
            ..Default::default()
        };
        let name = if erase { "eraser" } else { "stroke" };
        strokes
            .iter()
            .map(|pts| {
                // a click (no travel) is a round dot: a tiny closed ring as wide as its radius,
                // which fills the disc (a zero-length ribbon would draw nothing)
                let travel: f32 = pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum();
                let shape = if travel < 0.3 {
                    let p = pts[0];
                    let w = (self.brush.width * p[2].max(0.3)).max(0.5);
                    let ring: Vec<[f32; 3]> = (0..=12).map(|k| {
                        let a = k as f32 / 12.0 * std::f32::consts::TAU;
                        [p[0] + a.cos() * w * 0.25, p[1] + a.sin() * w * 0.25, 1.0]
                    }).collect();
                    Shape::Stroke { points: ring, width: w * 0.5, taper_start: 0.0, taper_end: 0.0, smooth: false }
                } else {
                    Shape::Stroke { points: pts.clone(), width: self.brush.width, taper_start: self.brush.taper_start, taper_end: self.brush.taper_end, smooth: true }
                };
                (name.to_string(), shape, style.clone())
            })
            .collect()
    }

    /// While a brush stroke is being drawn, render the sprite with it on a worker using the real
    /// brush engine (the layer cache resumes from the layer's earlier items, so only the new
    /// stroke is painted). The last result stays on screen after release until the render of
    /// the committed stroke lands, so nothing flickers.
    fn live_stroke_render(&mut self, ui: &Ui, sprite: &Sprite, scale: f32, key: (u64, u32), gpu_drawn: bool) {
        if let Some((rx, n)) = &self.live_job {
            match rx.try_recv() {
                Ok((pm, _)) => {
                    let n = *n;
                    self.live_job = None;
                    if !self.stroke_pts.is_empty() || self.live_tex.is_some() {
                        let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
                        match &mut self.live_tex {
                            Some((t, c)) => {
                                t.set(img, egui::TextureOptions::LINEAR);
                                *c = n;
                            }
                            None => self.live_tex = Some((ui.ctx().load_texture("live_stroke", img, egui::TextureOptions::LINEAR), n)),
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(8)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.live_job = None,
            }
        }
        let drawing = matches!(self.tool, Tool::Brush | Tool::Eraser) && !self.stroke_pts.is_empty() && ui.input(|i| i.pointer.primary_down());
        if gpu_drawn || (!drawing && self.stroke_pts.is_empty() && self.live_job.is_none() && self.rendered_key == Some(key)) {
            self.live_tex = None;
        }
        if !drawing || gpu_drawn || self.sel.paint_on_mask || self.live_job.is_some() || self.live_tex.as_ref().is_some_and(|t| t.1 == self.stroke_pts.len()) {
            return;
        }
        let Some(lid) = self.layer.clone() else { return };
        let mut s = sprite.clone();
        let all = s.guides.stroke_copies(&self.stroke_pts, s.width as f32, s.height as f32);
        let clip = self.selection_region();
        let items = self.stroke_items(&all, self.tool == Tool::Eraser);
        // the ids the committed items will get, so the cached layer carries over unchanged
        let next = self.project.next_id;
        let Some(layer) = s.layers.iter_mut().find(|l| l.id == lid) else { return };
        for (i, (name, shape, style)) in items.into_iter().enumerate() {
            layer.items.push(Item { id: format!("item_{}", next + i as u64), name, visible: true, transform: Transform::default(), shape, style, effects: vec![], material: None, clip: clip.clone() });
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ui.ctx().clone();
        let cache = self.layer_cache.clone();
        std::thread::spawn(move || {
            let pm = match cache.lock() {
                Ok(mut c) => render::render_sprite_preview(&s, scale, &mut c, &lid),
                Err(_) => render::render_sprite(&s, scale),
            };
            let _ = tx.send((pm, scale));
            ctx.request_repaint();
        });
        self.live_job = Some((rx, self.stroke_pts.len()));
    }

    fn canvas(&mut self, ui: &mut Ui) {
        // a click that only closes an open menu must not paint
        let menu_was_open = egui::Popup::is_any_open(ui.ctx());
        let avail = ui.available_size();
        let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, 0.0, Color32::from_rgb(28, 30, 36));
        let Some(sprite) = self.current_sprite().cloned() else {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "No sprite — add one with + in Sprites", egui::FontId::proportional(16.0), Color32::GRAY);
            return;
        };
        let size = Vec2::new(sprite.width as f32, sprite.height as f32);

        // zoom / pan
        let (scroll, pinch, mods) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers));
        if resp.hovered() {
            let mut factor = pinch;
            if scroll.y != 0.0 && !mods.shift {
                factor *= (scroll.y * 0.0012).exp();
            }
            if factor != 1.0 {
                let old = self.zoom;
                self.zoom = (self.zoom * factor).clamp(0.1, 32.0);
                if let Some(hp) = resp.hover_pos() {
                    // zoom around the cursor
                    let c = rect.center() + self.pan;
                    let d = hp - c;
                    self.pan += d - d * (self.zoom / old);
                }
            }
            if mods.shift && scroll.y != 0.0 {
                self.pan.x += scroll.y;
            }
        }
        if resp.dragged_by(egui::PointerButton::Middle) || (resp.dragged() && ui.input(|i| i.key_down(Key::Space))) {
            self.pan += resp.drag_delta();
        }
        // R + drag turns the view; then the sprite → screen transform for this frame
        self.viewport = rect;
        let rotating = self.rotate_view_drag(ui, &resp);
        let view = crate::view::View::new(rect.center(), self.pan, size, self.zoom, self.view_rot, self.view_flip);
        let to_sprite = move |p: Pos2| -> [f32; 2] { view.to_sprite(p) };

        // checkerboard
        let painter = painter.with_clip_rect(rect);
        let cell = (16.0 * self.zoom.max(0.5)).clamp(8.0, 32.0);
        view.checkerboard(&painter, rect, cell, Color32::from_gray(235), Color32::from_gray(212));
        // light table + onion skin, under the art
        self.draw_underlays(ui, &painter, &sprite, &view);

        // rendered art (cached by revision + display scale)
        // Rendering a heavy sprite at high zoom takes hundreds of ms, so it runs on a worker
        // thread; until it lands, the previous texture is stretched to the new zoom.
        let ppp = ui.ctx().pixels_per_point();
        let max_dim = sprite.width.max(sprite.height) as f32;
        // quarter-octave steps: small zoom changes reuse the cached render
        let mut scale = 2f32.powf(((self.zoom * ppp).log2() * 4.0).ceil() / 4.0);
        scale = scale.min(2048.0 / max_dim).max(0.05);
        let interactive = self.editing && ui.input(|i| i.pointer.any_down());
        let key = (self.rev, (scale * 100.0) as u32);
        // GPU canvas: re-rendered for every change and zoom; the CPU path below is the fallback
        let gpu_drawn = self.gpu_on
            && match &mut self.gpu {
                Ok(g) => {
                    let ok = g.paint(&painter, &sprite, self.rev, &view, rect, interactive);
                    if !ok {
                        self.status = format!("GPU canvas off: {}", g.error.clone().unwrap_or_default());
                        self.gpu_on = false;
                    }
                    ok
                }
                Err(_) => false,
            };
        if let Some((rx, job_key)) = &self.render_job {
            match rx.try_recv() {
                Ok((pm, sc)) => {
                    let job_key = *job_key;
                    self.render_job = None;
                    // never replace what's on screen with an older revision; one newer than
                    // the shown one (but behind the latest edit) still helps during a drag
                    if self.rendered_key.is_none_or(|k| job_key.0 >= k.0) {
                        self.upload_render(ui, pm, sc, job_key);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(16)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.render_job = None,
            }
        }
        // Moving a single item: re-rendering the whole sprite (every layer, effect and post pass)
        // per mouse move made the art trail behind the cursor. Render everything else once and
        // only the dragged item per move. The preview stays up after release until the full
        // render of the final state lands, so nothing jumps back.
        let drag_item = (!gpu_drawn && self.tool == Tool::Select && self.drag_mode.is_some() && ui.input(|i| i.pointer.primary_down()))
            .then(|| self.selected.clone())
            .flatten()
            .filter(|id| sprite.layers.iter().any(|l| l.items.iter().any(|i| &i.id == id)));
        if gpu_drawn || (drag_item.is_none() && self.rendered_key == Some(key)) {
            self.drag_preview = None;
        }
        if let Some(id) = drag_item.clone().or_else(|| self.drag_preview.as_ref().map(|p| p.item.clone())) {
            let pscale = scale.min(3.0);
            if self.drag_preview.as_ref().is_none_or(|p| p.item != id) {
                let mut base = sprite.clone();
                for l in &mut base.layers {
                    l.items.retain(|i| i.id != id);
                }
                // reuse cached layers when the worker isn't using the cache right now
                let base_pm = match self.layer_cache.try_lock() {
                    Ok(mut c) => render::render_sprite_cached(&base, pscale, &mut c),
                    Err(_) => render::render_sprite(&base, pscale),
                };
                let base_tex = to_texture(ui, "drag_base", &base_pm);
                let solo_tex = to_texture(ui, "drag_solo", &render::render_sprite(&solo_sprite(&sprite, &id), pscale));
                self.drag_preview = Some(DragPreview { item: id.clone(), base: base_tex, solo: solo_tex, solo_rev: self.rev });
            } else if let Some(p) = self.drag_preview.as_mut().filter(|p| p.solo_rev != self.rev) {
                let pm = render::render_sprite(&solo_sprite(&sprite, &id), pscale);
                p.solo.set(egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data()), egui::TextureOptions::LINEAR);
                p.solo_rev = self.rev;
            }
        }
        // Always rendered on a worker (also mid-drag: a synchronous render froze the UI for the
        // whole render); the layer cache makes a one-layer change cheap. When a job is already
        // running, the next one starts as soon as it lands.
        if self.rendered_key != Some(key) && drag_item.is_none() && !gpu_drawn && self.render_job.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let s = sprite.clone();
            let ctx = ui.ctx().clone();
            let cache = self.layer_cache.clone();
            std::thread::spawn(move || {
                let pm = match cache.lock() {
                    Ok(mut c) => render::render_sprite_cached(&s, scale, &mut c),
                    Err(_) => render::render_sprite(&s, scale),
                };
                let _ = tx.send((pm, scale));
                ctx.request_repaint();
            });
            self.render_job = Some((rx, key));
        }
        self.live_stroke_render(ui, &sprite, scale, key, gpu_drawn);
        if gpu_drawn {
            // already painted
        } else if let Some(p) = &self.drag_preview {
            view.image(&painter, p.base.id());
            view.image(&painter, p.solo.id());
        } else if let Some((t, _)) = &self.live_tex {
            view.image(&painter, t.id());
        } else if let Some(t) = &self.texture {
            view.image(&painter, t.id());
        }
        crate::view::outline(&painter, &view.sprite_quad(), Stroke::new(1.0, Color32::from_gray(90)));

        // ---------------- interaction
        // pen tablets / touch screens that report force drive brush pressure directly
        if let Some(f) = ui.input(|i| i.events.iter().rev().find_map(|e| match e {
            egui::Event::Touch { force: Some(f), .. } => Some(*f),
            _ => None,
        })) {
            self.tablet_force = Some(f);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.tablet_force = None;
        } else if let Some(p) = self.tablet.pressure(Duration::from_millis(150)).filter(|p| *p > 0.0) {
            // a drawing tablet's pen (read straight from the X server)
            self.tablet_force = Some(p);
        }
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        let primary_pressed = resp.drag_started_by(egui::PointerButton::Primary) || (resp.clicked() && self.tool != Tool::Pen && self.tool != Tool::Select);
        let space = ui.input(|i| i.key_down(Key::Space)) || rotating;
        let ruler_busy = matches!(self.tool, Tool::Select | Tool::Ruler) && !space && self.rulers_input(ui, &resp, &view);
        // right-click menu (a right-click on a ruler deletes it instead)
        // (once open it keeps showing, whatever the tool does with the pointer next)
        if (!ruler_busy && self.stroke_pts.is_empty()) || resp.context_menu_opened() {
            sticky_context_menu(&resp, |ui| self.canvas_menu(ui));
        }
        // Alt held with the brush, pen or a shape tool: pick a colour with the loupe (selection
        // tools and rulers use Alt as a modifier instead)
        let alt_pick = mods.alt
            && !matches!(self.tool, Tool::Select | Tool::Eraser | Tool::Eyedropper | Tool::Ruler | Tool::SelRect | Tool::SelEllipse | Tool::Lasso | Tool::Wand)
            && self.stroke_pts.is_empty()
            && self.drag_start.is_none();
        let tool = self.tool;
        match tool {
            Tool::Select | Tool::Ruler if ruler_busy => {}
            Tool::Ruler => {}
            Tool::Select => {
                // transform handles grab first
                let handle_hit = |p: Pos2| -> Option<DragMode> {
                    let b = self.selected.as_ref().and_then(|s| self.project.item(s).ok()).and_then(render::item_bounds)?;
                    let q = view.quad(b);
                    if p.distance(view.knob(&q, 22.0).1) < 9.0 {
                        return Some(DragMode::Rotate);
                    }
                    q.iter().any(|c| c.distance(p) < 8.0).then_some(DragMode::Scale)
                };
                let mut grabbed = false;
                if resp.drag_started_by(egui::PointerButton::Primary) && !space {
                    if let (Some(p), Some(id)) = (pointer, self.selected.clone()) {
                        if let Some(mode) = handle_hit(p) {
                            grabbed = true;
                            self.drag_mode = Some(mode);
                            self.drag_start = Some(to_sprite(p));
                            self.drag_transform = self.project.item(&id).ok().map(|i| i.transform);
                        }
                    }
                }
                if !grabbed && (resp.clicked() || resp.drag_started_by(egui::PointerButton::Primary)) && !space {
                    if let Some(p) = pointer {
                        let sp = to_sprite(p);
                        let hit = sprite.layers.iter().rev().filter(|l| sprite.layer_shown(l) && !sprite.layer_locked(l)).find_map(|l| {
                            l.items.iter().rev().find(|i| i.visible && render::hit_item(i, sp, 3.0 / self.zoom)).map(|i| (l.id.clone(), i.id.clone()))
                        });
                        // keep dragging the current selection if the click is inside its box
                        let keep = self.selected.as_ref().and_then(|s| self.project.item(s).ok()).and_then(render::item_bounds)
                            .map(|b| resp.drag_started() && sp[0] >= b[0] && sp[0] <= b[2] && sp[1] >= b[1] && sp[1] <= b[3]).unwrap_or(false);
                        if !keep {
                            match hit {
                                Some((l, i)) => {
                                    self.layer = Some(l);
                                    self.selected = Some(i);
                                }
                                None => self.selected = None,
                            }
                        }
                        if resp.drag_started() {
                            self.drag_start = Some(sp);
                            self.drag_mode = Some(DragMode::Move);
                            self.drag_item_origin = self.selected.as_ref().and_then(|s| self.project.item(s).ok()).map(|i| [i.transform.x, i.transform.y]);
                        }
                    }
                }
                if resp.dragged_by(egui::PointerButton::Primary) && !space && matches!(self.drag_mode, Some(DragMode::Scale | DragMode::Rotate)) {
                    if let (Some(start), Some(t0), Some(p), Some(id)) = (self.drag_start, self.drag_transform, pointer, self.selected.clone()) {
                        let sp = to_sprite(p);
                        let c = [t0.x, t0.y];
                        let shift = ui.input(|i| i.modifiers.shift);
                        self.begin_edit();
                        if let Ok(it) = self.project.item_mut(&id) {
                            if self.drag_mode == Some(DragMode::Scale) {
                                let d0 = ((start[0] - c[0]).powi(2) + (start[1] - c[1]).powi(2)).sqrt().max(1.0);
                                let d1 = ((sp[0] - c[0]).powi(2) + (sp[1] - c[1]).powi(2)).sqrt();
                                let k = (d1 / d0).max(0.02);
                                it.transform.scale_x = t0.scale_x * k;
                                it.transform.scale_y = t0.scale_y * k;
                            } else {
                                let a0 = (start[1] - c[1]).atan2(start[0] - c[0]);
                                let a1 = (sp[1] - c[1]).atan2(sp[0] - c[0]);
                                let mut r = t0.rotation + (a1 - a0).to_degrees();
                                if shift {
                                    r = (r / 15.0).round() * 15.0;
                                }
                                it.transform.rotation = ((r + 180.0).rem_euclid(360.0)) - 180.0;
                            }
                        }
                        self.changed();
                    }
                } else if resp.dragged_by(egui::PointerButton::Primary) && !space {
                    if let (Some(start), Some(o), Some(p), Some(id)) = (self.drag_start, self.drag_item_origin, pointer, self.selected.clone()) {
                        let sp = to_sprite(p);
                        self.begin_edit();
                        if let Ok(it) = self.project.item_mut(&id) {
                            it.transform.x = (o[0] + sp[0] - start[0]).round();
                            it.transform.y = (o[1] + sp[1] - start[1]).round();
                        }
                        self.changed();
                    }
                }
                if resp.drag_stopped() {
                    self.drag_start = None;
                    self.drag_item_origin = None;
                    self.drag_mode = None;
                    self.drag_transform = None;
                }
            }
            Tool::Eyedropper => {
                if resp.clicked() {
                    if let (Some(p), Some((pm, sc))) = (pointer, &self.last_render) {
                        if let Some(hex) = crate::colour::sample(pm, *sc, to_sprite(p)) {
                            self.fill_color = hex.clone();
                            self.brush.color = hex.clone();
                            self.status = format!("picked {hex}");
                        }
                    }
                }
            }
            // Alt held with the brush, pen or a shape tool: sample the canvas (brush → main, shapes → sub)
            t if alt_pick => {
                let under = pointer.zip(self.last_render.as_ref()).and_then(|(p, (pm, sc))| crate::colour::sample(pm, *sc, to_sprite(p)));
                if resp.is_pointer_button_down_on() {
                    if let Some(hex) = &under {
                        let slot = if t == Tool::Brush { crate::colour::Slot::Main } else { crate::colour::Slot::Sub };
                        self.colour.set(slot, hex);
                        self.status = format!("picked {hex}");
                    }
                }
                if let Some(hp) = resp.hover_pos() {
                    crate::colour::draw_pick_cursor(&painter, hp, under.as_deref());
                }
            }
            Tool::Brush | Tool::Eraser => {
                // like a brush on paper: paint starts the moment the pen touches down (not after
                // the pointer has moved far enough to count as a drag), so a click leaves a dab
                // and a stroke keeps its very first pixels; it ends when the pen lifts
                let (pressed, down, latest) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.latest_pos()));
                if pressed && resp.is_pointer_button_down_on() && !space && !self.stroking && !menu_was_open {
                    if self.tool == Tool::Brush && !self.sel.paint_on_mask {
                        self.paint_layer_for_stroke();
                    }
                    self.stroking = true;
                    self.stroke_pts.clear();
                    self.last_raw = None;
                    self.last_pt_time = ui.input(|i| i.time);
                    // rope up to ~60 screen px at full strength, whatever the zoom
                    self.stabilizer = Some(osl_core::paint::Stabilizer::new(self.brush.stabilizer, 60.0 / self.zoom.max(0.05)));
                    if let Some(p) = latest.or(pointer) {
                        self.rulers.begin_stroke(&sprite.guides, to_sprite(p), self.zoom);
                    }
                }
                if self.stroking && down && !space {
                    if let Some(p) = latest.or(pointer) {
                        let sp = to_sprite(p);
                        let now = ui.input(|i| i.time);
                        let min_d = 1.5 / self.zoom.max(0.25);
                        let last = self.last_raw;
                        let far = last.map(|l| ((l[0] - sp[0]).powi(2) + (l[1] - sp[1]).powi(2)).sqrt() >= min_d).unwrap_or(true);
                        if far {
                            let (dist, dt) = match last {
                                Some(l) => (((l[0] - sp[0]).powi(2) + (l[1] - sp[1]).powi(2)).sqrt() * self.zoom, (now - self.last_pt_time).max(1e-3) as f32),
                                None => (0.0, 1.0),
                            };
                            let base = match self.tablet_force {
                                Some(f) => osl_core::paint::pressure_curve(f, self.brush.pressure_gamma).max(0.05),
                                None => 1.0,
                            };
                            let target = osl_core::paint::speed_pressure(base, dist / dt, self.brush.speed);
                            // ease pressure so it breathes like a real pen
                            let prev = last.map(|l| l[2]).unwrap_or(target);
                            let raw = [sp[0], sp[1], prev + (target - prev) * 0.35];
                            self.last_raw = Some(raw);
                            self.last_pt_time = now;
                            let out = match &mut self.stabilizer {
                                Some(st) => st.push(raw),
                                None => Some(raw),
                            };
                            if let Some(q) = out {
                                self.stroke_pts.push(self.rulers.snap(q));
                            }
                        }
                    }
                }
                if self.stroking && !down {
                    self.stroking = false;
                    if let Some(mut st) = self.stabilizer.take() {
                        let tail = st.finish();
                        self.stroke_pts.extend(tail.into_iter().map(|q| self.rulers.snap(q)));
                    }
                    self.rulers.end_stroke();
                    self.last_raw = None;
                    if self.stroke_pts.is_empty() {
                        // nothing drawn: close the edit a new paint layer may have opened
                        self.editing = false;
                    } else {
                        let pts = std::mem::take(&mut self.stroke_pts);
                        let erase = self.tool == Tool::Eraser;
                        if !erase {
                            self.colour.used(&self.brush.color);
                        }
                        self.begin_edit();
                        if let Some(l) = self.target_layer() {
                            let all = sprite.guides.stroke_copies(&pts, sprite.width as f32, sprite.height as f32);
                            if !self.stroke_into_mask(&l, &all, erase) {
                                for (name, shape, style) in self.stroke_items(&all, erase) {
                                    if let Ok(id) = self.project.add_item(&l, &name, shape, Some(style), Transform::default()) {
                                        self.clip_to_selection(&id);
                                    }
                                }
                            }
                        }
                        self.editing = false;
                        self.changed();
                    }
                }
                // the stroke being drawn: the live render (real brush) covers the first points; the
                // newest ones, not rendered yet, get a thin guide along the path (drawing them at
                // full width as flat paint showed hard blobs that never match a soft brush). Where
                // there is no live render (mask painting, GPU canvas) the whole stroke is sketched.
                if self.stroke_pts.len() >= 2 {
                    let c = Color::parse(&self.brush.color).unwrap_or(Color::BLACK).0;
                    let col = if self.tool == Tool::Eraser { Color32::from_white_alpha(200) } else { Color32::from_rgb(c[0], c[1], c[2]) };
                    let live = self.live_tex.as_ref().map(|t| t.1).or(self.live_job.as_ref().map(|_| 1));
                    let from = live.unwrap_or(0).saturating_sub(1).min(self.stroke_pts.len() - 1);
                    let tail = &self.stroke_pts[from..];
                    for (i, q) in tail.iter().enumerate() {
                        let p = view.to_screen([q[0], q[1]]);
                        let n = tail.get(i + 1).map(|n| (view.to_screen([n[0], n[1]]), (q[2] + n[2]) * 0.5));
                        if live.is_some() {
                            if let Some((np, _)) = n {
                                painter.line_segment([p, np], Stroke::new((self.brush.width * self.zoom).clamp(1.0, 2.0), col.gamma_multiply(0.8)));
                            }
                        } else {
                            painter.circle_filled(p, (self.brush.width * q[2] * self.zoom / 2.0).max(0.5), col);
                            if let Some((np, pr)) = n {
                                painter.line_segment([p, np], Stroke::new((self.brush.width * pr * self.zoom).max(1.0), col));
                            }
                        }
                    }
                }
                // brush cursor: an animated brush head (squashes on press, bristles drag)
                if let Some(hp) = resp.hover_pos().filter(|_| !space) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                    let pressing = ui.input(|i| i.pointer.primary_down()) && (resp.is_pointer_button_down_on() || !self.stroke_pts.is_empty());
                    let pressure = match self.tablet_force {
                        Some(f) => osl_core::paint::pressure_curve(f, self.brush.pressure_gamma),
                        None => self.stroke_pts.last().map(|q| q[2]).unwrap_or(1.0),
                    };
                    let dt = ui.input(|i| i.stable_dt);
                    if self.brush_head.update(hp, pressing, pressure, dt) {
                        ui.ctx().request_repaint();
                    }
                    let c = Color::parse(&self.brush.color).unwrap_or(Color::BLACK).0;
                    let raster = self.brush.engine != "vector";
                    self.brush_head.draw(&painter, &crate::brush_head::Look {
                        radius: self.brush.width * self.zoom / 2.0,
                        roundness: if raster { self.brush.spec.roundness } else { 1.0 },
                        angle: if raster { self.brush.spec.angle } else { 0.0 },
                        follow: raster && self.brush.spec.follow,
                        paint: Color32::from_rgb(c[0], c[1], c[2]),
                        eraser: self.tool == Tool::Eraser,
                    });
                    // stabilizer rope: from the pen to where the stroke is being drawn
                    if let Some(q) = self.stroke_pts.last().filter(|_| self.stabilizer.is_some()) {
                        painter.line_segment([view.to_screen([q[0], q[1]]), hp], Stroke::new(1.0, ACCENT.linear_multiply(0.7)));
                    }
                } else {
                    self.brush_head.leave();
                }
            }
            Tool::SelRect | Tool::SelEllipse | Tool::Lasso | Tool::Wand => {
                if !space {
                    self.selection_tool(ui, &resp, &painter, &view, &to_sprite);
                }
            }
            Tool::Fill | Tool::Gradient => fill_tool::canvas(self, &resp, &painter, &view, pointer, space),
            Tool::Pen => {
                if resp.clicked() && !space {
                    if let Some(p) = pointer {
                        self.pen_pts.push(to_sprite(p));
                    }
                }
                if resp.double_clicked() {
                    self.pen_pts.pop();
                    self.finish_pen(true);
                }
                let pts: Vec<Pos2> = self.pen_pts.iter().map(|p| view.to_screen(*p)).collect();
                if pts.len() >= 2 {
                    let curve = geom::catmull_rom(&self.pen_pts, false, 8);
                    let cp: Vec<Pos2> = curve.iter().map(|p| view.to_screen(*p)).collect();
                    painter.add(egui::Shape::line(cp, Stroke::new(2.0, ACCENT)));
                }
                for p in &pts {
                    painter.circle_filled(*p, 3.5, ACCENT);
                }
                if let (Some(last), Some(hp)) = (pts.last(), resp.hover_pos()) {
                    painter.line_segment([*last, hp], Stroke::new(1.0, ACCENT.linear_multiply(0.5)));
                }
            }
            _ => {
                if primary_pressed && !space {
                    if let Some(p) = pointer {
                        self.drag_start = Some(to_sprite(p));
                    }
                }
                if let (Some(a), Some(p)) = (self.drag_start, pointer) {
                    let b = to_sprite(p);
                    crate::view::outline(&painter, &view.quad([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]), Stroke::new(1.0, ACCENT));
                    if resp.drag_stopped() || resp.clicked() {
                        self.begin_edit();
                        if self.target_layer().is_some() {
                            self.create_from_drag(a, b);
                            self.colour.used(&self.fill_color);
                        }
                        self.editing = false;
                        self.drag_start = None;
                        self.changed();
                    }
                }
            }
        }

        self.rulers_overlay(&painter, &resp, &view, rect);

        // selection box
        self.draw_selection(ui, &painter, &view);
        if let Some(b) = self.selected.as_ref().and_then(|s| self.project.item(s).ok()).and_then(render::item_bounds) {
            let q = view.quad(b);
            crate::view::outline(&painter, &q, Stroke::new(1.5, ACCENT));
            if self.tool == Tool::Select {
                for c in q {
                    painter.rect_filled(Rect::from_center_size(c, Vec2::splat(9.0)), 1.0, Color32::WHITE);
                    painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(9.0)), 1.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                }
                let (top, knob) = view.knob(&q, 22.0);
                painter.line_segment([top, knob], Stroke::new(1.0, ACCENT));
                painter.circle_filled(knob, 6.0, Color32::WHITE);
                painter.circle_stroke(knob, 6.0, Stroke::new(1.5, ACCENT));
            }
        }

        // cursor position, for the status bar
        self.cursor_sprite = resp.hover_pos().map(to_sprite);
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        for a in self.keymap.triggered(ui) {
            self.run_action(a);
        }
        let (keys, shift) = ui.input(|i| {
            let ks: Vec<Key> = i.events.iter().filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command => Some(*key),
                _ => None,
            }).collect();
            (ks, i.modifiers.shift)
        });
        for k in keys {
            match k {
                // with a pixel selection, Delete hides it on the layer mask (non-destructive)
                Key::Delete | Key::Backspace if self.has_selection() => self.mask_selection(true),
                Key::Delete | Key::Backspace => self.delete_selected(),
                Key::Escape => {
                    self.pen_pts.clear();
                    self.selected = None;
                    self.deselect();
                }
                Key::Enter if self.tool == Tool::Pen => self.finish_pen(!shift),
                Key::X if shift => self.set_tool(Tool::Eraser),
                Key::X => self.colour.swap(),
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                    if let Some(id) = self.selected.clone() {
                        let step = if shift { 10.0 } else { 1.0 };
                        let (dx, dy) = match k {
                            Key::ArrowLeft => (-step, 0.0),
                            Key::ArrowRight => (step, 0.0),
                            Key::ArrowUp => (0.0, -step),
                            _ => (0.0, step),
                        };
                        self.begin_edit();
                        if let Ok(it) = self.project.item_mut(&id) {
                            it.transform.x += dx;
                            it.transform.y += dy;
                        }
                        self.editing = false;
                        self.changed();
                    }
                }
                _ => {}
            }
        }
    }
}

// ------------------------------------------------------------ canvas comfort: view, keymap, navigator, settings

impl EditorApp {
    /// R held + drag on the canvas turns the view about the viewport centre (Shift snaps to 15°).
    /// True while the rotate key is held or a turn is in progress (tools then ignore the drag).
    fn rotate_view_drag(&mut self, ui: &Ui, resp: &egui::Response) -> bool {
        use crate::shortcuts::Action;
        let held = !ui.ctx().egui_wants_keyboard_input() && self.keymap.held(ui, Action::RotateHold);
        if !held && self.rot_drag.is_none() {
            return false;
        }
        let c = resp.rect.center();
        let angle = |p: Pos2| (p.y - c.y).atan2(p.x - c.x).to_degrees();
        if held && resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = resp.interact_pointer_pos() {
                self.rot_drag = Some((self.view_rot, angle(p)));
            }
        }
        if let (Some((r0, a0)), Some(p)) = (self.rot_drag, resp.interact_pointer_pos()) {
            let mut r = r0 + angle(p) - a0;
            if ui.input(|i| i.modifiers.shift) {
                r = crate::view::snap_deg(r, 15.0);
            }
            self.set_view_rotation(r);
        }
        if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            self.rot_drag = None;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if self.rot_drag.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        true
    }

    /// Turn the view to `deg`, about the viewport centre.
    fn set_view_rotation(&mut self, deg: f32) {
        let deg = crate::view::normalize_deg(deg);
        self.pan = crate::view::rotate_vec(self.pan, deg - self.view_rot);
        self.view_rot = deg;
    }

    /// Mirror the view left ↔ right about the viewport centre.
    fn flip_view(&mut self) {
        self.view_flip = !self.view_flip;
        self.view_rot = crate::view::normalize_deg(-self.view_rot);
        self.pan.x = -self.pan.x;
    }

    /// Zoom about the viewport centre.
    fn set_zoom_centered(&mut self, z: f32) {
        let z = z.clamp(0.1, 32.0);
        self.pan *= z / self.zoom;
        self.zoom = z;
    }

    fn fit_view(&mut self) {
        let Some(s) = self.current_sprite() else { return };
        let size = Vec2::new(s.width as f32, s.height as f32);
        if self.viewport.is_positive() {
            self.zoom = crate::view::fit_zoom(size, self.view_rot, self.viewport.size());
        }
        self.pan = Vec2::ZERO;
    }

    fn reset_view(&mut self) {
        self.view_rot = 0.0;
        self.view_flip = false;
        self.fit_view();
    }

    /// " · 30° · flipped" for the canvas info line.
    fn view_label(&self) -> String {
        let mut s = String::new();
        if self.view_rot != 0.0 {
            s += &format!("  ·  {:.0}°", self.view_rot);
        }
        if self.view_flip {
            s += "  ·  flipped";
        }
        s
    }

    fn run_action(&mut self, a: crate::shortcuts::Action) {
        use crate::shortcuts::Action;
        match a {
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Duplicate => self.duplicate_selected(),
            Action::Save => {
                self.save_now();
                self.status = "saved".into();
            }
            Action::ZoomIn => self.set_zoom_centered(self.zoom * 1.25),
            Action::ZoomOut => self.set_zoom_centered(self.zoom / 1.25),
            Action::ZoomFit => self.fit_view(),
            Action::Zoom100 => self.set_zoom_centered(1.0),
            Action::RotateLeft => self.set_view_rotation(crate::view::snap_deg(self.view_rot - 15.0, 15.0)),
            Action::RotateRight => self.set_view_rotation(crate::view::snap_deg(self.view_rot + 15.0, 15.0)),
            Action::RotateHold => {}
            Action::ResetView => self.reset_view(),
            Action::FlipView => self.flip_view(),
            Action::BrushBigger | Action::BrushSmaller => {
                let k = if a == Action::BrushBigger { 1.2 } else { 1.0 / 1.2 };
                let w = self.brush.width * k;
                let w = if w < 4.0 { (w * 2.0).round() / 2.0 } else { w.round() };
                // always move at least half a pixel
                let w = if a == Action::BrushBigger { w.max(self.brush.width + 0.5) } else { w.min(self.brush.width - 0.5) };
                self.brush.width = w.clamp(0.5, 200.0);
                self.status = format!("brush {}", self.brush.width);
            }
            Action::SelectAll => self.select_all(),
            Action::Deselect => self.deselect(),
            Action::InvertSelection => self.invert_selection(),
            Action::Tool(t) => self.set_tool(t),
        }
    }

    /// View menu: zoom, rotation and flip of the canvas view.
    fn view_menu(&mut self, ui: &mut Ui) {
        use crate::shortcuts::Action;
        let ctx = ui.ctx().clone();
        let item = |ui: &mut Ui, icon: Lucide, text: &str, a: Action| {
            let b = egui::Button::image_and_text(ico(icon, 14.0, None), text).shortcut_text(self.keymap.text(&ctx, a));
            ui.add(b).clicked().then_some(a)
        };
        let mut picked = None;
        picked = picked.or(item(ui, Lucide::ZoomIn, "Zoom in", Action::ZoomIn));
        picked = picked.or(item(ui, Lucide::ZoomOut, "Zoom out", Action::ZoomOut));
        picked = picked.or(item(ui, Lucide::Maximize, "Fit to window", Action::ZoomFit));
        picked = picked.or(item(ui, Lucide::Scan, "Zoom 100%", Action::Zoom100));
        ui.separator();
        picked = picked.or(item(ui, Lucide::RotateCcw, "Rotate view left", Action::RotateLeft));
        picked = picked.or(item(ui, Lucide::RotateCw, "Rotate view right", Action::RotateRight));
        picked = picked.or(item(ui, Lucide::ArrowLeftRight, if self.view_flip { "Unflip view" } else { "Flip view horizontally" }, Action::FlipView));
        picked = picked.or(item(ui, Lucide::LocateFixed, "Reset view", Action::ResetView));
        if let Some(a) = picked {
            self.run_action(a);
        }
        ui.weak(format!("Hold {} and drag to rotate", self.keymap.text(&ctx, Action::RotateHold)));
    }

    fn navigator_panel(&mut self, ui: &mut Ui) {
        let Some(sprite) = self.current_sprite().cloned() else {
            ui.weak("No sprite");
            return;
        };
        // thumbnail: re-rendered off the UI thread when the sprite changes (not mid-drag)
        if let Some((rx, rev)) = &self.nav_job {
            match rx.try_recv() {
                Ok(pm) => {
                    let rev = *rev;
                    self.nav_job = None;
                    let tex = to_texture(ui, "navigator", &pm);
                    self.nav_thumb = Some((rev, tex));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(50)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.nav_job = None,
            }
        }
        if self.nav_job.is_none() && !self.editing && self.nav_thumb.as_ref().is_none_or(|(r, _)| *r != self.rev) {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            let scale = (320.0 / sprite.width.max(sprite.height).max(1) as f32).min(2.0);
            let s = sprite.clone();
            std::thread::spawn(move || {
                let _ = tx.send(render::render_sprite(&s, scale));
                ctx.request_repaint();
            });
            self.nav_job = Some((rx, self.rev));
        }
        let size = Vec2::new(sprite.width as f32, sprite.height as f32);
        let vc = if self.viewport.is_positive() { self.viewport.center() } else { Pos2::ZERO };
        let st = crate::navigator::NavState {
            thumb: self.nav_thumb.as_ref().map(|(_, t)| t),
            view: crate::view::View::new(vc, self.pan, size, self.zoom, self.view_rot, self.view_flip),
            viewport: self.viewport,
        };
        let cmds = egui::ScrollArea::vertical().id_salt("navigator").show(ui, |ui| crate::navigator::show(ui, &st)).inner;
        for cmd in cmds {
            use crate::navigator::NavCmd;
            match cmd {
                NavCmd::CenterOn(p) => self.pan = crate::view::pan_centering(size, self.zoom, self.view_rot, self.view_flip, p),
                NavCmd::Fit => self.fit_view(),
                NavCmd::Zoom(z) => self.set_zoom_centered(z),
                NavCmd::Rotation(r) => self.set_view_rotation(r),
                NavCmd::Flip => self.flip_view(),
                NavCmd::Reset => self.reset_view(),
            }
        }
    }

    fn push_recent(&mut self, p: PathBuf) {
        let p = p.canonicalize().unwrap_or(p);
        self.recent.retain(|q| q != &p);
        self.recent.insert(0, p);
        self.recent.truncate(MAX_RECENT);
    }

    /// Restore the dock layout, brush, zoom, recent files and shortcuts. The layout is stored
    /// on its own, so a layout that no longer loads (a panel was renamed) loses nothing else.
    fn load_settings(&mut self, storage: Option<&dyn eframe::Storage>) {
        let Some(storage) = storage else { return };
        if let Some(d) = eframe::get_value::<DockState<Panel>>(storage, DOCK_KEY) {
            if d.find_tab(&Panel::Canvas).is_some() {
                self.dock = d;
            }
        }
        if let Some(s) = eframe::get_value::<SavedSettings>(storage, SETTINGS_KEY) {
            self.brush = s.brush;
            self.zoom = s.zoom.clamp(0.1, 32.0);
            self.recent = s.recent.into_iter().filter(|p| p.exists()).collect();
            self.keymap = crate::shortcuts::Keymap::from_saved(&s.shortcuts);
            self.chat_open = s.chat_open;
        }
    }

    fn save_settings(&self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, DOCK_KEY, &self.dock);
        eframe::set_value(storage, SETTINGS_KEY, &SavedSettingsRef { brush: &self.brush, zoom: self.zoom, recent: &self.recent, shortcuts: self.keymap.to_saved(), chat_open: self.chat_open });
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(splash) = &mut self.splash {
            match splash.poll(ui) {
                Some(loaded) => {
                    self.splash = None;
                    self.finish_open(loaded);
                }
                None => return,
            }
        }
        self.poll_file();
        self.anim_tick(ui);
        self.keymap.window(ui.ctx());
        self.shortcuts(ui);
        self.colour.sync(&mut self.brush.color, &mut self.fill_color);
        let dir = self.assets_dir();
        if let Some(png) = self.gen_icon.show(ui.ctx(), &dir) {
            self.place_image(&png, "icon", true);
        }
        self.chat.tick(ui.ctx());
        self.take_dropped_files(ui);

        if ui.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::L))) {
            self.toggle_chat();
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("options").frame(egui::Frame::side_top_panel(ui.style()).fill(Color32::from_gray(36)).inner_margin(egui::Margin::symmetric(8, 3))).show(ui, |ui| self.options_bar(ui));
        egui::Panel::bottom("status").frame(egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 2))).show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("tool_strip").resizable(false).exact_size(44.0).frame(egui::Frame::side_top_panel(ui.style()).fill(Color32::from_gray(36)).inner_margin(egui::Margin::symmetric(2, 2))).show(ui, |ui| self.tool_strip(ui));
        if self.chat_open {
            egui::Panel::right("chat")
                .resizable(true)
                .default_size(380.0)
                .size_range(300.0..=760.0)
                .frame(egui::Frame::side_top_panel(ui.style()).fill(Color32::from_gray(25)).inner_margin(egui::Margin::symmetric(4, 4)))
                .show(ui, |ui| self.chat_pane(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let mut dock = std::mem::replace(&mut self.dock, DockState::new(vec![]));
            let style = dock_style(ui.style());
            DockArea::new(&mut dock)
                .id(egui::Id::NULL.with("osl_dock"))
                .style(style)
                .show_leaf_collapse_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_inside(ui, &mut PanelViewer(self));
            // a panel dropped out of the dock opens as a usable floating window, not a sliver
            for surface in dock.iter_surfaces_mut() {
                if let egui_dock::Surface::Window(_, state) = surface {
                    let r = state.rect();
                    if !state.dragged() && (!r.is_positive() || r.width() < 260.0) {
                        state.set_size(Vec2::new(300.0, r.height().max(440.0)));
                    }
                }
            }
            self.dock = dock;
        });

        // end of an interaction: close the undo group and persist
        if !ui.input(|i| i.pointer.any_down()) {
            self.editing = false;
            if self.dirty {
                self.save_now();
            }
        }
        // keep polling the live file for agent edits
        ui.ctx().request_repaint_after(Duration::from_millis(350));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_settings(storage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// eframe storage in memory (ron, like the real one).
    #[derive(Default)]
    struct Mem(std::collections::HashMap<String, String>);
    impl eframe::Storage for Mem {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn settings_and_layout_survive_a_restart() {
        let mut st = Mem::default();
        let brush = BrushSettings { width: 14.0, engine: "ink".into(), ..Default::default() };
        let mut keymap = crate::shortcuts::Keymap::default();
        keymap.binds[0].1[1] = Some(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::F));
        let recent = vec![PathBuf::from("/tmp/a.osl")];
        eframe::set_value(&mut st, SETTINGS_KEY, &SavedSettingsRef { brush: &brush, zoom: 1.875, recent: &recent, shortcuts: keymap.to_saved(), chat_open: true });
        let mut dock = default_dock();
        dock.push_to_first_leaf(Panel::Brush);
        eframe::set_value(&mut st, DOCK_KEY, &dock);

        let s: SavedSettings = eframe::get_value(&st, SETTINGS_KEY).expect("settings load");
        assert_eq!((s.brush.width, s.brush.engine.as_str(), s.zoom), (14.0, "ink", 1.875));
        assert_eq!(s.recent, recent);
        assert_eq!(crate::shortcuts::Keymap::from_saved(&s.shortcuts).binds[0].1, keymap.binds[0].1);
        let d: DockState<Panel> = eframe::get_value(&st, DOCK_KEY).expect("layout load");
        assert_eq!(d.iter_all_tabs().count(), dock.iter_all_tabs().count());
        assert!(d.find_tab(&Panel::Navigator).is_some());
    }
}
