//! Periscope: an egui frontend for LLDB, for DEVKIT-MPC5744P firmware running
//! in the linked e200-rs board model. QEMU and OpenSDA remain selectable targets.

pub mod child;
pub mod debugger;
pub mod disasm;
/// Purpose: In-process e200-rs board model used as the default Run target.
/// Reference: plans/20261231_211712_embed-e200-rs-emulator.md
pub mod e200;
pub mod hover;
pub mod lldb;
pub mod opensda;
pub mod project;
pub mod qemu;
pub mod settings;
pub mod ui;
