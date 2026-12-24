//! The board over OpenSDA: probe discovery, the P&E GDB server as a child, and flashing.

use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

pub const SERVER: &str = "opensda-server";
pub const FLASHER: &str = "opensda";
pub const OBJCOPY: &str = "powerpc-unknown-eabi-llvm-objcopy";
pub const DEFAULT_DEVICE: &str = "MPC5744P";
pub const DEFAULT_PORT: u16 = 7224;
pub const DEFAULT_SPEED_KHZ: u32 = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// The -PORT value: the probe serial number.
    pub id: String,
    /// Text after the semicolon, e.g. "USB1 : OpenSDA (51746E56)".
    pub label: String,
}

/// Purpose: Read probes from opensda-server -showhardware, one entry per probe.
/// Rationale: The server lists each probe twice, by serial and by USBn; the second is marked [DUPLICATE].
/// Reference: Req: IRS-014, plans/20261223_231351_opensda-flash-and-probe-target.md
pub fn parse_hardware(text: &str) -> Vec<Probe> {
    let mut out: Vec<Probe> = Vec::new();
    for line in text.lines().map(str::trim) {
        if !line.starts_with("-INTERFACE=OPENSDA") || line.contains("[DUPLICATE]") {
            continue;
        }
        let Some(id) = line.split_whitespace().find_map(|w| w.strip_prefix("-PORT=")) else { continue };
        let label = line.split_once(';').map(|(_, l)| l.trim()).unwrap_or(id);
        let label = label.split('[').next().unwrap_or(label).trim().to_string();
        if !out.iter().any(|p| p.id == id) {
            out.push(Probe { id: id.to_string(), label });
        }
    }
    out
}

/// Purpose: List the connected probes.
/// Reference: Req: SSS-081, plans/20261223_231351_opensda-flash-and-probe-target.md
pub fn list_probes(server: &Path) -> Result<Vec<Probe>, String> {
    let out = Command::new(server)
        .arg("-showhardware")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", server.display()))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Ok(parse_hardware(&text))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardConfig {
    pub probe: String,
    pub device: String,
    pub port: u16,
    pub speed_khz: u32,
    pub attach_only: bool,
    pub extra_args: Vec<String>,
}

/// Purpose: The opensda-server arguments for a debug session.
/// Rationale: -singlesession makes the server exit when LLDB disconnects.
/// Reference: Req: IRS-014, plans/20261223_231351_opensda-flash-and-probe-target.md
/// Reference: Req: SSS-083, plans/20261223_231351_opensda-flash-and-probe-target.md
pub fn server_args(cfg: &BoardConfig) -> Vec<String> {
    let mut v = vec![
        "-startserver".into(),
        "-singlesession".into(),
        "-interface=OPENSDA".into(),
        format!("-port={}", cfg.probe),
        format!("-device={}", cfg.device),
        format!("-serverport={}", cfg.port),
        format!("-speed={}", cfg.speed_khz),
    ];
    if cfg.attach_only {
        v.push("-attachonly".into());
    }
    v.extend(cfg.extra_args.iter().cloned());
    v
}

/// Purpose: The opensda flash arguments.
/// Reference: Req: IRS-015, plans/20261223_231351_opensda-flash-and-probe-target.md
pub fn flash_args(cfg: &BoardConfig, hex: &Path) -> Vec<String> {
    let mut v = vec![
        "flash".into(),
        hex.display().to_string(),
        "--verify".into(),
        "-d".into(),
        cfg.device.clone(),
        "-p".into(),
        cfg.port.to_string(),
        format!("--server-arg=-port={}", cfg.probe),
        format!("--server-arg=-speed={}", cfg.speed_khz),
    ];
    v.extend(cfg.extra_args.iter().map(|a| format!("--server-arg={a}")));
    v
}

/// Spawn with stdout and stderr joined, read line by line into a channel; dies with Periscope.
fn spawn_joined(bin: &Path, argv: &[String], tx: Sender<String>) -> std::io::Result<Child> {
    let (read, write) = std::io::pipe()?;
    let mut cmd = Command::new(bin);
    /* Purpose: Kill the child when Periscope dies, so it never keeps the probe or the port.
     * Reference: Req: SSS-082, plans/20261223_231351_opensda-flash-and-probe-target.md */
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let child = cmd
        .args(argv)
        .stdin(Stdio::null())
        .stdout(write.try_clone()?)
        .stderr(write)
        .spawn()
        .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", bin.display())))?;
    drop(cmd);
    thread::Builder::new().name("opensda-reader".into()).spawn(move || read_lines(read, tx))?;
    Ok(child)
}

fn read_lines(read: impl Read, tx: Sender<String>) {
    for line in BufReader::new(read).lines().map_while(Result::ok) {
        if tx.send(line).is_err() {
            break;
        }
    }
}

pub struct Server {
    child: Child,
    pub output: Receiver<String>,
    pub command_line: String,
}

