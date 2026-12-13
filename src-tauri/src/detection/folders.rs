//! User-defined scan locations: every direct sub-folder that contains a
//! recognisable game executable becomes a library entry.

use super::exe_pick::{normalize, pick_main_exe};
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::PathBuf;

pub fn detect(folders: &[String]) -> AppResult<Vec<DetectedGame>> {
    let mut out = Vec::new();
    for f in folders {
        let root = PathBuf::from(f);
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for e in entries.flatten() {
            let dir = e.path();
            if !dir.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let Some(exe) = pick_main_exe(&dir, &name) else { continue };
            let id = normalize(&path_str(&dir));
            let mut g = DetectedGame::new(Platform::Folder, id, name.trim());
            g.install_dir = Some(path_str(&dir));
            g.working_dir = exe.parent().map(path_str);
            g.exe_path = Some(path_str(&exe));
            out.push(g);
        }
    }
    Ok(out)
}
