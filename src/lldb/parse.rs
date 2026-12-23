//! Policy-free readers for LLDB command output.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub index: u32,
    pub pc: u64,
    pub function: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}

fn parse_hex(s: &str) -> Option<u64> {
    u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

/// Purpose: Read one frame line printed with session::FRAME_FORMAT.
/// Rationale: The format is ours, so a plain split is enough; " at " separates the location only once it is present.
/// Reference: Req: SSS-023, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: IRS-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn parse_frame(line: &str) -> Option<Frame> {
    let rest = line.trim_start().trim_start_matches("* ").trim_start();
    let rest = rest.strip_prefix("frame #")?;
    let (index, rest) = rest.split_once(": ")?;
    let index = index.parse().ok()?;
    let (pc, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let pc = parse_hex(pc)?;
    let (symbol, location) = match rest.rsplit_once(" at ") {
        Some((s, l)) => (s, Some(l)),
        None => (rest, None),
    };
    let function = symbol.split_once('`').map(|(_, f)| f).unwrap_or(symbol).trim().to_string();
    let (file, line) = match location.and_then(|l| l.rsplit_once(':')) {
        Some((f, n)) => (Some(f.to_string()), n.trim().parse().ok()),
        None => (None, None),
    };
    Some(Frame { index, pc, function, file, line })
}

/// Purpose: Read every frame of a thread backtrace.
/// Reference: Req: SSS-044, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn parse_backtrace(text: &str) -> Vec<Frame> {
    text.lines().filter_map(parse_frame).collect()
}

/// The id LLDB gave a new breakpoint: "Breakpoint 3: where = ...".
pub fn parse_breakpoint_id(text: &str) -> Option<u32> {
    text.lines()
        .find_map(|l| l.strip_prefix("Breakpoint ")?.split_once(':')?.0.parse().ok())
}

/// Purpose: Pick out LLDB's error lines for the status bar.
/// Reference: Req: SSS-060, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn errors(text: &str) -> Vec<String> {
    text.lines().filter(|l| l.starts_with("error:")).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: Verify the parsers on recorded LLDB 24 output.
    /// Reference: Req: TP-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn backtrace() {
        let text = "* thread #1, stop reason = breakpoint 1.1\n   * frame #0: 0x0100314c Hello.elf`vTaskDelay at /p/FreeRTOS/tasks.c:2460\n     frame #1: 0x01001040 Hello.elf`IVOR4_Vector\n";
        let f = parse_backtrace(text);
        assert_eq!(f.len(), 2);
        assert_eq!(
            f[0],
            Frame { index: 0, pc: 0x0100314c, function: "vTaskDelay".into(), file: Some("/p/FreeRTOS/tasks.c".into()), line: Some(2460) }
        );
        assert_eq!(f[1].function, "IVOR4_Vector");
        assert_eq!(f[1].file, None);
    }

    #[test]
    fn breakpoint_and_errors() {
        assert_eq!(parse_breakpoint_id("Breakpoint 7: where = a`main + 38 at main.c:160:5, address = 0x1"), Some(7));
        assert_eq!(parse_breakpoint_id("error: no"), None);
        assert_eq!(errors("ok\nerror: '99' is not a currently valid breakpoint ID\n").len(), 1);
    }
}
