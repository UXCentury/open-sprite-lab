mod app;
mod gpu_canvas;
mod gpu_fx;
mod gpu_scene;
mod inspector;
mod navigator;
mod shortcuts;
mod view;

use std::path::PathBuf;

const HELP: &str = "OpenSpriteLab — hand-drawn game sprites, parametric and AI-agent ready

USAGE:
  openspritelab [file.osl]                 open the editor (default: the live file shared with agents)
  openspritelab mcp [--file f.osl]         run the MCP server on stdio (for Claude, Cursor, …)
  openspritelab export <file.osl> <dir>    render every sprite to <dir>/<name>.png
  openspritelab atlas <file.osl> <out.png> pack all sprites into out.png + out.json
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
        Some("export") | Some("atlas") => {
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
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1400.0, 880.0]).with_title("OpenSpriteLab"),
        ..Default::default()
    };
    eframe::run_native("OpenSpriteLab", options, Box::new(move |cc| Ok(Box::new(app::EditorApp::new(cc, Some(path))))))
}

fn cli(args: &[String]) -> Result<(), String> {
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
