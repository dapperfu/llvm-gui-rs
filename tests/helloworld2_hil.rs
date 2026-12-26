//! Hardware-in-the-loop checks for HelloWorld2_coder on the DEVKIT-MPC5744P.
//! Skipped when the toolchain, the example, or a probe is missing.

use periscope::debugger::{Debugger, State};
use periscope::settings::{AppConfig, ProjectSettings, Target};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const BUILD: &str = "/projects/simulink_DEVKIT-MPC5744P-2/examples/HelloWorld2_coder/HelloWorld2_coder_grt_rtw/build";
const SRC: &str = "/projects/simulink_DEVKIT-MPC5744P-2/examples/HelloWorld2_coder/HelloWorld2_coder_grt_rtw/HelloWorld2_coder.c";
const OEM: &str = "/opt/S32PA/eclipse/plugins/com.pemicro.debug.gdbjtag.ppc_2.0.2.202005132054/lin/pegdbserver_power_console";

static SERIAL: Mutex<()> = Mutex::new(());

/// Purpose: Put the example folder's .periscope.toml back after a HIL run.
/// Rationale: The tests rewrite watches and breakpoints in that folder, which is outside this repository.
struct RestoreSettings {
    path: PathBuf,
    original: Option<Vec<u8>>,
}

impl RestoreSettings {
    fn capture() -> Self {
        let path = PathBuf::from(BUILD).join(".periscope.toml");
        let original = std::fs::read(&path).ok();
        Self { path, original }
    }
}

