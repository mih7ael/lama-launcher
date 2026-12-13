//! Game library persistence.

use crate::detection::DetectedGame;
use crate::error::{AppError, AppResult};
use crate::models::{now_secs, Game, GameInput, LaunchMode, Platform, ProfilePick};
use std::collections::HashMap;
use rusqlite::{params, Connection, OptionalExtension, Row};

const COLUMNS: &str = "id, name, platform, platform_id, install_dir, exe_path, launch_args, working_dir, \
     launch_uri, launch_mode, detected_artwork, custom_artwork, favorite, tags, profile_id, detected, \
     missing, added_at, last_played_at, play_count, playtime_secs, fetched_artwork, profile_pick, last_profile_id, hidden, notes, sort_index, imported_playtime_secs";

fn row_to_game(r: &Row) -> rusqlite::Result<Game> {
    let detected_art: Option<String> = r.get(10)?;
    let custom_art: Option<String> = r.get(11)?;
    let tags_raw: String = r.get(13)?;
    let fetched_art: Option<String> = r.get(21)?;
    let artwork = custom_art.as_deref().or(detected_art.as_deref()).or(fetched_art.as_deref());
    Ok(Game {
        id: r.get(0)?,
        name: r.get(1)?,
        platform: Platform::parse(&r.get::<_, String>(2)?),
        platform_id: r.get(3)?,
        install_dir: r.get(4)?,
        exe_path: r.get(5)?,
        launch_args: r.get(6)?,
        working_dir: r.get(7)?,
        launch_uri: r.get(8)?,
        launch_mode: LaunchMode::parse(&r.get::<_, String>(9)?),
        artwork_version: artwork.map(stable_hash),
        artwork_is_icon: custom_art.is_none()
            && detected_art.is_none()
            && fetched_art.as_deref().map(|f| f.ends_with("-icon.png")).unwrap_or(false),
        custom_artwork: custom_art.is_some(),
        favorite: r.get::<_, i64>(12)? != 0,
        tags: serde_json::from_str(&tags_raw).unwrap_or_default(),
        profile_id: r.get(14)?,
        profile_ids: Vec::new(),
        profile_pick: ProfilePick::parse(&r.get::<_, String>(22)?),
        last_profile_id: r.get(23)?,
        hidden: r.get::<_, i64>(24)? != 0,
        notes: r.get(25)?,
        detected: r.get::<_, i64>(15)? != 0,
        missing: r.get::<_, i64>(16)? != 0,
        added_at: r.get(17)?,
        last_played_at: r.get(18)?,
        play_count: r.get(19)?,
        playtime_secs: r.get(20)?,
        sort_index: r.get(26)?,
        imported_playtime_secs: r.get(27)?,
    })
}

/// Small FNV-1a hash, used as a cache-busting artwork version.
fn stable_hash(s: &str) -> i64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    (h >> 12) as i64
}

pub fn list(c: &Connection) -> AppResult<Vec<Game>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {COLUMNS} FROM games ORDER BY name COLLATE NOCASE"
    ))?;
    let rows = stmt.query_map([], row_to_game)?;
    let mut games = rows.collect::<Result<Vec<_>, _>>()?;
    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut stmt = c.prepare("SELECT game_id, profile_id FROM game_profiles ORDER BY profile_id")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (g, p) = row?;
        map.entry(g).or_default().push(p);
    }
    for g in games.iter_mut() {
        g.profile_ids = map.remove(&g.id).unwrap_or_default();
    }
    Ok(games)
}

pub fn get(c: &Connection, id: i64) -> AppResult<Game> {
    let mut g = c
        .query_row(&format!("SELECT {COLUMNS} FROM games WHERE id = ?1"), [id], row_to_game)
        .optional()?
        .ok_or_else(|| AppError::new(tr!("This game is no longer in your library.")))?;
    let mut stmt = c.prepare("SELECT profile_id FROM game_profiles WHERE game_id = ?1 ORDER BY profile_id")?;
    g.profile_ids = stmt.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(g)
}

