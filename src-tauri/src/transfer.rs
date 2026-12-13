//! Export and import of profiles as JSON files. Files from earlier versions
//! may also contain environments; they are imported as profiles.
//!
//! Importing never starts anything. Every value is checked again when the
//! import is applied (the file is re-read; nothing from the preview is
//! trusted), apps whose program is not on this PC are left out, and imported
//! apps stay turned off unless the user chooses otherwise.

use crate::error::{AppError, AppResult};
use crate::launch::validate;
use crate::models::{Companion, EnvVar, Game, GamePriority, Platform, Profile, ProfileInput, ProfileKind};
use crate::storage::{games, profiles};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "lama-launcher";
pub const VERSION: u32 = 2;
const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_ITEMS: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameRef {
    pub name: String,
    pub platform: Platform,
    #[serde(default)]
    pub platform_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportApp {
    pub name: String,
    pub exe_path: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub working_dir: Option<String>,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default)]
    pub keep_open: bool,
    #[serde(default)]
    pub detect_name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportProfile {
    pub name: String,
    /// Missing in version 1 files (those profiles were for games).
    #[serde(default)]
    pub kind: Option<ProfileKind>,
    #[serde(default)]
    pub priority: GamePriority,
    #[serde(default)]
    pub game_delay_ms: u32,
    #[serde(default)]
    pub close_apps_on_exit: bool,
    #[serde(default)]
    pub apps: Vec<ExportApp>,
    #[serde(default)]
    pub game_args: String,
    #[serde(default)]
    pub game_working_dir: Option<String>,
    #[serde(default)]
    pub game_env: Vec<EnvVar>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub games: Vec<GameRef>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportEnvironment {
    pub name: String,
    #[serde(default)]
    pub close_apps_on_exit: bool,
    #[serde(default)]
    pub apps: Vec<ExportApp>,
    #[serde(default)]
    pub game: Option<GameRef>,
    /// Name of a profile (in this file or already in LAMA).
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub exported_at: i64,
    #[serde(default)]
    pub profiles: Vec<ExportProfile>,
    /// Only in files from earlier versions; imported as profiles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environments: Vec<ExportEnvironment>,
}

fn game_ref(g: &Game) -> GameRef {
    GameRef { name: g.name.clone(), platform: g.platform, platform_id: g.platform_id.clone() }
}

fn export_app(c: &Companion) -> ExportApp {
    ExportApp {
        name: c.name.clone(),
        exe_path: c.exe_path.clone(),
        args: c.args.clone(),
        working_dir: c.working_dir.clone(),
        delay_ms: c.delay_ms,
        keep_open: c.keep_open,
        detect_name: c.detect_name.clone(),
    }
}

pub fn build_export(c: &Connection, profile_ids: &[i64]) -> AppResult<ExportFile> {
    let all_games = games::list(c)?;
    let mut out = ExportFile { format: FORMAT.into(), version: VERSION, exported_at: crate::models::now_secs(), profiles: vec![], environments: vec![] };
    let all_profiles: Vec<Profile> = profiles::list(c)?;
    for id in profile_ids {
        let p = all_profiles.iter().find(|p| p.id == *id).ok_or_else(|| AppError::new(tr!("A profile you chose no longer exists.")))?;
        out.profiles.push(ExportProfile {
            name: p.name.clone(),
            kind: Some(p.kind),
            priority: p.priority,
            game_delay_ms: p.game_delay_ms,
            close_apps_on_exit: p.close_apps_on_exit,
            apps: p.companions.iter().map(export_app).collect(),
            game_args: p.game_args.clone(),
            game_working_dir: p.game_working_dir.clone(),
            game_env: p.game_env.clone(),
            notes: p.notes.clone(),
            games: all_games.iter().filter(|g| g.profile_ids.contains(&p.id)).map(game_ref).collect(),
        });
    }
    Ok(out)
}

/// Every profile in the file: its profiles, then old environments converted.
/// Each comes with notes about the conversion.
fn all_items(f: &ExportFile) -> Vec<(ExportProfile, Vec<String>)> {
    let mut out: Vec<(ExportProfile, Vec<String>)> = f.profiles.iter().map(|p| (p.clone(), vec![])).collect();
    for e in &f.environments {
        let mut notes = vec![tr!("Saved as an environment; imported as a profile.")];
        if let Some(pn) = &e.profile {
            notes.push(tr!("It used the game's profile \"{pn}\"; that profile's apps are not part of this file.", pn = pn));
        }
        let kind = if e.game.is_some() { ProfileKind::GameApps } else { ProfileKind::Apps };
        out.push((
            ExportProfile {
                name: e.name.clone(),
                kind: Some(kind),
                priority: GamePriority::Normal,
                game_delay_ms: 0,
                close_apps_on_exit: e.close_apps_on_exit,
                apps: e.apps.clone(),
                game_args: String::new(),
                game_working_dir: None,
                game_env: vec![],
                notes: e.notes.clone(),
                games: e.game.clone().into_iter().collect(),
            },
            notes,
        ));
    }
    out
}

fn kind_of(p: &ExportProfile) -> ProfileKind {
    p.kind.unwrap_or(ProfileKind::GameApps)
}

pub fn read_file(path: &str) -> AppResult<ExportFile> {
    let p = std::path::Path::new(path.trim());
    if !p.is_absolute() || !p.extension().map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) {
        return Err(AppError::new(tr!("Choose a LAMA export file (.json).")));
    }
    let meta = std::fs::metadata(p).map_err(|_| AppError::new(tr!("The file was not found.")))?;
    if meta.len() > MAX_FILE {
        return Err(AppError::new(tr!("This file is too large to be a LAMA export.")));
    }
    let text = std::fs::read_to_string(p).map_err(|_| AppError::new(tr!("The file could not be read.")))?;
    parse(&text)
}

