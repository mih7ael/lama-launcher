//! Launch orchestration: start a profile's companion apps, start the game,
//! then follow the game process until it exits.
//!
//! Reliability rules implemented here:
//! - Companion apps go through the shared `apps::AppRegistry`, so an app is
//!   never started twice (by any game session or profile started on its own) and
//!   LAMA knows which apps it started.
//! - Platform launchers are not mistaken for the game: the game process is
//!   recognised by its executable path / install folder, and launcher chains
//!   (stub exe -> launcher -> real game) are followed.
//! - Apps are only closed when the game's profile has "Close applications when
//!   the game exits" turned on, and then only apps LAMA started that are not
//!   marked "keep open" and that no other session or running profile still uses.
//!   Apps that were already running are never touched.
//! - The game never depends on LAMA: children are independent processes.

pub mod apps;
pub mod checks;
pub mod process;
pub mod stores;
pub mod validate;

use apps::{AppRegistry, Requester};
use crate::detection::{battlenet, riot, roblox};
use crate::detection::exe_pick::is_probably_not_game;
use crate::error::{AppError, AppResult};
use crate::models::{now_millis, Companion, Game, LaunchMode, Platform};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LaunchState {
    Launching,
    WaitingForGame,
    Running,
    /// Started, but monitoring is turned off.
    Launched,
    /// Started, but the game process could not be identified in time.
    NotDetected,
    Closed,
    Failed,
}

