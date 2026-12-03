use osl_core::*;
use serde_json::json;

fn alpha_at(pm: &tiny_skia::Pixmap, x: u32, y: u32) -> u8 {
    pm.data()[((y * pm.width() + x) * 4 + 3) as usize]
}

#[test]
fn colors_parse_and_roundtrip() {
    assert_eq!(Color::parse("#f00"), Some(Color([255, 0, 0, 255])));
    assert_eq!(Color::parse("#11223344").unwrap().to_hex(), "#11223344");
    assert_eq!(Color::parse("red").unwrap().0[3], 255);
    assert!(Color::parse("#zz0000").is_none());
}

#[test]
fn project_roundtrips_through_json() {
    let mut p = Project::new("t");
    for r in recipes::RECIPES {
        recipes::run(&mut p, r.name, None, &json!({})).unwrap();
    }
    let back = Project::from_json(&p.to_json()).unwrap();
    assert_eq!(p, back);
}

#[test]
fn every_shape_renders_pixels() {
    let shapes = [
        json!({"type":"rect","w":40,"h":30,"chamfer":6}),
        json!({"type":"ellipse","rx":20,"ry":14}),
        json!({"type":"flask","r":20}),
        json!({"type":"flask","r":20,"part":"liquid"}),
        json!({"type":"crown","w":40,"h":34}),
        json!({"type":"curl","h":40,"curl":0.8,"ball_start":4}),
        json!({"type":"polygon","sides":5,"radius":20,"inner_radius":9}),
        json!({"type":"path","points":[[-20,-10],[20,-15],[10,20]],"smooth":true}),
        json!({"type":"stroke","points":[[-30,0,0.5],[0,10,1],[30,0,0.5]],"width":8}),
        json!({"type":"bone","length":60,"thickness":12}),
        json!({"type":"chain","points":[[-30,0],[30,0]],"link_length":14,"link_width":9,"thickness":3}),
        json!({"type":"slash","length":60,"width":8}),
        json!({"type":"frame","w":60,"h":60,"thickness":5}),
        json!({"type":"gem","radius":25}),
        json!({"type":"jewel","cut":"oval","w":40}),
        json!({"type":"cloud","w":60,"h":36}),
        json!({"type":"sparks","count":12,"rx":25,"ry":25,"size":6}),
        json!({"type":"text","text":"42:X","size":20}),
        json!({"type":"flame","w":40,"h":60}),
        json!({"type":"lightning","length":70,"width":8}),
        json!({"type":"burst","radius":30}),
        json!({"type":"ring","radius":25,"thickness":5}),
        json!({"type":"ring","radius":25,"thickness":8,"sweep":200}),
        json!({"type":"swirl","radius":35,"width":10}),
        json!({"type":"leaf","length":60,"width":20,"curve":0.3}),
        json!({"type":"svg","d":"M0 0 C20 -30 60 -30 80 0 S 60 40 40 40 Q 10 40 0 0 Z"}),
        json!({"type":"icon","name":"trident","size":60}),
        json!({"type":"badge","sides":6,"radius":40,"thickness":8,"corner":4}),
        json!({"type":"diamond","width":70}),
        json!({"type":"cushion","w":80,"h":40}),
        json!({"type":"glint","size":30,"rays":8}),
        json!({"type":"facet","sides":5,"radius":35}),
    ];
    for s in shapes {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 96, 96);
        let shape: Shape = serde_json::from_value(s.clone()).unwrap();
        p.add_item(&sid, "", shape, None, Transform::at(48.0, 48.0)).unwrap();
        let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        assert!(render::alpha_bounds(&pm).is_some(), "{s} rendered nothing");
    }
}

#[test]
fn outline_effect_grows_silhouette() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    let l = p.add_layer(&sid, "l").unwrap();
    p.add_item(&l, "", Shape::Rect { w: 20.0, h: 20.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#fff")), Transform::at(32.0, 32.0)).unwrap();
    let before = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(alpha_at(&before, 20, 32), 0);
    p.patch(&l, &json!({"effects":[{"type":"outline","color":"#000","width":4}]})).unwrap();
    let after = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(alpha_at(&after, 20, 32), 255);
    assert_eq!(alpha_at(&after, 10, 32), 0);
}

#[test]
fn patch_merges_and_null_clears() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    let id = p.add_item(&sid, "", Shape::Ellipse { rx: 5.0, ry: 5.0 }, None, Transform::default()).unwrap();
    p.patch(&id, &json!({"transform":{"x":10},"style":{"stroke":null,"wobble":2}})).unwrap();
    let it = p.item(&id).unwrap();
    assert_eq!(it.transform.x, 10.0);
    assert!(it.style.stroke.is_none());
    assert!(it.style.fill.is_some());
    // changing shape type replaces the shape
    p.patch(&id, &json!({"shape":{"type":"rect","w":4,"h":4}})).unwrap();
    assert_eq!(p.item(&id).unwrap().shape.type_name(), "rect");
    assert!(p.patch(&id, &json!({"shape":{"w":"oops"}})).is_err());
}

#[test]
fn frames_and_atlas() {
    let mut p = Project::new("t");
    let sid = recipes::run(&mut p, "claw_slash", None, &json!({})).unwrap();
    let slash = p.sprite(&sid).unwrap().layers[0].items[0].id.clone();
    let frames = p
        .make_frames(&sid, 4, true, &[ops::Track { node: slash, field: "shape.length".into(), from: 50.0, to: 250.0 }], "out")
        .unwrap();
    assert_eq!(frames.len(), 4);
    let a = atlas::pack(&p, Some(&frames), "a.png", &Default::default()).unwrap();
    assert_eq!(a.json["animations"]["claw_slash"].as_array().unwrap().len(), 4);
    assert_eq!(a.json["frames"].as_object().unwrap().len(), 4);
}

#[test]
fn undo_redo() {
    let mut p = Project::new("t");
    let mut h = ops::History::default();
    h.checkpoint(&p);
    p.add_sprite("a", 10, 10);
    assert!(h.undo(&mut p));
    assert!(p.sprites.is_empty());
    assert!(h.redo(&mut p));
    assert_eq!(p.sprites.len(), 1);
}

