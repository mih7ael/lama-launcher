//! Battle.net: games are found through "Apps & features" entries created by
//! the Blizzard uninstaller (`--uid=<product uid>`). Known products are
//! launched with `Battle.net.exe --exec="launch <code>"`; other products fall
//! back to their executable.

use super::exe_pick::pick_main_exe;
use super::registry::{read_string, uninstall_entries, HKLM};
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::PathBuf;

/// Product uid (from the uninstaller) -> Battle.net launch code.
const PRODUCTS: &[(&str, &str)] = &[
    ("prometheus", "Pro"),
    ("wow", "WoW"),
    ("diablo3", "D3"),
    ("fenris", "Fen"),
    ("osi", "OSI"),
    ("hs_beta", "WTCG"),
    ("heroes", "Hero"),
    ("s2", "S2"),
    ("s1", "S1"),
    ("w3", "W3"),
    ("viper", "VIPR"),
    ("odin", "ODIN"),
    ("lazarus", "LAZR"),
    ("fore", "FORE"),
    ("zeus", "ZEUS"),
    ("auks", "AUKS"),
    ("anbs", "ANBS"),
    ("rtro", "RTRO"),
    ("wlby", "WLBY"),
];

/// Location of the Battle.net client executable.
pub fn client_exe() -> Option<PathBuf> {
    let from_reg = read_string(HKLM, r"SOFTWARE\Blizzard Entertainment\Battle.net\Capabilities", "ApplicationIcon")
        .map(|s| s.split(',').next().unwrap_or("").trim_matches('"').to_string())
        .map(PathBuf::from);
    let candidates = [
        from_reg,
        uninstall_entries()
            .into_iter()
            .find(|e| e.name == "Battle.net")
            .and_then(|e| e.install_location)
            .map(|d| PathBuf::from(d).join("Battle.net.exe")),
        std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join(r"Battle.net\Battle.net.exe")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

fn uid_of(uninstall: &str) -> Option<String> {
    let i = uninstall.find("--uid=")?;
    let rest = &uninstall[i + 6..];
    let end = rest.find(|c: char| c.is_whitespace() || c == '"').unwrap_or(rest.len());
    Some(rest[..end].to_lowercase())
}

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let mut out = Vec::new();
    for e in uninstall_entries() {
        if !e.uninstall_string.contains("Battle.net") {
            continue;
        }
        let Some(uid) = uid_of(&e.uninstall_string) else { continue };
        let Some(dir) = e.install_location.as_deref().map(PathBuf::from).filter(|d| d.is_dir()) else { continue };
        // Product uids may carry a region/branch suffix, e.g. "wow_classic".
        let code = PRODUCTS.iter().find(|(u, _)| *u == uid).map(|(_, c)| *c);
        let mut g = DetectedGame::new(Platform::Battlenet, code.map(str::to_string).unwrap_or(uid.clone()), e.name.trim());
        g.exe_path = pick_main_exe(&dir, &e.name).map(|p| path_str(&p));
        g.install_dir = Some(path_str(&dir));
        g.platform_launch = code.is_some();
        out.push(g);
    }
    Ok(out)
}

/// Battle.net client command line that launches a known product.
pub fn command(code: &str) -> AppResult<(PathBuf, Vec<String>)> {
    if !known_code(code) {
        return Err(crate::error::AppError::new(
            "This Battle.net game can't be started through Battle.net. Edit the game and launch its executable instead.",
        ));
    }
    let client = client_exe().ok_or_else(|| crate::error::AppError::new(tr!("Battle.net is not installed or could not be found.")))?;
    Ok((client, vec![format!("--exec=launch {code}")]))
}

/// Launch code for a stored Battle.net game id, if it is a known product.
pub fn known_code(platform_id: &str) -> bool {
    PRODUCTS.iter().any(|(_, c)| *c == platform_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uid() {
        let s = r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --lang=enUS --uid=prometheus --displayname="Overwatch""#;
        assert_eq!(uid_of(s).as_deref(), Some("prometheus"));
        assert!(known_code("Pro"));
        assert!(!known_code("prometheus"));
    }
}
