//! Mechanism only: run the LLDB command line on pipes and split its output
//! into per-command results and asynchronous process events. What to send and
//! how to read the results is the debugger's policy.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

const SYNC: &str = "# PERISCOPE-SYNC ";
const ECHO: &str = "(lldb) ";

/// Frame format that prints full source paths, so frames can be opened.
pub const FRAME_FORMAT: &str = "frame #${frame.index}: ${frame.pc}{ ${module.file.basename}{`${function.name}}}{ at ${line.file.fullpath}:${line.number}}\\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    Resuming,
    Stopped,
    Exited(String),
}

#[derive(Debug, Clone)]
pub enum Event {
    /// Output of one command, complete.
    Output { id: u64, cmd: String, text: String },
    /// Asynchronous change of the target's state.
    Process(ProcessEvent),
    /// Every line LLDB printed, for the console.
    Line(String),
    /// LLDB itself ended.
    Ended(String),
}

pub struct Session {
    stdin: ChildStdin,
    child: Child,
    next_id: u64,
    pending: Arc<Mutex<VecDeque<(u64, String)>>>,
    pub events: Receiver<Event>,
}

/// Purpose: Recognise LLDB's asynchronous process state lines.
/// Reference: Req: IRS-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn process_event(line: &str) -> Option<ProcessEvent> {
    let rest = line.strip_prefix("Process ")?;
    let (pid, what) = rest.split_once(' ')?;
    if !pid.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if what.starts_with("resuming") {
        Some(ProcessEvent::Resuming)
    } else if what.starts_with("stopped") {
        Some(ProcessEvent::Stopped)
    } else if what.starts_with("exited") || what.starts_with("detached") {
        Some(ProcessEvent::Exited(what.to_string()))
    } else {
        None
    }
}

/// Purpose: Split the joined output stream into command results and events.
/// Rationale: LLDB echoes every line it reads as "(lldb) LINE", so the echo of our sync comment closes the previous command; this needs no prompt detection and no timing.
/// Assumptions: Commands are answered in the order they were written.
/// Reference: Req: SSS-020, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: IRS-002, plans/20261223_114633_periscope-egui-lldb-frontend.md
fn reader(
    out: impl std::io::Read,
    tx: Sender<Event>,
    pending: Arc<Mutex<VecDeque<(u64, String)>>>,
) {
    let mut text = String::new();
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        if let Some(echo) = line.strip_prefix(ECHO) {
            if let Some(id) = echo.strip_prefix(SYNC).and_then(|n| n.trim().parse::<u64>().ok()) {
                let cmd = {
                    let mut q = pending.lock().unwrap();
                    while q.front().is_some_and(|(i, _)| *i < id) {
                        q.pop_front();
                    }
                    q.pop_front().map(|(_, c)| c).unwrap_or_default()
                };
                let _ = tx.send(Event::Output { id, cmd, text: std::mem::take(&mut text) });
                continue;
            }
            text.clear();
            let _ = tx.send(Event::Line(line.clone()));
            continue;
        }
        if let Some(ev) = process_event(&line) {
            let _ = tx.send(Event::Process(ev));
        }
        text.push_str(&line);
        text.push('\n');
        let _ = tx.send(Event::Line(line));
    }
    let _ = tx.send(Event::Ended("LLDB exited".into()));
}

impl Session {
    /// Purpose: Start LLDB with one joined output pipe and the start-up settings.
    /// Rationale: Joining stdout and stderr keeps error lines in order with the command that caused them.
    /// Reference: Req: IRS-001, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: IRS-004, plans/20261223_114633_periscope-egui-lldb-frontend.md
    /// Reference: Req: SSS-022, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn spawn(lldb: &Path) -> std::io::Result<Self> {
        let (read, write) = std::io::pipe()?;
        let mut cmd = Command::new(lldb);
        /* Purpose: Kill LLDB when Periscope dies without running destructors.
         * Reference: Req: SSS-014, plans/20261223_114633_periscope-egui-lldb-frontend.md */
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = cmd
            .arg("--no-use-colors")
            .stdin(Stdio::piped())
            .stdout(write.try_clone()?)
            .stderr(write)
            .spawn()
            .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", lldb.display())))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let (tx, events) = mpsc::channel();
        let pending = Arc::new(Mutex::new(VecDeque::new()));
        let p = pending.clone();
        thread::Builder::new().name("lldb-reader".into()).spawn(move || reader(read, tx, p))?;
        let mut s = Self { stdin, child, next_id: 1, pending, events };
        for cmd in [
            "settings set use-color false".to_string(),
            "settings set stop-line-count-before 0".to_string(),
            "settings set stop-line-count-after 0".to_string(),
            "settings set stop-disassembly-display never".to_string(),
            format!("settings set frame-format \"{FRAME_FORMAT}\""),
        ] {
            s.send(&cmd)?;
        }
        Ok(s)
    }

    /// Send one command; its result arrives as Event::Output with the returned id.
    pub fn send(&mut self, cmd: &str) -> std::io::Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let cmd = cmd.replace('\n', " ");
        self.pending.lock().unwrap().push_back((id, cmd.clone()));
        write!(self.stdin, "{cmd}\n{SYNC}{id}\n")?;
        self.stdin.flush()?;
        Ok(id)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "quit");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_events() {
        assert_eq!(process_event("Process 1 stopped"), Some(ProcessEvent::Stopped));
        assert_eq!(process_event("Process 1 resuming"), Some(ProcessEvent::Resuming));
        assert!(matches!(process_event("Process 1 exited with status = 0"), Some(ProcessEvent::Exited(_))));
        assert_eq!(process_event("Processing x"), None);
    }

    /// Purpose: Verify command framing on recorded LLDB output.
    /// Reference: Req: TP-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn framing() {
        let raw = "(lldb) continue\nProcess 1 resuming\n(lldb) # PERISCOPE-SYNC 1\nProcess 1 stopped\n(lldb) bt\nframe #0: 0x1\n(lldb) # PERISCOPE-SYNC 2\n";
        let (tx, rx) = mpsc::channel();
        let pending = Arc::new(Mutex::new(VecDeque::from([(1, "continue".into()), (2, "bt".into())])));
        reader(raw.as_bytes(), tx, pending);
        let ev: Vec<Event> = rx.try_iter().collect();
        let outs: Vec<(u64, String, String)> = ev
            .iter()
            .filter_map(|e| match e {
                Event::Output { id, cmd, text } => Some((*id, cmd.clone(), text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(outs[0], (1, "continue".into(), "Process 1 resuming\n".into()));
        assert_eq!(outs[1], (2, "bt".into(), "frame #0: 0x1\n".into()));
        let procs = ev.iter().filter(|e| matches!(e, Event::Process(_))).count();
        assert_eq!(procs, 2);
    }
}
