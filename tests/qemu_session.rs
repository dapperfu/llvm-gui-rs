//! Integration tests against the real LLDB and QEMU from /opt/e200-toolchain
//! and the Hello_World_FreeRTOS example. Skipped when any of them is missing.

use periscope::debugger::{Debugger, State};
use periscope::settings::{AppConfig, Target};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EXAMPLE: &str = "/projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS";

/// QEMU sessions share gdb ports and CPU; run them one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn setup(port: u16) -> Option<(Debugger, PathBuf, tempfile::TempDir)> {
    let cfg = AppConfig::default();
    if !cfg.tool("powerpc-unknown-eabi-lldb").exists()
        || !cfg.tool(periscope::qemu::BINARY).exists()
        || !Path::new(EXAMPLE).exists()
    {
        eprintln!("skipped: toolchain, QEMU or example missing");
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
        target: Target::Qemu,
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

/// Purpose: Verify a full QEMU session: load, breakpoint, run, stop, steps, views, interrupt.
/// Reference: Req: TP-018, plans/20261231_211712_embed-e200-rs-emulator.md
#[test]
fn debug_session_in_qemu() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, main_c, _tmp)) = setup(23461) else { return };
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
    settle(&mut d);
    d.console_command("breakpoint list");
    settle(&mut d);
    assert!(
        d.console.iter().any(|l| l.contains("No breakpoints")),
        "breakpoint remained after delete: {:?}",
        d.console
    );

    d.continue_();
    wait(&mut d, "running", |d| d.state == State::Running);
    std::thread::sleep(Duration::from_millis(500));
    d.interrupt();
    wait(&mut d, "interrupt", |d| d.state == State::Stopped && !d.busy());
    assert!(!d.frames.is_empty());

    // Purpose: A breakpoint on a line that runs again must stay gone after it is cleared.
    // Rationale: main.c:160 is hit once, so Continue can leave it even when delete failed; a looping line cannot.
    let (file, line) = d.location.clone().expect("stop location");
    d.toggle_breakpoint(&file, line);
    settle(&mut d);
    d.continue_();
    wait(&mut d, "loop breakpoint", |d| {
        d.state == State::Stopped && d.location.as_ref().is_some_and(|(f, l)| f == &file && *l == line)
    });
    settle(&mut d);
    d.toggle_breakpoint(&file, line);
    settle(&mut d);
    d.continue_();
    wait(&mut d, "running after loop delete", |d| d.state == State::Running);
    std::thread::sleep(Duration::from_millis(400));
    d.poll();
    assert_eq!(d.state, State::Running, "continue stopped again at {:?}: {}", d.location, d.status);
    d.interrupt();
    wait(&mut d, "interrupt after loop delete", |d| d.state == State::Stopped && !d.busy());

    d.stop_session();
    assert_eq!(d.state, State::Loaded);
}

/// Purpose: Verify attaching to a QEMU started outside Periscope: it is left running, the QEMU tab has nothing, and Disconnect only detaches.
/// Reference: Req: TP-011, plans/20261223_160500_attach-tcp-remove-can.md
#[test]
fn attach_to_running_qemu() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, _main_c, _tmp)) = setup(23462) else { return };
    wait(&mut d, "Loaded", |d| d.state == State::Loaded);
    let elf = d.elf().unwrap().to_path_buf();
    let cfg = periscope::qemu::QemuConfig { elf, gdb_port: 23462, extra_args: vec![] };
    let mut cmd = std::process::Command::new(d.tool(periscope::qemu::BINARY));
    cmd.args(periscope::qemu::args(&cfg)).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let mut q = cmd.spawn().expect("start qemu");
    std::thread::sleep(Duration::from_millis(500));

    d.attach("localhost:23462");
    assert!(d.attached);
    wait(&mut d, "running after attach", |d| d.state == State::Running);
    assert!(d.qemu_log.is_empty());

    d.interrupt();
    wait(&mut d, "interrupt", |d| d.state == State::Stopped && !d.frames.is_empty());
    assert_eq!(d.settings.remote, "localhost:23462");

    d.stop_session();
    assert!(!d.attached);
    assert_eq!(d.state, State::Loaded);
    std::thread::sleep(Duration::from_millis(300));
    assert!(q.try_wait().unwrap().is_none(), "Disconnect must not kill a QEMU Periscope did not start");
    q.kill().ok();
    q.wait().ok();
}

/// Purpose: After a QEMU stop, inspect a scalar and an array window through the SB API worker.
/// Reference: Req: TP-018, plans/20261231_211712_embed-e200-rs-emulator.md
/// Reference: Req: IRS-021, plans/20261231_201952_hover-variable-values.md
#[test]
fn inspect_after_qemu_stop() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, main_c, _tmp)) = setup(23464) else { return };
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

    d.inspect("xTickCount", false, None, 5);
    wait(&mut d, "inspect xTickCount", |d| d.hover.as_ref().is_some_and(|h| h.expr == "xTickCount"));
    let tick = d.hover.clone().unwrap();
    assert!(tick.ok, "inspect xTickCount: {}", tick.text);
    assert!(!tick.value.is_empty() || !tick.text.is_empty(), "xTickCount empty: {tick:?}");

    d.clear_hover();
    d.inspect("IntcIsrVectorTable", true, None, 5);
    wait(&mut d, "inspect IntcIsrVectorTable", |d| d.hover.as_ref().is_some_and(|h| h.expr == "IntcIsrVectorTable"));
    let table = d.hover.clone().unwrap();
    assert!(table.ok, "inspect IntcIsrVectorTable: {}", table.text);
    assert!(!table.items.is_empty(), "array window empty: {table:?}");
    assert_eq!(table.items[0].index, 0);
    assert!(table.items.len() <= 11, "default span 5 should list at most 11 items, got {}", table.items.len());

    d.stop_session();
}