impl Server {
    /// Purpose: Start the GDB server for a board session.
    /// Reference: Req: SSS-082, plans/20261223_231351_opensda-flash-and-probe-target.md
    pub fn spawn(server: &Path, cfg: &BoardConfig) -> std::io::Result<Self> {
        let argv = server_args(cfg);
        let (tx, output) = mpsc::channel();
        let child = spawn_joined(server, &argv, tx)?;
        Ok(Self { child, output, command_line: format!("{} {}", server.display(), argv.join(" ")) })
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

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Lines from a flash job, then one Done with the result.
pub enum FlashEvent {
    Line(String),
    Done(Result<(), String>),
}

/// Purpose: Convert the ELF to hex and program it, in a thread, streaming the output.
/// Rationale: The hex is made from the ELF every time so it can never be older than the ELF being debugged.
/// Reference: Req: SSS-084, plans/20261223_231351_opensda-flash-and-probe-target.md
/// Reference: Req: IRS-015, plans/20261223_231351_opensda-flash-and-probe-target.md
pub fn flash(objcopy: PathBuf, flasher: PathBuf, elf: PathBuf, cfg: BoardConfig) -> Receiver<FlashEvent> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = flash_job(&objcopy, &flasher, &elf, &cfg, &tx);
        let _ = tx.send(FlashEvent::Done(result));
    });
    rx
}

fn flash_job(objcopy: &Path, flasher: &Path, elf: &Path, cfg: &BoardConfig, tx: &Sender<FlashEvent>) -> Result<(), String> {
    let stem = elf.file_stem().unwrap_or_default().to_string_lossy();
    let hex = std::env::temp_dir().join(format!("periscope-{}-{stem}.hex", std::process::id()));
    let result = convert_and_flash(objcopy, flasher, elf, &hex, cfg, tx);
    let _ = std::fs::remove_file(&hex);
    result
}

fn convert_and_flash(objcopy: &Path, flasher: &Path, elf: &Path, hex: &Path, cfg: &BoardConfig, tx: &Sender<FlashEvent>) -> Result<(), String> {
    let say = |l: String| {
        let _ = tx.send(FlashEvent::Line(l));
    };
    let conv = [ "-O".to_string(), "ihex".into(), elf.display().to_string(), hex.display().to_string() ];
    say(format!("$ {} {}", objcopy.display(), conv.join(" ")));
    let out = Command::new(objcopy).args(&conv).output().map_err(|e| format!("{}: {e}", objcopy.display()))?;
    String::from_utf8_lossy(&out.stderr).lines().for_each(|l| say(l.to_string()));
    if !out.status.success() {
        return Err(format!("llvm-objcopy failed: {}", out.status));
    }
    let argv = flash_args(cfg, hex);
    say(format!("$ {} {}", flasher.display(), argv.join(" ")));
    let (ltx, lrx) = mpsc::channel();
    let mut child = spawn_joined(flasher, &argv, ltx).map_err(|e| e.to_string())?;
    for l in lrx {
        say(l);
    }
    let st = child.wait().map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err(format!("opensda flash failed: {st}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "P&E GDB Server for Power devices, Version 6.51.00.00
Command line arguments: -showhardware
-INTERFACE=OPENSDA        -PORT=51746E56                 ; USB1 : OpenSDA (51746E56)[PortNum=181]
-INTERFACE=OPENSDA        -PORT=USB1                     ; USB1 : OpenSDA (51746E56)[PortNum=181][DUPLICATE]
";

    fn cfg(attach_only: bool) -> BoardConfig {
        BoardConfig {
            probe: "51746E56".into(),
            device: "MPC5744P".into(),
            port: 7224,
            speed_khz: 5000,
            attach_only,
            extra_args: vec![],
        }
    }

    /// Purpose: Verify probe parsing skips duplicates.
    /// Reference: Req: TP-006, plans/20261223_231351_opensda-flash-and-probe-target.md
    #[test]
    fn probes() {
        assert_eq!(parse_hardware(SAMPLE), vec![Probe { id: "51746E56".into(), label: "USB1 : OpenSDA (51746E56)".into() }]);
        assert!(parse_hardware("no hardware").is_empty());
    }

    /// Purpose: Verify the server and flash command lines.
    /// Reference: Req: TP-006, plans/20261223_231351_opensda-flash-and-probe-target.md
    #[test]
    fn command_lines() {
        assert_eq!(
            server_args(&cfg(false)).join(" "),
            "-startserver -singlesession -interface=OPENSDA -port=51746E56 -device=MPC5744P -serverport=7224 -speed=5000"
        );
        assert!(server_args(&cfg(true)).contains(&"-attachonly".to_string()));
        assert_eq!(
            flash_args(&cfg(false), Path::new("/t/a.hex")).join(" "),
            "flash /t/a.hex --verify -d MPC5744P -p 7224 --server-arg=-port=51746E56 --server-arg=-speed=5000"
        );
    }
}
