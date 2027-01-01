//! Mechanism only: run the LLDB SB API worker and split its JSON lines into
//! per-request results and asynchronous process events.

use crate::lldb::parse::Frame;
use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const WORKER: &str = include_str!("worker.py");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    Resuming,
    Stopped,
    Exited(String),
}

#[derive(Debug, Clone)]
pub enum Event {
    /// Result of one request, complete.
    Output { id: u64, cmd: String, text: String, ok: bool, data: Reply },
    /// Asynchronous change of the target's state.
    Process(ProcessEvent),
    /// Every line the worker printed, for the console.
    Line(String),
    /// The worker itself ended.
    Ended(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    #[serde(rename = "breakpoint")]
    pub breakpoint: Option<u32>,
    #[serde(default)]
    pub locations: Option<u32>,
    #[serde(default)]
    pub frames: Vec<FrameDto>,
    #[serde(default)]
    pub registers: Option<String>,
    #[serde(default)]
    pub locals: Option<String>,
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub expr: Option<String>,
    #[serde(default)]
    #[serde(rename = "type")]
    pub type_name: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub length: Option<u32>,
    #[serde(default)]
    pub center: Option<i64>,
    #[serde(default)]
    pub items: Vec<ArrayItem>,
    #[serde(default)]
    pub children: Vec<InspectChild>,
}

/// One element of an array hover window.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ArrayItem {
    #[serde(default)]
    pub index: i64,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub highlight: bool,
}

/// One field or pointee shown under a struct or pointer hover.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct InspectChild {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FrameDto {
    pub index: u32,
    pub pc: u64,
    pub function: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}

impl FrameDto {
    pub fn to_frame(&self) -> Frame {
        Frame {
            index: self.index,
            pc: self.pc,
            function: self.function.clone(),
            file: self.file.clone(),
            line: self.line,
        }
    }
}

pub struct Session {
    stdin: ChildStdin,
    child: Child,
    _kill: crate::child::KillJob,
    next_id: u64,
    pub events: Receiver<Event>,
    worker_path: PathBuf,
}

fn has_lldb(dir: &Path) -> bool {
    dir.join("lldb").is_dir() || dir.join("lldb").with_extension("py").is_file()
}

/// Purpose: Find the LLDB Python bindings and libraries of the toolchain.
/// Rationale: Linux packages put the bindings under lib/llvm; the Windows toolchain keeps liblldb.dll in bin and may ship its own Python.
/// Reference: Req: IRS-001, plans/20261231_202833_github-actions-deb-and-windows-exe.md
/// Reference: Req: SSS-074, plans/20261231_202833_github-actions-deb-and-windows-exe.md
fn python_paths(toolchain: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let mut candidates = Vec::new();
    let linux_base = toolchain.join("lib/llvm/local/lib");
    if let Ok(entries) = std::fs::read_dir(&linux_base) {
        for e in entries.flatten() {
            candidates.push(e.path().join("dist-packages"));
        }
    }
    candidates.push(toolchain.join("python/Lib/site-packages"));
    candidates.push(toolchain.join("lib/site-packages"));
    candidates.push(toolchain.join("bin"));
    let bindings = candidates.into_iter().find(|p| has_lldb(p)).ok_or_else(|| {
        let msg = format!(
            "LLVM with LLDB is not installed: no LLDB Python bindings in {}",
            toolchain.display()
        );
        std::io::Error::new(std::io::ErrorKind::NotFound, msg)
    })?;
    let lib = if toolchain.join("lib/llvm/lib").is_dir() {
        toolchain.join("lib/llvm/lib")
    } else {
        toolchain.join("bin")
    };
    Ok((bindings, lib))
}

fn prepend_lib_path(cmd: &mut Command, toolchain: &Path, lib_path: &Path) {
    let mut dirs = vec![toolchain.join("bin"), lib_path.to_path_buf()];
    dirs.dedup();
    #[cfg(windows)]
    {
        let mut joined = std::env::join_paths(&dirs).unwrap_or_default();
        if let Some(old) = std::env::var_os("PATH") {
            joined.push(";");
            joined.push(old);
        }
        cmd.env("PATH", joined);
    }
    #[cfg(not(windows))]
    {
        let mut joined = lib_path.as_os_str().to_os_string();
        if let Some(old) = std::env::var_os("LD_LIBRARY_PATH") {
            joined.push(":");
            joined.push(old);
        }
        cmd.env("LD_LIBRARY_PATH", joined);
    }
}

