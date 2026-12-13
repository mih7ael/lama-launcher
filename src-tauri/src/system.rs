//! Windows integration helpers: autostart, companion app discovery and
//! opening folders in Explorer.

use crate::detection::exe_pick::is_probably_not_game;
use crate::error::{AppError, AppResult};
use crate::launch::process;
use crate::models::AppCandidate;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "LAMA LAUNCHER";
pub const AUTOSTART_ARG: &str = "--autostart";

fn autostart_command() -> AppResult<String> {
    let exe = std::env::current_exe()?;
    Ok(format!("\"{}\" {AUTOSTART_ARG}", exe.to_string_lossy()))
}

/// Register or unregister LAMA in the current user's Run key (no admin needed).
pub fn set_autostart(enabled: bool) -> AppResult<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_KEY)
        .map_err(|e| AppError::new(tr!("Could not change the Windows startup setting: {e}", e = e)))?;
    if enabled {
        key.set_value(RUN_VALUE, &autostart_command()?)
            .map_err(|e| AppError::new(tr!("Could not enable start with Windows: {e}", e = e)))?;
    } else {
        match key.delete_value(RUN_VALUE) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(AppError::new(tr!("Could not disable start with Windows: {e}", e = e))),
        }
    }
    Ok(())
}

/// True when the Run entry exists and points at this executable.
pub fn autostart_matches() -> Option<bool> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE).ok()?;
    let current: Option<String> = key.get_value(RUN_VALUE).ok();
    let expected = autostart_command().ok()?;
    Some(current.map(|c| c.eq_ignore_ascii_case(&expected)).unwrap_or(false))
}

/// Keep the registry in sync with the setting (also repairs the path after
/// the app was moved or reinstalled to another folder).
pub fn sync_autostart(enabled: bool) {
    let registered = autostart_matches().unwrap_or(false);
    if enabled != registered {
        let _ = set_autostart(enabled);
    }
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// The "File description" from an executable's version resource.
pub fn file_description(path: &Path) -> Option<String> {
    let w = wide(path.as_os_str());
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 {
            return None;
        }
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let mut keys = Vec::new();
        let translation = wide(std::ffi::OsStr::new("\\VarFileInfo\\Translation"));
        if VerQueryValueW(buf.as_ptr() as *const c_void, translation.as_ptr(), &mut ptr, &mut len) != 0 && len >= 4 {
            let pair = ptr as *const u16;
            keys.push(format!("{:04x}{:04x}", *pair, *pair.add(1)));
        }
        keys.push("040904b0".into());
        keys.push("040904e4".into());
        for k in keys {
            let q = wide(std::ffi::OsStr::new(&format!("\\StringFileInfo\\{k}\\FileDescription")));
            if VerQueryValueW(buf.as_ptr() as *const c_void, q.as_ptr(), &mut ptr, &mut len) != 0 && len > 1 {
                let slice = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn pretty_name(path: &Path) -> String {
    if let Some(d) = file_description(path).filter(|d| d.len() <= 48) {
        return d;
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => stem,
    }
}

/// Build a companion suggestion from an executable path. Apps installed with
/// Squirrel (Discord, Slack, ...) live in versioned `app-x.y.z` folders that
/// change on every update, so the stable `Update.exe --processStart` launcher
/// is used instead, with the real process name for detection.
pub fn app_candidate(path: &Path) -> AppCandidate {
    let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if let (Some(parent), Some(root)) = (path.parent(), path.parent().and_then(Path::parent)) {
        let versioned = parent
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase().starts_with("app-"))
            .unwrap_or(false);
        let updater = root.join("Update.exe");
        if versioned && updater.is_file() {
            return AppCandidate {
                name: pretty_name(path),
                exe_path: updater.to_string_lossy().to_string(),
                args: format!("--processStart {}", process::quote_arg(&file_name)),
                detect_name: Some(file_name),
                working_dir: None,
            };
        }
    }
    AppCandidate { name: pretty_name(path), exe_path: path.to_string_lossy().to_string(), args: String::new(), detect_name: None, working_dir: None }
}

/// Distinct user applications that are running right now, for the
/// "add from running apps" picker. System components are filtered out.
pub fn running_apps() -> Vec<AppCandidate> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let own = std::env::current_exe().ok();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut out: Vec<AppCandidate> = Vec::new();
    for p in process::list() {
        if p.pid <= 4 || is_probably_not_game(p.name.trim_end_matches(".exe")) {
            continue;
        }
        let Some(path) = process::image_path(p.pid) else { continue };
        if process::is_inside(&path, Path::new(&windows))
            || process::is_inside(&path, Path::new("C:\\Program Files\\WindowsApps"))
            || own.as_deref().map(|o| process::same_path(o, &path)).unwrap_or(false)
            || seen.iter().any(|s| process::same_path(s, &path))
        {
            continue;
        }
        seen.push(path.clone());
        let c = app_candidate(&path);
        if !out.iter().any(|x| x.exe_path.eq_ignore_ascii_case(&c.exe_path) && x.args == c.args) {
            out.push(c);
        }
    }
    out.sort_by_key(|c| c.name.to_lowercase());
    out
}

/// Open a folder in Explorer. Only existing directories are accepted.
pub fn open_folder(dir: &Path) -> AppResult<()> {
    if !dir.is_dir() {
        return Err(AppError::new(tr!("That folder no longer exists.")));
    }
    std::process::Command::new("explorer.exe")
        .arg(dir)
        .spawn()
        .map_err(|e| AppError::new(tr!("Could not open the folder: {e}", e = e)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squirrel_apps_use_update_exe() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("app-1.0.9031")).unwrap();
        std::fs::write(d.path().join("Update.exe"), b"x").unwrap();
        std::fs::write(d.path().join("app-1.0.9031/Discord.exe"), b"x").unwrap();
        let c = app_candidate(&d.path().join("app-1.0.9031/Discord.exe"));
        assert!(c.exe_path.ends_with("Update.exe"));
        assert_eq!(c.args, "--processStart Discord.exe");
        assert_eq!(c.detect_name.as_deref(), Some("Discord.exe"));
    }

    #[test]
    fn reads_file_description_of_system_program() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let d = file_description(Path::new(&format!("{root}\\System32\\notepad.exe")));
        assert!(d.is_some());
    }

    #[test]
    fn running_apps_does_not_panic() {
        let apps = running_apps();
        assert!(apps.iter().all(|a| !a.exe_path.is_empty()));
    }
}

/// Tell Windows which app this process is, for taskbar grouping and icon.
pub fn set_app_id(id: &str) {
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}
