//! Shared application state and the bridge between launch sessions and the UI.

use crate::launch::{LaunchManager, LaunchStatus, SessionHost};
use crate::models::Game;
use crate::settings::Settings;
use crate::storage::{games, Db, sessions};
use std::path::PathBuf;
use std::sync::{Mutex, RwLock};
use tauri::{AppHandle, Emitter, Manager};

/// LAMA's window was open when a game started, so it hid itself: show it
/// again when the game exits.
static REOPEN_AFTER_GAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct AppState {
    pub db: Db,
    pub settings: RwLock<Settings>,
    pub launches: LaunchManager,
    pub data_dir: PathBuf,
    /// One-time messages for the UI (e.g. database recovery).
    pub notices: Mutex<Vec<String>>,
    /// Serializes library scans.
    pub scan_lock: Mutex<()>,
}

impl AppState {
    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_settings(&self, s: Settings) {
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s;
    }
}

pub const EVENT_LAUNCH_STATUS: &str = "launch-status";
pub const EVENT_GAME_UPDATED: &str = "game-updated";
pub const EVENT_PROFILE_RUN: &str = "profile-run";
pub const EVENT_SESSION_ADDED: &str = "session-added";
pub const EVENT_SETTINGS_CHANGED: &str = "settings-changed";

/// `SessionHost` implementation used by real launches.
pub struct AppHost {
    pub app: AppHandle,
}

impl AppHost {
    fn emit_game(&self, game_id: i64) {
        let state = self.app.state::<AppState>();
        if let Ok(g) = state.db.with(|c| games::get(c, game_id)) {
            let _ = self.app.emit::<Game>(EVENT_GAME_UPDATED, g);
        }
    }
}

impl SessionHost for AppHost {
    fn other_game_active_on(&self, platform: crate::models::Platform, game_id: i64) -> bool {
        let state = self.app.state::<AppState>();
        state.launches.statuses().iter().filter(|s| s.game_id != game_id && s.state.is_active()).any(|s| {
            state.db.with(|c| crate::storage::games::get(c, s.game_id)).map(|g| g.platform == platform).unwrap_or(false)
        })
    }

    fn report(&self, status: &LaunchStatus) {
        let state = self.app.state::<AppState>();
        if state.launches.update(status) {
            // The session just ended: one history row, written once.
            if let Some(rec) = crate::launch::session_record(status) {
                if let Ok(id) = state.db.with(|c| sessions::insert(c, &rec)) {
                    let _ = self.app.emit(EVENT_SESSION_ADDED, crate::models::Session { id, ..rec });
                }
            }
        }
        let _ = self.app.emit(EVENT_LAUNCH_STATUS, status);
    }

    fn game_started(&self, game_id: i64) {
        let state = self.app.state::<AppState>();
        let _ = state.db.with(|c| games::mark_played(c, game_id));
        crate::power::game_started(&state.data_dir, state.settings().gaming_power_plan.as_deref());
        self.emit_game(game_id);
        // Get out of the way while playing. If LAMA was open, it comes back
        // when the game exits.
        let was_open = self
            .app
            .get_webview_window("main")
            .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
            .unwrap_or(false);
        if was_open {
            REOPEN_AFTER_GAME.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        crate::hide_to_tray(&self.app);
    }

    fn game_exited(&self, game_id: i64, played_secs: i64) {
        let state = self.app.state::<AppState>();
        let _ = state.db.with(|c| games::add_playtime(c, game_id, played_secs));
        self.emit_game(game_id);
        // Bring LAMA back once the last running game has closed.
        let others = state.launches.statuses().iter().any(|s| s.game_id != game_id && s.state.is_active());
        if !others {
            crate::power::games_ended(&state.data_dir);
        }
        if !others && REOPEN_AFTER_GAME.swap(false, std::sync::atomic::Ordering::SeqCst) {
            let app = self.app.clone();
            let _ = self.app.run_on_main_thread(move || crate::show_main(&app));
        }
    }
}