impl LaunchState {
    pub fn is_active(self) -> bool {
        matches!(self, LaunchState::Launching | LaunchState::WaitingForGame | LaunchState::Running)
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StepResult {
    Pending,
    Starting,
    Started,
    AlreadyRunning,
    Failed,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LaunchStep {
    pub name: String,
    pub is_game: bool,
    pub result: StepResult,
    pub message: Option<String>,
    /// What the user can do about a failure.
    pub hint: Option<String>,
    /// Technical detail (paths, pids, error codes) for troubleshooting.
    pub detail: Option<String>,
}

impl LaunchStep {
    pub fn new(name: &str, is_game: bool) -> LaunchStep {
        LaunchStep { name: name.to_string(), is_game, result: StepResult::Pending, message: None, hint: None, detail: None }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LaunchStatus {
    pub game_id: i64,
    pub game_name: String,
    pub state: LaunchState,
    pub message: Option<String>,
    pub hint: Option<String>,
    pub steps: Vec<LaunchStep>,
    pub profile_id: Option<i64>,
    pub profile_name: Option<String>,
    pub started_at: i64,
    pub running_since: Option<i64>,
    pub finished_at: Option<i64>,
    /// What happened to the store app (closed after starting the game, ...).
    pub store_note: Option<String>,
}

/// Everything a launch session needs, resolved up front.
#[derive(Clone)]
pub struct LaunchPlan {
    pub game: Game,
    pub companions: Vec<Companion>,
    /// From the selected profile; only used when the game starts from its exe.
    pub overrides: GameOverrides,
    pub monitor: bool,
    pub start_timeout: Duration,
    /// From the game's profile: close the apps this session started once the
    /// game exits.
    pub close_apps_on_exit: bool,
    /// Settings: close the store app this launch opened.
    pub close_store: stores::CloseStore,
}

/// Profile settings for the game itself.
#[derive(Clone, Default, Debug)]
pub struct GameOverrides {
    /// Appended to the game's own launch arguments.
    pub args: String,
    /// Replaces the game's working folder.
    pub working_dir: Option<String>,
    pub env: Vec<(String, String)>,
    /// Priority class for the detected game process.
    pub priority: crate::models::GamePriority,
    /// Wait after the apps before starting the game.
    pub delay_ms: u32,
}

impl GameOverrides {
    pub fn is_empty(&self) -> bool {
        self.args.trim().is_empty() && self.working_dir.is_none() && self.env.is_empty()
    }
}

/// Side effects of a session (UI events, database updates, window behavior).
pub trait SessionHost: Send + Sync {
    fn report(&self, status: &LaunchStatus);
    fn game_started(&self, game_id: i64);
    fn game_exited(&self, game_id: i64, played_secs: i64);
    /// Another game from this platform is starting or running (its store app
    /// must stay open).
    fn other_game_active_on(&self, _platform: Platform, _game_id: i64) -> bool {
        false
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Starting,
    Running,
    /// Sent once when the profile's apps are stopped.
    Stopped,
}

/// A profile whose apps were started from the Profiles page, without a game
/// (in memory only: not restored when LAMA restarts; the apps keep running).
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRun {
    pub profile_id: i64,
    pub name: String,
    pub state: RunState,
    pub steps: Vec<LaunchStep>,
    pub started_at: i64,
    /// Names of apps closed when it was stopped.
    pub closed_apps: Vec<String>,
}

fn apply_priority(status: &mut LaunchStatus, gi: usize, pid: u32, p: crate::models::GamePriority) {
    if p == crate::models::GamePriority::Normal {
        return;
    }
    let label = if p == crate::models::GamePriority::High { "high" } else { "above normal" };
    let note = if process::set_priority(pid, p) {
        tr!("Priority set to {label}.", label = label)
    } else {
        tr!("The priority could not be changed to {label} (the game may run as administrator or block it).", label = label)
    };
    let d = status.steps[gi].detail.take().unwrap_or_default();
    status.steps[gi].detail = Some(if d.is_empty() { note } else { format!("{d}\n{note}") });
}

/// Finished launches kept in memory for the diagnostics view.
const HISTORY_LEN: usize = 20;

/// Tracks sessions so the same game cannot be launched twice at once, and
/// owns the app coordinator shared by game sessions and profile runs.
#[derive(Default)]
pub struct LaunchManager {
    sessions: Mutex<HashMap<i64, LaunchStatus>>,
    history: Mutex<VecDeque<LaunchStatus>>,
    profile_runs: Mutex<HashMap<i64, ProfileRun>>,
    pub apps: AppRegistry,
}

impl LaunchManager {
    pub fn statuses(&self) -> Vec<LaunchStatus> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }

    /// Reserve a game for launching. Fails if it is already being launched or running.
    pub fn begin(&self, status: LaunchStatus) -> AppResult<()> {
        let mut s = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = s.get(&status.game_id) {
            if existing.state.is_active() {
                return Err(AppError::new(tr!("{game_name} is already starting or running.", game_name = status.game_name)));
            }
        }
        s.insert(status.game_id, status);
        Ok(())
    }

    /// Store a status. Returns true when this update ended the session.
    pub fn update(&self, status: &LaunchStatus) -> bool {
        let mut s = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if status.state.is_active() {
            s.insert(status.game_id, status.clone());
            false
        } else if s.remove(&status.game_id).is_some() {
            let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
            h.push_front(status.clone());
            h.truncate(HISTORY_LEN);
            true
        } else {
            false
        }
    }

    pub fn profile_runs(&self) -> Vec<ProfileRun> {
        self.profile_runs.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }

    pub fn profile_run(&self, id: i64) -> Option<ProfileRun> {
        self.profile_runs.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned()
    }

    /// Reserve a profile run. Fails if the profile's apps are already running.
    pub fn begin_profile_run(&self, status: ProfileRun) -> AppResult<()> {
        let mut m = self.profile_runs.lock().unwrap_or_else(|e| e.into_inner());
        if m.contains_key(&status.profile_id) {
            return Err(AppError::new(tr!("{name} is already running.", name = status.name)));
        }
        m.insert(status.profile_id, status);
        Ok(())
    }

    pub fn update_profile_run(&self, status: &ProfileRun) {
        let mut m = self.profile_runs.lock().unwrap_or_else(|e| e.into_inner());
        if status.state == RunState::Stopped {
            m.remove(&status.profile_id);
        } else if m.contains_key(&status.profile_id) {
            m.insert(status.profile_id, status.clone());
        }
    }

    /// The current or most recent launch of a game.
    pub fn report(&self, game_id: i64) -> Option<LaunchStatus> {
        if let Some(s) = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&game_id) {
            return Some(s.clone());
        }
        self.history.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.game_id == game_id).cloned()
    }
}

/// Directory used to recognise the game's processes.
fn game_dir(game: &Game) -> Option<PathBuf> {
    game.install_dir
        .as_deref()
        .map(PathBuf::from)
        .or_else(|| game.exe_path.as_deref().and_then(|e| Path::new(e).parent().map(Path::to_path_buf)))
        .filter(|d| d.is_dir() && d.parent().is_some())
}

/// Platforms whose install folder is shared with other programs: only these
/// executable names count as the game. Roblox keeps the player and Roblox
/// Studio (including helpers such as StudioMCP.exe) side by side in
/// `Roblox\Versions`, so matching by folder alone would mistake Studio for
/// the game.
fn game_process_names(game: &Game) -> Option<&'static [&'static str]> {
    match game.platform {
        Platform::Roblox if game.detected => Some(&["RobloxPlayerBeta.exe"]),
        _ => None,
    }
}

/// Decide whether a process path belongs to the game.
fn is_game_process(path: &Path, game: &Game, dir: Option<&Path>) -> bool {
    if let Some(names) = game_process_names(game) {
        let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let in_dir = dir.map(|d| process::is_inside(path, d)).unwrap_or(true);
        return in_dir && names.iter().any(|n| n.eq_ignore_ascii_case(file));
    }
    if let Some(exe) = game.exe_path.as_deref() {
        if process::same_path(path, Path::new(exe)) {
            return true;
        }
    }
    let Some(dir) = dir else { return false };
    if !process::is_inside(path, dir) {
        return false;
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    !is_probably_not_game(stem)
}

/// Program file names (lower case) inside the game's folder. Anti-cheat
/// protected games (Fortnite's FortniteClient-Win64-Shipping.exe, BattlEye
/// games, ...) don't let other programs read their file location, so those
/// are recognised by name instead: a program of that exact name must exist in
/// the game's folder, and helper names (anti-cheat, crash reporter, ...) never
/// count.
fn exe_names_in(dir: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 20_000 {
                return out;
            }
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                if depth < 6 {
                    stack.push((p, depth + 1));
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if !is_probably_not_game(stem) {
                    if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                        out.insert(n.to_lowercase());
                    }
                }
            }
        }
    }
    out
}

/// A process whose file location can't be read: is it the game, by name?
fn is_game_by_name(name: &str, game: &Game, names: &HashSet<String>) -> bool {
    if let Some(only) = game_process_names(game) {
        return only.iter().any(|n| n.eq_ignore_ascii_case(name));
    }
    names.contains(&name.to_lowercase())
}

fn matches_game(p: &process::ProcInfo, game: &Game, dir: Option<&Path>, names: &HashSet<String>) -> bool {
    match process::image_path(p.pid) {
        Some(path) => is_game_process(&path, game, dir),
        None => is_game_by_name(&p.name, game, names),
    }
}

