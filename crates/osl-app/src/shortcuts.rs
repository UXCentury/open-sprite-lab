//! One table of editor actions → keyboard shortcuts (two slots each), the rebinding window
//! (Edit › Keyboard shortcuts…) and the saved form of the table.

use crate::app::Tool;
use eframe::egui::{self, Color32, Key, KeyboardShortcut, Modifiers, RichText, Ui};
use egui_lucide::Lucide;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Undo,
    Redo,
    Duplicate,
    Save,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Zoom100,
    RotateLeft,
    RotateRight,
    /// Held while dragging on the canvas: turn the view.
    RotateHold,
    ResetView,
    FlipView,
    BrushBigger,
    BrushSmaller,
    SelectAll,
    Deselect,
    InvertSelection,
    Tool(Tool),
}

const fn sc(m: Modifiers, k: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(m, k))
}
const NONE: Modifiers = Modifiers::NONE;
const CMD: Modifiers = Modifiers::COMMAND;

impl Action {
    pub fn id(self) -> String {
        match self {
            Action::Tool(t) => format!("tool.{t:?}").to_lowercase(),
            a => format!("{a:?}").to_lowercase(),
        }
    }

    pub fn label(self) -> String {
        match self {
            Action::Undo => "Undo".into(),
            Action::Redo => "Redo".into(),
            Action::Duplicate => "Duplicate".into(),
            Action::Save => "Save".into(),
            Action::ZoomIn => "Zoom in".into(),
            Action::ZoomOut => "Zoom out".into(),
            Action::ZoomFit => "Fit to window".into(),
            Action::Zoom100 => "Zoom 100%".into(),
            Action::RotateLeft => "Rotate view left 15°".into(),
            Action::RotateRight => "Rotate view right 15°".into(),
            Action::RotateHold => "Rotate view (hold + drag)".into(),
            Action::ResetView => "Reset view".into(),
            Action::FlipView => "Flip view horizontally".into(),
            Action::BrushBigger => "Brush size up".into(),
            Action::BrushSmaller => "Brush size down".into(),
            Action::SelectAll => "Select all".into(),
            Action::Deselect => "Deselect".into(),
            Action::InvertSelection => "Invert selection".into(),
            Action::Tool(t) => {
                let tip = Tool::ALL.iter().find(|x| x.0 == t).map(|x| x.2).unwrap_or("");
                let end = tip.find([':', '(']).unwrap_or(tip.len());
                format!("Tool: {}", tip[..end].trim())
            }
        }
    }

    pub fn group(self) -> &'static str {
        match self {
            Action::Undo | Action::Redo | Action::Duplicate | Action::Save => "Edit",
            Action::BrushBigger | Action::BrushSmaller => "Brush",
            Action::SelectAll | Action::Deselect | Action::InvertSelection => "Select",
            Action::Tool(_) => "Tools",
            _ => "View",
        }
    }

    /// Fires again while the key is held (auto-repeat).
    fn repeats(self) -> bool {
        matches!(self, Action::Undo | Action::Redo | Action::ZoomIn | Action::ZoomOut | Action::RotateLeft | Action::RotateRight | Action::BrushBigger | Action::BrushSmaller)
    }
}

/// Shortcuts per action: `[primary, alternate]`.
pub type Slots = [Option<KeyboardShortcut>; 2];

pub fn defaults() -> Vec<(Action, Slots)> {
    let mut v = vec![
        (Action::Undo, [sc(CMD, Key::Z), None]),
        (Action::Redo, [sc(CMD.plus(Modifiers::SHIFT), Key::Z), sc(CMD, Key::Y)]),
        (Action::Duplicate, [sc(CMD, Key::D), None]),
        (Action::Save, [sc(CMD, Key::S), None]),
        (Action::ZoomIn, [sc(CMD, Key::Equals), sc(CMD, Key::Plus)]),
        (Action::ZoomOut, [sc(CMD, Key::Minus), None]),
        (Action::ZoomFit, [sc(CMD, Key::Num0), None]),
        (Action::Zoom100, [sc(CMD, Key::Num1), None]),
        (Action::RotateLeft, [sc(NONE, Key::Minus), None]),
        (Action::RotateRight, [sc(NONE, Key::Equals), None]),
        (Action::RotateHold, [sc(NONE, Key::R), None]),
        (Action::ResetView, [sc(NONE, Key::Home), None]),
        (Action::FlipView, [sc(NONE, Key::H), None]),
        (Action::BrushSmaller, [sc(NONE, Key::OpenBracket), None]),
        (Action::BrushBigger, [sc(NONE, Key::CloseBracket), None]),
        (Action::SelectAll, [sc(CMD, Key::A), None]),
        (Action::Deselect, [sc(CMD.plus(Modifiers::SHIFT), Key::A), None]),
        (Action::InvertSelection, [sc(CMD.plus(Modifiers::SHIFT), Key::I), None]),
    ];
    for (t, _, _, key) in Tool::ALL {
        v.push((Action::Tool(t), [key.map(|k| KeyboardShortcut::new(NONE, k)), None]));
    }
    v
}

