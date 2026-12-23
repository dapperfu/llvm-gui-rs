//! The egui application: toolbar, keys, file list, source view, tabs, status bar.

mod screenshot;
mod source;
mod tabs;

use crate::debugger::{Debugger, State};
use crate::settings::{AppConfig, PathMap};
use eframe::egui::{self, Key, Modifiers, RichText};
use std::path::PathBuf;
pub use screenshot::ScreenshotPlan;
use tabs::{Tab, TabAction, TabState};

pub struct App {
    dbg: Debugger,
    source: source::SourceView,
    tab: Tab,
    tab_state: TabState,
    can_ifaces: Vec<String>,
    extra_args_text: String,
    new_map: PathMap,
    seen_stop: u64,
    file_filter: String,
    shots: Option<ScreenshotPlan>,
}

impl App {
    pub fn new(folder: Option<PathBuf>, shots: Option<ScreenshotPlan>) -> Self {
        let config = AppConfig::load();
        let folder = folder.or_else(|| config.last_folder.clone());
        let mut app = Self {
            dbg: Debugger::new(config),
            source: source::SourceView::default(),
            tab: Tab::Disassembly,
            tab_state: TabState::default(),
            can_ifaces: crate::qemu::can_interfaces(),
            extra_args_text: String::new(),
            new_map: PathMap { from: String::new(), to: String::new() },
            seen_stop: 0,
            file_filter: String::new(),
            shots,
        };
        if let Some(f) = folder.filter(|f| f.is_dir()) {
            app.open_folder(f);
        }
        app
    }

    fn open_folder(&mut self, folder: PathBuf) {
        self.dbg.open_folder(&folder);
        self.extra_args_text = self.dbg.settings.qemu_extra_args.join(" ");
        self.source = source::SourceView::default();
        let main_c = self.dbg.project.as_ref().and_then(|p| {
            p.sources.iter().find(|s| s.file_name().is_some_and(|n| n == "main.c")).cloned()
        });
        if let Some(m) = main_c {
            self.source.open(&m, None);
        }
    }

