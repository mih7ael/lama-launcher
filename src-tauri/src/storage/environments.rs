//! Environments were merged into profiles (schema v6). This only holds the
//! one-time migration. The old `environments` tables are left in place (each
//! row records the profile it became), so nothing is deleted.

use crate::error::AppResult;
use crate::models::{now_secs, Companion, ProfileKind};
use rusqlite::{params, Connection};

use super::profiles::{read_apps, write_apps};

fn same_app(a: &Companion, b: &Companion) -> bool {
    a.exe_path.eq_ignore_ascii_case(&b.exe_path) && a.args.trim().eq_ignore_ascii_case(b.args.trim())
}

/// Turn every environment into a profile:
/// - its apps (in order, with delays, arguments and cleanup settings);
/// - its game becomes one of the profile's games;
/// - when it used one of the game's profiles, that profile's apps (those not
///   already in the list) and game options are added, so launching it does
///   the same as before.
pub fn merge_into_profiles(c: &Connection) -> AppResult<()> {
    let rows: Vec<(i64, String, bool, Option<i64>, Option<i64>, String)> = {
        let mut stmt = c.prepare(
            "SELECT id, name, close_apps_on_exit, game_id, profile_id, notes FROM environments
             WHERE merged_into_profile IS NULL ORDER BY id",
        )?;
        let r = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0, r.get(3)?, r.get(4)?, r.get(5)?)))?
            .collect::<Result<_, _>>()?;
        r
    };
    for (env_id, name, close, game_id, profile_id, notes) in rows {
        let mut apps = read_apps(c, "environment_apps", "environment_id", env_id)?;
        let mut options: (String, Option<String>, String, String, i64) = (String::new(), None, "[]".into(), "normal".into(), 0);
        if let Some(pid) = profile_id {
            for a in read_apps(c, "companions", "profile_id", pid)? {
                if !apps.iter().any(|x| same_app(x, &a)) {
                    apps.push(a);
                }
            }
            options = c.query_row(
                "SELECT game_args, game_working_dir, game_env, priority, game_delay_ms FROM profiles WHERE id = ?1",
                [pid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        }
        let kind = if game_id.is_some() { ProfileKind::GameApps } else { ProfileKind::Apps };
        // Keep names unique next to the existing profiles.
        let mut new_name = name.clone();
        let mut n = 1;
        while c.query_row("SELECT COUNT(*) FROM profiles WHERE name = ?1 COLLATE NOCASE", [&new_name], |r| r.get::<_, i64>(0))? > 0 {
            new_name = if n == 1 { format!("{name} (environment)") } else { format!("{name} (environment {n})") };
            n += 1;
        }
        let now = now_secs();
        c.execute(
            "INSERT INTO profiles (name, enabled, close_apps_on_exit, created_at, updated_at, game_args, game_working_dir, game_env,
                                   notes, kind, priority, game_delay_ms)
             VALUES (?1, 1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![new_name, close, now, options.0, options.1, options.2, notes, kind.as_str(), options.3, options.4],
        )?;
        let new_id = c.last_insert_rowid();
        for a in apps.iter_mut() {
            a.id = None;
        }
        write_apps(c, "companions", "profile_id", new_id, &apps)?;
        if let Some(g) = game_id {
            c.execute("INSERT OR IGNORE INTO game_profiles (game_id, profile_id) VALUES (?1, ?2)", params![g, new_id])?;
        }
        c.execute("UPDATE environments SET merged_into_profile = ?1 WHERE id = ?2", params![new_id, env_id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{migrate, profiles, MIGRATIONS};

    /// Build a v5 database with environments, then run the v6 migration.
    #[test]
    fn environments_become_profiles() {
        let mut c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for sql in &MIGRATIONS[..5] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "user_version", 5).unwrap();
        c.execute_batch(
            r#"
            INSERT INTO games (id, name, platform, launch_args, launch_mode, tags, detected, missing, added_at, play_count, playtime_secs)
              VALUES (1, 'CS2', 'manual', '', 'executable', '[]', 0, 0, 0, 0, 0);
            INSERT INTO profiles (id, name, enabled, close_apps_on_exit, created_at, updated_at, game_args) VALUES (1, 'Competitive', 1, 0, 0, 0, '-high');
            INSERT INTO companions (profile_id, position, name, exe_path) VALUES (1, 0, 'FACEIT', 'C:\F\faceit.exe');
            INSERT INTO companions (profile_id, position, name, exe_path) VALUES (1, 1, 'Discord', 'C:\D\Update.exe');
            INSERT INTO profiles (id, name, enabled, close_apps_on_exit, created_at, updated_at) VALUES (2, 'Empty', 1, 0, 0, 0);
            INSERT INTO environments (id, name, close_apps_on_exit, game_id, profile_id, notes, created_at, updated_at)
              VALUES (1, 'Streaming', 1, NULL, NULL, 'scene main', 0, 0);
            INSERT INTO environment_apps (environment_id, position, name, exe_path, delay_ms, keep_open) VALUES (1, 0, 'OBS', 'C:\O\obs64.exe', 2000, 0);
            INSERT INTO environment_apps (environment_id, position, name, exe_path, delay_ms, keep_open) VALUES (1, 1, 'Spotify', 'C:\S\Spotify.exe', 0, 1);
            INSERT INTO environments (id, name, close_apps_on_exit, game_id, profile_id, notes, created_at, updated_at)
              VALUES (2, 'Competitive', 0, 1, 1, '', 0, 0);
            INSERT INTO environment_apps (environment_id, position, name, exe_path) VALUES (2, 0, 'Discord', 'C:\D\Update.exe');
            INSERT INTO environments (id, name, close_apps_on_exit, game_id, profile_id, notes, created_at, updated_at)
              VALUES (3, 'Just play', 0, 1, NULL, '', 0, 0);
            "#,
        )
        .unwrap();
        migrate(&mut c).unwrap();

        let all = profiles::list(&c).unwrap();
        let get = |n: &str| all.iter().find(|p| p.name == n).unwrap_or_else(|| panic!("{n} missing"));
        // Existing profiles: with apps -> game + apps, without -> game only.
        assert_eq!(get("Competitive").kind, ProfileKind::GameApps);
        assert_eq!(get("Empty").kind, ProfileKind::GameApps);

        let s = get("Streaming");
        assert_eq!(s.kind, ProfileKind::Apps);
        assert!(s.close_apps_on_exit);
        assert_eq!(s.notes, "scene main");
        assert_eq!(s.companions.iter().map(|a| (a.name.as_str(), a.delay_ms, a.keep_open)).collect::<Vec<_>>(), [("OBS", 2000, false), ("Spotify", 0, true)]);

        // Name taken -> renamed; the used profile's apps are added once; options copied.
        let c2 = get("Competitive (environment)");
        assert_eq!(c2.kind, ProfileKind::GameApps);
        assert_eq!(c2.companions.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Discord", "FACEIT"]);
        assert_eq!(c2.game_args, "-high");
        let games: Vec<i64> = c.prepare("SELECT game_id FROM game_profiles WHERE profile_id = ?1").unwrap()
            .query_map([c2.id], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(games, vec![1]);

        assert_eq!(get("Just play").kind, ProfileKind::GameApps);

        // Old rows are kept and point at their profile.
        let merged: i64 = c.query_row("SELECT COUNT(*) FROM environments WHERE merged_into_profile IS NOT NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(merged, 3);
        // Running the migration again changes nothing.
        merge_into_profiles(&c).unwrap();
        assert_eq!(profiles::list(&c).unwrap().len(), all.len());
    }
}
