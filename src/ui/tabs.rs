//! The inspection tabs under the source view.

use crate::debugger::{Debugger, State};
use crate::disasm;
use eframe::egui::{self, Color32, RichText};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Disassembly,
    Registers,
    Memory,
    Locals,
    CallStack,
    Breakpoints,
    Console,
    Qemu,
    Map,
}

pub const ALL: [Tab; 9] = [
    Tab::Disassembly,
    Tab::Registers,
    Tab::Memory,
    Tab::Locals,
    Tab::CallStack,
    Tab::Breakpoints,
    Tab::Console,
    Tab::Qemu,
    Tab::Map,
];

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Tab::Disassembly => "Disassembly",
            Tab::Registers => "Registers",
            Tab::Memory => "Memory",
            Tab::Locals => "Locals / Watch",
            Tab::CallStack => "Call Stack",
            Tab::Breakpoints => "Breakpoints",
            Tab::Console => "LLDB Console",
            Tab::Qemu => "Target",
            Tab::Map => "Map",
        }
    }

    pub fn from_name(s: &str) -> Option<Tab> {
        ALL.into_iter().find(|t| format!("{t:?}").eq_ignore_ascii_case(s))
    }
}

#[derive(Default)]
pub struct TabState {
    pub console_input: String,
    pub watch_input: String,
    map_text: Option<(std::path::PathBuf, String)>,
}

/// What the tabs ask the app to do with the source view.
pub enum TabAction {
    None,
    OpenSource(std::path::PathBuf, u32),
}

fn mono_text(ui: &mut egui::Ui, id: &str, text: &str, stick_bottom: bool) {
    egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink(false)
        .stick_to_bottom(stick_bottom)
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).monospace()).extend());
        });
}

