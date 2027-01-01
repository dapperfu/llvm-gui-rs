//! Policy: what Periscope asks LLDB and QEMU to do, and the state the UI shows.
//! No egui here, so the integration tests can drive it directly.

use crate::disasm;
use crate::lldb::parse::Frame;
use crate::lldb::session::{ArrayItem, Event, InspectChild, ProcessEvent, Reply, Session};
use crate::e200::{E200, E200Config};
use crate::opensda::{self, BoardConfig, FlashEvent, Probe, Server};
use crate::project::{self, Project};
use crate::qemu::{self, Qemu, QemuConfig};
use crate::settings::{self, AppConfig, Breakpoint, ProjectSettings, Target};
use std::sync::mpsc::Receiver;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const CONSOLE_LINES: usize = 5000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_RETRY: Duration = Duration::from_millis(200);
/// The P&E server loads its library and resets the core before it listens: about 6 s.
const BOARD_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NoProject,
    Loaded,
    Connecting,
    Running,
    Stopped,
    Exited,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::NoProject => "No build folder",
            State::Loaded => "Loaded",
            State::Connecting => "Connecting",
            State::Running => "Running",
            State::Stopped => "Stopped",
            State::Exited => "Exited",
        }
    }
}

#[derive(Debug, Clone)]
enum Kind {
    Quiet,
    Load,
    BpSet(PathBuf, u32),
    Connect,
    Backtrace,
    Locals,
    Watch(usize),
    Memory,
    Console,
    Inspect,
}

/// Cached result of the last hover inspect, for the source and Locals tooltips.
#[derive(Debug, Clone, Default)]
pub struct HoverValue {
    pub expr: String,
    pub ok: bool,
    pub text: String,
    pub type_name: String,
    pub value: String,
    pub kind: String,
    pub items: Vec<ArrayItem>,
    pub children: Vec<InspectChild>,
}

pub struct Debugger {
    pub config: AppConfig,
    pub state: State,
    pub project: Option<Project>,
    pub settings: ProjectSettings,
    pub status: String,
    pub frames: Vec<Frame>,
    pub selected_frame: usize,
    pub location: Option<(PathBuf, u32)>,
    pub registers: String,
    pub locals: String,
    pub watch_values: Vec<String>,
    pub memory_expr: String,
    pub memory_len: u32,
    pub memory: String,
    pub disassembly: String,
    pub console: Vec<String>,
    pub qemu_log: Vec<String>,
    pub qemu_command: String,
    /// True while LLDB is attached to a gdb stub that Periscope did not start.
    pub attached: bool,
    connect_target: String,
    bp_ids: HashMap<(PathBuf, u32), u32>,
    session: Option<Session>,
    e200: Option<E200>,
    qemu: Option<Qemu>,
    pending: HashMap<u64, Kind>,
    connect_started: Option<Instant>,
    connect_retry_at: Option<Instant>,
    /// Probes from the last refresh, for the OpenSDA dropdown.
    pub probes: Vec<Probe>,
    server: Option<Server>,
    flash_job: Option<Receiver<FlashEvent>>,
    /// Bumped on every stop so the UI can scroll to the new location once.
    pub stop_count: u64,
    /// Last hover inspect, if any.
    pub hover: Option<HoverValue>,
    /// When false, a stop still updates frames and registers but leaves locals and watches.
    /// Reference: Req: SSS-053, plans/20261231_201952_hover-variable-values.md
    pub refresh_on_stop: bool,
    inspect_id: Option<u64>,
    inspect_key: String,
}

fn push_capped(v: &mut Vec<String>, line: String) {
    v.push(line);
    if v.len() > CONSOLE_LINES {
        v.drain(..v.len() - CONSOLE_LINES);
    }
}