pub struct Keymap {
    pub binds: Vec<(Action, Slots)>,
    /// The Keyboard shortcuts window is open.
    pub open: bool,
    /// Waiting for a key to bind to (action, slot).
    capture: Option<(Action, usize)>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap { binds: defaults(), open: false, capture: None }
    }
}

/// Saved form: action id → slots. Unknown ids are dropped, missing ones keep their defaults.
pub type Saved = BTreeMap<String, Vec<Option<KeyboardShortcut>>>;

impl Keymap {
    pub fn to_saved(&self) -> Saved {
        self.binds.iter().map(|(a, s)| (a.id(), s.to_vec())).collect()
    }

    pub fn from_saved(saved: &Saved) -> Self {
        let mut k = Keymap::default();
        for (a, slots) in &mut k.binds {
            if let Some(s) = saved.get(&a.id()) {
                for (i, v) in s.iter().take(2).enumerate() {
                    slots[i] = *v;
                }
            }
        }
        k
    }

    pub fn get(&self, a: Action) -> Option<KeyboardShortcut> {
        self.binds.iter().find(|(x, _)| *x == a).and_then(|(_, s)| s[0].or(s[1]))
    }

    /// Text for a menu entry, e.g. "Ctrl+Z".
    pub fn text(&self, ctx: &egui::Context, a: Action) -> String {
        self.get(a).map(|s| ctx.format_shortcut(&s)).unwrap_or_default()
    }

    /// A key bound to a hold action is down (no command/alt held).
    pub fn held(&self, ui: &Ui, a: Action) -> bool {
        let Some((_, slots)) = self.binds.iter().find(|(x, _)| *x == a) else { return false };
        ui.input(|i| slots.iter().flatten().any(|s| i.key_down(s.logical_key) && !i.modifiers.command && !i.modifiers.alt))
    }

