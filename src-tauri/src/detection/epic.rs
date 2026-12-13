//! Epic Games Launcher: one JSON `.item` manifest per installed app, in
//! `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests` (classic launcher)
//! or `%LOCALAPPDATA%\com.epicgames.eglv2\import-scan\v1-items` (new launcher).

use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    display_name: Option<String>,
    install_location: Option<String>,
    launch_executable: Option<String>,
    launch_command: Option<String>,
    app_name: Option<String>,
    catalog_namespace: Option<String>,
    catalog_item_id: Option<String>,
    main_game_app_name: Option<String>,
    #[serde(default)]
    app_categories: Vec<String>,
    #[serde(default, rename = "bIsIncompleteInstall")]
    incomplete: bool,
}

/// Where the launcher keeps its install manifests. The classic launcher uses
/// ProgramData; the new launcher (December 2026) keeps the same `.item` files
/// in `%LOCALAPPDATA%\com.epicgames.eglv2\import-scan\v1-items`. Both are read
/// so either version (or a machine mid-migration) is found.
fn manifest_dirs() -> Vec<PathBuf> {
    let program_data = std::env::var_os("PROGRAMDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let mut dirs = vec![program_data.join(r"Epic\EpicGamesLauncher\Data\Manifests")];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join(r"com.epicgames.eglv2\import-scan\v1-items"));
    }
    dirs.into_iter().filter(|d| d.is_dir()).collect()
}

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    Ok(merge(manifest_dirs().iter().map(|d| detect_in(d))))
}

/// One entry per app, the first folder winning.
fn merge(lists: impl Iterator<Item = Vec<DetectedGame>>) -> Vec<DetectedGame> {
    let mut seen = std::collections::HashSet::new();
    lists.flatten().filter(|g| seen.insert(g.platform_id.clone())).collect()
}

pub fn detect_in(dir: &Path) -> Vec<DetectedGame> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        if e.path().extension().and_then(|x| x.to_str()) != Some("item") {
            continue;
        }
        let Ok(bytes) = std::fs::read(e.path()) else { continue };
        // Manifests may carry a BOM or non-UTF-8 characters in display names.
        let text = String::from_utf8_lossy(&bytes);
        let Ok(m) = serde_json::from_str::<Manifest>(text.trim_start_matches('\u{feff}')) else { continue };
        let (Some(name), Some(app), Some(loc)) = (m.display_name, m.app_name, m.install_location) else { continue };
        // Skip DLC/add-ons (they name a different main game), engines,
        // plugins and hidden content packs. An empty main game name means the
        // item is a game itself.
        if m.incomplete
            || m.main_game_app_name.as_deref().map(|x| !x.is_empty() && x != app).unwrap_or(false)
            || m.app_categories.iter().any(|c| matches!(c.as_str(), "engines" | "plugins" | "addons" | "hidden"))
        {
            continue;
        }
        let install = PathBuf::from(&loc);
        if !install.is_dir() {
            continue;
        }
        let mut g = DetectedGame::new(Platform::Epic, app.clone(), name.trim());
        g.install_dir = Some(path_str(&install));
        if let Some(exe) = m.launch_executable.filter(|x| !x.is_empty()) {
            let p = install.join(exe);
            if p.is_file() {
                g.exe_path = Some(path_str(&p));
                g.launch_args = m.launch_command.unwrap_or_default().trim().to_string();
            }
        }
        if let (Some(ns), Some(item)) = (m.catalog_namespace, m.catalog_item_id) {
            g.launch_uri = Some(format!(
                "com.epicgames.launcher://apps/{ns}%3A{item}%3A{app}?action=launch&silent=true"
            ));
        }
        out.push(g);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_manifests_and_skips_dlc() {
        let d = tempfile::tempdir().unwrap();
        let game_dir = tempfile::tempdir().unwrap();
        std::fs::write(game_dir.path().join("Game.exe"), b"x").unwrap();
        let loc = game_dir.path().to_string_lossy().replace('\\', "\\\\");
        std::fs::write(
            d.path().join("a.item"),
            format!(r#"{{"DisplayName":"Fortnite","InstallLocation":"{loc}","LaunchExecutable":"Game.exe","AppName":"Fortnite","CatalogNamespace":"fn","CatalogItemId":"abc","MainGameAppName":"Fortnite","AppCategories":["public","games"]}}"#),
        )
        .unwrap();
        std::fs::write(
            d.path().join("b.item"),
            format!(r#"{{"DisplayName":"Some DLC","InstallLocation":"{loc}","AppName":"dlc1","MainGameAppName":"Fortnite"}}"#),
        )
        .unwrap();
        // Real Fortnite manifests use an empty main game name; content packs are "hidden".
        std::fs::write(
            d.path().join("c.item"),
            format!(r#"{{"DisplayName":"Other Game","InstallLocation":"{loc}","AppName":"Other","MainGameAppName":"","AppCategories":["games","applications"]}}"#),
        )
        .unwrap();
        std::fs::write(
            d.path().join("d.item"),
            format!(r#"{{"DisplayName":"Content pack","InstallLocation":"{loc}","AppName":"pack1","MainGameAppName":"Fortnite","AppCategories":["hidden"]}}"#),
        )
        .unwrap();
        std::fs::write(d.path().join("broken.item"), "{oops").unwrap();
        let mut g = detect_in(d.path());
        g.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(g.len(), 2);
        assert_eq!(g[1].name, "Other Game");
        g.truncate(1);
        assert_eq!(g[0].name, "Fortnite");
        assert!(g[0].exe_path.as_deref().unwrap().ends_with("Game.exe"));
        assert_eq!(
            g[0].launch_uri.as_deref(),
            Some("com.epicgames.launcher://apps/fn%3Aabc%3AFortnite?action=launch&silent=true")
        );
    }

    #[test]
    fn both_folders_merge_without_duplicates() {
        let a = vec![DetectedGame::new(Platform::Epic, "Fortnite", "Fortnite")];
        let b = vec![DetectedGame::new(Platform::Epic, "Fortnite", "Fortnite"), DetectedGame::new(Platform::Epic, "Other", "Other")];
        let m = merge([a, b].into_iter());
        assert_eq!(m.iter().map(|g| g.platform_id.as_str()).collect::<Vec<_>>(), ["Fortnite", "Other"]);
    }

    /// Reads this machine's Epic manifests (run with --ignored).
    #[test]
    #[ignore]
    fn real_machine() {
        for g in detect().unwrap() {
            println!("{} | {} | {:?}", g.platform_id, g.name, g.exe_path);
        }
    }
}
