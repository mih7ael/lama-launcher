//! User settings: defaults, validation and tolerant loading.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LibraryView {
    Grid,
    List,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CardSize {
    Small,
    Medium,
    Large,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DetectionSources {
    pub steam: bool,
    pub epic: bool,
    pub gog: bool,
    pub ubisoft: bool,
    pub ea: bool,
    pub rockstar: bool,
    pub battlenet: bool,
    pub xbox: bool,
    pub riot: bool,
    pub amazon: bool,
    pub roblox: bool,
}

impl Default for DetectionSources {
    fn default() -> Self {
        DetectionSources {
            steam: true,
            epic: true,
            gog: true,
            ubisoft: true,
            ea: true,
            rockstar: true,
            battlenet: true,
            xbox: true,
            riot: true,
            amazon: true,
            roblox: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    // General
    pub start_with_windows: bool,
    /// When started with Windows, stay in the tray.
    pub start_minimized: bool,
    /// The close button hides LAMA to the tray instead of quitting.
    pub close_to_tray: bool,
    /// Close the store app (Epic, Steam, ...) a launch opened. Off by default.
    pub close_store: crate::launch::stores::CloseStore,
    // Appearance
    pub library_view: LibraryView,
    pub card_size: CardSize,
    pub show_artwork: bool,
    pub sidebar_collapsed: bool,
    // Detection
    pub sources: DetectionSources,
    pub scan_folders: Vec<String>,
    pub scan_on_startup: bool,
    /// Download missing cover art from Steam, Epic and GOG.
    pub download_artwork: bool,
    /// Read playtime Steam and GOG Galaxy keep on this PC during scans.
    pub import_playtime: bool,
    // Launching
    pub game_start_timeout_secs: u32,
    /// System-wide shortcut that opens the quick menu.
    pub quick_launcher: bool,
    pub quick_launcher_shortcut: String,
    /// Navigate LAMA with an Xbox-compatible controller. Off by default; the
    /// controller is only read while this is on and LAMA is in front.
    pub controller_mode: bool,
    /// Power plan (Windows GUID) turned on while a game runs; `None` leaves
    /// the user's plan alone.
    pub gaming_power_plan: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            start_with_windows: false,
            start_minimized: false,
            close_to_tray: true,
            close_store: crate::launch::stores::CloseStore::Off,
            library_view: LibraryView::Grid,
            card_size: CardSize::Medium,
            show_artwork: true,
            sidebar_collapsed: false,
            sources: DetectionSources::default(),
            scan_folders: Vec::new(),
            scan_on_startup: true,
            download_artwork: true,
            import_playtime: true,
            game_start_timeout_secs: 180,
            quick_launcher: true,
            quick_launcher_shortcut: "Ctrl+Space".into(),
            controller_mode: false,
            gaming_power_plan: None,
        }
    }
}

impl Settings {
    /// Clamp and normalize values so a hand-edited or imported file can
    /// never put the app into an invalid state.
    pub fn validated(mut self) -> Settings {
        self.game_start_timeout_secs = self.game_start_timeout_secs.clamp(15, 900);
        self.gaming_power_plan =
            self.gaming_power_plan.take().filter(|g| crate::power::parse_guid(g).is_some()).map(|g| g.trim().to_lowercase());
        let sc = crate::hotkey::normalize(&self.quick_launcher_shortcut);
        self.quick_launcher_shortcut = if sc.is_empty() || sc.len() > 40 { "Ctrl+Space".into() } else { sc };
        let mut folders: Vec<String> = Vec::new();
        for f in self.scan_folders.drain(..) {
            let f = f.trim().to_string();
            if f.is_empty() || f.len() > 1024 {
                continue;
            }
            if !folders.iter().any(|x| x.eq_ignore_ascii_case(&f)) {
                folders.push(f);
            }
        }
        folders.truncate(32);
        self.scan_folders = folders;
        self
    }

    /// Load settings from stored JSON. Unknown or invalid individual fields
    /// fall back to their defaults instead of discarding the whole file.
    pub fn from_json_tolerant(raw: &str) -> (Settings, bool) {
        let parsed: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(_) => return (Settings::default(), true),
        };
        if let Ok(s) = serde_json::from_value::<Settings>(parsed.clone()) {
            return (s.validated(), false);
        }
        // Merge field by field, keeping only fields that deserialize.
        let mut base = serde_json::to_value(Settings::default()).expect("default settings serialize");
        let mut had_errors = false;
        if let (Some(obj), Some(base_obj)) = (parsed.as_object(), base.as_object_mut()) {
            for (k, v) in obj {
                if !base_obj.contains_key(k) {
                    continue;
                }
                let previous = base_obj.insert(k.clone(), v.clone());
                if serde_json::from_value::<Settings>(Value::Object(base_obj.clone())).is_err() {
                    had_errors = true;
                    if let Some(p) = previous {
                        base_obj.insert(k.clone(), p);
                    }
                }
            }
        } else {
            had_errors = true;
        }
        let s = serde_json::from_value::<Settings>(base).unwrap_or_default();
        (s.validated(), had_errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let (back, errors) = Settings::from_json_tolerant(&json);
        assert!(!errors);
        assert_eq!(back, s);
    }

    #[test]
    fn invalid_fields_fall_back_individually() {
        let raw = r##"{"libraryView":"tiles","cardSize":"large","gameStartTimeoutSecs":99999}"##;
        let (s, errors) = Settings::from_json_tolerant(raw);
        assert!(errors);
        assert_eq!(s.library_view, LibraryView::Grid);
        assert_eq!(s.card_size, CardSize::Large);
        assert_eq!(s.game_start_timeout_secs, 900);
    }

    #[test]
    fn garbage_gives_defaults() {
        let (s, errors) = Settings::from_json_tolerant("{not json");
        assert!(errors);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn duplicate_folders_are_fixed() {
        let mut s = Settings::default();
        s.scan_folders = vec!["D:\\Games".into(), "d:\\games".into(), "  ".into()];
        let v = s.validated();
        assert_eq!(v.scan_folders, vec!["D:\\Games".to_string()]);
    }
}
