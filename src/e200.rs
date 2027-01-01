//! In-process DEVKIT-MPC5744P session: load the ELF, hold at reset, serve GDB remote, decode UART.

use e200_debug::gdb::{GdbStub, Status};
use e200_debug::Firmware;
use sim_board::Bench;
use sim_mcu::control::*;
use sim_nets::Logic;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const BOARD: &str = "DEVKIT-MPC5744P-rev-E1";
pub const DEVICE: &str = "dut";
pub const UART_PINS: [&str; 2] = ["dut.PB2", "dut.PD9"];
const UART_BAUDS: [u32; 5] = [115200, 19200, 9600, 38400, 57600];
const SECOND_PS: u64 = 1_000_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct E200Config {
    pub elf: PathBuf,
    pub gdb_port: u16,
}

/// Purpose: Debug configuration for an in-process DEVKIT-MPC5744P session.
/// Rationale: Debugger writes need strict mode off; Functional fidelity matches the e200-sim gdb default.
/// Reference: Req: IRS-010, plans/20261231_211712_embed-e200-rs-emulator.md
/// Reference: Req: SSS-010, plans/20261231_211712_embed-e200-rs-emulator.md
pub fn sim_config() -> SimConfig {
    SimConfig {
        devices: vec![DeviceConfig {
            name: DEVICE.into(),
            device: "MPC5744P".into(),
            revision: String::new(),
            package: None,
            board: Some(BOARD.into()),
            jumpers: vec![],
            watchdog: true,
            crystals: vec![],
            environment: vec![],
            lockstep: Default::default(),
        }],
        fidelity: Fidelity::Functional,
        strict: false,
        allow_unmodeled: vec![],
        limits: Limits::default(),
    }
}

pub struct E200 {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    ended: Arc<AtomicBool>,
    pub output: Receiver<String>,
    pub command_line: String,
}

impl E200 {
    /// Purpose: Start the bench halted at reset and listen for LLDB on the gdb port.
    /// Reference: Req: SSS-010, plans/20261231_211712_embed-e200-rs-emulator.md
    /// Reference: Req: IRS-010, plans/20261231_211712_embed-e200-rs-emulator.md
    pub fn spawn(cfg: &E200Config) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", cfg.gdb_port))?;
        listener.set_nonblocking(true)?;
        let (tx, output) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let elf = cfg.elf.clone();
        let port = cfg.gdb_port;
        let stop_t = stop.clone();
        let ended_t = ended.clone();
        let thread = thread::Builder::new().name("e200-sim".into()).spawn(move || {
            if let Err(e) = run_session(&elf, listener, &stop_t, &tx) {
                let _ = tx.send(format!("e200-rs: {e}"));
            }
            ended_t.store(true, Ordering::Relaxed);
        })?;
        let command_line = format!("e200-rs {BOARD} {} gdb-remote 127.0.0.1:{port}", cfg.elf.display());
        Ok(Self { stop, thread: Some(thread), ended, output, command_line })
    }

    /// None while running, else how it ended.
    pub fn exit_status(&mut self) -> Option<String> {
        if self.ended.load(Ordering::Relaxed) {
            Some("e200-rs session ended".into())
        } else {
            None
        }
    }
}

/// Purpose: End the simulator thread so the gdb port is free for the next Run.
/// Reference: Req: SSS-014, plans/20261231_211712_embed-e200-rs-emulator.md
impl Drop for E200 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run_session(
    elf: &Path,
    listener: TcpListener,
    stop: &AtomicBool,
    tx: &mpsc::Sender<String>,
) -> Result<(), String> {
    let bytes = std::fs::read(elf).map_err(|e| format!("{}: {e}", elf.display()))?;
    let firmware = Firmware::parse(&bytes).map_err(|e| e.to_string())?;
    let mut bench = Bench::new(sim_config()).map_err(|e| e.to_string())?;
    bench.load(DEVICE, &firmware.image, BootMode::BootHeader).map_err(|e| e.to_string())?;
    bench.skip_idle(true);
    bench.capture(&UART_PINS.iter().map(|s| (*s).to_string()).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    let _ = tx.send(format!("loaded {} halted at reset", elf.display()));

    let mut uart = UartCapture::new(bench.channels());
    let mut edge_cursor = 0u64;

    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                serve_one(stream, &mut bench, stop, tx, &mut uart, &mut edge_cursor)?;
                return Ok(());
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn serve_one(
    mut socket: TcpStream,
    bench: &mut Bench,
    stop: &AtomicBool,
    tx: &mpsc::Sender<String>,
    uart: &mut UartCapture,
    edge_cursor: &mut u64,
) -> Result<(), String> {
    socket.set_nodelay(true).map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(Duration::from_millis(20))).map_err(|e| e.to_string())?;
    let mut stub = GdbStub::new(bench, DEVICE).map_err(|e| e.to_string())?;
    let mut buffer = [0; 4096];
    let _ = tx.send("gdb stub attached".into());
    while !stop.load(Ordering::Relaxed) && matches!(stub.status(), Status::Stopped | Status::Running) {
        socket.set_nonblocking(stub.status() == Status::Running).map_err(|e| e.to_string())?;
        let input = match socket.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => &buffer[..n],
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => &[],
            Err(e) => return Err(e.to_string()),
        };
        let mut output = stub.receive(bench, input);
        output.extend(stub.poll(bench));
        drain_uart(bench, uart, edge_cursor, tx);
        if !output.is_empty() {
            socket.write_all(&output).map_err(|e| e.to_string())?;
        }
    }
    stub.release(bench);
    drain_uart(bench, uart, edge_cursor, tx);
    Ok(())
}

