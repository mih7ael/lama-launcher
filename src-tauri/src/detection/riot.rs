//! Riot Games (VALORANT, League of Legends, ...): one folder per installed
//! product in `%ProgramData%\Riot Games\Metadata\<product>.<patchline>` with a
//! `*.product_settings.yaml`. Games are started through the Riot Client with
//! `--launch-product=<product> --launch-patchline=<patchline>`.

use super::exe_pick::pick_main_exe;
use super::{path_str, DetectedGame};
use crate::error::{AppError, AppResult};
use crate::models::Platform;
use std::path::{Path, PathBuf};

fn riot_data() -> PathBuf {
    std::env::var_os("PROGRAMDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")).join("Riot Games")
}

/// Location of `RiotClientServices.exe`.
pub fn client_exe() -> Option<PathBuf> {
    let text = std::fs::read_to_string(riot_data().join("RiotClientInstalls.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    ["rc_default", "rc_live", "rc_beta"]
        .iter()
        .filter_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

/// Read a top-level `key: value` from the simple YAML Riot writes.
fn yaml_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let rest = l.strip_prefix(key)?.strip_prefix(':')?;
        let v = rest.trim().trim_matches('"').trim_matches('\'').trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

fn display_name(product: &str, shortcut: Option<String>) -> String {
    if let Some(s) = shortcut {
        let s = s.trim_end_matches(".lnk").trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    match product {
        "valorant" => "VALORANT".into(),
        "league_of_legends" => "League of Legends".into(),
        "bacon" => "Legends of Runeterra".into(),
        "lion" => "2XKO".into(),
        other => other.replace('_', " "),
    }
}

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    Ok(detect_in(&riot_data().join("Metadata")))
}

pub fn detect_in(meta: &Path) -> Vec<DetectedGame> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(meta) else { return out };
    for e in entries.flatten() {
        let id = e.file_name().to_string_lossy().to_string();
        let Some((product, patchline)) = id.split_once('.') else { continue };
        if product == "riot_client" || product.is_empty() || patchline.is_empty() {
            continue;
        }
        let settings = e.path().join(format!("{id}.product_settings.yaml"));
        let Ok(text) = std::fs::read_to_string(&settings) else { continue };
        let Some(dir) = yaml_value(&text, "product_install_full_path").map(PathBuf::from).filter(|d| d.is_dir()) else {
            continue;
        };
        let name = display_name(product, yaml_value(&text, "shortcut_name"));
        let mut g = DetectedGame::new(Platform::Riot, id.clone(), name.clone());
        g.exe_path = pick_main_exe(&dir, &name).map(|p| path_str(&p));
        g.install_dir = Some(path_str(&dir));
        g.platform_launch = true;
        out.push(g);
    }
    out
}

/// Riot Client command line for a stored platform id (`product.patchline`).
pub fn command(platform_id: &str) -> AppResult<(PathBuf, Vec<String>)> {
    let (product, patchline) = platform_id
        .split_once('.')
        .filter(|(p, l)| {
            let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            ok(p) && ok(l)
        })
        .ok_or_else(|| AppError::new(tr!("This Riot game has an invalid product id. Run a scan again.")))?;
    let client = client_exe().ok_or_else(|| AppError::new(tr!("The Riot Client is not installed or could not be found.")))?;
    Ok((client, vec![format!("--launch-product={product}"), format!("--launch-patchline={patchline}")]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_product_settings() {
        let meta = tempfile::tempdir().unwrap();
        let game = tempfile::tempdir().unwrap();
        std::fs::write(game.path().join("VALORANT.exe"), b"x").unwrap();
        let loc = game.path().to_string_lossy().replace('\\', "/");
        for id in ["valorant.live", "riot_client.live"] {
            let d = meta.path().join(id);
            std::fs::create_dir(&d).unwrap();
            std::fs::write(
                d.join(format!("{id}.product_settings.yaml")),
                format!("product_install_full_path: \"{loc}\"\nshortcut_name: \"VALORANT.lnk\"\n"),
            )
            .unwrap();
        }
        let g = detect_in(meta.path());
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "VALORANT");
        assert_eq!(g[0].platform_id, "valorant.live");
        assert!(g[0].platform_launch);
        assert!(g[0].exe_path.as_deref().unwrap().ends_with("VALORANT.exe"));
        assert!(command("bad id;rm").is_err());
    }
}