pub fn parse(text: &str) -> AppResult<ExportFile> {
    let f: ExportFile = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| AppError::new(tr!("This is not a valid LAMA export file ({e}).", e = e)))?;
    if f.format != FORMAT {
        return Err(AppError::new(tr!("This is not a LAMA export file.")));
    }
    if f.version > VERSION {
        return Err(AppError::new(tr!("This file was made by a newer version of LAMA LAUNCHER. Update LAMA to import it.")));
    }
    if f.profiles.len() + f.environments.len() > MAX_ITEMS {
        return Err(AppError::new(tr!("This file has too many items.")));
    }
    if f.profiles.is_empty() && f.environments.is_empty() {
        return Err(AppError::new(tr!("This file has no profiles.")));
    }
    Ok(f)
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PreviewApp {
    pub name: String,
    pub exe_path: String,
    pub args: String,
    /// Why the app will be left out (None = it will be imported).
    pub problem: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    pub index: usize,
    pub kind: ProfileKind,
    pub name: String,
    /// Name it gets in LAMA (changed when the name is taken).
    pub new_name: String,
    pub apps: Vec<PreviewApp>,
    /// Games found in this library.
    pub games: Vec<String>,
    /// Games not in this library (the link is skipped).
    pub missing_games: Vec<String>,
    /// Launch options for the game, shown so they can be checked.
    pub game_options: Vec<String>,
    pub warnings: Vec<String>,
    /// The item can't be imported at all.
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub items: Vec<PreviewItem>,
}

fn find_game<'a>(all: &'a [Game], r: &GameRef) -> Option<&'a Game> {
    if let Some(pid) = &r.platform_id {
        if let Some(g) = all.iter().find(|g| g.platform == r.platform && g.platform_id.as_deref() == Some(pid.as_str())) {
            return Some(g);
        }
    }
    all.iter()
        .find(|g| g.platform == r.platform && g.name.eq_ignore_ascii_case(&r.name))
        .or_else(|| all.iter().find(|g| g.name.eq_ignore_ascii_case(&r.name)))
}

fn check_app(a: &ExportApp) -> Result<Companion, String> {
    let name = validate::name(&a.name, "app").map_err(|e| e.0)?;
    validate::executable(&a.exe_path).map_err(|_| tr!("Program not found on this PC"))?;
    validate::split_args(&a.args).map_err(|e| e.0)?;
    let working_dir = a.working_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(str::to_string);
    if let Some(d) = &working_dir {
        validate::directory(d).map_err(|_| tr!("Its working folder is not on this PC"))?;
    }
    let detect = a.detect_name.as_deref().map(str::trim).filter(|d| !d.is_empty() && d.len() <= 260).map(str::to_string);
    Ok(Companion {
        id: None,
        name,
        exe_path: a.exe_path.trim().into(),
        args: a.args.trim().into(),
        working_dir,
        enabled: false,
        delay_ms: a.delay_ms.min(600_000),
        keep_open: a.keep_open,
        detect_name: detect,
    })
}

fn unique_name(name: &str, taken: &mut Vec<String>) -> String {
    let base = name.trim();
    let mut n = base.to_string();
    let mut i = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&n)) {
        n = if i == 2 { format!("{base} (imported)") } else { format!("{base} (imported {i})") };
        i += 1;
    }
    taken.push(n.clone());
    n
}