fn drain_uart(bench: &Bench, uart: &mut UartCapture, cursor: &mut u64, tx: &mpsc::Sender<String>) {
    loop {
        let batch = bench.edges(*cursor, 1024);
        if batch.edges.is_empty() {
            *cursor = batch.next;
            break;
        }
        *cursor = batch.next;
        for edge in batch.edges {
            for line in uart.push(edge.channel, edge.time.0, high(edge.logic)) {
                let _ = tx.send(line);
            }
        }
        if batch.next == *cursor {
            break;
        }
    }
    uart.flush_at(bench.now().0, tx);
}

fn high(logic: Logic) -> Option<bool> {
    match logic {
        Logic::High => Some(true),
        Logic::Low => Some(false),
        Logic::HighZ | Logic::Unknown => None,
    }
}

struct UartCapture {
    names: Vec<String>,
    decoders: Vec<UartDecoder>,
}

impl UartCapture {
    fn new(channels: &[String]) -> Self {
        Self {
            names: channels.to_vec(),
            decoders: channels.iter().map(|_| UartDecoder::new()).collect(),
        }
    }

    fn push(&mut self, channel: u32, time_ps: u64, high: Option<bool>) -> Vec<String> {
        let i = channel as usize;
        let Some(high) = high else { return vec![] };
        let Some(dec) = self.decoders.get_mut(i) else { return vec![] };
        let mut lines = vec![];
        for b in dec.push(time_ps, high) {
            if b == b'\n' || b == b'\r' {
                if !dec.line.is_empty() {
                    let pin = self.names.get(i).map(String::as_str).unwrap_or("uart");
                    lines.push(format!("{pin}: {}", dec.line));
                    dec.line.clear();
                }
            } else if b.is_ascii_graphic() || b == b' ' || b == b'\t' {
                dec.line.push(b as char);
            }
        }
        lines
    }

    fn flush_at(&mut self, now: u64, tx: &mpsc::Sender<String>) {
        for i in 0..self.decoders.len() {
            let bytes = self.decoders[i].decode_ready(now);
            for b in bytes {
                if b == b'\n' || b == b'\r' {
                    if !self.decoders[i].line.is_empty() {
                        let pin = self.names.get(i).map(String::as_str).unwrap_or("uart");
                        let _ = tx.send(format!("{pin}: {}", self.decoders[i].line));
                        self.decoders[i].line.clear();
                    }
                } else if b.is_ascii_graphic() || b == b' ' || b == b'\t' {
                    self.decoders[i].line.push(b as char);
                }
            }
        }
    }
}

/// Incremental 8N1 receiver. Baud is chosen from UART_BAUDS after the first valid frame.
///
/// Purpose: Turn captured TX pin edges into characters for the Target tab.
/// Reference: Req: SSS-012, plans/20261231_211712_embed-e200-rs-emulator.md
pub struct UartDecoder {
    baud: Option<u32>,
    high: bool,
    edges: Vec<(u64, bool)>,
    consumed: usize,
    line: String,
}

impl UartDecoder {
    pub fn new() -> Self {
        Self { baud: None, high: true, edges: vec![(0, true)], consumed: 0, line: String::new() }
    }

