//! Scroll ornament test sheet: `cargo run --release -p osl-core --example scroll_sheet -- out.png`
use osl_core::Project;
use serde_json::json;
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "scroll_sheet.png".into());
    let mut p = Project::new("scrolls");
    let sid = p.add_sprite("sheet", 720, 480);
    let bg = p.add_layer(&sid, "bg").unwrap();
    p.add_item(&bg, "bg", osl_core::Shape::Rect { w: 720.0, h: 480.0, radius: 0.0, chamfer: 0.0 }, Some(osl_core::Style::filled("#261e34")), osl_core::Transform::at(360.0, 240.0)).unwrap();
    let variants = [
        json!({"type":"scroll","w":200,"h":72}),
        json!({"type":"scroll","w":200,"h":72,"spread":45}),
        json!({"type":"scroll","w":200,"h":72,"style":"corner","spread":45,"leaves":3}),
        json!({"type":"scroll","w":200,"h":72,"style":"flourish","curl":2.0,"leaves":4}),
        json!({"type":"scroll","w":200,"h":72,"curl":0.7,"leaves":0,"weight":1.4}),
        json!({"type":"scroll","w":200,"h":72,"mirror":false,"leaves":5,"spread":-20}),
    ];
    for (i, v) in variants.iter().enumerate() {
        let (x, y) = (120.0 + (i % 3) as f32 * 240.0, 90.0 + (i / 3) as f32 * 240.0);
        let l = p.add_layer(&sid, "scroll").unwrap();
        p.patch(&l, &json!({"effects":[{"type":"metal","preset":"gold","size":3.5,"profile":"smooth","specular":1.0},{"type":"outline","color":"#2c1a06","width":1.2},{"type":"drop_shadow","color":"#00000080","dx":0,"dy":3,"blur":3}]})).unwrap();
        let shape: osl_core::Shape = serde_json::from_value(v.clone()).unwrap();
        p.add_item(&l, "scroll", shape, Some(osl_core::Style::filled("#d8a030")), osl_core::Transform::at(x, y)).unwrap();
    }
    std::fs::write(&out, osl_core::render::render_preview_png(p.sprite(&sid).unwrap(), 1.0, false).unwrap()).unwrap();
}
