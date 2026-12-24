# OpenSDA target: probe dropdown, Flash button, debug on the board

## Findings

- `opensda-server -showhardware` prints one line per probe:
  `-INTERFACE=OPENSDA        -PORT=51746E56                 ; USB1 : OpenSDA (51746E56)[PortNum=181]`
  plus a `[DUPLICATE]` line for the same probe by `USB1`. Skip duplicates.
- `opensda-server -startserver -singlesession -device=MPC5744P -interface=OPENSDA -port=<serial> -serverport=7224`
  resets the core; `gdb-remote 127.0.0.1:7224` then stops at `_start` with source. Breakpoints resolve.
- `opensda flash FILE.hex --verify -d DEVICE --server-arg ...` starts its own server, erases the whole flash module, programs, resets and leaves the target running.

## Decisions (user: "Use the defaults")

1. Target switch QEMU / OpenSDA next to Run; probe dropdown with a refresh button beside it.
2. Pick the probe automatically when exactly one is connected.
3. Generate the hex from the ELF with `llvm-objcopy -O ihex` on every flash.
4. Always flash with `--verify`.
5. Confirm the whole-module erase every time.
6. After flashing, leave the target running.
7. Flash is disabled while a debug session holds the probe.
8. Run in OpenSDA mode starts `opensda-server` as a child and attaches on its port; Stop kills it.
9. "Attach only" checkbox (`-attachonly`), off by default.
10. Software breakpoints, as now.
11. Device name (MPC5744P), JTAG speed and extra server arguments are settings in `.periscope.toml`.
12. Integration test runs only when a probe is connected; it attaches without flashing.

## TODO

- [x] Save this plan in `plans/`
- [ ] Requirements: SRS-015, SRS-016; SSS-018..SSS-022 range as new IDs SSS-080..SSS-085; IRS-014, IRS-015; TP-006, TP-013
- [ ] Regenerate reqs/html
- [ ] src/opensda.rs: probe parsing, server and flash command lines, child process
- [ ] settings.rs: target kind, probe, device, speed, server args, attach-only
- [ ] debugger.rs: target mode, probe list, run via opensda-server, flash job
- [ ] ui: target switch, probe dropdown with refresh, Flash button with erase confirmation
- [ ] tests: probe-line parser and argument unit tests; hardware integration test
- [ ] Docs, README
