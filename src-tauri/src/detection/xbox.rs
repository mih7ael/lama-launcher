//! Xbox app / Microsoft Store PC games. The Xbox app records its library
//! folders per drive in `<drive>:\.GamingRoot`; the default is `<drive>:\XboxGames`.
//! Each game has `Content\MicrosoftGame.config` (identity + executable). The
//! package family name is resolved from the AppModel repository in the
//! registry and the game is launched via `shell:AppsFolder\<PFN>!<AppId>`.
//! Store apps installed elsewhere (protected WindowsApps folder) are not
//! detected; they can still be added manually.

use super::registry::{open, subkeys, HKCU};
use super::{path_str, DetectedGame};
use crate::error::AppResult;
use crate::models::Platform;
use std::path::{Path, PathBuf};

const REPO: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

pub fn detect() -> AppResult<Vec<DetectedGame>> {
    let packages: Vec<String> = open(HKCU, REPO).map(|k| subkeys(&k)).unwrap_or_default();
    let mut out = Vec::new();
    for letter in b'C'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", letter as char));
        let mut roots = vec!["XboxGames".to_string()];
        if let Ok(bytes) = std::fs::read(drive.join(".GamingRoot")) {
            for r in parse_gaming_root(&bytes) {
                if !roots.iter().any(|x| x.eq_ignore_ascii_case(&r)) {
                    roots.push(r);
                }
            }
        }
        for rel in roots {
            let Ok(entries) = std::fs::read_dir(drive.join(&rel)) else { continue };
            for e in entries.flatten() {
                let content = e.path().join("Content");
                if let Some(g) = read_game(&content, &packages) {
                    out.push(g);
                }
            }
        }
    }
    Ok(out)
}

/// `.GamingRoot`: "RGBX", a u32 count, then that many NUL-terminated UTF-16
/// folder paths relative to the drive root.
fn parse_gaming_root(bytes: &[u8]) -> Vec<String> {
    if bytes.len() < 8 || &bytes[..4] != b"RGBX" {
        return Vec::new();
    }
    let count = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let units: Vec<u16> = bytes[8..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    units
        .split(|&u| u == 0)
        .filter(|s| !s.is_empty())
        .take(count.min(32))
        .filter_map(|s| String::from_utf16(s).ok())
        .map(|s| s.trim_start_matches(['\\', '/']).to_string())
        // Relative folders on this drive only.
        .filter(|s| !s.is_empty() && !s.contains(':') && !s.split(['\\', '/']).any(|p| p == ".."))
        .collect()
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let i = tag.find(&needle)? + needle.len();
    let end = tag[i..].find('"')?;
    Some(tag[i..i + end].to_string())
}

fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{name} "))?;
    let end = xml[start..].find('>')?;
    Some(&xml[start..start + end])
}

fn read_game(content: &Path, packages: &[String]) -> Option<DetectedGame> {
    let xml = std::fs::read_to_string(content.join("MicrosoftGame.config")).ok()?;
    let identity = attr(element(&xml, "Identity")?, "Name")?;
    let exe_tag = element(&xml, "Executable")?;
    let exe_name = attr(exe_tag, "Name")?;
    let app_id = attr(exe_tag, "Id").unwrap_or_else(|| "Game".into());
    let visuals = element(&xml, "ShellVisuals");
    let name = visuals
        .and_then(|v| attr(v, "DefaultDisplayName"))
        .filter(|n| !n.starts_with("ms-resource"))
        .unwrap_or_else(|| identity.clone());
    // Package full name: Name_Version_Arch_ResourceId_PublisherId
    let full = packages.iter().find(|p| p.starts_with(&format!("{identity}_")))?;
    let publisher_id = full.rsplit('_').next()?;
    let pfn = format!("{identity}_{publisher_id}");

    let mut g = DetectedGame::new(Platform::Xbox, pfn.clone(), name.trim());
    g.install_dir = Some(path_str(content));
    let exe = content.join(&exe_name);
    if exe.is_file() {
        g.exe_path = Some(path_str(&exe));
    }
    g.launch_uri = Some(format!("shell:AppsFolder\\{pfn}!{app_id}"));
    g.artwork = visuals.and_then(|v| {
        ["Square480x480Logo", "Square150x150Logo", "StoreLogo"]
            .iter()
            .filter_map(|k| attr(v, k))
            .map(|rel| content.join(rel))
            .find(|p| p.is_file())
            .map(|p| path_str(&p))
    });
    Some(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gaming_root_file() {
        let mut b = b"RGBX".to_vec();
        b.extend_from_slice(&2u32.to_le_bytes());
        for p in ["XboxGames", r"Games\Xbox"] {
            b.extend(p.encode_utf16().flat_map(|u| u.to_le_bytes()));
            b.extend_from_slice(&[0, 0]);
        }
        assert_eq!(parse_gaming_root(&b), vec!["XboxGames".to_string(), r"Games\Xbox".to_string()]);
        assert!(parse_gaming_root(b"nope").is_empty());
        let mut bad = b"RGBX".to_vec();
        bad.extend_from_slice(&1u32.to_le_bytes());
        bad.extend(r"..\x".encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert!(parse_gaming_root(&bad).is_empty());
    }

    #[test]
    fn parses_microsoft_game_config() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("Game.exe"), b"x").unwrap();
        std::fs::write(
            d.path().join("MicrosoftGame.config"),
            r#"<Game configVersion="1"><Identity Name="Microsoft.Forza" Publisher="CN=X" Version="1.0.0.0"/>
               <ExecutableList><Executable Name="Game.exe" Id="Game" /></ExecutableList>
               <ShellVisuals DefaultDisplayName="Forza Horizon" Square150x150Logo="Logo.png"/></Game>"#,
        )
        .unwrap();
        let packages = vec!["Microsoft.Forza_1.0.0.0_x64__8wekyb3d8bbwe".to_string()];
        let g = read_game(d.path(), &packages).unwrap();
        assert_eq!(g.name, "Forza Horizon");
        assert_eq!(g.launch_uri.as_deref(), Some("shell:AppsFolder\\Microsoft.Forza_8wekyb3d8bbwe!Game"));
        assert!(g.exe_path.is_some());
    }
}