/// Find a running process of this game (used to block duplicate launches).
pub fn find_running_game(game: &Game) -> Option<u32> {
    let dir = game_dir(game);
    if game.exe_path.is_none() && dir.is_none() {
        return None;
    }
    let names = dir.as_deref().map(exe_names_in).unwrap_or_default();
    let own = std::process::id();
    process::list().into_iter().filter(|p| p.pid != own && p.pid > 4).find_map(|p| {
        matches_game(&p, game, dir.as_deref(), &names).then_some(p.pid)
    })
}

/// Close a running game at the user's request: its windows are asked to
/// close first and the process is ended if it does not respond. Only
/// processes recognised as this game are touched. The session's monitor then
/// sees the exit and finishes as usual (play time, profile app cleanup).
pub fn stop_game(game: &Game) -> AppResult<()> {
    // A game can run as more than one process (launcher stub + game).
    for _ in 0..8 {
        let Some(pid) = find_running_game(game) else { return Ok(()) };
        if !process::close_gracefully(pid, Duration::from_secs(5)) {
            return Err(AppError::new(tr!("{name} could not be closed. It may be protected by anti-cheat or running as administrator; close it from the game instead.", name = game.name)));
        }
    }
    match find_running_game(game) {
        None => Ok(()),
        Some(_) => Err(AppError::new(tr!("{name} is still running.", name = game.name))),
    }
}

/// Process name used to recognise a companion app.
pub fn detect_name(c: &Companion) -> String {
    c.detect_name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| validate::file_label(Path::new(&c.exe_path)))
}

/// Is this companion already running? Matches by full executable path when it
/// can be read; uses the process name when a detect name is configured or the
/// path is unavailable (e.g. protected processes).
pub fn find_running_companion(c: &Companion, procs: &[process::ProcInfo]) -> Option<u32> {
    let name = detect_name(c);
    let explicit = c.detect_name.as_deref().map(|n| !n.trim().is_empty()).unwrap_or(false);
    procs.iter().filter(|p| p.name.eq_ignore_ascii_case(&name)).find_map(|p| {
        if explicit {
            return Some(p.pid);
        }
        match process::image_path(p.pid) {
            Some(path) => process::same_path(&path, Path::new(&c.exe_path)).then_some(p.pid),
            None => Some(p.pid),
        }
    })
}

/// Every running process of this companion, for closing it. Stricter than
/// `find_running_companion`: a process whose path can't be read only counts
/// when the user set a process name, so a different program that happens to
/// share the file name is never closed.
pub fn companion_pids(c: &Companion, procs: &[process::ProcInfo]) -> Vec<u32> {
    let name = detect_name(c);
    let explicit = c.detect_name.as_deref().map(|n| !n.trim().is_empty()).unwrap_or(false);
    procs
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case(&name))
        .filter(|p| match process::image_path(p.pid) {
            Some(path) => explicit || process::same_path(&path, Path::new(&c.exe_path)),
            None => explicit,
        })
        .map(|p| p.pid)
        .collect()
}

/// Platform program and arguments for games that are started through their
/// platform's own client rather than a URI (Battle.net, Riot, Roblox).
pub(crate) fn client_command(game: &Game) -> Option<AppResult<(PathBuf, Vec<String>)>> {
    let id = game.platform_id.as_deref().unwrap_or("");
    match game.platform {
        Platform::Battlenet => Some(battlenet::command(id)),
        Platform::Riot => Some(riot::command(id)),
        Platform::Roblox => Some(roblox::command()),
        _ => None,
    }
}

/// Start the game itself. Returns the started pid when known.
fn start_game(game: &Game, extra: &GameOverrides) -> Result<Option<u32>, String> {
    match game.launch_mode {
        LaunchMode::Platform if game.platform.launches_through_client() => {
            let (client, args) = client_command(game).ok_or("No platform client")?.map_err(|e| e.0)?;
            let cwd = client.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("C:\\"));
            // A client hands the launch to the game, so its own pid is not
            // treated as the game; the monitor finds the game process.
            process::spawn(&client, &args, &cwd, &[]).map(|_| None)
        }
        LaunchMode::Platform => {
            let uri = game.launch_uri.as_deref().ok_or("No launch link")?;
            validate::uri(uri).map_err(|e| e.0)?;
            process::shell_execute(uri, None, None).map(|_| None)
        }
        LaunchMode::Executable => {
            let exe = validate::executable(game.exe_path.as_deref().unwrap_or("")).map_err(|e| e.0)?;
            let mut args = validate::split_args(&game.launch_args).map_err(|e| e.0)?;
            args.extend(validate::split_args(&extra.args).map_err(|e| e.0)?);
            let wd = extra.working_dir.as_deref().or(game.working_dir.as_deref());
            let cwd = validate::working_dir(wd, &exe).map_err(|e| e.0)?;
            process::spawn(&exe, &args, &cwd, &extra.env).map(Some)
        }
    }
}

/// Look for a newly started process belonging to the game.
fn find_new_game_process(game: &Game, dir: Option<&Path>, names: &HashSet<String>, ignore: &HashSet<u32>) -> Option<u32> {
    process::list().into_iter().filter(|p| !ignore.contains(&p.pid)).find_map(|p| matches_game(&p, game, dir, names).then_some(p.pid))
}

