//! The egui application: toolbar, keys, file list, source view, tabs, status bar.

mod screenshot;
mod source;
mod tabs;

use crate::debugger::{Debugger, State};
use crate::settings::{AppConfig, PathMap, Target, Theme};
use eframe::egui::{self, Key, Modifiers, RichText};
use std::path::{Path, PathBuf};
pub use screenshot::ScreenshotPlan;
use tabs::{Tab, TabAction, TabState};

pub struct App {
    dbg: Debugger,
    source: source::SourceView,
    tab: Tab,
    tab_state: TabState,
    connect_dialog: Option<String>,
    confirm_flash: bool,
    extra_args_text: String,
    server_args_text: String,
    new_map: PathMap,
    seen_stop: u64,
    file_filter: String,
    shots: Option<ScreenshotPlan>,
    embedded: Option<Embedded>,
    settings_open: bool,
    toolchain_edit: String,
}

/// Periscope as a pane of the program that runs the target.
struct Embedded {
    /// HOST:PORT of that program's gdb stub.
    target: String,
    /// Attach as soon as the ELF is loaded.
    attach: bool,
}

impl App {
    /// Purpose: Periscope as a pane, for an ELF whose target the surrounding program runs.
    /// Constraints: Draw it with `show`; call `poll` in frames that do not draw it.
    pub fn embedded(elf: &Path, target: &str) -> Self {
        let mut app = Self::empty(AppConfig::load(), None);
        app.restart(elf, target);
        app
    }

    /// Purpose: Load the ELF afresh and attach to its new run.
    pub fn restart(&mut self, elf: &Path, target: &str) {
        let same = self.dbg.elf() == Some(elf);
        self.dbg.open_elf(elf);
        self.embedded = Some(Embedded { target: target.into(), attach: true });
        if !same {
            self.show_main();
        }
    }

    /// Whether Periscope is about to attach. A target held at reset until then
    /// stops at breakpoints in its start-up code too.
    pub fn attaching(&self) -> bool {
        self.dbg.state == State::Connecting || self.embedded.as_ref().is_some_and(|e| e.attach)
    }

    /// The session behind the screens.
    pub fn debugger(&mut self) -> &mut Debugger {
        &mut self.dbg
    }

    /// Takes what LLDB has reported.
    pub fn poll(&mut self) {
        self.dbg.poll();
        self.follow_stop();
        if !self.dbg.busy() {
            if let Some(e) = self.embedded.as_mut().filter(|e| e.attach) {
                e.attach = false;
                self.dbg.attach_when_ready(&e.target);
            }
        }
    }

    /// F5: continue, or start or attach when there is no session.
    fn go(&mut self) {
        match &mut self.embedded {
            Some(e) if self.dbg.state != State::Stopped => {
                e.attach = matches!(self.dbg.state, State::Loaded | State::Exited);
            }
            _ => self.dbg.continue_(),
        }
    }

    /// Purpose: Open Periscope, optionally attaching to HOST:PORT without the Connect dialog.
    /// Rationale: Pytest starts the gdb stub; the GUI must attach from the command line.
    /// Reference: Req: SRS107, plans/20261224_225301_sil-tools-pytest-suite-gaps.md
    pub fn new(folder: Option<PathBuf>, shots: Option<ScreenshotPlan>, connect: Option<String>) -> Self {
        let config = AppConfig::load();
        let folder = folder.or_else(|| config.last_folder.clone());
        let mut app = Self::empty(config, shots);
        if let Some(f) = folder.filter(|f| f.is_dir()) {
            app.open_folder(f);
        }
        if app.shots.is_none() {
            if let Some(target) = connect {
                app.dbg.attach(&target);
            }
        }
        app
    }

    fn empty(config: AppConfig, shots: Option<ScreenshotPlan>) -> Self {
        let toolchain_edit = config.toolchain.display().to_string();
        Self {
            dbg: Debugger::new(config),
            source: source::SourceView::default(),
            tab: Tab::Disassembly,
            tab_state: TabState::default(),
            connect_dialog: None,
            confirm_flash: false,
            extra_args_text: String::new(),
            server_args_text: String::new(),
            new_map: PathMap { from: String::new(), to: String::new() },
            seen_stop: 0,
            file_filter: String::new(),
            shots,
            embedded: None,
            settings_open: false,
            toolchain_edit,
        }
    }

