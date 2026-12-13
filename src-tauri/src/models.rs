//! Data types shared between the backend modules and the frontend.
//! Field names are serialized in camelCase to match `src/api/types.ts`.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Steam,
    Epic,
    Gog,
    Ubisoft,
    Ea,
    Rockstar,
    Battlenet,
    Xbox,
    Riot,
    Amazon,
    Roblox,
    Folder,
    Manual,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Steam => "steam",
            Platform::Epic => "epic",
            Platform::Gog => "gog",
            Platform::Ubisoft => "ubisoft",
            Platform::Ea => "ea",
            Platform::Rockstar => "rockstar",
            Platform::Battlenet => "battlenet",
            Platform::Xbox => "xbox",
            Platform::Riot => "riot",
            Platform::Amazon => "amazon",
            Platform::Roblox => "roblox",
            Platform::Folder => "folder",
            Platform::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Platform {
        match s {
            "steam" => Platform::Steam,
            "epic" => Platform::Epic,
            "gog" => Platform::Gog,
            "ubisoft" => Platform::Ubisoft,
            "ea" => Platform::Ea,
            "rockstar" => Platform::Rockstar,
            "battlenet" => Platform::Battlenet,
            "xbox" => Platform::Xbox,
            "riot" => Platform::Riot,
            "amazon" => Platform::Amazon,
            "roblox" => Platform::Roblox,
            "folder" => Platform::Folder,
            _ => Platform::Manual,
        }
    }

    /// Detected games of these platforms are started through the platform's
    /// own program (with arguments) instead of a URI.
    pub fn launches_through_client(self) -> bool {
        matches!(self, Platform::Battlenet | Platform::Riot | Platform::Roblox)
    }
}

/// How a game is started: through its platform (URI / platform client)
/// or by running its executable directly.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    Platform,
    Executable,
}

impl LaunchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LaunchMode::Platform => "platform",
            LaunchMode::Executable => "executable",
        }
    }
    pub fn parse(s: &str) -> LaunchMode {
        if s == "platform" {
            LaunchMode::Platform
        } else {
            LaunchMode::Executable
        }
    }
}

/// Which profile Play uses for a game.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProfilePick {
    /// The game's default profile.
    #[default]
    Default,
    /// The profile used the last time the game was launched from LAMA.
    Last,
    /// Show the launch overview to choose every time.
    Ask,
}

