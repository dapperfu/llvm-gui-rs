//! Periscope binary entry point.

use periscope::ui::{App, ScreenshotPlan};
use std::path::PathBuf;

const USAGE: &str = "usage: periscope [BUILD_FOLDER] [--screenshots DIR --break FILE:LINE]

  BUILD_FOLDER          build directory with the .elf, .map and sources; opened at startup
                        (default: the last folder opened). Connect to a running gdb stub
                        from Session > Connect… (default localhost:1234).
  --screenshots DIR     run to the breakpoint, save a PNG of every tab in DIR, quit
  --break FILE:LINE     breakpoint for --screenshots, FILE relative to BUILD_FOLDER";

/// Purpose: Parse the command line: an optional build folder and the docs screenshot mode.
/// Reference: Req: SSS-052, plans/20261223_114633_periscope-egui-lldb-frontend.md
fn parse_args() -> Result<(Option<PathBuf>, Option<ScreenshotPlan>), String> {
    let mut folder = None;
    let mut shots = None;
    let mut brk = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => return Err(USAGE.into()),
            "--screenshots" => shots = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            "--break" => {
                let v = args.next().ok_or(USAGE)?;
                let (f, l) = v.rsplit_once(':').ok_or("--break needs FILE:LINE")?;
                brk = Some((f.to_string(), l.parse::<u32>().map_err(|e| format!("--break line: {e}"))?));
            }
            _ if a.starts_with('-') => return Err(format!("unknown option {a}\n{USAGE}")),
            _ => folder = Some(PathBuf::from(a)),
        }
    }
    let plan = match (shots, brk) {
        (Some(dir), Some(b)) => {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            Some(ScreenshotPlan::new(dir, b))
        }
        (None, None) => None,
        _ => return Err("--screenshots and --break go together".into()),
    };
    Ok((folder, plan))
}

fn main() -> eframe::Result {
    let (folder, shots) = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Periscope")
            .with_app_id("periscope")
            .with_inner_size([1400.0, 900.0]),
        persist_window: shots.is_none(),
        ..Default::default()
    };
    eframe::run_native("Periscope", options, Box::new(move |_cc| Ok(Box::new(App::new(folder, shots)))))
}