    /// Purpose: The debugger keys.
    /// Rationale: Shifted keys are consumed first so Shift+F5 never also counts as F5.
    /// Reference: Req: SSS-030, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SRS-008, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn keys(&mut self, ctx: &egui::Context) {
        let (stop, out, cont, bp, over, into, inst) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::SHIFT, Key::F5),
                i.consume_key(Modifiers::SHIFT, Key::F11),
                i.consume_key(Modifiers::NONE, Key::F5),
                i.consume_key(Modifiers::NONE, Key::F9),
                i.consume_key(Modifiers::NONE, Key::F10),
                i.consume_key(Modifiers::NONE, Key::F11),
                i.consume_key(Modifiers::NONE, Key::F12),
            )
        });
        if stop {
            self.dbg.interrupt();
        }
        if out {
            self.dbg.step_out();
        }
        if cont {
            self.dbg.continue_();
        }
        if bp {
            self.toggle_cursor_breakpoint();
        }
        if over {
            self.dbg.step_over();
        }
        if into {
            self.dbg.step_into();
        }
        if inst {
            self.dbg.step_instruction();
        }
    }

    fn toggle_cursor_breakpoint(&mut self) {
        if let (Some(f), Some(l)) = (self.source.file.clone(), self.source.cursor_line) {
            self.dbg.toggle_breakpoint(&f, l);
        }
    }

    /// Purpose: Toolbar with folder, ELF, CAN, Run and the execution buttons labelled with their keys.
    /// Reference: Req: SSS-031, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-004, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-011, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let st = self.dbg.state;
        ui.horizontal_wrapped(|ui| {
            if ui.button("📂 Open build folder…").clicked() {
                if let Some(f) = rfd::FileDialog::new().pick_folder() {
                    self.open_folder(f);
                }
            }
            if let Some(p) = self.dbg.project.clone() {
                let cur = p.elf.as_ref().and_then(|e| e.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                egui::ComboBox::from_id_salt("elf").selected_text(cur).show_ui(ui, |ui| {
                    for e in &p.elfs {
                        let name = e.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if ui.selectable_label(Some(e) == p.elf.as_ref(), name).clicked() {
                            self.dbg.select_elf(e.clone());
                        }
                    }
                });
            }
            ui.separator();
            ui.add_enabled_ui(matches!(st, State::Loaded | State::Exited), |ui| {
                ui.label("CAN");
                let cur = self.dbg.settings.can_interface.clone().unwrap_or_else(|| "none".into());
                let mut changed = false;
                egui::ComboBox::from_id_salt("can").selected_text(cur).show_ui(ui, |ui| {
                    if ui.selectable_label(self.dbg.settings.can_interface.is_none(), "none").clicked() {
                        self.dbg.settings.can_interface = None;
                        changed = true;
                    }
                    for i in &self.can_ifaces {
                        if ui.selectable_label(self.dbg.settings.can_interface.as_deref() == Some(i), i).clicked() {
                            self.dbg.settings.can_interface = Some(i.clone());
                            changed = true;
                        }
                    }
                });
                if ui.small_button("⟳").on_hover_text("Rescan CAN interfaces").clicked() {
                    self.can_ifaces = crate::qemu::can_interfaces();
                }
                if changed {
                    self.dbg.save_settings();
                }
            });
            ui.separator();
            let can_run = matches!(st, State::Loaded | State::Exited);
            if ui.add_enabled(can_run, egui::Button::new(RichText::new("▶ Run").strong())).on_hover_text("Fork QEMU halted and attach LLDB").clicked() {
                self.dbg.run();
            }
            let live = matches!(st, State::Running | State::Stopped | State::Connecting);
            if ui.add_enabled(live, egui::Button::new("■ Stop session")).clicked() {
                self.dbg.stop_session();
            }
            ui.separator();
            let stopped = st == State::Stopped;
            if ui.add_enabled(stopped || can_run, egui::Button::new("Continue F5")).clicked() {
                self.dbg.continue_();
            }
            if ui.add_enabled(st == State::Running, egui::Button::new("Stop ⇧F5")).clicked() {
                self.dbg.interrupt();
            }
            if ui.add_enabled(self.source.cursor_line.is_some(), egui::Button::new("Breakpoint F9")).clicked() {
                self.toggle_cursor_breakpoint();
            }
            if ui.add_enabled(stopped, egui::Button::new("Over F10")).clicked() {
                self.dbg.step_over();
            }
            if ui.add_enabled(stopped, egui::Button::new("Into F11")).clicked() {
                self.dbg.step_into();
            }
            if ui.add_enabled(stopped, egui::Button::new("Out ⇧F11")).clicked() {
                self.dbg.step_out();
            }
            if ui.add_enabled(stopped, egui::Button::new("Step F12")).on_hover_text("One instruction").clicked() {
                self.dbg.step_instruction();
            }
        });
    }

    /// Purpose: File list and per-folder session settings.
    /// Reference: Req: SSS-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-024, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-050, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn side_panel(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.dbg.project.clone() else {
            ui.label("No build folder open.");
            return;
        };
        ui.label(RichText::new(p.root.display().to_string()).small().weak());
        egui::CollapsingHeader::new("Session settings").default_open(false).show(ui, |ui| {
            let editable = matches!(self.dbg.state, State::Loaded | State::Exited);
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| {
                    ui.label("gdb port");
                    if ui.add(egui::DragValue::new(&mut self.dbg.settings.gdb_port).range(1024..=65535)).changed() {
                        self.dbg.save_settings();
                    }
                });
                ui.label("Extra QEMU arguments");
                if ui.text_edit_singleline(&mut self.extra_args_text).lost_focus() {
                    self.dbg.settings.qemu_extra_args = self.extra_args_text.split_whitespace().map(str::to_string).collect();
                    self.dbg.save_settings();
                }
            });
            ui.label("Source path maps (applied on next load)");
            let mut remove = None;
            for (i, m) in self.dbg.settings.path_maps.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                    ui.monospace(format!("{} → {}", m.from, m.to));
                });
            }
            if let Some(i) = remove {
                self.dbg.settings.path_maps.remove(i);
                self.dbg.save_settings();
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.new_map.from).hint_text("from").desired_width(90.0));
                ui.add(egui::TextEdit::singleline(&mut self.new_map.to).hint_text("to").desired_width(90.0));
                if ui.button("Add").clicked() && !self.new_map.from.is_empty() {
                    let m = std::mem::replace(&mut self.new_map, PathMap { from: String::new(), to: String::new() });
                    self.dbg.settings.path_maps.push(m);
                    self.dbg.save_settings();
                }
            });
        });
        ui.separator();
        ui.add(egui::TextEdit::singleline(&mut self.file_filter).hint_text("filter files"));
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let filter = self.file_filter.to_lowercase();
            for s in &p.sources {
                let rel = s.strip_prefix(&p.root).unwrap_or(s).display().to_string();
                if !filter.is_empty() && !rel.to_lowercase().contains(&filter) {
                    continue;
                }
                let sel = self.source.file.as_ref() == Some(s);
                if ui.selectable_label(sel, RichText::new(rel).monospace().small()).clicked() {
                    self.source.open(s, None);
                }
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (color, label) = match self.dbg.state {
                State::Running => (egui::Color32::from_rgb(80, 200, 120), "● Running"),
                State::Stopped => (egui::Color32::from_rgb(255, 200, 40), "● Stopped"),
                State::Connecting => (egui::Color32::LIGHT_BLUE, "● Connecting"),
                State::Loaded => (egui::Color32::LIGHT_GRAY, "● Loaded"),
                State::Exited => (egui::Color32::GRAY, "● Exited"),
                State::NoProject => (egui::Color32::DARK_GRAY, "● No build folder"),
            };
            ui.label(RichText::new(label).color(color).strong());
            if let Some((f, l)) = &self.dbg.location {
                ui.monospace(format!("{}:{l}", f.file_name().unwrap_or_default().to_string_lossy()));
            }
            ui.separator();
            ui.label(&self.dbg.status);
        });
    }

    fn follow_stop(&mut self) {
        if self.dbg.stop_count != self.seen_stop {
            self.seen_stop = self.dbg.stop_count;
            if let Some((f, l)) = self.dbg.location.clone() {
                self.source.open(&f, Some(l));
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.dbg.poll();
        self.follow_stop();
        self.keys(ctx);
        if let Some(plan) = self.shots.as_mut() {
            if let Some(tab) = plan.step(ctx, &mut self.dbg, &mut self.source) {
                self.tab = tab;
            }
        }

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.add_space(2.0);
            self.toolbar(ui);
            ui.add_space(2.0);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        egui::SidePanel::left("files").default_width(260.0).resizable(true).show(ctx, |ui| self.side_panel(ui));
        egui::TopBottomPanel::bottom("tabs").resizable(true).default_height(300.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                for t in tabs::ALL {
                    ui.selectable_value(&mut self.tab, t, t.title());
                }
            });
            ui.separator();
            if let TabAction::OpenSource(f, l) = tabs::ui(self.tab, ui, &mut self.dbg, &mut self.tab_state) {
                self.source.open(&f, Some(l));
            }
        });
        egui::CentralPanel::default().show(ctx, |ui| self.source.ui(ui, &mut self.dbg));

        if self.dbg.busy() || self.shots.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
