//! Tauri commands - the only interface the frontend has to the system.
//! Every path and value coming from the UI is validated here before use.
//! Commands are `async` so they run off the UI thread.

use crate::artwork;
use crate::detection;
use crate::error::{AppError, AppResult};
use crate::launch::apps::{Requester, TrackedApp};
use crate::launch::checks::{self, AppPreview, Check, Level};
use crate::launch::{self, validate, GameOverrides, ProfileRun, RunState, LaunchPlan, LaunchStatus, LaunchStep, StepResult};
use crate::models::{
    now_millis, AutoRule, AppCandidate, Collection, Companion, ProfileKind, Rule, SmartRules, Game, GameInput, LaunchMode, Profile, ProfileInput, ProfilePick,
    ScanResult,
};
use crate::settings::Settings;
use crate::state::{AppHost, AppState, EVENT_LAUNCH_STATUS, EVENT_PROFILE_RUN, EVENT_SETTINGS_CHANGED};
use crate::storage::{collections, games, profiles, sessions};
use crate::system;
use serde::Serialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

type Cmd<T> = Result<T, AppError>;

/// Run blocking work on the blocking thread pool.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> Cmd<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::new(tr!("Background task failed: {e}", e = e)))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    settings: Settings,
    games: Vec<Game>,
    profiles: Vec<Profile>,
    collections: Vec<Collection>,
    profile_runs: Vec<ProfileRun>,
    launches: Vec<LaunchStatus>,
    notices: Vec<String>,
    version: String,
    data_dir: String,
    /// First load since LAMA started (the window may be rebuilt later).
    startup: bool,
    /// Page to open (the quick menu asked while the window was unloaded).
    open_page: Option<String>,
}

static BOOTSTRAPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn load_bootstrap(app: &AppHandle, state: &AppState) -> AppResult<Bootstrap> {
    let (games, profiles, collections) = state.db.with(|c| Ok((games::list(c)?, profiles::list(c)?, collections::list(c)?)))?;
    Ok(Bootstrap {
        settings: state.settings(),
        games,
        profiles,
        collections,
        profile_runs: state.launches.profile_runs(),
        launches: state.launches.statuses(),
        notices: std::mem::take(&mut *state.notices.lock().unwrap_or_else(|e| e.into_inner())),
        version: app.package_info().version.to_string(),
        data_dir: state.data_dir.to_string_lossy().to_string(),
        startup: !BOOTSTRAPPED.swap(true, std::sync::atomic::Ordering::SeqCst),
        open_page: crate::PENDING_PAGE.lock().unwrap_or_else(|e| e.into_inner()).take(),
    })
}

#[tauri::command]
pub async fn bootstrap(app: AppHandle, state: State<'_, AppState>) -> Cmd<Bootstrap> {
    load_bootstrap(&app, &state)
}

// ---------------------------------------------------------------- library

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResponse {
    result: ScanResult,
    games: Vec<Game>,
}

pub fn run_scan(state: &AppState) -> AppResult<ScanResponse> {
    let _guard = state.scan_lock.lock().unwrap_or_else(|e| e.into_inner());
    let t = Instant::now();
    let out = detection::scan(&state.settings());
    let (added, updated, missing) = state.db.with(|c| games::apply_scan(c, &out.games, &out.scanned))?;
    if state.settings().import_playtime {
        let _ = state.db.with(|c| Ok(crate::playtime::import_all(c)));
    }
    let games = state.db.with(|c| games::list(c))?;
    Ok(ScanResponse {
        result: ScanResult {
            added,
            updated,
            missing,
            found: out.games.len(),
            errors: out.errors,
            duration_ms: t.elapsed().as_millis() as u64,
        },
        games,
    })
}

#[tauri::command]
pub async fn scan_games(app: AppHandle) -> Cmd<ScanResponse> {
    let a = app.clone();
    let res = blocking(move || run_scan(&a.state::<AppState>())).await;
    // Cover art for new games is fetched in the background.
    crate::covers::refresh(&app, None);
    res
}

