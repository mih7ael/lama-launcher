//! Installed-game detection. Each platform has its own module that reads the
//! platform's local metadata (manifests, registry). Detection never modifies
//! anything and only runs when requested (manual scan or once at startup).

pub mod battlenet;
mod ea;
mod epic;
pub mod exe_pick;
mod folders;
mod gog;
pub mod registry;
mod rockstar;
pub mod riot;
mod amazon;
pub mod roblox;
pub(crate) mod steam;
mod ubisoft;
pub(crate) mod vdf;
mod xbox;

use crate::error::AppResult;
use crate::models::{Platform, ScanError};
use crate::settings::Settings;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct DetectedGame {
    pub platform: Platform,
    /// Stable identifier within the platform (Steam app id, Epic app name, ...).
    pub platform_id: String,
    pub name: String,
    pub install_dir: Option<String>,
    /// Main executable when known. Used for direct launch and to recognise the
    /// game process.
    pub exe_path: Option<String>,
    pub launch_args: String,
    pub working_dir: Option<String>,
    /// URI that starts the game through its platform client.
    pub launch_uri: Option<String>,
    /// Launched through the platform client without a URI (Battle.net).
    pub platform_launch: bool,
    pub artwork: Option<String>,
}

impl DetectedGame {
    pub fn new(platform: Platform, platform_id: impl Into<String>, name: impl Into<String>) -> Self {
        DetectedGame {
            platform,
            platform_id: platform_id.into(),
            name: name.into(),
            install_dir: None,
            exe_path: None,
            launch_args: String::new(),
            working_dir: None,
            launch_uri: None,
            platform_launch: false,
            artwork: None,
        }
    }
}

pub struct ScanOutput {
    pub games: Vec<DetectedGame>,
    /// Platforms that were scanned successfully (used to flag missing games).
    pub scanned: Vec<Platform>,
    pub errors: Vec<ScanError>,
}

type Detector = fn() -> AppResult<Vec<DetectedGame>>;

/// Run all enabled detectors in parallel.
pub fn scan(settings: &Settings) -> ScanOutput {
    let s = &settings.sources;
    let detectors: Vec<(Platform, Detector)> = [
        (Platform::Steam, s.steam, steam::detect as Detector),
        (Platform::Epic, s.epic, epic::detect as Detector),
        (Platform::Gog, s.gog, gog::detect as Detector),
        (Platform::Ubisoft, s.ubisoft, ubisoft::detect as Detector),
        (Platform::Ea, s.ea, ea::detect as Detector),
        (Platform::Rockstar, s.rockstar, rockstar::detect as Detector),
        (Platform::Battlenet, s.battlenet, battlenet::detect as Detector),
        (Platform::Xbox, s.xbox, xbox::detect as Detector),
        (Platform::Riot, s.riot, riot::detect as Detector),
        (Platform::Amazon, s.amazon, amazon::detect as Detector),
        (Platform::Roblox, s.roblox, roblox::detect as Detector),
    ]
    .into_iter()
    .filter(|(_, enabled, _)| *enabled)
    .map(|(p, _, f)| (p, f))
    .collect();

    let folders = settings.scan_folders.clone();
    let mut results: Vec<(Platform, AppResult<Vec<DetectedGame>>)> = std::thread::scope(|scope| {
        let mut handles: Vec<_> = detectors
            .into_iter()
            .map(|(p, f)| (p, scope.spawn(move || f())))
            .collect();
        let folder_handle = (!folders.is_empty()).then(|| scope.spawn(|| folders::detect(&folders)));
        let mut out: Vec<(Platform, AppResult<Vec<DetectedGame>>)> = handles
            .drain(..)
            .map(|(p, h)| (p, h.join().unwrap_or_else(|_| Err(crate::error::AppError::new(tr!("detector crashed"))))))
            .collect();
        if let Some(h) = folder_handle {
            out.push((Platform::Folder, h.join().unwrap_or_else(|_| Err(crate::error::AppError::new(tr!("detector crashed"))))));
        }
        out
    });

    let mut games: Vec<DetectedGame> = Vec::new();
    let mut scanned = Vec::new();
    let mut errors = Vec::new();
    for (p, r) in results.drain(..) {
        match r {
            Ok(list) => {
                scanned.push(p);
                for g in list {
                    if !games.iter().any(|x| x.platform == g.platform && x.platform_id == g.platform_id) {
                        games.push(g);
                    }
                }
            }
            Err(e) => errors.push(ScanError { platform: p.as_str().into(), message: e.0 }),
        }
    }
    ScanOutput { games: dedupe(games), scanned, errors }
}

/// The same installation can be reported by more than one source (a Steam
/// game also listed by the EA app, a platform game inside a scan folder).
/// Keep the first report: platform detectors run before folder scanning and
/// are listed in priority order.
fn dedupe(games: Vec<DetectedGame>) -> Vec<DetectedGame> {
    let key = |g: &DetectedGame| g.install_dir.as_deref().map(|d| d.trim_end_matches('\\').to_lowercase());
    let mut out: Vec<DetectedGame> = Vec::with_capacity(games.len());
    for g in games {
        let dup = match key(&g) {
            // Roblox's install folder is shared with Roblox Studio; never merge on it.
            Some(k) if g.platform != Platform::Roblox => {
                out.iter().any(|x| x.platform != g.platform && x.platform != Platform::Roblox && key(x).as_deref() == Some(k.as_str()))
            }
            _ => false,
        };
        if !dup {
            out.push(g);
        }
    }
    out
}

/// Convert a path to a clean Windows-style string.
pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_install_from_two_sources_is_kept_once() {
        let mut steam = DetectedGame::new(Platform::Steam, "1", "Game");
        steam.install_dir = Some("D:\\Games\\Game".into());
        let mut ea = DetectedGame::new(Platform::Ea, "x", "Game");
        ea.install_dir = Some("d:\\games\\game\\".into());
        let mut folder = DetectedGame::new(Platform::Folder, "y", "Game");
        folder.install_dir = Some("D:\\Games\\Game".into());
        let mut other = DetectedGame::new(Platform::Steam, "2", "Other");
        other.install_dir = Some("D:\\Games\\Other".into());
        let out = dedupe(vec![steam, ea, folder, other]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].platform, Platform::Steam);
    }

    /// Runs the real detectors against this machine. It must never fail or
    /// panic regardless of which platforms are installed.
    #[test]
    fn scan_on_this_machine_is_safe() {
        let out = scan(&Settings::default());
        for g in &out.games {
            assert!(!g.name.trim().is_empty());
            assert!(!g.platform_id.is_empty());
        }
        println!("detected {} games, errors: {:?}", out.games.len(), out.errors);
        for g in &out.games {
            println!("  [{}] {} exe={:?} uri={:?} art={}", g.platform.as_str(), g.name, g.exe_path, g.launch_uri, g.artwork.is_some());
        }
    }
}
