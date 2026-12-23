# Periscope: eGUI LLDB frontend for the e200 QEMU board

Periscope is a Rust/egui debugger frontend. The debugging engine is LLVM's
LLDB (`/opt/e200-toolchain/bin/powerpc-unknown-eabi-lldb`), attached over
gdb-remote to `qemu-system-ppc -M devkit-mpc5744p`, which runs as a forked
child of the GUI.

## Answers that shaped this plan

| # | Question | Answer |
| --- | --- | --- |
| 1 | Target | `qemu-system-ppc`, machine `devkit-mpc5744p` (e200z4, VLE) |
| 2 | LLDB | `/opt/e200-toolchain/bin/powerpc-unknown-eabi-lldb` (LLDB 24) |
| 3 | Compiler | clang |
| 4 | LLDB binding | best practice (see Decisions) |
| 5 | QEMU | GUI shows "loaded", optional SocketCAN bind, separate Run button forks QEMU |
| 6 | Build folder | e.g. `.../Hello_World_FreeRTOS/`: `.elf`, `.map`, sources in the folder |
| 7 | Path remapping | yes |
| 8 | Keys | F5 continue, Shift+F5 stop, F9 breakpoint, F10 over, F11 into, Shift+F11 out, F12 instruction step |
| 9 | Panels | disassembly, registers, memory, locals/watch, call stack, console, each in its own tab |
| 10 | Breakpoints | software only for now; hardware for HIL later |
| 11 | Persistence | yes, per build folder |
| 12 | Requirements | full StrictDoc under `reqs/`, HTML in `reqs/html/`, `docs/index.html` site |
| 13 | Package | `.deb` installing to `/opt/e200-toolchain/`, named `{name}_{date}{time}.{commit}[.+dirty].deb` |
| 14 | Remote | none; commit without push |

## Decisions

- **LLDB binding.** The toolchain ships no `liblldb.so`, no Python and no
  `lldb-dap`; only a statically linked `lldb` CLI. FFI and DAP are therefore
  impossible. Periscope drives the CLI over pipes: each command is followed by
  a `# PERISCOPE-SYNC n` comment, which LLDB echoes as `(lldb) # PERISCOPE-SYNC n`,
  marking the end of that command's output. stdout and stderr share one pipe so
  errors stay in order. Pause sends SIGINT to LLDB. Mechanism (session) is kept
  apart from policy (parsers, UI).
- **Disassembly.** LLDB 24 prints `<unknown>` for VLE; the Disassembly tab uses
  `powerpc-unknown-eabi-llvm-objdump -d -S`, which decodes VLE. Still LLVM.
- **QEMU command.** `-M devkit-mpc5744p -kernel ELF -S -gdb tcp::PORT -nographic`,
  plus for CAN `-object can-bus,id=canbus0 -object can-host-socketcan,...,if=IF`
  and `canbus0=canbus0,ext-12v=on` on the machine.
- **Settings file.** `.periscope.toml` in the build folder: ELF, breakpoints,
  CAN interface, extra QEMU args, gdb port, source path maps.
- **Package filename.** The user's format overrides `packaging.md`:
  `periscope_<YYYYMMDD><HHMMSS>.<12-hex commit>[.+dirty].deb`, committer date in UTC.
  Missing git metadata fails the build.
- **Name.** Periscope: a view into a machine you cannot see directly.

## TODO

- [x] Save this plan to `plans/` and commit it
- [x] Write StrictDoc requirements (`reqs/srs`, `reqs/sss`, `reqs/irs`, `reqs/tp`) and `strictdoc.toml`
- [x] Generate requirements HTML into `reqs/html/`
- [x] Cargo project skeleton (`Cargo.toml`, `src/main.rs`)
- [x] Build-folder scanner (`src/project.rs`)
- [x] Settings persistence (`src/settings.rs`)
- [x] LLDB CLI session over pipes (`src/lldb/session.rs`)
- [x] LLDB output parsers (`src/lldb/parse.rs`)
- [x] QEMU launcher with SocketCAN (`src/qemu.rs`)
- [x] Debugger controller (`src/debugger.rs`)
- [x] GUI: source view, toolbar, keys, tabs (`src/ui/*`)
- [x] Disassembly via llvm-objdump (`src/disasm.rs`)
- [x] Integration test against Hello_World_FreeRTOS in QEMU
- [x] Debian packaging script and its tests (`packaging/`)
- [ ] `docs/` site: `index.html`, `styles.css`, usage, screenshots, requirements link
- [ ] README
