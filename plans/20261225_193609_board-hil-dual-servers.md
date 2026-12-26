# Board HIL with OEM P&E and opensda-server

## Context

The DEVKIT is attached: OpenSDA serial `51746E56`. Two GDB servers are on this machine:

- Rust OpenSDA server: `/opt/e200-toolchain/bin/opensda-server` (P&E-compatible CLI; this is what Periscope Run starts today)
- OEM P&E server: `/opt/S32PA/eclipse/plugins/com.pemicro.debug.gdbjtag.ppc_2.0.2.202005132054/lin/pegdbserver_power_console` (version 7.94)

Periscope currently has no OEM launcher. Keep Periscope on `opensda-server`, and test OEM by starting `pegdbserver_power_console` and using **Session > Connect…**.

Firmware under test: `/projects/simulink_DEVKIT-MPC5744P-2/examples/HelloWorld2_coder`. Use the CMake/make build folder `HelloWorld2_coder_grt_rtw/build`, which already has `HelloWorld2_coder.elf`, `.hex`, `.a2l`, and `.periscope.toml` with a breakpoint at `HelloWorld2_coder.c:229`. A2L is not a flash image: flash ELF/HEX, then use A2L MEASUREMENT/CHARACTERISTIC names and addresses as watches and memory checks (`heartbeat` `0x400038AA`, `tauFast` `0x40000008`, and the rest of the A2L).

Current gaps that this HIL will exercise:

- `tests/board_session.rs` uses `Hello_World_FreeRTOS`, never flashes, and never steps
- `src/opensda.rs` always starts toolchain `opensda-server` and flashes with `opensda flash`
- `src/project.rs` finds ELFs only in the folder root, so the build folder is the right open path
- Stepping is already wired: F10 `thread step-over`, F11 `thread step-in`, Shift+F11 `thread step-out`, F12 `thread step-inst` in `src/debugger.rs`

## Hardware test matrix

Run these on the live board. Only one server may own the probe at a time. Stop the previous server before starting the next.

1. Confirm probe listing from both servers (`-showhardware`) still reports `51746E56`.
2. Flash with Periscope / `opensda flash --verify` using the HelloWorld2 ELF (objcopy to HEX internally). Confirm the Target tab reports success and the firmware runs.
3. Optionally flash the prebuilt `HelloWorld2_coder.hex` with `opensda flash` to confirm HEX and ELF program the same image.
4. OpenSDA path in Periscope: target OpenSDA, probe `51746E56`, Run, stop at reset, continue to `HelloWorld2_coder.c:229`, then F10 / F11 / Shift+F11 / F12. Record PC, source line, and whether the call stack is usable (VLE leaf unwind is a known LLDB limit).
5. OEM path: start `pegdbserver_power_console -startserver -singlesession -interface=OPENSDA -port=51746E56 -device=MPC5744P -serverport=7224`, open the same build folder, **Session > Connect…** `localhost:7224`, then the same breakpoint and step sequence.
6. Attach-only: leave firmware running, reconnect with attach-only / Connect, confirm no unexpected reset.
7. While stopped, add A2L symbols as watches (`heartbeat`, `greenLed`, `sw2Pressed`, `tauFast`, `greenFreqHighHz`) and read the same addresses in the Memory tab. After continue, `heartbeat` should change.
8. Stop/disconnect, confirm the probe is free, and that Periscope can list the probe again.

Use a debugger for any failure (LLDB on the firmware, or the Periscope/`opensda` process under a host debugger). Do not add print-debug to product code.

## Fixes

Compare OpenSDA results with OEM. If OpenSDA is missing a feature Periscope needs, or a command/reset/step/flash/watch result is wrong, fix it in the repo that owns the bug:

- `/projects/opensda`: GDB server stepping, halt, flash, attach-only, register/memory, breakpoint
- `/projects/lldb-gui-rs`: probe list, Run/Connect, flash job, source path maps, watches, HIL test

Keep Periscope’s default board server as `opensda-server`. Do not add an OEM server picker. Do not add an A2L parser; use A2L names/addresses through existing watches and memory.

If Periscope behavior or the HIL coverage changes, update requirements first (`reqs/*.sdoc`, then regenerate HTML), then code, tests, and docs. Extend `tests/board_session.rs` or add a HelloWorld2 HIL test that flashes only when explicitly intended; the existing TP-013 test stays skippable without hardware.

After each file edit, commit that file, then push if the remote is present.

## Defaults for remaining details

- Flash the board: yes, using HelloWorld2_coder ELF/HEX
- Stepping location: `main` in `ert_main.c` and `HelloWorld2_coder.c:229`
- OEM binary: S32DS 7.94 `pegdbserver_power_console`
- Source of truth for symbols: DWARF first; A2L addresses to confirm watches/memory

## TODO

- [ ] Flash HelloWorld2_coder ELF/HEX to the attached DEVKIT and confirm verify
- [ ] Debug and step HelloWorld2_coder through Periscope with opensda-server; check A2L watches and memory
- [ ] Start OEM pegdbserver, Connect from Periscope, and repeat breakpoint, step, and A2L checks
- [ ] Fix opensda and/or Periscope where OpenSDA lacks features or disagrees with OEM
- [ ] Update HIL tests, requirements, and docs for any behavior change; re-run board checks
