//! The source view: line numbers, a breakpoint gutter, the stop line and a cursor line.

use crate::debugger::{Debugger, HoverValue, State};
use crate::hover::{hover_at, HoverHit};
use eframe::egui::{self, Color32, RichText, Sense, TextStyle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct SourceView {
    cache: HashMap<PathBuf, Vec<String>>,
    pub file: Option<PathBuf>,
    pub cursor_line: Option<u32>,
    scroll_to: Option<u32>,
    hover_key: String,
    hover_since: Option<Instant>,
    hover_hit: Option<HoverHit>,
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
        let mut line_hit: Option<HoverHit> = None;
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
                    let resp = ui.add(egui::Label::new(text).sense(Sense::click()));
                    if resp.clicked() {
                        self.cursor_line = Some(n);
                    }
                    if resp.hovered() {
                        if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                            let font = TextStyle::Monospace.resolve(ui.style());
                            let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, ' ')).max(1.0);
                            let col = ((pos.x - resp.rect.min.x) / cw).floor().max(0.0) as usize;
                            line_hit = hover_at(&lines[idx], col);
                        }
                    }
                });
            }
        });
        if let Some(n) = toggle {
            self.cursor_line = Some(n);
            dbg.toggle_breakpoint(&file, n);
        }
        self.drive_hover(ui, dbg, line_hit);
    }

    /// Purpose: After the pointer rests on a token, inspect it and show the value tooltip.
    /// Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
    /// Reference: Req: SRS-017, plans/20261231_201952_hover-variable-values.md
    fn drive_hover(&mut self, ui: &mut egui::Ui, dbg: &mut Debugger, hit: Option<HoverHit>) {
        let enabled = dbg.config.hover_enabled && dbg.state == State::Stopped;
        if !enabled {
            self.hover_key.clear();
            self.hover_since = None;
            self.hover_hit = None;
            return;
        }
        let Some(hit) = hit else {
            self.hover_key.clear();
            self.hover_since = None;
            self.hover_hit = None;
            return;
        };
        let key = match &hit {
            HoverHit::Expr(e) => format!("e:{e}"),
            HoverHit::Array { expr, index_expr } => format!("a:{expr}:{}", index_expr.as_deref().unwrap_or("")),
        };
        if self.hover_key != key {
            self.hover_key = key;
            self.hover_since = Some(Instant::now());
            self.hover_hit = Some(hit.clone());
        }
        let delay = Duration::from_millis(dbg.config.hover_delay_ms as u64);
        let ready = self.hover_since.is_some_and(|t| t.elapsed() >= delay);
        if !ready {
            ui.ctx().request_repaint_after(delay);
            return;
        }
        match &hit {
            HoverHit::Expr(e) => dbg.inspect(e, false, None, dbg.config.array_span),
            HoverHit::Array { expr, index_expr } => {
                dbg.inspect(expr, true, index_expr.as_deref(), dbg.config.array_span);
            }
        }
        let want = match &hit {
            HoverHit::Expr(e) => e.as_str(),
            HoverHit::Array { expr, .. } => expr.as_str(),
        };
        if let Some(h) = dbg.hover.clone().filter(|h| h.expr == want) {
            paint_hover_tooltip(ui.ctx(), &h);
        } else {
            ui.ctx().request_repaint();
        }
    }
}

/// Purpose: Draw the cached inspect result next to the pointer.
/// Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
/// Reference: Req: SSS-046, plans/20261231_201952_hover-variable-values.md
pub fn paint_hover_tooltip(ctx: &egui::Context, h: &HoverValue) {
    let Some(pos) = ctx.pointer_hover_pos() else { return };
    egui::Area::new(egui::Id::unique("periscope_hover_tip"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pos + egui::vec2(12.0, 16.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(480.0);
                if !h.ok {
                    ui.colored_label(Color32::from_rgb(220, 80, 70), &h.text);
                    return;
                }
                if !h.items.is_empty() {
                    ui.monospace(format!("{}  {}", h.expr, h.type_name));
                    for it in &h.items {
                        let mut t = RichText::new(format!("{}[{}] = {}", h.expr, it.index, it.value)).monospace();
                        if it.highlight {
                            t = t.background_color(Color32::from_rgba_unmultiplied(255, 200, 40, 90)).strong();
                        }
                        ui.label(t);
                    }
                    return;
                }
                ui.monospace(format!("{}  {}", h.expr, h.type_name));
                if !h.value.is_empty() {
                    ui.monospace(format!("= {}", h.value));
                } else if !h.text.is_empty() {
                    ui.monospace(&h.text);
                }
                for ch in &h.children {
                    ui.monospace(format!("  {} = {}", ch.name, ch.value));
                }
            });
        });
}
