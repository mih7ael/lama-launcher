// The quick menu: a small window opened with the system-wide shortcut
// (Ctrl+Space by default). It lists games and apps-only profiles so they can
// be played, stopped or switched without opening LAMA. It hides when it loses
// focus and is paused by the backend while hidden.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { locale, t } from "./i18n";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, onGameUpdated, onLaunchStatus, onProfileRun, onSettingsChanged, onWindowShown } from "./api/client";
import type { Game, LaunchStatus, Profile, ProfileRun, QuickData } from "./api/types";
import { GameArt } from "./components/GameViews";
import { Icon } from "./components/Icon";
import { MenuButton, type MenuItem } from "./components/Overlays";
import { ShortcutButton } from "./components/ShortcutButton";
import { PLATFORM_LABELS, timeAgo } from "./lib/format";

type Row =
  | { kind: "game"; key: string; game: Game; launch?: LaunchStatus }
  | { kind: "profile"; key: string; profile: Profile; run?: ProfileRun };

/** 0 = no match; higher is better. */
function score(text: string, q: string): number {
  if (!q) return 1;
  const t = text.toLowerCase();
  if (t === q) return 100;
  if (t.startsWith(q)) return 80;
  const words = t.split(/[\s:\-–_]+/);
  if (words.some((w) => w.startsWith(q))) return 60;
  if (t.includes(q)) return 40;
  if (words.map((w) => w[0] ?? "").join("").startsWith(q)) return 30;
  return 0;
}

