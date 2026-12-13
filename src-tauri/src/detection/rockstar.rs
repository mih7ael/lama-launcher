//! Rockstar Games Launcher: games are found through their "Apps & features"
//! entries (publisher Rockstar Games). Running the game executable starts the
//! Rockstar launcher, which then starts the actual game process; the monitor
//! follows that chain by watching the install folder.

use super::exe_pick::pick_main_exe;
use super::registry::uninstall_entries;
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::PathBuf;

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let mut out = Vec::new();
    for e in uninstall_entries() {
        if !e.publisher.to_lowercase().contains("rockstar games") {
            continue;
        }
        let l = e.name.to_lowercase();
        if l.contains("launcher") || l.contains("social club") {
            continue;
        }
        let Some(dir) = e.install_location.as_deref().map(PathBuf::from).filter(|d| d.is_dir()) else { continue };
        let mut g = DetectedGame::new(Platform::Rockstar, e.key.clone(), e.name.trim());
        g.exe_path = pick_main_exe(&dir, &e.name).map(|p| path_str(&p));
        g.install_dir = Some(path_str(&dir));
        out.push(g);
    }
    Ok(out)
}
