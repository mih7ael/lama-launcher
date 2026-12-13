//! Read-only helpers for the Windows registry.

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};
use winreg::{RegKey, HKEY};

pub const HKLM: HKEY = HKEY_LOCAL_MACHINE;
pub const HKCU: HKEY = HKEY_CURRENT_USER;

/// Open a key, trying both the 64-bit and 32-bit registry views.
pub fn open(root: HKEY, path: &str) -> Option<RegKey> {
    let r = RegKey::predef(root);
    r.open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
        .or_else(|_| r.open_subkey_with_flags(path, KEY_READ | KEY_WOW64_32KEY))
        .ok()
}

pub fn string(key: &RegKey, name: &str) -> Option<String> {
    key.get_value::<String, _>(name).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn read_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    open(root, path).and_then(|k| string(&k, name))
}

/// Names of all subkeys of a key.
pub fn subkeys(key: &RegKey) -> Vec<String> {
    key.enum_keys().flatten().collect()
}

#[derive(Debug, Clone)]
pub struct UninstallEntry {
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub install_location: Option<String>,
    pub uninstall_string: String,
}

/// All entries from "Apps & features" (machine 64/32-bit and current user).
pub fn uninstall_entries() -> Vec<UninstallEntry> {
    const PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut out: Vec<UninstallEntry> = Vec::new();
    let views = [
        (HKLM, KEY_READ | KEY_WOW64_64KEY),
        (HKLM, KEY_READ | KEY_WOW64_32KEY),
        (HKCU, KEY_READ),
    ];
    for (root, flags) in views {
        let Ok(base) = RegKey::predef(root).open_subkey_with_flags(PATH, flags) else { continue };
        for name in subkeys(&base) {
            let Ok(k) = base.open_subkey_with_flags(&name, flags) else { continue };
            let Some(display) = string(&k, "DisplayName") else { continue };
            if out.iter().any(|e| e.key == name && e.name == display) {
                continue;
            }
            out.push(UninstallEntry {
                key: name,
                name: display,
                publisher: string(&k, "Publisher").unwrap_or_default(),
                install_location: string(&k, "InstallLocation").map(|s| s.trim_matches('"').to_string()),
                uninstall_string: string(&k, "UninstallString").unwrap_or_default(),
            });
        }
    }
    out
}