/// Purpose: Read worker JSON lines and turn them into request results or process events.
/// Reference: Req: IRS-002, plans/20261225_193609_board-hil-dual-servers.md
/// Reference: Req: IRS-003, plans/20261225_193609_board-hil-dual-servers.md
fn reader(out: impl std::io::Read, tx: Sender<Event>) {
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        let _ = tx.send(Event::Line(line.clone()));
        let Ok(reply) = serde_json::from_str::<Reply>(&line) else { continue };
        if let Some(ev) = reply.event.as_deref() {
            match ev {
                "running" => {
                    let _ = tx.send(Event::Process(ProcessEvent::Resuming));
                }
                "stopped" => {
                    let _ = tx.send(Event::Process(ProcessEvent::Stopped));
                }
                "exited" => {
                    let _ = tx.send(Event::Process(ProcessEvent::Exited(reply.why.clone().unwrap_or_else(|| "exited".into()))));
                }
                _ => {}
            }
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
            if let Some(id) = v.get("id").and_then(|n| n.as_u64()) {
                let text = reply
                    .text
                    .clone()
                    .or_else(|| reply.error.clone())
                    .unwrap_or_else(|| line.clone());
                let _ = tx.send(Event::Output {
                    id,
                    cmd: String::new(),
                    text,
                    ok: reply.ok,
                    data: reply,
                });
            }
        }
    }
    let _ = tx.send(Event::Ended("LLDB worker exited".into()));
}

impl Session {
    /// Purpose: Start the SB API worker with the toolchain Python bindings.
    /// Reference: Req: IRS-001, plans/20261225_193609_board-hil-dual-servers.md
    /// Reference: Req: SSS-022, plans/20261225_193609_board-hil-dual-servers.md
    pub fn spawn(toolchain: &Path) -> std::io::Result<Self> {
        let (py_path, lib_path) = python_paths(toolchain)?;
        /* Rationale: A program can hold several sessions, and each removes its own worker file when it ends. */
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("periscope-lldb-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let worker_path = dir.join("worker.py");
        std::fs::write(&worker_path, WORKER)?;
        let python = crate::settings::python_in(toolchain);
        let mut cmd = Command::new(&python);
        cmd.arg(&worker_path)
            .env("PYTHONPATH", &py_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        prepend_lib_path(&mut cmd, toolchain, &lib_path);
        crate::child::prepare(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            std::io::Error::new(e.kind(), format!("{}: {e}", python.display()))
        })?;
        let kill = crate::child::KillJob::attach(&child)?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let (tx, events) = mpsc::channel();
        let err_tx = tx.clone();
        thread::Builder::new().name("lldb-stderr".into()).spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = err_tx.send(Event::Line(line));
            }
        })?;
        thread::Builder::new().name("lldb-reader".into()).spawn(move || reader(stdout, tx))?;
        Ok(Self { stdin, child, _kill: kill, next_id: 1, events, worker_path })
    }

    /// Send one structured request; its result arrives as Event::Output with the returned id.
    pub fn request(&mut self, body: serde_json::Value) -> std::io::Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let mut obj = body;
        obj["id"] = serde_json::json!(id);
        writeln!(self.stdin, "{obj}")?;
        self.stdin.flush()?;
        Ok(id)
    }

    pub fn send(&mut self, cmd: &str) -> std::io::Result<u64> {
        self.request(serde_json::json!({"op": "command", "cmd": cmd}))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.request(serde_json::json!({"op": "quit"}));
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.worker_path);
        if let Some(dir) = self.worker_path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: Verify the SB API worker can start and create a target from the example ELF.
    /// Reference: Req: TP-003, plans/20261225_193609_board-hil-dual-servers.md
    #[test]
    fn worker_creates_target() {
        let elf = Path::new("/projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS/Hello_World_FreeRTOS.elf");
        if !elf.exists() {
            return;
        }
        let mut s = Session::spawn(Path::new("/opt/e200-toolchain")).expect("spawn worker");
        let id = s
            .request(serde_json::json!({"op": "create_target", "elf": elf}))
            .expect("create_target");
        let start = std::time::Instant::now();
        loop {
            if let Ok(Event::Output { id: got, ok, data, .. }) = s.events.recv_timeout(std::time::Duration::from_secs(5)) {
                if got == id {
                    assert!(ok, "create_target failed: {:?}", data.error);
                    break;
                }
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5), "timed out waiting for create_target");
        }
    }
}
