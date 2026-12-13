// Typed wrappers around the backend commands (src-tauri/src/commands.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type {
  AppCandidate, Bootstrap, Collection, DriveSpace, Game, GameInput, GameSize, HotkeyStatus, ImportResult, LaunchPreview, LaunchStatus, PowerPlan, PreviewItem, Profile, QuickData, Session, ProfileInput, ProfileKind, ProfileRun, ScanResult, Settings, SmartRules, TrackedApp,
} from "./types";

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),

  scanGames: () => invoke<{ result: ScanResult; games: Game[] }>("scan_games"),
  addGame: (input: GameInput) => invoke<Game>("add_game", { input }),
  updateGame: (id: number, input: GameInput) => invoke<Game>("update_game", { id, input }),
  removeGame: (id: number) => invoke<void>("remove_game", { id }),
  setFavorite: (id: number, favorite: boolean) => invoke<Game>("set_favorite", { id, favorite }),
  setGameProfile: (id: number, profileId: number | null) => invoke<Game>("set_game_profile", { id, profileId }),
  setGameArtwork: (id: number, path: string) => invoke<Game>("set_game_artwork", { id, path }),
  clearGameArtwork: (id: number) => invoke<Game>("clear_game_artwork", { id }),
  findGameArtwork: (id: number) => invoke<"cover" | "icon" | "nothing">("find_game_artwork", { id }),
  openGameFolder: (id: number) => invoke<void>("open_game_folder", { id }),

  /** `auto`: use the game's automatic profile choice instead of `profileId`. */
  prepareLaunch: (id: number, profileId: number | null, auto: boolean) =>
    invoke<LaunchPreview>("prepare_launch", { id, profileId, auto }),
  launchGame: (id: number, opts: { profileId?: number | null; auto?: boolean; skipApps?: number[] } = { auto: true }) =>
    invoke<void>("launch_game", { id, profileId: opts.profileId ?? null, auto: opts.auto ?? false, skipApps: opts.skipApps ?? [] }),
  getLaunchReport: (id: number) => invoke<LaunchStatus | null>("get_launch_report", { id }),
  listTrackedApps: () => invoke<TrackedApp[]>("list_tracked_apps"),
  stopGame: (id: number) => invoke<void>("stop_game", { id }),

  createProfile: (name: string, kind: ProfileKind) => invoke<Profile>("create_profile", { name, kind }),
  /** Start a profile's apps without a game. Progress arrives as profile-run events. */
  startProfileApps: (id: number) => invoke<void>("start_profile_apps", { id }),
  /** Returns the names of apps that were closed. */
  stopProfileApps: (id: number) => invoke<string[]>("stop_profile_apps", { id }),
  saveProfile: (id: number, input: ProfileInput) =>
    invoke<{ profile: Profile; games: Game[] }>("save_profile", { id, input }),
  duplicateProfile: (id: number) => invoke<Profile>("duplicate_profile", { id }),
  deleteProfile: (id: number) => invoke<Game[]>("delete_profile", { id }),
  inspectExecutable: (path: string) => invoke<AppCandidate>("inspect_executable", { path }),
  listRunningApps: () => invoke<AppCandidate[]>("list_running_apps"),

  setGameHidden: (id: number, hidden: boolean) => invoke<Game>("set_game_hidden", { id, hidden }),
  setGameNotes: (id: number, notes: string) => invoke<Game>("set_game_notes", { id, notes }),
  createCollection: (name: string, parentId: number | null, rules: SmartRules | null) =>
    invoke<Collection>("create_collection", { name, parentId, rules }),
  updateCollection: (id: number, name: string, parentId: number | null, rules: SmartRules | null) =>
    invoke<Collection>("update_collection", { id, name, parentId, rules }),
  /** Returns the remaining collections. */
  deleteCollection: (id: number) => invoke<Collection[]>("delete_collection", { id }),
  listPowerPlans: () => invoke<PowerPlan[]>("list_power_plans"),
  /** Returns the shortcut's name. */
  createDesktopShortcut: (kind: "game" | "profile", id: number) => invoke<string>("create_desktop_shortcut", { kind, id }),
  setGameOrder: (ids: number[]) => invoke<void>("set_game_order", { ids }),
  changeCollectionGames: (id: number, add: number[], remove: number[]) => invoke<Collection>("change_collection_games", { id, add, remove }),
  /** Returns all collections. */
  setGameCollections: (gameId: number, ids: number[]) => invoke<Collection[]>("set_game_collections", { gameId, ids }),
  gameSize: (id: number) => invoke<GameSize>("game_size", { id }),
  driveSpace: () => invoke<DriveSpace[]>("drive_space"),

  exportItems: (path: string, profileIds: number[]) => invoke<void>("export_items", { path, profileIds }),
  previewImport: (path: string) => invoke<{ items: PreviewItem[] }>("preview_import", { path }),
  applyImport: (path: string, profiles: number[], enableApps: boolean) => invoke<ImportResult>("apply_import", { path, profiles, enableApps }),
  listAppPresets: () => invoke<AppCandidate[]>("list_app_presets"),
  hotkeyStatus: () => invoke<HotkeyStatus>("hotkey_status"),

  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),

  listSessions: (gameId: number | null = null, limit = 500) => invoke<Session[]>("list_sessions", { gameId, limit }),
  /** Returns how many sessions were deleted. Total playtimes are kept. */
  clearSessions: (gameId: number | null = null) => invoke<number>("clear_sessions", { gameId }),

  quickData: () => invoke<QuickData>("quick_data"),
  closeQuick: (blur = false) => invoke<void>("close_quick", { blur }),
  openMain: (page: string | null = null) => invoke<void>("open_main", { page }),
  resetSettings: () => invoke<Settings>("reset_settings"),
  openDataFolder: () => invoke<void>("open_data_folder"),
  openLink: (link: "discord" | "releases") => invoke<void>("open_link", { link }),
  exitApp: () => invoke<void>("exit_app"),
};