/// Make sure a game's default profile is one of its profiles: add the
/// membership for a new default, and pick another (or none) when the default
/// was removed.
pub fn fix_default_profiles(c: &Connection) -> AppResult<()> {
    c.execute(
        "INSERT OR IGNORE INTO game_profiles (game_id, profile_id) SELECT id, profile_id FROM games WHERE profile_id IS NOT NULL",
        [],
    )?;
    Ok(())
}

/// After memberships changed: a default that is no longer one of the game's
/// profiles is replaced by another of its profiles; games without a default
/// get their first profile.
pub fn repair_defaults(c: &Connection) -> AppResult<()> {
    c.execute(
        "UPDATE games SET profile_id = (SELECT MIN(profile_id) FROM game_profiles gp WHERE gp.game_id = games.id)
         WHERE profile_id IS NULL
            OR NOT EXISTS (SELECT 1 FROM game_profiles gp WHERE gp.game_id = games.id AND gp.profile_id = games.profile_id)",
        [],
    )?;
    Ok(())
}

pub fn set_last_profile(c: &Connection, id: i64, profile_id: Option<i64>) -> AppResult<()> {
    c.execute("UPDATE games SET last_profile_id = ?1 WHERE id = ?2", params![profile_id, id])?;
    Ok(())
}

/// Path of the artwork file currently used for a game, if any.
pub fn artwork_path(c: &Connection, id: i64) -> AppResult<Option<String>> {
    Ok(c
        .query_row("SELECT COALESCE(custom_artwork, detected_artwork, fetched_artwork) FROM games WHERE id = ?1", [id], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten())
}

pub fn custom_artwork(c: &Connection, id: i64) -> AppResult<Option<String>> {
    Ok(c
        .query_row("SELECT custom_artwork FROM games WHERE id = ?1", [id], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .flatten())
}

fn tags_json(tags: &[String]) -> String {
    let mut clean: Vec<String> = Vec::new();
    for t in tags {
        let t = t.trim();
        if !t.is_empty() && t.len() <= 40 && !clean.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            clean.push(t.to_string());
        }
    }
    clean.truncate(20);
    serde_json::to_string(&clean).unwrap_or_else(|_| "[]".into())
}

pub fn insert_manual(c: &Connection, g: &GameInput) -> AppResult<i64> {
    c.execute(
        "INSERT INTO games (name, platform, exe_path, user_exe, launch_args, working_dir, launch_mode, tags,
                            profile_id, detected, added_at, profile_pick)
         VALUES (?1, ?2, ?3, 1, ?4, ?5, 'executable', ?6, ?7, 0, ?8, ?9)",
        params![
            g.name.trim(),
            g.platform.as_str(),
            g.exe_path,
            g.launch_args,
            g.working_dir,
            tags_json(&g.tags),
            g.profile_id,
            now_secs(),
            g.profile_pick.as_str()
        ],
    )?;
    let id = c.last_insert_rowid();
    fix_default_profiles(c)?;
    Ok(id)
}

pub fn update(c: &Connection, id: i64, g: &GameInput) -> AppResult<()> {
    let current = get(c, id)?;
    // Detected games keep their platform; platform launch needs a launch target.
    let platform = if current.detected { current.platform } else { g.platform };
    let can_platform_launch = current.launch_uri.is_some() || current.detected && current.platform.launches_through_client();
    let mode = if g.launch_mode == LaunchMode::Platform && can_platform_launch {
        LaunchMode::Platform
    } else {
        LaunchMode::Executable
    };
    let exe_changed = g.exe_path != current.exe_path;
    c.execute(
        "UPDATE games SET name = ?1, platform = ?2, exe_path = ?3, user_exe = CASE WHEN ?4 THEN 1 ELSE user_exe END,
                launch_args = ?5, working_dir = ?6, launch_mode = ?7, tags = ?8, profile_id = ?9, profile_pick = ?11
         WHERE id = ?10",
        params![
            g.name.trim(),
            platform.as_str(),
            g.exe_path,
            exe_changed,
            g.launch_args,
            g.working_dir,
            mode.as_str(),
            tags_json(&g.tags),
            g.profile_id,
            id,
            g.profile_pick.as_str()
        ],
    )?;
    fix_default_profiles(c)?;
    Ok(())
}

