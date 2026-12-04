mod app;
mod brush_head;
mod chat;
mod connections;
mod gen_icon;
mod gpu_canvas;
mod gpu_fx;
mod gpu_scene;
mod colour;
mod inspector;
mod mcp_client;
mod navigator;
mod shortcuts;
mod splash;
mod tablet;
mod view;

use std::path::PathBuf;

const HELP: &str = "OpenSpriteLab — hand-drawn game sprites, parametric and AI-agent ready

USAGE:
  openspritelab [file.osl]                 open the editor (default: the live file shared with agents)
  openspritelab mcp [--file f.osl]         run the MCP server on stdio (for Claude, Cursor, …)
  openspritelab export <file.osl> <dir>    render every sprite to <dir>/<name>.png
  openspritelab atlas <file.osl> <out.png> pack all sprites into out.png + out.json
  openspritelab anim <file.osl> <base> <out.gif|out.png> [--scale N] [--fps N]
               [--loop loop|ping_pong|once] [--background #hex]
                                           export the frames <base>_NN as an animated GIF or APNG
                                           (no <base>: list the animations)
";

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("-h") | Some("--help") => {
            print!("{HELP}");
            return Ok(());
        }
        Some("mcp") => {
            osl_mcp::run_stdio(osl_mcp::parse_args(&args[1..]));
            return Ok(());
        }
        Some("export") | Some("atlas") | Some("anim") => {
            if let Err(e) = cli(&args) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
            return Ok(());
        }
        _ => {}
    }
    let path = args.first().map(PathBuf::from).unwrap_or_else(osl_core::live_path);
    let options = eframe::NativeOptions {
        viewport: {
            let v = eframe::egui::ViewportBuilder::default().with_inner_size([1400.0, 880.0]).with_title("OpenSpriteLab").with_app_id("openspritelab");
            match app_icon() {
                Some(icon) => v.with_icon(icon),
                None => v,
            }
        },
        ..Default::default()
    };
    eframe::run_native("OpenSpriteLab", options, Box::new(move |cc| Ok(Box::new(app::EditorApp::new(cc, Some(path))))))
}

/// The window / taskbar icon: a gem made with the editor's own premium_gem recipe, on a tile.
fn app_icon() -> Option<eframe::egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(eframe::egui::IconData { rgba: img.into_raw(), width, height })
}

fn cli(args: &[String]) -> Result<(), String> {
    if args[0] == "anim" {
        return anim_cli(&args[1..]);
    }
    let file = args.get(1).ok_or("missing <file.osl>")?;
    let out = args.get(2).ok_or("missing output")?;
    let p = osl_core::load(std::path::Path::new(file))?;
    if args[0] == "export" {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        for s in &p.sprites {
            let path = format!("{out}/{}.png", s.name);
            std::fs::write(&path, osl_core::render::render_sprite_png(s, 1.0)?).map_err(|e| e.to_string())?;
            println!("{path}");
        }
    } else {
        let out = PathBuf::from(out);
        let name = out.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let a = osl_core::atlas::pack(&p, None, &name, &Default::default())?;
        a.image.save_png(&out).map_err(|e| e.to_string())?;
        std::fs::write(out.with_extension("json"), serde_json::to_string_pretty(&a.json).unwrap()).map_err(|e| e.to_string())?;
        println!("{} ({}x{})", out.display(), a.image.width(), a.image.height());
    }
    Ok(())
}

/// `openspritelab anim <file.osl> [<base> <out.gif|.png>] [options]`
fn anim_cli(args: &[String]) -> Result<(), String> {
    use osl_core::anim;
    let mut pos = vec![];
    let mut o = anim::ExportOptions::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--scale" => o.scale = val(a)?.parse().map_err(|_| "--scale: not a number")?,
            "--fps" => o.fps = Some(val(a)?.parse().map_err(|_| "--fps: not a number")?),
            "--loop" => {
                let v = val(a)?;
                o.mode = Some(anim::LoopMode::parse(&v).ok_or(format!("--loop: unknown mode '{v}'"))?);
            }
            "--background" | "--bg" => {
                let v = val(a)?;
                o.background = Some(osl_core::Color::parse(&v).ok_or(format!("--background: bad color '{v}'"))?);
            }
            _ => pos.push(a.clone()),
        }
    }
    let file = pos.first().ok_or("missing <file.osl>")?;
    let p = osl_core::load(std::path::Path::new(file))?;
    let (Some(base), Some(out)) = (pos.get(1), pos.get(2)) else {
        let all = anim::animations(&p);
        if all.is_empty() {
            return Err("no animations (sprites named <base>_01, <base>_02, …)".into());
        }
        for (b, ids) in all {
            let st = anim::settings(&p, &b);
            println!("{b}\t{} frames\t{} fps\t{}", ids.len(), st.fps, st.mode.label());
        }
        return Ok(());
    };
    let n = anim::export_file(&p, base, std::path::Path::new(out), &o)?;
    println!("{out} ({n} frames)");
    Ok(())
}
