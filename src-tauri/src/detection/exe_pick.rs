//! Heuristic for finding a game's main executable inside its install folder.
//! Used for platforms whose metadata does not name the executable.

use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 3;
const MAX_ENTRIES: usize = 4000;

const SKIP_DIRS: &[&str] = &[
    "__installer", "_commonredist", "commonredist", "redist", "redistributables", "directx", "vcredist",
    "support", "installers", "prereqs", "prerequisites", "engine", "easyanticheat", "battleye", "_redist",
    "dotnet", "physx", "tools", "crashreporter", "uninstall",
];

const BAD_NAME_PARTS: &[&str] = &[
    "unins", "setup", "install", "redist", "crash", "report", "helper", "update", "patch", "prereq",
    "dxsetup", "vc_", "dotnet", "cef", "overlay", "eac_", "easyanticheat", "beservice", "battleye",
    "cleanup", "touchup", "activation", "uploader", "dedicated", "server", "config", "settings", "sandbox",
    "error", "diagnostic", "repair", "register", "quicksfv", "dxwebsetup", "vcredist", "ue4prereq",
    "ueprereq", "unitycrashhandler", "notification", "subprocess", "webhelper", "bugsplat",
];

/// Lowercase alphanumeric form, used for fuzzy name comparison.
pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn acronym(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            // Keep roman numerals / numbers whole ("V", "2"), otherwise first letter.
            if w.chars().all(|c| c.is_ascii_digit()) || w.chars().all(|c| "IVXivx".contains(c)) {
                w.to_lowercase()
            } else {
                w.chars().next().map(|c| c.to_lowercase().to_string()).unwrap_or_default()
            }
        })
        .collect()
}

pub fn is_probably_not_game(file_stem: &str) -> bool {
    let l = file_stem.to_lowercase();
    BAD_NAME_PARTS.iter().any(|b| l.contains(b))
}

fn score(path: &Path, depth: usize, size: u64, game_name: &str) -> i64 {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let n = normalize(stem);
    let g = normalize(game_name);
    let a = acronym(game_name);
    let mut s: i64 = 0;
    s -= depth as i64 * 12;
    if !g.is_empty() {
        if n == g {
            s += 60;
        } else if n.contains(&g) || (g.len() >= 4 && g.contains(&n) && n.len() >= 3) {
            s += 35;
        }
    }
    if a.len() >= 2 && (n == a || n.ends_with(&a) || n.contains(&a)) {
        s += 35;
    }
    if n.starts_with("play") {
        s += 10;
    }
    if n.contains("shipping") || n.ends_with("win64") || n.ends_with("x64") {
        s += 15;
    }
    if n.contains("launcher") {
        s -= 12;
    }
    let mb = (size / (1024 * 1024)).max(1) as f64;
    s += (mb.log2() * 4.0).min(40.0) as i64;
    s
}

/// Pick the most likely main executable in `dir`.
pub fn pick_main_exe(dir: &Path, game_name: &str) -> Option<PathBuf> {
    let mut best: Option<(i64, PathBuf)> = None;
    let mut seen = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return best.map(|b| b.1);
            }
            let Ok(ft) = e.file_type() else { continue };
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if ft.is_dir() {
                if depth < MAX_DEPTH && !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() && name.ends_with(".exe") {
                let stem = &name[..name.len() - 4];
                if is_probably_not_game(stem) {
                    continue;
                }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                let sc = score(&path, depth, size, game_name);
                if best.as_ref().map(|b| sc > b.0).unwrap_or(true) {
                    best = Some((sc, path));
                }
            }
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path, size: usize) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![0u8; size]).unwrap();
    }

    #[test]
    fn prefers_named_exe_over_tools() {
        let d = tempfile::tempdir().unwrap();
        touch(&d.path().join("unins000.exe"), 5_000_000);
        touch(&d.path().join("CrashReporter.exe"), 9_000_000);
        touch(&d.path().join("_CommonRedist/vcredist_x64.exe"), 20_000_000);
        touch(&d.path().join("PlayGTAV.exe"), 2_000_000);
        touch(&d.path().join("GTA5.exe"), 60_000_000);
        let picked = pick_main_exe(d.path(), "Grand Theft Auto V").unwrap();
        let name = picked.file_name().unwrap().to_string_lossy().to_string();
        assert!(name == "PlayGTAV.exe" || name == "GTA5.exe", "{name}");
    }

    #[test]
    fn finds_unreal_shipping_binary() {
        let d = tempfile::tempdir().unwrap();
        touch(&d.path().join("MyGame/Binaries/Win64/MyGame-Win64-Shipping.exe"), 80_000_000);
        touch(&d.path().join("Engine/Binaries/Win64/CrashReportClient.exe"), 30_000_000);
        let picked = pick_main_exe(d.path(), "My Game").unwrap();
        assert!(picked.ends_with("MyGame-Win64-Shipping.exe"));
    }

    #[test]
    fn empty_dir_gives_none() {
        let d = tempfile::tempdir().unwrap();
        assert!(pick_main_exe(d.path(), "x").is_none());
    }
}