fn clean_opt(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Validate and normalize game input. `require_exe` is false only for
/// detected games that launch through their platform.
fn validate_game_input(mut g: GameInput, require_exe: bool) -> AppResult<GameInput> {
    g.name = validate::name(&g.name, "game")?;
    g.exe_path = clean_opt(&g.exe_path);
    g.working_dir = clean_opt(&g.working_dir);
    g.launch_args = g.launch_args.trim().to_string();
    match &g.exe_path {
        Some(p) => {
            validate::executable(p)?;
        }
        None if require_exe => return Err(AppError::new(tr!("Please choose the game's executable (.exe) file."))),
        None => {}
    }
    validate::split_args(&g.launch_args)?;
    if let Some(d) = &g.working_dir {
        validate::directory(d)?;
    }
    Ok(g)
}

fn check_profile_exists(state: &AppState, id: Option<i64>) -> AppResult<()> {
    if let Some(p) = id {
        state.db.with(|c| profiles::get(c, p))?.ok_or_else(|| AppError::new(tr!("That profile no longer exists.")))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn add_game(app: AppHandle, state: State<'_, AppState>, input: GameInput) -> Cmd<Game> {
    let input = validate_game_input(input, true)?;
    check_profile_exists(&state, input.profile_id)?;
    let game = state.db.with(|c| {
        let id = games::insert_manual(c, &input)?;
        games::get(c, id)
    })?;
    crate::covers::refresh(&app, None);
    Ok(game)
}

#[tauri::command]
pub async fn update_game(state: State<'_, AppState>, id: i64, input: GameInput) -> Cmd<Game> {
    let current = state.db.with(|c| games::get(c, id))?;
    let needs_exe = input.launch_mode == LaunchMode::Executable || !current.detected;
    let input = validate_game_input(input, needs_exe)?;
    check_profile_exists(&state, input.profile_id)?;
    state.db.with(|c| {
        games::update(c, id, &input)?;
        games::get(c, id)
    })
}

#[tauri::command]
pub async fn remove_game(state: State<'_, AppState>, id: i64) -> Cmd<()> {
    let files = state.db.with(|c| games::remove(c, id))?;
    for f in files {
        artwork::delete_own(&state.data_dir, Some(&f));
    }
    Ok(())
}

#[tauri::command]
pub async fn set_favorite(state: State<'_, AppState>, id: i64, favorite: bool) -> Cmd<Game> {
    state.db.with(|c| {
        games::set_favorite(c, id, favorite)?;
        games::get(c, id)
    })
}

#[tauri::command]
pub async fn set_game_hidden(state: State<'_, AppState>, id: i64, hidden: bool) -> Cmd<Game> {
    state.db.with(|c| {
        games::set_hidden(c, id, hidden)?;
        games::get(c, id)
    })
}

#[tauri::command]
pub async fn set_game_notes(state: State<'_, AppState>, id: i64, notes: String) -> Cmd<Game> {
    if notes.chars().count() > 10_000 {
        return Err(AppError::new(tr!("The notes are too long (10,000 characters at most).")));
    }
    state.db.with(|c| {
        games::set_notes(c, id, notes.trim_end())?;
        games::get(c, id)
    })
}

#[tauri::command]
pub async fn set_game_profile(state: State<'_, AppState>, id: i64, profile_id: Option<i64>) -> Cmd<Game> {
    state.db.with(|c| {
        if let Some(p) = profile_id {
            profiles::get(c, p)?.ok_or_else(|| AppError::new(tr!("That profile no longer exists.")))?;
        }
        games::set_profile(c, id, profile_id)?;
        games::get(c, id)
    })
}

#[tauri::command]
pub async fn set_game_artwork(state: State<'_, AppState>, id: i64, path: String) -> Cmd<Game> {
    state.db.with(|c| games::get(c, id))?;
    let target = artwork::import_image(&state.data_dir, id, &path)?;
    let old = state.db.with(|c| games::custom_artwork(c, id))?;
    state.db.with(|c| games::set_custom_artwork(c, id, Some(&target.to_string_lossy())))?;
    artwork::delete_own(&state.data_dir, old.as_deref());
    state.db.with(|c| games::get(c, id))
}

/// Look up cover art for one game now ("Find cover art").
#[tauri::command]
pub async fn find_game_artwork(app: AppHandle, state: State<'_, AppState>, id: i64) -> Cmd<crate::covers::Found> {
    state.db.with(|c| games::get(c, id))?;
    blocking(move || crate::covers::find_one(&app, id)).await
}

#[tauri::command]
pub async fn clear_game_artwork(state: State<'_, AppState>, id: i64) -> Cmd<Game> {
    let old = state.db.with(|c| games::custom_artwork(c, id))?;
    state.db.with(|c| games::set_custom_artwork(c, id, None))?;
    artwork::delete_own(&state.data_dir, old.as_deref());
    state.db.with(|c| games::get(c, id))
}

#[tauri::command]
pub async fn open_game_folder(state: State<'_, AppState>, id: i64) -> Cmd<()> {
    let g = state.db.with(|c| games::get(c, id))?;
    let dir = g
        .install_dir
        .map(PathBuf::from)
        .or_else(|| g.exe_path.and_then(|e| PathBuf::from(e).parent().map(|p| p.to_path_buf())))
        .ok_or_else(|| AppError::new(tr!("The install folder of this game is unknown.")))?;
    system::open_folder(&dir)
}

// ---------------------------------------------------------------- launching

/// Close a game LAMA is tracking as running. The UI asks for confirmation first.
#[tauri::command]
pub async fn stop_game(state: State<'_, AppState>, id: i64) -> Cmd<()> {
    // Also games LAMA didn't start (Play on a game that is already running):
    // only processes recognised as this game are closed, after the user
    // confirmed.
    let game = state.db.with(|c| games::get(c, id))?;
    blocking(move || {
        if launch::find_running_game(&game).is_none() {
            return Err(AppError::new(tr!("This game is not running.")));
        }
        launch::stop_game(&game)
    })
    .await
}

/// The profile Play uses for a game when the user does not pick one.
/// The profile chosen automatically, and why when a rule picked it.
/// Rules (active environment, time of day) win over the game's default or
/// last-used profile.
pub(crate) fn auto_profile(game: &Game, all: &[Profile], running: &[i64], (day, minute): (u8, u16)) -> (Option<i64>, Option<String>) {
    // Only profiles still linked to this game: unlinking a profile must stop
    // its apps from starting with the game, even if it was used last time.
    let usable = |id: &i64| game.profile_ids.contains(id) && all.iter().any(|p| p.id == *id && p.enabled);
    for id in &game.profile_ids {
        let Some(p) = all.iter().find(|p| p.id == *id && p.enabled) else { continue };
        if let Some(r) = p.auto_rules.iter().find(|r| r.matches(running, day, minute)) {
            let why = match r {
                AutoRule::ProfileRunning { .. } => tr!("\"{name}\" was picked because a profile it is set for is running.", name = p.name),
                AutoRule::Schedule { .. } => tr!("\"{name}\" was picked because of the time of day.", name = p.name),
            };
            return (Some(p.id), Some(why));
        }
    }
    let id = match game.profile_pick {
        ProfilePick::Last => game.last_profile_id.filter(usable).or(game.profile_id.filter(usable)),
        ProfilePick::Default | ProfilePick::Ask => game.profile_id.filter(usable),
    };
    (id, None)
}

fn overrides(p: Option<&Profile>) -> AppResult<GameOverrides> {
    let Some(p) = p else { return Ok(GameOverrides::default()) };
    Ok(GameOverrides {
        args: p.game_args.clone(),
        working_dir: p.game_working_dir.clone(),
        env: validate::env_vars(&p.game_env)?,
        priority: p.priority,
        delay_ms: p.game_delay_ms.min(600_000),
    })
}

/// Pick the profile for a launch: explicit choice, or the game's automatic one.
fn chosen_profile(state: &AppState, game: &Game, profile_id: Option<i64>, auto: bool) -> AppResult<Option<Profile>> {
    Ok(chosen_profile_why(state, game, profile_id, auto)?.0)
}

fn chosen_profile_why(state: &AppState, game: &Game, profile_id: Option<i64>, auto: bool) -> AppResult<(Option<Profile>, Option<String>)> {
    let all = state.db.with(|c| profiles::list(c))?;
    let active: Vec<i64> = state.launches.profile_runs().iter().map(|e| e.profile_id).collect();
    let (id, why) = if auto { auto_profile(game, &all, &active, crate::models::local_time()) } else { (profile_id, None) };
    match id {
        None => Ok((None, None)),
        Some(id) => {
            let p = all.into_iter().find(|p| p.id == id).ok_or_else(|| AppError::new(tr!("That profile no longer exists.")))?;
            if !p.enabled {
                return Err(AppError::new(tr!("The profile \"{name}\" is turned off.", name = p.name)));
            }
            Ok((Some(p), why))
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPreview {
    game_id: i64,
    profile_id: Option<i64>,
    /// The game is set to show this overview every time.
    ask: bool,
    close_apps_on_exit: bool,
    apps: Vec<AppPreview>,
    checks: Vec<Check>,
    /// Why the profile was picked automatically (a profile rule matched).
    auto_reason: Option<String>,
    /// The game is already running (started by LAMA or not): Play offers to
    /// close it instead.
    already_running: bool,
}

/// What a launch would do, without starting anything ("launch overview").
#[tauri::command]
pub async fn prepare_launch(app: AppHandle, id: i64, profile_id: Option<i64>, auto: bool) -> Cmd<LaunchPreview> {
    blocking(move || {
        let state = app.state::<AppState>();
        let game = state.db.with(|c| games::get(c, id))?;
        let (profile, auto_reason) = chosen_profile_why(&state, &game, profile_id, auto)?;
        let extra = overrides(profile.as_ref()).unwrap_or_default();
        let mut checks = checks::game_checks(&game, &extra);
        if let Some(p) = &profile {
            if let Err(e) = validate::env_vars(&p.game_env) {
                checks.push(Check { level: Level::Error, text: e.0, hint: Some(tr!("Fix the environment variables in the profile.")) });
            }
        }
        let companions = profile.as_ref().map(|p| p.companions.clone()).unwrap_or_default();
        Ok(LaunchPreview {
            game_id: id,
            profile_id: profile.as_ref().map(|p| p.id),
            ask: game.profile_pick == ProfilePick::Ask,
            close_apps_on_exit: profile.as_ref().map(|p| p.close_apps_on_exit).unwrap_or(false),
            apps: checks::app_previews(&companions),
            already_running: launch::find_running_game(&game).is_some(),
            checks,
            auto_reason,
        })
    })
    .await
}

/// Launch a game. `auto` uses the game's automatic profile choice; otherwise
/// `profile_id` is used (`None` = no profile). Apps listed in `skip_apps` are
/// not started this time.
#[tauri::command]
pub async fn launch_game(app: AppHandle, id: i64, profile_id: Option<i64>, auto: Option<bool>, skip_apps: Option<Vec<i64>>) -> Cmd<()> {
    blocking(move || start_launch(&app, id, profile_id, auto.unwrap_or(false), skip_apps.unwrap_or_default())).await
}

/// Check and start a launch session (used by Play and by environments).
/// Blocks briefly for the checks; the session itself runs on its own thread.
pub(crate) fn start_launch(app: &AppHandle, id: i64, profile_id: Option<i64>, auto: bool, skip: Vec<i64>) -> AppResult<()> {
    let state = app.state::<AppState>();
    let game = state.db.with(|c| games::get(c, id))?;
    let profile = chosen_profile(&state, &game, profile_id, auto)?;
    let extra = overrides(profile.as_ref())?;
    if let Some(err) = checks::game_checks(&game, &extra).into_iter().find(|c| c.level == Level::Error) {
        return Err(AppError::new(err.text));
    }
    let companions: Vec<_> = profile
        .as_ref()
        .map(|p| p.companions.iter().filter(|c| c.enabled && !c.id.map(|i| skip.contains(&i)).unwrap_or(false)).cloned().collect())
        .unwrap_or_default();
    let close_apps_on_exit = profile.as_ref().map(|p| p.close_apps_on_exit).unwrap_or(false);
    let status = launch::new_status(&game, &companions, profile.as_ref().map(|p| (p.id, p.name.clone())));
    state.launches.begin(status.clone())?;
    let _ = state.db.with(|c| games::set_last_profile(c, id, profile.as_ref().map(|p| p.id)));
    let _ = app.emit(EVENT_LAUNCH_STATUS, &status);
    let plan = LaunchPlan {
        game,
        companions,
        overrides: extra,
        monitor: true,
        start_timeout: Duration::from_secs(state.settings().game_start_timeout_secs as u64),
        close_apps_on_exit,
        close_store: state.settings().close_store,
    };
    // Each session runs on its own thread; it blocks in a kernel wait while
    // the game runs, so it costs no CPU.
    let app = app.clone();
    std::thread::Builder::new()
        .name(format!("launch-{id}"))
        .spawn(move || {
            let host = AppHost { app: app.clone() };
            let state = app.state::<AppState>();
            launch::run_session(&host, &state.launches.apps, plan, status);
        })
        .map_err(|e| AppError::new(tr!("Could not start the launch: {e}", e = e)))?;
    Ok(())
}

#[tauri::command]
pub async fn get_launch_statuses(state: State<'_, AppState>) -> Cmd<Vec<LaunchStatus>> {
    Ok(state.launches.statuses())
}

/// The current or most recent launch of a game, for the diagnostics view.
#[tauri::command]
pub async fn get_launch_report(state: State<'_, AppState>, id: i64) -> Cmd<Option<LaunchStatus>> {
    Ok(state.launches.report(id))
}

/// Apps LAMA is coordinating right now and who asked for them.
#[tauri::command]
pub async fn list_tracked_apps(app: AppHandle) -> Cmd<Vec<TrackedApp>> {
    blocking(move || Ok(app.state::<AppState>().launches.apps.snapshot())).await
}


#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSaved {
    profile: Profile,
    games: Vec<Game>,
}

/// Create a profile. `kind` sets what it is for (default: game + apps).
#[tauri::command]
pub async fn create_profile(state: State<'_, AppState>, name: String, kind: Option<ProfileKind>) -> Cmd<Profile> {
    let name = validate::name(&name, "profile")?;
    state.db.with(|c| {
        let id = profiles::create(c, &name)?;
        if let Some(k) = kind {
            c.execute("UPDATE profiles SET kind = ?1 WHERE id = ?2", rusqlite::params![k.as_str(), id])?;
        }
        profiles::get(c, id)?.ok_or_else(|| AppError::new(tr!("The profile could not be created.")))
    })
}

/// Validate and normalize an app list (profiles and environments).
fn validate_apps(list: &mut [Companion], owner: &str) -> AppResult<()> {
    if list.len() > 50 {
        return Err(AppError::new(if owner == "profile" { tr!("A profile can have at most 50 apps.") } else { tr!("An environment can have at most 50 apps.") }));
    }
    for c in list.iter_mut() {
        c.name = validate::name(&c.name, "app")?;
        c.exe_path = c.exe_path.trim().to_string();
        validate::executable(&c.exe_path).map_err(|e| AppError::new(tr!("{name}: {e}", name = c.name, e = e.0)))?;
        c.args = c.args.trim().to_string();
        validate::split_args(&c.args).map_err(|e| AppError::new(tr!("{name}: {e}", name = c.name, e = e.0)))?;
        c.working_dir = clean_opt(&c.working_dir);
        if let Some(d) = &c.working_dir {
            validate::directory(d).map_err(|e| AppError::new(tr!("{name}: {e}", name = c.name, e = e.0)))?;
        }
        c.detect_name = clean_opt(&c.detect_name);
        c.delay_ms = c.delay_ms.min(600_000);
    }
    Ok(())
}

#[tauri::command]
pub async fn save_profile(state: State<'_, AppState>, id: i64, input: ProfileInput) -> Cmd<ProfileSaved> {
    let mut input = input;
    input.name = validate::name(&input.name, "profile")?;
    validate_apps(&mut input.companions, "profile")?;
    match input.kind {
        ProfileKind::Apps if !input.game_ids.is_empty() => {
            return Err(AppError::new(tr!("An apps-only profile can't be linked to games. Remove the games or choose \"Game + apps\".")));
        }
        _ => {}
    }
    if input.kind == ProfileKind::Apps {
        // Game options don't apply without a game.
        input.game_args.clear();
        input.game_working_dir = None;
        input.game_env.clear();
        input.auto_rules.clear();
        input.priority = Default::default();
        input.game_delay_ms = 0;
    }
    input.game_delay_ms = input.game_delay_ms.min(600_000);
    if input.auto_rules.len() > 20 {
        return Err(AppError::new(tr!("A profile can have at most 20 automatic rules.")));
    }
    for r in input.auto_rules.iter_mut() {
        if let AutoRule::Schedule { days, from, to } = r {
            days.retain(|d| *d < 7);
            days.sort_unstable();
            days.dedup();
            if days.is_empty() {
                return Err(AppError::new(tr!("Choose at least one day for the time rule.")));
            }
            if *from >= 1440 || *to >= 1440 {
                return Err(AppError::new(tr!("The time rule has an invalid time.")));
            }
        }
    }
    input.game_args = input.game_args.trim().to_string();
    validate::split_args(&input.game_args).map_err(|e| AppError::new(tr!("Game arguments: {e}", e = e.0)))?;
    input.game_working_dir = clean_opt(&input.game_working_dir);
    if let Some(d) = &input.game_working_dir {
        validate::directory(d).map_err(|e| AppError::new(tr!("Game working folder: {e}", e = e.0)))?;
    }
    validate::env_vars(&input.game_env)?;
    input.game_env.retain(|v| !v.key.trim().is_empty());
    for v in input.game_env.iter_mut() {
        v.key = v.key.trim().to_string();
    }
    if input.notes.chars().count() > 10_000 {
        return Err(AppError::new(tr!("The notes are too long (10,000 characters at most).")));
    }
    state.db.with(|c| {
        profiles::save(c, id, &input)?;
        Ok(ProfileSaved {
            profile: profiles::get(c, id)?.ok_or_else(|| AppError::new(tr!("This profile no longer exists.")))?,
            games: games::list(c)?,
        })
    })
}

#[tauri::command]
pub async fn duplicate_profile(state: State<'_, AppState>, id: i64) -> Cmd<Profile> {
    state.db.with(|c| {
        let new_id = profiles::duplicate(c, id)?;
        profiles::get(c, new_id)?.ok_or_else(|| AppError::new(tr!("The profile could not be duplicated.")))
    })
}

#[tauri::command]
pub async fn delete_profile(state: State<'_, AppState>, id: i64) -> Cmd<Vec<Game>> {
    if state.launches.profile_run(id).is_some() {
        return Err(AppError::new(tr!("Stop this profile's apps before deleting it.")));
    }
    state.db.with(|c| {
        profiles::delete(c, id)?;
        games::list(c)
    })
}

#[tauri::command]
pub async fn inspect_executable(path: String) -> Cmd<AppCandidate> {
    let exe = validate::executable(&path)?;
    blocking(move || Ok(system::app_candidate(&exe))).await
}

#[tauri::command]
pub async fn list_running_apps() -> Cmd<Vec<AppCandidate>> {
    blocking(|| Ok(system::running_apps())).await
}

// ---------------------------------------------------------------- export / import

/// Write the chosen profiles to a JSON file.
#[tauri::command]
pub async fn export_items(state: State<'_, AppState>, path: String, profile_ids: Vec<i64>) -> Cmd<()> {
    let p = std::path::PathBuf::from(path.trim());
    if !p.is_absolute() || !p.extension().map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) {
        return Err(AppError::new(tr!("Choose where to save the .json file.")));
    }
    if profile_ids.is_empty() {
        return Err(AppError::new(tr!("Choose at least one profile.")));
    }
    let file = state.db.with(|c| crate::transfer::build_export(c, &profile_ids))?;
    let text = serde_json::to_string_pretty(&file).map_err(|e| AppError::new(e.to_string()))?;
    blocking(move || std::fs::write(&p, text).map_err(|e| AppError::new(tr!("The file could not be saved: {e}", e = e)))).await
}

/// Read an export file and describe what importing it would do.
#[tauri::command]
pub async fn preview_import(state: State<'_, AppState>, path: String) -> Cmd<crate::transfer::ImportPreview> {
    let file = blocking(move || crate::transfer::read_file(&path)).await?;
    state.db.with(|c| crate::transfer::preview(c, &file))
}

/// Import the chosen items. The file is read and checked again here.
#[tauri::command]
pub async fn apply_import(state: State<'_, AppState>, path: String, profiles: Vec<usize>, enable_apps: bool) -> Cmd<crate::transfer::ImportResult> {
    let file = blocking(move || crate::transfer::read_file(&path)).await?;
    state.db.with(|c| crate::transfer::apply(c, &file, &profiles, enable_apps))
}

// ---------------------------------------------------------------- collections

fn validate_rules(rules: &Option<SmartRules>) -> AppResult<()> {
    let Some(r) = rules else { return Ok(()) };
    if r.rules.is_empty() {
        return Err(AppError::new(tr!("Add at least one rule to the smart collection.")));
    }
    if r.rules.len() > 20 {
        return Err(AppError::new(tr!("A smart collection can have at most 20 rules.")));
    }
    for rule in &r.rules {
        match rule {
            Rule::Tag { tag, .. } if tag.trim().is_empty() || tag.chars().count() > 40 => {
                return Err(AppError::new(tr!("Choose a tag for the tag rule.")));
            }
            Rule::PlayedWithin { days, .. } if !(1..=3650).contains(days) => {
                return Err(AppError::new(tr!("\"Played in the last\" must be between 1 and 3650 days.")));
            }
            Rule::PlaytimeAtLeast { hours, .. } if *hours > 100_000 => {
                return Err(AppError::new(tr!("The play time rule is too large.")));
            }
            _ => {}
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn create_collection(state: State<'_, AppState>, name: String, parent_id: Option<i64>, rules: Option<SmartRules>) -> Cmd<Collection> {
    let name = validate::name(&name, "collection")?;
    validate_rules(&rules)?;
    state.db.with(|c| {
        let id = collections::create(c, &name, parent_id, &rules)?;
        collections::get(c, id)
    })
}

#[tauri::command]
pub async fn update_collection(state: State<'_, AppState>, id: i64, name: String, parent_id: Option<i64>, rules: Option<SmartRules>) -> Cmd<Collection> {
    let name = validate::name(&name, "collection")?;
    validate_rules(&rules)?;
    state.db.with(|c| {
        collections::update(c, id, &name, parent_id, &rules)?;
        collections::get(c, id)
    })
}

/// Returns the remaining collections (children move up a level).
#[tauri::command]
pub async fn delete_collection(state: State<'_, AppState>, id: i64) -> Cmd<Vec<Collection>> {
    state.db.with(|c| {
        collections::delete(c, id)?;
        collections::list(c)
    })
}

#[tauri::command]
pub async fn change_collection_games(state: State<'_, AppState>, id: i64, add: Vec<i64>, remove: Vec<i64>) -> Cmd<Collection> {
    if add.len() + remove.len() > 10_000 {
        return Err(AppError::new(tr!("Too many games at once.")));
    }
    state.db.with(|c| {
        collections::change_games(c, id, &add, &remove)?;
        collections::get(c, id)
    })
}

/// Set a game's (manual) collections. Returns all collections.
#[tauri::command]
pub async fn set_game_collections(state: State<'_, AppState>, game_id: i64, ids: Vec<i64>) -> Cmd<Vec<Collection>> {
    if ids.len() > 1000 {
        return Err(AppError::new(tr!("Too many collections.")));
    }
    state.db.with(|c| {
        games::get(c, game_id)?;
        collections::set_for_game(c, game_id, &ids)?;
        collections::list(c)
    })
}

// ---------------------------------------------------------------- storage

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSize {
    game_id: i64,
    folder: Option<String>,
    size: Option<crate::disk::FolderSize>,
    error: Option<String>,
}

/// Size of a game's install folder. Run on request only (it reads the whole
/// folder); the Storage view asks for one game at a time.
#[tauri::command]
pub async fn game_size(state: State<'_, AppState>, id: i64) -> Cmd<GameSize> {
    let game = state.db.with(|c| games::get(c, id))?;
    blocking(move || {
        let Some(dir) = game.install_dir.clone().filter(|d| !d.trim().is_empty()) else {
            return Ok(GameSize { game_id: id, folder: None, size: None, error: Some("LAMA doesn't know this game's install folder.".into()) });
        };
        let path = std::path::Path::new(&dir);
        // Never total a whole drive.
        if path.parent().is_none() {
            return Ok(GameSize { game_id: id, folder: Some(dir), size: None, error: Some(tr!("The install folder is a drive root.")) });
        }
        Ok(match crate::disk::folder_size(path) {
            Ok(s) => GameSize { game_id: id, folder: Some(dir), size: Some(s), error: None },
            Err(_) => GameSize { game_id: id, folder: Some(dir), size: None, error: Some(tr!("The install folder was not found.")) },
        })
    })
    .await
}

/// Free space on every drive that holds a game.
#[tauri::command]
pub async fn drive_space(state: State<'_, AppState>) -> Cmd<Vec<crate::disk::DriveSpace>> {
    let list = state.db.with(|c| games::list(c))?;
    blocking(move || {
        let mut roots: Vec<String> = list
            .iter()
            .filter_map(|g| g.install_dir.as_deref().or(g.exe_path.as_deref()).and_then(crate::disk::drive_root))
            .collect();
        roots.sort();
        roots.dedup();
        Ok(roots.iter().filter_map(|r| crate::disk::drive_space(r)).collect())
    })
    .await
}

// ---------------------------------------------------------------- profile runs (apps without a game)

fn emit_run(app: &AppHandle, status: &ProfileRun) {
    app.state::<AppState>().launches.update_profile_run(status);
    let _ = app.emit(EVENT_PROFILE_RUN, status);
}

/// Start a profile's apps without a game, through the shared coordinator
/// (apps already running are not started again). Runs on its own thread;
/// progress is sent as `profile-run` events.
#[tauri::command]
pub async fn start_profile_apps(app: AppHandle, id: i64) -> Cmd<()> {
    blocking(move || start_profile_run(&app, id)).await
}

pub(crate) fn start_profile_run(app: &AppHandle, id: i64) -> AppResult<()> {
    let state = app.state::<AppState>();
    let profile = state.db.with(|c| profiles::get(c, id))?.ok_or_else(|| AppError::new(tr!("This profile no longer exists.")))?;
    if !profile.enabled {
        return Err(AppError::new(tr!("The profile \"{name}\" is turned off.", name = profile.name)));
    }
    let apps: Vec<Companion> = profile.companions.iter().filter(|a| a.enabled).cloned().collect();
    if apps.is_empty() {
        return Err(AppError::new(tr!("This profile has no apps turned on. Edit it first.")));
    }
    let mut status = ProfileRun {
        profile_id: id,
        name: profile.name.clone(),
        state: RunState::Starting,
        steps: apps.iter().map(|a| LaunchStep::new(&a.name, false)).collect(),
        started_at: now_millis(),
        closed_apps: Vec::new(),
    };
    state.launches.begin_profile_run(status.clone())?;
    let _ = app.emit(EVENT_PROFILE_RUN, &status);
    let close = profile.close_apps_on_exit;
    let app = app.clone();
    std::thread::Builder::new()
        .name(format!("profile-{id}"))
        .spawn(move || {
            let registry = &app.state::<AppState>().launches.apps;
            for (i, a) in apps.iter().enumerate() {
                status.steps[i].result = StepResult::Starting;
                emit_run(&app, &status);
                let got = registry.acquire(Requester::Profile(id), a, close && !a.keep_open);
                status.steps[i].result = got.result;
                status.steps[i].message = got.message;
                status.steps[i].detail = got.detail;
            }
            status.state = RunState::Running;
            emit_run(&app, &status);
        })
        .map_err(|e| AppError::new(tr!("Could not start the apps: {e}", e = e)))?;
    Ok(())
}

/// Stop a profile started on its own. Its apps (also ones that were already
/// running) are closed when the profile asks for that and nothing else (a
/// running game, another profile) still uses them.
#[tauri::command]
pub async fn stop_profile_apps(app: AppHandle, id: i64) -> Cmd<Vec<String>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let Some(mut status) = state.launches.profile_run(id) else {
            return Err(AppError::new(tr!("This profile's apps are not running.")));
        };
        if status.state == RunState::Starting {
            return Err(AppError::new(tr!("This profile is still starting its apps. Try again in a moment.")));
        }
        let closed = state.launches.apps.release(Requester::Profile(id), true);
        status.state = RunState::Stopped;
        status.closed_apps = closed.clone();
        emit_run(&app, &status);
        Ok(closed)
    })
    .await
}

// ---------------------------------------------------------------- settings & data

#[tauri::command]
pub async fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> Cmd<Settings> {
    let new = settings.validated();
    let old = state.settings();
    if new.start_with_windows != old.start_with_windows {
        system::set_autostart(new.start_with_windows)?;
    }
    state.db.save_settings(&new)?;
    state.set_settings(new.clone());
    apply_settings_side_effects(&app, &old, &new);
    if new.quick_launcher != old.quick_launcher || new.quick_launcher_shortcut != old.quick_launcher_shortcut {
        let s = new.clone();
        blocking(move || Ok(crate::apply_hotkey(&s))).await?;
    }
    let _ = app.emit(EVENT_SETTINGS_CHANGED, &new);
    Ok(new)
}

/// The interface language: always the Windows display language.
#[tauri::command]
pub fn ui_language() -> &'static str {
    crate::i18n::current()
}

/// Icon changes and newly enabled artwork downloads.
fn apply_settings_side_effects(app: &AppHandle, old: &Settings, new: &Settings) {
    if new.download_artwork && !old.download_artwork {
        crate::covers::refresh(app, None);
    }
}

/// Common gaming apps installed on this PC, with how they need to start.
#[tauri::command]
pub async fn list_app_presets() -> Cmd<Vec<AppCandidate>> {
    blocking(|| Ok(crate::presets::installed())).await
}

/// Whether the quick menu shortcut is registered (and why not).
#[tauri::command]
pub async fn hotkey_status() -> Cmd<crate::hotkey::HotkeyStatus> {
    Ok(crate::HOTKEY.get().map(|h| h.status()).unwrap_or_default())
}

#[tauri::command]
pub async fn reset_settings(app: AppHandle, state: State<'_, AppState>) -> Cmd<Settings> {
    let new = Settings::default();
    let old = state.settings();
    system::set_autostart(false)?;
    state.db.save_settings(&new)?;
    state.set_settings(new.clone());
    apply_settings_side_effects(&app, &old, &new);
    let s = new.clone();
    blocking(move || Ok(crate::apply_hotkey(&s))).await?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, &new);
    Ok(new)
}

#[tauri::command]
pub async fn open_data_folder(state: State<'_, AppState>) -> Cmd<()> {
    system::open_folder(&state.data_dir)
}

/// Open one of LAMA's own web pages in the default browser. Only these fixed
/// addresses can be opened; the page never passes a URL.
#[tauri::command]
pub async fn open_link(link: String) -> Cmd<()> {
    let url = match link.as_str() {
        "discord" => "https://discord.gg/DSuF6XgXMG",
        "releases" => "https://github.com/mih7ael/lama-launcher/releases",
        _ => return Err(AppError::new(tr!("Unknown link."))),
    };
    launch::process::shell_execute(url, None, None).map(|_| ()).map_err(AppError::new)
}

#[tauri::command]
pub async fn exit_app(app: AppHandle) -> Cmd<()> {
    app.exit(0);
    Ok(())
}

// ---------------------------------------------------------------- play history

/// Recent play sessions, newest first (optionally of one game).
#[tauri::command]
pub async fn list_sessions(state: State<'_, AppState>, game_id: Option<i64>, limit: Option<u32>) -> Cmd<Vec<crate::models::Session>> {
    state.db.with(|c| sessions::list(c, game_id, limit.unwrap_or(500)))
}

/// Delete the play history (one game's, or all). Total playtimes are kept.
#[tauri::command]
pub async fn clear_sessions(state: State<'_, AppState>, game_id: Option<i64>) -> Cmd<usize> {
    state.db.with(|c| sessions::clear(c, game_id))
}

// ---------------------------------------------------------------- quick menu window

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickData {
    games: Vec<Game>,
    profiles: Vec<Profile>,
    launches: Vec<LaunchStatus>,
    profile_runs: Vec<ProfileRun>,
    settings: Settings,
}

/// Everything the quick menu shows, read when it opens.
#[tauri::command]
pub async fn quick_data(state: State<'_, AppState>) -> Cmd<QuickData> {
    let (games, profiles) = state.db.with(|c| Ok((games::list(c)?, profiles::list(c)?)))?;
    Ok(QuickData {
        games: games.into_iter().filter(|g| !g.hidden).collect(),
        profiles,
        launches: state.launches.statuses(),
        profile_runs: state.launches.profile_runs(),
        settings: state.settings(),
    })
}

/// Hide the quick menu (it is paused while hidden). `blur`: because it lost
/// focus, which is ignored when the report is stale.
#[tauri::command]
pub async fn close_quick(app: AppHandle, blur: Option<bool>) -> Cmd<()> {
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        if blur == Some(true) {
            crate::hide_quick_on_blur(&a);
        } else {
            crate::hide_quick(&a);
        }
    });
    Ok(())
}