impl Drop for RestoreSettings {
    fn drop(&mut self) {
        match &self.original {
            Some(bytes) => {
                let _ = std::fs::write(&self.path, bytes);
            }
            None => {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

fn wait(d: &mut Debugger, what: &str, cond: impl Fn(&Debugger) -> bool) {
    let start = Instant::now();
    while !cond(d) {
        d.poll();
        assert!(start.elapsed() < Duration::from_secs(45), "timed out waiting for {what}; status: {}", d.status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn settle(d: &mut Debugger) {
    wait(d, "idle", |d| !d.busy());
}

/// Purpose: See that a GDB server is listening without opening a client session.
/// Rationale: P&E `-singlesession` treats the first TCP connect as the only GDB client and closes the port when that socket drops.
fn gdb_port_listening(port: u16) -> bool {
    let suffix = format!(":{port:04X}");
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|path| {
        std::fs::read_to_string(path).ok().is_some_and(|text| {
            text.lines().skip(1).any(|line| {
                let cols: Vec<&str> = line.split_whitespace().collect();
                cols.get(1).is_some_and(|local| local.ends_with(&suffix)) && cols.get(3) == Some(&"0A")
            })
        })
    })
}

fn skip_without_board() -> Option<AppConfig> {
    let cfg = AppConfig::default();
    if !cfg.tool(periscope::opensda::SERVER).exists() || !Path::new(BUILD).join("HelloWorld2_coder.elf").exists() {
        eprintln!("skipped: toolchain or HelloWorld2_coder missing");
        return None;
    }
    let probes = periscope::opensda::list_probes(&cfg.tool(periscope::opensda::SERVER)).unwrap();
    if probes.is_empty() {
        eprintln!("skipped: no OpenSDA probe connected");
        return None;
    }
    Some(cfg)
}

fn open_board(cfg: AppConfig) -> Debugger {
    let root = PathBuf::from(BUILD);
    let mut settings = ProjectSettings::load(&root);
    settings.target = Target::Opensda;
    settings.watches.clear();
    settings.breakpoints.clear();
    settings.save(&root).unwrap();
    let mut d = Debugger::new(cfg);
    d.open_folder(&root);
    wait(&mut d, "Loaded", |d| d.state == State::Loaded);
    d.refresh_probes();
    if d.settings.probe.is_none() {
        d.settings.probe = d.probes.first().map(|p| p.id.clone());
    }
    d
}

fn step_and_watch(d: &mut Debugger) {
    let src = PathBuf::from(SRC);
    d.toggle_breakpoint(&src, 229);
    settle(d);
    d.continue_();
    wait(d, "breakpoint", |d| {
        d.state == State::Stopped && d.location.as_ref().is_some_and(|(f, l)| f.ends_with("HelloWorld2_coder.c") && *l == 229) && !d.busy()
    });

    let before = d.stop_count;
    d.step_into();
    wait(d, "step into", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());
    assert_eq!(d.frames.first().map(|f| f.function.as_str()), Some("dk_blk_rgb_led_step"), "frames: {:?}", d.frames);

    let before = d.stop_count;
    d.step_out();
    wait(d, "step out", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());

    let before = d.stop_count;
    d.step_over();
    wait(d, "step over", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());

    let before = d.stop_count;
    d.step_instruction();
    wait(d, "step instruction", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());

    d.add_watch("heartbeat".into());
    d.add_watch("tauFast".into());
    d.add_watch("greenFreqHighHz".into());
    settle(d);
    assert!(d.watch_values.iter().any(|v| v.contains("tauFast") || v.contains("= 1")), "watches: {:?}", d.watch_values);

    d.memory_expr = "0x400038AA".into();
    d.memory_len = 1;
    d.read_memory();
    settle(d);
    assert!(d.memory.contains("0x400038aa:") || d.memory.contains("0x400038AA:"), "memory: {}", d.memory);

    d.continue_();
    wait(d, "second hit", |d| {
        d.state == State::Stopped && d.location.as_ref().is_some_and(|(_, l)| *l == 229) && !d.busy()
    });
    settle(d);
    let hb = d.watch_values.first().cloned().unwrap_or_default();
    assert!(hb.contains('1') || hb.contains("01"), "heartbeat after continue: {hb:?} watches {:?}", d.watch_values);
}

/// Purpose: Flash HelloWorld2_coder, step through Periscope on opensda-server, and check A2L watches.
/// Reference: Req: TP-014, plans/20261225_193609_board-hil-dual-servers.md
#[test]
fn periscope_opensda_flash_step_and_a2l() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _restore = RestoreSettings::capture();
    let Some(cfg) = skip_without_board() else { return };
    let mut d = open_board(cfg);
    assert!(d.can_flash());
    d.flash();
    wait(&mut d, "flash", |d| !d.flashing());
    assert!(d.status.contains("Flash succeeded"), "status: {}", d.status);

    d.run();
    wait(&mut d, "attach stop", |d| d.state == State::Stopped && !d.frames.is_empty() && !d.busy());
    assert_eq!(d.frames[0].function, "_start", "frames: {:?}", d.frames);
    step_and_watch(&mut d);
    d.stop_session();
    assert_eq!(d.state, State::Loaded);
    let probes = periscope::opensda::list_probes(&d.tool(periscope::opensda::SERVER)).unwrap();
    assert!(!probes.is_empty(), "probe missing after OpenSDA session");
}

struct OemServer(Child);

impl Drop for OemServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Purpose: Repeat the HelloWorld2 breakpoint, step and A2L checks through the OEM P&E server and Session Connect.
/// Reference: Req: TP-014, plans/20261225_193609_board-hil-dual-servers.md
#[test]
fn periscope_oem_connect_step_and_a2l() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _restore = RestoreSettings::capture();
    let Some(cfg) = skip_without_board() else { return };
    if !Path::new(OEM).exists() {
        eprintln!("skipped: OEM P&E server missing");
        return;
    }
    let child = Command::new(OEM)
        .args([
            "-startserver",
            "-singlesession",
            "-interface=OPENSDA",
            "-port=51746E56",
            "-device=MPC5744P",
            "-serverport=7224",
            "-speed=5000",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start OEM P&E server");
    let _oem = OemServer(child);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if gdb_port_listening(7224) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(gdb_port_listening(7224), "OEM P&E server did not listen on 7224");

    let server = cfg.tool(periscope::opensda::SERVER);
    let mut d = open_board(cfg);
    d.attach("localhost:7224");
    wait(&mut d, "running after attach", |d| d.state == State::Running || d.state == State::Stopped);
    if d.state == State::Running {
        d.interrupt();
    }
    wait(&mut d, "stopped", |d| d.state == State::Stopped && !d.frames.is_empty() && !d.busy());
    step_and_watch(&mut d);
    d.stop_session();
    assert_eq!(d.state, State::Loaded);
    drop(_oem);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) && gdb_port_listening(7224) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let probes = periscope::opensda::list_probes(&server).unwrap();
    assert!(!probes.is_empty(), "probe missing after OEM session");
}
