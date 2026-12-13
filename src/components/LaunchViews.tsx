// Launch overview (what Play will start, with checks) and launch details
// (what happened, for troubleshooting).
import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../api/client";
import type { AppPreview, Check, LaunchStatus, LaunchStep, TrackedApp } from "../api/types";
import { confirmLaunch, notify, openProfile, previewLaunch } from "../store/actions";
import { setState, useStore } from "../store/store";
import { Button, Select } from "./Controls";
import { Icon } from "./Icon";
import { Modal } from "./Overlays";
import { StepIcon } from "./Shell";

import { locale, t, tp } from "../i18n";
function CheckList({ checks }: { checks: Check[] }) {
  if (checks.length === 0) return null;
  return (
    <ul className="checks">
      {checks.map((c, i) => (
        <li key={i} className={`check check-${c.level}`}>
          <Icon name={c.level === "info" ? "info" : "alert"} size={15} />
          <div>
            <div>{c.text}</div>
            {c.hint && <div className="faint">{c.hint}</div>}
          </div>
        </li>
      ))}
    </ul>
  );
}

function appNote(a: AppPreview): string {
  if (!a.enabled) return t("Turned off in this profile");
  if (a.state === "running") return t("Already running");
  if (a.state === "problem") return a.message ?? "Problem";
  return a.delayMs > 0 ? t("Starts after {seconds} s", { seconds: (Math.round(a.delayMs / 100) / 10).toLocaleString(locale()) }) : t("Starts");
}

export function LaunchDialog() {
  const preview = useStore((s) => s.launchDialog);
  const game = useStore((s) => (preview ? s.games.find((g) => g.id === preview.gameId) : undefined));
  const profiles = useStore((s) => s.profiles);
  const [skip, setSkip] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => setSkip([]), [preview?.gameId, preview?.profileId]);

  const options = useMemo(() => {
    if (!game) return [];
    const ids = new Set(game.profileIds);
    if (preview?.profileId != null) ids.add(preview.profileId);
    const list = profiles.filter((p) => ids.has(p.id) && p.enabled).map((p) => ({ value: p.id, label: p.name }));
    return [{ value: 0, label: t("No profile") }, ...list];
  }, [game, profiles, preview?.profileId]);

  if (!preview || !game) return null;
  const close = () => setState({ launchDialog: null });
  const errors = preview.checks.some((c) => c.level === "error");
  const warnings = preview.checks.some((c) => c.level === "warning") || preview.apps.some((a) => a.enabled && a.state === "problem");
  const starting = preview.apps.filter((a) => a.enabled && a.state === "ready" && !(a.id != null && skip.includes(a.id)));

  return (
    <Modal
      title={t("Play {name}", { name: game.name })}
      onClose={close}
      width={540}
      footer={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            variant="primary"
            icon="play"
            disabled={errors || busy}
            onClick={async () => {
              setBusy(true);
              await confirmLaunch(game.id, preview.profileId, skip);
              setBusy(false);
            }}
          >
            {warnings ? t("Play anyway") : t("Play")}
          </Button>
        </>
      }
    >
      <div className="launch-overview">
        {options.length > 1 ? (
          <>
            <div className="launch-row">
              <span className="muted">{t("Profile")}</span>
              <Select<number>
                label={t("Profile")}
                value={preview.profileId ?? 0}
                options={options}
                onChange={(v) => void previewLaunch(game.id, v === 0 ? null : v)}
              />
            </div>
            {preview.autoReason && (
              <p className="faint small launch-auto">
                <Icon name="zap" size={13} />{" "}{preview.autoReason}
</p>
            )}
          </>
        ) : (
          <p className="muted">
{t("No profile is set up for this game, so only the game starts.")}{" "}
            <button type="button" className="link" onClick={() => { close(); void openProfile(null); }}>
{t("Set up a profile")}
</button>
          </p>
        )}

        {preview.apps.length > 0 && (
          <section>
            <h3 className="section-label">{t("Apps")}</h3>
            <ul className="launch-apps">
              {preview.apps.map((a, i) => {
                const selectable = a.enabled && a.state === "ready" && a.id != null;
                const on = a.enabled && !(a.id != null && skip.includes(a.id));
                return (
                  <li key={a.id ?? i} className={`launch-app is-${a.enabled ? a.state : "off"}`}>
                    <label>
                      <input
                        type="checkbox"
                        checked={on && a.state !== "problem"}
                        disabled={!selectable}
                        onChange={(e) =>
                          setSkip((s) => (e.target.checked ? s.filter((x) => x !== a.id) : [...s, a.id!]))
                        }
                      />
                      <span className="truncate">{a.name}</span>
                    </label>
                    <span className={`launch-app-note ${a.state === "problem" && a.enabled ? "is-warn" : "faint"}`}>{appNote(a)}</span>
                  </li>
                );
              })}
            </ul>
            <p className="faint small">
              {starting.length === 0 ? t("No apps will be started.") : tp(starting.length, "{count} app will be started before the game.", "{count} apps will be started before the game.")}{" "}
{t("Apps that are already running are never started twice.")}
              {preview.closeAppsOnExit && " " + t("The apps are closed when the game exits, also ones that were already running, unless another game or running profile still uses them.")}
            </p>
          </section>
        )}

        <CheckList checks={preview.checks} />
      </div>
    </Modal>
  );
}