/// Remove a game from the LAMA library. The game itself is not touched, and
/// an installed game that is detected by a later scan is simply added again.
/// Returns artwork files LAMA itself created for the game so the caller can
/// delete them.
pub fn remove(c: &Connection, id: i64) -> AppResult<Vec<String>> {
    let files: Option<(Option<String>, Option<String>)> = c
        .query_row("SELECT custom_artwork, fetched_artwork FROM games WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((custom, fetched)) = files else {
        return Err(AppError::new(tr!("This game is no longer in your library.")));
    };
    c.execute("DELETE FROM games WHERE id = ?1", [id])?;
    Ok([custom, fetched].into_iter().flatten().collect())
}

pub fn set_hidden(c: &Connection, id: i64, hidden: bool) -> AppResult<()> {
    c.execute("UPDATE games SET hidden = ?1 WHERE id = ?2", params![hidden, id])?;
    Ok(())
}

pub fn set_notes(c: &Connection, id: i64, notes: &str) -> AppResult<()> {
    c.execute("UPDATE games SET notes = ?1 WHERE id = ?2", params![notes, id])?;
    Ok(())
}

pub fn set_favorite(c: &Connection, id: i64, favorite: bool) -> AppResult<()> {
    c.execute("UPDATE games SET favorite = ?1 WHERE id = ?2", params![favorite, id])?;
    Ok(())
}

/// Set a game's default profile (adding it to the game's profiles).
pub fn set_profile(c: &Connection, id: i64, profile_id: Option<i64>) -> AppResult<()> {
    c.execute("UPDATE games SET profile_id = ?1 WHERE id = ?2", params![profile_id, id])?;
    fix_default_profiles(c)
}

pub fn set_custom_artwork(c: &Connection, id: i64, path: Option<&str>) -> AppResult<()> {
    c.execute("UPDATE games SET custom_artwork = ?1 WHERE id = ?2", params![path, id])?;
    Ok(())
}

pub fn mark_played(c: &Connection, id: i64) -> AppResult<()> {
    c.execute(
        "UPDATE games SET last_played_at = ?1, play_count = play_count + 1 WHERE id = ?2",
        params![now_secs(), id],
    )?;
    Ok(())
}

pub fn add_playtime(c: &Connection, id: i64, secs: i64) -> AppResult<()> {
    c.execute("UPDATE games SET playtime_secs = playtime_secs + ?1 WHERE id = ?2", params![secs.max(0), id])?;
    Ok(())
}

