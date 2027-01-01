# Periscope

An egui debugger frontend for LLVM's LLDB, for DEVKIT-MPC5744P firmware running
in the linked e200-rs simulator. QEMU and OpenSDA remain selectable targets.

![Periscope stopped at a breakpoint](docs/screenshots/overview.png)

- Point it at a build folder: it finds the `.elf`, the `.map` and the sources.
- **Run** starts the in-process e200-rs board halted with a gdb stub, then attaches through the LLDB SB API.
- **Session > Connect…** attaches to a gdb stub that is already running, at `localhost:1234` by default, and leaves it running. Disconnect detaches without killing it.
- **QEMU** target: **Run** forks `qemu-system-e200` halted, then attaches the same way.
- **OpenSDA** target: pick a connected probe from the refreshable dropdown, then
  **Run** debugs the board through `opensda-server`, and **Flash** erases and
  programs the selected ELF with `opensda flash --verify`.
- Keys: <kbd>F5</kbd> continue, <kbd>Shift+F5</kbd> stop, <kbd>F9</kbd> breakpoint,
  <kbd>F10</kbd> over, <kbd>F11</kbd> into, <kbd>Shift+F11</kbd> out, <kbd>F12</kbd> instruction step,
  <kbd>Ctrl+,</kbd> Settings.
- Hold the pointer on a source, Locals or Watch name while stopped to see its value.
  An array name shows a window of `name[i]` neighbours, with the centre index highlighted.
- Tabs: disassembly (VLE through llvm-objdump), registers, memory, locals and
  watches, call stack, breakpoints, LLDB console, target output (e200-rs UART, QEMU, GDB server, flash), linker map.
- Breakpoints, the connect target, the gdb port, the selected target, QEMU arguments, path maps and watches are saved
  in `.periscope.toml` in the build folder. Hover, font, theme, toolchain and refresh
  options are saved in the user configuration.

## Build and run

```sh
cargo build --release
target/release/periscope /projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS
```

The default Run path needs the e200 toolchain with `liblldb`, the LLDB Python bindings,
`powerpc-unknown-eabi-llvm-objdump`, `powerpc-unknown-eabi-llvm-objcopy`,
`opensda` and `opensda-server`, plus Python. The e200-rs simulator is linked into the
`periscope` binary. `qemu-system-e200` is required only for the optional QEMU target.
Those tools are looked up in `/opt/e200-toolchain` on Linux and
`C:\e200-toolchain` on Windows, even when those folders are not on `PATH`.

Cargo fetches the pinned e200-rs crates from `https://github.com/dapperfu/e200-rs`.
To build against a sister checkout at `../qemu/e200-rs`, copy `.cargo/config.toml.example`
to `.cargo/config.toml`. That file is not committed. The sister crates must match the
pinned package version, or Cargo will keep using the git revision.

e200-rs is linked under the Boilermaker License. Keep that notice with binary distributions.

## Package

```sh
packaging/build-deb.sh      # dist/periscope[~gitYYYYMMDD.commit].deb
sudo apt install ./dist/periscope*.deb   # installs /opt/e200-toolchain/bin/periscope
```

Windows, from an MSYS2 UCRT64 shell, with MSYS2 at `C:\msys64`:

```sh
pacman -S --needed git mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-nsis mingw-w64-ucrt-x86_64-binutils
packaging/build-win.sh      # dist/periscope[~gitYYYYMMDD.commit].exe
```

The installer defaults to `C:\e200-toolchain`. GitHub Actions builds both
packages; a push to `main` publishes each as its own release and keeps the
newest two releases of each type.

## Test

```sh
cargo test                     # unit tests, plus e200-rs integration tests when the toolchain is present
cargo test --test qemu_session # optional QEMU coverage when qemu-system-e200 is present
cargo test --test board_session --test helloworld2_hil   # DEVKIT HIL when a probe is connected
tests/test_deb_name.sh         # package filename rules
tests/test_releases_to_drop.sh # keep two releases of each type
```

## Docs

- `docs/index.html`: overview, usage, screenshots, requirements
- `reqs/`: StrictDoc requirements (SRS, SSS, IRS, test plan); HTML in `reqs/html/`
- `scripts/gen-reqs-html.sh` and `scripts/gen-screenshots.sh` regenerate both

## Logos

<p>
  <a href="docs/logos/Periscope%20Debugger%20Icon-1.png"><img src="docs/logos/Periscope%20Debugger%20Icon-1.png" alt="Periscope Debugger Icon 1" width="160"></a>
  <a href="docs/logos/Periscope%20LLDB%20Debugger%20Icon-2.png"><img src="docs/logos/Periscope%20LLDB%20Debugger%20Icon-2.png" alt="Periscope LLDB Debugger Icon 2" width="160"></a>
  <a href="docs/logos/Periscope%20Debugger%20Icon-3.png"><img src="docs/logos/Periscope%20Debugger%20Icon-3.png" alt="Periscope Debugger Icon 3" width="160"></a>
  <a href="docs/logos/Periscope%20Debugging%20Flowchart%20Icon-4.png"><img src="docs/logos/Periscope%20Debugging%20Flowchart%20Icon-4.png" alt="Periscope Debugging Flowchart Icon 4" width="160"></a>
  <a href="docs/logos/Periscope%20LLDB%20Debugger%20Icon-5.png"><img src="docs/logos/Periscope%20LLDB%20Debugger%20Icon-5.png" alt="Periscope LLDB Debugger Icon 5" width="160"></a>
  <a href="docs/logos/Periscope%20Debugger%20App%20Icon-6.png"><img src="docs/logos/Periscope%20Debugger%20App%20Icon-6.png" alt="Periscope Debugger App Icon 6" width="160"></a>
</p>
