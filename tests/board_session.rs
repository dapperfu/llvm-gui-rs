//! Integration test on the DEVKIT-MPC5744P board through OpenSDA. Skipped when
//! the toolchain, the example or a probe is missing. It never flashes.

use periscope::debugger::{Debugger, State};
use periscope::settings::{AppConfig, ProjectSettings, Target};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const EXAMPLE: &str = "/projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS";

fn wait(d: &mut Debugger, what: &str, cond: impl Fn(&Debugger) -> bool) {
    let start = Instant::now();
    while !cond(d) {
        d.poll();
        assert!(start.elapsed() < Duration::from_secs(45), "timed out waiting for {what}; status: {}", d.status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn server_running() -> bool {
    std::process::Command::new("pgrep").args(["-f", "opensda-server -startserver"]).output().is_ok_and(|o| o.status.success())
}

/// Purpose: Verify a board session: probe list, Run through opensda-server, stop at reset, breakpoint, and the server gone after Stop session.
/// Reference: Req: TP-013, plans/20261223_231351_opensda-flash-and-probe-target.md
#[test]
fn debug_session_on_board() {
    let cfg = AppConfig::default();
    if !cfg.tool(periscope::opensda::SERVER).exists() || !Path::new(EXAMPLE).exists() {
        eprintln!("skipped: toolchain or example missing");
        return;
    }
    let probes = periscope::opensda::list_probes(&cfg.tool(periscope::opensda::SERVER)).unwrap();
    if probes.is_empty() {
        eprintln!("skipped: no OpenSDA probe connected");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Hello_World_FreeRTOS");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(format!("{EXAMPLE}/Hello_World_FreeRTOS.elf"), root.join("Hello_World_FreeRTOS.elf")).unwrap();
    ProjectSettings { target: Target::Opensda, ..Default::default() }.save(&root).unwrap();

    let mut d = Debugger::new(cfg);
    d.open_folder(&root);
    wait(&mut d, "Loaded", |d| d.state == State::Loaded);
    d.refresh_probes();
    assert_eq!(d.probes, probes);
    if probes.len() == 1 {
        assert_eq!(d.settings.probe.as_deref(), Some(probes[0].id.as_str()));
    } else {
        d.settings.probe = Some(probes[0].id.clone());
    }
    assert!(d.can_flash());

    d.toggle_breakpoint(&PathBuf::from(format!("{EXAMPLE}/src/main.c")), 160);
    d.run();
    assert!(!d.can_flash(), "Flash must be disabled while the server holds the probe");
    wait(&mut d, "attach stop", |d| d.state == State::Stopped && !d.frames.is_empty() && !d.busy());
    assert_eq!(d.frames[0].function, "_start", "frames: {:?}", d.frames);

    d.continue_();
    wait(&mut d, "breakpoint", |d| {
        d.state == State::Stopped && d.location.as_ref().is_some_and(|(f, l)| f.ends_with("main.c") && *l == 160) && !d.busy()
    });

    d.stop_session();
    assert_eq!(d.state, State::Loaded);
    let start = Instant::now();
    while server_running() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!server_running(), "opensda-server still running");
    assert!(d.can_flash());
}
