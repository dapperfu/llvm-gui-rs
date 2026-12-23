//! The board model: build the qemu-system-ppc command line and run it as a child.

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

pub const MACHINE: &str = "devkit-mpc5744p";
const ARPHRD_CAN: &str = "280";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QemuConfig {
    pub elf: PathBuf,
    pub gdb_port: u16,
    pub can_interface: Option<String>,
    pub extra_args: Vec<String>,
}

/// Purpose: The full QEMU argument list for a debug session.
/// Rationale: -S holds the core at reset so LLDB attaches before the first instruction; -nographic keeps QEMU headless and sends serial to its output, which the QEMU tab shows.
/// Reference: Req: SSS-010, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-011, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: IRS-012, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn args(cfg: &QemuConfig) -> Vec<String> {
    let mut machine = MACHINE.to_string();
    let mut a: Vec<String> = Vec::new();
    if let Some(ifname) = cfg.can_interface.as_deref().filter(|s| !s.is_empty()) {
        machine.push_str(",canbus0=canbus0,ext-12v=on");
        a.extend([
            "-object".into(),
            "can-bus,id=canbus0".into(),
            "-object".into(),
            format!("can-host-socketcan,id=canhost0,if={ifname},canbus=canbus0"),
        ]);
    }
    let mut out = vec![
        "-M".into(),
        machine,
        "-kernel".into(),
        cfg.elf.display().to_string(),
        "-S".into(),
        "-gdb".into(),
        format!("tcp::{}", cfg.gdb_port),
        "-nographic".into(),
        "-monitor".into(),
        "none".into(),
    ];
    out.extend(a);
    out.extend(cfg.extra_args.iter().cloned());
    out
}

/// Purpose: List host CAN interfaces for the SocketCAN selector.
/// Rationale: /sys/class/net/IF/type is 280 for every CAN device, real or virtual, with no extra dependency.
/// Reference: Req: SSS-012, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn can_interfaces() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            std::fs::read_to_string(e.path().join("type")).is_ok_and(|t| t.trim() == ARPHRD_CAN)
        })
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

pub struct Qemu {
    child: Child,
    pub output: Receiver<String>,
    pub command_line: String,
}

impl Qemu {
    /// Purpose: Fork QEMU with its output joined into one pipe read by a thread.
    /// Reference: Req: SSS-010, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: IRS-010, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn spawn(qemu: &Path, cfg: &QemuConfig) -> std::io::Result<Self> {
        let argv = args(cfg);
        let (read, write) = std::io::pipe()?;
        let mut cmd = Command::new(qemu);
        /* Purpose: Kill QEMU when Periscope dies without running destructors (SIGTERM, SIGKILL, crash).
         * Rationale: A leftover QEMU keeps the gdb port, and the next Run then fails.
         * Reference: Req: SSS-014, plans/20261223_114633_periscope-egui-lldb-frontend.md */
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let child = cmd
            .args(&argv)
            .stdin(Stdio::null())
            .stdout(write.try_clone()?)
            .stderr(write)
            .spawn()
            .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", qemu.display())))?;
        let (tx, output) = mpsc::channel();
        thread::Builder::new().name("qemu-reader".into()).spawn(move || {
            for line in BufReader::new(read).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })?;
        let command_line = format!("{} {}", qemu.display(), argv.join(" "));
        Ok(Self { child, output, command_line })
    }

    /// None while running, else how it ended.
    pub fn exit_status(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(st)) => Some(st.to_string()),
            Ok(None) => None,
            Err(e) => Some(e.to_string()),
        }
    }
}

/// Purpose: Never leave a QEMU behind when the session or the app ends.
/// Reference: Req: SSS-014, plans/20261223_114633_periscope-egui-lldb-frontend.md
impl Drop for Qemu {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: Verify the QEMU arguments with and without SocketCAN.
    /// Reference: Req: TP-002, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn qemu_args() {
        let mut cfg = QemuConfig { elf: "/b/a.elf".into(), gdb_port: 1234, can_interface: None, extra_args: vec![] };
        assert_eq!(
            args(&cfg).join(" "),
            "-M devkit-mpc5744p -kernel /b/a.elf -S -gdb tcp::1234 -nographic -monitor none"
        );
        cfg.can_interface = Some("vcan0".into());
        cfg.extra_args = vec!["-icount".into(), "shift=4".into()];
        assert_eq!(
            args(&cfg).join(" "),
            "-M devkit-mpc5744p,canbus0=canbus0,ext-12v=on -kernel /b/a.elf -S -gdb tcp::1234 -nographic -monitor none \
             -object can-bus,id=canbus0 -object can-host-socketcan,id=canhost0,if=vcan0,canbus=canbus0 -icount shift=4"
        );
    }
}