#[test]
fn clip_mask_and_eraser() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    let base = p.add_layer(&sid, "base").unwrap();
    p.add_item(&base, "", Shape::Rect { w: 20.0, h: 20.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#fff")), Transform::at(32.0, 32.0)).unwrap();
    // eraser punches a hole in the middle of the base
    let mut er = Style::filled("#000");
    er.erase = true;
    p.add_item(&base, "", Shape::Ellipse { rx: 3.0, ry: 3.0 }, Some(er), Transform::at(32.0, 32.0)).unwrap();
    // a clipped full-canvas paint only shows inside the base
    let top = p.add_layer(&sid, "top").unwrap();
    p.patch(&top, &json!({"clip": true})).unwrap();
    p.add_item(&top, "", Shape::Rect { w: 64.0, h: 64.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#f00")), Transform::at(32.0, 32.0)).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(alpha_at(&pm, 32, 32), 0, "erased");
    assert_eq!(alpha_at(&pm, 5, 5), 0, "clipped outside the base");
    let i = ((26 * 64 + 26) * 4) as usize;
    assert_eq!(&pm.data()[i..i + 4], &[255, 0, 0, 255], "clip layer paints inside");
}

#[test]
fn textures_and_new_effects_render() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 96, 96);
    let l = p.add_layer(&sid, "").unwrap();
    for tex in ["pencil", "chalk", "charcoal", "soft", "marker", "watercolor"] {
        let mut st = Style::filled("#336");
        st.texture = tex.into();
        p.add_item(&l, "", Shape::Ellipse { rx: 20.0, ry: 20.0 }, Some(st), Transform::at(48.0, 48.0)).unwrap();
    }
    p.patch(&l, &json!({"effects":[{"type":"cel_shade"},{"type":"rim_light","color":"#fff","width":2},{"type":"gradient_map","stops":[[0,"#000"],[1,"#f80"]]}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert!(render::alpha_bounds(&pm).is_some());
    assert!(pm.data().chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "premultiplied invariant");
}

#[test]
fn resize_scales_the_design() {
    let mut p = Project::new("t");
    let sid = recipes::run(&mut p, "slime", None, &json!({})).unwrap();
    let a = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    p.resize_sprite(&sid, 512, 512, true).unwrap();
    let b = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let (_, _, aw, ah) = render::alpha_bounds(&a).unwrap();
    let (_, _, bw, bh) = render::alpha_bounds(&b).unwrap();
    assert!((bw as f32 / aw as f32 - 2.0).abs() < 0.1 && (bh as f32 / ah as f32 - 2.0).abs() < 0.1, "{aw}x{ah} -> {bw}x{bh}");
}

#[test]
fn annotated_preview_has_grid() {
    let mut p = Project::new("t");
    let sid = recipes::run(&mut p, "impact", None, &json!({})).unwrap();
    let s = p.sprite(&sid).unwrap();
    let id = s.layers[0].items[1].id.clone();
    let png = render::render_annotated_png(s, 1.0, true, true, &[id]).unwrap();
    assert!(png.len() > 1000);
}

#[test]
fn svg_paths_parse() {
    // relative commands, implicit repeats, arcs with packed flags, smooth curves
    let cs = svg::parse("m10 10 l20 0 10 10 h-5 v5 z M0 0 a10 10 0 01 20 0 t10 0 Z M5 5 c1 1 2 2 3 3 s4 4 5 5").unwrap();
    assert_eq!(cs.len(), 3);
    assert!(cs[0].closed && cs[1].closed && !cs[2].closed);
    assert_eq!(cs[0].pts[1], [30.0, 10.0]);
    assert_eq!(cs[0].pts[2], [40.0, 20.0]);
    // arc from (0,0) to (20,0) with r=10 passes through y=±10
    let ys: Vec<f32> = cs[1].pts.iter().map(|p| p[1]).collect();
    assert!(ys.iter().any(|y| (y.abs() - 10.0).abs() < 0.5));
    assert!(svg::parse("M0 0 X 5").is_err());
    for name in svg::ICONS.split(", ") {
        assert!(svg::icon(name, 100.0).map(|c| !c.is_empty()).unwrap_or(false), "icon {name}");
    }
}

#[test]
fn invalid_shapes_are_rejected() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    assert!(p.add_item(&sid, "", Shape::Icon { name: "nope".into(), size: 10.0 }, None, Transform::default()).is_err());
    let id = p.add_item(&sid, "", Shape::Icon { name: "star".into(), size: 10.0 }, None, Transform::default()).unwrap();
    assert!(p.patch(&id, &json!({"shape":{"name":"nope"}})).is_err());
    assert!(matches!(&p.item(&id).unwrap().shape, Shape::Icon { name, .. } if name == "star"), "failed patch rolls back");
}

#[test]
fn metal_effect_recolors() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    let l = p.add_layer(&sid, "").unwrap();
    p.add_item(&l, "", Shape::Ellipse { rx: 24.0, ry: 24.0 }, Some(Style::filled("#808080")), Transform::at(32.0, 32.0)).unwrap();
    p.patch(&l, &json!({"effects":[{"type":"metal","preset":"gold"}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let i = ((32 * 64 + 32) * 4) as usize;
    let c = &pm.data()[i..i + 3];
    assert!(c[0] > c[2] + 60 && c[1] > c[2], "gold is warm: {c:?}");
}

#[test]
fn brush_paints_and_mixes_wet_paint() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 96, 96);
    let l = p.add_layer(&sid, "").unwrap();
    // red base, then a wet blue oil stroke across it
    p.add_item(&l, "", Shape::Rect { w: 96.0, h: 40.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#ff0000")), Transform::at(48.0, 48.0)).unwrap();
    let mut b = paint::BrushSpec::preset("oil");
    b.size = 14.0;
    let stroke = vec![vec![[4.0, 48.0, 1.0], [48.0, 48.0, 1.0], [92.0, 48.0, 1.0]]];
    p.add_item(&l, "", Shape::Brush { strokes: stroke, brush: b }, Some(Style::filled("#0000ff")), Transform::default()).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let i = ((48 * 96 + 70) * 4) as usize;
    let c = &pm.data()[i..i + 4];
    assert!(c[2] > 40, "blue paint laid down: {c:?}");
    assert!(c[0] > 20, "wet paint picked up some red: {c:?}");
}

#[test]
fn humanize_and_form_painter_are_finite() {
    let mut strokes = vec![vec![[0.0, 0.0, 1.0], [50.0, 10.0, 1.0], [100.0, 0.0, 1.0]]];
    paint::humanize(&mut strokes, 1.0, 3);
    assert!(strokes[0].len() > 3);
    assert!(strokes.iter().flatten().all(|p| p.iter().all(|v| v.is_finite())));
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 128, 128);
    let l = p.add_layer(&sid, "base").unwrap();
    p.add_item(&l, "", Shape::Ellipse { rx: 50.0, ry: 45.0 }, Some(Style::filled("#3080e0")), Transform::at(64.0, 64.0)).unwrap();
    let fp = paint::FormParams { reflect: Color::parse("#6040a0"), ..Default::default() };
    let (target, ids, _) = p.paint_form(&l, None, &fp).unwrap();
    assert!(ids.len() >= 4, "several passes");
    let s = p.sprite(&sid).unwrap();
    assert!(s.layers.iter().any(|x| x.id == target && x.clip), "paints on a clipping layer");
    let json = p.to_json();
    assert!(Project::from_json(&json).is_ok(), "painted project round-trips (no NaN)");
    let pm = render::render_sprite(s, 1.0);
    assert_eq!(pm.data()[3], 0, "paint stays inside the form");
}

#[test]
fn every_brush_preset_renders() {
    for name in paint::PRESETS.split(", ").map(|n| n.split(' ').next().unwrap()) {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 64, 64);
        let l = p.add_layer(&sid, "").unwrap();
        p.add_item(&l, "", Shape::Rect { w: 64.0, h: 64.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#808080")), Transform::at(32.0, 32.0)).unwrap();
        let mut b = paint::BrushSpec::preset(name);
        b.size = 10.0;
        p.add_item(&l, "", Shape::Brush { strokes: vec![vec![[8.0, 32.0, 1.0], [56.0, 32.0, 1.0]]], brush: b }, Some(Style::filled("#ff8800")), Transform::default()).unwrap();
        let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        assert!(pm.data().chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "{name}: premultiplied invariant");
    }
}

#[test]
fn finishing_effects_and_supersampling() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 96, 96);
    let l = p.add_layer(&sid, "").unwrap();
    p.add_item(&l, "", Shape::Facet { sides: 6, radius: 40.0, table: 0.5, contrast: 1.0, rotate: 0.0 }, Some(Style::filled("#2f8ff0")), Transform::at(48.0, 48.0)).unwrap();
    p.patch(&l, &json!({"effects":[{"type":"form_light"},{"type":"gemstone","sparkles":5},{"type":"bloom"},{"type":"sharpen"}]})).unwrap();
    p.patch(&sid, &json!({"post":[{"type":"bloom","threshold":0.6},{"type":"sharpen","amount":0.8}]})).unwrap();
    let s = p.sprite(&sid).unwrap();
    for pm in [render::render_sprite(s, 1.0), render::render_sprite_hq(s, 1.0)] {
        assert_eq!((pm.width(), pm.height()), (96, 96));
        assert!(render::alpha_bounds(&pm).is_some());
        assert!(pm.data().chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "premultiplied invariant");
    }
    // an empty layer with every effect must not panic (regression: negative alpha from blur)
    let e = p.add_layer(&sid, "empty").unwrap();
    p.patch(&e, &json!({"effects":[{"type":"bloom"},{"type":"sharpen"},{"type":"gemstone"},{"type":"form_light"},{"type":"blur","radius":4},{"type":"sharpen","amount":2}]})).unwrap();
    let _ = render::render_sprite_hq(p.sprite(&sid).unwrap(), 1.0);
}

#[test]
fn s_grade_recipes_render() {
    let mut p = Project::new("t");
    for (r, params) in [("slot_symbol", json!({"shape":"triangle","color":"#b452f0","icon":"moon"})), ("jewel_cushion", json!({"object":"diamond"})), ("slot_symbol", json!({"style":"clean"}))] {
        let sid = recipes::run(&mut p, r, None, &params).unwrap();
        let s = p.sprite(&sid).unwrap();
        assert!(render::alpha_bounds(&render::render_sprite_hq(s, 0.5)).is_some(), "{r}");
    }
    assert!(Project::from_json(&p.to_json()).is_ok());
}

#[test]
fn scroll_ornament_renders_clean() {
    let variants = [
        json!({"type":"scroll","w":120,"h":44}),
        json!({"type":"scroll","w":120,"h":44,"style":"corner","spread":45,"leaves":6,"curl":3.5}),
        json!({"type":"scroll","w":120,"h":44,"style":"flourish","mirror":false,"leaves":0,"curl":0.25,"weight":3.0}),
        json!({"type":"scroll","w":90,"h":200,"spread":-90,"curl":0.0,"weight":0.0}),
        json!({"type":"scroll","w":0,"h":0}),
    ];
    for v in variants {
        let shape: Shape = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(shape.type_name(), "scroll");
        shape.validate().unwrap();
        // geometry is finite for every parameter combination
        let prims = osl_core::geom::build(&shape, 0);
        assert!(prims.iter().flat_map(|p| p.contours.iter().flatten()).all(|p| p[0].is_finite() && p[1].is_finite()), "{v}: NaN in geometry");
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 160, 120);
        let l = p.add_layer(&sid, "").unwrap();
        p.patch(&l, &json!({"effects":[{"type":"metal","preset":"gold","size":3},{"type":"outline","color":"#2c1a06","width":1},{"type":"drop_shadow","color":"#00000080","dx":0,"dy":3,"blur":3}]})).unwrap();
        p.add_item(&l, "", shape, None, Transform::at(80.0, 40.0)).unwrap();
        let pm = render::render_sprite_hq(p.sprite(&sid).unwrap(), 1.0);
        if v["w"].as_f64().unwrap() > 0.0 {
            assert!(pm.data().chunks(4).filter(|c| c[3] > 200).count() > 150, "{v}: renders pixels");
        }
        assert!(pm.data().chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "{v}: premultiplied invariant");
        // round-trips through the file format
        let back = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
    }
    assert!(serde_json::from_value::<Shape>(json!({"type":"scroll","w":10,"h":10,"style":"nope"})).unwrap().validate().is_err());
    // old files without the new facet field still load, and the turned facet stays clean
    let old: Shape = serde_json::from_value(json!({"type":"facet","sides":4,"radius":40})).unwrap();
    assert!(matches!(old, Shape::Facet { rotate, .. } if rotate == 0.0));
    for (sides, rot) in [(3u32, 180.0f32), (4, 45.0), (5, 13.0), (12, 0.0)] {
        let prims = osl_core::geom::build(&Shape::Facet { sides, radius: 40.0, table: 0.5, contrast: 3.0, rotate: rot }, 0);
        assert!(prims.iter().flat_map(|p| p.contours.iter().flatten()).all(|p| p[0].is_finite() && p[1].is_finite()));
    }
}

#[test]
fn coins_textures_and_small_forms() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 128, 128);
    let l = p.add_layer(&sid, "").unwrap();
    for (x, t) in [(30.0, 0.0), (60.0, 0.6), (90.0, 0.9)] {
        p.add_item(&l, "", Shape::Coin { radius: 16.0, tilt: t, thickness: None }, None, Transform::at(x, 40.0)).unwrap();
    }
    let w = p.add_layer(&sid, "").unwrap();
    p.add_item(&w, "", Shape::Rect { w: 80.0, h: 30.0, radius: 4.0, chamfer: 0.0 }, Some(Style::filled("#8a4a1e")), Transform::at(64.0, 90.0)).unwrap();
    for kind in ["wood", "stone", "fabric", "leather", "brushed"] {
        p.patch(&w, &json!({"effects":[{"type":"texture","kind":kind},{"type":"form_light"},{"type":"metal","preset":"gold"}]})).unwrap();
        let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        assert!(pm.data().chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "{kind}");
    }
    // a small pearl under form_light stays light, not gray
    let pl = p.add_layer(&sid, "").unwrap();
    p.add_item(&pl, "", Shape::Ellipse { rx: 6.0, ry: 6.0 }, Some(Style::filled("#f2ece6")), Transform::at(110.0, 110.0)).unwrap();
    p.patch(&pl, &json!({"effects":[{"type":"form_light","shadow":"#7a6a80","light":"#ffffff"}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let i = ((110 * 128 + 110) * 4) as usize;
    assert!(pm.data()[i] > 170, "pearl center stays light: {:?}", &pm.data()[i..i + 4]);
}

// ---------------------------------------------------------------- premium style

fn one_rect(p: &mut Project, fx: serde_json::Value) -> (String, String) {
    let sid = p.add_sprite("s", 64, 64);
    let l = p.add_layer(&sid, "l").unwrap();
    p.add_item(&l, "", Shape::Rect { w: 20.0, h: 20.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#ffcc00")), Transform::at(32.0, 32.0)).unwrap();
    p.patch(&l, &json!({ "effects": fx })).unwrap();
    (sid, l)
}

fn rgba_at(pm: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * pm.width() + x) * 4) as usize;
    let d = pm.data();
    [d[i], d[i + 1], d[i + 2], d[i + 3]]
}

#[test]
fn every_jewel_cut_renders_inside_its_box() {
    for cut in geom::JEWEL_CUTS {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 128, 128);
        let shape: Shape = serde_json::from_value(json!({"type":"jewel","cut":cut,"w":60,"h":80})).unwrap();
        p.add_item(&sid, "", shape, None, Transform::at(64.0, 64.0)).unwrap();
        let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        let (x, y, w, h) = render::alpha_bounds(&pm).unwrap_or_else(|| panic!("{cut} rendered nothing"));
        assert!((58..=63).contains(&w) && (78..=83).contains(&h), "{cut}: {w}x{h}");
        assert!((x as i32 - 34).abs() <= 2 && (y as i32 - 24).abs() <= 2, "{cut} not centered: {x},{y}");
    }
    let bad: Shape = serde_json::from_value(json!({"type":"jewel","cut":"blob","w":10})).unwrap();
    assert!(bad.validate().is_err());
}

#[test]
fn outline_stack_draws_rings_in_order() {
    let mut p = Project::new("t");
    let (sid, _) = one_rect(&mut p, json!([{"type":"outline_stack","rings":[
        {"color":"#ffffff","width":2,"inner":true},{"color":"#ff0000","width":3},{"color":"#0000ff","width":3}]}]));
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    // rect spans x 22..42: inner light lip, then red, then blue, then nothing
    assert_eq!(rgba_at(&pm, 22, 32), [255, 255, 255, 255]);
    assert_eq!(rgba_at(&pm, 32, 32)[2], 0);
    assert_eq!(rgba_at(&pm, 20, 32), [255, 0, 0, 255]);
    assert_eq!(rgba_at(&pm, 17, 32), [0, 0, 255, 255]);
    assert_eq!(rgba_at(&pm, 14, 32)[3], 0);
}

#[test]
fn extrude_and_sparkle_add_pixels_outside() {
    let mut p = Project::new("t");
    let (sid, l) = one_rect(&mut p, json!([{"type":"extrude","dy":8,"color":"#a0146e"}]));
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(rgba_at(&pm, 32, 48)[3], 255, "extruded depth below the form");
    assert_eq!(rgba_at(&pm, 32, 18)[3], 0, "nothing above");
    p.patch(&l, &json!({"effects":[{"type":"color_adjust","brightness":0.5},{"type":"sparkle","count":1,"size":30,"threshold":0.5}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let outside = (0..64).filter(|x| !(21..=42).contains(x)).filter(|x| rgba_at(&pm, *x, 32)[3] > 0 || (0..64).any(|y| rgba_at(&pm, *x, y)[3] > 0)).count();
    assert!(outside > 0, "glint rays reach beyond the silhouette");
}

#[test]
fn item_effects_stay_on_their_item() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 96, 48);
    let l = p.add_layer(&sid, "l").unwrap();
    let a = p.add_item(&l, "", Shape::Rect { w: 16.0, h: 16.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#fff")), Transform::at(24.0, 24.0)).unwrap();
    p.add_item(&l, "", Shape::Rect { w: 16.0, h: 16.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#fff")), Transform::at(72.0, 24.0)).unwrap();
    p.patch(&a, &json!({"effects":[{"type":"outline","color":"#000","width":4}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(rgba_at(&pm, 14, 24)[3], 255, "outlined item");
    assert_eq!(rgba_at(&pm, 62, 24)[3], 0, "neighbour untouched");
    // round-trips, and empty stacks are not serialized
    let json = p.to_json();
    assert_eq!(json.matches("\"effects\": [").count(), 2, "{json}");
    assert_eq!(Project::from_json(&json).unwrap(), p);
}

#[test]
fn fit_overlay_spans_the_visible_bounds() {
    let mut p = Project::new("t");
    let (sid, _) = one_rect(&mut p, json!([{"type":"color_overlay","fit":true,"paint":{"linear":{"from":[0,0],"to":[0,1],"stops":[[0,"#ff0000"],[1,"#0000ff"]]}}}]));
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let (top, bot) = (rgba_at(&pm, 32, 23), rgba_at(&pm, 32, 41));
    assert!(top[0] > 220 && top[2] < 40, "{top:?}");
    assert!(bot[2] > 220 && bot[0] < 40, "{bot:?}");
}

#[test]
fn metal_color_ramp_rim_light_and_tinted_bloom() {
    let r = effects::banded_ramp(Color::parse("#3fbf7f").unwrap(), 4);
    assert!(r.len() >= 10 && r.windows(2).all(|w| w[0].0 <= w[1].0));
    let mut p = Project::new("t");
    let (sid, _) = one_rect(&mut p, json!([
        {"type":"metal","color":"#3fbf7f","bands":4},
        {"type":"rim_light","color":"#ff00ff","width":4,"angle":320,"softness":0.8},
        {"type":"bloom","threshold":0.3,"radius":4,"tint":"#00ffff"}]));
    let pm = render::render_sprite_hq(p.sprite(&sid).unwrap(), 1.0);
    assert!(render::alpha_bounds(&pm).unwrap().2 > 20, "bloom spreads past the form");
}

#[test]
fn styles_and_premium_recipes() {
    for st in styles::STYLES {
        let fx = styles::style_effects(st.name, Color::parse("#ff2266"), 6.0).unwrap();
        assert!(!fx.is_empty(), "{}", st.name);
    }
    for f in styles::FINISHES {
        assert_eq!(styles::finish_effects(f.name).unwrap().len(), 3);
    }
    assert!(styles::style_effects("nope", None, 6.0).is_err());
    let mut p = Project::new("t");
    for (r, params) in [
        ("premium_gem", json!({"cut":"pear","color":"#e0103a"})),
        ("premium_gem", json!({"cut":"emerald","setting":"none"})),
        ("premium_coin", json!({"tilt":0.6,"icon":"star","size":128})),
        ("premium_crown", json!({"metal":"silver"})),
        ("premium_orb", json!({"color":"#2a8cff","metal":"pink_gold"})),
        ("premium_letter", json!({"text":"BIG\nWIN","depth":"#2040c0"})),
        ("premium_letter", json!({"text":"POP","style":"candy","glyph":48})),
    ] {
        let sid = recipes::run(&mut p, r, None, &params).unwrap();
        let s = p.sprite(&sid).unwrap();
        assert!(render::alpha_bounds(&render::render_sprite(s, 0.5)).is_some(), "{r}");
    }
    assert!(recipes::run(&mut p, "premium_gem", None, &json!({"cut":"blob"})).is_err());
    // premium pieces define their edges with outline stacks, never the shapes' default ink
    for s in p.sprites.iter().filter(|s| s.name.starts_with("premium")) {
        for it in s.layers.iter().flat_map(|l| &l.items) {
            assert!(it.style.stroke.is_none(), "{} / {} inherited an ink stroke", s.name, it.name);
        }
    }
    assert_eq!(Project::from_json(&p.to_json()).unwrap(), p);
}

#[test]
fn resize_scales_item_effects_and_rings() {
    let mut p = Project::new("t");
    let (sid, l) = one_rect(&mut p, json!([{"type":"outline_stack","rings":[{"color":"#f00","width":2}]}]));
    let it = p.layer_mut(&l).unwrap().items[0].id.clone();
    p.patch(&it, &json!({"effects":[{"type":"glow","color":"#fff","radius":4}]})).unwrap();
    p.resize_sprite(&sid, 128, 128, true).unwrap();
    let v = p.node_json(&l).unwrap();
    assert_eq!(v["effects"][0]["rings"][0]["width"], json!(4.0));
    assert_eq!(p.node_json(&it).unwrap()["effects"][0]["radius"], json!(8.0));
}

// ---------------------------------------------------------------- materials, light, critique

#[test]
fn materials_render_and_own_the_fill() {
    for m in materials::MATERIALS {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 96, 96);
        let l = p.add_layer(&sid, "l").unwrap();
        let it = p.add_item(&l, "", Shape::Ellipse { rx: 30.0, ry: 30.0 }, Some(Style::filled("#00ff00")), Transform::at(48.0, 48.0)).unwrap();
        p.patch(&it, &json!({"material": m.name})).unwrap();
        assert_eq!(p.item(&it).unwrap().material.as_ref().unwrap().name, m.name);
        let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        assert!(render::alpha_bounds(&pm).is_some(), "{} rendered nothing", m.name);
        if m.name != "glass" {
            let c = rgba_at(&pm, 48, 48);
            assert!(!(c[1] > 200 && c[0] < 60 && c[2] < 60), "{} kept the green fill: {c:?}", m.name);
        }
    }
    // object form with overrides, and validation
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    let it = p.add_item(&sid, "", Shape::Ellipse { rx: 20.0, ry: 20.0 }, None, Transform::at(32.0, 32.0)).unwrap();
    p.patch(&it, &json!({"material": {"name": "metal", "color": "#3050ff", "outline": false, "size": 4}})).unwrap();
    let m = p.item(&it).unwrap().material.clone().unwrap();
    assert!(!m.outline && m.size == Some(4.0) && m.color.is_some());
    assert!(p.patch(&it, &json!({"material": "unobtainium"})).is_err());
    assert_eq!(p.item(&it).unwrap().material.as_ref().unwrap().name, "metal", "failed patch rolls back");
    let fx = materials::effects(&m, 4.0).unwrap();
    assert!(!fx.iter().any(|e| e.type_name() == "outline_stack"));
    assert_eq!(Project::from_json(&p.to_json()).unwrap(), p);
}

#[test]
fn sprite_light_reaims_effects_and_shadows() {
    let l = Light { angle: 300.0, elevation: Some(50.0) };
    match effects::relight(&serde_json::from_value(json!({"type":"drop_shadow","color":"#000","dx":0,"dy":6})).unwrap(), &l) {
        Effect::DropShadow { dx, dy, .. } => assert!(dx.abs() < 1e-3 && (dy + 6.0).abs() < 1e-3, "{dx},{dy}"),
        _ => unreachable!(),
    }
    match effects::relight(&serde_json::from_value(json!({"type":"emboss","size":4,"angle":120})).unwrap(), &l) {
        Effect::Emboss { angle, elevation, .. } => assert!((angle - 300.0).abs() < 1e-3 && elevation == 50.0),
        _ => unreachable!(),
    }
    // rendered: the shadow moves above the form when the light comes from below
    let mut p = Project::new("t");
    let (sid, _) = one_rect(&mut p, json!([{"type":"drop_shadow","color":"#000000","dx":0,"dy":8,"blur":0}]));
    let below = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(rgba_at(&below, 32, 46)[3], 255);
    p.patch(&sid, &json!({"light": {"angle": 300}})).unwrap();
    let above = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(rgba_at(&above, 32, 46)[3], 0);
    assert_eq!(rgba_at(&above, 32, 18)[3], 255);
}

#[test]
fn fresnel_clears_the_middle() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 64, 64);
    let l = p.add_layer(&sid, "l").unwrap();
    p.add_item(&l, "", Shape::Ellipse { rx: 28.0, ry: 28.0 }, Some(Style::filled("#80d0ff")), Transform::at(32.0, 32.0)).unwrap();
    p.patch(&l, &json!({"effects":[{"type":"fresnel","center":0.2,"width":10}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let (mid, rim) = (rgba_at(&pm, 32, 32)[3], rgba_at(&pm, 32, 6)[3]);
    assert!(mid < 70 && rim > 200, "mid {mid} rim {rim}");
}

#[test]
fn critique_scores_and_suggests() {
    let mut p = Project::new("t");
    let empty = p.add_sprite("e", 64, 64);
    assert_eq!(critique::critique(p.sprite(&empty).unwrap()).score, 0);
    // a flat grey square in the corner: flat, no highlights, no ink, small, mushy
    let flat = p.add_sprite("f", 128, 128);
    p.add_item(&flat, "", Shape::Rect { w: 40.0, h: 40.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#808080")), Transform::at(30.0, 30.0)).unwrap();
    let c = critique::critique(p.sprite(&flat).unwrap());
    assert!(c.score < 40, "{c:?}");
    assert!(c.issues.iter().any(|i| i.contains("flat values")) && c.issues.iter().any(|i| i.contains("canvas")));
    assert_eq!(c.issues.len(), c.suggestions.len());
    assert!(critique::preview_png(p.sprite(&flat).unwrap()).unwrap().len() > 500);
}

/// Pins the calibration: deliberately bad < flat old-style < premium, and 100 stays rare.
#[test]
fn critique_ordering_bad_flat_premium() {
    let mut p = Project::new("t");
    let score = |p: &Project, id: &str| critique::critique(p.sprite(id).unwrap());
    // deliberately bad: one flat-filled blob, no outline, no light
    let bad = p.add_sprite("bad", 256, 256);
    let blob = p.add_item(&bad, "blob", Shape::Ellipse { rx: 90.0, ry: 80.0 }, Some(Style::filled("#7a6a9a")), Transform::at(128.0, 128.0)).unwrap();
    let bad_c = score(&p, &bad);
    // the fixes point at the offending item
    assert!(bad_c.suggestions.iter().any(|s| s.contains(&blob)), "{:?}", bad_c.suggestions);
    // flat old-style symbols: a metal-effect coin and plain score digits
    let coin = p.add_sprite("old_coin", 256, 256);
    let l = p.add_layer(&coin, "l").unwrap();
    p.patch(&l, &json!({"effects":[{"type":"metal","preset":"gold","size":6}]})).unwrap();
    p.add_item(&l, "coin", Shape::Coin { radius: 100.0, tilt: 0.0, thickness: None }, None, Transform::at(128.0, 128.0)).unwrap();
    let digits = recipes::run(&mut p, "score_digits", None, &json!({"text":"WIN"})).unwrap();
    let flat_scores = [score(&p, &coin).score, score(&p, &digits).score];
    // premium
    let mut prem = vec![];
    for (r, params) in [("premium_gem", json!({"cut":"marquise","color":"#a040ff"})), ("premium_crown", json!({})), ("premium_letter", json!({"text":"WIN"}))] {
        let sid = recipes::run(&mut p, r, None, &params).unwrap();
        prem.push((r, score(&p, &sid).score));
    }
    let flat_max = *flat_scores.iter().max().unwrap();
    let prem_min = prem.iter().map(|x| x.1).min().unwrap();
    assert!(bad_c.score + 5 < *flat_scores.iter().min().unwrap(), "bad {} vs flat {flat_scores:?}", bad_c.score);
    assert!(flat_max + 8 <= prem_min, "flat {flat_scores:?} vs premium {prem:?}");
    assert!(prem.iter().all(|x| x.1 < 100), "100 should be rare: {prem:?}");
}

// ---------------------------------------------------------------- 3/4 solids, ink weight, nebula

#[test]
fn box3_and_cylinder_render_with_faces() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 256, 256);
    let flat = p.add_item(&sid, "", serde_json::from_value(json!({"type":"box3","w":120,"h":60,"depth":30,"lid":"none","planks":3})).unwrap(), None, Transform::at(110.0, 150.0)).unwrap();
    let b_flat = render::item_bounds(p.item(&flat).unwrap()).unwrap();
    p.patch(&flat, &json!({"shape":{"lid":"dome","lid_h":40}})).unwrap();
    let b_dome = render::item_bounds(p.item(&flat).unwrap()).unwrap();
    assert!(b_dome[1] < b_flat[1] - 30.0, "dome lid rises above the box: {b_flat:?} {b_dome:?}");
    assert!(b_dome[2] > 110.0 + 60.0 + 10.0, "side face recedes to the right");
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    // front face and side face are shaded differently
    let (front, side) = (rgba_at(&pm, 110, 151), rgba_at(&pm, 110 + 60 + 8, 151));
    assert!(front[3] == 255 && side[3] == 255 && front[0] > side[0], "{front:?} {side:?}");
    assert!(p.patch(&flat, &json!({"shape":{"lid":"pyramid"}})).is_err());
    let cyl = p.add_sprite("c", 128, 128);
    let it = p.add_item(&cyl, "", serde_json::from_value(json!({"type":"cylinder","rx":40,"ry":12,"h":50,"ridges":20})).unwrap(), None, Transform::at(64.0, 64.0)).unwrap();
    let b = render::item_bounds(p.item(&it).unwrap()).unwrap();
    assert!((b[3] - b[1] - 74.0).abs() < 3.0 && (b[2] - b[0] - 80.0).abs() < 3.0, "{b:?}");
}

#[test]
fn outline_weight_follows_the_light() {
    let mut p = Project::new("t");
    let (sid, l) = one_rect(&mut p, json!([{"type":"outline_stack","light":0.8,"angle":120,"rings":[{"color":"#000000","width":4}]}]));
    let ink_reach = |pm: &tiny_skia::Pixmap, x0: u32, dx: i32| (0..10).take_while(|k| rgba_at(pm, (x0 as i32 + dx * k) as u32, 32)[3] > 128).count();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    // rect spans x 22..42: light from the left → thin ink on the left, heavy on the right
    let (left, right) = (ink_reach(&pm, 21, -1), ink_reach(&pm, 42, 1));
    assert!(right > left + 2, "left {left} right {right}");
    // the sprite light swings it around
    p.patch(&sid, &json!({"light": {"angle": 300}})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let (left2, right2) = (ink_reach(&pm, 21, -1), ink_reach(&pm, 42, 1));
    assert!(left2 > right2 + 2, "relit: left {left2} right {right2}");
    let _ = l;
}

#[test]
fn nebula_and_glitter_stay_inside() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 96, 96);
    let l = p.add_layer(&sid, "l").unwrap();
    p.add_item(&l, "", Shape::Ellipse { rx: 40.0, ry: 40.0 }, Some(Style::filled("#401080")), Transform::at(48.0, 48.0)).unwrap();
    let before = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    p.patch(&l, &json!({"effects":[{"type":"nebula","color":"#ff80ff","arms":2,"amount":1.2,"seed":3},{"type":"glitter","count":20,"size":5,"seed":2}]})).unwrap();
    let after = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let lum = |c: [u8; 4]| c[0] as u32 + c[1] as u32 + c[2] as u32;
    let (mut brighter, mut outside_changed) = (0, 0);
    for y in 0..96 {
        for x in 0..96 {
            let (a, b) = (rgba_at(&before, x, y), rgba_at(&after, x, y));
            if a[3] == 0 && b[3] != 0 {
                outside_changed += 1;
            }
            if lum(b) > lum(a) + 30 {
                brighter += 1;
            }
        }
    }
    assert_eq!(outside_changed, 0);
    assert!(brighter > 300, "{brighter}");
}

#[test]
fn streak_core_and_energy_material() {
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 128, 128);
    let l = p.add_layer(&sid, "l").unwrap();
    let it = p.add_item(&l, "", serde_json::from_value(json!({"type":"streak","w":60,"h":100,"turns":2,"width":12,"seed":1})).unwrap(), Some(Style::filled("#ff40b0")), Transform::at(64.0, 64.0)).unwrap();
    let b = render::item_bounds(p.item(&it).unwrap()).unwrap();
    assert!(b[3] - b[1] > 90.0 && b[2] - b[0] > 30.0 && b[2] - b[0] < 80.0, "{b:?}");
    // core: the middle of a form turns white, the edge keeps its color
    let core = p.add_sprite("c", 64, 64);
    let cl = p.add_layer(&core, "l").unwrap();
    p.add_item(&cl, "", Shape::Rect { w: 30.0, h: 30.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#ff0000")), Transform::at(32.0, 32.0)).unwrap();
    p.patch(&cl, &json!({"effects":[{"type":"core","color":"#ffffff","width":8}]})).unwrap();
    let pm = render::render_sprite(p.sprite(&core).unwrap(), 1.0);
    let (mid, edge) = (rgba_at(&pm, 32, 32), rgba_at(&pm, 18, 32));
    assert!(mid[1] > 240 && edge[1] < 120, "mid {mid:?} edge {edge:?}");
    // energy: no ink, no shadow, glows beyond the form
    let m: MaterialRef = serde_json::from_value(json!("energy")).unwrap();
    let fx = materials::effects(&m, 6.0).unwrap();
    assert!(!fx.iter().any(|e| matches!(e.type_name(), "outline_stack" | "drop_shadow")));
    assert!(fx.iter().any(|e| e.type_name() == "core") && fx.iter().any(|e| e.type_name() == "glow"));
    p.patch(&it, &json!({"material": "energy"})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let lit = (0..128u32).flat_map(|y| (0..128u32).map(move |x| (x, y))).filter(|(x, y)| rgba_at(&pm, *x, *y)[3] > 0).count();
    assert!(lit as f32 > 128.0 * 128.0 * 0.15, "halo spreads: {lit}");
}

fn shape_of(v: serde_json::Value) -> Shape {
    serde_json::from_value(v).unwrap()
}

fn bounds_of(v: serde_json::Value) -> [f32; 4] {
    geom::bounds(&geom::build(&shape_of(v), 0)).unwrap()
}

#[test]
fn flask_parts_fit_together() {
    let f = |part: &str| json!({"type":"flask","r":80,"squash":0.8,"neck_w":50,"neck_h":24,"lip":9,"wall":3,"level":0.7,"part":part});
    let glass = bounds_of(f("glass"));
    // bulb 160 wide, 128 tall; the neck rises 24 above it
    assert!((glass[2] - glass[0] - 160.0).abs() < 2.0, "{glass:?}");
    assert!((glass[3] - 64.0).abs() < 1.0 && (glass[1] + 64.0 + 24.0).abs() < 1.5, "{glass:?}");
    // the neck flows into the bulb: the outline narrows smoothly to the neck, never jumps
    let d = geom::FlaskDims::new(80.0, 0.8, Some(50.0), Some(24.0), Some(9.0), Some(3.0));
    let mut prev = d.half_width(d.top());
    assert!((prev - 25.0).abs() < 0.5, "neck half-width {prev}");
    for i in 1..=200 {
        let y = d.top() + (0.0 - d.top()) * i as f32 / 200.0;
        let w = d.half_width(y);
        assert!(w >= prev - 1e-3 && w - prev < 6.0, "shoulder step at y={y}: {prev} -> {w}");
        prev = w;
    }
    // liquid sits inside the glass, below the fill line; the surface ellipse caps it
    let liq = bounds_of(f("liquid"));
    assert!(liq[0] > glass[0] && liq[2] < glass[2] && liq[3] < glass[3], "{liq:?} {glass:?}");
    let level_y = 64.0 - 0.7 * 128.0;
    assert!(liq[1] < level_y && liq[1] > level_y - 25.0, "{liq:?}");
    let surf = bounds_of(f("surface"));
    assert!((surf[1] + surf[3]) * 0.5 - level_y < 0.5 && surf[2] <= liq[2] + 0.5, "{surf:?}");
    // the cork is seated: it reaches down into the neck and stands above the lip
    let (cork, lip) = (bounds_of(f("cork")), bounds_of(f("lip")));
    assert!(cork[3] > lip[3] + 4.0 && cork[1] < lip[1] - 10.0, "cork {cork:?} lip {lip:?}");
    assert!(cork[2] - cork[0] < lip[2] - lip[0], "cork narrower than the rim");
    assert!(lip[2] - lip[0] > 50.0, "rim wider than the neck: {lip:?}");
    let shine = bounds_of(f("shine"));
    assert!(shine[2] < 0.0 && shine[3] < 10.0, "shine sits upper-left: {shine:?}");
}

#[test]
fn crown_has_peaks_tips_and_band() {
    let c = |part: &str| bounds_of(json!({"type":"crown","w":100,"h":90,"points":3,"tips":8,"band":18,"part":part}));
    let (body, band, tips, all) = (c("body"), c("band"), c("tips"), c("all"));
    assert!(tips[1] < body[1] && band[3] > body[3] - 1.0, "tips on top, band at the bottom: {tips:?} {body:?} {band:?}");
    assert!(band[1] > body[1] + 40.0, "{band:?}");
    assert!((all[3] - all[1]) > (body[3] - body[1]) + 5.0, "{all:?}");
    // valleys between peaks: the body does not cover a point midway between two peaks near the top
    let prims = geom::build(&shape_of(json!({"type":"crown","w":100,"h":90,"part":"body"})), 0);
    assert!(!geom::hit(&prims, [-23.0, body[1] + 8.0], 0.0), "concave dip between peaks");
    assert!(geom::hit(&prims, [0.0, body[1] + 4.0], 0.0), "center peak");
    assert!(geom::bounds(&geom::build(&shape_of(json!({"type":"crown","w":100,"h":90,"tips":0,"part":"tips"})), 0)).is_none());
}

#[test]
fn curl_bends_curls_and_knobs() {
    let straight = bounds_of(json!({"type":"curl","h":100,"bend":0,"width":10}));
    assert!((straight[3] - straight[1] - 100.0).abs() < 6.0 && straight[2] - straight[0] < 12.0, "{straight:?}");
    let bowed = bounds_of(json!({"type":"curl","h":100,"bend":0.3,"width":10}));
    assert!(bowed[2] > 12.0 && bowed[0] > -6.0, "bows right: {bowed:?}");
    let left = bounds_of(json!({"type":"curl","h":100,"bend":-0.3,"width":10}));
    assert!(left[0] < -12.0, "{left:?}");
    let curled = bounds_of(json!({"type":"curl","h":100,"bend":0.3,"width":10,"curl":1.0}));
    assert!(curled[3] > bowed[3] + 5.0 || curled[2] > bowed[2] + 5.0 || curled[0] < bowed[0] - 5.0, "volute grows the shape: {curled:?}");
    let knobs = bounds_of(json!({"type":"curl","h":100,"bend":0,"width":6,"ball_start":10,"ball_end":10}));
    assert!(knobs[2] - knobs[0] >= 19.0 && knobs[1] < -59.0, "{knobs:?}");
}

#[test]
fn cylinder_taper_and_chest_planks() {
    let cup = bounds_of(json!({"type":"cylinder","rx":40,"ry":10,"h":20,"taper":0.5}));
    assert!((cup[2] - cup[0] - 80.0).abs() < 1.0 && (cup[3] - 15.0).abs() < 1.0, "{cup:?}");
    let pm_of = |planks: u32| {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 160, 160);
        p.add_item(&sid, "", shape_of(json!({"type":"box3","w":120,"h":80,"depth":20,"lid":"dome","lid_h":30,"planks":planks})), None, Transform::at(70.0, 100.0)).unwrap();
        render::render_sprite(p.sprite(&sid).unwrap(), 1.0)
    };
    // a seam between planks is a dark gap; plain wood has none
    let darkest = |pm: &tiny_skia::Pixmap| (70..130).map(|y| rgba_at(pm, 40, y)).map(|c| c[0] as u32 + c[1] as u32 + c[2] as u32).min().unwrap();
    let (plain, planked) = (darkest(&pm_of(0)), darkest(&pm_of(4)));
    assert!(planked + 120 < plain, "planks {planked} vs plain {plain}");
    // dome vault: shaded lighter toward the crest than at its base
    let pm = pm_of(4);
    let lum = |y: u32| { let c = rgba_at(&pm, 50, y); c[0] as u32 + c[1] as u32 + c[2] as u32 };
    assert!(lum(38) > lum(57) + 20, "crest {} base {}", lum(38), lum(57));
}

#[test]
fn jewel_mains_make_bolder_facets() {
    let count = |m: u32| geom::build(&shape_of(json!({"type":"jewel","cut":"round","w":120,"mains":m,"fire":0})), 0).len();
    let fine = geom::build(&shape_of(json!({"type":"jewel","cut":"round","w":120,"fire":0})), 0).len();
    assert_eq!(count(8), fine, "8 mains is the default");
    assert!(count(6) + 8 < fine, "6 mains: fewer, bigger facets ({} vs {fine})", count(6));
    // the bold pavilion still alternates light and dark through the table
    let mut p = Project::new("t");
    let sid = p.add_sprite("s", 128, 128);
    p.add_item(&sid, "", shape_of(json!({"type":"jewel","cut":"round","w":120,"mains":6,"fire":0,"contrast":1.4})), Some(Style::filled("#2050e0")), Transform::at(64.0, 64.0)).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let lums: Vec<i32> = (0..12).map(|k| {
        let a = (k as f32 * 30.0 + 15.0).to_radians();
        let c = rgba_at(&pm, (64.0 + 16.0 * a.cos()) as u32, (64.0 + 16.0 * a.sin()) as u32);
        c[0] as i32 + c[1] as i32 + c[2] as i32
    }).collect();
    let (lo, hi) = (lums.iter().min().unwrap(), lums.iter().max().unwrap());
    assert!(hi - lo > 150, "bold pavilion contrast {lums:?}");
}

#[test]
fn box3_straps_follow_the_vault() {
    let spec = |lid: &str| json!({"type":"box3","w":150,"h":100,"depth":64,"lid":lid,"lid_h":50,"part":"bands","bands":[-0.3,0.3],"band_w":20});
    let dome = bounds_of(spec("dome"));
    let flat = bounds_of(spec("none"));
    // over a dome the straps climb past the front edge, almost to the crest
    assert!(dome[1] < flat[1] - 25.0, "dome {dome:?} none {flat:?}");
    let body = bounds_of(json!({"type":"box3","w":150,"h":100,"depth":64,"lid":"dome","lid_h":50}));
    assert!(dome[1] >= body[1] - 0.5 && dome[2] <= body[2] + 2.5, "straps stay on the chest: {dome:?} {body:?}");
    // the straps lean back with the depth as they rise (curving over the lid)
    let prims = geom::build(&shape_of(spec("dome")), 0);
    let top_x = prims.iter().flat_map(|p| p.contours.iter().flatten()).filter(|q| q[0] < 0.0).min_by(|a, b| a[1].partial_cmp(&b[1]).unwrap()).unwrap()[0];
    assert!(top_x > -45.0 + 10.0, "left strap top shifts right: {top_x}");
    // and they are shaded lighter toward the crest
    let shades: Vec<f32> = prims.iter().map(|p| p.shade).collect();
    assert!(shades.iter().cloned().fold(f32::MIN, f32::max) > shades[0] + 0.3, "{shades:?}");
}

#[test]
fn open_cylinder_is_a_cup() {
    let solid = geom::build(&shape_of(json!({"type":"cylinder","rx":40,"ry":12,"h":20,"taper":0.5})), 0);
    let cup = geom::build(&shape_of(json!({"type":"cylinder","rx":40,"ry":12,"h":20,"taper":0.5,"open":true})), 0);
    // the back of the rim is open (whatever sits in the cup shows there); the front rim is solid
    let back = [0.0, -10.0 - 6.0];
    assert!(geom::hit(&solid, back, 0.0) && !geom::hit(&cup, back, 0.0));
    assert!(geom::hit(&cup, [0.0, -10.0 + 12.0 + 2.0], 0.0));
    assert_eq!(geom::bounds(&cup).unwrap()[3], geom::bounds(&solid).unwrap()[3]);
}

#[test]
fn relief_lights_the_bevel_and_casts_away_from_the_light() {
    let mut p = Project::new("t");
    let (sid, _) = one_rect(&mut p, json!([{"type":"relief","size":6,"width":3}]));
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    let lum = |c: [u8; 4]| c[0] as u32 + c[1] as u32 + c[2] as u32;
    // rect spans 22..42; light from the upper left (120°)
    let (lit, far) = (rgba_at(&pm, 23, 32), rgba_at(&pm, 40, 32));
    assert!(lum(lit) > lum(far) + 80, "lit bevel {lit:?} vs far bevel {far:?}");
    let (wall, open) = (rgba_at(&pm, 43, 34), rgba_at(&pm, 20, 30));
    assert!(wall[3] > 150 && lum(wall) < 250, "dark side wall to the lower right: {wall:?}");
    assert!(open[3] < 40, "nothing cast toward the light: {open:?}");
    // the sprite light turns the whole relief around
    p.patch(&sid, &json!({"light": {"angle": 300}})).unwrap();
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert!(rgba_at(&pm, 20, 30)[3] > 150 && rgba_at(&pm, 43, 34)[3] < 40, "relit: wall moves to the upper left");
    assert!(lum(rgba_at(&pm, 40, 32)) > lum(rgba_at(&pm, 23, 32)) + 80);
}

#[test]
fn beads_ring_and_coin_reeding() {
    let prims = geom::build(&shape_of(json!({"type":"beads","radius":50,"size":6,"count":24})), 0);
    assert_eq!(prims[0].contours.len(), 24);
    let b = geom::bounds(&prims).unwrap();
    assert!((b[2] - 53.0).abs() < 0.6 && (b[0] + 53.0).abs() < 0.6, "{b:?}");
    assert!(!geom::hit(&prims, [0.0, 0.0], 0.0) && geom::hit(&prims, [50.0, 0.0], 0.0));
    let arc = geom::build(&shape_of(json!({"type":"beads","radius":50,"size":6,"count":5,"sweep":90})), 0);
    assert!(geom::hit(&arc, [50.0, 0.0], 0.0) && geom::hit(&arc, [0.0, 50.0], 0.0), "ends land on the sweep");
    // reeding: dark grooves plus light catch lines
    let cyl = geom::build(&shape_of(json!({"type":"cylinder","rx":60,"ry":20,"h":20,"ridges":30})), 0);
    let lines: Vec<&geom::Prim> = cyl.iter().filter(|p| p.line_width.is_some()).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().any(|p| p.shade < -0.5) && lines.iter().any(|p| p.color.is_some()));
}

// ---------------------------------------------------------------- brush stabilizer / dynamics

fn wobbly_line() -> Vec<[f32; 3]> {
    // a horizontal hand-drawn line with +-3 px tremor
    (0..120).map(|i| [i as f32, 50.0 + if i % 2 == 0 { 3.0 } else { -3.0 }, 0.8]).collect()
}

fn roughness(pts: &[[f32; 3]]) -> f32 {
    pts.windows(3).map(|w| (w[0][1] - 2.0 * w[1][1] + w[2][1]).abs()).sum::<f32>() / pts.len().max(1) as f32
}

#[test]
fn stabilizer_removes_tremor_and_ends_at_the_pen() {
    let raw = wobbly_line();
    let out = osl_core::paint::stabilize_stroke(&raw, 0.6, 12.0);
    assert!(out.len() >= 10, "stroke kept: {}", out.len());
    assert!(roughness(&out) < roughness(&raw) * 0.2, "tremor {} -> {}", roughness(&raw), roughness(&out));
    let (end, last) = (raw.last().unwrap(), out.last().unwrap());
    assert!((end[0] - last[0]).abs() < 1e-3 && (end[1] - last[1]).abs() < 1e-3, "ends at the pen: {last:?}");
    let first = out[0];
    assert_eq!([first[0], first[1]], [raw[0][0], raw[0][1]], "starts at the pen");
}

#[test]
fn stabilizer_off_is_identity() {
    let raw = wobbly_line();
    assert_eq!(osl_core::paint::stabilize_stroke(&raw, 0.0, 12.0), raw);
}

#[test]
fn live_stabilizer_matches_batch() {
    let raw = wobbly_line();
    let mut s = osl_core::paint::Stabilizer::new(0.5, 10.0);
    let mut live: Vec<[f32; 3]> = raw.iter().filter_map(|p| s.push(*p)).collect();
    live.extend(s.finish());
    assert_eq!(live, osl_core::paint::stabilize_stroke(&raw, 0.5, 10.0));
}

#[test]
fn pressure_and_speed_response() {
    use osl_core::paint::{pressure_curve, speed_pressure};
    assert!(pressure_curve(0.3, 0.5) > 0.3 && pressure_curve(0.3, 2.0) < 0.3);
    assert_eq!(pressure_curve(1.0, 3.0), 1.0);
    assert!(speed_pressure(0.8, 3000.0, -1.0) < 0.8, "fast ink thins");
    assert!(speed_pressure(0.5, 3000.0, 1.0) > 0.5, "fast thickens when positive");
    assert_eq!(speed_pressure(0.8, 0.0, -1.0), 0.8, "slow keeps pressure");
}

// ---------------------------------------------------------------- selections, masks, clips

use osl_core::selection::{SelMask, SelOp};

#[test]
fn selection_ops_and_area() {
    let mut s = SelMask::new(100, 100, 2.0);
    assert!(s.is_empty());
    s.rect([10.0, 10.0], [50.0, 50.0], SelOp::Replace);
    assert!((s.area() - 1600.0).abs() < 20.0, "rect area {}", s.area());
    s.rect([30.0, 30.0], [70.0, 70.0], SelOp::Add);
    assert!((s.area() - (1600.0 * 2.0 - 400.0)).abs() < 40.0, "union {}", s.area());
    s.rect([30.0, 30.0], [70.0, 70.0], SelOp::Subtract);
    assert!(s.contains([15.0, 15.0]) && !s.contains([40.0, 40.0]));
    s.rect([0.0, 0.0], [20.0, 20.0], SelOp::Intersect);
    assert!(s.contains([15.0, 15.0]) && !s.contains([25.0, 15.0]));
    s.invert();
    assert!(!s.contains([15.0, 15.0]) && s.contains([90.0, 90.0]));
}

#[test]
fn ellipse_and_lasso_areas() {
    let mut s = SelMask::new(200, 200, 2.0);
    s.ellipse([20.0, 20.0], [180.0, 180.0], SelOp::Replace);
    let want = std::f32::consts::PI * 80.0 * 80.0;
    assert!((s.area() - want).abs() / want < 0.02, "ellipse {} vs {want}", s.area());
    // lasso triangle
    s.polygon(&[vec![[0.0, 0.0], [100.0, 0.0], [0.0, 100.0]]], SelOp::Replace);
    assert!((s.area() - 5000.0).abs() < 120.0, "triangle {}", s.area());
}

#[test]
fn contours_trace_rings_with_holes() {
    let mut s = SelMask::new(100, 100, 2.0);
    s.rect([10.0, 10.0], [90.0, 90.0], SelOp::Replace);
    s.rect([40.0, 40.0], [60.0, 60.0], SelOp::Subtract);
    let c = s.contours();
    assert_eq!(c.len(), 2, "outer + hole");
    // the traced region selects the same pixels back
    let mut back = SelMask::new(100, 100, 2.0);
    back.polygon(&c, SelOp::Replace);
    let diff = s.a.iter().zip(&back.a).filter(|(a, b)| (**a >= 128) != (**b >= 128)).count();
    assert!(diff < s.a.len() / 100, "round trip differs in {diff} cells");
    assert!(osl_core::selection::region_contains(&c, [20.0, 20.0]) && !osl_core::selection::region_contains(&c, [50.0, 50.0]));
}

#[test]
fn magic_wand_and_grow() {
    // left half red, right half blue
    let (w, h) = (40usize, 20usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            rgba[i..i + 4].copy_from_slice(if x < 20 { &[220, 30, 30, 255] } else { &[30, 30, 220, 255] });
        }
    }
    let mut s = SelMask::new(40, 20, 1.0);
    s.wand(&rgba, [5.0, 5.0], 0.1, true, SelOp::Replace);
    assert_eq!(s.area(), 400.0);
    s.grow(2.0);
    assert!(s.contains([21.0, 5.0]) && !s.contains([25.0, 5.0]));
    s.grow(-4.0);
    assert!(!s.contains([18.5, 5.0]) && s.contains([10.0, 10.0]));
}

#[test]
fn layer_mask_hides_and_reveals() {
    let mut p = Project::new("m");
    let sid = p.add_sprite("s", 64, 64);
    let lid = p.add_layer(&sid, "l").unwrap();
    p.add_item(&lid, "r", Shape::Rect { w: 64.0, h: 64.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#ff0000")), Transform::at(32.0, 32.0)).unwrap();
    {
        let s = p.sprite_mut(&sid).unwrap();
        s.layers[0].mask = Some(osl_core::LayerMask {
            enabled: true,
            reveal_all: true,
            edits: vec![osl_core::MaskEdit { hide: true, region: vec![vec![[0.0, 0.0], [32.0, 0.0], [32.0, 64.0], [0.0, 64.0]]], strokes: vec![], brush: None, feather: 0.0 }],
        });
    }
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(alpha_at(&pm, 10, 32), 0, "left half hidden");
    assert_eq!(alpha_at(&pm, 50, 32), 255, "right half kept");
    p.sprite_mut(&sid).unwrap().layers[0].mask.as_mut().unwrap().enabled = false;
    assert_eq!(alpha_at(&render::render_sprite(p.sprite(&sid).unwrap(), 1.0), 10, 32), 255, "disabled mask shows all");
    // old files without masks still load
    let json = p.to_json();
    assert!(Project::from_json(&json).is_ok());
}

#[test]
fn clip_path_keeps_paint_inside() {
    let mut p = Project::new("c");
    let sid = p.add_sprite("s", 64, 64);
    let lid = p.add_layer(&sid, "l").unwrap();
    let id = p.add_item(&lid, "r", Shape::Rect { w: 64.0, h: 64.0, radius: 0.0, chamfer: 0.0 }, Some(Style::filled("#00ff00")), Transform::at(32.0, 32.0)).unwrap();
    p.item_mut(&id).unwrap().clip = Some(vec![vec![[16.0, 16.0], [48.0, 16.0], [48.0, 48.0], [16.0, 48.0]]]);
    let bid = p.add_item(&lid, "b", Shape::Brush { strokes: vec![(0..64).map(|x| [x as f32, 8.0, 1.0]).collect()], brush: osl_core::paint::BrushSpec::preset("ink") }, Some(Style::filled("#0000ff")), Transform::default()).unwrap();
    p.item_mut(&bid).unwrap().clip = Some(vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]]]);
    let pm = render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
    assert_eq!(alpha_at(&pm, 32, 32), 255, "inside the clip");
    assert_eq!(alpha_at(&pm, 4, 32), 0, "rect clipped away");
    assert!(alpha_at(&pm, 8, 8) > 200, "stroke inside its clip");
    assert_eq!(alpha_at(&pm, 40, 8), 0, "stroke clipped away");
}

#[test]
fn layer_cache_matches_and_rerenders_only_changed_layers() {
    let mut p = Project::new("cache");
    let id = recipes::run(&mut p, "slot_symbol", None, &json!({})).unwrap();
    let mut cache = render::LayerCache::default();
    let s = p.sprite(&id).unwrap().clone();
    let plain = render::render_sprite(&s, 1.0);
    let first = render::render_sprite_cached(&s, 1.0, &mut cache);
    assert_eq!(plain.data(), first.data(), "cached render matches");
    let visible = s.layers.iter().filter(|l| l.visible).count();
    assert_eq!(cache.last_misses, visible);
    render::render_sprite_cached(&s, 1.0, &mut cache);
    assert_eq!(cache.last_misses, 0, "nothing changed");
    // change one layer: only it re-renders, and the result still matches a plain render
    let mut s2 = s.clone();
    let li = s2.layers.iter().position(|l| l.visible && !l.items.is_empty()).unwrap();
    s2.layers[li].opacity = 0.5;
    s2.layers[li].items[0].transform.x += 3.0;
    let cached = render::render_sprite_cached(&s2, 1.0, &mut cache);
    assert_eq!(cache.last_misses, 1);
    assert_eq!(render::render_sprite(&s2, 1.0).data(), cached.data());
    // a new scale re-renders everything
    render::render_sprite_cached(&s2, 2.0, &mut cache);
    assert_eq!(cache.last_misses, visible);
}

#[test]
fn layer_cache_resumes_when_strokes_are_added_on_top() {
    let mut p = Project::new("paint");
    let sid = p.add_sprite("s", 96, 96);
    let lid = p.add_layer(&sid, "paint").unwrap();
    let stroke = |y: f32| Shape::Brush { strokes: vec![(0..40).map(|i| [8.0 + i as f32 * 2.0, y, 1.0]).collect()], brush: osl_core::paint::BrushSpec::preset("oil") };
    p.add_item(&lid, "a", stroke(30.0), Some(Style::filled("#c03030")), Transform::default()).unwrap();
    p.add_item(&lid, "b", stroke(40.0), Some(Style::filled("#3050c0")), Transform::default()).unwrap();
    p.layer_mut(&lid).unwrap().effects.push(Effect::Outline { color: Color::BLACK, width: 2.0 });
    let mut cache = render::LayerCache::default();
    render::render_sprite_cached(p.sprite(&sid).unwrap(), 1.0, &mut cache);
    // a new stroke on top resumes from the cached pixels
    p.add_item(&lid, "c", stroke(50.0), Some(Style::filled("#30c050")), Transform::default()).unwrap();
    let s = p.sprite(&sid).unwrap().clone();
    let cached = render::render_sprite_cached(&s, 1.0, &mut cache);
    assert_eq!((cache.last_misses, cache.last_resumed), (1, 1));
    let plain = render::render_sprite(&s, 1.0);
    let worst = cached.data().iter().zip(plain.data()).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
    assert!(worst <= 2, "resumed render matches a full one (max diff {worst})");
    // a layer effect change reuses the drawn strokes too
    p.layer_mut(&lid).unwrap().effects.clear();
    let s = p.sprite(&sid).unwrap().clone();
    let cached = render::render_sprite_cached(&s, 1.0, &mut cache);
    assert_eq!(cache.last_resumed, 1);
    assert!(cached.data().iter().zip(render::render_sprite(&s, 1.0).data()).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 2));
    // editing an older stroke can't resume
    p.item_mut(&p.sprite(&sid).unwrap().layers.last().unwrap().items[0].id.clone()).unwrap().transform.x += 4.0;
    render::render_sprite_cached(p.sprite(&sid).unwrap(), 1.0, &mut cache);
    assert_eq!((cache.last_misses, cache.last_resumed), (1, 0));
}

#[test]
fn every_recipe_builds_its_own_sprite() {
    // a recipe missing from the design match silently falls through to another one
    let mut seen = std::collections::HashMap::new();
    for r in osl_core::recipes::RECIPES {
        let mut p = Project::new("r");
        let id = osl_core::recipes::run(&mut p, r.name, None, &json!({})).unwrap();
        let s = p.sprite(&id).unwrap();
        let layers: Vec<String> = s.layers.iter().map(|l| format!("{}:{}", l.name, serde_json::to_string(&l.effects).unwrap())).collect();
        if let Some(other) = seen.insert(layers, r.name) {
            panic!("recipes {other} and {} build the same sprite", r.name);
        }
    }
}

#[test]
fn stroke_preview_resumes_but_leaves_the_cache_alone() {
    let mut p = Project::new("paint");
    let sid = p.add_sprite("s", 96, 96);
    let lid = p.add_layer(&sid, "paint").unwrap();
    let stroke = |y: f32, n: usize| Shape::Brush { strokes: vec![(0..n).map(|i| [8.0 + i as f32 * 2.0, y, 1.0]).collect()], brush: osl_core::paint::BrushSpec::preset("oil") };
    p.add_item(&lid, "a", stroke(30.0, 40), Some(Style::filled("#c03030")), Transform::default()).unwrap();
    let mut cache = render::LayerCache::default();
    render::render_sprite_cached(p.sprite(&sid).unwrap(), 1.0, &mut cache);
    // frames of a stroke being drawn: each resumes from the committed layer
    for n in [10, 20, 30] {
        let mut s = p.sprite(&sid).unwrap().clone();
        let mut it = s.layers[0].items[0].clone();
        it.id = "live".into();
        it.shape = stroke(50.0, n);
        s.layers[0].items.push(it);
        let pm = render::render_sprite_preview(&s, 1.0, &mut cache, &lid);
        assert_eq!((cache.last_misses, cache.last_resumed), (1, 1));
        let plain = render::render_sprite(&s, 1.0);
        assert!(pm.data().iter().zip(plain.data()).all(|(a, b)| (*a as i32 - *b as i32).abs() <= 2));
    }
    // the committed stroke (a little longer than the last frame) still resumes
    p.add_item(&lid, "b", stroke(50.0, 34), Some(Style::filled("#c03030")), Transform::default()).unwrap();
    render::render_sprite_cached(p.sprite(&sid).unwrap(), 1.0, &mut cache);
    assert_eq!((cache.last_misses, cache.last_resumed), (1, 1));
}