/// Purpose: Draw the selected inspection tab.
/// Reference: Req: SSS-040, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-041, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-042, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-043, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-044, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-045, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-002, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn ui(tab: Tab, ui: &mut egui::Ui, dbg: &mut Debugger, st: &mut TabState) -> TabAction {
    let mut action = TabAction::None;
    match tab {
        Tab::Disassembly => {
            let pc = dbg.frames.get(dbg.selected_frame).map(|f| f.pc);
            egui::ScrollArea::both().id_salt("disasm").auto_shrink(false).show(ui, |ui| {
                let marker = pc.map(disasm::pc_marker);
                for line in dbg.disassembly.lines() {
                    let is_pc = marker.as_ref().is_some_and(|m| line.trim_start().starts_with(m.as_str()));
                    let mut t = RichText::new(line).monospace();
                    if line.starts_with(';') {
                        t = t.color(Color32::from_rgb(110, 160, 110));
                    }
                    if is_pc {
                        t = t.background_color(Color32::from_rgba_unmultiplied(255, 200, 40, 70));
                        let r = ui.add(egui::Label::new(t).extend());
                        if dbg.stop_count != ui.data(|d| d.get_temp::<u64>(egui::Id::new("disasm_seen")).unwrap_or(0)) {
                            r.scroll_to_me(Some(egui::Align::Center));
                            let c = dbg.stop_count;
                            ui.data_mut(|d| d.insert_temp(egui::Id::new("disasm_seen"), c));
                        }
                    } else {
                        ui.add(egui::Label::new(t).extend());
                    }
                }
            });
        }
        Tab::Registers => mono_text(ui, "regs", &dbg.registers, false),
        Tab::Memory => {
            ui.horizontal(|ui| {
                ui.label("Address or expression");
                let r = ui.add(egui::TextEdit::singleline(&mut dbg.memory_expr).desired_width(220.0).font(egui::TextStyle::Monospace));
                ui.label("Bytes");
                ui.add(egui::DragValue::new(&mut dbg.memory_len).range(16..=4096));
                let go = ui.add_enabled(dbg.state == State::Stopped, egui::Button::new("Read")).clicked();
                if go || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    dbg.read_memory();
                }
            });
            ui.separator();
            mono_text(ui, "mem", &dbg.memory, false);
        }
        Tab::Locals => {
            ui.columns(2, |cols| {
                cols[0].heading("Locals");
                mono_text(&mut cols[0], "locals", &dbg.locals, false);
                cols[1].heading("Watch");
                let mut remove = None;
                for (i, w) in dbg.settings.watches.iter().enumerate() {
                    cols[1].horizontal(|ui| {
                        if ui.small_button("x").clicked() {
                            remove = Some(i);
                        }
                        let v = dbg.watch_values.get(i).cloned().unwrap_or_default();
                        ui.monospace(format!("{w}  →  {v}"));
                    });
                }
                if let Some(i) = remove {
                    dbg.remove_watch(i);
                }
                cols[1].horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut st.watch_input).hint_text("expression").font(egui::TextStyle::Monospace));
                    let add = ui.button("Add").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    if add && !st.watch_input.trim().is_empty() {
                        dbg.add_watch(std::mem::take(&mut st.watch_input).trim().to_string());
                    }
                });
            });
        }
        Tab::CallStack => {
            egui::ScrollArea::both().id_salt("stack").auto_shrink(false).show(ui, |ui| {
                let mut pick = None;
                for (i, f) in dbg.frames.iter().enumerate() {
                    let loc = match (&f.file, f.line) {
                        (Some(file), Some(l)) => format!("{file}:{l}"),
                        _ => String::new(),
                    };
                    let text = format!("#{:<2} 0x{:08x}  {:<32} {loc}", f.index, f.pc, f.function);
                    if ui.selectable_label(i == dbg.selected_frame, RichText::new(text).monospace()).clicked() {
                        pick = Some(i);
                    }
                }
                if let Some(i) = pick {
                    dbg.select_frame(i);
                    if let Some((file, line)) = dbg.location.clone() {
                        action = TabAction::OpenSource(file, line);
                    }
                }
            });
        }
        Tab::Breakpoints => {
            let mut remove = None;
            egui::ScrollArea::both().id_salt("bps").auto_shrink(false).show(ui, |ui| {
                if dbg.settings.breakpoints.is_empty() {
                    ui.label("No breakpoints. Click the gutter of a source line, or press F9.");
                }
                for bp in &dbg.settings.breakpoints {
                    ui.horizontal(|ui| {
                        if ui.small_button("x").clicked() {
                            remove = Some((bp.file.clone(), bp.line));
                        }
                        if ui.link(RichText::new(format!("{}:{}", bp.file.display(), bp.line)).monospace()).clicked() {
                            action = TabAction::OpenSource(bp.file.clone(), bp.line);
                        }
                    });
                }
            });
            if let Some((f, l)) = remove {
                dbg.toggle_breakpoint(&f, l);
            }
        }
        Tab::Console => {
            egui::TopBottomPanel::bottom("console_input").show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.monospace("(lldb)");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut st.console_input)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let cmd = std::mem::take(&mut st.console_input);
                        dbg.console_command(&cmd);
                        r.request_focus();
                    }
                });
            });
            mono_text(ui, "console", &dbg.console.join("\n"), true);
        }
        Tab::Qemu => {
            ui.monospace(&dbg.qemu_command);
            ui.separator();
            mono_text(ui, "qemu", &dbg.qemu_log.join("\n"), true);
        }
        Tab::Map => {
            let map = dbg.project.as_ref().and_then(|p| p.map.clone());
            match map {
                Some(path) => {
                    if st.map_text.as_ref().is_none_or(|(p, _)| *p != path) {
                        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| e.to_string());
                        st.map_text = Some((path.clone(), text));
                    }
                    let text = &st.map_text.as_ref().unwrap().1;
                    mono_text(ui, "map", text, false);
                }
                None => {
                    ui.label("No .map file next to the ELF.");
                }
            }
        }
    }
    action
}
