//! Disassembly with llvm-objdump, which decodes VLE where LLDB 24 does not.

use std::path::Path;
use std::process::Command;

/// Purpose: Disassemble the function holding the PC, interleaved with source.
/// Rationale: LLDB prints <unknown> for most VLE instructions; llvm-objdump from the same toolchain decodes them. Disassembling by symbol starts on an instruction boundary, which a raw address window cannot promise for 16/32-bit VLE.
/// Constraints: Falls back to a 256-byte window when the function is unknown.
/// Reference: Req: SSS-040, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: IRS-030, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn disassemble(objdump: &Path, elf: &Path, function: Option<&str>, pc: u64) -> Result<String, String> {
    let mut cmd = Command::new(objdump);
    cmd.args(["-d", "-S", "-l", "--no-show-raw-insn"]);
    match function.filter(|f| !f.is_empty() && !f.contains(' ')) {
        Some(f) => {
            cmd.arg(format!("--disassemble-symbols={f}"));
        }
        None => {
            let start = pc.saturating_sub(64) & !1;
            cmd.arg(format!("--start-address=0x{start:x}"));
            cmd.arg(format!("--stop-address=0x{:x}", pc + 192));
        }
    }
    let out = cmd.arg(elf).output().map_err(|e| format!("{}: {e}", objdump.display()))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // Drop the file header lines before the first section.
    Ok(text.lines().skip_while(|l| !l.starts_with("Disassembly")).skip(1).collect::<Vec<_>>().join("\n"))
}

/// The prefix objdump prints for the instruction at `pc`.
pub fn pc_marker(pc: u64) -> String {
    format!("{pc:x}:")
}
