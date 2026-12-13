//! Play session history. One row is written when a session ends; nothing is
//! updated while a game runs.

use crate::error::AppResult;
use crate::models::Session;
use rusqlite::{params, Connection};

/// Oldest rows are dropped beyond this, so the table stays small.
const MAX_ROWS: i64 = 20_000;

pub fn insert(c: &Connection, s: &Session) -> AppResult<i64> {
    c.execute(
        "INSERT INTO sessions (game_id, game_name, profile_id, profile_name, started_at, ended_at, duration_secs, apps, outcome)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            s.game_id,
            s.game_name,
            s.profile_id,
            s.profile_name,
            s.started_at,
            s.ended_at,
            s.duration_secs,
            serde_json::to_string(&s.apps).unwrap_or_else(|_| "[]".into()),
            s.outcome
        ],
    )?;
    let id = c.last_insert_rowid();
    c.execute(
        "DELETE FROM sessions WHERE id IN (SELECT id FROM sessions ORDER BY started_at DESC LIMIT -1 OFFSET ?1)",
        [MAX_ROWS],
    )?;
    Ok(id)
}

/// Newest first. `game_id` limits it to one game.
pub fn list(c: &Connection, game_id: Option<i64>, limit: u32) -> AppResult<Vec<Session>> {
    let mut stmt = c.prepare(
        "SELECT id, game_id, game_name, profile_id, profile_name, started_at, ended_at, duration_secs, apps, outcome
         FROM sessions WHERE (?1 IS NULL OR game_id = ?1) ORDER BY started_at DESC LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![game_id, limit.clamp(1, 5000)], |r| {
            Ok(Session {
                id: r.get(0)?,
                game_id: r.get(1)?,
                game_name: r.get(2)?,
                profile_id: r.get(3)?,
                profile_name: r.get(4)?,
                started_at: r.get(5)?,
                ended_at: r.get(6)?,
                duration_secs: r.get(7)?,
                apps: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
                outcome: r.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Delete the history (of one game, or all). Playtime totals on the games are kept.
pub fn clear(c: &Connection, game_id: Option<i64>) -> AppResult<usize> {
    Ok(c.execute("DELETE FROM sessions WHERE (?1 IS NULL OR game_id = ?1)", params![game_id])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::temp_db;

    fn s(game: Option<i64>, at: i64) -> Session {
        Session {
            id: 0,
            game_id: game,
            game_name: "G".into(),
            profile_id: None,
            profile_name: Some("P".into()),
            started_at: at,
            ended_at: Some(at + 60_000),
            duration_secs: Some(60),
            apps: vec!["Discord".into()],
            outcome: "closed".into(),
        }
    }

    #[test]
    fn insert_list_clear() {
        let (_d, db) = temp_db();
        db.with(|c| {
            insert(c, &s(None, 1))?;
            insert(c, &s(None, 3))?;
            insert(c, &s(None, 2))?;
            let all = list(c, None, 10)?;
            assert_eq!(all.iter().map(|x| x.started_at).collect::<Vec<_>>(), [3, 2, 1]);
            assert_eq!(all[0].apps, ["Discord"]);
            assert_eq!(list(c, None, 2)?.len(), 2);
            assert_eq!(clear(c, None)?, 3);
            assert!(list(c, None, 10)?.is_empty());
            Ok(())
        })
        .unwrap();
    }
}