impl Debugger {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            state: State::NoProject,
            project: None,
            settings: ProjectSettings::default(),
            status: "Open a build folder".into(),
            frames: Vec::new(),
            selected_frame: 0,
            location: None,
            registers: String::new(),
            locals: String::new(),
            watch_values: Vec::new(),
            memory_expr: String::new(),
            memory_len: 256,
            memory: String::new(),
            disassembly: String::new(),
            console: Vec::new(),
            qemu_log: Vec::new(),
            qemu_command: String::new(),
            attached: false,
            connect_target: String::new(),
            bp_ids: HashMap::new(),
            session: None,
            e200: None,
            qemu: None,
            pending: HashMap::new(),
            connect_started: None,
            connect_retry_at: None,
            stop_count: 0,
            probes: Vec::new(),
            server: None,
            flash_job: None,
            hover: None,
            refresh_on_stop: true,
            inspect_id: None,
            inspect_key: String::new(),
        }
    }

    fn send(&mut self, cmd: &str, kind: Kind) {
        self.request(serde_json::json!({"op": "command", "cmd": cmd}), kind);
    }

    /// Purpose: Send one structured SB API request and wait for its worker result.
    /// Rationale: Request ids replace command-echo framing, so a result is complete when the worker replies.
    /// Reference: Req: IRS-002, plans/20261225_193609_board-hil-dual-servers.md
    /// Reference: Req: SSS-020, plans/20261225_193609_board-hil-dual-servers.md
    fn request(&mut self, body: serde_json::Value, kind: Kind) -> Option<u64> {
        let Some(s) = self.session.as_mut() else {
            self.status = "LLDB is not running".into();
            return None;
        };
        match s.request(body) {
            Ok(id) => {
                self.pending.insert(id, kind);
                Some(id)
            }
            Err(e) => {
                self.fail(format!("LLDB: {e}"));
                None
            }
        }
    }

    /// Purpose: Report a failure without ending the program.
    /// Reference: Req: SSS-060, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn fail(&mut self, msg: String) {
        push_capped(&mut self.console, format!("periscope: {msg}"));
        self.status = msg;
    }

    pub fn tool(&self, name: &str) -> PathBuf {
        self.config.tool(name)
    }

    pub fn elf(&self) -> Option<&Path> {
        self.project.as_ref()?.elf.as_deref()
    }

    /// Purpose: Open a build folder, restore its settings and load its ELF.
    /// Reference: Req: SSS-001, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-052, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn open_folder(&mut self, folder: &Path) {
        match project::scan(folder) {
            Ok(mut p) => {
                self.settings = ProjectSettings::load(folder);
                if let Some(saved) = self.settings.elf.as_ref().map(|e| folder.join(e)) {
                    if p.elfs.contains(&saved) {
                        p.map = project::map_for(&saved);
                        p.elf = Some(saved);
                    }
                }
                self.project = Some(p);
                self.config.last_folder = Some(folder.to_path_buf());
                let _ = self.config.save();
                self.load();
            }
            Err(e) => self.fail(format!("{}: {e}", folder.display())),
        }
    }

    pub fn select_elf(&mut self, elf: PathBuf) {
        if let Some(p) = self.project.as_mut() {
            p.map = project::map_for(&elf);
            self.settings.elf = elf.file_name().map(|n| n.to_string_lossy().to_string());
            p.elf = Some(elf);
            self.save_settings();
            self.load();
        }
    }

    pub fn save_settings(&mut self) {
        if let Some(root) = self.project.as_ref().map(|p| p.root.clone()) {
            if let Err(e) = self.settings.save(&root) {
                self.fail(format!("saving {}: {e}", settings::SETTINGS_FILE));
            }
        }
    }

    /// Purpose: Start a fresh LLDB with the ELF, path maps and saved breakpoints.
    /// Reference: Req: SSS-004, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-024, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-033, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn load(&mut self) {
        self.stop_session();
        self.session = None;
        self.pending.clear();
        self.bp_ids.clear();
        let Some(elf) = self.elf().map(Path::to_path_buf) else {
            self.state = State::NoProject;
            self.fail("no ELF file in this folder".into());
            return;
        };
        match Session::spawn(&self.config.toolchain) {
            Ok(s) => self.session = Some(s),
            Err(e) => {
                self.state = State::NoProject;
                self.fail(format!("cannot start LLDB: {e}"));
                return;
            }
        }
        self.request(serde_json::json!({"op": "create_target", "elf": elf}), Kind::Load);
        for m in self.settings.path_maps.clone() {
            self.request(serde_json::json!({"op": "source_map", "from": m.from, "to": m.to}), Kind::Quiet);
        }
        for bp in self.settings.breakpoints.clone() {
            self.send_bp_set(&bp.file, bp.line);
        }
        self.status = format!("Loading {}", elf.display());
    }

    fn send_bp_set(&mut self, file: &Path, line: u32) {
        self.request(
            serde_json::json!({"op": "breakpoint_set", "file": file, "line": line}),
            Kind::BpSet(file.to_path_buf(), line),
        );
    }

    pub fn has_breakpoint(&self, file: &Path, line: u32) -> bool {
        self.settings.breakpoints.iter().any(|b| b.file == file && b.line == line)
    }

    /// Purpose: Toggle a software breakpoint on a source line, in LLDB and in the settings.
    /// Reference: Req: SSS-032, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-030, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn toggle_breakpoint(&mut self, file: &Path, line: u32) {
        if self.has_breakpoint(file, line) {
            self.settings.breakpoints.retain(|b| !(b.file == file && b.line == line));
            if let Some(id) = self.bp_ids.remove(&(file.to_path_buf(), line)) {
                self.request(serde_json::json!({"op": "breakpoint_delete", "breakpoint": id}), Kind::Quiet);
            }
        } else {
            self.settings.breakpoints.push(Breakpoint { file: file.to_path_buf(), line });
            if self.session.is_some() {
                self.send_bp_set(file, line);
            }
        }
        self.save_settings();
    }

    /// Purpose: Start the selected board model halted and attach LLDB to its gdb stub.
    /// Reference: Req: SSS-010, plans/20261231_211712_embed-e200-rs-emulator.md
    /// Reference: Req: SSS-011, plans/20261231_211712_embed-e200-rs-emulator.md
    /// Reference: Req: SSS-013, plans/20261231_211712_embed-e200-rs-emulator.md
    pub fn run(&mut self) {
        if self.state != State::Loaded && self.state != State::Exited {
            return;
        }
        if self.settings.target == Target::Opensda {
            self.run_board();
            return;
        }
        if self.settings.target == Target::Qemu {
            self.run_qemu();
            return;
        }
        self.run_e200();
    }

    /// Purpose: Load the ELF into the linked e200-rs bench and listen for LLDB.
    /// Reference: Req: SSS-010, plans/20261231_211712_embed-e200-rs-emulator.md
    /// Reference: Req: IRS-010, plans/20261231_211712_embed-e200-rs-emulator.md
    fn run_e200(&mut self) {
        let Some(elf) = self.elf().map(Path::to_path_buf) else { return };
        let cfg = E200Config { elf, gdb_port: self.settings.gdb_port };
        match E200::spawn(&cfg) {
            Ok(sim) => {
                self.qemu_command = sim.command_line.clone();
                push_capped(&mut self.qemu_log, format!("$ {}", sim.command_line));
                self.e200 = Some(sim);
                self.connect_target = format!("127.0.0.1:{}", self.settings.gdb_port);
                self.state = State::Connecting;
                self.connect_started = Some(Instant::now());
                self.connect_retry_at = Some(Instant::now() + CONNECT_RETRY);
                self.status = "Starting e200-rs".into();
            }
            Err(e) => self.fail(format!("cannot start e200-rs: {e}")),
        }
    }

    /// Purpose: Fork QEMU halted and attach LLDB to its gdb stub.
    /// Reference: Req: SSS-011, plans/20261231_211712_embed-e200-rs-emulator.md
    fn run_qemu(&mut self) {
        let Some(elf) = self.elf().map(Path::to_path_buf) else { return };
        let cfg = QemuConfig {
            elf,
            gdb_port: self.settings.gdb_port,
            extra_args: self.settings.qemu_extra_args.clone(),
        };
        match Qemu::spawn(&self.tool(qemu::BINARY), &cfg) {
            Ok(q) => {
                self.qemu_command = q.command_line.clone();
                push_capped(&mut self.qemu_log, format!("$ {}", q.command_line));
                self.qemu = Some(q);
                self.connect_target = format!("127.0.0.1:{}", self.settings.gdb_port);
                self.state = State::Connecting;
                self.connect_started = Some(Instant::now());
                self.connect_retry_at = Some(Instant::now() + CONNECT_RETRY);
                self.status = "Starting QEMU".into();
            }
            Err(e) => self.fail(format!("cannot start QEMU: {e}")),
        }
    }

    fn board_config(&self) -> Option<BoardConfig> {
        Some(BoardConfig {
            probe: self.settings.probe.clone()?,
            device: self.settings.device.clone(),
            port: opensda::DEFAULT_PORT,
            speed_khz: self.settings.speed_khz,
            attach_only: self.settings.attach_only,
            extra_args: self.settings.server_args.clone(),
        })
    }

    /// Purpose: Read the connected probes again and choose the only one when none is chosen.
    /// Reference: Req: SSS-081, plans/20261223_231351_opensda-flash-and-probe-target.md
    pub fn refresh_probes(&mut self) {
        match opensda::list_probes(&self.tool(opensda::SERVER)) {
            Ok(p) => {
                self.probes = p;
                let chosen = self.settings.probe.as_ref().is_some_and(|c| self.probes.iter().any(|p| &p.id == c));
                if !chosen && self.probes.len() == 1 {
                    self.settings.probe = Some(self.probes[0].id.clone());
                    self.save_settings();
                }
                self.status = format!("{} OpenSDA probe(s) connected", self.probes.len());
            }
            Err(e) => self.fail(format!("cannot list probes: {e}")),
        }
    }

    /// Purpose: Start opensda-server for the chosen probe and attach LLDB to it.
    /// Reference: Req: SSS-082, plans/20261223_231351_opensda-flash-and-probe-target.md
    /// Reference: Req: IRS-014, plans/20261223_231351_opensda-flash-and-probe-target.md
    fn run_board(&mut self) {
        let Some(cfg) = self.board_config() else {
            self.fail("choose an OpenSDA probe first".into());
            return;
        };
        if self.flash_job.is_some() {
            self.fail("wait for the flash to finish".into());
            return;
        }
        match Server::spawn(&self.tool(opensda::SERVER), &cfg) {
            Ok(s) => {
                self.qemu_command = s.command_line.clone();
                push_capped(&mut self.qemu_log, format!("$ {}", s.command_line));
                self.server = Some(s);
                self.connect_target = format!("127.0.0.1:{}", cfg.port);
                self.state = State::Connecting;
                self.connect_started = Some(Instant::now());
                self.connect_retry_at = Some(Instant::now() + CONNECT_RETRY);
                self.status = format!("Starting the GDB server for {}", cfg.probe);
            }
            Err(e) => self.fail(format!("cannot start {}: {e}", opensda::SERVER)),
        }
    }

    /// Purpose: Flash needs an ELF, a chosen probe, and no session or flash using the probe.
    /// Reference: Req: SSS-085, plans/20261223_231351_opensda-flash-and-probe-target.md
    pub fn can_flash(&self) -> bool {
        matches!(self.state, State::Loaded | State::Exited)
            && self.server.is_none()
            && self.flash_job.is_none()
            && self.settings.probe.is_some()
            && self.elf().is_some()
    }

    pub fn flashing(&self) -> bool {
        self.flash_job.is_some()
    }

    /// Purpose: Convert the ELF to hex and program it through the chosen probe; the UI has confirmed the erase.
    /// Reference: Req: SSS-084, plans/20261223_231351_opensda-flash-and-probe-target.md
    pub fn flash(&mut self) {
        if !self.can_flash() {
            return;
        }
        let (Some(cfg), Some(elf)) = (self.board_config(), self.elf().map(Path::to_path_buf)) else { return };
        self.status = format!("Flashing {}", elf.display());
        self.flash_job = Some(opensda::flash(self.tool(opensda::OBJCOPY), self.tool(opensda::FLASHER), elf, cfg));
    }

    /// Purpose: Retry gdb-remote until the owned stub has opened its port.
    /// Reference: Req: IRS-011, plans/20261231_211712_embed-e200-rs-emulator.md
    fn try_connect(&mut self) {
        self.connect_retry_at = None;
        let target = self.connect_target.clone();
        self.request(serde_json::json!({"op": "connect", "target": target}), Kind::Connect);
    }

    /// Purpose: Load one ELF without making its folder the last one opened.
    /// Rationale: The program that shows Periscope as a pane chooses the ELF; the standalone program must not reopen it.
    pub fn open_elf(&mut self, elf: &Path) {
        let folder = elf.parent().unwrap_or(Path::new("."));
        match project::scan(folder) {
            Ok(mut p) => {
                self.stop_session();
                self.settings = ProjectSettings::load(folder);
                p.map = project::map_for(elf);
                p.elf = Some(elf.to_path_buf());
                self.project = Some(p);
                self.state = State::NoProject;
                self.load();
            }
            Err(e) => self.fail(format!("{}: {e}", folder.display())),
        }
    }

    /// Purpose: Attach to a gdb stub of the surrounding program, which may still be opening its port.
    /// Rationale: The target is not the user's choice, so it is not saved as the remote of the folder.
    pub fn attach_when_ready(&mut self, target: &str) {
        if self.state != State::Loaded && self.state != State::Exited {
            return;
        }
        self.attached = true;
        self.connect_target = target.to_string();
        self.connect_started = Some(Instant::now());
        self.state = State::Connecting;
        self.status = format!("Connecting to {target}");
        self.try_connect();
    }

    /// Purpose: Attach LLDB to a gdb stub that is already running, once, without retries.
    /// Rationale: The session belongs to someone else, so it is left running: QEMU halts on a gdb connect, and Periscope continues it.
    /// Reference: Req: SSS-016, plans/20261223_160500_attach-tcp-remove-can.md
    /// Reference: Req: IRS-013, plans/20261223_160500_attach-tcp-remove-can.md
    pub fn attach(&mut self, target: &str) {
        if self.state != State::Loaded && self.state != State::Exited {
            return;
        }
        let target = target.trim();
        if target.is_empty() {
            return;
        }
        if self.settings.remote != target {
            self.settings.remote = target.to_string();
            self.save_settings();
        }
        self.attached = true;
        self.connect_target = target.to_string();
        self.connect_started = None;
        self.state = State::Connecting;
        self.status = format!("Connecting to {target}");
        self.try_connect();
    }

    /// True while a target is behind LLDB: QEMU that Periscope started, or an attached session.
    fn target_live(&self) -> bool {
        self.e200.is_some() || self.qemu.is_some() || self.server.is_some() || self.attached
    }

    /// Purpose: End the target session: kill the process in LLDB and QEMU itself, or only detach from a session Periscope did not start.
    /// Reference: Req: SSS-014, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-016, plans/20261223_160500_attach-tcp-remove-can.md
    pub fn stop_session(&mut self) {
        if matches!(self.state, State::Running | State::Stopped | State::Connecting) {
            /* Rationale: Detach from the board, so the firmware keeps running and the single-session server exits on its own. */
            let op = if self.attached || self.server.is_some() { "detach" } else { "kill" };
            self.request(serde_json::json!({"op": op}), Kind::Quiet);
        }
        self.attached = false;
        if self.e200.take().is_some() {
            push_capped(&mut self.qemu_log, "e200-rs stopped".into());
        }
        if self.qemu.take().is_some() {
            push_capped(&mut self.qemu_log, "QEMU stopped".into());
        }
        if self.server.take().is_some() {
            push_capped(&mut self.qemu_log, "GDB server stopped".into());
        }
        self.connect_started = None;
        self.connect_retry_at = None;
        self.frames.clear();
        self.location = None;
        self.hover = None;
        self.inspect_id = None;
        self.inspect_key.clear();
        if self.session.is_some() && self.state != State::NoProject {
            self.state = State::Loaded;
            self.status = "Loaded".into();
        }
    }

    /// Purpose: The execution commands behind F5, Shift+F5 and F10 to F12.
    /// Reference: Req: SSS-030, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-021, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn continue_(&mut self) {
        match self.state {
            State::Stopped => {
                self.request(serde_json::json!({"op": "continue"}), Kind::Quiet);
            }
            State::Loaded | State::Exited => self.run(),
            _ => {}
        }
    }

    pub fn interrupt(&mut self) {
        if self.state == State::Running {
            self.request(serde_json::json!({"op": "interrupt"}), Kind::Quiet);
        }
    }

    fn step(&mut self, kind: &str) {
        if self.state == State::Stopped {
            self.request(serde_json::json!({"op": "step", "kind": kind}), Kind::Quiet);
        }
    }

    pub fn step_over(&mut self) {
        self.step("over");
    }

    pub fn step_into(&mut self) {
        self.step("into");
    }

    pub fn step_out(&mut self) {
        self.step("out");
    }

    pub fn step_instruction(&mut self) {
        self.step("inst");
    }

    pub fn console_command(&mut self, cmd: &str) {
        if !cmd.trim().is_empty() {
            self.send(cmd, Kind::Console);
        }
    }

    /// Purpose: Select a frame from the call stack and show its source.
    /// Reference: Req: SSS-044, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn select_frame(&mut self, index: usize) {
        if index < self.frames.len() && self.state == State::Stopped {
            self.selected_frame = index;
            self.request(serde_json::json!({"op": "select_frame", "index": index}), Kind::Quiet);
            self.request(serde_json::json!({"op": "snapshot"}), Kind::Locals);
            self.show_frame(index);
        }
    }

    /// Purpose: Read memory for the Memory tab.
    /// Reference: Req: SSS-042, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn read_memory(&mut self) {
        if self.state == State::Stopped && !self.memory_expr.trim().is_empty() {
            self.request(
                serde_json::json!({"op": "memory", "expr": self.memory_expr.trim(), "count": self.memory_len}),
                Kind::Memory,
            );
        }
    }

    pub fn add_watch(&mut self, expr: String) {
        self.settings.watches.push(expr);
        self.save_settings();
        self.refresh_watches();
    }

    pub fn remove_watch(&mut self, i: usize) {
        if i < self.settings.watches.len() {
            self.settings.watches.remove(i);
            self.save_settings();
            self.refresh_watches();
        }
    }

    /// Purpose: Evaluate the watch expressions.
    /// Reference: Req: SSS-043, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn refresh_watches(&mut self) {
        self.watch_values = vec![String::new(); self.settings.watches.len()];
        if self.state == State::Stopped {
            for (i, w) in self.settings.watches.clone().iter().enumerate() {
                self.request(serde_json::json!({"op": "evaluate", "expr": w}), Kind::Watch(i));
            }
        }
    }

    /// Purpose: Ask the worker for the value or array window under the pointer.
    /// Rationale: One in-flight inspect is enough; a new key replaces the cached tooltip when the reply arrives.
    /// Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
    /// Reference: Req: SSS-046, plans/20261231_201952_hover-variable-values.md
    /// Reference: Req: IRS-021, plans/20261231_201952_hover-variable-values.md
    pub fn inspect(&mut self, expr: &str, array: bool, index_expr: Option<&str>, span: u32) {
        if self.state != State::Stopped || expr.trim().is_empty() {
            return;
        }
        let key = format!("{expr}|{array}|{}|{span}", index_expr.unwrap_or(""));
        if self.inspect_key == key && (self.hover.as_ref().is_some_and(|h| h.expr == expr) || self.inspect_id.is_some()) {
            return;
        }
        self.inspect_key = key;
        let mut body = serde_json::json!({"op": "inspect", "expr": expr, "array": array, "span": span});
        if let Some(ix) = index_expr {
            body["index_expr"] = serde_json::json!(ix);
        }
        self.inspect_id = self.request(body, Kind::Inspect);
    }

    pub fn clear_hover(&mut self) {
        self.hover = None;
        self.inspect_key.clear();
    }

    /// Purpose: Refresh every tab after a stop.
    /// Reference: Req: SSS-023, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-041, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-043, plans/20261223_114633_periscope-egui-lldb-frontend.md
    fn refresh(&mut self) {
        self.hover = None;
        self.inspect_key.clear();
        self.request(serde_json::json!({"op": "snapshot"}), Kind::Backtrace);
        if self.refresh_on_stop {
            self.refresh_watches();
        }
        self.read_memory();
    }

    fn show_frame(&mut self, index: usize) {
        let Some(f) = self.frames.get(index).cloned() else { return };
        self.location = match (&f.file, f.line) {
            (Some(file), Some(line)) => {
                let file = settings::apply_maps(&self.settings.path_maps, file);
                Some((self.project.as_ref().and_then(|p| p.same_file(&file)).unwrap_or(file), line))
            }
            _ => None,
        };
        if let Some(elf) = self.elf().map(Path::to_path_buf) {
            let objdump = self.tool("powerpc-unknown-eabi-llvm-objdump");
            self.disassembly = disasm::disassemble(&objdump, &elf, Some(&f.function), f.pc)
                .or_else(|_| disasm::disassemble(&objdump, &elf, None, f.pc))
                .unwrap_or_else(|e| e);
        }
        self.stop_count += 1;
    }

    fn on_output(&mut self, kind: Kind, text: String, ok: bool, data: Reply) {
        let err = data.error.clone().filter(|e| !e.is_empty()).unwrap_or_else(|| {
            if ok { String::new() } else { text.clone() }
        });
        let quiet_errors = matches!(kind, Kind::Watch(_) | Kind::Memory | Kind::Inspect);
        match kind {
            Kind::Connect => {
                let limit = if self.server.is_some() { BOARD_CONNECT_TIMEOUT } else { CONNECT_TIMEOUT };
                let in_time = self.connect_started.is_some_and(|t| t.elapsed() < limit);
                if !ok && self.state == State::Connecting {
                    if in_time {
                        self.connect_retry_at = Some(Instant::now() + CONNECT_RETRY);
                    } else {
                        let msg = format!("cannot attach to {}: {err}", self.connect_target);
                        self.stop_session();
                        self.fail(msg);
                    }
                    return;
                }
                self.connect_started = None;
                self.status = format!("Attached to {}", self.connect_target);
                if self.attached {
                    self.request(serde_json::json!({"op": "continue"}), Kind::Quiet);
                }
            }
            Kind::Load => {
                if ok {
                    self.state = State::Loaded;
                    self.status = "Loaded".into();
                }
            }
            Kind::BpSet(file, line) => {
                /* Purpose: Say when a breakpoint matches no code, instead of letting the target run past it.
                 * Rationale: The usual cause is a folder whose paths differ from the debug information; a path map fixes it.
                 * Reference: Req: SSS-060, plans/20261223_114633_periscope-egui-lldb-frontend.md */
                if data.locations == Some(0) {
                    self.fail(format!(
                        "breakpoint {}:{line} matches no code; if the ELF was built in another folder, add a source path map",
                        file.display()
                    ));
                }
                if let Some(id) = data.breakpoint {
                    /* Purpose: Drop a breakpoint whose set finished after the user had already cleared it.
                     * Rationale: The set reply carries the LLDB number; without it a late reply would leave the breakpoint live.
                     * Reference: Req: SSS-032, plans/20261223_114633_periscope-egui-lldb-frontend.md */
                    if self.has_breakpoint(&file, line) {
                        self.bp_ids.insert((file, line), id);
                    } else {
                        self.request(serde_json::json!({"op": "breakpoint_delete", "breakpoint": id}), Kind::Quiet);
                    }
                }
            }
            Kind::Backtrace => {
                self.frames = data.frames.iter().map(|f| f.to_frame()).collect();
                self.selected_frame = 0;
                if let Some(r) = data.registers.clone() {
                    self.registers = r;
                }
                if self.refresh_on_stop {
                    if let Some(l) = data.locals.clone() {
                        self.locals = l;
                    }
                }
                self.show_frame(0);
            }
            Kind::Locals => {
                if let Some(l) = data.locals.clone() {
                    self.locals = l;
                } else {
                    self.locals = text;
                }
            }
            Kind::Watch(i) => {
                if let Some(v) = self.watch_values.get_mut(i) {
                    *v = text.trim().to_string();
                }
            }
            Kind::Inspect => {
                /* Purpose: Keep the hover tooltip even when evaluation fails, without changing the status bar.
                 * Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md */
                self.inspect_id = None;
                self.hover = Some(HoverValue {
                    expr: data.expr.clone().unwrap_or_default(),
                    ok,
                    text: if ok { text } else { err.clone() },
                    type_name: data.type_name.clone().unwrap_or_default(),
                    value: data.value.clone().unwrap_or_default(),
                    kind: data.kind.clone().unwrap_or_else(|| "scalar".into()),
                    items: data.items.clone(),
                    children: data.children.clone(),
                });
            }
            Kind::Memory => self.memory = text,
            Kind::Console => {
                for line in text.lines() {
                    push_capped(&mut self.console, line.to_string());
                }
            }
            Kind::Quiet => {}
        }
        if !ok && !quiet_errors && !err.is_empty() {
            self.status = err;
        }
    }

    /// Purpose: Drain LLDB and QEMU output and advance the state; called every UI frame.
    /// Reference: Req: SSS-022, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-014, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn poll(&mut self) {
        if self.connect_retry_at.is_some_and(|t| Instant::now() >= t) {
            self.try_connect();
        }
        let mut events = Vec::new();
        if let Some(s) = self.session.as_ref() {
            events.extend(s.events.try_iter());
        }
        for ev in events {
            match ev {
                Event::Line(l) => {
                    if !l.starts_with('{') {
                        push_capped(&mut self.console, l);
                    }
                }
                Event::Output { id, text, ok, data, .. } => {
                    let kind = self.pending.remove(&id).unwrap_or(Kind::Quiet);
                    self.on_output(kind, text, ok, data);
                }
                Event::Process(ProcessEvent::Resuming) => {
                    self.state = State::Running;
                    self.status = "Running".into();
                }
                Event::Process(ProcessEvent::Stopped) => {
                    if self.target_live() {
                        self.state = State::Stopped;
                        self.status = "Stopped".into();
                        self.refresh();
                    }
                }
                Event::Process(ProcessEvent::Exited(why)) => {
                    if self.target_live() {
                        self.attached = false;
                        self.state = State::Exited;
                        self.status = format!("Process {why}");
                    }
                }
                Event::Ended(why) => {
                    self.session = None;
                    self.state = State::NoProject;
                    self.fail(why);
                }
            }
        }
        let mut lines = Vec::new();
        let mut ended = None;
        if let Some(sim) = self.e200.as_mut() {
            lines.extend(sim.output.try_iter());
            ended = sim.exit_status();
        }
        for l in lines {
            push_capped(&mut self.qemu_log, l);
        }
        if let Some(st) = ended {
            self.e200 = None;
            self.fail(format!("e200-rs exited: {st}"));
            if self.session.is_some() {
                self.state = State::Loaded;
            }
        }
        let mut lines = Vec::new();
        let mut ended = None;
        if let Some(q) = self.qemu.as_mut() {
            lines.extend(q.output.try_iter());
            ended = q.exit_status();
        }
        for l in lines {
            push_capped(&mut self.qemu_log, l);
        }
        if let Some(st) = ended {
            self.qemu = None;
            self.fail(format!("QEMU exited: {st}"));
            if self.session.is_some() {
                self.state = State::Loaded;
            }
        }
        self.poll_board();
    }

    /// Purpose: Drain the GDB server and flash output into the Target tab and report how they ended.
    /// Reference: Req: SSS-082, plans/20261223_231351_opensda-flash-and-probe-target.md
    /// Reference: Req: SSS-084, plans/20261223_231351_opensda-flash-and-probe-target.md
    fn poll_board(&mut self) {
        let mut lines = Vec::new();
        let mut ended = None;
        if let Some(s) = self.server.as_mut() {
            lines.extend(s.output.try_iter());
            ended = s.exit_status();
        }
        for l in lines {
            push_capped(&mut self.qemu_log, l);
        }
        if let Some(st) = ended {
            self.server = None;
            push_capped(&mut self.qemu_log, format!("GDB server exited: {st}"));
            if matches!(self.state, State::Connecting | State::Running | State::Stopped) {
                self.fail(format!("GDB server exited: {st}"));
                if self.session.is_some() {
                    self.state = State::Loaded;
                }
            }
        }
        let mut done = None;
        if let Some(rx) = self.flash_job.as_ref() {
            for ev in rx.try_iter() {
                match ev {
                    FlashEvent::Line(l) => push_capped(&mut self.qemu_log, l),
                    FlashEvent::Done(r) => done = Some(r),
                }
            }
        }
        match done {
            Some(Ok(())) => {
                self.flash_job = None;
                self.status = "Flash succeeded; the target is running".into();
                push_capped(&mut self.qemu_log, self.status.clone());
            }
            Some(Err(e)) => {
                self.flash_job = None;
                self.fail(e);
            }
            None => {}
        }
    }

    pub fn busy(&self) -> bool {
        self.flash_job.is_some() || !self.pending.is_empty() || matches!(self.state, State::Running | State::Connecting)
    }
}

impl Drop for Debugger {
    fn drop(&mut self) {
        self.e200 = None;
        self.qemu = None;
        self.server = None;
        self.session = None;
    }
}