/// Merge scan results into the library.
///
/// - New games are inserted.
/// - Known games get updated install locations, launch targets and detected
///   artwork; user edits (name, tags, custom exe, artwork) are preserved.
/// - Games the user removed are added again if they are still installed.
/// - A detected game is not added when the user already added the same game
///   manually (same executable or install folder).
/// - Detected games of a scanned platform that were not found are flagged
///   `missing` rather than deleted, so their configuration is not lost.
pub fn apply_scan(c: &mut Connection, found: &[DetectedGame], scanned: &[Platform]) -> AppResult<(usize, usize, usize)> {
    let tx = c.transaction()?;
    let now = now_secs();
    let (mut added, mut updated) = (0, 0);
    let manual_exes: Vec<String> = {
        let mut stmt = tx.prepare("SELECT exe_path FROM games WHERE detected = 0 AND exe_path IS NOT NULL")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let covered_by_manual = |d: &DetectedGame| {
        manual_exes.iter().any(|m| {
            let m = std::path::Path::new(m);
            d.exe_path.as_deref().map(|e| crate::launch::process::same_path(m, std::path::Path::new(e))).unwrap_or(false)
                || d.install_dir.as_deref().map(|dir| crate::launch::process::is_inside(m, std::path::Path::new(dir))).unwrap_or(false)
        })
    };
    for d in found {
        let existing: Option<(i64, i64)> = tx
            .query_row(
                "SELECT id, user_exe FROM games WHERE platform = ?1 AND platform_id = ?2",
                params![d.platform.as_str(), d.platform_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let mode = if d.launch_uri.is_some() || d.platform_launch { LaunchMode::Platform } else { LaunchMode::Executable };
        match existing {
            Some((id, user_exe)) => {
                tx.execute(
                    "UPDATE games SET install_dir = ?1, launch_uri = ?2, detected_artwork = ?3, missing = 0, detected = 1,
                            exe_path = CASE WHEN ?4 THEN exe_path ELSE ?5 END,
                            launch_args = CASE WHEN ?4 THEN launch_args ELSE ?6 END,
                            working_dir = CASE WHEN ?4 THEN working_dir ELSE ?7 END
                     WHERE id = ?8",
                    params![
                        d.install_dir,
                        d.launch_uri,
                        d.artwork,
                        user_exe != 0,
                        d.exe_path,
                        d.launch_args,
                        d.working_dir,
                        id
                    ],
                )?;
                updated += 1;
            }
            None if covered_by_manual(d) => {}
            None => {
                tx.execute(
                    "INSERT INTO games (name, platform, platform_id, install_dir, exe_path, launch_args, working_dir,
                                        launch_uri, launch_mode, detected_artwork, detected, added_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?11)",
                    params![
                        d.name,
                        d.platform.as_str(),
                        d.platform_id,
                        d.install_dir,
                        d.exe_path,
                        d.launch_args,
                        d.working_dir,
                        d.launch_uri,
                        mode.as_str(),
                        d.artwork,
                        now
                    ],
                )?;
                added += 1;
            }
        }
    }
    // Flag detected games of scanned platforms that were not found this time.
    let mut missing = 0;
    for p in scanned {
        let ids: Vec<String> = found.iter().filter(|d| d.platform == *p).map(|d| d.platform_id.clone()).collect();
        let mut stmt = tx.prepare("SELECT id, platform_id FROM games WHERE detected = 1 AND platform = ?1")?;
        let rows: Vec<(i64, Option<String>)> =
            stmt.query_map([p.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        drop(stmt);
        for (id, pid) in rows {
            let gone = pid.map(|pid| !ids.contains(&pid)).unwrap_or(false);
            tx.execute("UPDATE games SET missing = ?1 WHERE id = ?2", params![gone, id])?;
            if gone {
                missing += 1;
            }
        }
    }
    tx.commit()?;
    Ok((added, updated, missing))
}

/// Save the custom order: the listed games get positions 0, 1, 2, ...
pub fn set_order(c: &Connection, ids: &[i64]) -> AppResult<()> {
    let tx = c.unchecked_transaction()?;
    {
        let mut st = tx.prepare("UPDATE games SET sort_index = ?1 WHERE id = ?2")?;
        for (i, id) in ids.iter().enumerate() {
            st.execute(params![i as i64, id])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::temp_db;

    fn detected(id: &str, name: &str) -> DetectedGame {
        DetectedGame {
            platform: Platform::Steam,
            platform_id: id.into(),
            name: name.into(),
            install_dir: Some(format!("C:\\Games\\{name}")),
            exe_path: None,
            launch_args: String::new(),
            working_dir: None,
            launch_uri: Some(format!("steam://rungameid/{id}")),
            platform_launch: false,
            artwork: None,
        }
    }

    fn manual(name: &str) -> GameInput {
        GameInput {
            name: name.into(),
            platform: Platform::Manual,
            exe_path: Some("C:\\x\\game.exe".into()),
            launch_args: "-windowed".into(),
            working_dir: None,
            launch_mode: LaunchMode::Executable,
            tags: vec!["Shooter".into(), "shooter".into(), " ".into()],
            profile_id: None,
            profile_pick: ProfilePick::Default,
        }
    }

    #[test]
    fn scan_insert_update_missing_and_removed() {
        let (_d, db) = temp_db();
        db.with(|c| {
            let (a, u, m) = apply_scan(c, &[detected("730", "Counter-Strike 2"), detected("570", "Dota 2")], &[Platform::Steam])?;
            assert_eq!((a, u, m), (2, 0, 0));
            let games = list(c)?;
            assert_eq!(games.len(), 2);
            assert_eq!(games[0].launch_mode, LaunchMode::Platform);

            // User renames and removes one game.
            let cs = games.iter().find(|g| g.platform_id.as_deref() == Some("730")).unwrap().clone();
            let dota = games.iter().find(|g| g.platform_id.as_deref() == Some("570")).unwrap().clone();
            let mut input = manual("CS2");
            input.exe_path = None;
            input.launch_mode = LaunchMode::Platform;
            update(c, cs.id, &input)?;
            remove(c, dota.id)?;

            assert_eq!(list(c)?.len(), 1);

            // Rescan: the removed game is still installed, so it is added
            // again (once); the rename is kept.
            let (a, u, _) = apply_scan(c, &[detected("730", "Counter-Strike 2"), detected("570", "Dota 2")], &[Platform::Steam])?;
            assert_eq!((a, u), (1, 1));
            let (a, _, _) = apply_scan(c, &[detected("730", "Counter-Strike 2"), detected("570", "Dota 2")], &[Platform::Steam])?;
            assert_eq!(a, 0, "no duplicates on repeated scans");
            let games = list(c)?;
            assert_eq!(games.len(), 2);
            assert!(games.iter().any(|g| g.name == "CS2" && g.platform == Platform::Steam));

            // Game uninstalled: flagged missing, not deleted.
            let (_, _, m) = apply_scan(c, &[detected("570", "Dota 2")], &[Platform::Steam])?;
            assert_eq!(m, 1);
            assert!(get(c, cs.id)?.missing);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn detected_game_already_added_manually_is_not_duplicated() {
        let (_d, db) = temp_db();
        db.with(|c| {
            let mut input = manual("My Copy");
            input.exe_path = Some(r"C:\Games\Dota 2\dota2.exe".into());
            insert_manual(c, &input)?;
            let (a, _, _) = apply_scan(c, &[detected("570", "Dota 2")], &[Platform::Steam])?;
            assert_eq!(a, 0);
            assert_eq!(list(c)?.len(), 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn manual_game_crud_and_tags() {
        let (_d, db) = temp_db();
        db.with(|c| {
            let id = insert_manual(c, &manual("My Game"))?;
            let g = get(c, id)?;
            assert_eq!(g.tags, vec!["Shooter".to_string()]);
            assert!(!g.detected);
            set_favorite(c, id, true)?;
            mark_played(c, id)?;
            add_playtime(c, id, 120)?;
            let g = get(c, id)?;
            assert!(g.favorite);
            assert_eq!(g.play_count, 1);
            assert_eq!(g.playtime_secs, 120);
            remove(c, id)?;
            assert!(get(c, id).is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn user_exe_survives_rescan() {
        let (_d, db) = temp_db();
        db.with(|c| {
            apply_scan(c, &[detected("10", "Old Game")], &[Platform::Steam])?;
            let g = list(c)?.remove(0);
            let mut input = manual("Old Game");
            input.exe_path = Some("D:\\custom\\old.exe".into());
            update(c, g.id, &input)?;
            let mut d = detected("10", "Old Game");
            d.exe_path = Some("C:\\detected.exe".into());
            apply_scan(c, &[d], &[Platform::Steam])?;
            assert_eq!(get(c, g.id)?.exe_path.as_deref(), Some("D:\\custom\\old.exe"));
            Ok(())
        })
        .unwrap();
    }
    #[test]
    #[ignore = "benchmark; run with --ignored --nocapture"]
    fn bench_large_library() {
        let (_d, db) = temp_db();
        let found: Vec<DetectedGame> = (0..2000).map(|i| detected(&i.to_string(), &format!("Game {i}"))).collect();
        db.with(|c| {
            let t = std::time::Instant::now();
            apply_scan(c, &found, &[Platform::Steam])?;
            println!("apply_scan 2000 new games: {:?}", t.elapsed());
            let t = std::time::Instant::now();
            apply_scan(c, &found, &[Platform::Steam])?;
            println!("apply_scan 2000 unchanged games: {:?}", t.elapsed());
            let t = std::time::Instant::now();
            let games = list(c)?;
            println!("list {} games: {:?}", games.len(), t.elapsed());
            let t = std::time::Instant::now();
            let json = serde_json::to_string(&games).unwrap();
            println!("serialize {} bytes: {:?}", json.len(), t.elapsed());
            Ok(())
        })
        .unwrap();
    }
}
