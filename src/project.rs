//! Build-folder discovery: the ELF images, the linker map and the sources.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const SOURCE_EXTS: &[&str] = &["c", "h", "cc", "cpp", "cxx", "hpp", "hh", "s", "S", "asm"];

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub root: PathBuf,
    pub elfs: Vec<PathBuf>,
    pub elf: Option<PathBuf>,
    pub map: Option<PathBuf>,
    pub sources: Vec<PathBuf>,
}

impl Project {
    /// Purpose: The listed source that is the same file as `path`, which may go through a symbolic link,
    /// or be in the folder of another computer. Then the end of the path decides, if one source fits best.
    /// Rationale: Breakpoints and the stop line are found by comparing paths with the listed ones.
    /// Reference: Req: SSS-023, plans/20261223_114633_periscope-egui-lldb-frontend.md
    pub fn same_file(&self, path: &Path) -> Option<PathBuf> {
        let mut named = self.sources.iter().filter(|s| s.file_name() == path.file_name());
        if let Ok(real) = path.canonicalize() {
            return named.find(|s| s.canonicalize().is_ok_and(|s| s == real)).cloned();
        }
        let common = |s: &Path| s.components().rev().zip(path.components().rev()).take_while(|(a, b)| a == b).count();
        let scored: Vec<(usize, &PathBuf)> = named.map(|s| (common(s), s)).collect();
        let best = scored.iter().map(|s| s.0).max()?;
        let mut fits = scored.iter().filter(|s| s.0 == best);
        let first = fits.next()?.1.clone();
        fits.next().is_none().then_some(first)
    }
}

fn is_elf(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map(|_| magic == *b"\x7fELF")
        .unwrap_or(false)
}

/// Purpose: Pick the image to debug when a folder holds several ELF files.
/// Rationale: Example builds name the image after the folder; otherwise the newest build is most likely wanted.
/// Reference: Req: SSS-001, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn choose_elf(root: &Path, elfs: &[PathBuf]) -> Option<PathBuf> {
    let dir_name = root.file_name()?.to_string_lossy().to_string();
    if let Some(p) = elfs.iter().find(|p| p.file_stem().is_some_and(|s| s.to_string_lossy() == dir_name)) {
        return Some(p.clone());
    }
    elfs.iter()
        .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
        .cloned()
}

/// Purpose: Find the linker map that belongs to the selected ELF.
/// Reference: Req: SSS-002, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn map_for(elf: &Path) -> Option<PathBuf> {
    let map = elf.with_extension("map");
    map.is_file().then_some(map)
}

/// Purpose: List the sources a user may open, without object files or dependency files.
/// Rationale: Walks the tree once; hidden folders and cargo/CMake build dirs are skipped to keep the list short.
/// Reference: Req: SSS-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "CMakeFiles" {
            continue;
        }
        if path.is_dir() {
            collect_sources(&path, out, depth + 1);
        } else if path
            .extension()
            .is_some_and(|e| SOURCE_EXTS.contains(&e.to_string_lossy().as_ref()))
        {
            out.push(path);
        }
    }
}

/// Purpose: Scan a build folder into a Project.
/// Reference: Req: SSS-001, plans/20261223_114633_periscope-egui-lldb-frontend.md
/// Reference: Req: SSS-003, plans/20261223_114633_periscope-egui-lldb-frontend.md
pub fn scan(root: &Path) -> std::io::Result<Project> {
    let mut elfs: Vec<PathBuf> = fs::read_dir(root)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_elf(p) && p.extension().is_none_or(|e| e != "o"))
        .collect();
    elfs.sort();
    let elf = choose_elf(root, &elfs);
    let map = elf.as_deref().and_then(map_for);
    let mut sources = Vec::new();
    collect_sources(root, &mut sources, 0);
    sources.sort();
    Ok(Project { root: root.to_path_buf(), elfs, elf, map, sources })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Purpose: Verify that sources are found through a link and by the end of a foreign path.
    #[test]
    fn same_file_by_link_and_by_end() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for d in ["src", "lib"] {
            fs::create_dir(root.join(d)).unwrap();
            fs::write(root.join(d).join("main.c"), "").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("src"), root.join("alias")).unwrap();
        let p = Project { sources: vec![root.join("lib/main.c"), root.join("src/main.c")], ..Default::default() };
        #[cfg(unix)]
        assert_eq!(p.same_file(&root.join("alias/main.c")), Some(root.join("src/main.c")));
        assert_eq!(p.same_file(Path::new("/gone/build/src/main.c")), Some(root.join("src/main.c")));
        assert_eq!(p.same_file(Path::new("/gone/other/main.c")), None);
        assert_eq!(p.same_file(Path::new("/gone/src/uart.c")), None);
    }

    /// Purpose: Verify ELF choice, map lookup and source filtering.
    /// Reference: Req: TP-001, plans/20261223_114633_periscope-egui-lldb-frontend.md
    #[test]
    fn scan_build_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Blinky");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("other.elf"), b"\x7fELFxxxx").unwrap();
        fs::write(root.join("Blinky.elf"), b"\x7fELFxxxx").unwrap();
        fs::write(root.join("Blinky.map"), b"map").unwrap();
        fs::write(root.join("src/main.c"), b"int main;").unwrap();
        fs::write(root.join("src/main.o"), b"\x7fELF").unwrap();
        fs::write(root.join("src/main.d"), b"dep").unwrap();
        let p = scan(&root).unwrap();
        assert_eq!(p.elfs.len(), 2);
        assert_eq!(p.elf, Some(root.join("Blinky.elf")));
        assert_eq!(p.map, Some(root.join("Blinky.map")));
        assert_eq!(p.sources, vec![root.join("src/main.c")]);
    }
}
