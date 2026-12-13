//! Closing store apps (Epic Games Launcher, Steam, ...) that a launch opened.
//!
//! Off by default (Settings → Launching). Rules:
//! - Only store processes that did not exist before LAMA started the game are
//!   touched; if the store app was already open, it is left alone.
//! - "As soon as the game runs" only for stores whose games keep running
//!   without the store app (Epic, GOG Galaxy, Battle.net). Other stores are
//!   closed after the game exits instead.
//! - Steam is asked to shut down with its own `-shutdown` command. Others get
//!   a close request first and are only ended if they don't react.

use super::process::{self, ProcInfo};
use crate::models::Platform;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum CloseStore {
    #[default]
    Off,
    /// Close the store app once the game has exited.
    AfterGame,
    /// Close it as soon as the game is running (where that is safe), otherwise
    /// after the game.
    WhenRunning,
}

pub struct Store {
    pub name: &'static str,
    /// The store's main program (lower case).
    main: &'static [&'static str],
    /// Helper processes that belong to it (lower case).
    helpers: &'static [&'static str],
    /// Its games keep running when the store app is closed.
    pub safe_while_running: bool,
}

pub fn store_for(p: Platform) -> Option<&'static Store> {
    static EPIC: Store = Store {
        name: "Epic Games Launcher",
        main: &["epicgameslauncher.exe"],
        helpers: &["epicwebhelper.exe", "unrealcefsubprocess.exe"],
        safe_while_running: true,
    };
    static GOG: Store = Store {
        name: "GOG Galaxy",
        main: &["galaxyclient.exe"],
        helpers: &["galaxyclient helper.exe", "gog galaxy notifications renderer.exe"],
        safe_while_running: true,
    };
    static BNET: Store = Store { name: "Battle.net", main: &["battle.net.exe"], helpers: &[], safe_while_running: true };
    static STEAM: Store = Store { name: "Steam", main: &["steam.exe"], helpers: &["steamwebhelper.exe"], safe_while_running: false };
    static EA: Store = Store { name: "EA app", main: &["eadesktop.exe"], helpers: &["eacefsubprocess.exe"], safe_while_running: false };
    static UBI: Store = Store { name: "Ubisoft Connect", main: &["ubisoftconnect.exe", "upc.exe"], helpers: &["uplaywebcore.exe"], safe_while_running: false };
    match p {
        Platform::Epic => Some(&EPIC),
        Platform::Gog => Some(&GOG),
        Platform::Battlenet => Some(&BNET),
        Platform::Steam => Some(&STEAM),
        Platform::Ea => Some(&EA),
        Platform::Ubisoft => Some(&UBI),
        // Rockstar, Xbox, Riot, Amazon: their games need the app, or its
        // program names are too generic to be sure. Never closed.
        _ => None,
    }
}

fn is_main(s: &Store, p: &ProcInfo) -> bool {
    s.main.iter().any(|n| p.name.eq_ignore_ascii_case(n))
}

fn belongs(s: &Store, p: &ProcInfo) -> bool {
    is_main(s, p) || s.helpers.iter().any(|n| p.name.eq_ignore_ascii_case(n))
}

/// Close the store app (main program and its helpers), whether or not it was
/// open before Play: the user chose to close it. Returns a line for the
/// launch report, or None when there was nothing to close.
pub fn close(s: &Store) -> Option<String> {
    let new: Vec<ProcInfo> = process::list().into_iter().filter(|p| belongs(s, p)).collect();
    let mains: Vec<&ProcInfo> = new.iter().filter(|p| is_main(s, p)).collect();
    if mains.is_empty() {
        return None;
    }
    let mut ok = true;
    for m in &mains {
        let graceful = if s.name == "Steam" { steam_shutdown(m.pid) } else { false };
        if !graceful {
            ok &= process::close_gracefully(m.pid, Duration::from_secs(8));
        }
    }
    // Helpers normally exit with the main program; end any that were left.
    std::thread::sleep(Duration::from_millis(1500));
    for p in process::list().into_iter().filter(|p| belongs(s, p)) {
        let _ = process::close_gracefully(p.pid, Duration::from_millis(500));
    }
    Some(if ok { tr!("Closed {name}.", name = s.name) } else { tr!("Tried to close {name}, but it did not close.", name = s.name) })
}

/// `steam.exe -shutdown` makes Steam exit cleanly. True when it exited.
fn steam_shutdown(pid: u32) -> bool {
    let Some(exe) = process::image_path(pid) else { return false };
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    if process::spawn(&exe, &["-shutdown".into()], &dir, &[]).is_err() {
        return false;
    }
    match process::waitable(pid) {
        Some(w) => w.wait_timeout(Duration::from_secs(20)),
        None => !process::is_alive(pid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_stores_close_while_the_game_runs() {
        assert!(store_for(Platform::Epic).unwrap().safe_while_running);
        assert!(!store_for(Platform::Steam).unwrap().safe_while_running);
        assert!(!store_for(Platform::Ea).unwrap().safe_while_running);
        assert!(store_for(Platform::Rockstar).is_none());
        assert!(store_for(Platform::Manual).is_none());
    }
}
