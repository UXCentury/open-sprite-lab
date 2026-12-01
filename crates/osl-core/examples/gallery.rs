//! Renders every recipe into one atlas: `cargo run -p osl-core --example gallery -- out_dir`
use osl_core::{atlas, recipes, Project};
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "gallery".into());
    std::fs::create_dir_all(&out).unwrap();
    let mut p = Project::new("gallery");
    for r in recipes::RECIPES {
        let id = recipes::run(&mut p, r.name, None, &serde_json::json!({})).unwrap();
        let s = p.sprite(&id).unwrap();
        std::fs::write(format!("{out}/{}.png", r.name), osl_core::render::render_preview_png(s, 1.0, true).unwrap()).unwrap();
    }
    let a = atlas::pack(&p, None, "gallery_atlas.png", &Default::default()).unwrap();
    a.image.save_png(format!("{out}/gallery_atlas.png")).unwrap();
    std::fs::write(format!("{out}/gallery_atlas.json"), serde_json::to_string_pretty(&a.json).unwrap()).unwrap();
    osl_core::save(&p, std::path::Path::new(&format!("{out}/gallery.osl"))).unwrap();
}
