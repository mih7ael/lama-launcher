//! Ubisoft Connect: `HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\<id>`
//! holds the install folder. Games launch via `uplay://launch/<id>/0`.

use super::exe_pick::pick_main_exe;
use super::registry::{open, string, subkeys, uninstall_entries, HKLM};
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::PathBuf;

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let mut out = Vec::new();
    let Some(base) = open(HKLM, r"SOFTWARE\Ubisoft\Launcher\Installs") else { return Ok(out) };
    let uninstall = uninstall_entries();
    for id in subkeys(&base) {
        let Ok(k) = base.open_subkey(&id) else { continue };
        let Some(dir) = string(&k, "InstallDir").map(|d| PathBuf::from(d.replace('/', "\\"))) else { continue };
        if !dir.is_dir() {
            continue;
        }
        let name = uninstall
            .iter()
            .find(|e| e.key == format!("Uplay Install {id}"))
            .map(|e| e.name.clone())
            .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| format!("Ubisoft game {id}"));
        let mut g = DetectedGame::new(Platform::Ubisoft, id.clone(), name.trim());
        g.exe_path = pick_main_exe(&dir, &name).map(|p| path_str(&p));
        g.install_dir = Some(path_str(&dir));
        g.launch_uri = Some(format!("uplay://launch/{id}/0"));
        out.push(g);
    }
    Ok(out)
}
