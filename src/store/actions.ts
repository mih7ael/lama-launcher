// App-level actions: talk to the backend, update the store, report results.
import { api, errorText, onProfileRun, onOpenPage, onSessionAdded, onSettingsChanged, onGameUpdated, onLaunchStatus, onWindowShown } from "../api/client";
import { t, tp } from "../i18n";
import { initGameDrag } from "../lib/drag";
import type { Bootstrap, Game, ProfileRun, LaunchStatus, Settings } from "../api/types";
import { getState, setState, type Page, type SettingsSection, type Toast } from "./store";

let toastId = 0;

export function notify(kind: Toast["kind"], text: string, action?: Toast["action"]) {
  const id = ++toastId;
  setState((s) => ({ toasts: [...s.toasts.slice(-3), { id, kind, text, action }] }));
  window.setTimeout(() => dismissToast(id), kind === "error" || action ? 9000 : 5000);
}

export function dismissToast(id: number) {
  setState((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
}

export function notifyError(e: unknown) {
  notify("error", errorText(e));
}

/** Ask for confirmation of a destructive action. Always shown. */
export function confirmAction(opts: { title: string; message: string; confirmLabel: string; danger?: boolean }): Promise<boolean> {
  return new Promise((resolve) => {
    setState({
      confirm: {
        title: opts.title,
        message: opts.message,
        confirmLabel: opts.confirmLabel,
        danger: opts.danger ?? true,
        resolve: (ok) => {
          setState({ confirm: null });
          resolve(ok);
        },
      },
    });
  });
}

/** Switch pages. Returns false if the user chose to keep editing a profile. */
export async function navigate(page: Page): Promise<boolean> {
  const s = getState();
  // Same page: Profiles goes back to its list.
  const inner = page === "profiles" && s.selectedProfileId !== null;
  if (s.page === page && !inner) return true;
  if (s.editorDirty) {
    const ok = await confirmAction({
      title: t("Discard changes?"),
      message: t("What you are editing has unsaved changes."),
      confirmLabel: t("Discard"),
    });
    if (!ok) return false;
  }
  setState({
    page,
    editorDirty: false,
    ...(page === "profiles" ? { profileMode: "view" as const, selectedProfileId: null } : {}),
  });
  return true;
}

/** Show one section of the Settings page. */
export async function openSettings(section: SettingsSection) {
  if (await navigate("settings")) setState({ settingsSection: section });
}

/** Open a profile's details (or its editor), or the profile list for `null`. */
export async function openProfile(id: number | null, mode: "view" | "edit" = "view") {
  if (await navigate("profiles")) setState({ selectedProfileId: id, profileMode: mode });
}

function runMap(list: ProfileRun[]): Record<number, ProfileRun> {
  const m: Record<number, ProfileRun> = {};
  list.forEach((e) => (m[e.profileId] = e));
  return m;
}

function applyBootstrap(b: Bootstrap) {
  const launches: Record<number, LaunchStatus> = {};
  b.launches.forEach((l) => (launches[l.gameId] = l));
  setState({
    ready: true,
    settings: b.settings,
    games: b.games,
    profiles: b.profiles,
    collections: b.collections,
    profileRuns: runMap(b.profileRuns),
    launches,
    version: b.version,
    dataDir: b.dataDir,
  });
  b.notices.forEach((n) => notify("info", n));
}

let initialized = false;

export async function init() {
  if (initialized) return;
  initialized = true;
  initGameDrag(addGameToCollection, (id) => getState().games.find((g) => g.id === id)?.name ?? "");
  let startup = false;
  let openPage: string | null = null;
  try {
    const b = await api.bootstrap();
    startup = b.startup;
    openPage = b.openPage;
    applyBootstrap(b);
  } catch (e) {
    setState({ loadError: errorText(e) });
    return;
  }
  await onLaunchStatus(handleLaunchStatus);
  await onGameUpdated(upsertGame);
  await onProfileRun(handleProfileRun);
  // A session ended: add it to the history if the Activity page has loaded it.
  await onSessionAdded((x) => setState((s) => (s.sessions ? { sessions: [x, ...s.sessions] } : {})));
  // Settings changed in the quick menu (its shortcut).
  await onSettingsChanged((settings) => {
    setState({ settings });
  });
  // "Open LAMA" buttons in the quick menu.
  await onOpenPage((page) => {
    if (page === "quick") void openSettings("quick");
    else if (page === "settings") void openSettings("general");
    else void navigate(page as Page);
  });
  // The UI is suspended while LAMA sits in the tray; catch up when it returns.
  await onWindowShown(() => void refreshFromBackend());
  // The window is rebuilt after LAMA sat in the tray; only scan when LAMA
  // itself started.
  if (startup && getState().settings?.scanOnStartup) {
    void scanLibrary(true);
  }
  if (openPage === "quick") void openSettings("quick");
  else if (openPage === "settings") void openSettings("general");
  else if (openPage) void navigate(openPage as Page);
}

export async function refreshFromBackend() {
  try {
    const b = await api.bootstrap();
    const launches: Record<number, LaunchStatus> = {};
    b.launches.forEach((l) => (launches[l.gameId] = l));
    setState({ games: b.games, profiles: b.profiles, collections: b.collections, profileRuns: runMap(b.profileRuns), launches });
    // E.g. a desktop shortcut could not start its game while LAMA was hidden.
    b.notices.forEach((n) => notify("error", n));
  } catch {
    // Keep the current view; the next action will report any problem.
  }
}

// ---------------------------------------------------------------- games

export function upsertGame(g: Game) {
  setState((s) => {
    const i = s.games.findIndex((x) => x.id === g.id);
    const games = i >= 0 ? s.games.map((x) => (x.id === g.id ? g : x)) : [...s.games, g];
    return { games: games.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" })) };
  });
}

export async function scanLibrary(silent = false) {
  if (getState().scanning) return;
  setState({ scanning: true });
  try {
    const { result, games } = await api.scanGames();
    setState({ games, lastScan: result });
    if (!silent) {
      const parts = [`${result.found} games found`];
      if (result.added) parts.push(`${result.added} new`);
      if (result.missing) parts.push(`${result.missing} no longer installed`);
      notify("success", t("Scan complete: {join}.", { join: parts.join(", ") }));
    } else if (result.added > 0) {
      notify("info", tp(result.added, "{count} new game added to your library.", "{count} new games added to your library."));
    }
    result.errors.forEach((e) => notify("error", `${e.platform}: ${e.message}`));
  } catch (e) {
    if (!silent) notifyError(e);
  } finally {
    setState({ scanning: false });
  }
}

export async function toggleFavorite(g: Game) {
  try {
    upsertGame(await api.setFavorite(g.id, !g.favorite));
  } catch (e) {
    notifyError(e);
  }
}

export async function toggleHidden(g: Game) {
  try {
    upsertGame(await api.setGameHidden(g.id, !g.hidden));
    notify(
      "info",
      g.hidden ? t("{name} is visible again.", { name: g.name }) : t("{name} is hidden. Find it under My Games → Hidden.", { name: g.name }),
      g.hidden ? undefined : { label: t("Undo"), run: () => void api.setGameHidden(g.id, false).then(upsertGame, notifyError) },
    );
  } catch (e) {
    notifyError(e);
  }
}

export async function removeGame(g: Game) {
  const ok = await confirmAction({
    title: t("Remove {name}?", { name: g.name }),
    message: g.detected
      ? t("Only the entry in your LAMA library is removed. The game is not uninstalled and its files are not touched. If it is still installed, the next scan adds it again.")
      : t("Only the entry in your LAMA library is removed. The game is not uninstalled and its files are not touched."),
    confirmLabel: t("Remove from library"),
  });
  if (!ok) return;
  try {
    await api.removeGame(g.id);
    setState((s) => ({
      games: s.games.filter((x) => x.id !== g.id),
      collections: s.collections.map((c) => (c.gameIds.includes(g.id) ? { ...c, gameIds: c.gameIds.filter((id) => id !== g.id) } : c)),
    }));
    notify("info", t("{name} was removed from your library.", { name: g.name }));
  } catch (e) {
    notifyError(e);
  }
}

export async function openGameFolder(g: Game) {
  try {
    await api.openGameFolder(g.id);
  } catch (e) {
    notifyError(e);
  }
}

// ---------------------------------------------------------------- launching

/**
 * Play: checks the launch first. Starts right away when nothing needs the
 * user's attention; otherwise (or when `choose` is set, or the game is set to
 * ask) the launch overview opens.
 */
export async function launchGame(g: Game, choose = false) {
  try {
    const preview = await api.prepareLaunch(g.id, null, true);
    if (preview.alreadyRunning) {
      const ok = await confirmAction({
        title: t("{name} is already running", { name: g.name }),
        message: t("Close the game? It is closed right away; progress the game has not saved yet may be lost."),
        confirmLabel: t("Close game"),
      });
      if (ok) await api.stopGame(g.id);
      return;
    }
    const attention =
      preview.checks.some((c) => c.level !== "info") || preview.apps.some((a) => a.enabled && a.state === "problem");
    if (choose || preview.ask || attention) {
      setState({ launchDialog: preview });
      return;
    }
    await api.launchGame(g.id, { profileId: preview.profileId });
  } catch (e) {
    notifyError(e);
  }
}

/** Refresh the launch overview for another profile. */
export async function previewLaunch(gameId: number, profileId: number | null) {
  try {
    const preview = await api.prepareLaunch(gameId, profileId, false);
    setState({ launchDialog: { ...preview, ask: getState().launchDialog?.ask ?? false } });
  } catch (e) {
    notifyError(e);
  }
}

/** Launch from the overview with the user's choices. */
export async function confirmLaunch(gameId: number, profileId: number | null, skipApps: number[]) {
  try {
    await api.launchGame(gameId, { profileId, skipApps });
    setState({ launchDialog: null });
  } catch (e) {
    notifyError(e);
  }
}

export function openLaunchReport(gameId: number) {
  setState({ reportGameId: gameId });
}

/** Close a running game after the user confirms. */
export async function stopGame(g: Game) {
  const ok = await confirmAction({
    title: t("Close {name}?", { name: g.name }),
    message: t("The game is closed right away. Progress that the game has not saved yet may be lost."),
    confirmLabel: t("Close game"),
  });
  if (!ok) return;
  try {
    await api.stopGame(g.id);
  } catch (e) {
    notifyError(e);
  }
}

const reportedStepFailures = new Set<string>();

function handleLaunchStatus(s: LaunchStatus) {
  const active = s.state === "launching" || s.state === "waitingForGame" || s.state === "running";
  setState((st) => {
    const launches = { ...st.launches };
    if (active) launches[s.gameId] = s;
    else delete launches[s.gameId];
    return { launches };
  });

  // Report companion apps that failed, once per session.
  const key = `${s.gameId}:${s.startedAt}`;
  const failed = s.steps.filter((x) => !x.isGame && x.result === "failed");
  const gameStep = s.steps[s.steps.length - 1];
  if (failed.length && gameStep && gameStep.result !== "pending" && gameStep.result !== "starting" && !reportedStepFailures.has(key)) {
    reportedStepFailures.add(key);
    notify("error", t("Not started: {join}", { join: failed.map((f) => f.name).join(", ") }), { label: t("Details"), run: () => openLaunchReport(s.gameId) });
  }

  const details = { label: t("Details"), run: () => openLaunchReport(s.gameId) };
  switch (s.state) {
    case "failed":
      notify("error", s.message ?? t("{gameName} could not be started.", { gameName: s.gameName }), details);
      break;
    case "notDetected":
      notify("info", s.message ?? t("{gameName} was started.", { gameName: s.gameName }), details);
      break;
    case "launched":
      notify("success", t("{gameName} was started.", { gameName: s.gameName }));
      break;
    case "closed":
      notify("info", t("{gameName} closed.", { gameName: s.gameName }));
      reportedStepFailures.delete(key);
      break;
  }
}

// ---------------------------------------------------------------- settings

let saveTimer: number | undefined;
let lastSaved: Settings | null = null;

/** Apply a settings change immediately and persist it (debounced). */
let savedWaiters: (() => void)[] = [];

/** Change settings; saved shortly after (changes in a row are saved once).
 *  The promise resolves once they are saved. */
export function updateSettings(patch: Partial<Settings>): Promise<void> {
  const before = getState().settings;
  if (!before) return Promise.resolve();
  const done = new Promise<void>((r) => savedWaiters.push(r));
  lastSaved ??= before;
  const next = { ...before, ...patch };
  setState({ settings: next });
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(async () => {
    const toSave = getState().settings!;
    try {
      const saved = await api.saveSettings(toSave);
      lastSaved = saved;
      setState({ settings: saved });
    } catch (e) {
      notifyError(e);
      if (lastSaved) {
        setState({ settings: lastSaved });
      }
    }
    const waiters = savedWaiters;
    savedWaiters = [];
    waiters.forEach((r) => r());
  }, 250);
  return done;
}

export function replaceSettings(s: Settings) {
  lastSaved = s;
  setState({ settings: s });
}

// ---------------------------------------------------------------- profiles started on their own

const reportedRunFailures = new Set<string>();

function handleProfileRun(r: ProfileRun) {
  setState((st) => {
    const profileRuns = { ...st.profileRuns };
    if (r.state === "stopped") delete profileRuns[r.profileId];
    else profileRuns[r.profileId] = r;
    return { profileRuns };
  });
  if (r.state === "running") {
    const key = `${r.profileId}:${r.startedAt}`;
    if (reportedRunFailures.has(key)) return;
    reportedRunFailures.add(key);
    const failed = r.steps.filter((x) => x.result === "failed");
    if (failed.length) notify("error", t("{name}: not started: {join}", { name: r.name, join: failed.map((f) => `${f.name} (${f.message ?? "error"})`).join(", ") }));
    else notify("success", t("{name}: apps are running.", { name: r.name }));
  }
}

/** Start a profile's apps without a game. */
export async function startProfileApps(id: number) {
  try {
    await api.startProfileApps(id);
  } catch (e) {
    notifyError(e);
  }
}

export async function stopProfileApps(id: number, name: string) {
  try {
    const closed = await api.stopProfileApps(id);
    notify("info", closed.length ? t("{name} stopped. Closed: {join}.", { name, join: closed.join(", ") }) : t("{name} stopped. No apps were closed.", { name }));
  } catch (e) {
    notifyError(e);
  }
}

/** Play a game with a specific profile (from the Profiles page). The launch
 *  overview opens only when something needs attention. */
export async function playWithProfile(g: Game, profileId: number) {
  try {
    const preview = await api.prepareLaunch(g.id, profileId, false);
    const attention = preview.checks.some((c) => c.level !== "info") || preview.apps.some((a) => a.enabled && a.state === "problem");
    if (attention) {
      setState({ launchDialog: { ...preview, ask: false } });
      return;
    }
    await api.launchGame(g.id, { profileId, auto: false });
  } catch (e) {
    notifyError(e);
  }
}

// ---------------------------------------------------------------- activity (play history)

/** Open the Activity page, optionally for one game. */
export async function openActivity(gameId: number | null = null) {
  if (await navigate("activity")) setState({ activityGameId: gameId });
}

export async function loadSessions() {
  try {
    setState({ sessions: await api.listSessions(null, 2000) });
  } catch (e) {
    notifyError(e);
  }
}

/** Delete play history (of one game, or all) after confirmation. */
export async function clearHistory(gameId: number | null, gameName?: string) {
  const ok = await confirmAction({
    title: gameName ? t("Clear the history of {gameName}?", { gameName }) : t("Clear all play history?"),
    message: t("The list of play sessions is deleted. Total playtime and last played stay as they are. This can't be undone."),
    confirmLabel: t("Clear history"),
  });
  if (!ok) return;
  try {
    const n = await api.clearSessions(gameId);
    setState((s) => ({ sessions: s.sessions ? s.sessions.filter((x) => (gameId === null ? false : x.gameId !== gameId)) : s.sessions }));
    notify("info", tp(n, "{count} session was deleted.", "{count} sessions were deleted."));
  } catch (e) {
    notifyError(e);
  }
}

// ---------------------------------------------------------------- drag, order, shortcuts

/** Custom library order: dragged games first, in their order, then by name. */
export function byCustomOrder(a: Game, b: Game): number {
  const ai = a.sortIndex ?? Number.MAX_SAFE_INTEGER;
  const bi = b.sortIndex ?? Number.MAX_SAFE_INTEGER;
  return ai - bi || a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
}

/** Move a game before or after another one in the custom order. */
export async function reorderGame(gameId: number, targetId: number, after: boolean) {
  if (gameId === targetId) return;
  const before = getState().games;
  const order = [...before].sort(byCustomOrder).map((g) => g.id).filter((id) => id !== gameId);
  const at = order.indexOf(targetId);
  if (at < 0) return;
  order.splice(after ? at + 1 : at, 0, gameId);
  const pos = new Map(order.map((id, i) => [id, i]));
  setState({ games: before.map((g) => ({ ...g, sortIndex: pos.get(g.id) ?? null })) });
  try {
    await api.setGameOrder(order);
  } catch (e) {
    setState({ games: before });
    notifyError(e);
  }
}

export async function addGameToCollection(gameId: number, collectionId: number) {
  const s = getState();
  const c = s.collections.find((x) => x.id === collectionId);
  const g = s.games.find((x) => x.id === gameId);
  if (!c || !g) return;
  if (c.gameIds.includes(gameId)) {
    notify("info", t("{game} is already in {collection}.", { game: g.name, collection: c.name }));
    return;
  }
  try {
    const saved = await api.changeCollectionGames(collectionId, [gameId], []);
    setState((st) => ({ collections: st.collections.map((x) => (x.id === saved.id ? saved : x)) }));
    notify("success", t("Added {game} to {collection}.", { game: g.name, collection: c.name }));
  } catch (e) {
    notifyError(e);
  }
}

/** Put a shortcut on the desktop that plays a game or starts a profile through LAMA. */
export async function createDesktopShortcut(kind: "game" | "profile", id: number) {
  try {
    const name = await api.createDesktopShortcut(kind, id);
    notify("success", t("Shortcut \"{name}\" added to the desktop.", { name }));
  } catch (e) {
    notifyError(e);
  }
}
