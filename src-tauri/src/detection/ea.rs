//! EA app: games are found through their "Apps & features" entries
//! (publisher Electronic Arts). The executable is read from the game's
//! `__Installer\installerdata.xml` when available. EA games start the EA app
//! themselves when launched through their executable.

use super::exe_pick::pick_main_exe;
use super::registry::uninstall_entries;
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::{Path, PathBuf};

const CLIENTS: &[&str] = &["ea app", "ea desktop", "origin", "ea installer", "ea anticheat"];

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let mut out = Vec::new();
    for e in uninstall_entries() {
        if !e.publisher.to_lowercase().contains("electronic arts") {
            continue;
        }
        let lname = e.name.to_lowercase();
        if CLIENTS.iter().any(|c| lname.starts_with(c)) {
            continue;
        }
        let Some(dir) = e.install_location.as_deref().map(PathBuf::from).filter(|d| d.is_dir()) else { continue };
        let exe = exe_from_installer_data(&dir).or_else(|| pick_main_exe(&dir, &e.name));
        let mut g = DetectedGame::new(Platform::Ea, e.key.clone(), e.name.trim());
        g.install_dir = Some(path_str(&dir));
        g.exe_path = exe.map(|p| path_str(&p));
        out.push(g);
    }
    Ok(out)
}

/// `<runtime><launcher><filePath>[HKEY_...\Install Dir]Game.exe</filePath>`
fn exe_from_installer_data(dir: &Path) -> Option<PathBuf> {
    let xml = std::fs::read_to_string(dir.join("__Installer").join("installerdata.xml")).ok()?;
    let runtime = &xml[xml.find("<runtime")?..];
    let mut rest = runtime;
    while let Some(start) = rest.find("<filePath>") {
        let after = &rest[start + 10..];
        let end = after.find("</filePath>")?;
        let raw = after[..end].trim();
        let rel = raw.rsplit(']').next().unwrap_or(raw).trim_start_matches(['\\', '/']);
        let p = dir.join(rel);
        if rel.to_lowercase().ends_with(".exe") && p.is_file() {
            return Some(p);
        }
        rest = &after[end..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_installer_data() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("__Installer")).unwrap();
        std::fs::write(d.path().join("bf.exe"), b"x").unwrap();
        std::fs::write(
            d.path().join("__Installer/installerdata.xml"),
            r"<DiPManifest><runtime><launcher><filePath>[HKEY_LOCAL_MACHINE\SOFTWARE\EA Games\BF\Install Dir]bf.exe</filePath></launcher></runtime></DiPManifest>",
        )
        .unwrap();
        assert!(exe_from_installer_data(d.path()).unwrap().ends_with("bf.exe"));
    }
}