impl ProfilePick {
    pub fn as_str(self) -> &'static str {
        match self {
            ProfilePick::Default => "default",
            ProfilePick::Last => "last",
            ProfilePick::Ask => "ask",
        }
    }
    pub fn parse(s: &str) -> ProfilePick {
        match s {
            "last" => ProfilePick::Last,
            "ask" => ProfilePick::Ask,
            _ => ProfilePick::Default,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: i64,
    pub name: String,
    pub platform: Platform,
    pub platform_id: Option<String>,
    pub install_dir: Option<String>,
    pub exe_path: Option<String>,
    pub launch_args: String,
    pub working_dir: Option<String>,
    pub launch_uri: Option<String>,
    pub launch_mode: LaunchMode,
    /// Changes whenever the artwork changes; `None` when the game has no artwork.
    pub artwork_version: Option<i64>,
    /// The artwork is the program's icon (shown as an icon tile, not a cover).
    pub artwork_is_icon: bool,
    pub custom_artwork: bool,
    pub favorite: bool,
    pub tags: Vec<String>,
    /// Default profile (one of `profile_ids`).
    pub profile_id: Option<i64>,
    /// Every profile set up for this game.
    pub profile_ids: Vec<i64>,
    pub profile_pick: ProfilePick,
    pub last_profile_id: Option<i64>,
    /// Hidden from Home and the library (shown under "Hidden").
    pub hidden: bool,
    pub notes: String,
    pub detected: bool,
    /// The game was not found by the most recent scan of its platform.
    pub missing: bool,
    pub added_at: i64,
    pub last_played_at: Option<i64>,
    pub play_count: i64,
    pub playtime_secs: i64,
    /// Position in the custom order (`None` until games are dragged).
    pub sort_index: Option<i64>,
    /// Playtime the game's store recorded on this PC (0 = none imported).
    pub imported_playtime_secs: i64,
}

/// Fields the user can set when adding or editing a game.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GameInput {
    pub name: String,
    pub platform: Platform,
    pub exe_path: Option<String>,
    pub launch_args: String,
    pub working_dir: Option<String>,
    pub launch_mode: LaunchMode,
    pub tags: Vec<String>,
    /// Default profile.
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub profile_pick: ProfilePick,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Companion {
    pub id: Option<i64>,
    pub name: String,
    pub exe_path: String,
    pub args: String,
    pub working_dir: Option<String>,
    pub enabled: bool,
    pub delay_ms: u32,
    /// Leave this app running even when the profile closes apps on game exit.
    #[serde(default)]
    pub keep_open: bool,
    /// Process name used to detect the app when the configured executable is a
    /// stub launcher (e.g. Discord's Update.exe starts Discord.exe).
    pub detect_name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: i64,
    /// Apps only, or game + apps.
    pub kind: ProfileKind,
    /// Use this profile automatically when one of these matches (see `AutoRule`).
    pub auto_rules: Vec<AutoRule>,
    pub priority: GamePriority,
    /// Wait this long after the apps before starting the game.
    pub game_delay_ms: u32,
    pub name: String,
    pub enabled: bool,
    /// Close the apps this profile started once the game exits. Off by default.
    pub close_apps_on_exit: bool,
    pub companions: Vec<Companion>,
    /// Extra arguments added to the game's own when it starts from its exe.
    pub game_args: String,
    /// Working folder for the game (replaces the game's own setting).
    pub game_working_dir: Option<String>,
    /// Environment variables for the game process.
    pub game_env: Vec<EnvVar>,
    pub notes: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    #[serde(default)]
    pub kind: ProfileKind,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub close_apps_on_exit: bool,
    pub companions: Vec<Companion>,
    #[serde(default)]
    pub game_args: String,
    #[serde(default)]
    pub game_working_dir: Option<String>,
    #[serde(default)]
    pub game_env: Vec<EnvVar>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub auto_rules: Vec<AutoRule>,
    #[serde(default)]
    pub priority: GamePriority,
    #[serde(default)]
    pub game_delay_ms: u32,
    /// Games this profile is set up for. A game can have several profiles.
    pub game_ids: Vec<i64>,
}

/// One finished play session (from pressing Play until the game closed).
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: i64,
    /// None when the game was removed from the library.
    pub game_id: Option<i64>,
    pub game_name: String,
    pub profile_id: Option<i64>,
    pub profile_name: Option<String>,
    /// Milliseconds since 1970 (when the game was detected, or when it was started).
    pub started_at: i64,
    /// None when LAMA could not follow the game (monitoring off or not detected).
    pub ended_at: Option<i64>,
    pub duration_secs: Option<i64>,
    /// Apps LAMA started for this session.
    pub apps: Vec<String>,
    /// "closed" (tracked to the end), "launched" (not monitored) or "notDetected".
    pub outcome: String,
}

/// What a profile is for. Profiles don't have to belong to a game.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ProfileKind {
    /// Start apps (Discord, OBS, ...) without a game.
    Apps,
    /// Start a game with its options, plus any apps (apps are optional).
    /// "game" was a separate game-only type before; it reads as this one.
    #[default]
    #[serde(alias = "game")]
    GameApps,
}

impl ProfileKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProfileKind::Apps => "apps",
            ProfileKind::GameApps => "gameApps",
        }
    }
    pub fn parse(s: &str) -> ProfileKind {
        match s {
            "apps" => ProfileKind::Apps,
            _ => ProfileKind::GameApps,
        }
    }
    pub fn has_game(self) -> bool {
        self != ProfileKind::Apps
    }
}

/// When a profile is picked automatically for a game.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum AutoRule {
    /// While this profile's apps are running (started from the Profiles page).
    #[serde(rename_all = "camelCase")]
    ProfileRunning { profile_id: i64 },
    /// On these days (0 = Monday) between `from` and `to` (minutes after
    /// midnight; `to` < `from` runs past midnight).
    Schedule { days: Vec<u8>, from: u16, to: u16 },
}

/// Windows priority class for the game process.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum GamePriority {
    #[default]
    Normal,
    AboveNormal,
    High,
}

impl GamePriority {
    pub fn as_str(self) -> &'static str {
        match self {
            GamePriority::Normal => "normal",
            GamePriority::AboveNormal => "aboveNormal",
            GamePriority::High => "high",
        }
    }
    pub fn parse(s: &str) -> GamePriority {
        match s {
            "aboveNormal" => GamePriority::AboveNormal,
            "high" => GamePriority::High,
            _ => GamePriority::Normal,
        }
    }
}