    fn open_folder(&mut self, folder: PathBuf) {
        self.dbg.open_folder(&folder);
        self.extra_args_text = self.dbg.settings.qemu_extra_args.join(" ");
        self.server_args_text = self.dbg.settings.server_args.join(" ");
        if self.dbg.settings.target == Target::Opensda {
            self.dbg.refresh_probes();
        }
        self.show_main();
    }

    fn show_main(&mut self) {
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
            self.go();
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
        let settings = ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Comma) || i.consume_key(Modifiers::CTRL, Key::Comma)
        });
        if settings {
            self.settings_open = true;
            self.toolchain_edit = self.dbg.config.toolchain.display().to_string();
        }
    }

    fn toggle_cursor_breakpoint(&mut self) {
        if let (Some(f), Some(l)) = (self.source.file.clone(), self.source.cursor_line) {
            self.dbg.toggle_breakpoint(&f, l);
        }
    }

    /// Purpose: Toolbar with folder, ELF, Run and the execution buttons labelled with their keys.
    /// Reference: Req: SSS-031, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-004, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let st = self.dbg.state;
        ui.horizontal_wrapped(|ui| {
            // A button that does not fit goes to the next row in one piece.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let can_run = matches!(st, State::Loaded | State::Exited);
            if self.embedded.is_none() {
                self.session_controls(ui, can_run);
                ui.separator();
            } else if can_run {
                if ui.button("🔗 Attach").on_hover_text("Attach LLDB to the simulation").clicked() {
                    self.go();
                }
            } else if ui
                .add_enabled(matches!(st, State::Running | State::Stopped), egui::Button::new("⏏ Detach"))
                .on_hover_text("The simulation goes on without the debugger")
                .clicked()
            {
                self.dbg.stop_session();
            }
            let stopped = st == State::Stopped;
            if ui.add_enabled(stopped || can_run, egui::Button::new("Continue F5")).clicked() {
                self.go();
            }
            if ui.add_enabled(st == State::Running, egui::Button::new("Stop Shift+F5")).clicked() {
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
            if ui.add_enabled(stopped, egui::Button::new("Out Shift+F11")).clicked() {
                self.dbg.step_out();
            }
            if ui.add_enabled(stopped, egui::Button::new("Step F12")).on_hover_text("One instruction").clicked() {
                self.dbg.step_instruction();
            }
        });
    }

    /// Purpose: Folder, ELF, target and session buttons of the standalone program.
    /// Reference: Req: SSS-004, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn session_controls(&mut self, ui: &mut egui::Ui, can_run: bool) {
        let st = self.dbg.state;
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
        self.target_controls(ui, can_run);
        ui.separator();
        let hover = match self.dbg.settings.target {
            Target::E200 => "Start the in-process e200-rs board halted and attach LLDB",
            Target::Qemu => "Fork QEMU halted and attach LLDB",
            Target::Opensda => "Start the OpenSDA GDB server and attach LLDB",
        };
        if ui.add_enabled(can_run, egui::Button::new(RichText::new("▶ Run").strong())).on_hover_text(hover).clicked() {
            self.dbg.run();
        }
        let live = matches!(st, State::Running | State::Stopped | State::Connecting);
        let stop_label = if self.dbg.attached { "■ Disconnect" } else { "■ Stop session" };
        if ui.add_enabled(live, egui::Button::new(stop_label)).clicked() {
            self.dbg.stop_session();
        }
    }

    /// Purpose: Target switch, and in OpenSDA mode the probe dropdown, its refresh button and Flash.
    /// Reference: Req: SSS-080, plans/20261223_231351_opensda-flash-and-probe-target.md
    /// Reference: Req: SSS-081, plans/20261223_231351_opensda-flash-and-probe-target.md
    /// Reference: Req: SSS-085, plans/20261223_231351_opensda-flash-and-probe-target.md
    fn target_controls(&mut self, ui: &mut egui::Ui, idle: bool) {
        ui.add_enabled_ui(idle, |ui| {
            let before = self.dbg.settings.target;
            egui::ComboBox::from_id_salt("target")
                .selected_text(match before {
                    Target::E200 => "e200-rs",
                    Target::Qemu => "QEMU",
                    Target::Opensda => "OpenSDA",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.dbg.settings.target, Target::E200, "e200-rs");
                    ui.selectable_value(&mut self.dbg.settings.target, Target::Qemu, "QEMU");
                    ui.selectable_value(&mut self.dbg.settings.target, Target::Opensda, "OpenSDA");
                });
            if self.dbg.settings.target != before {
                self.dbg.save_settings();
                if self.dbg.settings.target == Target::Opensda {
                    self.dbg.refresh_probes();
                }
            }
        });
        if self.dbg.settings.target != Target::Opensda {
            return;
        }
        let chosen = self.dbg.settings.probe.clone();
        let text = match &chosen {
            Some(id) => self.dbg.probes.iter().find(|p| &p.id == id).map(|p| p.label.clone()).unwrap_or(format!("{id} (not connected)")),
            None if self.dbg.probes.is_empty() => "No probe connected".into(),
            None => "Choose a probe".into(),
        };
        ui.add_enabled_ui(idle, |ui| {
            egui::ComboBox::from_id_salt("probe").selected_text(text).width(200.0).show_ui(ui, |ui| {
                for p in self.dbg.probes.clone() {
                    if ui.selectable_label(chosen.as_ref() == Some(&p.id), &p.label).clicked() {
                        self.dbg.settings.probe = Some(p.id);
                        self.dbg.save_settings();
                    }
                }
            });
            if ui.button("⟳").on_hover_text("Refresh the connected probes").clicked() {
                self.dbg.refresh_probes();
            }
        });
        let label = if self.dbg.flashing() { "Flashing…" } else { "Flash" };
        if ui.add_enabled(self.dbg.can_flash(), egui::Button::new(label)).on_hover_text("Erase the flash and program the selected ELF").clicked() {
            self.confirm_flash = true;
        }
    }

    /// Purpose: Confirm the whole-module erase before every flash.
    /// Reference: Req: SSS-084, plans/20261223_231351_opensda-flash-and-probe-target.md
    fn flash_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_flash {
            return;
        }
        let elf = self.dbg.elf().and_then(|e| e.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let probe = self.dbg.settings.probe.clone().unwrap_or_default();
        let mut open = true;
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Flash the board").collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
            ui.label(format!("Erase the whole flash module of the {} on probe {probe} and program {elf}?", self.dbg.settings.device));
            ui.label("Everything in flash is lost. The target is reset and left running.");
            ui.horizontal(|ui| {
                go = ui.button("Erase and flash").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if go {
            self.dbg.flash();
        }
        if go || cancel || !open {
            self.confirm_flash = false;
        }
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
            if self.embedded.is_none() { ui.add_enabled_ui(editable, |ui| {
                ui.horizontal(|ui| {
                    ui.label("gdb port");
                    if ui.add(egui::DragValue::new(&mut self.dbg.settings.gdb_port).range(1024..=65535)).changed() {
                        self.dbg.save_settings();
                    }
                });
                if self.dbg.settings.target == Target::Qemu {
                    ui.label("Extra QEMU arguments");
                    if ui.text_edit_singleline(&mut self.extra_args_text).lost_focus() {
                        self.dbg.settings.qemu_extra_args = self.extra_args_text.split_whitespace().map(str::to_string).collect();
                        self.dbg.save_settings();
                    }
                }
                /* Purpose: OpenSDA device, speed, server arguments and attach-only, saved per folder.
                 * Reference: Req: SSS-050, plans/20261223_231351_opensda-flash-and-probe-target.md
                 * Reference: Req: SSS-083, plans/20261225_193609_board-hil-dual-servers.md */
                ui.separator();
                ui.label("OpenSDA");
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.label("Device");
                    changed |= ui.text_edit_singleline(&mut self.dbg.settings.device).lost_focus();
                });
                ui.horizontal(|ui| {
                    ui.label("Speed kHz");
                    changed |= ui.add(egui::DragValue::new(&mut self.dbg.settings.speed_khz).range(100..=30000)).changed();
                });
                ui.label("Extra server arguments");
                if ui.text_edit_singleline(&mut self.server_args_text).lost_focus() {
                    self.dbg.settings.server_args = self.server_args_text.split_whitespace().map(str::to_string).collect();
                    changed = true;
                }
                changed |= ui.checkbox(&mut self.dbg.settings.attach_only, "Attach only (-attachonly)").changed();
                if changed {
                    self.dbg.save_settings();
                }
            }); }
            ui.label("Source path maps (applied on next load)");
            let mut remove = None;
            for (i, m) in self.dbg.settings.path_maps.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("x").clicked() {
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

    /// Purpose: The menu bar: Session > Connect…, Disconnect and Launch.
    /// Reference: Req: SSS-015, plans/20261231_211712_embed-e200-rs-emulator.md
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let st = self.dbg.state;
        let idle = matches!(st, State::Loaded | State::Exited);
        let live = matches!(st, State::Running | State::Stopped | State::Connecting);
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Session", |ui| {
                if ui.add_enabled(idle, egui::Button::new("Connect…")).on_hover_text("Attach to a running gdb stub over TCP").clicked() {
                    self.connect_dialog = Some(self.dbg.settings.remote.clone());
                }
                let label = if self.dbg.attached { "Disconnect" } else { "Stop session" };
                if ui.add_enabled(live, egui::Button::new(label)).clicked() {
                    self.dbg.stop_session();
                }
                ui.separator();
                if ui.add_enabled(idle, egui::Button::new("Launch")).on_hover_text("Start the selected target halted and attach").clicked() {
                    self.dbg.run();
                }
                ui.separator();
                if ui.button("Settings…").clicked() {
                    self.settings_open = true;
                    self.toolchain_edit = self.dbg.config.toolchain.display().to_string();
                }
            });
        });
    }

    /// Purpose: Ask for HOST:PORT and connect only on confirmation.
    /// Reference: Req: SSS-015, plans/20261223_160500_attach-tcp-remove-can.md
    fn connect_window(&mut self, ctx: &egui::Context) {
        let Some(mut target) = self.connect_dialog.take() else { return };
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new("Connect to gdb stub").collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
            ui.label("HOST:PORT");
            let r = ui.text_edit_singleline(&mut target);
            r.request_focus();
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                go = true;
            }
            ui.horizontal(|ui| {
                go |= ui.button("Connect").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if go {
            self.dbg.attach(&target);
        } else if open && !cancel {
            self.connect_dialog = Some(target);
        }
    }

    /// Purpose: Apply theme and monospace size from the user configuration.
    /// Reference: Req: SSS-053, plans/20261231_201952_hover-variable-values.md
    fn apply_look(&mut self, ctx: &egui::Context) {
        self.dbg.refresh_on_stop = self.dbg.config.refresh_on_stop;
        match self.dbg.config.theme {
            Theme::Dark => ctx.set_visuals(egui::Visuals::dark()),
            Theme::Light => ctx.set_visuals(egui::Visuals::light()),
        }
        let size = self.dbg.config.font_size.clamp(8.0, 32.0);
        ctx.all_styles_mut(|style| {
            if let Some(f) = style.text_styles.get_mut(&egui::TextStyle::Monospace) {
                f.size = size;
            }
        });
    }

    /// Purpose: Edit hover, display, toolchain and refresh options, saved in the user configuration.
    /// Reference: Req: SSS-053, plans/20261231_201952_hover-variable-values.md
    /// Reference: Req: SRS-018, plans/20261231_201952_hover-variable-values.md
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut toolchain_commit = false;
        egui::Window::new("Settings").collapsible(false).open(&mut open).show(ctx, |ui| {
            save |= ui.checkbox(&mut self.dbg.config.hover_enabled, "Mouse-over values").changed();
            ui.horizontal(|ui| {
                ui.label("Hover delay (ms)");
                save |= ui.add(egui::DragValue::new(&mut self.dbg.config.hover_delay_ms).range(0..=5000)).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Array span");
                save |= ui.add(egui::DragValue::new(&mut self.dbg.config.array_span).range(0..=32)).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Monospace font size");
                save |= ui.add(egui::DragValue::new(&mut self.dbg.config.font_size).range(8.0..=32.0).speed(0.5)).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Toolchain");
                ui.text_edit_singleline(&mut self.toolchain_edit);
                if ui.button("Apply").clicked() {
                    toolchain_commit = true;
                }
            });
            save |= ui.checkbox(&mut self.dbg.config.refresh_on_stop, "Refresh locals and watches on every stop").changed();
            ui.horizontal(|ui| {
                ui.label("Theme");
                save |= ui.radio_value(&mut self.dbg.config.theme, Theme::Dark, "Dark").changed();
                save |= ui.radio_value(&mut self.dbg.config.theme, Theme::Light, "Light").changed();
            });
        });
        if !open {
            self.settings_open = false;
        }
        if save {
            let _ = self.dbg.config.save();
        }
        if toolchain_commit {
            let path = PathBuf::from(self.toolchain_edit.trim());
            if path != self.dbg.config.toolchain {
                self.dbg.config.toolchain = path;
                let _ = self.dbg.config.save();
                if matches!(self.dbg.state, State::Loaded | State::Exited) {
                    if let Some(root) = self.dbg.project.as_ref().map(|p| p.root.clone()) {
                        self.dbg.open_folder(&root);
                    }
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (color, label) = match self.dbg.state {
                State::Running => (egui::Color32::from_rgb(80, 200, 120), "RUNNING"),
                State::Stopped => (egui::Color32::from_rgb(255, 200, 40), "STOPPED"),
                State::Connecting => (egui::Color32::LIGHT_BLUE, "CONNECTING"),
                State::Loaded => (egui::Color32::LIGHT_GRAY, "LOADED"),
                State::Exited => (egui::Color32::GRAY, "EXITED"),
                State::NoProject => (egui::Color32::DARK_GRAY, "NO BUILD FOLDER"),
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
                // A pane keeps its file when the new one is not on this computer; the disassembly shows the place.
                if self.embedded.is_none() || f.is_file() {
                    self.source.open(&f, Some(l));
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl App {
    /// Purpose: Draw Periscope into `ui`: the whole window, or a pane of another program.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.apply_look(&ctx);
        self.keys(&ctx);
        if let Some(plan) = self.shots.as_mut() {
            if let Some(tab) = plan.step(&ctx, &mut self.dbg, &mut self.source) {
                self.tab = tab;
            }
        }

        if self.embedded.is_none() {
            egui::Panel::top("periscope_menu").show(ui, |ui| self.menu_bar(ui));
        }
        egui::Panel::top("periscope_toolbar").show(ui, |ui| {
            ui.add_space(2.0);
            self.toolbar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("periscope_status").show(ui, |ui| self.status_bar(ui));
        let files = if self.embedded.is_some() { (ui.available_width() * 0.25).clamp(100.0, 200.0) } else { 220.0 };
        egui::Panel::left("periscope_files").default_size(files).resizable(true).show(ui, |ui| self.side_panel(ui));
        let height = (ui.available_height() * 0.4).min(300.0);
        egui::Panel::bottom("periscope_tabs").resizable(true).default_size(height).show(ui, |ui| {
            /* Purpose: No QEMU output exists for a session Periscope did not launch.
             * Reference: Req: SSS-017, plans/20261223_160500_attach-tcp-remove-can.md */
            let attached = self.dbg.attached || self.embedded.is_some();
            if attached && self.tab == Tab::Qemu {
                self.tab = Tab::Console;
            }
            ui.horizontal_wrapped(|ui| {
                for t in tabs::ALL.into_iter().filter(|t| !(attached && *t == Tab::Qemu)) {
                    ui.selectable_value(&mut self.tab, t, t.title());
                }
            });
            ui.separator();
            if let TabAction::OpenSource(f, l) = tabs::ui(self.tab, ui, &mut self.dbg, &mut self.tab_state) {
                self.source.open(&f, Some(l));
            }
        });
        egui::CentralPanel::default().show(ui, |ui| self.source.ui(ui, &mut self.dbg));
        self.connect_window(&ctx);
        self.flash_window(&ctx);
        self.settings_window(&ctx);

        if self.dbg.busy() || self.shots.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
