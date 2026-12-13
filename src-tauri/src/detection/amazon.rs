//! Amazon Games: installed games are listed in the launcher's SQLite database
//! `%LOCALAPPDATA%\Amazon Games\Data\Games\Sql\GameInstallInfo.sqlite`
//! (opened read-only). Games start through `amazon-games://play/<id>`.

use super::exe_pick::pick_main_exe;
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return Ok(Vec::new()) };
    let db = PathBuf::from(local).join(r"Amazon Games\Data\Games\Sql\GameInstallInfo.sqlite");
    if !db.is_file() {
        return Ok(Vec::new());
    }
    detect_in(&db)
}

pub fn detect_in(db: &Path) -> AppResult<Vec<DetectedGame>> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let mut stmt = conn.prepare("SELECT Id, ProductTitle, InstallDirectory FROM DbSet WHERE Installed = 1")?;
    let rows: Vec<(String, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .filter_map(Result::ok)
        .collect();
    let mut out = Vec::new();
    for (id, title, dir) in rows {
        let dir = PathBuf::from(dir);
        // Ids go into a URI; only accept the plain id format Amazon uses.
        if !dir.is_dir() || id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
            continue;
        }
        let mut g = DetectedGame::new(Platform::Amazon, id.clone(), title.trim());
        g.exe_path = pick_main_exe(&dir, &title).map(|p| path_str(&p));
        g.install_dir = Some(path_str(&dir));
        g.launch_uri = Some(format!("amazon-games://play/{id}"));
        out.push(g);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_install_db() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("Game");
        std::fs::create_dir(&game).unwrap();
        std::fs::write(game.join("Game.exe"), b"x").unwrap();
        let db = tmp.path().join("GameInstallInfo.sqlite");
        let c = Connection::open(&db).unwrap();
        c.execute_batch("CREATE TABLE DbSet (Id TEXT, ProductTitle TEXT, InstallDirectory TEXT, Installed INTEGER);").unwrap();
        c.execute("INSERT INTO DbSet VALUES ('amzn1.adg.product.abc-1', 'Test Game', ?1, 1)", [game.to_string_lossy()]).unwrap();
        c.execute("INSERT INTO DbSet VALUES ('x', 'Uninstalled', ?1, 0)", [game.to_string_lossy()]).unwrap();
        c.execute("INSERT INTO DbSet VALUES ('bad id/../', 'Bad', ?1, 1)", [game.to_string_lossy()]).unwrap();
        drop(c);
        let g = detect_in(&db).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].launch_uri.as_deref(), Some("amazon-games://play/amzn1.adg.product.abc-1"));
    }
}
