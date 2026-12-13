//! Launch profile persistence.

use crate::error::{AppError, AppResult};
use crate::models::{now_secs, Companion, EnvVar, Profile, ProfileInput};
use rusqlite::{params, Connection, OptionalExtension};

/// App lists are stored the same way for profiles (`companions`) and
/// environments (`environment_apps`). `table`/`owner` are constants, never
/// user input.
pub(crate) fn read_apps(c: &Connection, table: &str, owner: &str, owner_id: i64) -> AppResult<Vec<Companion>> {
    let mut stmt = c.prepare(&format!(
        "SELECT id, name, exe_path, args, working_dir, enabled, delay_ms, keep_open, detect_name
         FROM {table} WHERE {owner} = ?1 ORDER BY position"
    ))?;
    let rows = stmt.query_map([owner_id], |r| {
        Ok(Companion {
            id: Some(r.get(0)?),
            name: r.get(1)?,
            exe_path: r.get(2)?,
            args: r.get(3)?,
            working_dir: r.get(4)?,
            enabled: r.get::<_, i64>(5)? != 0,
            delay_ms: r.get::<_, i64>(6)?.clamp(0, u32::MAX as i64) as u32,
            keep_open: r.get::<_, i64>(7)? != 0,
            detect_name: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn companions(c: &Connection, profile_id: i64) -> AppResult<Vec<Companion>> {
    read_apps(c, "companions", "profile_id", profile_id)
}

const PROFILE_COLUMNS: &str =
    "id, name, enabled, close_apps_on_exit, created_at, updated_at, game_args, game_working_dir, game_env, notes, auto_rules, priority, game_delay_ms, kind";

fn row_to_profile(r: &rusqlite::Row) -> rusqlite::Result<(i64, Profile)> {
    let id: i64 = r.get(0)?;
    Ok((
        id,
        Profile {
            id,
            name: r.get(1)?,
            enabled: r.get::<_, i64>(2)? != 0,
            close_apps_on_exit: r.get::<_, i64>(3)? != 0,
            companions: Vec::new(),
            game_args: r.get(6)?,
            game_working_dir: r.get(7)?,
            game_env: serde_json::from_str::<Vec<EnvVar>>(&r.get::<_, String>(8)?).unwrap_or_default(),
            notes: r.get(9)?,
            auto_rules: serde_json::from_str(&r.get::<_, String>(10)?).unwrap_or_default(),
            priority: crate::models::GamePriority::parse(&r.get::<_, String>(11)?),
            game_delay_ms: r.get::<_, i64>(12)?.clamp(0, 600_000) as u32,
            kind: crate::models::ProfileKind::parse(&r.get::<_, String>(13)?),
            created_at: r.get(4)?,
            updated_at: r.get(5)?,
        },
    ))
}

pub fn list(c: &Connection) -> AppResult<Vec<Profile>> {
    let mut stmt = c.prepare(&format!("SELECT {PROFILE_COLUMNS} FROM profiles ORDER BY name COLLATE NOCASE"))?;
    let heads: Vec<(i64, Profile)> = stmt.query_map([], row_to_profile)?.collect::<Result<_, _>>()?;
    heads
        .into_iter()
        .map(|(id, mut p)| {
            p.companions = companions(c, id)?;
            Ok(p)
        })
        .collect()
}

pub fn get(c: &Connection, id: i64) -> AppResult<Option<Profile>> {
    let head = c
        .query_row(&format!("SELECT {PROFILE_COLUMNS} FROM profiles WHERE id = ?1"), [id], row_to_profile)
        .optional()?;
    match head {
        None => Ok(None),
        Some((id, mut p)) => {
            p.companions = companions(c, id)?;
            Ok(Some(p))
        }
    }
}

fn insert_companions(c: &Connection, profile_id: i64, list: &[Companion]) -> AppResult<()> {
    write_apps(c, "companions", "profile_id", profile_id, list)
}

pub(crate) fn write_apps(c: &Connection, table: &str, owner: &str, profile_id: i64, list: &[Companion]) -> AppResult<()> {
    let mut stmt = c.prepare(&format!(
        "INSERT INTO {table} ({owner}, position, name, exe_path, args, working_dir, enabled, delay_ms,
                                 keep_open, detect_name)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
    ))?;
    for (i, a) in list.iter().enumerate() {
        stmt.execute(params![
            profile_id,
            i as i64,
            a.name.trim(),
            a.exe_path,
            a.args,
            a.working_dir,
            a.enabled,
            a.delay_ms,
            a.keep_open,
            a.detect_name
        ])?;
    }
    Ok(())
}

pub fn create(c: &Connection, name: &str) -> AppResult<i64> {
    let now = now_secs();
    c.execute(
        "INSERT INTO profiles (name, enabled, created_at, updated_at) VALUES (?1, 1, ?2, ?2)",
        params![name.trim(), now],
    )?;
    Ok(c.last_insert_rowid())
}

/// Save a profile and its companion list atomically, and update which games use it.
pub fn save(c: &mut Connection, id: i64, input: &ProfileInput) -> AppResult<()> {
    let tx = c.transaction()?;
    let changed = tx.execute(
        "UPDATE profiles SET name = ?1, enabled = ?2, close_apps_on_exit = ?3, updated_at = ?4,
                game_args = ?6, game_working_dir = ?7, game_env = ?8, notes = ?9,
                auto_rules = ?10, priority = ?11, game_delay_ms = ?12, kind = ?13
         WHERE id = ?5",
        params![
            input.name.trim(),
            input.enabled,
            input.close_apps_on_exit,
            now_secs(),
            id,
            input.game_args,
            input.game_working_dir,
            serde_json::to_string(&input.game_env)?,
            input.notes,
            serde_json::to_string(&input.auto_rules)?,
            input.priority.as_str(),
            input.game_delay_ms,
            input.kind.as_str()
        ],
    )?;
    if changed == 0 {
        return Err(AppError::new(tr!("This profile no longer exists.")));
    }
    tx.execute("DELETE FROM companions WHERE profile_id = ?1", [id])?;
    insert_companions(&tx, id, &input.companions)?;
    tx.execute("DELETE FROM game_profiles WHERE profile_id = ?1", [id])?;
    {
        let mut stmt = tx.prepare("INSERT OR IGNORE INTO game_profiles (game_id, profile_id) SELECT id, ?1 FROM games WHERE id = ?2")?;
        for gid in &input.game_ids {
            stmt.execute(params![id, gid])?;
        }
    }
    crate::storage::games::repair_defaults(&tx)?;
    tx.commit()?;
    Ok(())
}

pub fn duplicate(c: &mut Connection, id: i64) -> AppResult<i64> {
    let source = get(c, id)?.ok_or_else(|| AppError::new(tr!("This profile no longer exists.")))?;
    let tx = c.transaction()?;
    let new_id = create(&tx, &format!("{} (copy)", source.name))?;
    tx.execute(
        "UPDATE profiles SET enabled = ?1, close_apps_on_exit = ?2, game_args = ?3, game_working_dir = ?4,
                game_env = ?5, notes = ?6, priority = ?8, game_delay_ms = ?9, kind = ?10
         WHERE id = ?7",
        params![
            source.enabled,
            source.close_apps_on_exit,
            source.game_args,
            source.game_working_dir,
            serde_json::to_string(&source.game_env)?,
            source.notes,
            new_id,
            source.priority.as_str(),
            source.game_delay_ms,
            source.kind.as_str()
        ],
    )?;
    insert_companions(&tx, new_id, &source.companions)?;
    tx.commit()?;
    Ok(new_id)
}

pub fn delete(c: &Connection, id: i64) -> AppResult<()> {
    // Memberships go with it; games that used it as default fall back to
    // another of their profiles, or none.
    c.execute("DELETE FROM profiles WHERE id = ?1", [id])?;
    crate::storage::games::repair_defaults(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GameInput, LaunchMode, Platform};
    use crate::storage::{games, tests::temp_db};

    fn app(name: &str) -> Companion {
        Companion {
            id: None,
            name: name.into(),
            exe_path: format!("C:\\Apps\\{name}.exe"),
            args: String::new(),
            working_dir: None,
            enabled: true,
            delay_ms: 500,
            keep_open: false,
            detect_name: None,
        }
    }

    #[test]
    fn profile_lifecycle() {
        let (_d, db) = temp_db();
        db.with(|c| {
            let gid = games::insert_manual(
                c,
                &GameInput {
                    name: "CS2".into(),
                    platform: Platform::Manual,
                    exe_path: Some("C:\\cs2.exe".into()),
                    launch_args: String::new(),
                    working_dir: None,
                    launch_mode: LaunchMode::Executable,
                    tags: vec![],
                    profile_id: None,
                    profile_pick: Default::default(),
                },
            )?;
            let id = create(c, "CS2 setup")?;
            save(
                c,
                id,
                &ProfileInput {
                    kind: Default::default(),
                    auto_rules: vec![],
                    priority: Default::default(),
                    game_delay_ms: 0,
                    name: "CS2 setup".into(),
                    enabled: true,
                    close_apps_on_exit: false,
                    companions: vec![app("Discord"), app("OBS"), app("FACEIT")],
                    game_args: "-novid".into(),
                    game_working_dir: None,
                    game_env: vec![EnvVar { key: "A".into(), value: "1".into() }],
                    notes: "Practice config".into(),
                    game_ids: vec![gid],
                },
            )?;
            let p = get(c, id)?.unwrap();
            let names: Vec<_> = p.companions.iter().map(|a| a.name.as_str()).collect();
            assert_eq!(names, ["Discord", "OBS", "FACEIT"]);
            assert_eq!(p.game_args, "-novid");
            assert_eq!(p.game_env.len(), 1);
            assert_eq!(p.notes, "Practice config");
            assert_eq!(games::get(c, gid)?.profile_id, Some(id), "first profile becomes the default");

            // Reorder + rename
            save(
                c,
                id,
                &ProfileInput {
                    kind: Default::default(),
                    auto_rules: vec![],
                    priority: Default::default(),
                    game_delay_ms: 0,
                    name: "Competitive".into(),
                    enabled: false,
                    close_apps_on_exit: true,
                    companions: vec![app("FACEIT"), app("Discord")],
                    game_args: "-novid -high".into(),
                    game_working_dir: None,
                    game_env: vec![],
                    notes: String::new(),
                    game_ids: vec![gid],
                },
            )?;
            let p = get(c, id)?.unwrap();
            assert_eq!(p.name, "Competitive");
            assert!(!p.enabled);
            assert!(p.close_apps_on_exit, "cleanup is stored per profile");
            assert_eq!(p.companions[0].name, "FACEIT");
            assert_eq!(p.companions.len(), 2);

            let copy = duplicate(c, id)?;
            let cp = get(c, copy)?.unwrap();
            assert_eq!(cp.name, "Competitive (copy)");
            assert_eq!(cp.companions.len(), 2);
            assert_eq!(cp.game_args, "-novid -high");
            assert_eq!(games::get(c, gid)?.profile_id, Some(id), "duplicate must not steal games");

            // A second profile for the same game keeps the first as default.
            let second = create(c, "Casual")?;
            save(
                c,
                second,
                &ProfileInput {
                    kind: Default::default(),
                    auto_rules: vec![],
                    priority: Default::default(),
                    game_delay_ms: 0,
                    name: "Casual".into(),
                    enabled: true,
                    close_apps_on_exit: false,
                    companions: vec![app("Spotify")],
                    game_args: String::new(),
                    game_working_dir: None,
                    game_env: vec![],
                    notes: String::new(),
                    game_ids: vec![gid],
                },
            )?;
            let g = games::get(c, gid)?;
            assert_eq!(g.profile_ids, vec![id, second]);
            assert_eq!(g.profile_id, Some(id));

            // Deleting the default falls back to the game's other profile.
            delete(c, id)?;
            assert!(get(c, id)?.is_none());
            let g = games::get(c, gid)?;
            assert_eq!(g.profile_id, Some(second));
            assert_eq!(g.profile_ids, vec![second]);

            delete(c, second)?;
            assert_eq!(games::get(c, gid)?.profile_id, None);
            assert_eq!(list(c)?.len(), 1);
            Ok(())
        })
        .unwrap();
    }
}
