// Activity: total playtime, most played games and the play session history.
// Everything is local; sessions are written once when a game closes.
import { useEffect, useMemo } from "react";
import type { Game, Session } from "../api/types";
import { Button, EmptyState, Select } from "../components/Controls";
import { GameArt } from "../components/GameViews";
import { Icon } from "../components/Icon";
import { PLATFORM_LABELS, playtime, timeAgo } from "../lib/format";
import { clearHistory, launchGame, loadSessions } from "../store/actions";
import { setState, useStore } from "../store/store";

import { locale, t, tp } from "../i18n";
const DAY = 86_400_000;

function dayLabel(ms: number) {
  const d = new Date(ms);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const start = new Date(d);
  start.setHours(0, 0, 0, 0);
  const diff = Math.round((today.getTime() - start.getTime()) / DAY);
  if (diff === 0) return t("Today");
  if (diff === 1) return t("Yesterday");
  return d.toLocaleDateString(locale(), { weekday: "long", day: "numeric", month: "long", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
}

const time = (ms: number) => new Date(ms).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });

const UNTRACKED: Record<Session["outcome"], string> = {
  closed: "",
  launched: t("Not tracked: game monitoring was off"),
  notDetected: t("Not tracked: LAMA couldn't find the game's process"),
};

export function ActivityPage() {
  const sessions = useStore((s) => s.sessions);
  const games = useStore((s) => s.games);
  const gameId = useStore((s) => s.activityGameId);
  const showArtwork = useStore((s) => s.settings?.showArtwork ?? true);

  useEffect(() => {
    if (sessions === null) void loadSessions();
  }, [sessions]);

  const game = gameId === null ? undefined : games.find((g) => g.id === gameId);
  const shown = useMemo(() => (sessions ?? []).filter((s) => gameId === null || s.gameId === gameId), [sessions, gameId]);
  const scope = game ? [game] : games;

  const stats = useMemo(() => {
    const weekAgo = Date.now() - 7 * DAY;
    const tracked = shown.filter((s) => s.durationSecs !== null);
    const week = tracked.filter((s) => s.startedAt >= weekAgo).reduce((a, s) => a + (s.durationSecs ?? 0), 0);
    const longest = tracked.reduce((a, s) => Math.max(a, s.durationSecs ?? 0), 0);
    const avg = tracked.length ? Math.round(tracked.reduce((a, s) => a + (s.durationSecs ?? 0), 0) / tracked.length) : 0;
    return {
      total: scope.reduce((a, g) => a + g.playtimeSecs, 0),
      last: scope.reduce<number | null>((a, g) => (g.lastPlayedAt && (!a || g.lastPlayedAt > a) ? g.lastPlayedAt : a), null),
      week,
      longest,
      avg,
    };
  }, [shown, scope]);

  const top = useMemo(() => [...games].filter((g) => g.playtimeSecs > 0).sort((a, b) => b.playtimeSecs - a.playtimeSecs).slice(0, 8), [games]);

  const groups = useMemo(() => {
    const out: { label: string; items: Session[] }[] = [];
    for (const s of shown.slice(0, 300)) {
      const label = dayLabel(s.startedAt);
      if (out.length && out[out.length - 1].label === label) out[out.length - 1].items.push(s);
      else out.push({ label, items: [s] });
    }
    return out;
  }, [shown]);

  const filterOptions = [
    { value: 0, label: t("All games") },
    ...[...games].sort((a, b) => a.name.localeCompare(b.name)).map((g) => ({ value: g.id, label: g.name })),
  ];

  return (
    <div className="page page-activity">
      <div className="page-head">
        <h1>{t("Activity")}</h1>
        <div className="page-actions">
          <Select<number> label={t("Show games")} value={gameId ?? 0} options={filterOptions} onChange={(v) => setState({ activityGameId: v === 0 ? null : v })} />
          <Button icon="trash" disabled={shown.length === 0} onClick={() => void clearHistory(gameId, game?.name)}>
            {game ? t("Clear this game's history") : t("Clear history")}
          </Button>
        </div>
      </div>

      <div className="stat-row">
        <Stat label={t("Total playtime")} value={playtime(stats.total)} />
        <Stat label={t("Last 7 days")} value={playtime(stats.week)} />
        <Stat label={t("Last played")} value={stats.last ? timeAgo(stats.last) : t("Never")} />
        {game ? (
          <Stat label={t("Average session")} value={stats.avg ? playtime(stats.avg) : "—"} sub={stats.longest ? t("Longest {time}", { time: playtime(stats.longest) }) : undefined} />
        ) : (
          <Stat label={t("Sessions recorded")} value={String(shown.length)} />
        )}
      </div>

      {game && game.importedPlaytimeSecs > 0 ? (
        <p className="activity-note faint">
          <Icon name="info" size={14} />
          {t("Includes {time} recorded by {store}, also from before you used LAMA. Sessions are only listed for games started from LAMA.", {
            time: playtime(game.importedPlaytimeSecs),
            store: PLATFORM_LABELS[game.platform],
          })}
        </p>
      ) : !game && games.some((g) => g.importedPlaytimeSecs > 0) ? (
        <p className="activity-note faint">
          <Icon name="info" size={14} />
          {t("Total playtime includes time Steam and GOG Galaxy recorded before you used LAMA.")}
        </p>
      ) : null}

      {!game && sessions && sessions.length > 0 && <WeeklyRecap sessions={sessions} />}

      <div className="activity-grid">
        <section className="panel" aria-label={t("Recent sessions")}>
          <h2 className="section-title">{game ? t("Sessions of {name}", { name: game.name }) : t("Recent sessions")}</h2>
          {sessions === null ? (
            <p className="faint">{t("Loading…")}</p>
          ) : shown.length === 0 ? (
            <EmptyState
              icon="activity"
              title={t("No sessions yet")}
              text={t("Each time you play a game from LAMA, the session appears here when the game closes: when you played, for how long, with which profile and which apps LAMA started.")}
            />
          ) : (
            <div className="session-days">
              {groups.map((g) => (
                <div key={g.label} className="session-day">
                  <h3 className="session-day-label">{g.label}</h3>
                  <ul className="sessions">
                    {g.items.map((s) => (
                      <SessionRow key={s.id} s={s} game={games.find((x) => x.id === s.gameId)} showGame={!game} showArtwork={showArtwork} />
                    ))}
                  </ul>
                </div>
              ))}
              {shown.length > 300 && <p className="faint small">{t("Showing the newest 300 sessions.")}</p>}
            </div>
          )}
        </section>

        <section className="panel" aria-label={t("Most played")}>
          <h2 className="section-title">{t("Most played")}</h2>
          {top.length === 0 ? (
            <p className="faint">{t("Playtime appears here once you've played a game from LAMA.")}</p>
          ) : (
            <ol className="top-games">
              {top.map((g) => (
                <li key={g.id}>
                  <button
                    type="button"
                    className={`top-game ${g.id === gameId ? "is-active" : ""}`}
                    onClick={() => setState({ activityGameId: g.id === gameId ? null : g.id })}
                    title={g.id === gameId ? t("Show all games") : t("Show {name}", { name: g.name })}
                  >
                    <span className="top-game-text">
                      <span className="truncate">{g.name}</span>
                      <span className="faint">{playtime(g.playtimeSecs)}</span>
                    </span>
                    <span className="bar" aria-hidden="true">
                      <span style={{ width: `${Math.max(3, (g.playtimeSecs / top[0].playtimeSecs) * 100)}%` }} />
                    </span>
                  </button>
                </li>
              ))}
            </ol>
          )}
          {game && (
            <div className="activity-game-actions">
              <Button variant="primary" icon="play" onClick={() => void launchGame(game)}>
{t("Play {name}", { name: game.name })}
</Button>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="stat">
      <span className="stat-label faint">{label}</span>
      <strong className="stat-value truncate">{value}</strong>
      {sub && <span className="faint small">{sub}</span>}
    </div>
  );
}

function SessionRow({ s, game, showGame, showArtwork }: { s: Session; game?: Game; showGame: boolean; showArtwork: boolean }) {
  const tracked = s.durationSecs !== null;
  return (
    <li className="session">
      {showGame &&
        (game ? (
          <GameArt game={game} showArtwork={showArtwork} className="session-art" />
        ) : (
          <span className="session-art session-art-none" aria-hidden="true">
            <Icon name="gamepad" size={16} />
          </span>
        ))}
      <div className="session-text">
        {showGame && <strong className="truncate">{s.gameName}</strong>}
        <span className="faint small truncate">
          {tracked && s.endedAt ? `${time(s.startedAt)}–${time(s.endedAt)}` : t("Started {time}", { time: time(s.startedAt) })}
          {s.profileName && ` · ${s.profileName}`}
          {s.apps.length > 0 && t(" · Started {join}", { join: s.apps.join(", ") })}
        </span>
      </div>
      <span className={`session-duration ${tracked ? "" : "faint"}`} title={UNTRACKED[s.outcome] || undefined}>
        {tracked ? playtime(s.durationSecs ?? 0) : t("Not tracked")}
      </span>
    </li>
  );
}

/** Monday 00:00 of the week `weeksAgo` weeks back, local time. */
function weekStart(weeksAgo: number) {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7) - 7 * weeksAgo);
  return d.getTime();
}

