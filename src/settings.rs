//! Per-folder settings (.periscope.toml) and the per-user app configuration.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = ".periscope.toml";
pub const DEFAULT_REMOTE: &str = "localhost:1234";
pub const DEFAULT_TOOLCHAIN: &str = "/opt/e200-toolchain";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub file: PathBuf,
    pub line: u32,
}

/// Purpose: Which target Run starts.
/// Reference: Req: SSS-080, plans/20261223_231351_opensda-flash-and-probe-target.md
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Qemu,
    Opensda,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathMap {
    pub from: String,
    pub to: String,
}

/// Purpose: Everything that belongs to one build folder and survives a restart.
/// Rationale: serde(default) lets older or hand-edited files load; unknown keys are ignored by default.
/// Reference: Req: SSS-050, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: IRS-020, plans/20261223_114633_periscope-egui-lldb-frontend.md
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    pub elf: Option<String>,
    pub gdb_port: u16,
    /// HOST:PORT for Session > Connect…, the gdb stub of a session Periscope did not start.
    /// Reference: Req: SSS-015, plans/20261223_160500_attach-tcp-remove-can.md
    pub remote: String,
    pub qemu_extra_args: Vec<String>,
    pub breakpoints: Vec<Breakpoint>,
    pub path_maps: Vec<PathMap>,
    pub watches: Vec<String>,
    /// OpenSDA board session and flash options.
    /// Reference: Req: SSS-050, plans/20261223_231351_opensda-flash-and-probe-target.md
    /// Reference: Req: IRS-020, plans/20261223_231351_opensda-flash-and-probe-target.md
    pub target: Target,
    pub probe: Option<String>,
    pub device: String,
    pub speed_khz: u32,
    pub server_args: Vec<String>,
    pub attach_only: bool,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            elf: None,
            gdb_port: 1234,
            remote: DEFAULT_REMOTE.into(),
            qemu_extra_args: Vec::new(),
            breakpoints: Vec::new(),
            path_maps: Vec::new(),
            watches: Vec::new(),
            target: Target::Qemu,
            probe: None,
            device: crate::opensda::DEFAULT_DEVICE.into(),
            speed_khz: crate::opensda::DEFAULT_SPEED_KHZ,
            server_args: Vec::new(),
            attach_only: false,
        }
    }
}

impl ProjectSettings {
    pub fn load(folder: &Path) -> Self {
        std::fs::read_to_string(folder.join(SETTINGS_FILE))
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(folder.join(SETTINGS_FILE), text)
    }
}

/// Purpose: Rewrite a path from the debug information to the host path.
/// Rationale: Same prefix rule as LLDB's target.source-map, so the GUI opens the file LLDB reports.
/// Reference: Req: SSS-024, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn apply_maps(maps: &[PathMap], path: &str) -> PathBuf {
    for m in maps {
        if !m.from.is_empty() {
            if let Some(rest) = path.strip_prefix(&m.from) {
                return PathBuf::from(format!("{}{}", m.to, rest));
            }
        }
    }
    PathBuf::from(path)
}

/// Purpose: Remember the last folder and toolchain between runs.
/// Reference: Req: SSS-051, plans/20261223_114633_periscope-egui-lldb-frontend.md
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub toolchain: PathBuf,
    pub last_folder: Option<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self { toolchain: PathBuf::from(DEFAULT_TOOLCHAIN), last_folder: None }
    }
}

impl AppConfig {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("periscope").join("config.toml"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path().ok_or_else(|| std::io::Error::other("no config directory"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, toml::to_string_pretty(self).map_err(std::io::Error::other)?)
    }

    pub fn tool(&self, name: &str) -> PathBuf {
        self.toolchain.join("bin").join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: Verify the settings file round trip and tolerance of unknown keys.
    /// Reference: Req: TP-004, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn settings_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let s = ProjectSettings {
            elf: Some("a.elf".into()),
            gdb_port: 4321,
            remote: "board:2345".into(),
            qemu_extra_args: vec!["-icount".into(), "shift=4".into()],
            breakpoints: vec![Breakpoint { file: "src/main.c".into(), line: 160 }],
            path_maps: vec![PathMap { from: "/build".into(), to: "/home/x".into() }],
            watches: vec!["xTickCount".into()],
            target: Target::Opensda,
            probe: Some("51746E56".into()),
            device: "MPC5748G".into(),
            speed_khz: 1000,
            server_args: vec!["-kernel=freertos".into()],
            attach_only: true,
        };
        s.save(tmp.path()).unwrap();
        assert_eq!(ProjectSettings::load(tmp.path()), s);
        std::fs::write(tmp.path().join(SETTINGS_FILE), "gdb_port = 9\nfuture_key = 1\n").unwrap();
        assert_eq!(ProjectSettings::load(tmp.path()).gdb_port, 9);
    }

    /// Purpose: Verify path map prefix rewriting.
    /// Reference: Req: TP-005, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn path_maps() {
        let maps = vec![PathMap { from: "/build/src".into(), to: "/home/me/src".into() }];
        assert_eq!(apply_maps(&maps, "/build/src/main.c"), PathBuf::from("/home/me/src/main.c"));
        assert_eq!(apply_maps(&maps, "/other/main.c"), PathBuf::from("/other/main.c"));
    }
}