pub fn new_status(game: &Game, companions: &[Companion], profile: Option<(i64, String)>) -> LaunchStatus {
    let mut steps: Vec<LaunchStep> = companions.iter().map(|c| LaunchStep::new(&c.name, false)).collect();
    steps.push(LaunchStep::new(&game.name, true));
    let (profile_id, profile_name) = profile.map(|(id, n)| (Some(id), Some(n))).unwrap_or((None, None));
    LaunchStatus {
        game_id: game.id,
        game_name: game.name.clone(),
        state: LaunchState::Launching,
        message: None,
        hint: None,
        steps,
        profile_id,
        profile_name,
        started_at: now_millis(),
        running_since: None,
        finished_at: None,
        store_note: None,
    }
}

/// A suggestion for an error message produced by the launcher.
pub fn hint_for(message: &str, game: &Game) -> Option<String> {
    let m = message.to_lowercase();
    let h = if m.contains("no application is registered") {
        tr!("Install or repair the {platform_label} client, or edit the game and start it from its executable instead.", platform_label = checks::platform_label(game.platform))
    } else if m.contains("not found") || m.contains("could not be found") {
        tr!("Check the path in the settings. If the program moved, choose it again (or rescan your library for detected games).")
    } else if m.contains("denied access") {
        tr!("Windows blocked the file. Check that your antivirus has not quarantined it.")
    } else if m.contains("not a valid windows program") {
        tr!("The file is damaged or is not a program. Choose the correct .exe file.")
    } else if m.contains("not detected within") {
        tr!("If the game was updating, start it again once the update has finished. You can give games more time in Settings > Launching.")
    } else if m.contains("install folder is unknown") {
        tr!("Edit the game and choose its executable so LAMA can follow it.")
    } else if m.contains("unclosed quote") || m.contains("arguments") {
        tr!("Fix the launch arguments in the game or profile settings.")
    } else if m.contains("folder") {
        tr!("Choose an existing folder or clear the working folder setting.")
    } else if m.contains("cancelled") {
        tr!("Windows asked for permission and it was declined. Start it again and allow it.")
    } else {
        return None;
    };
    Some(h)
}

/// Run a full launch session. Blocks until the game exits (or monitoring
/// ends), so it must run on its own thread.
pub fn run_session(host: &dyn SessionHost, apps: &AppRegistry, plan: LaunchPlan, status: LaunchStatus) -> LaunchStatus {
    let me = Requester::Game(plan.game.id);
    let fin = session(host, apps, &plan, status);
    // Apps are only closed after the game ran and exited normally.
    let closed_ok = fin.state == LaunchState::Closed;
    apps.release(me, closed_ok && plan.close_apps_on_exit);
    let mut fin = fin;
    fin.finished_at = Some(now_millis());
    host.report(&fin);
    fin
}

/// The history row for a finished launch; None for failed launches.
pub fn session_record(st: &LaunchStatus) -> Option<crate::models::Session> {
    let outcome = match st.state {
        LaunchState::Closed => "closed",
        LaunchState::Launched => "launched",
        LaunchState::NotDetected => "notDetected",
        _ => return None,
    };
    let started = st.running_since.unwrap_or(st.started_at);
    let (ended_at, duration) = match (st.state, st.running_since, st.finished_at) {
        (LaunchState::Closed, Some(from), Some(to)) => (Some(to), Some(((to - from) / 1000).max(0))),
        _ => (None, None),
    };
    Some(crate::models::Session {
        id: 0,
        game_id: Some(st.game_id),
        game_name: st.game_name.clone(),
        profile_id: st.profile_id,
        profile_name: st.profile_name.clone(),
        started_at: started,
        ended_at,
        duration_secs: duration,
        apps: st.steps.iter().filter(|x| !x.is_game && x.result == StepResult::Started).map(|x| x.name.clone()).collect(),
        outcome: outcome.into(),
    })
}

/// Final state of a session; `run_session` reports it once the apps are released.
fn finish(mut status: LaunchStatus, state: LaunchState, message: Option<String>, game: &Game) -> LaunchStatus {
    status.state = state;
    status.hint = message.as_deref().and_then(|m| hint_for(m, game));
    status.message = message;
    status
}

