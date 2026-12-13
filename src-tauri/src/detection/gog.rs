//! GOG: installed games are registered under
//! `HKLM\SOFTWARE\WOW6432Node\GOG.com\Games\<id>`. GOG games are DRM-free, so
//! they are launched directly through their executable.

use super::registry::{open, string, subkeys, HKLM};
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::PathBuf;

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let mut out = Vec::new();
    let Some(base) = open(HKLM, r"SOFTWARE\GOG.com\Games") else { return Ok(out) };
    for id in subkeys(&base) {
        let Ok(k) = base.open_subkey(&id) else { continue };
        let Some(name) = string(&k, "gameName").or_else(|| string(&k, "GAMENAME")) else { continue };
        // Entries with a dependsOn value are DLC.
        if string(&k, "dependsOn").is_some() {
            continue;
        }
        let path = string(&k, "path").or_else(|| string(&k, "PATH")).map(PathBuf::from);
        let exe = string(&k, "exe").or_else(|| string(&k, "EXE")).map(PathBuf::from);
        let Some(exe) = exe.filter(|e| e.is_file()) else { continue };
        let mut g = DetectedGame::new(Platform::Gog, string(&k, "gameID").unwrap_or(id), name);
        g.install_dir = path.filter(|p| p.is_dir()).map(|p| path_str(&p));
        g.exe_path = Some(path_str(&exe));
        g.launch_args = string(&k, "launchParam").unwrap_or_default();
        g.working_dir = string(&k, "workingDir").map(PathBuf::from).filter(|p| p.is_dir()).map(|p| path_str(&p));
        out.push(g);
    }
    Ok(out)
}