    pub fn push(&mut self, time_ps: u64, high: bool) -> Vec<u8> {
        if self.edges.last().is_some_and(|(_, h)| *h == high) {
            self.high = high;
            return vec![];
        }
        self.high = high;
        self.edges.push((time_ps, high));
        self.decode_ready(time_ps)
    }

    pub fn flush(&mut self) -> Vec<u8> {
        self.decode_ready(u64::MAX)
    }

    fn decode_ready(&mut self, now: u64) -> Vec<u8> {
        let mut out = vec![];
        loop {
            let Some(start_i) = self.next_start() else { break };
            let start = self.edges[start_i].0;
            let baud = match self.baud {
                Some(b) => b,
                None => match detect_baud(&self.edges, now) {
                    Some(b) => {
                        self.baud = Some(b);
                        b
                    }
                    None => break,
                },
            };
            let bit = SECOND_PS / u64::from(baud);
            let frame_end = start.saturating_add(bit.saturating_mul(10));
            if now < frame_end && self.edges.last().is_some_and(|(t, _)| *t < frame_end) {
                break;
            }
            match sample_frame(&self.edges, start, bit) {
                Some(byte) => {
                    out.push(byte);
                    self.consumed = start_i + 1;
                    self.drop_before(start.saturating_add(bit.saturating_mul(9)));
                }
                None => {
                    self.consumed = start_i + 1;
                }
            }
        }
        out
    }

    fn next_start(&self) -> Option<usize> {
        self.edges.iter().enumerate().skip(self.consumed).find_map(|(i, (_, high))| {
            if i == 0 {
                return None;
            }
            let prev = self.edges[i - 1].1;
            if prev && !*high { Some(i) } else { None }
        })
    }

    fn drop_before(&mut self, time_ps: u64) {
        if self.edges.len() < 4 {
            return;
        }
        let keep_from = self.edges.iter().position(|(t, _)| *t >= time_ps).unwrap_or(0).saturating_sub(1);
        if keep_from > 0 {
            self.edges.drain(..keep_from);
            self.consumed = self.consumed.saturating_sub(keep_from);
        }
    }
}

fn detect_baud(edges: &[(u64, bool)], now: u64) -> Option<u32> {
    let start = edges.iter().enumerate().find_map(|(i, (_, high))| {
        if i == 0 {
            None
        } else if edges[i - 1].1 && !*high {
            Some(edges[i].0)
        } else {
            None
        }
    })?;
    let mut best = None;
    let mut best_score = 0usize;
    for baud in UART_BAUDS {
        let bit = SECOND_PS / u64::from(baud);
        if now < start.saturating_add(bit.saturating_mul(10).saturating_mul(8)) {
            continue;
        }
        let bytes = decode_uart_edges(edges, baud);
        let score = bytes.iter().filter(|b| b.is_ascii_graphic() || **b == b' ' || **b == b'\n' || **b == b'\r').count();
        if score > best_score {
            best_score = score;
            best = Some(baud);
        }
    }
    if best_score >= 2 { best } else { None }
}

fn sample_frame(edges: &[(u64, bool)], start: u64, bit: u64) -> Option<u8> {
    if level_at(edges, start.saturating_add(bit / 2))? {
        return None;
    }
    let mut byte = 0u8;
    for i in 0..8 {
        let at = start.saturating_add(bit / 2).saturating_add(bit.saturating_mul(i + 1));
        if level_at(edges, at)? {
            byte |= 1 << i;
        }
    }
    let stop = start.saturating_add(bit / 2).saturating_add(bit.saturating_mul(9));
    if !level_at(edges, stop)? {
        return None;
    }
    Some(byte)
}

fn level_at(edges: &[(u64, bool)], time_ps: u64) -> Option<bool> {
    let mut level = edges.first()?.1;
    for (t, high) in edges {
        if *t > time_ps {
            break;
        }
        level = *high;
    }
    Some(level)
}

