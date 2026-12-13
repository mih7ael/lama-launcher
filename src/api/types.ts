// Mirrors the serialized Rust types in src-tauri/src (models.rs, settings.rs, launch/mod.rs).

export type Platform =
  | "steam" | "epic" | "gog" | "ubisoft" | "ea" | "rockstar" | "battlenet" | "xbox" | "riot" | "amazon" | "roblox" | "folder" | "manual";

export type LaunchMode = "platform" | "executable";

/** Which profile Play uses: the default, the last one used, or ask every time. */
export type ProfilePick = "default" | "last" | "ask";

export interface EnvVar {
  key: string;
  value: string;
}

export interface Game {
  id: number;
  name: string;
  platform: Platform;
  platformId: string | null;
  installDir: string | null;
  exePath: string | null;
  launchArgs: string;
  workingDir: string | null;
  launchUri: string | null;
  launchMode: LaunchMode;
  artworkVersion: number | null;
  /** The artwork is the program's icon, not a cover image. */
  artworkIsIcon: boolean;
  customArtwork: boolean;
  favorite: boolean;
  tags: string[];
  /** Default profile (one of `profileIds`). */
  profileId: number | null;
  profileIds: number[];
  profilePick: ProfilePick;
  lastProfileId: number | null;
  /** Hidden from Home and the library (shown under "Hidden"). */
  hidden: boolean;
  notes: string;
  detected: boolean;
  missing: boolean;
  addedAt: number;
  lastPlayedAt: number | null;
  playCount: number;
  playtimeSecs: number;
  /** Position in the custom order (null until games are dragged). */
  sortIndex: number | null;
  /** Playtime the game's store recorded on this PC (0 = none imported). */
  importedPlaytimeSecs: number;
}

export interface GameInput {
  name: string;
  platform: Platform;
  exePath: string | null;
  launchArgs: string;
  workingDir: string | null;
  launchMode: LaunchMode;
  tags: string[];
  profileId: number | null;
  profilePick: ProfilePick;
}

export interface Companion {
  id: number | null;
  name: string;
  exePath: string;
  args: string;
  workingDir: string | null;
  enabled: boolean;
  delayMs: number;
  /** Stay open even when the profile closes apps on game exit. */
  keepOpen: boolean;
  detectName: string | null;
}

export interface Profile {
  id: number;
  name: string;
  enabled: boolean;
  closeAppsOnExit: boolean;
  companions: Companion[];
  /** Added to the game's own arguments when it starts from its executable. */
  gameArgs: string;
  gameWorkingDir: string | null;
  gameEnv: EnvVar[];
  notes: string;
  createdAt: number;
  updatedAt: number;
  kind: ProfileKind;
  autoRules: AutoRule[];
  priority: GamePriority;
  /** Wait after the apps before starting the game. */
  gameDelayMs: number;
}

export interface ProfileInput {
  name: string;
  enabled: boolean;
  closeAppsOnExit: boolean;
  companions: Companion[];
  gameArgs: string;
  gameWorkingDir: string | null;
  gameEnv: EnvVar[];
  notes: string;
  /** Games this profile is set up for (a game can have several profiles). */
  gameIds: number[];
  kind: ProfileKind;
  autoRules: AutoRule[];
  priority: GamePriority;
  gameDelayMs: number;
}

export type LibraryView = "grid" | "list";
export type CardSize = "small" | "medium" | "large";


export interface DetectionSources {
  steam: boolean;
  epic: boolean;
  gog: boolean;
  ubisoft: boolean;
  ea: boolean;
  rockstar: boolean;
  battlenet: boolean;
  xbox: boolean;
  riot: boolean;
  amazon: boolean;
  roblox: boolean;
}

export interface Settings {
  startWithWindows: boolean;
  startMinimized: boolean;
  /** The close button hides LAMA to the tray instead of quitting. */
  closeToTray: boolean;
  /** Close the store app (Epic, Steam, ...) a launch opened. */
  closeStore: CloseStore;
  libraryView: LibraryView;
  cardSize: CardSize;
  showArtwork: boolean;
  sidebarCollapsed: boolean;
  sources: DetectionSources;
  scanFolders: string[];
  scanOnStartup: boolean;
  downloadArtwork: boolean;
  importPlaytime: boolean;
  gameStartTimeoutSecs: number;
  quickLauncher: boolean;
  quickLauncherShortcut: string;
  /** Navigate with an Xbox-compatible controller (off by default). */
  controllerMode: boolean;
  /** Power plan id turned on while playing; null = leave it alone. */
  gamingPowerPlan: string | null;
}

export type LaunchState =
  | "launching" | "waitingForGame" | "running" | "launched" | "notDetected" | "closed" | "failed";

export type StepResult = "pending" | "starting" | "started" | "alreadyRunning" | "failed";

export interface LaunchStep {
  name: string;
  isGame: boolean;
  result: StepResult;
  message: string | null;
  /** What the user can do about a failure. */
  hint: string | null;
  /** Technical detail for troubleshooting. */
  detail: string | null;
}

