# GitHub Actions packages for Ubuntu and Windows

## Answers that shaped this plan

- Artifact stem: `periscope`.
- Debian package: `.deb` built on `ubuntu-26.04`.
- Windows package: NSIS installer `.exe` with Start menu shortcut and uninstaller, default folder `C:\e200-toolchain`.
- Windows build dependencies come from MSYS2 UCRT64 at `C:\msys64`.
- Port the GUI so a Windows build can spawn QEMU, Python, and the LLDB worker.
- Filenames follow the packaging rule, and requirements SSS-071 / TP-020 are updated to match.
- Separate GitHub releases for Debian and Windows. Keep the newest 2 of each type.
- Publish on every push to `main`.
- CI builds and uploads the packages. Filename tests stay in the repository as required by the packaging rule.
- Even when the e200 tools are not on `PATH`, Periscope looks in `/opt/e200-toolchain` on Linux and `C:\e200-toolchain` on Windows, because that is where those tools install.

## Filename

One script names both packages:

```
periscope[-<tag>]~git<YYYYMMDD>.<commit>[.dirty].deb
periscope[-<tag>]~git<YYYYMMDD>.<commit>[.dirty].exe
```

- Tag only when that exact commit is tagged. Ignore automation tags `ci-deb-*` and `ci-win-*`. Fail on several remaining tags, an ancestor tag, or missing Git metadata.
- Date is the committer date in UTC. Commit is 12 lowercase hex digits.
- Dirty when the worktree has staged, unstaged, untracked, or submodule changes.
- Debian `Package`, `Version`, and `Architecture` stay valid. The filename does not replace them.

## Requirements

Requirements commits come before the scripts and code that implement them.

- SRS-012: Debian package, filename from the packaging rule.
- SRS-019: Windows installer that installs into `C:\e200-toolchain`.
- SRS-020: GitHub Actions builds both packages and keeps two releases of each type.
- SSS-070: Linux install path unchanged.
- SSS-071: new shared filename scheme for `.deb` and `.exe`.
- SSS-072: Windows install path, shortcut, uninstaller.
- SSS-073: GitHub Actions release and retention.
- SSS-074: Windows process spawn, Python, library path, and default toolchain.
- TP-020: filename tests for both extensions, tags, dirty, missing Git, ancestor tag, multiple tags, automation tags.
- IRS-001: Windows toolchain layout and library search path, Linux layout unchanged.

Then regenerate `reqs/html`.

## Packaging

- `packaging/pkg-name.sh`: shared names.
- `packaging/deb-name.sh`: Debian wrapper so the existing command still works.
- `packaging/build-deb.sh`: emit `dist/<pkg-name>.deb`.
- `packaging/build-win.sh`: UCRT64 build of `periscope.exe`, NSIS installer named by `pkg-name.sh`. Fail if `C:\msys64` or a required package is missing.
- `packaging/periscope.nsi`: installer, `/S` and `/D=` for unattended extract/install.
- `tests/test_deb_name.sh`: rename coverage to the new scheme and both extensions.
- `packaging/releases-to-drop.sh`: given release JSON, list automation releases of one prefix beyond the newest two.

## Windows port

- `src/child.rs`: kill-with-parent on Linux (`PR_SET_PDEATHSIG`) and Windows (job object).
- `qemu.rs` and `opensda.rs`: use that helper.
- `settings.rs`: default toolchain `/opt/e200-toolchain` or `C:\e200-toolchain`; tool paths add `.exe` on Windows.
- `lldb/session.rs`: find `python3` or `python`, set `LD_LIBRARY_PATH` or `PATH`, locate LLDB bindings on both layouts.
- `project.rs`: symlink test only on Unix.
- `Cargo.toml`: `libc` only on Unix.

## GitHub Actions

`.github/workflows/release.yml`:

- `deb` on `ubuntu-26.04`: checkout with tags, build the `.deb`, upload the artifact. Fail if the name is dirty or missing.
- `windows` on `windows-2025`: `msys2/setup-msys2` with `release: false` and UCRT64; compiler, git, NSIS from `C:\msys64`; build the installer; upload it.
- Publish jobs only on `main` pushes, `contents: write`. Tags `ci-deb-<YYYYMMDD>-<commit>` and `ci-win-<YYYYMMDD>-<commit>`. Asset label is the exact filename because GitHub stores `~` as `.`. Rerun replaces assets. Keep two newest releases of that prefix and delete older automation tags. Do not delete hand-made releases. Failed builds delete nothing. Publish and prune share a concurrency group that does not cancel a run in progress.
- Pull requests build the packages and do not publish.

## Docs

README and `docs/index.html`: new filenames, Ubuntu install, Windows MSYS2 `pacman` line and `packaging/build-win.sh`.

## Todos

- [ ] Update SRS, SSS, IRS, and TP for the new names, Windows package, and releases
- [ ] Regenerate StrictDoc HTML
- [ ] Shared package filename script
- [ ] Debian name wrapper and `.deb` build script
- [ ] Filename tests for the packaging rule
- [ ] Retention helper that keeps two automation releases
- [ ] Child-process helper for Linux and Windows
- [ ] QEMU spawn uses the child-process helper
- [ ] OpenSDA spawn uses the child-process helper
- [ ] Windows toolchain path, `.exe` tools, Python, and library search
- [ ] Unix-only symlink unit test
- [ ] `libc` as a Unix-only dependency
- [ ] NSIS installer script
- [ ] Windows package build script
- [ ] GitHub Actions workflow
- [ ] README and docs
- [ ] Run filename tests and `cargo test` on Linux