fn session(host: &dyn SessionHost, apps: &AppRegistry, plan: &LaunchPlan, mut status: LaunchStatus) -> LaunchStatus {
    let game = &plan.game;
    let me = Requester::Game(game.id);
    // Processes that existed before the launch are never treated as the game.
    let before: HashSet<u32> = process::list().iter().map(|p| p.pid).collect();
    // A store app that was already open is never closed.
    let store = match plan.close_store {
        stores::CloseStore::Off => None,
        // Closed whether or not it was already open (the user chose to close it).
        _ => stores::store_for(game.platform),
    };
    let close_store = |s: &stores::Store| -> Option<String> {
        if host.other_game_active_on(game.platform, game.id) {
            return Some(tr!("Left {name} open: another game from it is still running.", name = s.name));
        }
        stores::close(s)
    };
    let mut store_closed = false;

    for (i, c) in plan.companions.iter().enumerate() {
        status.steps[i].result = StepResult::Starting;
        host.report(&status);
        let got = apps.acquire(me, c, plan.close_apps_on_exit && !c.keep_open);
        status.steps[i].result = got.result;
        status.steps[i].hint = got.message.as_deref().filter(|_| got.result == StepResult::Failed).and_then(|m| hint_for(m, game));
        status.steps[i].message = got.message;
        status.steps[i].detail = got.detail;
        host.report(&status);
    }

    let gi = status.steps.len() - 1;
    status.steps[gi].result = StepResult::Starting;
    host.report(&status);
    if plan.overrides.delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(plan.overrides.delay_ms as u64));
    }
    let launched_pid = match start_game(game, &plan.overrides) {
        Ok(pid) => pid,
        Err(e) => {
            status.steps[gi].result = StepResult::Failed;
            status.steps[gi].hint = hint_for(&e, game);
            status.steps[gi].detail = Some(launch_target(game));
            status.steps[gi].message = Some(e.clone());
            return finish(status, LaunchState::Failed, Some(format!("{} could not be started: {e}", game.name)), game);
        }
    };
    status.steps[gi].result = StepResult::Started;
    status.steps[gi].detail = Some(match launched_pid {
        Some(pid) => format!("{} (pid {pid})", launch_target(game)),
        None => launch_target(game),
    });
    host.game_started(game.id);

    if !plan.monitor {
        return finish(status, LaunchState::Launched, None, game);
    }

    status.state = LaunchState::WaitingForGame;
    host.report(&status);
    let dir = game_dir(game);
    if game.exe_path.is_none() && dir.is_none() {
        let msg = tr!("The game was started, but LAMA can't follow it because its install folder is unknown.");
        return finish(status, LaunchState::NotDetected, Some(msg.into()), game);
    }

    let names = dir.as_deref().map(exe_names_in).unwrap_or_default();
    // Apps started for this session are never mistaken for the game either.
    let mut ignore: HashSet<u32> = before.clone();
    ignore.extend(process::list().into_iter().filter(|p| plan.companions.iter().any(|c| p.name.eq_ignore_ascii_case(&detect_name(c)))).map(|p| p.pid));
    // A directly started executable is usually the game, or a stub that starts it.
    let mut current = launched_pid.filter(|pid| {
        process::image_path(*pid).map(|p| is_game_process(&p, game, dir.as_deref())).unwrap_or(false)
    });
    let deadline = Instant::now() + plan.start_timeout;
    while current.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1000));
        current = find_new_game_process(game, dir.as_deref(), &names, &ignore);
    }
    let Some(mut pid) = current else {
        let msg = format!(
            "{} was started, but its game process was not detected within {} seconds. It may still be updating.",
            game.name,
            plan.start_timeout.as_secs()
        );
        return finish(status, LaunchState::NotDetected, Some(msg), game);
    };

    status.state = LaunchState::Running;
    status.running_since = Some(now_millis());
    apply_priority(&mut status, gi, pid, plan.overrides.priority);
    host.report(&status);
    let running_from = Instant::now();

    // Close the store app now if its games don't need it. Wait a little first
    // so the game finishes signing in through it.
    if let Some(s) = store.filter(|s| plan.close_store == stores::CloseStore::WhenRunning && s.safe_while_running) {
        std::thread::sleep(Duration::from_secs(20));
        // Protected (anti-cheat) games can't be opened: check the process list.
        if process::is_alive(pid) || process::list().iter().any(|p| p.pid == pid) {
            status.store_note = close_store(s);
            store_closed = true;
            if status.store_note.is_some() {
                host.report(&status);
            }
        }
    }

    // Wait for the game to exit. When a launcher stub exits, keep following
    // other game processes (e.g. PlayGTAV.exe -> GTA5.exe) before declaring
    // the game closed.
    loop {
        let since = Instant::now();
        process::wait_for_exit(pid);
        ignore.insert(pid);
        // A stub hands over within seconds of starting; a game that ran for a
        // while rarely starts another one, so don't make the apps wait long.
        let checks = if since.elapsed() < Duration::from_secs(60) { 10 } else { 3 };
        let mut next = None;
        for _ in 0..checks {
            std::thread::sleep(Duration::from_millis(500));
            next = find_new_game_process(game, dir.as_deref(), &names, &ignore);
            if next.is_some() {
                break;
            }
        }
        match next {
            Some(n) => pid = n,
            None => break,
        }
    }

    host.game_exited(game.id, running_from.elapsed().as_secs() as i64);
    if let Some(s) = store.filter(|_| !store_closed) {
        status.store_note = close_store(s);
    }
    finish(status, LaunchState::Closed, None, game)
}

