//! Steam: library folders from `steamapps/libraryfolders.vdf`, installed apps
//! from `appmanifest_<appid>.acf`. Games launch via `steam://rungameid/<id>`
//! so Steam handles updates, DRM and overlays. Artwork comes from Steam's
//! local library cache (no network access).

use super::registry::{read_string, HKCU, HKLM};
use super::vdf;
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::{Path, PathBuf};

/// Steam tools and runtimes that are not games.
const NON_GAMES: &[&str] = &["228980", "1070560", "1391110", "1628350", "1493710", "2180100", "250820"];

pub fn steam_root() -> Option<PathBuf> {
    read_string(HKCU, r"Software\Valve\Steam", "SteamPath")
        .or_else(|| read_string(HKLM, r"SOFTWARE\Valve\Steam", "InstallPath"))
        .map(|p| PathBuf::from(p.replace('/', "\\")))
        .filter(|p| p.join("steamapps").is_dir())
}

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let Some(root) = steam_root() else { return Ok(Vec::new()) };
    Ok(detect_in(&root))
}

pub fn library_folders(root: &Path) -> Vec<PathBuf> {
    let mut libs = vec![root.to_path_buf()];
    if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        let v = vdf::parse(&text);
        if let Some(lf) = v.get("libraryfolders") {
            for (_, entry) in lf.entries() {
                // New format: { "path" "..." }, old format: "1" "D:\\Lib"
                let p = match entry {
                    vdf::Vdf::Obj(_) => entry.str("path").map(str::to_string),
                    vdf::Vdf::Str(s) => Some(s.clone()),
                };
                if let Some(p) = p {
                    let pb = PathBuf::from(p.replace('/', "\\"));
                    if pb.join("steamapps").is_dir() && !libs.iter().any(|l| same_path(l, &pb)) {
                        libs.push(pb);
                    }
                }
            }
        }
    }
    libs
}

fn same_path(a: &Path, b: &Path) -> bool {
    path_str(a).trim_end_matches('\\').eq_ignore_ascii_case(path_str(b).trim_end_matches('\\'))
}

pub fn detect_in(root: &Path) -> Vec<DetectedGame> {
    let mut out = Vec::new();
    for lib in library_folders(root) {
        let apps = lib.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&apps) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let v = vdf::parse(&text);
            let Some(app) = v.get("AppState") else { continue };
            let (Some(appid), Some(title), Some(dir)) = (app.str("appid"), app.str("name"), app.str("installdir")) else {
                continue;
            };
            let lower = title.to_lowercase();
            if NON_GAMES.contains(&appid)
                || lower.contains("redistributable")
                || lower.starts_with("proton")
                || lower.contains("steam linux runtime")
                || lower.contains("steamworks")
            {
                continue;
            }
            let install = apps.join("common").join(dir);
            if !install.is_dir() {
                continue;
            }
            let mut g = DetectedGame::new(Platform::Steam, appid, title.trim());
            g.install_dir = Some(path_str(&install));
            g.launch_uri = Some(format!("steam://rungameid/{appid}"));
            g.artwork = find_artwork(root, appid).map(|p| path_str(&p));
            out.push(g);
        }
    }
    out
}

/// Portrait cover art from Steam's library cache. Handles both the old flat
/// layout (`<id>_library_600x900.jpg`) and the newer per-app folders.
fn find_artwork(root: &Path, appid: &str) -> Option<PathBuf> {
    let cache = root.join("appcache").join("librarycache");
    let flat = [format!("{appid}_library_600x900.jpg"), format!("{appid}_header.jpg")];
    let names = ["library_600x900.jpg", "library_capsule.jpg", "header.jpg"];
    let app_dir = cache.join(appid);
    if app_dir.is_dir() {
        for n in names {
            let p = app_dir.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
        // Newer layout keeps files in hashed sub-folders.
        if let Ok(entries) = std::fs::read_dir(&app_dir) {
            let subdirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            for n in names {
                for d in &subdirs {
                    let p = d.join(n);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    flat.iter().map(|n| cache.join(n)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_games_in_fake_steam_install() {
        let root = tempfile::tempdir().unwrap();
        let lib2 = tempfile::tempdir().unwrap();
        let r = root.path();
        std::fs::create_dir_all(r.join("steamapps/common/Counter-Strike Global Offensive")).unwrap();
        std::fs::create_dir_all(lib2.path().join("steamapps/common/dota 2 beta")).unwrap();
        std::fs::create_dir_all(r.join("steamapps/common/Steamworks Shared")).unwrap();
        std::fs::create_dir_all(r.join("appcache/librarycache/730/abc123")).unwrap();
        std::fs::write(r.join("appcache/librarycache/730/abc123/library_600x900.jpg"), b"x").unwrap();
        std::fs::write(
            r.join("steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                r.to_string_lossy().replace('\\', "\\\\"),
                lib2.path().to_string_lossy().replace('\\', "\\\\")
            ),
        )
        .unwrap();
        std::fs::write(
            r.join("steamapps/appmanifest_730.acf"),
            "\"AppState\" { \"appid\" \"730\" \"name\" \"Counter-Strike 2\" \"installdir\" \"Counter-Strike Global Offensive\" }",
        )
        .unwrap();
        std::fs::write(
            r.join("steamapps/appmanifest_228980.acf"),
            "\"AppState\" { \"appid\" \"228980\" \"name\" \"Steamworks Common Redistributables\" \"installdir\" \"Steamworks Shared\" }",
        )
        .unwrap();
        std::fs::write(
            lib2.path().join("steamapps/appmanifest_570.acf"),
            "\"AppState\" { \"appid\" \"570\" \"name\" \"Dota 2\" \"installdir\" \"dota 2 beta\" }",
        )
        .unwrap();
        // Manifest whose folder does not exist (uninstalled) is skipped.
        std::fs::write(
            r.join("steamapps/appmanifest_1.acf"),
            "\"AppState\" { \"appid\" \"1\" \"name\" \"Ghost\" \"installdir\" \"Ghost\" }",
        )
        .unwrap();

        let mut games = detect_in(r);
        games.sort_by(|a, b| a.platform_id.cmp(&b.platform_id));
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].name, "Dota 2");
        assert_eq!(games[1].launch_uri.as_deref(), Some("steam://rungameid/730"));
        assert!(games[1].artwork.as_deref().unwrap().ends_with("library_600x900.jpg"));
    }
}