/// Open the main window, optionally on a page.
#[tauri::command]
pub async fn open_main(app: AppHandle, page: Option<String>) -> Cmd<()> {
    crate::hide_quick(&app);
    let page = page.filter(|p| ["home", "library", "profiles", "activity", "settings", "quick"].contains(&p.as_str()));
    if app.get_webview_window("main").is_none() {
        // The window was unloaded: the rebuilt UI picks the page up in bootstrap.
        *crate::PENDING_PAGE.lock().unwrap_or_else(|e| e.into_inner()) = page;
        crate::show_main(&app);
    } else {
        crate::show_main(&app);
        if let Some(p) = page {
            let _ = app.emit_to("main", crate::EVENT_OPEN_PAGE, p);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- extras

/// Windows power plans, for the "Power plan while playing" setting.
#[tauri::command]
pub async fn list_power_plans() -> Cmd<Vec<crate::power::PowerPlan>> {
    blocking(|| Ok(crate::power::list())).await
}

/// Put a shortcut on the desktop that launches a game (or starts a
/// profile's apps) through LAMA. Returns the shortcut's file name.
#[tauri::command]
pub async fn create_desktop_shortcut(app: AppHandle, kind: String, id: i64) -> Cmd<String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (name, args, icon, what) = match kind.as_str() {
            "game" => {
                let g = state.db.with(|c| games::get(c, id))?;
                let icon = g.exe_path.clone().map(std::path::PathBuf::from);
                (g.name.clone(), format!("{} {id}", crate::ARG_PLAY), icon, tr!("Play {name} with LAMA LAUNCHER", name = g.name))
            }
            "profile" => {
                let p = state.db.with(|c| profiles::get(c, id))?.ok_or_else(|| AppError::new(tr!("This profile no longer exists.")))?;
                (p.name.clone(), format!("{} {id}", crate::ARG_PROFILE), None, tr!("Start {name} with LAMA LAUNCHER", name = p.name))
            }
            _ => return Err(AppError::new("Unknown shortcut type.")),
        };
        let path = crate::icons::desktop_shortcut(&name, &args, icon.as_deref(), &what)?;
        Ok(path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(name))
    })
    .await
}

/// Save the library's custom order (game ids, first to last).
#[tauri::command]
pub async fn set_game_order(app: AppHandle, ids: Vec<i64>) -> Cmd<()> {
    if ids.len() > 100_000 {
        return Err(AppError::new("Too many games."));
    }
    blocking(move || app.state::<AppState>().db.with(|c| games::set_order(c, &ids))).await
}