/// What LAMA runs to start the game, for the diagnostics view.
fn launch_target(game: &Game) -> String {
    match game.launch_mode {
        LaunchMode::Platform if game.platform.launches_through_client() => format!("{} client", checks::platform_label(game.platform)),
        LaunchMode::Platform => game.launch_uri.clone().unwrap_or_else(|| "platform link".into()),
        LaunchMode::Executable => game.exe_path.clone().unwrap_or_else(|| "no executable".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    struct Recorder {
        states: StdMutex<Vec<LaunchState>>,
        played: StdMutex<Option<i64>>,
    }

    impl SessionHost for Recorder {
        fn report(&self, s: &LaunchStatus) {
            let mut v = self.states.lock().unwrap();
            if v.last() != Some(&s.state) {
                v.push(s.state);
            }
        }
        fn game_started(&self, _: i64) {}
        fn game_exited(&self, _: i64, secs: i64) {
            *self.played.lock().unwrap() = Some(secs);
        }
    }

    fn system_exe(name: &str) -> String {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        format!("{root}\\System32\\{name}")
    }

    /// Copy a harmless system program into a temp "game folder" so tests can
    /// tell its processes apart from anything else running on the machine.
    fn fake_game_dir(exe_name: &str) -> (tempfile::TempDir, String) {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join(exe_name);
        std::fs::copy(system_exe("PING.EXE"), &target).unwrap();
        (d, target.to_string_lossy().to_string())
    }

    fn game(exe: &str, args: &str) -> Game {
        Game {
            id: 1,
            name: "Test Game".into(),
            platform: Platform::Manual,
            platform_id: None,
            install_dir: Path::new(exe).parent().map(|p| p.to_string_lossy().to_string()),
            exe_path: Some(exe.into()),
            launch_args: args.into(),
            working_dir: None,
            launch_uri: None,
            launch_mode: LaunchMode::Executable,
            artwork_version: None,
            artwork_is_icon: false,
            custom_artwork: false,
            favorite: false,
            tags: vec![],
            profile_id: None,
            profile_ids: vec![],
            profile_pick: crate::models::ProfilePick::Default,
            last_profile_id: None,
            hidden: false,
            notes: String::new(),
            detected: false,
            missing: false,
            added_at: 0,
            last_played_at: None,
            play_count: 0,
            playtime_secs: 0,
            sort_index: None,
            imported_playtime_secs: 0,
        }
    }

    #[test]
    fn protected_game_processes_are_recognised_by_name() {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("FortniteGame").join("Binaries").join("Win64");
        std::fs::create_dir_all(&bin).unwrap();
        for f in ["FortniteClient-Win64-Shipping.exe", "FortniteClient-Win64-Shipping_EAC_EOS.exe", "CrashReportClient.exe", "readme.txt"] {
            std::fs::write(bin.join(f), b"x").unwrap();
        }
        let names = exe_names_in(d.path());
        let mut g = game(&bin.join("FortniteClient-Win64-Shipping.exe").to_string_lossy(), "");
        g.platform = crate::models::Platform::Epic;
        assert!(is_game_by_name("FortniteClient-Win64-Shipping.exe", &g, &names));
        // Anti-cheat and crash helpers never count, nor programs from elsewhere.
        assert!(!is_game_by_name("FortniteClient-Win64-Shipping_EAC_EOS.exe", &g, &names));
        assert!(!is_game_by_name("CrashReportClient.exe", &g, &names));
        assert!(!is_game_by_name("Discord.exe", &g, &names));
    }

    #[test]
    fn unlinked_profiles_are_never_picked_automatically() {
        use crate::models::{GamePriority, Profile, ProfileKind, ProfilePick};
        let profile = Profile {
            id: 7,
            kind: ProfileKind::GameApps,
            auto_rules: vec![],
            priority: GamePriority::Normal,
            game_delay_ms: 0,
            name: "Discord time".into(),
            enabled: true,
            close_apps_on_exit: false,
            companions: vec![],
            game_args: String::new(),
            game_working_dir: None,
            game_env: vec![],
            notes: String::new(),
            created_at: 0,
            updated_at: 0,
        };
        let all = [profile];
        let pick = |g: &Game| crate::commands::auto_profile(g, &all, &[], (0, 0)).0;

        // A game without profiles starts with no apps.
        let mut g = game("C:\\x\\game.exe", "");
        assert_eq!(pick(&g), None);
        // Used with the profile once, then unlinked: still no apps.
        g.profile_pick = ProfilePick::Last;
        g.last_profile_id = Some(7);
        assert_eq!(pick(&g), None);
        // Linked again: the last used profile counts.
        g.profile_ids = vec![7];
        assert_eq!(pick(&g), Some(7));
        // A default profile that is no longer linked is ignored too.
        g.profile_pick = ProfilePick::Default;
        g.profile_ids = vec![];
        g.profile_id = Some(7);
        assert_eq!(pick(&g), None);
    }

    fn companion(exe: &str, args: &str, keep_open: bool) -> Companion {
        Companion {
            id: None,
            name: validate::file_label(Path::new(exe)),
            exe_path: exe.into(),
            args: args.into(),
            working_dir: None,
            enabled: true,
            delay_ms: 0,
            keep_open,
            detect_name: None,
        }
    }

    fn plan(g: Game, companions: Vec<Companion>) -> LaunchPlan {
        LaunchPlan {
            game: g,
            companions,
            overrides: GameOverrides::default(),
            monitor: true,
            start_timeout: Duration::from_secs(15),
            close_apps_on_exit: true,
            close_store: stores::CloseStore::Off,
        }
    }

    fn recorder() -> Recorder {
        Recorder { states: StdMutex::new(vec![]), played: StdMutex::new(None) }
    }

    #[test]
    fn launches_game_with_companions_and_detects_exit() {
        let (_g, game_exe) = fake_game_dir("testgame.exe");
        let (_c1, app1) = fake_game_dir("companion_one.exe");
        let (_c2, app2) = fake_game_dir("companion_two.exe");
        let g = game(&game_exe, "-n 3 127.0.0.1");
        let comps = vec![companion(&app1, "-n 60 127.0.0.1", false), companion(&app2, "-n 60 127.0.0.1", true)];
        let rec = recorder();
        let status = new_status(&g, &comps, None);
        let fin = run_session(&rec, &AppRegistry::default(), plan(g, comps), status);
        assert_eq!(fin.state, LaunchState::Closed, "{:?}", fin.message);
        assert_eq!(fin.steps[0].result, StepResult::Started);
        assert_eq!(fin.steps[1].result, StepResult::Started);
        assert_eq!(fin.steps[2].result, StepResult::Started);
        let states = rec.states.lock().unwrap().clone();
        assert!(states.contains(&LaunchState::Running), "{states:?}");
        assert!(rec.played.lock().unwrap().is_some());
        // The profile closes apps on exit; companion_two is marked "keep open".
        std::thread::sleep(Duration::from_millis(500));
        let procs = process::list();
        assert!(!procs.iter().any(|p| p.name.eq_ignore_ascii_case("companion_one.exe")));
        let two: Vec<_> = procs.iter().filter(|p| p.name.eq_ignore_ascii_case("companion_two.exe")).collect();
        assert!(!two.is_empty(), "companion two must keep running");
        for p in two {
            process::close_gracefully(p.pid, Duration::from_millis(100));
        }
    }

    #[test]
    fn already_running_companion_is_not_started_twice_but_closed_on_exit() {
        let (_c, app) = fake_game_dir("already_running.exe");
        let comp = companion(&app, "-n 60 127.0.0.1", false);
        let pid = process::spawn(Path::new(&app), &["-n".into(), "60".into(), "127.0.0.1".into()], Path::new(&app).parent().unwrap(), &[]).unwrap();
        std::thread::sleep(Duration::from_millis(300));

        let (_g, game_exe) = fake_game_dir("quickgame.exe");
        let g = game(&game_exe, "-n 2 127.0.0.1");
        let rec = recorder();
        let status = new_status(&g, std::slice::from_ref(&comp), None);
        let fin = run_session(&rec, &AppRegistry::default(), plan(g, vec![comp]), status);
        assert_eq!(fin.steps[0].result, StepResult::AlreadyRunning);
        assert_eq!(fin.state, LaunchState::Closed);
        // Never started a second copy; the profile closes apps on exit, which
        // includes apps that were already running.
        std::thread::sleep(Duration::from_millis(500));
        assert!(!process::is_alive(pid), "app in the list must be closed when the game exits");
    }

    #[test]
    fn missing_files_fail_cleanly() {
        let missing = "C:\\definitely\\not\\here\\game.exe";
        let g = game(missing, "");
        assert!(checks::game_checks(&g, &GameOverrides::default()).iter().any(|c| c.level == checks::Level::Error));
        let comp = companion("C:\\nope\\app.exe", "", false);
        let got = AppRegistry::default().acquire(Requester::Profile(999), &comp, false);
        assert_eq!(got.result, StepResult::Failed);
        assert!(got.message.unwrap().contains("not found"));

        // A session with a missing game reports Failed and does not hang.
        let rec = recorder();
        let status = new_status(&g, &[], None);
        let fin = run_session(&rec, &AppRegistry::default(), plan(g, vec![]), status);
        assert_eq!(fin.state, LaunchState::Failed);
    }

    #[test]
    fn invalid_program_reports_failure() {
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("broken.exe");
        std::fs::write(&fake, b"not a real program").unwrap();
        let comp = companion(&fake.to_string_lossy(), "", false);
        let got = AppRegistry::default().acquire(Requester::Profile(999), &comp, false);
        assert_eq!(got.result, StepResult::Failed, "{:?}", got.message);
    }

    #[test]
    fn duplicate_session_is_rejected() {
        let mgr = LaunchManager::default();
        let g = game("C:\\x\\g.exe", "");
        mgr.begin(new_status(&g, &[], None)).unwrap();
        assert!(mgr.begin(new_status(&g, &[], None)).is_err());
        let mut done = new_status(&g, &[], None);
        done.state = LaunchState::Closed;
        mgr.update(&done);
        assert_eq!(mgr.report(g.id).map(|s| s.state), Some(LaunchState::Closed));
        assert!(mgr.begin(new_status(&g, &[], None)).is_ok());
    }

    #[test]
    fn profile_overrides_reach_the_game() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let exe = d.path().join("override_game.exe");
        std::fs::copy(format!("{root}\\System32\\cmd.exe"), &exe).unwrap();
        let g = game(&exe.to_string_lossy(), "/d /c");
        let mut p = plan(g.clone(), vec![]);
        p.overrides = GameOverrides {
            priority: Default::default(),
            delay_ms: 0,
            args: "echo %LAMA_ENV_TEST%>env_out.txt".into(),
            working_dir: Some(out.path().to_string_lossy().to_string()),
            env: vec![("LAMA_ENV_TEST".into(), "hello".into())],
        };
        let fin = run_session(&recorder(), &AppRegistry::default(), p, new_status(&g, &[], None));
        assert_ne!(fin.state, LaunchState::Failed, "{:?}", fin.message);
        let text = std::fs::read_to_string(out.path().join("env_out.txt")).unwrap();
        assert_eq!(text.trim(), "hello");
    }

    /// A game-only profile: no apps, the game starts after the delay and
    /// gets the profile's priority.
    #[test]
    fn game_only_profile_sets_priority_after_delay() {
        let (_g, exe) = fake_game_dir("prio_game.exe");
        let g = game(&exe, "-n 3 127.0.0.1");
        let mut p = plan(g.clone(), vec![]);
        p.overrides.priority = crate::models::GamePriority::High;
        p.overrides.delay_ms = 600;
        let t = Instant::now();
        let fin = run_session(&recorder(), &AppRegistry::default(), p, new_status(&g, &[], None));
        assert!(t.elapsed() >= Duration::from_millis(600));
        assert_eq!(fin.state, LaunchState::Closed, "{:?}", fin.message);
        assert_eq!(fin.steps.len(), 1, "no app steps");
        let detail = fin.steps[0].detail.clone().unwrap_or_default();
        assert!(detail.contains("Priority set to high"), "{detail}");
    }

    #[test]
    fn set_priority_changes_the_class() {
        let (_g, exe) = fake_game_dir("prio_check.exe");
        let exe_path = std::path::Path::new(&exe);
        let pid = process::spawn(exe_path, &["-n".into(), "3".into(), "127.0.0.1".into()], exe_path.parent().unwrap(), &[]).unwrap();
        assert!(process::set_priority(pid, crate::models::GamePriority::AboveNormal));
        assert_eq!(process::priority_class(pid), 0x8000); // ABOVE_NORMAL_PRIORITY_CLASS
        process::wait_for_exit(pid);
    }

    #[test]
    fn finished_sessions_become_history() {
        let g = game("C:\\x.exe", "");
        let mut st = new_status(&g, &[], None);
        st.steps.insert(0, LaunchStep::new("Discord", false));
        st.steps[0].result = StepResult::Started;
        st.state = LaunchState::Closed;
        st.running_since = Some(10_000);
        st.finished_at = Some(70_500);
        let r = session_record(&st).unwrap();
        assert_eq!((r.started_at, r.ended_at, r.duration_secs, r.outcome.as_str()), (10_000, Some(70_500), Some(60), "closed"));
        assert_eq!(r.apps, ["Discord"]);
        st.state = LaunchState::NotDetected;
        let r = session_record(&st).unwrap();
        assert_eq!((r.duration_secs, r.outcome.as_str()), (None, "notDetected"));
        st.state = LaunchState::Failed;
        assert!(session_record(&st).is_none(), "failed launches are not history");
    }

    #[test]
    fn failures_carry_a_hint() {
        let g = game("C:\\definitely\\not\\here\\game.exe", "");
        let fin = run_session(&recorder(), &AppRegistry::default(), plan(g.clone(), vec![]), new_status(&g, &[], None));
        assert_eq!(fin.state, LaunchState::Failed);
        assert!(fin.hint.is_some());
        assert!(fin.steps[0].hint.is_some());
        assert!(fin.finished_at.is_some());
    }

    #[test]
    fn running_profile_keeps_shared_app_open_after_game_cleanup() {
        let apps = AppRegistry::default();
        let (_c, app) = fake_game_dir("env_shared_app.exe");
        let comp = companion(&app, "-n 60 127.0.0.1", false);
        // A profile started on its own runs the app first and wants it closed when stopped.
        assert_eq!(apps.acquire(Requester::Profile(9), &comp, true).result, StepResult::Started);

        let (_g, game_exe) = fake_game_dir("env_game.exe");
        let g = game(&game_exe, "-n 2 127.0.0.1");
        let fin = run_session(&recorder(), &apps, plan(g.clone(), vec![comp.clone()]), new_status(&g, std::slice::from_ref(&comp), None));
        assert_eq!(fin.state, LaunchState::Closed);
        assert_eq!(fin.steps[0].result, StepResult::AlreadyRunning, "not started twice");
        std::thread::sleep(Duration::from_millis(300));
        let count = || process::list().iter().filter(|p| p.name.eq_ignore_ascii_case("env_shared_app.exe")).count();
        assert_eq!(count(), 1, "the game's cleanup must not close an app a running profile uses");

        assert_eq!(apps.release(Requester::Profile(9), true).len(), 1);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count(), 0, "closed once the profile is stopped");
    }

    #[test]
    fn apps_stay_open_when_profile_cleanup_is_off() {
        let (_g, game_exe) = fake_game_dir("cleanup_off_game.exe");
        let (_c, app) = fake_game_dir("cleanup_off_app.exe");
        let g = game(&game_exe, "-n 2 127.0.0.1");
        let comps = vec![companion(&app, "-n 60 127.0.0.1", false)];
        let mut p = plan(g.clone(), comps.clone());
        p.close_apps_on_exit = false;
        let fin = run_session(&recorder(), &AppRegistry::default(), p, new_status(&g, &comps, None));
        assert_eq!(fin.state, LaunchState::Closed);
        let procs: Vec<_> = process::list().into_iter().filter(|x| x.name.eq_ignore_ascii_case("cleanup_off_app.exe")).collect();
        assert_eq!(procs.len(), 1, "app must keep running");
        process::close_gracefully(procs[0].pid, Duration::from_millis(100));
    }

    #[test]
    fn roblox_studio_helpers_are_not_the_game() {
        let versions = tempfile::tempdir().unwrap();
        let mut g = game("C:\\nope\\RobloxPlayerBeta.exe", "");
        g.platform = Platform::Roblox;
        g.detected = true;
        g.install_dir = Some(versions.path().to_string_lossy().to_string());
        let dir = game_dir(&g);
        let studio = versions.path().join("version-b").join("StudioMCP.exe");
        let player = versions.path().join("version-a").join("RobloxPlayerBeta.exe");
        assert!(!is_game_process(&studio, &g, dir.as_deref()));
        assert!(is_game_process(&player, &g, dir.as_deref()));
    }

    #[test]
    fn detects_running_game_by_install_dir() {
        let (_g, game_exe) = fake_game_dir("running_game.exe");
        let pid = process::spawn(Path::new(&game_exe), &["-n".into(), "30".into(), "127.0.0.1".into()], Path::new(&game_exe).parent().unwrap(), &[]).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let mut g = game(&game_exe, "");
        g.exe_path = None; // platform game: only the folder is known
        assert_eq!(find_running_game(&g), Some(pid));
        process::close_gracefully(pid, Duration::from_millis(100));
    }
}
