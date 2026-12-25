//! Scripted screenshots for the documentation: open a folder, run to a
//! breakpoint, capture every tab, quit.

use super::source::SourceView;
use super::tabs::{self, Tab};
use crate::debugger::{Debugger, State};
use eframe::egui;
use std::path::{Path, PathBuf};

enum Phase {
    WaitLoaded,
    WaitAttach,
    WaitHit,
    Shoot { idx: usize, wait: u32, requested: bool },
    Done,
}

/// Purpose: Generate the docs screenshots from the real program instead of by hand.
/// Rationale: Screenshots made by the program stay current when the UI changes; rerun scripts/gen-screenshots.sh.
/// Reference: plans/20261223_114633_periscope-egui-lldb-frontend.md
pub struct ScreenshotPlan {
    dir: PathBuf,
    breakpoint: (String, u32),
    connect: Option<String>,
    phase: Phase,
}

impl ScreenshotPlan {
    pub fn new(dir: PathBuf, breakpoint: (String, u32)) -> Self {
        Self { dir, breakpoint, connect: None, phase: Phase::WaitLoaded }
    }

    /// Purpose: Take screenshots against a gdb stub that is already running.
    /// Rationale: `--connect` skips the Connect dialog and must not launch QEMU.
    /// Reference: Req: SRS107, plans/20261224_225301_sil-tools-pytest-suite-gaps.md
    pub fn with_connect(mut self, target: String) -> Self {
        self.connect = Some(target);
        self
    }

    fn shot_name(idx: usize) -> (String, Tab) {
        if idx == 0 {
            ("overview".into(), Tab::Disassembly)
        } else {
            let t = tabs::ALL[idx - 1];
            (format!("{t:?}").to_lowercase(), t)
        }
    }

    fn save(path: &Path, image: &egui::ColorImage) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), image.size[0] as u32, image.size[1] as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
        w.write_image_data(&bytes).map_err(|e| e.to_string())
    }

    /// Advance the script by one frame; returns the tab to show, if any.
    pub fn step(&mut self, ctx: &egui::Context, dbg: &mut Debugger, src: &mut SourceView) -> Option<Tab> {
        match &mut self.phase {
            Phase::WaitLoaded => {
                if dbg.state == State::Loaded && !dbg.busy() {
                    let root = dbg.project.as_ref()?.root.clone();
                    let file = root.join(&self.breakpoint.0);
                    if !dbg.has_breakpoint(&file, self.breakpoint.1) {
                        dbg.toggle_breakpoint(&file, self.breakpoint.1);
                    }
                    if dbg.settings.watches.is_empty() {
                        dbg.add_watch("xTickCount".into());
                    }
                    dbg.memory_expr = "$r1".into();
                    dbg.memory_len = 128;
                    src.open(&file, Some(self.breakpoint.1));
                    if let Some(target) = self.connect.clone() {
                        dbg.attach(&target);
                    } else {
                        dbg.run();
                    }
                    self.phase = Phase::WaitAttach;
                }
                None
            }
            Phase::WaitAttach => {
                if dbg.state == State::Stopped && !dbg.frames.is_empty() && !dbg.busy() {
                    dbg.continue_();
                    self.phase = Phase::WaitHit;
                }
                None
            }
            Phase::WaitHit => {
                let at_bp = dbg.location.as_ref().is_some_and(|(_, l)| *l == self.breakpoint.1);
                if dbg.state == State::Stopped && at_bp && !dbg.busy() {
                    dbg.console_command("thread backtrace");
                    self.phase = Phase::Shoot { idx: 0, wait: 20, requested: false };
                }
                None
            }
            Phase::Shoot { idx, wait, requested } => {
                let (name, tab) = Self::shot_name(*idx);
                if *wait > 0 {
                    *wait -= 1;
                    return Some(tab);
                }
                if !*requested {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                    *requested = true;
                    return Some(tab);
                }
                let image = ctx.input(|i| {
                    i.raw.events.iter().find_map(|e| match e {
                        egui::Event::Screenshot { image, .. } => Some(image.clone()),
                        _ => None,
                    })
                });
                if let Some(image) = image {
                    let path = self.dir.join(format!("{name}.png"));
                    if let Err(e) = Self::save(&path, &image) {
                        eprintln!("periscope: {}: {e}", path.display());
                    }
                    let next = *idx + 1;
                    if next > tabs::ALL.len() {
                        dbg.stop_session();
                        self.phase = Phase::Done;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        return Some(tab);
                    }
                    self.phase = Phase::Shoot { idx: next, wait: 10, requested: false };
                    return Some(Self::shot_name(next).1);
                }
                Some(tab)
            }
            Phase::Done => None,
        }
    }
}