    /// Actions triggered by this frame's key presses. An exact modifier match wins; otherwise a
    /// logical one (so Ctrl+Plus works where "+" needs Shift).
    pub fn triggered(&self, ui: &Ui) -> Vec<Action> {
        if self.capture.is_some() {
            return vec![];
        }
        let presses: Vec<(Key, Modifiers, bool)> = ui.input(|i| {
            i.events.iter().filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, repeat, .. } => Some((*key, *modifiers, *repeat)),
                _ => None,
            }).collect()
        });
        let mut out = vec![];
        for (key, mods, repeat) in presses {
            let all = || self.binds.iter().flat_map(|(a, s)| s.iter().flatten().map(move |s| (*a, *s))).filter(|(a, s)| s.logical_key == key && *a != Action::RotateHold);
            let hit = all().find(|(_, s)| mods.matches_exact(s.modifiers)).or_else(|| all().find(|(_, s)| mods.matches_logically(s.modifiers)));
            if let Some((a, _)) = hit {
                if !repeat || a.repeats() {
                    out.push(a);
                }
            }
        }
        out
    }

    fn conflicts(&self, a: Action, s: KeyboardShortcut) -> Vec<String> {
        self.binds.iter().filter(|(x, slots)| *x != a && slots.contains(&Some(s))).map(|(x, _)| x.label()).collect()
    }

    /// Edit › Keyboard shortcuts…: click a shortcut, press the new keys. Esc cancels.
    pub fn window(&mut self, ctx: &egui::Context) {
        if !self.open {
            self.capture = None;
            return;
        }
        if let Some((a, slot)) = self.capture {
            let got = ctx.input(|i| i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } if !is_modifier(*key) => Some((*key, *modifiers)),
                _ => None,
            }));
            if let Some((key, mods)) = got {
                if key == Key::Escape && mods.is_none() {
                    self.capture = None;
                } else if let Some((_, s)) = self.binds.iter_mut().find(|(x, _)| *x == a) {
                    s[slot] = Some(KeyboardShortcut::new(Modifiers { mac_cmd: false, command: mods.command || mods.ctrl || mods.mac_cmd, ctrl: false, ..mods }, key));
                    self.capture = None;
                }
                // the key must not also act in the editor
                ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_))));
            }
        }
        let mut open = self.open;
        egui::Window::new("Keyboard shortcuts").open(&mut open).default_size([520.0, 560.0]).resizable(true).collapsible(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.weak("Click a shortcut, then press the new keys (Esc cancels).");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(crate::app::icon_text_button(Lucide::RotateCcw, "Reset all")).clicked() {
                        self.binds = defaults();
                        self.capture = None;
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut group = "";
                let rows: Vec<(Action, Slots)> = self.binds.clone();
                egui::Grid::new("keymap").num_columns(4).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
                    for (a, slots) in rows {
                        if a.group() != group {
                            group = a.group();
                            ui.label(RichText::new(group).strong());
                            ui.end_row();
                        }
                        ui.label(a.label());
                        for (i, s) in slots.iter().enumerate() {
                            let waiting = self.capture == Some((a, i));
                            let text = if waiting { "press keys…".to_string() } else { s.map(|s| ctx.format_shortcut(&s)).unwrap_or_else(|| "—".into()) };
                            let conflict = s.map(|s| self.conflicts(a, s)).unwrap_or_default();
                            let mut rt = RichText::new(text).monospace();
                            if !conflict.is_empty() {
                                rt = rt.color(Color32::from_rgb(235, 110, 90));
                            }
                            ui.horizontal(|ui| {
                                let r = ui.add(egui::Button::selectable(waiting, rt).min_size(egui::vec2(110.0, 0.0)));
                                let r = if conflict.is_empty() { r } else { r.on_hover_text(format!("Also bound to: {}", conflict.join(", "))) };
                                if r.clicked() {
                                    self.capture = Some((a, i));
                                }
                                if s.is_some() && crate::app::small_icon_button(ui, Lucide::X, "Clear").clicked() {
                                    if let Some((_, sl)) = self.binds.iter_mut().find(|(x, _)| *x == a) {
                                        sl[i] = None;
                                    }
                                }
                            });
                        }
                        ui.end_row();
                    }
                });
            });
        });
        self.open = open;
    }
}

/// Shift, Ctrl, Alt and Super on their own: part of a shortcut, never the whole of one.
fn is_modifier(k: Key) -> bool {
    matches!(k, Key::ShiftLeft | Key::ShiftRight | Key::ControlLeft | Key::ControlRight | Key::AltLeft | Key::AltRight | Key::SuperLeft | Key::SuperRight)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_round_trip_and_new_actions_keep_defaults() {
        let mut k = Keymap::default();
        k.binds[0].1[1] = Some(KeyboardShortcut::new(Modifiers::ALT, Key::U));
        let mut saved = k.to_saved();
        saved.remove(&Action::FlipView.id());
        saved.insert("gone.action".into(), vec![None]);
        let json = serde_json::to_string(&saved).unwrap();
        let back = Keymap::from_saved(&serde_json::from_str(&json).unwrap());
        assert_eq!(back.binds[0].1[1], Some(KeyboardShortcut::new(Modifiers::ALT, Key::U)));
        assert_eq!(back.get(Action::FlipView), Some(KeyboardShortcut::new(Modifiers::NONE, Key::H)));
    }

    #[test]
    fn default_shortcuts_are_unique() {
        let k = Keymap::default();
        for (a, slots) in &k.binds {
            for s in slots.iter().flatten() {
                assert!(k.conflicts(*a, *s).is_empty(), "{a:?} {s:?} conflicts with {:?}", k.conflicts(*a, *s));
            }
        }
    }
}
