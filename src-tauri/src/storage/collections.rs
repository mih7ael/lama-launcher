//! Game collections (nested, manual or smart).

use crate::error::{AppError, AppResult};
use crate::models::{now_secs, Collection, SmartRules};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

/// Collections may be nested at most this deep.
pub const MAX_DEPTH: usize = 6;

fn rules_json(rules: &Option<SmartRules>) -> Option<String> {
    rules.as_ref().and_then(|r| serde_json::to_string(r).ok())
}

pub fn list(c: &Connection) -> AppResult<Vec<Collection>> {
    let mut stmt = c.prepare("SELECT id, name, parent_id, rules, created_at FROM collections ORDER BY name COLLATE NOCASE")?;
    let mut list: Vec<Collection> = stmt
        .query_map([], |r| {
            let rules: Option<String> = r.get(3)?;
            Ok(Collection {
                id: r.get(0)?,
                name: r.get(1)?,
                parent_id: r.get(2)?,
                rules: rules.and_then(|s| serde_json::from_str(&s).ok()),
                game_ids: Vec::new(),
                created_at: r.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut stmt = c.prepare("SELECT collection_id, game_id FROM collection_games ORDER BY game_id")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (col, g) = row?;
        map.entry(col).or_default().push(g);
    }
    for col in list.iter_mut() {
        col.game_ids = map.remove(&col.id).unwrap_or_default();
    }
    Ok(list)
}

pub fn get(c: &Connection, id: i64) -> AppResult<Collection> {
    list(c)?
        .into_iter()
        .find(|x| x.id == id)
        .ok_or_else(|| AppError::new(tr!("This collection no longer exists.")))
}

fn parent_of(c: &Connection, id: i64) -> AppResult<Option<Option<i64>>> {
    Ok(c.query_row("SELECT parent_id FROM collections WHERE id = ?1", [id], |r| r.get(0)).optional()?)
}

/// Depth of `id` (1 = top level).
fn depth(c: &Connection, id: i64) -> AppResult<usize> {
    let mut d = 1;
    let mut cur = parent_of(c, id)?.flatten();
    while let Some(p) = cur {
        d += 1;
        if d > MAX_DEPTH + 1 {
            break;
        }
        cur = parent_of(c, p)?.flatten();
    }
    Ok(d)
}

/// Height of the subtree below `id` (1 = no children).
fn height(c: &Connection, id: i64, guard: usize) -> AppResult<usize> {
    if guard > MAX_DEPTH + 1 {
        return Ok(guard);
    }
    let mut stmt = c.prepare("SELECT id FROM collections WHERE parent_id = ?1")?;
    let kids: Vec<i64> = stmt.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut h = 1;
    for k in kids {
        h = h.max(1 + height(c, k, guard + 1)?);
    }
    Ok(h)
}

/// Check that `id` (None = new) may be placed under `parent`.
fn check_parent(c: &Connection, id: Option<i64>, parent: Option<i64>) -> AppResult<()> {
    let Some(p) = parent else { return Ok(()) };
    if parent_of(c, p)?.is_none() {
        return Err(AppError::new(tr!("The folder you chose no longer exists.")));
    }
    // No cycles: the new parent must not be the collection or inside it.
    let mut cur = Some(p);
    while let Some(x) = cur {
        if Some(x) == id {
            return Err(AppError::new(tr!("A collection can't be moved into itself.")));
        }
        cur = parent_of(c, x)?.flatten();
    }
    let below = match id {
        Some(i) => height(c, i, 1)?,
        None => 1,
    };
    if depth(c, p)? + below > MAX_DEPTH {
        return Err(AppError::new(tr!("Collections can be nested at most {MAX_DEPTH} levels deep.", MAX_DEPTH = MAX_DEPTH)));
    }
    Ok(())
}

pub fn create(c: &Connection, name: &str, parent: Option<i64>, rules: &Option<SmartRules>) -> AppResult<i64> {
    check_parent(c, None, parent)?;
    c.execute(
        "INSERT INTO collections (name, parent_id, rules, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![name.trim(), parent, rules_json(rules), now_secs()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn update(c: &Connection, id: i64, name: &str, parent: Option<i64>, rules: &Option<SmartRules>) -> AppResult<()> {
    check_parent(c, Some(id), parent)?;
    let changed = c.execute(
        "UPDATE collections SET name = ?1, parent_id = ?2, rules = ?3 WHERE id = ?4",
        params![name.trim(), parent, rules_json(rules), id],
    )?;
    if changed == 0 {
        return Err(AppError::new(tr!("This collection no longer exists.")));
    }
    if rules.is_some() {
        c.execute("DELETE FROM collection_games WHERE collection_id = ?1", [id])?;
    }
    Ok(())
}

/// Delete a collection. Collections inside it move up one level; games are
/// not affected.
pub fn delete(c: &mut Connection, id: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    let Some(parent) = parent_of(&tx, id)? else {
        return Err(AppError::new(tr!("This collection no longer exists.")));
    };
    tx.execute("UPDATE collections SET parent_id = ?1 WHERE parent_id = ?2", params![parent, id])?;
    tx.execute("DELETE FROM collections WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

/// Add or remove games from a (manual) collection.
pub fn change_games(c: &mut Connection, id: i64, add: &[i64], remove: &[i64]) -> AppResult<()> {
    let rules: Option<Option<String>> = c.query_row("SELECT rules FROM collections WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    match rules {
        None => return Err(AppError::new(tr!("This collection no longer exists."))),
        Some(Some(_)) => return Err(AppError::new(tr!("Games are added to smart collections by their rules."))),
        Some(None) => {}
    }
    let tx = c.transaction()?;
    for g in add {
        tx.execute(
            "INSERT OR IGNORE INTO collection_games (collection_id, game_id) SELECT ?1, id FROM games WHERE id = ?2",
            params![id, g],
        )?;
    }
    for g in remove {
        tx.execute("DELETE FROM collection_games WHERE collection_id = ?1 AND game_id = ?2", params![id, g])?;
    }
    tx.commit()?;
    Ok(())
}

/// Set which manual collections a game belongs to.
pub fn set_for_game(c: &mut Connection, game_id: i64, ids: &[i64]) -> AppResult<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM collection_games WHERE game_id = ?1", [game_id])?;
    for id in ids {
        tx.execute(
            "INSERT OR IGNORE INTO collection_games (collection_id, game_id)
             SELECT id, ?2 FROM collections WHERE id = ?1 AND rules IS NULL",
            params![id, game_id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GameInput, LaunchMode, Platform, Rule};
    use crate::storage::{games, tests::temp_db};

    fn game(c: &Connection, name: &str) -> i64 {
        games::insert_manual(
            c,
            &GameInput {
                name: name.into(),
                platform: Platform::Manual,
                exe_path: Some(format!("C:\\{name}.exe")),
                launch_args: String::new(),
                working_dir: None,
                launch_mode: LaunchMode::Executable,
                tags: vec![],
                profile_id: None,
                profile_pick: Default::default(),
            },
        )
        .unwrap()
    }

    #[test]
    fn nesting_membership_and_delete() {
        let (_d, db) = temp_db();
        db.with(|c| {
            let a = game(c, "A");
            let b = game(c, "B");
            let shooters = create(c, "Shooters", None, &None)?;
            let comp = create(c, "Competitive", Some(shooters), &None)?;
            change_games(c, comp, &[a, b, 9999], &[])?;
            assert_eq!(get(c, comp)?.game_ids, vec![a, b], "unknown game ids are ignored");
            change_games(c, comp, &[], &[b])?;
            assert_eq!(get(c, comp)?.game_ids, vec![a]);

            // No cycles.
            assert!(update(c, shooters, "Shooters", Some(comp), &None).is_err());
            assert!(update(c, comp, "Competitive", Some(comp), &None).is_err());

            // Depth limit.
            let mut parent = comp;
            for i in 3..=MAX_DEPTH {
                parent = create(c, &format!("L{i}"), Some(parent), &None)?;
            }
            assert!(create(c, "too deep", Some(parent), &None).is_err());
            assert!(update(c, shooters, "Shooters", Some(parent), &None).is_err());

            // Smart collections hold no hand-picked games.
            let smart = Some(SmartRules { match_all: true, rules: vec![Rule::Favorite { not: false }] });
            let fav = create(c, "Favs", None, &smart)?;
            assert!(change_games(c, fav, &[a], &[]).is_err());
            set_for_game(c, b, &[shooters, fav])?;
            assert_eq!(get(c, shooters)?.game_ids, vec![b]);
            assert!(get(c, fav)?.game_ids.is_empty());
            assert_eq!(get(c, fav)?.rules, smart);

            // Deleting a folder moves its children up; removing a game drops it from collections.
            delete(c, shooters)?;
            assert_eq!(get(c, comp)?.parent_id, None);
            games::remove(c, a)?;
            assert!(get(c, comp)?.game_ids.is_empty());
            Ok(())
        })
        .unwrap();
    }
}
