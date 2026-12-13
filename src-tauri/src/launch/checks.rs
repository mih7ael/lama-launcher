//! Pre-launch checks: what LAMA will start and what may go wrong, computed
//! on demand (when the user presses Play or opens the launch overview).
//! Errors block the launch; warnings and notes do not.

use super::{client_command, find_running_companion, find_running_game, process, validate, GameOverrides};
use crate::models::{Companion, Game, LaunchMode, Platform};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
    Info,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub level: Level,
    pub text: String,
    pub hint: Option<String>,
}

fn check(level: Level, text: impl Into<String>, hint: Option<&str>) -> Check {
    // Hints are fixed texts: translated here.
    Check { level, text: text.into(), hint: hint.map(|h| crate::i18n::translate(h, &[])) }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AppState {
    /// Will be started.
    Ready,
    /// Already running; it will not be started again (or closed by LAMA).
    Running,
    /// Its program file is missing or invalid; it will be skipped.
    Problem,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppPreview {
    pub id: Option<i64>,
    pub name: String,
    pub enabled: bool,
    pub delay_ms: u32,
    pub state: AppState,
    pub message: Option<String>,
}

pub fn platform_label(p: Platform) -> &'static str {
    match p {
        Platform::Steam => "Steam",
        Platform::Epic => "Epic Games",
        Platform::Gog => "GOG Galaxy",
        Platform::Ubisoft => "Ubisoft Connect",
        Platform::Ea => "EA app",
        Platform::Rockstar => "Rockstar Games Launcher",
        Platform::Battlenet => "Battle.net",
        Platform::Xbox => "Xbox",
        Platform::Riot => "Riot Client",
        Platform::Amazon => "Amazon Games",
        Platform::Roblox => "Roblox",
        Platform::Folder | Platform::Manual => "platform",
    }
}

/// Is a URI scheme (e.g. `steam`) registered with Windows?
fn scheme_registered(scheme: &str) -> bool {
    use winreg::enums::HKEY_CLASSES_ROOT;
    winreg::RegKey::predef(HKEY_CLASSES_ROOT).open_subkey(scheme).is_ok()
}

/// Checks for the game itself (with the selected profile's overrides).
pub fn game_checks(game: &Game, extra: &GameOverrides) -> Vec<Check> {
    let mut out = Vec::new();
    if game.missing {
        out.push(check(
            Level::Warning,
            tr!("{name} was not found by the last scan.", name = game.name),
            Some("If it was uninstalled, remove it from your library. If it moved, rescan your library."),
        ));
    }
    if let Some(dir) = game.install_dir.as_deref() {
        if !Path::new(dir).is_dir() {
            out.push(check(Level::Warning, tr!("The install folder is missing: {dir}", dir = dir), Some("Reinstall the game or rescan your library.")));
        }
    }
    match game.launch_mode {
        LaunchMode::Platform => {
            let label = platform_label(game.platform);
            if let Some(cmd) = client_command(game) {
                if let Err(e) = cmd {
                    out.push(check(Level::Error, e.0, Some("Install the platform client, or edit the game and start it from its executable.")));
                }
            } else {
                match game.launch_uri.as_deref() {
                    None => out.push(check(Level::Error, tr!("This game has no platform launch link."), Some("Edit the game and choose its executable."))),
                    Some(uri) => {
                        if let Err(e) = validate::uri(uri) {
                            out.push(check(Level::Error, e.0, None));
                        } else if let Some(scheme) = uri.split("://").next().filter(|_| uri.contains("://")) {
                            if !scheme_registered(scheme) {
                                out.push(check(
                                    Level::Error,
                                    tr!("{label} is not installed ({scheme}:// links are not registered with Windows).", label = label, scheme = scheme),
                                    Some("Install or repair the platform client, or edit the game and start it from its executable."),
                                ));
                            }
                        }
                    }
                }
            }
            if !extra.is_empty() {
                out.push(check(
                    Level::Info,
                    tr!("This profile's game arguments, folder and variables are not used: the game starts through {label}.", label = label),
                    Some("To use them, edit the game and start it from its executable."),
                ));
            }
        }
        LaunchMode::Executable => match game.exe_path.as_deref() {
            None => out.push(check(Level::Error, tr!("No executable is set for this game."), Some("Edit the game and choose its .exe file."))),
            Some(exe) => match validate::executable(exe) {
                Err(e) => out.push(check(Level::Error, e.0, Some("Edit the game and choose its .exe file again."))),
                Ok(exe) => {
                    if let Err(e) = validate::split_args(&game.launch_args) {
                        out.push(check(Level::Error, tr!("Game arguments: {e}", e = e.0), Some("Fix the launch arguments in the game's settings.")));
                    }
                    if let Err(e) = validate::split_args(&extra.args) {
                        out.push(check(Level::Error, tr!("Profile arguments: {e}", e = e.0), Some("Fix the game arguments in the profile.")));
                    }
                    let wd = extra.working_dir.as_deref().or(game.working_dir.as_deref());
                    if let Err(e) = validate::working_dir(wd, &exe) {
                        out.push(check(Level::Error, tr!("Working folder: {e}", e = e.0), Some("Choose an existing folder or clear the setting.")));
                    }
                }
            },
        },
    }
    if find_running_game(game).is_some() {
        out.push(check(Level::Error, tr!("{name} is already running.", name = game.name), Some("Switch to the running game, or close it first.")));
    }
    out
}

/// What each companion app will do if the launch goes ahead.
pub fn app_previews(companions: &[Companion]) -> Vec<AppPreview> {
    let procs = if companions.is_empty() { Vec::new() } else { process::list() };
    companions
        .iter()
        .map(|c| {
            let problem = validate::executable(&c.exe_path)
                .and_then(|exe| validate::split_args(&c.args).and_then(|_| validate::working_dir(c.working_dir.as_deref(), &exe)))
                .err();
            let (state, message) = match problem {
                Some(e) => (AppState::Problem, Some(tr!("{problem} It will be skipped.", problem = e.0))),
                None if find_running_companion(c, &procs).is_some() => (AppState::Running, Some(tr!("Already running, so it is not started again."))),
                None => (AppState::Ready, None),
            };
            AppPreview { id: c.id, name: c.name.clone(), enabled: c.enabled, delay_ms: c.delay_ms, state, message }
        })
        .collect()
}
