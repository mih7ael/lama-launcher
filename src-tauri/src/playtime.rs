//! Import playtime that store apps already keep on this PC, so LAMA's stats
//! don't start at zero. Read-only, local files only, run with a scan.
//!
//! - Steam: `userdata/<user>/config/localconfig.vdf` (minutes and last played).
//! - GOG Galaxy: its `galaxy-2.0.db` (minutes per game).
//!
//! Other stores (Epic, EA, Ubisoft, Battle.net, Xbox) keep playtime only on
//! their servers. LAMA keeps the larger of its own and the store's number,
//! so importing again never adds time twice.

use crate::error::AppResult;
use rusqlite::{params, Connection, OpenFlags};
use std::collections::HashMap;
use std::path::Path;

/// Store playtime per game: platform id -> (seconds, last played unix secs).
pub type Times = HashMap<String, (i64, i64)>;

fn merge(into: &mut Times, id: String, secs: i64, last: i64) {
    let e = into.entry(id).or_insert((0, 0));
    e.0 = e.0.max(secs);
    e.1 = e.1.max(last);
}

pub fn steam_times(steam_root: &Path) -> Times {
    let mut out = Times::new();
    let Ok(users) = std::fs::read_dir(steam_root.join("userdata")) else { return out };
    for u in users.flatten() {
        let file = u.path().join("config").join("localconfig.vdf");
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        parse_steam(&text, &mut out);
    }
    out
}

fn parse_steam(text: &str, out: &mut Times) {
    let root = crate::detection::vdf::parse(text);
    let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
        .iter()
        .try_fold(&root, |node, key| node.get(key));
    let Some(apps) = apps else { return };
    for (id, app) in apps.entries() {
        if !id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let mins: i64 = app.str("Playtime").and_then(|s| s.parse().ok()).unwrap_or(0);
        let last: i64 = app.str("LastPlayed").and_then(|s| s.parse().ok()).unwrap_or(0);
        if mins > 0 || last > 0 {
            merge(out, id.clone(), mins.max(0) * 60, last.max(0));
        }
    }
}

pub fn gog_times() -> Times {
    let mut out = Times::new();
    let base = std::env::var_os("ProgramData").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\ProgramData".into());
    let db = base.join("GOG.com").join("Galaxy").join("storage").join("galaxy-2.0.db");
    if db.is_file() {
        let _ = read_gog(&db, &mut out);
    }
    out
}

fn read_gog(db: &Path, out: &mut Times) -> rusqlite::Result<()> {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    c.busy_timeout(std::time::Duration::from_millis(500))?;
    let mut st = c.prepare("SELECT releaseKey, MAX(minutesInGame) FROM GameTimes WHERE releaseKey LIKE 'gog\\_%' ESCAPE '\\' GROUP BY releaseKey")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for (key, mins) in rows.flatten() {
        if mins > 0 {
            merge(out, key.trim_start_matches("gog_").to_string(), mins * 60, 0);
        }
    }
    Ok(())
}

/// Raise LAMA's playtime and last-played date where a store knows more.
/// Returns how many games changed.
pub fn apply(c: &Connection, platform: &str, times: &Times) -> AppResult<usize> {
    if times.is_empty() {
        return Ok(0);
    }
    let mut changed = 0;
    let mut st = c.prepare(
        "UPDATE games SET playtime_secs = MAX(playtime_secs, ?1),
                imported_playtime_secs = MAX(imported_playtime_secs, ?1),
                last_played_at = CASE WHEN ?2 > COALESCE(last_played_at, 0) THEN ?2 ELSE last_played_at END
          WHERE platform = ?3 AND platform_id = ?4
            AND (playtime_secs < ?1 OR imported_playtime_secs < ?1 OR ?2 > COALESCE(last_played_at, 0))",
    )?;
    for (id, (secs, last)) in times {
        changed += st.execute(params![secs, if *last > 0 { *last } else { 0 }, platform, id])?;
    }
    Ok(changed)
}

/// Import from every supported store. Errors are ignored: this is a bonus.
pub fn import_all(c: &Connection) -> usize {
    let mut n = 0;
    if let Some(root) = crate::detection::steam::steam_root() {
        n += apply(c, "steam", &steam_times(&root)).unwrap_or(0);
    }
    n += apply(c, "gog", &gog_times()).unwrap_or(0);
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steam_localconfig() {
        let text = r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" {
            "730" { "LastPlayed" "1700000000" "Playtime" "125" "Playtime2wks" "3" }
            "440" { "cloud" { "last_sync_state" "synchronized" } }
        } } } } }"#;
        let mut t = Times::new();
        parse_steam(text, &mut t);
        assert_eq!(t.get("730"), Some(&(125 * 60, 1_700_000_000)));
        assert!(!t.contains_key("440"));
    }

    #[test]
    fn keeps_the_larger_number_and_never_adds_twice() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE games (platform TEXT, platform_id TEXT, playtime_secs INTEGER, last_played_at INTEGER, imported_playtime_secs INTEGER NOT NULL DEFAULT 0);
            INSERT INTO games (platform, platform_id, playtime_secs, last_played_at) VALUES ('steam','730',600,NULL), ('steam','10',99999,5), ('epic','730',0,NULL);").unwrap();
        let t: Times = [("730".to_string(), (7500, 1_700_000_000)), ("10".to_string(), (60, 0))].into_iter().collect();
        assert_eq!(apply(&c, "steam", &t).unwrap(), 2, "game 10 only records the store's number");
        assert_eq!(apply(&c, "steam", &t).unwrap(), 0, "a second import changes nothing");
        let rows: Vec<(String, String, i64, Option<i64>)> = c
            .prepare("SELECT platform, platform_id, playtime_secs, last_played_at FROM games ORDER BY rowid").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().flatten().collect();
        assert_eq!(rows[0], ("steam".into(), "730".into(), 7500, Some(1_700_000_000)));
        assert_eq!(rows[1].2, 99999);
        let imported: i64 = c.query_row("SELECT imported_playtime_secs FROM games WHERE platform_id = '730' AND platform = 'steam'", [], |r| r.get(0)).unwrap();
        assert_eq!(imported, 7500);
        assert_eq!(rows[2].2, 0, "other stores are untouched");
    }
}

#[cfg(test)]
mod real {
    /// Reads this PC's Steam / GOG data (read-only). Run with --ignored.
    #[test]
    #[ignore]
    fn real_store_times() {
        let steam = crate::detection::steam::steam_root().map(|r| super::steam_times(&r)).unwrap_or_default();
        let gog = super::gog_times();
        println!("steam games with playtime: {}, gog: {}", steam.len(), gog.len());
        let mut v: Vec<_> = steam.iter().collect();
        v.sort_by_key(|(_, (s, _))| -s);
        for (id, (s, l)) in v.iter().take(5) {
            println!("steam {id}: {} h, last {l}", s / 3600);
        }
    }
}