/// What importing would do, item by item. Nothing is changed.
pub fn preview(c: &Connection, f: &ExportFile) -> AppResult<ImportPreview> {
    let all_games = games::list(c)?;
    let mut taken: Vec<String> = profiles::list(c)?.into_iter().map(|p| p.name).collect();
    let mut items = Vec::new();
    for (i, (p, notes)) in all_items(f).into_iter().enumerate() {
        let kind = kind_of(&p);
        let mut item = base_item(i, kind, &p.name, &p.apps, &mut taken);
        item.warnings.extend(notes);
        if kind.has_game() {
            for r in &p.games {
                match find_game(&all_games, r) {
                    Some(g) => item.games.push(g.name.clone()),
                    None => item.missing_games.push(r.name.clone()),
                }
            }
            if !p.game_args.trim().is_empty() {
                item.game_options.push(tr!("Extra launch arguments: {game_args}", game_args = p.game_args.trim()));
                if let Err(e) = validate::split_args(&p.game_args) {
                    item.error = Some(e.0);
                }
            }
            if let Some(d) = p.game_working_dir.as_deref().filter(|d| !d.trim().is_empty()) {
                if validate::directory(d).is_ok() {
                    item.game_options.push(tr!("Working folder: {d}", d = d));
                } else {
                    item.warnings.push(tr!("The game working folder {d} is not on this PC and is left out.", d = d));
                }
            }
            if !p.game_env.is_empty() {
                match validate::env_vars(&p.game_env) {
                    Ok(v) => v.iter().for_each(|(k, val)| item.game_options.push(tr!("Environment variable: {k}={val}", k = k, val = val))),
                    Err(e) => item.error = Some(e.0),
                }
            }
            if p.priority != GamePriority::Normal {
                item.game_options.push(if p.priority == GamePriority::High { tr!("Game priority: high") } else { tr!("Game priority: above normal") });
            }
            if p.game_delay_ms > 0 {
                item.game_options.push(tr!("Wait {game_delay_ms} s before starting the game", game_delay_ms = p.game_delay_ms / 1000));
            }
        }
        if p.notes.chars().count() > 10_000 {
            item.error = Some(tr!("The notes are too long."));
        }
        items.push(item);
    }
    Ok(ImportPreview { items })
}

fn base_item(index: usize, kind: ProfileKind, name: &str, apps: &[ExportApp], taken: &mut Vec<String>) -> PreviewItem {
    let (error, new_name) = match validate::name(name, "profile") {
        Ok(n) => (None, unique_name(&n, taken)),
        Err(e) => (Some(e.0), name.to_string()),
    };
    let mut item = PreviewItem {
        index,
        kind,
        name: name.to_string(),
        new_name,
        apps: Vec::new(),
        games: vec![],
        missing_games: vec![],
        game_options: vec![],
        warnings: vec![],
        error,
    };
    if apps.len() > 50 {
        item.error = Some(tr!("It has more than 50 apps."));
    }
    for a in apps.iter().take(50) {
        item.apps.push(PreviewApp { name: a.name.clone(), exe_path: a.exe_path.clone(), args: a.args.clone(), problem: check_app(a).err() });
    }
    item
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub profiles: usize,
    pub skipped_apps: usize,
}

