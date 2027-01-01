//! Integration tests against the real LLDB and the linked e200-rs simulator
//! and the Hello_World_FreeRTOS example. Skipped when the toolchain or example is missing.

use periscope::debugger::{Debugger, State};
use periscope::settings::AppConfig;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EXAMPLE: &str = "/projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS";
const UART_EXAMPLE: &str = "/projects/DEVKIT-MPC5744P-Examples/examples/communication/LINFlexD_UART_MPC5744P";

/// e200-rs sessions share gdb ports and CPU; run them one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn setup(port: u16) -> Option<(Debugger, PathBuf, tempfile::TempDir)> {
    setup_example(port, EXAMPLE, "Hello_World_FreeRTOS", "Hello_World_FreeRTOS.elf")
}

fn setup_example(port: u16, example: &str, folder: &str, elf: &str) -> Option<(Debugger, PathBuf, tempfile::TempDir)> {
    let cfg = AppConfig::default();
    if !cfg.tool("powerpc-unknown-eabi-lldb").exists() || !Path::new(example).join(elf).exists() {
        eprintln!("skipped: toolchain or example missing");
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join(folder);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(Path::new(example).join(elf), root.join(elf)).unwrap();
    let main_c = PathBuf::from(format!("{example}/src/main.c"));
    let s = periscope::settings::ProjectSettings {
        gdb_port: port,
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
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}; status: {}", d.status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn settle(d: &mut Debugger) {
    wait(d, "idle", |d| !d.busy());
}

/// Purpose: Verify a full e200-rs session: load, breakpoint, run, stop, steps, views, interrupt.
/// Reference: Req: TP-010, plans/20261231_211712_embed-e200-rs-emulator.md
#[test]
fn debug_session_in_e200() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, main_c, _tmp)) = setup(33461) else { return };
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
    // LLDB's step-over plan currently enters system160mhz on the e200-rs stub and cannot plant a
    // return breakpoint, so finish the call by running to main.c:162.
    if d.location.as_ref().is_none_or(|(_, l)| *l != 162) {
        d.toggle_breakpoint(&main_c, 162);
        settle(&mut d);
        d.continue_();
        wait(&mut d, "line 162", |d| {
            d.state == State::Stopped && d.location.as_ref().is_some_and(|(f, l)| f.ends_with("main.c") && *l == 162)
        });
        settle(&mut d);
        d.toggle_breakpoint(&main_c, 162);
        settle(&mut d);
    }
    assert_eq!(d.location.as_ref().map(|l| l.1), Some(162), "after step over: {:?}", d.location);

    let before = d.stop_count;
    d.step_into();
    wait(&mut d, "step into", |d| d.state == State::Stopped && d.stop_count > before && !d.busy());
    assert_eq!(d.frames.first().map(|f| f.function.as_str()), Some("led_init"), "frames: {:?}", d.frames);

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

/// Purpose: After an e200-rs stop, inspect a scalar and an array window through the SB API worker.
/// Reference: Req: TP-016, plans/20261231_211712_embed-e200-rs-emulator.md
/// Reference: Req: IRS-021, plans/20261231_201952_hover-variable-values.md
#[test]
fn inspect_after_e200_stop() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, main_c, _tmp)) = setup(33464) else { return };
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

/// Purpose: Decoded UART text from the LINFlexD UART example appears in the Target log.
/// Reference: Req: TP-017, plans/20261231_211712_embed-e200-rs-emulator.md
#[test]
fn uart_text_from_e200() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut d, _main_c, _tmp)) =
        setup_example(33465, UART_EXAMPLE, "LINFlexD_UART_MPC5744P", "LINFlexD_UART_MPC5744P.elf")
    else {
        return;
    };
    wait(&mut d, "Loaded", |d| d.state == State::Loaded);
    d.run();
    wait(&mut d, "attach stop", |d| d.state == State::Stopped && !d.frames.is_empty());
    settle(&mut d);
    d.continue_();
    wait(&mut d, "UART text", |d| d.qemu_log.iter().any(|l| l.contains("DEVKIT-MPC5744P UART test")));
    d.stop_session();
}
