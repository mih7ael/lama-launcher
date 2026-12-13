//! System-wide shortcut for the quick menu (Win32 `RegisterHotKey`).
//!
//! One thread owns the registration and sleeps in `GetMessageW`; it only
//! wakes up when the shortcut is pressed or changed (no polling).

use serde::Serialize;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub mods: u32,
    pub vk: u32,
}

const MOD_ALT: u32 = 0x1;
const MOD_CONTROL: u32 = 0x2;
const MOD_SHIFT: u32 = 0x4;
const MOD_WIN: u32 = 0x8;

/// Parse "Ctrl+Shift+Space". At least one of Ctrl/Alt/Win is required so a
/// plain key (or Shift+key) is never taken from other programs.
pub fn parse(text: &str) -> Result<Shortcut, String> {
    let mut mods = 0;
    let mut vk = None;
    for part in text.split('+').map(str::trim) {
        let p = part.to_ascii_lowercase();
        match p.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" | "meta" => mods |= MOD_WIN,
            _ => {
                if vk.is_some() {
                    return Err(tr!("Use one key with Ctrl, Alt, Shift or Win."));
                }
                vk = Some(key_code(&p).ok_or_else(|| format!("\"{part}\" can't be used in a shortcut."))?);
            }
        }
    }
    let vk = vk.ok_or_else(|| tr!("Add a key, for example Ctrl+Space."))?;
    if mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) == 0 {
        return Err(tr!("The shortcut needs Ctrl, Alt or Win."));
    }
    Ok(Shortcut { mods, vk })
}

fn key_code(k: &str) -> Option<u32> {
    let b = k.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_alphabetic() || b[0].is_ascii_digit()) {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x70 + n - 1);
    }
    Some(match k {
        "space" => 0x20,
        "enter" => 0x0D,
        "tab" => 0x09,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "`" | "backquote" => 0xC0,
        _ => return None,
    })
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyStatus {
    pub active: bool,
    pub shortcut: Option<String>,
    /// Why the shortcut is not active (e.g. used by another program).
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Hotkey {
    thread_id: Mutex<Option<u32>>,
    /// Requested change, picked up by the hotkey thread.
    pending: Mutex<Option<(Option<(Shortcut, String)>, mpsc::Sender<HotkeyStatus>)>>,
    status: Mutex<HotkeyStatus>,
}

const WM_APPLY: u32 = 0x8000 + 1; // WM_APP + 1
const HOTKEY_ID: i32 = 1;

impl Hotkey {
    pub fn status(&self) -> HotkeyStatus {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Start the hotkey thread. `on_press` runs on that thread.
    pub fn start(&'static self, on_press: impl Fn() + Send + 'static) {
        let (ready_tx, ready_rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("hotkey".into()).spawn(move || {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY};
            // SAFETY: plain Win32 calls on this thread's own message queue.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE); // creates the queue
                *self.thread_id.lock().unwrap_or_else(|e| e.into_inner()) = Some(windows_sys::Win32::System::Threading::GetCurrentThreadId());
                let _ = ready_tx.send(());
                let mut registered = false;
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    if msg.message == WM_HOTKEY && msg.wParam as i32 == HOTKEY_ID {
                        on_press();
                    } else if msg.message == WM_APPLY {
                        let Some((want, reply)) = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take() else { continue };
                        if registered {
                            UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                            registered = false;
                        }
                        let status = match want {
                            None => HotkeyStatus::default(),
                            Some((s, text)) => {
                                registered = RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, s.mods | MOD_NOREPEAT, s.vk) != 0;
                                HotkeyStatus {
                                    active: registered,
                                    error: (!registered).then(|| format!("{text} is already used by another program. Choose a different shortcut.")),
                                    shortcut: Some(text),
                                }
                            }
                        };
                        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status.clone();
                        let _ = reply.send(status);
                    }
                }
            }
        });
        if spawned.is_ok() {
            let _ = ready_rx.recv_timeout(Duration::from_secs(2));
        }
    }

    /// Register `shortcut` (or nothing when `None`). Returns the new status.
    pub fn apply(&self, shortcut: Option<&str>) -> HotkeyStatus {
        let want = match shortcut.map(|t| (parse(t), t)) {
            None => None,
            Some((Ok(s), t)) => Some((s, normalize(t))),
            Some((Err(e), t)) => {
                let st = HotkeyStatus { active: false, shortcut: Some(t.to_string()), error: Some(e) };
                // Drop any previous registration.
                let _ = self.apply(None);
                *self.status.lock().unwrap_or_else(|e| e.into_inner()) = st.clone();
                return st;
            }
        };
        let Some(tid) = *self.thread_id.lock().unwrap_or_else(|e| e.into_inner()) else {
            return HotkeyStatus { active: false, shortcut: None, error: Some(tr!("The shortcut could not be set up.")) };
        };
        let (tx, rx) = mpsc::channel();
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some((want, tx));
        // SAFETY: posting to our own thread's queue.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(tid, WM_APPLY, 0, 0) };
        rx.recv_timeout(Duration::from_secs(2))
            .unwrap_or(HotkeyStatus { active: false, shortcut: None, error: Some(tr!("The shortcut could not be set up.")) })
    }
}

/// "ctrl + space" -> "Ctrl+Space".
pub fn normalize(text: &str) -> String {
    text.split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let l = p.to_ascii_lowercase();
            match l.as_str() {
                "control" | "ctrl" => "Ctrl".to_string(),
                "windows" | "meta" | "win" => "Win".to_string(),
                "pageup" => "PageUp".into(),
                "pagedown" => "PageDown".into(),
                _ => {
                    let mut c = l.chars();
                    c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shortcuts() {
        assert_eq!(parse("Ctrl+Space"), Ok(Shortcut { mods: MOD_CONTROL, vk: 0x20 }));
        assert_eq!(parse("ctrl + shift + l"), Ok(Shortcut { mods: MOD_CONTROL | MOD_SHIFT, vk: 'L' as u32 }));
        assert_eq!(parse("Alt+F1").unwrap().vk, 0x70);
        assert!(parse("Space").is_err());
        assert!(parse("Shift+A").is_err());
        assert!(parse("Ctrl").is_err());
        assert!(parse("Ctrl+A+B").is_err());
        assert!(parse("Ctrl+Esc").is_err());
        assert_eq!(normalize("ctrl + shift + space"), "Ctrl+Shift+Space");
    }

    #[test]
    fn registers_and_reports_conflicts() {
        static HK: std::sync::OnceLock<Hotkey> = std::sync::OnceLock::new();
        let hk = HK.get_or_init(Hotkey::default);
        hk.start(|| {});
        // An unusual combination that should be free on any machine.
        let st = hk.apply(Some("Ctrl+Alt+Shift+F23"));
        assert!(st.active, "{st:?}");
        static OTHER: std::sync::OnceLock<Hotkey> = std::sync::OnceLock::new();
        let other = OTHER.get_or_init(Hotkey::default);
        other.start(|| {});
        let taken = other.apply(Some("Ctrl+Alt+Shift+F23"));
        assert!(!taken.active && taken.error.is_some(), "the same shortcut can't be registered twice");
        assert!(!hk.apply(None).active);
        assert!(other.apply(Some("Ctrl+Alt+Shift+F23")).active, "free again after unregistering");
        other.apply(None);
        assert!(hk.apply(Some("Shift+A")).error.is_some());
    }
}