function minutesSince(ms: number) {
  const m = Math.max(0, Math.floor((Date.now() - ms) / 60000));
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`;
}

/** "Yesterday" -> "yesterday" inside a sentence (only the first letter: German nouns keep theirs). */
const lowerFirst = (s: string) => s.charAt(0).toLocaleLowerCase(locale()) + s.slice(1);

const isActive = (l?: LaunchStatus) => !!l && (l.state === "launching" || l.state === "waitingForGame" || l.state === "running");

export function QuickWindow() {
  const [data, setData] = useState<QuickData | null>(null);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [recording, setRecording] = useState(false);
  const [confirmStop, setConfirmStop] = useState<number | null>(null);
  /** A game found running that LAMA didn't start: offer Stop for it. */
  const [outside, setOutside] = useState<number | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [, tick] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);

  const load = useCallback(async () => {
    try {
      const d = await api.quickData();
      setData(d);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  const close = useCallback(() => {
    setConfirmStop(null);
    void api.closeQuick();
  }, []);

  useEffect(() => {
    void load();
    input.current?.focus();
    let recheck = 0;
    const offs: Promise<() => void>[] = [
      // Shown again after being hidden: fresh data, empty search.
      onWindowShown(() => {
        setOutside(null);
        setQuery("");
        setIndex(0);
        setSettingsOpen(false);
        void load();
        window.setTimeout(() => input.current?.focus(), 0);
      }),
      onLaunchStatus((s) => setData((d) => d && { ...d, launches: [...d.launches.filter((l) => l.gameId !== s.gameId), s] })),
      onGameUpdated((g) => setData((d) => d && { ...d, games: d.games.map((x) => (x.id === g.id ? g : x)) })),
      onProfileRun((r) =>
        setData((d) => d && { ...d, profileRuns: r.state === "stopped" ? d.profileRuns.filter((x) => x.profileId !== r.profileId) : [...d.profileRuns.filter((x) => x.profileId !== r.profileId), r] }),
      ),
      onSettingsChanged((settings) => {
        setData((d) => d && { ...d, settings });
      }),
      // Clicking anywhere else closes the menu.
      // The backend ignores a focus loss reported right after the menu
      // opened, or while it has focus again (a stale or brief loss).
      getCurrentWindow().onFocusChanged(({ payload }) => {
        window.clearTimeout(recheck);
        if (payload) return;
        recheck = window.setTimeout(() => {
          setConfirmStop(null);
          void api.closeQuick(true);
        }, 120);
      }),
    ];
    // Running times shown in the list; only while the menu is open.
    const t = window.setInterval(() => {
      if (document.visibilityState === "visible") tick((n) => n + 1);
    }, 30000);
    return () => {
      window.clearInterval(t);
      window.clearTimeout(recheck);
      offs.forEach((p) => void p.then((off) => off()));
    };
  }, [load, close]);

  const rows = useMemo<Row[]>(() => {
    if (!data) return [];
    const q = query.trim().toLowerCase();
    const launches = new Map(data.launches.map((l) => [l.gameId, l]));
    const games = data.games
      .map((g) => ({ g, s: Math.max(score(g.name, q), q ? score(PLATFORM_LABELS[g.platform], q) * 0.5 : 0) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => {
        const ra = isActive(launches.get(a.g.id)) ? 1 : 0;
        const rb = isActive(launches.get(b.g.id)) ? 1 : 0;
        if (ra !== rb) return rb - ra;
        if (q && a.s !== b.s) return b.s - a.s;
        if (a.g.favorite !== b.g.favorite) return a.g.favorite ? -1 : 1;
        return (b.g.lastPlayedAt ?? 0) - (a.g.lastPlayedAt ?? 0) || a.g.name.localeCompare(b.g.name);
      })
      .map(({ g }): Row => ({ kind: "game", key: `g${g.id}`, game: g, launch: launches.get(g.id) }));
    const runs = new Map(data.profileRuns.map((r) => [r.profileId, r]));
    const profiles = data.profiles
      .filter((p) => p.kind === "apps" && p.enabled && score(p.name, q) > 0)
      .map((p): Row => ({ kind: "profile", key: `p${p.id}`, profile: p, run: runs.get(p.id) }));
    return [...games, ...profiles];
  }, [data, query]);

  useEffect(() => setIndex(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${index}"]`)?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const profilesOf = (g: Game) => (data?.profiles ?? []).filter((p) => g.profileIds.includes(p.id) && p.enabled);

  const run = async (label: string, f: () => Promise<unknown>, closeAfter = false) => {
    setBusy(label);
    setError(null);
    try {
      await f();
      if (closeAfter) close();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  const play = (g: Game) =>
    run(
      `g${g.id}`,
      async () => {
        try {
          await api.launchGame(g.id, { auto: true });
        } catch (e) {
          // Started outside LAMA: offer Stop. Asks the backend instead of
          // matching the (translated) error text.
          const running = await api.prepareLaunch(g.id, null, true).then((p) => p.alreadyRunning, () => false);
          if (!running) throw e;
          setOutside(g.id);
          throw new Error(t("{name} is already running. Use Stop to close it.", { name: g.name }));
        }
      },
      true,
    );
  const stop = (g: Game) => {
    if (confirmStop !== g.id) {
      setConfirmStop(g.id);
      window.setTimeout(() => setConfirmStop((c) => (c === g.id ? null : c)), 4000);
      return;
    }
    setConfirmStop(null);
    void run(`g${g.id}`, async () => {
      await api.stopGame(g.id);
      setOutside(null);
    });
  };
  const setProfile = (g: Game, pid: number) =>
    run(`p${g.id}`, async () => {
      const updated = await api.setGameProfile(g.id, pid);
      setData((d) => d && { ...d, games: d.games.map((x) => (x.id === updated.id ? updated : x)) });
    });

  const primary = (r: Row) => {
    if (r.kind === "profile") {
      void run(r.key, () => (r.run ? api.stopProfileApps(r.profile.id) : api.startProfileApps(r.profile.id)));
      return;
    }
    if (r.launch?.state === "running" || outside === r.game.id) stop(r.game);
    else if (!isActive(r.launch)) void play(r.game);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (recording) return;
    if (e.key === "Escape") {
      e.preventDefault();
      // A profile dropdown closes itself first.
      if (document.querySelector(".menu")) return;
      if (settingsOpen) setSettingsOpen(false);
      else close();
      return;
    }
    if (settingsOpen) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setIndex((i) => Math.min(rows.length - 1, i + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setIndex((i) => Math.max(0, i - 1));
    } else if (e.key === "Enter" && rows[index]) {
      e.preventDefault();
      primary(rows[index]);
    } else if (e.ctrlKey && e.key.toLowerCase() === "p" && rows[index]?.kind === "game") {
      // Next profile for the selected game.
      e.preventDefault();
      const g = (rows[index] as { game: Game }).game;
      const ps = profilesOf(g);
      if (ps.length > 1) {
        const i = ps.findIndex((p) => p.id === g.profileId);
        void setProfile(g, ps[(i + 1) % ps.length].id);
      }
    }
  };

  const settings = data?.settings;
  const showArt = settings?.showArtwork ?? true;

  return (
    <div className="qw" onKeyDown={onKey}>
      <header className="qw-head">
        <Icon name="search" size={17} className="qw-search-icon" />
        <input
          ref={input}
          className="qw-input"
          placeholder={t("Search games and profiles")}
          aria-label={t("Search games and profiles")}
          value={query}
          spellCheck={false}
          autoFocus
          onChange={(e) => setQuery(e.target.value)}
          disabled={settingsOpen}
        />
        <button type="button" className={`icon-btn ${settingsOpen ? "is-active" : ""}`} aria-label={t("Quick menu settings")} title={t("Shortcut settings")} onClick={() => setSettingsOpen((v) => !v)}>
          <Icon name="settings" size={16} />
        </button>
        <button type="button" className="icon-btn" aria-label={t("Open LAMA LAUNCHER")} title={t("Open LAMA LAUNCHER")} onClick={() => void api.openMain("library")}>
          <Icon name="external" size={16} />
        </button>
        <button type="button" className="icon-btn qw-close" aria-label={t("Close quick menu")} title={t("Close (Esc)")} onClick={close}>
          <Icon name="x" size={16} />
        </button>
      </header>

      {settingsOpen && settings ? (
        <div className="qw-settings">
          <div className="qw-setting">
            <div>
              <strong>{t("Shortcut")}</strong>
              <p className="faint small">{t("Opens this menu from anywhere. Use Ctrl, Alt or Win with one other key.")}</p>
            </div>
            <ShortcutButton
              value={settings.quickLauncherShortcut}
              onRecording={setRecording}
              onChange={(sc) => void run("shortcut", async () => {
                const saved = await api.saveSettings({ ...settings, quickLauncherShortcut: sc });
                setData((d) => d && { ...d, settings: saved });
                const st = await api.hotkeyStatus();
                if (st.error) throw st.error;
              })}
            />
          </div>
          <p className="faint small">
{t("The shortcut can also be turned off in LAMA's settings.")}{" "}
            <button type="button" className="link" onClick={() => void api.openMain("quick")}>
{t("Open settings")}
</button>
          </p>
        </div>
      ) : (
        <ul className="qw-list" ref={list} role="listbox" aria-label={t("Games and profiles")}>
          {!data && !error && <li className="qw-empty faint">{t("Loading…")}</li>}
          {data && rows.length === 0 && <li className="qw-empty faint">{query ? t("Nothing matches \"{query}\".", { query }) : t("No games in your library yet.")}</li>}
          {rows.map((r, i) => {
            const first = i === 0 || rows[i - 1].kind !== r.kind;
            const label = r.kind === "profile" ? t("Apps-only profiles") : null;
            return (
              <li key={r.key} className="qw-li">
                {first && label && <div className="qw-section">{label}</div>}
                <div
                  data-index={i}
                  role="option"
                  aria-selected={i === index}
                  className={`qw-row ${i === index ? "is-selected" : ""}`}
                  onMouseMove={() => i !== index && setIndex(i)}
                  onDoubleClick={() => primary(r)}
                >
                  {r.kind === "game" ? <GameRow r={r} showArt={showArt} /> : <ProfileRow r={r} />}
                  <div className="qw-actions">
                    {r.kind === "game" && (
                      <ProfilePicker game={r.game} profiles={profilesOf(r.game)} busy={busy === `p${r.game.id}`} onPick={(pid) => void setProfile(r.game, pid)} />
                    )}
                    {r.kind === "game" ? (
                      r.launch?.state === "running" || outside === r.game.id ? (
                        <button type="button" className={`btn btn-sm ${confirmStop === r.game.id ? "btn-danger" : "btn-secondary"}`} onClick={() => stop(r.game)} disabled={busy === r.key}>
                          <Icon name="stop" size={13} />
                          {confirmStop === r.game.id ? t("Close game?") : t("Stop")}
                        </button>
                      ) : isActive(r.launch) ? (
                        <span className="qw-state faint">{t("Starting…")}</span>
                      ) : (
                        <button type="button" className="btn btn-sm btn-primary" onClick={() => void play(r.game)} disabled={busy === r.key} aria-label={t("Play {name}", { name: r.game.name })}>
                          <Icon name="play" size={13} />
{t("Play")}
</button>
                      )
                    ) : (
                      <button
                        type="button"
                        className={`btn btn-sm ${r.run ? "btn-secondary" : "btn-primary"}`}
                        disabled={busy === r.key || r.run?.state === "starting"}
                        onClick={() => primary(r)}
                      >
                        <Icon name={r.run ? "stop" : "play"} size={13} />
                        {r.run ? t("Stop") : t("Start")}
                      </button>
                    )}
                  </div>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {error && (
        <div className="qw-error" role="alert">
          {error}
        </div>
      )}
    </div>
  );
}

function GameRow({ r, showArt }: { r: Extract<Row, { kind: "game" }>; showArt: boolean }) {
  const g = r.game;
  const l = r.launch;
  const sub =
    l?.state === "running"
      ? t("Running · {time}", { time: minutesSince(l.runningSince ?? l.startedAt) })
      : isActive(l)
        ? "Starting…"
        : [PLATFORM_LABELS[g.platform], g.lastPlayedAt ? t("played {time}", { time: lowerFirst(timeAgo(g.lastPlayedAt)) }) : t("never played")].join(" · ");
  return (
    <>
      <GameArt game={g} showArtwork={showArt} className="qw-art" />
      <div className="qw-text">
        <strong className="truncate" title={g.name}>
          {g.favorite && <Icon name="star" size={11} className="qw-fav" />}
          {g.name}
        </strong>
        <span className={`truncate small ${l?.state === "running" ? "qw-running" : "faint"}`}>{sub}</span>
      </div>
    </>
  );
}

function ProfileRow({ r }: { r: Extract<Row, { kind: "profile" }> }) {
  const p = r.profile;
  return (
    <>
      <span className="qw-art qw-art-icon">
        <Icon name="profiles" size={18} />
      </span>
      <div className="qw-text">
        <strong className="truncate">{p.name}</strong>
        <span className={`truncate small ${r.run ? "qw-running" : "faint"}`}>
          {r.run ? (r.run.state === "starting" ? t("Starting apps…") : t("Apps running · {minutesSince}", { minutesSince: minutesSince(r.run.startedAt) })) : p.companions.filter((c) => c.enabled).map((c) => c.name).join(", ") || t("No apps")}
        </span>
      </div>
    </>
  );
}

/** Which profile Play uses for a game. Picking one makes it the game's default. */
function ProfilePicker({ game, profiles, busy, onPick }: { game: Game; profiles: Profile[]; busy: boolean; onPick: (id: number) => void }) {
  if (profiles.length === 0) return null;
  const current = profiles.find((p) => p.id === game.profileId);
  const items: MenuItem[] = profiles.map((p) => ({ label: p.name, icon: p.id === game.profileId ? "check" : undefined, onSelect: () => onPick(p.id) }));
  if (profiles.length === 1) {
    return (
      <span className="qw-profile faint truncate" title={t("Profile: {x}", { x: current?.name ?? profiles[0].name })}>
        {current?.name ?? profiles[0].name}
      </span>
    );
  }
  return (
    <MenuButton
      items={items}
      icon="profiles"
      label={t("Profile for {name}: {x}. Change", { name: game.name, x: current?.name ?? t("none") })}
      text={busy ? "…" : (current?.name ?? t("Profile"))}
      className="btn btn-sm btn-ghost qw-profile-btn"
    />
  );
}
