//! The source view: line numbers, a breakpoint gutter, the stop line and a cursor line.

use crate::debugger::Debugger;
use eframe::egui::{self, Color32, RichText, Sense, TextStyle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct SourceView {
    cache: HashMap<PathBuf, Vec<String>>,
    pub file: Option<PathBuf>,
    pub cursor_line: Option<u32>,
    scroll_to: Option<u32>,
}

const BP_COLOR: Color32 = Color32::from_rgb(220, 50, 47);
const PC_COLOR: Color32 = Color32::from_rgb(255, 200, 40);

impl SourceView {
    pub fn open(&mut self, file: &Path, line: Option<u32>) {
        self.file = Some(file.to_path_buf());
        if let Some(l) = line {
            self.cursor_line = Some(l);
            self.scroll_to = Some(l);
        }
    }

    fn lines(&mut self, file: &Path) -> &Vec<String> {
        self.cache.entry(file.to_path_buf()).or_insert_with(|| match std::fs::read(file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).replace('\t', "    ").lines().map(str::to_string).collect(),
            Err(e) => vec![format!("cannot read {}: {e}", file.display())],
        })
    }

    /// Purpose: Show a source file with the stop line highlighted and a clickable breakpoint gutter.
    /// Rationale: show_rows draws only visible lines, so large files such as tasks.c stay fast.
    /// Reference: Req: SSS-023, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-032, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn ui(&mut self, ui: &mut egui::Ui, dbg: &mut Debugger) {
        let Some(file) = self.file.clone() else {
            ui.centered_and_justified(|ui| ui.label("Open a build folder, then pick a source file or press Run."));
            return;
        };
        ui.horizontal(|ui| {
            ui.monospace(file.display().to_string());
        });
        ui.separator();
        let lines = self.lines(&file).clone();
        let row_h = ui.text_style_height(&TextStyle::Monospace) + 2.0;
        let pc_line = dbg.location.as_ref().filter(|(f, _)| *f == file).map(|(_, l)| *l);
        let mut area = egui::ScrollArea::both().auto_shrink(false).id_salt(file.display().to_string());
        if let Some(l) = self.scroll_to.take() {
            let y = (l.saturating_sub(8)) as f32 * (row_h + ui.spacing().item_spacing.y);
            area = area.vertical_scroll_offset(y);
        }
        let digits = lines.len().to_string().len().max(3);
        let mut toggle: Option<u32> = None;
        area.show_rows(ui, row_h, lines.len(), |ui, range| {
            for idx in range {
                let n = idx as u32 + 1;
                let has_bp = dbg.has_breakpoint(&file, n);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (rect, gutter) = ui.allocate_exact_size(egui::vec2(row_h, row_h), Sense::click());
                    let marker = if pc_line == Some(n) { "▶" } else { " " };
                    /* Purpose: The gutter, stop marker and line number all toggle the breakpoint.
                     * Rationale: A click left of the source separator is how a breakpoint is set and cleared; the red circle alone is too small a target to set one.
                     * Reference: Req: SSS-032, plans/20261223_114633_periscope-egui-lldb-frontend.md */
                    let marker_resp = ui.add(egui::Label::new(RichText::new(marker).monospace().color(PC_COLOR)).sense(Sense::click()));
                    let num_resp = ui.add(
                        egui::Label::new(RichText::new(format!("{n:>digits$}")).monospace().weak()).sense(Sense::click()),
                    );
                    let bar_resp = ui.add(egui::Label::new(RichText::new("|").monospace().weak()).sense(Sense::click()));
                    let left_hovered = gutter.hovered() || marker_resp.hovered() || num_resp.hovered() || bar_resp.hovered();
                    if has_bp {
                        ui.painter().circle_filled(rect.center(), row_h * 0.32, BP_COLOR);
                    } else if left_hovered {
                        ui.painter().circle_stroke(rect.center(), row_h * 0.32, (1.0, BP_COLOR));
                    }
                    if gutter.clicked() || marker_resp.clicked() || num_resp.clicked() || bar_resp.clicked() {
                        toggle = Some(n);
                    }
                    let mut text = RichText::new(&lines[idx]).monospace();
                    if pc_line == Some(n) {
                        text = text.background_color(Color32::from_rgba_unmultiplied(255, 200, 40, 60));
                    } else if self.cursor_line == Some(n) {
                        text = text.background_color(Color32::from_rgba_unmultiplied(120, 160, 255, 40));
                    }
                    if ui.add(egui::Label::new(text).sense(Sense::click())).clicked() {
                        self.cursor_line = Some(n);
                    }
                });
            }
        });
        if let Some(n) = toggle {
            self.cursor_line = Some(n);
            dbg.toggle_breakpoint(&file, n);
        }
    }
}