/// Local day of week (0 = Monday) and minute of the day.
pub fn local_time() -> (u8, u16) {
    // SAFETY: fills a plain struct.
    let st = unsafe {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        st
    };
    (((st.wDayOfWeek + 6) % 7) as u8, st.wHour * 60 + st.wMinute)
}

impl AutoRule {
    pub fn matches(&self, running_profiles: &[i64], day: u8, minute: u16) -> bool {
        match self {
            AutoRule::ProfileRunning { profile_id } => running_profiles.contains(profile_id),
            AutoRule::Schedule { days, from, to } => {
                if from == to {
                    return days.contains(&day);
                }
                if from < to {
                    days.contains(&day) && minute >= *from && minute < *to
                } else {
                    // Past midnight: the late part belongs to `day`, the early part to the day before.
                    (days.contains(&day) && minute >= *from) || (days.contains(&((day + 6) % 7)) && minute < *to)
                }
            }
        }
    }
}

/// One condition of a smart collection. `not` inverts it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Rule {
    Platform { platform: Platform, #[serde(default)] not: bool },
    Tag { tag: String, #[serde(default)] not: bool },
    Favorite { #[serde(default)] not: bool },
    /// Played in the last `days` days.
    PlayedWithin { days: u32, #[serde(default)] not: bool },
    NeverPlayed { #[serde(default)] not: bool },
    /// At least `hours` of play time.
    PlaytimeAtLeast { hours: u32, #[serde(default)] not: bool },
    /// Set up with this profile (`None` = any profile).
    HasProfile { profile_id: Option<i64>, #[serde(default)] not: bool },
    Missing { #[serde(default)] not: bool },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SmartRules {
    /// true: every rule must match; false: any rule.
    pub match_all: bool,
    pub rules: Vec<Rule>,
}

/// A collection of games. Collections can contain other collections (as
/// folders). Smart collections have `rules` and no hand-picked games.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    pub rules: Option<SmartRules>,
    pub game_ids: Vec<i64>,
    pub created_at: i64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanError {
    pub platform: String,
    pub message: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub added: usize,
    pub updated: usize,
    pub missing: usize,
    pub found: usize,
    pub errors: Vec<ScanError>,
    pub duration_ms: u64,
}

/// A suggestion for a companion app built from an executable path.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppCandidate {
    pub name: String,
    pub exe_path: String,
    pub args: String,
    pub detect_name: Option<String>,
    /// Folder the app must start in (presets such as OBS need this).
    pub working_dir: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub file_name: String,
    pub created_at: i64,
    pub size_bytes: u64,
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod auto_rule_tests {
    use super::{AutoRule, ProfileKind};

    #[test]
    fn old_game_only_kind_reads_as_game_apps() {
        let k: ProfileKind = serde_json::from_str("\"game\"").unwrap();
        assert_eq!(k, ProfileKind::GameApps);
        assert_eq!(ProfileKind::parse("game"), ProfileKind::GameApps);
        assert_eq!(ProfileKind::parse("apps"), ProfileKind::Apps);
    }

    #[test]
    fn rules_match_time_and_running_profiles() {
        let r = AutoRule::ProfileRunning { profile_id: 4 };
        assert!(r.matches(&[1, 4], 0, 0));
        assert!(!r.matches(&[1], 0, 0));
        // Weekdays 18:00-23:00.
        let evening = AutoRule::Schedule { days: vec![0, 1, 2, 3, 4], from: 18 * 60, to: 23 * 60 };
        assert!(evening.matches(&[], 2, 19 * 60));
        assert!(!evening.matches(&[], 2, 23 * 60));
        assert!(!evening.matches(&[], 5, 19 * 60), "Saturday");
        // Friday 22:00 - 02:00 runs into Saturday morning.
        let late = AutoRule::Schedule { days: vec![4], from: 22 * 60, to: 2 * 60 };
        assert!(late.matches(&[], 4, 23 * 60));
        assert!(late.matches(&[], 5, 60), "after midnight belongs to Friday");
        assert!(!late.matches(&[], 4, 60), "Friday 01:00 is Thursday night");
        // Same start and end: the whole day.
        assert!(AutoRule::Schedule { days: vec![6], from: 0, to: 0 }.matches(&[], 6, 700));
    }
}