export interface LaunchStatus {
  gameId: number;
  gameName: string;
  state: LaunchState;
  message: string | null;
  hint: string | null;
  steps: LaunchStep[];
  profileId: number | null;
  profileName: string | null;
  startedAt: number;
  runningSince: number | null;
  finishedAt: number | null;
  /** What happened to the store app (closed after the game started, ...). */
  storeNote: string | null;
}

export interface Check {
  level: "error" | "warning" | "info";
  text: string;
  hint: string | null;
}

export interface AppPreview {
  id: number | null;
  name: string;
  enabled: boolean;
  delayMs: number;
  state: "ready" | "running" | "problem";
  message: string | null;
}

/** What a launch would do (the launch overview). */
export interface LaunchPreview {
  gameId: number;
  profileId: number | null;
  ask: boolean;
  closeAppsOnExit: boolean;
  apps: AppPreview[];
  checks: Check[];
  /** Why the profile was picked automatically (a profile rule matched). */
  autoReason: string | null;
  /** The game is already running (also when LAMA didn't start it). */
  alreadyRunning: boolean;
}

export type Requester = { kind: "game"; id: number } | { kind: "profile"; id: number };

/** An app LAMA is coordinating, and who asked for it. */
export interface TrackedApp {
  name: string;
  startedByLama: boolean;
  running: boolean;
  requestedBy: Requester[];
}

/** One condition of a smart collection; `not` inverts it. */
export type Rule =
  | { kind: "platform"; platform: Platform; not: boolean }
  | { kind: "tag"; tag: string; not: boolean }
  | { kind: "favorite"; not: boolean }
  | { kind: "playedWithin"; days: number; not: boolean }
  | { kind: "neverPlayed"; not: boolean }
  | { kind: "playtimeAtLeast"; hours: number; not: boolean }
  | { kind: "hasProfile"; profileId: number | null; not: boolean }
  | { kind: "missing"; not: boolean };

export interface SmartRules {
  matchAll: boolean;
  rules: Rule[];
}

/** A collection of games; can contain other collections. Smart ones have rules. */
export interface Collection {
  id: number;
  name: string;
  parentId: number | null;
  rules: SmartRules | null;
  gameIds: number[];
  createdAt: number;
}

export interface FolderSize {
  bytes: number;
  files: number;
  incomplete: boolean;
}

export interface GameSize {
  gameId: number;
  folder: string | null;
  size: FolderSize | null;
  error: string | null;
}

export interface DriveSpace {
  root: string;
  total: number;
  free: number;
}

export interface PreviewApp {
  name: string;
  exePath: string;
  args: string;
  /** Why the app is left out; null = it is imported. */
  problem: string | null;
}

export interface PreviewItem {
  index: number;
  kind: ProfileKind;
  name: string;
  newName: string;
  apps: PreviewApp[];
  games: string[];
  missingGames: string[];
  gameOptions: string[];
  warnings: string[];
  error: string | null;
}

export interface ImportResult {
  profiles: number;
  skippedApps: number;
}

export interface HotkeyStatus {
  active: boolean;
  shortcut: string | null;
  error: string | null;
}

export interface ScanResult {
  added: number;
  updated: number;
  missing: number;
  found: number;
  errors: { platform: string; message: string }[];
  durationMs: number;
}

export interface AppCandidate {
  name: string;
  exePath: string;
  args: string;
  detectName: string | null;
  /** Folder the app must start in (some presets need this). */
  workingDir: string | null;
}

export interface Bootstrap {
  settings: Settings;
  games: Game[];
  profiles: Profile[];
  collections: Collection[];
  profileRuns: ProfileRun[];
  launches: LaunchStatus[];
  notices: string[];
  version: string;
  dataDir: string;
  /** First load since LAMA started (the window can be rebuilt later). */
  startup: boolean;
  /** Page to open, asked for while the window was closed. */
  openPage: string | null;
}

/** What a profile is for: apps only, a game with apps, or a game only. */
export type ProfileKind = "apps" | "gameApps";

export type GamePriority = "normal" | "aboveNormal" | "high";

/** When a profile is picked automatically for a game. */
export type AutoRule =
  | { kind: "profileRunning"; profileId: number }
  /** days: 0 = Monday; from/to: minutes after midnight (to < from runs past midnight). */
  | { kind: "schedule"; days: number[]; from: number; to: number };

/** A profile whose apps were started on their own from the Profiles page. */
export interface ProfileRun {
  profileId: number;
  name: string;
  state: "starting" | "running" | "stopped";
  steps: LaunchStep[];
  startedAt: number;
  closedApps: string[];
}

/** One finished play session. Times are milliseconds since 1970. */
export interface Session {
  id: number;
  gameId: number | null;
  gameName: string;
  profileId: number | null;
  profileName: string | null;
  startedAt: number;
  endedAt: number | null;
  durationSecs: number | null;
  /** Apps LAMA started for the session. */
  apps: string[];
  outcome: "closed" | "launched" | "notDetected";
}

/** What the quick menu shows. */
export interface QuickData {
  games: Game[];
  profiles: Profile[];
  launches: LaunchStatus[];
  profileRuns: ProfileRun[];
  settings: Settings;
}

/** When LAMA closes a store app that a launch opened. */
export type CloseStore = "off" | "afterGame" | "whenRunning";

export interface PowerPlan {
  id: string;
  name: string;
  active: boolean;
}
