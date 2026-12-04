//! # OpenSpriteLab core
//!
//! Parametric, non-destructive 2D game-art engine:
//! - [`model`]: project → sprites → layers → items (shapes) + effects, serialized as `.osl` JSON
//! - [`geom`]: shapes, hand-drawn wobble, pressure brush ribbons, game-art generators
//! - [`guides`]: symmetry and snapping rulers (line, curve, concentric, perspective)
//! - [`effects`]: outline, glow, bevel, shadows, hatching, noise, pixelate…
//! - [`render`]: tiny-skia renderer
//! - [`anim`]: frame-by-frame animation (`<base>_NN` frames, holds, onion data, GIF / APNG export)
//! - [`atlas`]: sprite sheet packer with TexturePacker-compatible JSON
//! - [`cleanup`]: background removal for imported and AI-generated images
//! - [`ops`]: the editing API shared by the editor and the MCP server
//! - [`styles`]: premium style presets (effect stacks) for gold, gems, letters, magic…
//! - [`recipes`]: one-call complete sprites (slash VFX, icon tiles, rune stones…)

pub mod anim;
pub mod atlas;
pub mod cleanup;
pub mod effects;
pub mod fill;
pub mod font;
pub mod geom;
pub mod groups;
pub mod guides;
pub mod model;
pub mod ops;
pub mod paint;
pub mod recipes;
pub mod render;
pub mod selection;
pub mod styles;
pub mod materials;
pub mod critique;
pub mod svg;

pub use model::*;
pub use tiny_skia;

pub const EXTENSION: &str = "osl";

pub fn load(path: &std::path::Path) -> Result<Project, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Project::from_json(&s)
}

pub fn save(p: &Project, path: &std::path::Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    // write-then-rename so a watching editor never reads a half-written file
    let tmp = path.with_extension("osl.tmp");
    std::fs::write(&tmp, p.to_json()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The shared "live" project file: the MCP server and the editor both watch it,
/// so you see the agent draw in real time and the agent sees your edits.
pub fn live_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("OSL_LIVE") {
        return p.into();
    }
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home).join(".openspritelab").join("live.osl")
}
