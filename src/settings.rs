//! Per-folder settings (.periscope.toml) and the per-user app configuration.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = ".periscope.toml";
pub const DEFAULT_REMOTE: &str = "localhost:1234";
#[cfg(windows)]
pub const DEFAULT_TOOLCHAIN: &str = r"C:\e200-toolchain";
#[cfg(not(windows))]
pub const DEFAULT_TOOLCHAIN: &str = "/opt/e200-toolchain";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub file: PathBuf,
    pub line: u32,
}

/// Purpose: Which target Run starts.
/// Reference: Req: SSS-080, plans/20261231_211712_embed-e200-rs-emulator.md
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    E200,
    Qemu,
    Opensda,
}

pub const DEFAULT_GDB_PORT: u16 = 3333;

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
            gdb_port: DEFAULT_GDB_PORT,
            remote: DEFAULT_REMOTE.into(),
            qemu_extra_args: Vec::new(),
            breakpoints: Vec::new(),
            path_maps: Vec::new(),
            watches: Vec::new(),
            target: Target::E200,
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

/// Purpose: Dark or light colours for the whole window.
/// Reference: Req: SSS-053, plans/20261231_201952_hover-variable-values.md
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

/// Purpose: Remember the last folder, toolchain, and user display options between runs.
/// Reference: Req: SSS-051, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-051, plans/20261231_201952_hover-variable-values.md
/// Reference: Req: IRS-022, plans/20261231_201952_hover-variable-values.md
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub toolchain: PathBuf,
    pub last_folder: Option<PathBuf>,
    pub hover_enabled: bool,
    pub hover_delay_ms: u32,
    pub array_span: u32,
    pub font_size: f32,
    pub theme: Theme,
    pub refresh_on_stop: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            toolchain: PathBuf::from(DEFAULT_TOOLCHAIN),
            last_folder: None,
            hover_enabled: true,
            hover_delay_ms: 250,
            array_span: 5,
            font_size: 13.0,
            theme: Theme::Dark,
            refresh_on_stop: true,
        }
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

    /// Purpose: The toolchain binary, even when that folder is not on PATH.
    /// Reference: Req: SSS-074, plans/20261231_202833_github-actions-deb-and-windows-exe.md
    pub fn tool(&self, name: &str) -> PathBuf {
        let path = self.toolchain.join("bin").join(name);
        #[cfg(windows)]
        {
            let mut path = path;
            if path.extension().is_none() {
                path.set_extension("exe");
            }
            path
        }
        #[cfg(not(windows))]
        path
    }

    /// Purpose: Find Python in the toolchain first, then on PATH.
    /// Rationale: The e200 tools install under the default toolchain folder, which may not be on PATH.
    /// Reference: Req: SSS-074, plans/20261231_202833_github-actions-deb-and-windows-exe.md
    /// Reference: Req: IRS-001, plans/20261231_202833_github-actions-deb-and-windows-exe.md
    pub fn python(&self) -> PathBuf {
        python_in(&self.toolchain)
    }
}

/// Python from TOOLCHAIN/bin or TOOLCHAIN/python, else the host interpreter name.
pub fn python_in(toolchain: &Path) -> PathBuf {
    let names: &[&str] = if cfg!(windows) { &["python.exe", "python3.exe"] } else { &["python3", "python"] };
    for name in names {
        let candidate = toolchain.join("bin").join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    #[cfg(windows)]
    {
        let bundled = toolchain.join("python").join("python.exe");
        if bundled.is_file() {
            return bundled;
        }
    }
    PathBuf::from(if cfg!(windows) { "python" } else { "python3" })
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
        let d = ProjectSettings::default();
        assert_eq!(d.target, Target::E200);
        assert_eq!(d.gdb_port, DEFAULT_GDB_PORT);
        let qemu: ProjectSettings = toml::from_str("target = \"qemu\"\n").unwrap();
        assert_eq!(qemu.target, Target::Qemu);
    }

    /// Purpose: Verify path map prefix rewriting.
    /// Reference: Req: TP-005, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn path_maps() {
        let maps = vec![PathMap { from: "/build/src".into(), to: "/home/me/src".into() }];
        assert_eq!(apply_maps(&maps, "/build/src/main.c"), PathBuf::from("/home/me/src/main.c"));
        assert_eq!(apply_maps(&maps, "/other/main.c"), PathBuf::from("/other/main.c"));
    }

    /// Purpose: Verify user hover and display keys round-trip and missing keys keep defaults.
    /// Reference: Req: IRS-022, plans/20261231_201952_hover-variable-values.md
    /// Reference: Req: SSS-051, plans/20261231_201952_hover-variable-values.md
    #[test]
    fn app_config_defaults_and_round_trip() {
        let d = AppConfig::default();
        assert!(d.hover_enabled);
        assert_eq!(d.hover_delay_ms, 250);
        assert_eq!(d.array_span, 5);
        assert!(d.refresh_on_stop);
        let text = toml::to_string_pretty(&d).unwrap();
        let back: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(back.hover_delay_ms, 250);
        assert_eq!(back.theme, Theme::Dark);
        let partial: AppConfig = toml::from_str("toolchain = \"/opt/e200-toolchain\"\n").unwrap();
        assert_eq!(partial.hover_delay_ms, 250);
        assert!(partial.hover_enabled);
    }

    /// Purpose: Default toolchain folders and tool paths do not depend on PATH.
    /// Reference: Req: TP-020, plans/20261231_202833_github-actions-deb-and-windows-exe.md
    /// Reference: Req: SSS-074, plans/20261231_202833_github-actions-deb-and-windows-exe.md
    #[test]
    fn default_toolchain_folder() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.toolchain, PathBuf::from(DEFAULT_TOOLCHAIN));
        #[cfg(windows)]
        {
            assert_eq!(DEFAULT_TOOLCHAIN, r"C:\e200-toolchain");
            assert_eq!(cfg.tool("qemu-system-e200"), PathBuf::from(r"C:\e200-toolchain\bin\qemu-system-e200.exe"));
        }
        #[cfg(not(windows))]
        {
            assert_eq!(DEFAULT_TOOLCHAIN, "/opt/e200-toolchain");
            assert_eq!(cfg.tool("qemu-system-e200"), PathBuf::from("/opt/e200-toolchain/bin/qemu-system-e200"));
        }
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let py = if cfg!(windows) { "python.exe" } else { "python3" };
        std::fs::write(bin.join(py), b"").unwrap();
        assert_eq!(python_in(tmp.path()), bin.join(py));
    }
}
