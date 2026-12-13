//! Presets for common gaming apps: where they are usually installed and how
//! they need to be started. Only presets whose program exists on this PC are
//! offered; nothing is downloaded or started.

use crate::models::AppCandidate;
use std::path::{Path, PathBuf};

enum Start {
    /// Start the program itself.
    Exe,
    /// Start the program in its own folder (OBS needs this).
    InOwnFolder,
    /// Squirrel installs (`Update.exe --processStart X.exe`): the real
    /// program lives in a folder that changes with every update.
    Squirrel,
}

struct Preset {
    name: &'static str,
    /// Candidate locations: `%VAR%\rest`. The first that exists is used.
    paths: &'static [&'static str],
    start: Start,
}

const PRESETS: &[Preset] = &[
    Preset { name: "Discord", paths: &[r"%LOCALAPPDATA%\Discord\Discord.exe"], start: Start::Squirrel },
    Preset { name: "Discord PTB", paths: &[r"%LOCALAPPDATA%\DiscordPTB\DiscordPTB.exe"], start: Start::Squirrel },
    Preset { name: "Discord Canary", paths: &[r"%LOCALAPPDATA%\DiscordCanary\DiscordCanary.exe"], start: Start::Squirrel },
    Preset { name: "Spotify", paths: &[r"%APPDATA%\Spotify\Spotify.exe"], start: Start::Exe },
    Preset {
        name: "OBS Studio",
        paths: &[r"%ProgramFiles%\obs-studio\bin\64bit\obs64.exe", r"%ProgramFiles(x86)%\obs-studio\bin\64bit\obs64.exe"],
        start: Start::InOwnFolder,
    },
    Preset { name: "Streamlabs Desktop", paths: &[r"%ProgramFiles%\Streamlabs OBS\Streamlabs OBS.exe"], start: Start::Exe },
    Preset { name: "Medal", paths: &[r"%LOCALAPPDATA%\Medal\Medal.exe"], start: Start::Squirrel },
    Preset { name: "FACEIT", paths: &[r"%LOCALAPPDATA%\FACEIT\FACEIT.exe"], start: Start::Squirrel },
    Preset { name: "Steam", paths: &[r"%ProgramFiles(x86)%\Steam\steam.exe", r"%ProgramFiles%\Steam\steam.exe"], start: Start::Exe },
    Preset {
        name: "Epic Games Launcher",
        paths: &[r"%ProgramFiles(x86)%\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe"],
        start: Start::Exe,
    },
    Preset { name: "TeamSpeak", paths: &[r"%LOCALAPPDATA%\Programs\TeamSpeak\TeamSpeak.exe"], start: Start::Exe },
    Preset { name: "TeamSpeak 3", paths: &[r"%ProgramFiles%\TeamSpeak 3 Client\ts3client_win64.exe"], start: Start::InOwnFolder },
    Preset { name: "SteelSeries GG", paths: &[r"%ProgramFiles%\SteelSeries\GG\SteelSeriesGG.exe"], start: Start::Exe },
    Preset { name: "Logitech G HUB", paths: &[r"%ProgramFiles%\LGHUB\lghub.exe"], start: Start::Exe },
    Preset { name: "Corsair iCUE", paths: &[r"%ProgramFiles%\Corsair\Corsair iCUE5 Software\iCUE.exe", r"%ProgramFiles%\Corsair\CORSAIR iCUE 4 Software\iCUE.exe"], start: Start::Exe },
    Preset { name: "Elgato Stream Deck", paths: &[r"%ProgramFiles%\Elgato\StreamDeck\StreamDeck.exe"], start: Start::Exe },
    Preset { name: "MSI Afterburner", paths: &[r"%ProgramFiles(x86)%\MSI Afterburner\MSIAfterburner.exe"], start: Start::Exe },
    Preset { name: "Overwolf", paths: &[r"%ProgramFiles(x86)%\Overwolf\OverwolfLauncher.exe"], start: Start::Exe },
    Preset { name: "Parsec", paths: &[r"%ProgramFiles%\Parsec\parsecd.exe"], start: Start::Exe },
    Preset { name: "HWiNFO", paths: &[r"%ProgramFiles%\HWiNFO64\HWiNFO64.exe"], start: Start::Exe },
];

fn expand(p: &str) -> Option<PathBuf> {
    let rest = p.strip_prefix('%')?;
    let (var, tail) = rest.split_once('%')?;
    let base = std::env::var_os(var)?;
    Some(Path::new(&base).join(tail.trim_start_matches('\\')))
}

fn resolve(p: &Preset) -> Option<AppCandidate> {
    for raw in p.paths {
        let Some(path) = expand(raw) else { continue };
        match p.start {
            Start::Squirrel => {
                let dir = path.parent()?;
                let updater = dir.join("Update.exe");
                let exe = path.file_name()?.to_string_lossy().to_string();
                // Installed when the updater and at least one app-x.y.z folder with the program exist.
                let installed = updater.is_file()
                    && std::fs::read_dir(dir).ok()?.flatten().any(|e| e.file_name().to_string_lossy().starts_with("app-") && e.path().join(&exe).is_file());
                if installed {
                    return Some(AppCandidate {
                        name: p.name.into(),
                        exe_path: updater.to_string_lossy().into(),
                        args: format!("--processStart {}", crate::launch::process::quote_arg(&exe)),
                        detect_name: Some(exe),
                        working_dir: None,
                    });
                }
            }
            Start::Exe | Start::InOwnFolder if path.is_file() => {
                return Some(AppCandidate {
                    name: p.name.into(),
                    exe_path: path.to_string_lossy().into(),
                    args: String::new(),
                    detect_name: None,
                    working_dir: matches!(p.start, Start::InOwnFolder).then(|| path.parent().map(|d| d.to_string_lossy().to_string())).flatten(),
                });
            }
            _ => {}
        }
    }
    None
}

/// Presets whose program is installed on this PC.
pub fn installed() -> Vec<AppCandidate> {
    PRESETS.iter().filter_map(resolve).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_and_detects() {
        assert!(expand(r"%SystemRoot%\System32\cmd.exe").unwrap().is_file());
        assert!(expand(r"%LAMA_NO_SUCH_VAR%\x.exe").is_none());
        assert!(expand(r"C:\x.exe").is_none());
        // Every preset that is reported must point at a real program.
        for c in installed() {
            assert!(Path::new(&c.exe_path).is_file(), "{}", c.exe_path);
        }
        // Presets are only reported when found.
        let fake = Preset { name: "Nope", paths: &[r"%SystemRoot%\lama-not-here.exe"], start: Start::Exe };
        assert!(resolve(&fake).is_none());
        let real = Preset { name: "cmd", paths: &[r"%SystemRoot%\System32\cmd.exe"], start: Start::InOwnFolder };
        let r = resolve(&real).unwrap();
        assert!(r.working_dir.unwrap().to_lowercase().ends_with("system32"));
    }

    #[test]
    #[ignore]
    fn list_installed_presets() {
        for c in installed() {
            println!("{} | {} {} | {:?}", c.name, c.exe_path, c.args, c.working_dir);
        }
    }
}
