# Periscope

An egui debugger frontend for LLVM's LLDB, for DEVKIT-MPC5744P firmware running
in the e200 fork of QEMU (`qemu-system-e200 -M devkit-mpc5744p`).

![Periscope stopped at a breakpoint](docs/screenshots/overview.png)

- Point it at a build folder: it finds the `.elf`, the `.map` and the sources.
- **Run** forks QEMU halted with a gdb stub, then attaches
  `powerpc-unknown-eabi-lldb`.
- **Session > Connect…** attaches to a QEMU (or any gdb stub) that is already
  running, at `localhost:1234` by default, and leaves it running. Disconnect
  detaches without killing it.
- Keys: <kbd>F5</kbd> continue, <kbd>Shift+F5</kbd> stop, <kbd>F9</kbd> breakpoint,
  <kbd>F10</kbd> over, <kbd>F11</kbd> into, <kbd>Shift+F11</kbd> out, <kbd>F12</kbd> instruction step.
- Tabs: disassembly (VLE through llvm-objdump), registers, memory, locals and
  watches, call stack, breakpoints, LLDB console, QEMU output, linker map.
- Breakpoints, the connect target, QEMU arguments, path maps and watches are saved
  in `.periscope.toml` in the build folder.

## Build and run

```sh
cargo build --release
target/release/periscope /projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS
```

Requires `/opt/e200-toolchain` with `powerpc-unknown-eabi-lldb`,
`powerpc-unknown-eabi-llvm-objdump` and `qemu-system-e200`.

## Package

```sh
packaging/build-deb.sh      # dist/periscope_<YYYYMMDDHHMMSS>.<commit>[.+dirty].deb
sudo apt install ./dist/periscope_*.deb   # installs /opt/e200-toolchain/bin/periscope
```

## Test

```sh
cargo test                     # unit tests, plus QEMU integration tests when the toolchain is present
tests/test_deb_name.sh         # package filename rules
```

## Docs

- `docs/index.html`: overview, usage, screenshots, requirements
- `reqs/`: StrictDoc requirements (SRS, SSS, IRS, test plan); HTML in `reqs/html/`
- `scripts/gen-reqs-html.sh` and `scripts/gen-screenshots.sh` regenerate both
