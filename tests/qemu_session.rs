//! Integration tests against the real LLDB and QEMU from /opt/e200-toolchain
//! and the Hello_World_FreeRTOS example. Skipped when either is missing.

use periscope::debugger::{Debugger, State};
use periscope::settings::AppConfig;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EXAMPLE: &str = "/projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS";

/// QEMU sessions share gdb ports and CPU; run them one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn setup(port: u16, can: Option<&str>) -> Option<(Debugger, PathBuf, tempfile::TempDir)> {
    let cfg = AppConfig::default();
    if !cfg.tool("powerpc-unknown-eabi-lldb").exists() || !Path::new(EXAMPLE).exists() {
        eprintln!("skipped: toolchain or example missing");
        return None;
    }
    // Work on a copy of the settings file location: point at the example but
    // keep .periscope.toml out of it by copying the folder's ELF and sources.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Hello_World_FreeRTOS");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(format!("{EXAMPLE}/Hello_World_FreeRTOS.elf"), root.join("Hello_World_FreeRTOS.elf")).unwrap();
    let main_c = PathBuf::from(format!("{EXAMPLE}/src/main.c"));
    let s = periscope::settings::ProjectSettings {
        gdb_port: port,
        can_interface: can.map(str::to_string),
        ..Default::default()
    };
    s.save(&root).unwrap();
    let mut d = Debugger::new(cfg);
    d.config.last_folder = None;
    d.open_folder(&root);
    Some((d, main_c, tmp))
}

fn wait(d: &mut Debugger, what: &str, cond: impl Fn(&Debugger) -> bool) {
    let start = Instant::now();
    while !cond(d) {
        d.poll();
        assert!(start.elapsed() < Duration::from_secs(20), "timed out waiting for {what}; status: {}", d.status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn settle(d: &mut Debugger) {
    wait(d, "idle", |d| !d.busy());
}

/// Purpose: Verify a full session: load, breakpoint, run, stop, steps, views, interrupt.
/// Reference: Req: TP-010, plans/20261223_114633_periscope-egui-lldb-frontend.md
#[test]
fn debug_session_in_qemu() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, main_c, _tmp)) = setup(23461, None) else { return };
    wait(&mut d, "Loaded", |d| d.state == State::Loaded);

    d.toggle_breakpoint(&main_c, 160);
    settle(&mut d);
    d.run();
    wait(&mut d, "attach stop", |d| d.state == State::Stopped && !d.frames.is_empty());
    settle(&mut d);

    d.continue_();
    wait(&mut d, "breakpoint", |d| {
        d.state == State::Stopped && d.location.as_ref().is_some_and(|(f, l)| f.ends_with("main.c") && *l == 160)
    });
    settle(&mut d);
    assert!(d.registers.contains("pc = 0x"), "registers: {}", d.registers);
    assert_eq!(d.frames[0].function, "main");
    assert!(d.disassembly.contains("se_") || d.disassembly.contains("e_"), "disassembly: {}", d.disassembly);
    assert!(!d.disassembly.contains("<unknown>"));

    let before = d.stop_count;
    d.step_over();
    wait(&mut d, "step over", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());
    assert_eq!(d.location.as_ref().map(|l| l.1), Some(162), "after step over: {:?}", d.location);

    let before = d.stop_count;
    d.step_into();
    wait(&mut d, "step into", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());
    assert_eq!(d.frames.first().map(|f| f.function.as_str()), Some("led_init"), "frames: {:?}", d.frames);
    // LLDB 24 does not unwind out of VLE leaf functions (led_init saves no LR), so only frame 0 is checked.

    let before = d.stop_count;
    d.step_instruction();
    wait(&mut d, "step instruction", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());

    d.memory_expr = "0x40000000".into();
    d.memory_len = 32;
    d.read_memory();
    settle(&mut d);
    assert!(d.memory.contains("0x40000000:"), "memory: {}", d.memory);

    d.toggle_breakpoint(&main_c, 160);
    d.continue_();
    wait(&mut d, "running", |d| d.state == State::Running);
    std::thread::sleep(Duration::from_millis(500));
    d.interrupt();
    wait(&mut d, "interrupt", |d| d.state == State::Stopped && !d.busy());
    assert!(!d.frames.is_empty());

    d.stop_session();
    assert_eq!(d.state, State::Loaded);
}

/// Purpose: Verify QEMU with SocketCAN keeps running and accepts the attach.
/// Reference: Req: TP-011, plans/20261223_114633_periscope-egui-lldb-frontend.md
#[test]
fn qemu_with_socketcan() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if !periscope::qemu::can_interfaces().iter().any(|i| i == "vcan0") {
        eprintln!("skipped: vcan0 is not up");
        return;
    }
    let Some((mut d, _main_c, _tmp)) = setup(23462, Some("vcan0")) else { return };
    wait(&mut d, "Loaded", |d| d.state == State::Loaded);
    d.run();
    wait(&mut d, "attach stop", |d| d.state == State::Stopped && !d.frames.is_empty());
    assert!(d.qemu_command.contains("if=vcan0"), "{}", d.qemu_command);
    d.stop_session();
}