const RESULT_LABELS: Record<LaunchStep["result"], string> = {
  pending: t("Not reached"),
  starting: t("Starting…"),
  started: t("Started"),
  alreadyRunning: t("Already running"),
  failed: t("Failed"),
};

const STATE_LABELS: Record<LaunchStatus["state"], string> = {
  launching: t("Starting apps"),
  waitingForGame: t("Waiting for the game"),
  running: t("Running"),
  launched: t("Started"),
  notDetected: t("Started, but not detected"),
  closed: t("Closed"),
  failed: t("Failed"),
};

function technicalText(r: LaunchStatus): string {
  const lines = [
    `Game: ${r.gameName} (id ${r.gameId})`,
    `Profile: ${r.profileName ?? "none"}`,
    `State: ${r.state}`,
    `Started: ${new Date(r.startedAt).toLocaleString(locale())}`,
  ];
  if (r.runningSince) lines.push(t("Running since: {toLocaleString}", { toLocaleString: new Date(r.runningSince).toLocaleString(locale()) }));
  if (r.finishedAt) lines.push(t("Finished: {toLocaleString}", { toLocaleString: new Date(r.finishedAt).toLocaleString(locale()) }));
  if (r.message) lines.push(t("Message: {message}", { message: r.message }));
  r.steps.forEach((s) => {
    lines.push(`- ${s.isGame ? "Game" : "App"} "${s.name}": ${s.result}${s.message ? ` - ${s.message}` : ""}${s.detail ? ` [${s.detail}]` : ""}`);
  });
  return lines.join("\n");
}