/// Import the chosen items (indexes into the preview). `enable_apps` turns
/// the imported apps on.
pub fn apply(c: &mut Connection, f: &ExportFile, chosen: &[usize], enable_apps: bool) -> AppResult<ImportResult> {
    let pv = preview(c, f)?;
    let items = all_items(f);
    let all_games = games::list(c)?;
    let mut res = ImportResult::default();
    for &i in chosen {
        let (Some((p, _)), Some(item)) = (items.get(i), pv.items.iter().find(|x| x.index == i)) else { continue };
        if let Some(e) = &item.error {
            return Err(AppError::new(tr!("{name}: {e}", name = p.name, e = e)));
        }
        let kind = kind_of(p);
        let mut companions = Vec::new();
        for a in p.apps.iter().take(50) {
            match check_app(a) {
                Ok(mut comp) => {
                    comp.enabled = enable_apps;
                    companions.push(comp);
                }
                Err(_) => res.skipped_apps += 1,
            }
        }
        let game = kind.has_game();
        let input = ProfileInput {
            kind,
            name: item.new_name.clone(),
            enabled: true,
            close_apps_on_exit: p.close_apps_on_exit,
            companions,
            game_args: if game { p.game_args.trim().into() } else { String::new() },
            game_working_dir: p.game_working_dir.clone().filter(|d| game && validate::directory(d).is_ok()),
            game_env: if game { p.game_env.iter().filter(|v| !v.key.trim().is_empty()).cloned().collect() } else { vec![] },
            notes: p.notes.clone(),
            auto_rules: Vec::new(),
            priority: if game { p.priority } else { GamePriority::Normal },
            game_delay_ms: if game { p.game_delay_ms.min(600_000) } else { 0 },
            game_ids: if game { p.games.iter().filter_map(|r| find_game(&all_games, r)).map(|g| g.id).collect() } else { vec![] },
        };
        let id = profiles::create(c, &input.name)?;
        profiles::save(c, id, &input)?;
        res.profiles += 1;
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GameInput, LaunchMode};
    use crate::storage::tests::temp_db;

    fn app(name: &str, path: &str) -> Companion {
        Companion { id: None, name: name.into(), exe_path: path.into(), args: "--x".into(), working_dir: None, enabled: true, delay_ms: 100, keep_open: false, detect_name: None }
    }

    fn input(kind: ProfileKind, name: &str, apps: Vec<Companion>, game_ids: Vec<i64>) -> ProfileInput {
        ProfileInput {
            kind,
            name: name.into(),
            enabled: true,
            close_apps_on_exit: true,
            companions: apps,
            game_args: if kind.has_game() { "-high".into() } else { String::new() },
            game_working_dir: None,
            game_env: if kind.has_game() { vec![EnvVar { key: "A".into(), value: "1".into() }] } else { vec![] },
            notes: String::new(),
            auto_rules: vec![],
            priority: if kind.has_game() { GamePriority::High } else { GamePriority::Normal },
            game_delay_ms: 0,
            game_ids,
        }
    }

    #[test]
    fn export_then_import_round_trip() {
        let (_d, db) = temp_db();
        let exe = std::env::current_exe().unwrap().to_string_lossy().to_string();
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
            let pid = profiles::create(c, "Competitive")?;
            profiles::save(c, pid, &input(ProfileKind::GameApps, "Competitive", vec![app("Here", &exe), app("Gone", "C:\\definitely\\not\\here.exe")], vec![gid]))?;
            let sid = profiles::create(c, "Streaming")?;
            profiles::save(c, sid, &input(ProfileKind::Apps, "Streaming", vec![app("Here", &exe)], vec![]))?;

            let file = build_export(c, &[pid, sid])?;
            let text = serde_json::to_string_pretty(&file).unwrap();
            assert!(!text.contains("\"environments\""));
            let parsed = parse(&text)?;

            let pv = preview(c, &parsed)?;
            assert_eq!(pv.items[0].new_name, "Competitive (imported)", "name conflicts are renamed");
            assert_eq!(pv.items[0].games, vec!["CS2"]);
            assert!(pv.items[0].apps[0].problem.is_none());
            assert!(pv.items[0].apps[1].problem.is_some(), "missing program is reported");
            assert!(pv.items[0].game_options.iter().any(|o| o.contains("-high")));
            assert_eq!(pv.items[1].kind, ProfileKind::Apps);

            let res = apply(c, &parsed, &[0, 1], false)?;
            assert_eq!((res.profiles, res.skipped_apps), (2, 1));
            let all = profiles::list(c)?;
            let imported = all.iter().find(|p| p.name == "Competitive (imported)").unwrap();
            assert_eq!(imported.kind, ProfileKind::GameApps);
            assert_eq!(imported.companions.len(), 1);
            assert!(!imported.companions[0].enabled, "imported apps stay off");
            assert_eq!((imported.game_args.as_str(), imported.priority), ("-high", GamePriority::High));
            assert!(games::get(c, gid)?.profile_ids.contains(&imported.id));
            let s2 = all.iter().find(|p| p.name == "Streaming (imported)").unwrap();
            assert_eq!(s2.kind, ProfileKind::Apps);

            // A file from version 1 with an environment imports it as a profile.
            let old = format!(
                r#"{{"format":"lama-launcher","version":1,"environments":[{{"name":"Chill","apps":[{{"name":"Here","exePath":{}}}],"game":null}}]}}"#,
                serde_json::to_string(&exe).unwrap()
            );
            let old = parse(&old)?;
            let pv = preview(c, &old)?;
            assert_eq!(pv.items[0].kind, ProfileKind::Apps);
            apply(c, &old, &[0], true)?;
            let chill = profiles::list(c)?.into_iter().find(|p| p.name == "Chill").unwrap();
            assert!(chill.companions[0].enabled);
            Ok(())
        })
        .unwrap();

        assert!(parse("{}").is_err());
        assert!(parse(r#"{"format":"other","version":1,"profiles":[{"name":"x"}]}"#).is_err());
        assert!(parse(r#"{"format":"lama-launcher","version":99,"profiles":[{"name":"x"}]}"#).is_err());
        assert!(parse(r#"{"format":"lama-launcher","version":1}"#).is_err());
    }
}