/** This week (since Monday) against last week: time, top game, longest session. */
function WeeklyRecap({ sessions }: { sessions: Session[] }) {
  const r = useMemo(() => {
    const thisStart = weekStart(0);
    const lastStart = weekStart(1);
    const tracked = sessions.filter((s) => s.durationSecs !== null);
    const now = tracked.filter((s) => s.startedAt >= thisStart);
    const before = tracked.filter((s) => s.startedAt >= lastStart && s.startedAt < thisStart);
    const sum = (xs: Session[]) => xs.reduce((a, s) => a + (s.durationSecs ?? 0), 0);
    const byGame = new Map<string, number>();
    for (const s of now) byGame.set(s.gameName, (byGame.get(s.gameName) ?? 0) + (s.durationSecs ?? 0));
    const top = [...byGame.entries()].sort((a, b) => b[1] - a[1])[0];
    const longest = now.reduce<Session | null>((a, s) => ((s.durationSecs ?? 0) > (a?.durationSecs ?? 0) ? s : a), null);
    const days = new Set(now.map((s) => new Date(s.startedAt).toDateString())).size;
    return { total: sum(now), last: sum(before), top, longest, days, count: now.length };
  }, [sessions]);

  const diff = r.total - r.last;
  const compare =
    r.last === 0
      ? r.total > 0
        ? t("Nothing recorded last week.")
        : ""
      : Math.abs(diff) < 60
        ? t("About the same as last week.")
        : diff > 0
          ? t("{time} more than last week ({last}).", { time: playtime(Math.abs(diff)), last: playtime(r.last) })
          : t("{time} less than last week ({last}).", { time: playtime(Math.abs(diff)), last: playtime(r.last) });

  return (
    <section className="panel recap" aria-label={t("This week")}>
      <h2 className="section-title">{t("This week")}</h2>
      {r.count === 0 ? (
        <p className="faint">
{t("No games played since Monday.")}{r.last > 0 ? t(" Last week: {playtime}.", { playtime: playtime(r.last) }) : ""}
        </p>
      ) : (
        <div className="recap-body">
          <div className="recap-main">
            <strong className="stat-value">{playtime(r.total)}</strong>
            <span className="faint small">
              {tp(r.count, "{count} session", "{count} sessions")} · {tp(r.days, "{count} day", "{count} days")}
              {compare && ` · ${compare}`}
            </span>
          </div>
          <div className="recap-facts">
            {r.top && (
              <div>
                <span className="faint small">{t("Most played")}</span>
                <strong className="truncate" title={r.top[0]}>
                  {r.top[0]}
                </strong>
                <span className="faint small">{playtime(r.top[1])}</span>
              </div>
            )}
            {r.longest && (
              <div>
                <span className="faint small">{t("Longest session")}</span>
                <strong className="truncate" title={r.longest.gameName}>
                  {r.longest.gameName}
                </strong>
                <span className="faint small">
                  {playtime(r.longest.durationSecs ?? 0)} · {dayLabel(r.longest.startedAt)}
                </span>
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