export function onLaunchStatus(cb: (s: LaunchStatus) => void): Promise<UnlistenFn> {
  return listen<LaunchStatus>("launch-status", (e) => cb(e.payload));
}

export function onSessionAdded(cb: (s: Session) => void): Promise<UnlistenFn> {
  return listen<Session>("session-added", (e) => cb(e.payload));
}

export function onSettingsChanged(cb: (s: Settings) => void): Promise<UnlistenFn> {
  return listen<Settings>("settings-changed", (e) => cb(e.payload));
}

/** The quick menu asked the main window to open a page. */
export function onOpenPage(cb: (page: string) => void): Promise<UnlistenFn> {
  return getCurrentWebviewWindow().listen<string>("open-page", (e) => cb(e.payload));
}

export function onProfileRun(cb: (s: ProfileRun) => void): Promise<UnlistenFn> {
  return listen<ProfileRun>("profile-run", (e) => cb(e.payload));
}

export function onGameUpdated(cb: (g: Game) => void): Promise<UnlistenFn> {
  return listen<Game>("game-updated", (e) => cb(e.payload));
}

/** Sent when the window comes back from the tray. */
export function onWindowShown(cb: () => void): Promise<UnlistenFn> {
  return getCurrentWebviewWindow().listen("window-shown", () => cb());
}

/** Backend errors are plain strings; anything else is converted to one. */
export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return "Something went wrong.";
}

/** Artwork is served by the backend's lama:// protocol. */
/** The game's own program icon (404 when it has none). */
export function programIconUrl(id: number): string {
  return `http://lama.localhost/icon/${id}`;
}

export function artworkUrl(g: Pick<Game, "id" | "artworkVersion">): string | null {
  return g.artworkVersion == null ? null : `http://lama.localhost/artwork/${g.id}?v=${g.artworkVersion}`;
}