/// Purpose: Decode a complete edge list, for unit tests of the UART receiver.
/// Reference: Req: TP-002, plans/20261231_211712_embed-e200-rs-emulator.md
pub fn decode_uart_edges(edges: &[(u64, bool)], baud: u32) -> Vec<u8> {
    let bit = SECOND_PS / u64::from(baud);
    let mut out = vec![];
    let mut i = 1;
    while i < edges.len() {
        if edges[i - 1].1 && !edges[i].1 {
            if let Some(b) = sample_frame(edges, edges[i].0, bit) {
                out.push(b);
                let end = edges[i].0.saturating_add(bit.saturating_mul(9));
                while i < edges.len() && edges[i].0 < end {
                    i += 1;
                }
                continue;
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: The debug bench uses the board, no strict mode, Functional fidelity and the watchdog.
    /// Reference: Req: TP-002, plans/20261231_211712_embed-e200-rs-emulator.md
    /// Reference: Req: IRS-010, plans/20261231_211712_embed-e200-rs-emulator.md
    #[test]
    fn debug_sim_config() {
        let cfg = sim_config();
        assert!(!cfg.strict);
        assert_eq!(cfg.fidelity, Fidelity::Functional);
        assert_eq!(cfg.devices[0].board.as_deref(), Some(BOARD));
        assert!(cfg.devices[0].watchdog);
        assert_eq!(cfg.devices[0].name, DEVICE);
    }

    fn edges_for(bytes: &[u8], baud: u32) -> Vec<(u64, bool)> {
        let bit = SECOND_PS / u64::from(baud);
        let mut t = 0u64;
        let mut high = true;
        let mut edges = vec![(0, true)];
        let push = |t: &mut u64, high: &mut bool, next: bool, edges: &mut Vec<(u64, bool)>| {
            if *high != next {
                edges.push((*t, next));
                *high = next;
            }
            *t = t.saturating_add(bit);
        };
        for &b in bytes {
            push(&mut t, &mut high, false, &mut edges);
            for i in 0..8 {
                push(&mut t, &mut high, b & (1 << i) != 0, &mut edges);
            }
            push(&mut t, &mut high, true, &mut edges);
        }
        edges.push((t.saturating_add(bit), true));
        edges
    }

    /// Purpose: A synthetic 8N1 edge list at 115200 and 19200 becomes the original text.
    /// Reference: Req: TP-002, plans/20261231_211712_embed-e200-rs-emulator.md
    /// Reference: Req: SSS-012, plans/20261231_211712_embed-e200-rs-emulator.md
    #[test]
    fn uart_decoder_synthetic_edges() {
        let text = b"Hi\n";
        let edges = edges_for(text, 115200);
        assert_eq!(decode_uart_edges(&edges, 115200), text);
        let edges = edges_for(b"UART", 19200);
        assert_eq!(decode_uart_edges(&edges, 19200), b"UART");
        let mut live = UartDecoder::new();
        let mut got = vec![];
        for (t, high) in edges_for(b"OK\n", 115200) {
            got.extend(live.push(t, high));
        }
        got.extend(live.flush());
        assert_eq!(got, b"OK\n");
        assert_eq!(decode_uart_edges(&edges_for(text, 115200), 115200), text);
    }

    /// Purpose: Running the UART example must produce edges on PD9 that decode to the banner.
    /// Reference: Req: TP-017, plans/20261231_211712_embed-e200-rs-emulator.md
    #[test]
    fn uart_edges_from_firmware() {
        let elf = Path::new("/projects/DEVKIT-MPC5744P-Examples/examples/communication/LINFlexD_UART_MPC5744P/LINFlexD_UART_MPC5744P.elf");
        if !elf.exists() {
            return;
        }
        let firmware = Firmware::parse(&std::fs::read(elf).unwrap()).unwrap();
        let mut bench = Bench::new(sim_config()).unwrap();
        bench.load(DEVICE, &firmware.image, BootMode::BootHeader).unwrap();
        let channels = bench.capture(&["dut.PD9".into()]).unwrap();
        let _ = channels;
        let mut cursor = 0u64;
        let mut edges = vec![(0u64, true)];
        for _ in 0..50 {
            bench.run_until(sim_kernel::SimTime(bench.now().0 + 1_000_000_000)).unwrap();
            let batch = bench.edges(cursor, 4096);
            cursor = batch.next;
            for e in batch.edges {
                if let Some(h) = high(e.logic) {
                    edges.push((e.time.0, h));
                }
            }
        }
        let text = decode_uart_edges(&edges, 19200);
        let s = String::from_utf8_lossy(&text);
        assert!(edges.len() > 2, "no PD9 edges: {}", edges.len());
        assert!(s.contains("UART test"), "decoded {s:?} from {} edges", edges.len());
        let mut live = UartDecoder::new();
        let mut got = Vec::new();
        for (t, high) in &edges {
            got.extend(live.push(*t, *high));
        }
        got.extend(live.flush());
        let live_s = String::from_utf8_lossy(&got);
        assert!(live_s.contains("UART test"), "live decoded {live_s:?}");
    }
}
