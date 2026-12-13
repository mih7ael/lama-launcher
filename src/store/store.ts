// Minimal global store built on useSyncExternalStore. Components subscribe to
// the slices they need, so unrelated updates do not re-render them.
import { useSyncExternalStore } from "react";
import type { Collection, ProfileRun, Session, Game, LaunchPreview, LaunchStatus, Profile, ScanResult, Settings } from "../api/types";

export type LibraryScope =
  | { kind: "all" | "favorites" | "recent" | "hidden" | "missing" | "storage" }
  | { kind: "collection"; id: number };

export type CollectionDialog = { mode: "new"; parentId: number | null; smart: boolean } | { mode: "edit"; id: number } | null;

export type Page = "home" | "library" | "profiles" | "activity" | "settings";
export type SettingsSection = "general" | "appearance" | "detection" | "launching" | "quick" | "controller" | "about";

export interface Toast {
  id: number;
  kind: "info" | "success" | "error";
  text: string;
  action?: { label: string; run: () => void };
}

export interface ConfirmRequest {
  title: string;
  message: string;
  confirmLabel: string;
  danger: boolean;
  resolve: (ok: boolean) => void;
}

export type GameEditor = { mode: "add" } | { mode: "edit"; id: number } | null;

export interface State {
  ready: boolean;
  loadError: string | null;
  settings: Settings | null;
  games: Game[];
  profiles: Profile[];
  /** Profiles whose apps were started on their own, by profile id. */
  profileRuns: Record<number, ProfileRun>;
  collections: Collection[];
  /** What the library shows. */
  libraryScope: LibraryScope;
  collectionDialog: CollectionDialog;
  /** Game whose collections / notes dialog is open. */
  collectionsFor: number | null;
  notesFor: number | null;
  launches: Record<number, LaunchStatus>;
  version: string;
  dataDir: string;
  page: Page;
  search: string;
  selectedProfileId: number | null;
  /** Activity page: loaded on first visit (null until then). */
  sessions: Session[] | null;
  /** Activity page: show one game's history. */
  activityGameId: number | null;
  /** A controller is being used (controller mode): show button hints. */
  padActive: boolean;
  /** Profiles page: view a profile's details or edit it. */
  profileMode: "view" | "edit";
  /** Settings page: the section shown (chosen from the sidebar). */
  settingsSection: SettingsSection;
  toasts: Toast[];
  confirm: ConfirmRequest | null;
  scanning: boolean;
  lastScan: ScanResult | null;
  gameEditor: GameEditor;
  /** Set by the profile editor while it has unsaved changes. */
  editorDirty: boolean;
  /** Launch overview: choose a profile and apps, see checks. */
  launchDialog: LaunchPreview | null;
  /** Launch details (diagnostics) for this game. */
  reportGameId: number | null;
}

let state: State = {
  ready: false,
  loadError: null,
  settings: null,
  games: [],
  profiles: [],
  profileRuns: {},
  collections: [],
  libraryScope: { kind: "all" },
  collectionDialog: null,
  collectionsFor: null,
  notesFor: null,
  launches: {},
  version: "",
  dataDir: "",
  page: "home",
  search: "",
  selectedProfileId: null,
  sessions: null,
  activityGameId: null,
  padActive: false,
  profileMode: "view",
  settingsSection: "general",
  toasts: [],
  confirm: null,
  scanning: false,
  lastScan: null,
  gameEditor: null,
  editorDirty: false,
  launchDialog: null,
  reportGameId: null,
};

const listeners = new Set<() => void>();

export function getState(): State {
  return state;
}

export function setState(update: Partial<State> | ((s: State) => Partial<State>)): void {
  const patch = typeof update === "function" ? update(state) : update;
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** Subscribe to a slice of state. The selector must return a stable value. */
export function useStore<T>(selector: (s: State) => T): T {
  return useSyncExternalStore(subscribe, () => selector(state));
}

/** Settings are always loaded once the app is ready. */
export function useSettings(): Settings {
  return useStore((s) => s.settings) as Settings;
}
