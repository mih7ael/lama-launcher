//! Roblox: the player lives in a version folder
//! `%LOCALAPPDATA%\Roblox\Versions\version-<hash>` that changes with every
//! update, so the current `RobloxPlayerBeta.exe` is looked up again at launch.
//! Started without arguments it opens the Roblox app.

use super::registry::uninstall_entries;
use super::{path_str, DetectedGame};
use crate::error::{AppError, AppResult};
use crate::models::Platform;
use std::path::{Path, PathBuf};

const PLAYER: &str = "RobloxPlayerBeta.exe";

fn versions_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Roblox\Versions");
    d.is_dir().then_some(d)
}

/// The newest installed version folder that contains the player.
fn newest_player_in(versions: &Path) -> Option<PathBuf> {
    std::fs::read_dir(versions)
        .ok()?
        .flatten()
        .map(|e| e.path().join(PLAYER))
        .filter(|p| p.is_file())
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

/// Current Roblox player executable: the location registered by the Roblox
/// installer, otherwise the newest version folder.
pub fn player_exe() -> Option<PathBuf> {
    let registered = uninstall_entries()
        .into_iter()
        .find(|e| e.key.eq_ignore_ascii_case("roblox-player"))
        .and_then(|e| e.install_location)
        .map(|d| PathBuf::from(d).join(PLAYER))
        .filter(|p| p.is_file());
    registered.or_else(|| newest_player_in(&versions_dir()?))
}

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let Some(exe) = player_exe() else { return Ok(Vec::new()) };
    let mut g = DetectedGame::new(Platform::Roblox, "player", "Roblox");
    g.exe_path = Some(path_str(&exe));
    // The whole Versions folder, so the game is recognised after updates.
    g.install_dir = versions_dir().map(|d| path_str(&d)).or_else(|| exe.parent().map(path_str));
    g.platform_launch = true;
    Ok(vec![g])
}

pub fn command() -> AppResult<(PathBuf, Vec<String>)> {
    player_exe()
        .map(|p| (p, Vec::new()))
        .ok_or_else(|| AppError::new(tr!("Roblox is not installed or could not be found.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_version() {
        let d = tempfile::tempdir().unwrap();
        for v in ["version-a", "version-b", "version-studio"] {
            std::fs::create_dir(d.path().join(v)).unwrap();
        }
        std::fs::write(d.path().join("version-a").join(PLAYER), b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(d.path().join("version-b").join(PLAYER), b"x").unwrap();
        let p = newest_player_in(d.path()).unwrap();
        assert!(p.parent().unwrap().ends_with("version-b"));
    }
}
