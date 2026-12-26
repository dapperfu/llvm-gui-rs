//! The call-stack frame shown by Periscope, filled from SBFrame fields.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub index: u32,
    pub pc: u64,
    pub function: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}
