//! Switch the Windows power plan while a game runs.
//!
//! Off unless the user picks a plan. When the first game starts, the current
//! plan is remembered (in memory and in a small file, so a crash cannot leave
//! the PC on the gaming plan) and the chosen one is turned on. When the last
//! game exits, the remembered plan comes back, unless the user changed the
//! plan by hand in the meantime. No admin rights are needed.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
use windows_sys::Win32::System::Power::{
    PowerEnumerate, PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme, ACCESS_SCHEME,
};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlan {
    pub id: String,
    pub name: String,
    pub active: bool,
}

/// (plan to restore, plan LAMA turned on)
static SWITCHED: Mutex<Option<(GUID, GUID)>> = Mutex::new(None);
const RESTORE_FILE: &str = "power-restore.txt";

fn guid_str(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

pub fn parse_guid(s: &str) -> Option<GUID> {
    let h: String = s.trim().trim_matches(|c| c == '{' || c == '}').chars().filter(|c| *c != '-').collect();
    if h.len() != 32 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = |a: usize, b: usize| u64::from_str_radix(&h[a..b], 16).ok();
    let mut d4 = [0u8; 8];
    for (i, b) in d4.iter_mut().enumerate() {
        *b = n(16 + i * 2, 18 + i * 2)? as u8;
    }
    Some(GUID { data1: n(0, 8)? as u32, data2: n(8, 12)? as u16, data3: n(12, 16)? as u16, data4: d4 })
}

fn same(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn active() -> Option<GUID> {
    unsafe {
        let mut p: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut p) != ERROR_SUCCESS || p.is_null() {
            return None;
        }
        let g = *p;
        LocalFree(p as _);
        Some(g)
    }
}

fn set_active(g: &GUID) -> bool {
    unsafe { PowerSetActiveScheme(std::ptr::null_mut(), g) == ERROR_SUCCESS }
}

fn friendly_name(g: &GUID) -> String {
    unsafe {
        let mut size: u32 = 0;
        PowerReadFriendlyName(std::ptr::null_mut(), g, std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), &mut size);
        if size < 2 || size > 4096 {
            return String::new();
        }
        let mut buf = vec![0u16; size as usize / 2];
        if PowerReadFriendlyName(std::ptr::null_mut(), g, std::ptr::null(), std::ptr::null(), buf.as_mut_ptr() as *mut u8, &mut size) != ERROR_SUCCESS {
            return String::new();
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
}

/// The power plans on this PC, as shown in Windows' power options.
pub fn list() -> Vec<PowerPlan> {
    let current = active();
    let mut out = Vec::new();
    for index in 0..64u32 {
        let mut g: GUID = unsafe { std::mem::zeroed() };
        let mut size = std::mem::size_of::<GUID>() as u32;
        let r = unsafe {
            PowerEnumerate(std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), ACCESS_SCHEME, index, &mut g as *mut GUID as *mut u8, &mut size)
        };
        if r != ERROR_SUCCESS {
            break;
        }
        let name = friendly_name(&g);
        out.push(PowerPlan {
            id: guid_str(&g),
            name: if name.is_empty() { guid_str(&g) } else { name },
            active: current.as_ref().map(|c| same(c, &g)).unwrap_or(false),
        });
    }
    out
}

fn restore_file(data_dir: &Path) -> PathBuf {
    data_dir.join(RESTORE_FILE)
}

/// A game started: turn on the chosen plan (`None` = leave it alone).
pub fn game_started(data_dir: &Path, chosen: Option<&str>) {
    let Some(target) = chosen.and_then(parse_guid) else { return };
    let mut s = SWITCHED.lock().unwrap_or_else(|e| e.into_inner());
    if s.is_some() {
        return; // Already switched for another running game.
    }
    let Some(before) = active() else { return };
    if same(&before, &target) {
        return; // Already on that plan: nothing to restore later.
    }
    // Write the restore note first, so a crash right after cannot lose it.
    let _ = std::fs::write(restore_file(data_dir), format!("{}\n{}", guid_str(&before), guid_str(&target)));
    if set_active(&target) {
        *s = Some((before, target));
    } else {
        let _ = std::fs::remove_file(restore_file(data_dir));
    }
}

fn restore(data_dir: &Path, before: &GUID, ours: &GUID) {
    // If the user picked another plan while playing, keep their choice.
    if active().map(|a| same(&a, ours)).unwrap_or(false) {
        set_active(before);
    }
    let _ = std::fs::remove_file(restore_file(data_dir));
}

/// The last running game exited: go back to the plan from before.
pub fn games_ended(data_dir: &Path) {
    if let Some((before, ours)) = SWITCHED.lock().unwrap_or_else(|e| e.into_inner()).take() {
        restore(data_dir, &before, &ours);
    }
}

/// At startup: LAMA closed while a game ran on the gaming plan (crash, shut
/// down). Put the earlier plan back.
pub fn recover(data_dir: &Path) {
    let Ok(text) = std::fs::read_to_string(restore_file(data_dir)) else { return };
    let mut lines = text.lines();
    match (lines.next().and_then(parse_guid), lines.next().and_then(parse_guid)) {
        (Some(before), Some(ours)) => restore(data_dir, &before, &ours),
        _ => {
            let _ = std::fs::remove_file(restore_file(data_dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_round_trip() {
        let s = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
        let g = parse_guid(s).unwrap();
        assert_eq!(guid_str(&g), s);
        assert_eq!(guid_str(&parse_guid("{8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C}").unwrap()), s);
        assert!(parse_guid("nope").is_none());
        assert!(parse_guid("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635").is_none());
    }

    #[test]
    fn lists_plans_with_one_active() {
        let plans = list();
        assert!(!plans.is_empty());
        assert_eq!(plans.iter().filter(|p| p.active).count(), 1);
    }
}