export function LaunchReport() {
  const gameId = useStore((s) => s.reportGameId);
  const live = useStore((s) => (gameId != null ? s.launches[gameId] : undefined));
  const game = useStore((s) => s.games.find((g) => g.id === gameId));
  const games = useStore((s) => s.games);
  const profiles = useStore((s) => s.profiles);
  const [report, setReport] = useState<LaunchStatus | null | undefined>(undefined);
  const [apps, setApps] = useState<TrackedApp[]>([]);

  useEffect(() => {
    if (gameId == null) return;
    let alive = true;
    // Re-read whenever the live status changes (and once it has finished).
    Promise.all([api.getLaunchReport(gameId), api.listTrackedApps()])
      .then(([r, a]) => {
        if (!alive) return;
        setReport(r);
        setApps(a.filter((x) => x.requestedBy.some((q) => q.kind === "game" && q.id === gameId)));
      })
      .catch((e) => alive && notify("error", errorText(e)));
    return () => {
      alive = false;
    };
  }, [gameId, live?.state, live?.steps]);

  if (gameId == null) return null;
  const close = () => {
    setState({ reportGameId: null });
    setReport(undefined);
  };
  const r = report;
  return (
    <Modal
      title={t("Launch details: {x}", { x: game?.name ?? r?.gameName ?? t("Game") })}
      onClose={close}
      width={560}
      footer={
        <>
          {r && (
            <Button
              icon="copy"
              onClick={() =>
                navigator.clipboard.writeText(technicalText(r)).then(
                  () => notify("success", t("Launch details copied.")),
                  () => notify("error", t("Could not copy to the clipboard.")),
                )
              }
            >
{t("Copy details")}
</Button>
          )}
          <Button variant="primary" onClick={close}>
{t("Close")}
</Button>
        </>
      }
    >
      {r === undefined ? (
        <p className="muted">{t("Loading…")}</p>
      ) : r === null ? (
        <p className="muted">{t("LAMA has not launched this game since LAMA was started.")}</p>
      ) : (
        <div className="launch-report">
          <div className="report-head">
            <span className={`np-state np-${r.state}`} />
            <strong>{STATE_LABELS[r.state]}</strong>
            <span className="faint">
              {new Date(r.startedAt).toLocaleString(locale())}
              {r.profileName ? ` · ${r.profileName}` : t(" · No profile")}
            </span>
          </div>
          {r.message && (
            <div className={`check ${r.state === "failed" ? "check-error" : "check-warning"}`}>
              <Icon name="alert" size={15} />
              <div>
                <div>{r.message}</div>
                {r.hint && <div className="faint">{r.hint}</div>}
              </div>
            </div>
          )}
          <h3 className="section-label">{t("What LAMA did")}</h3>
          {r.storeNote && <p className="small">{r.storeNote}</p>}
          {!r.steps.some((s) => !s.isGame) && (
            <p className="faint small">
{t("LAMA started only the game, no other apps. If an app such as Discord opened anyway, the game, its store app or the app's own settings started it.")}
</p>
          )}
          <ol className="report-steps">
            {r.steps.map((s, i) => (
              <li key={i} className={`step step-${s.result}`}>
                <StepIcon result={s.result} />
                <div className="report-step-text">
                  <div>
                    {s.isGame ? t("Start the game") : t("Start {name}", { name: s.name })}
                    <span className="faint"> · {RESULT_LABELS[s.result]}</span>
                  </div>
                  {s.message && s.result !== "started" && s.message !== RESULT_LABELS[s.result] && <div className="muted small">{s.message}</div>}
                  {s.hint && <div className="faint small">{s.hint}</div>}
                </div>
              </li>
            ))}
          </ol>
          {apps.length > 0 && (
            <>
              <h3 className="section-label">{t("Apps in use for this game")}</h3>
              <ul className="report-apps">
                {apps.map((a, i) => {
                  const others = a.requestedBy
                    .filter((q) => !(q.kind === "game" && q.id === gameId))
                    .map((q) => (q.kind === "game" ? games.find((g) => g.id === q.id)?.name ?? t("another game") : t("the profile {name}", { name: profiles.find((p) => p.id === q.id)?.name ?? "" }).trim()));
                  return (
                    <li key={i}>
                      <span className="truncate">{a.name}</span>
                      <span className="faint small">
                        {a.startedByLama ? t("Started by LAMA") : t("Was already running")}
                        {others.length > 0 ? t(" · also used by {join}", { join: others.join(", ") }) : ""}
                        {!a.running ? t(" · no longer running") : ""}
                      </span>
                    </li>
                  );
                })}
              </ul>
            </>
          )}
          <details className="report-tech">
            <summary>{t("Technical details")}</summary>
            <pre>{technicalText(r)}</pre>
          </details>
        </div>
      )}
    </Modal>
  );
}
