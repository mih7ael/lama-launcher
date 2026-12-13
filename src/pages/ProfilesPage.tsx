import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../api/client";
import type { AppCandidate, AutoRule, Companion, EnvVar, Game, GamePriority, LaunchStep, Profile, ProfileKind } from "../api/types";
import { Button, EmptyState, Field, IconButton, PathInput, Select, Toggle } from "../components/Controls";
import { GameArt } from "../components/GameViews";
import { Icon, type IconName } from "../components/Icon";
import { MenuButton, Modal, type MenuItem } from "../components/Overlays";
import { StepIcon } from "../components/Shell";
import { KIND_LABEL, TransferMenu } from "../components/TransferDialogs";
import { PLATFORM_LABELS, fileName } from "../lib/format";
import { pickExecutable, pickFolder } from "../lib/pickers";
import { confirmAction, createDesktopShortcut, notify, notifyError, playWithProfile, startProfileApps, stopProfileApps } from "../store/actions";
import { getState, setState, useStore } from "../store/store";

import { t, tp } from "../i18n";
export type DraftCompanion = Companion & { key: string };
interface Draft {
  kind: ProfileKind;
  name: string;
  enabled: boolean;
  closeAppsOnExit: boolean;
  companions: DraftCompanion[];
  gameArgs: string;
  gameWorkingDir: string;
  gameEnv: EnvVar[];
  notes: string;
  gameIds: number[];
  autoRules: AutoRule[];
  priority: GamePriority;
  gameDelayMs: number;
}

let keySeq = 0;
export const newKey = () => `c${++keySeq}`;

function toDraft(p: Profile, gameIds: number[]): Draft {
  return {
    kind: p.kind,
    name: p.name,
    enabled: p.enabled,
    closeAppsOnExit: p.closeAppsOnExit,
    companions: p.companions.map((c) => ({ ...c, key: newKey() })),
    gameArgs: p.gameArgs,
    gameWorkingDir: p.gameWorkingDir ?? "",
    gameEnv: p.gameEnv.map((v) => ({ ...v })),
    notes: p.notes,
    gameIds,
    autoRules: p.autoRules.map((r) => ({ ...r })),
    priority: p.priority,
    gameDelayMs: p.gameDelayMs,
  };
}

/** What gets saved. Sections hidden by the profile type are left out. */
function strip(d: Draft) {
  const game = d.kind !== "apps";
  return {
    kind: d.kind,
    name: d.name,
    enabled: d.enabled,
    closeAppsOnExit: d.closeAppsOnExit,
    companions: d.companions.map(({ key: _key, ...c }) => c),
    gameArgs: game ? d.gameArgs : "",
    gameWorkingDir: game ? d.gameWorkingDir.trim() || null : null,
    gameEnv: game ? d.gameEnv : [],
    notes: d.notes,
    gameIds: game ? [...d.gameIds].sort((a, b) => a - b) : [],
    autoRules: game ? d.autoRules : [],
    priority: game ? d.priority : ("normal" as GamePriority),
    gameDelayMs: game ? d.gameDelayMs : 0,
  };
}

const usesProfile = (g: Game, id: number) => g.profileIds.includes(id);

const byName = (a: Profile, b: Profile) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" });

const KINDS: { kind: ProfileKind; icon: IconName; title: string; text: string }[] = [
  { kind: "apps", icon: "app", title: t("Apps only"), text: t("Start apps such as Discord, Spotify, OBS or FACEIT, without a game.") },
  { kind: "gameApps", icon: "gamepad", title: t("Game + apps"), text: t("Start a game with its launch options, plus any apps you use while playing. Apps are optional.") },
];

async function createProfile(kind: ProfileKind) {
  const names = new Set(getState().profiles.map((p) => p.name.toLowerCase()));
  let name = t("New profile");
  for (let i = 2; names.has(name.toLowerCase()); i++) name = t("New profile {number}", { number: i });
  try {
    const p = await api.createProfile(name, kind);
    setState((s) => ({ profiles: [...s.profiles, p].sort(byName), selectedProfileId: p.id, profileMode: "edit" }));
  } catch (e) {
    notifyError(e);
  }
}

async function duplicateProfile(profile: Profile) {
  try {
    const p = await api.duplicateProfile(profile.id);
    setState((s) => ({ profiles: [...s.profiles, p].sort(byName), selectedProfileId: p.id, profileMode: "view", editorDirty: false }));
    notify("success", t("Created \"{name}\".", { name: p.name }));
  } catch (e) {
    notifyError(e);
  }
}

/** Delete a profile after confirmation. Games that used it keep working without apps. */
async function deleteProfile(profile: Profile) {
  const used = getState().games.filter((g) => usesProfile(g, profile.id)).length;
  const ok = await confirmAction({
    title: t("Delete \"{name}\"?", { name: profile.name }),
    message: used
      ? tp(used, "{count} game uses this profile. It switches to another of its profiles, or launches without one. The apps and games themselves are not affected.", "{count} games use this profile. They switch to another of their profiles, or launch without one. The apps and games themselves are not affected.")
      : t("The apps and games themselves are not affected."),
    confirmLabel: t("Delete profile"),
  });
  if (!ok) return;
  try {
    const updatedGames = await api.deleteProfile(profile.id);
    setState((s) => ({
      profiles: s.profiles.filter((p) => p.id !== profile.id),
      games: updatedGames,
      selectedProfileId: null,
      profileMode: "view",
      editorDirty: false,
    }));
    notify("info", t("\"{name}\" was deleted.", { name: profile.name }));
  } catch (e) {
    notifyError(e);
  }
}

async function leaveEditor(): Promise<boolean> {
  if (!getState().editorDirty) return true;
  return confirmAction({ title: t("Discard changes?"), message: t("This profile has unsaved changes."), confirmLabel: t("Discard") });
}

function profileMenu(p: Profile): (MenuItem | "separator")[] {
  return [
    { label: t("Edit"), icon: "edit", onSelect: () => setState({ selectedProfileId: p.id, profileMode: "edit" }) },
    { label: t("Duplicate"), icon: "copy", onSelect: () => void duplicateProfile(p) },
    // A shortcut starts the profile's apps; game profiles start with their game.
    ...(p.kind === "apps" ? [{ label: t("Add desktop shortcut"), icon: "monitor" as const, onSelect: () => void createDesktopShortcut("profile", p.id) }] : []),
    "separator",
    { label: t("Delete"), icon: "trash", danger: true, onSelect: () => void deleteProfile(p) },
  ];
}

const appCount = (n: number) => tp(n, "{count} app", "{count} apps");
const gameCount = (n: number) => tp(n, "{count} game", "{count} games");

function NewProfileDialog({ onClose }: { onClose: () => void }) {
  return (
    <Modal title={t("New profile")} onClose={onClose} width={560}>
      <p className="muted modal-intro">{t("What should this profile start? You can change it later.")}</p>
      <div className="kind-choices">
        {KINDS.map((k) => (
          <button
            key={k.kind}
            type="button"
            className="kind-choice"
            onClick={() => {
              onClose();
              void createProfile(k.kind);
            }}
          >
            <span className="kind-choice-icon">
              <Icon name={k.icon} size={18} />
            </span>
            <span className="pick-text">
              <strong>{k.title}</strong>
              <span className="faint">{k.text}</span>
            </span>
          </button>
        ))}
      </div>
    </Modal>
  );
}

export function ProfilesPage() {
  const profiles = useStore((s) => s.profiles);
  const selectedId = useStore((s) => s.selectedProfileId);
  const mode = useStore((s) => s.profileMode);
  const games = useStore((s) => s.games);
  const [choosing, setChoosing] = useState(false);
  const selected = profiles.find((p) => p.id === selectedId);

  if (selected && mode === "edit") {
    return (
      <div className="page page-profiles">
        <ProfileEditor
          key={`${selected.id}:${selected.updatedAt}`}
          profile={selected}
          gameIds={games.filter((g) => usesProfile(g, selected.id)).map((g) => g.id)}
        />
      </div>
    );
  }
  if (selected) {
    return (
      <div className="page">
        <ProfileDetails profile={selected} />
      </div>
    );
  }

  const newButton = (
    <Button variant="primary" icon="plus" onClick={() => setChoosing(true)}>
      {profiles.length === 0 ? t("Create a profile") : t("New profile")}
    </Button>
  );

  return (
    <div className="page">
      <div className="page-head">
        <h1>
{t("Profiles")}{profiles.length > 0 && <span className="count">{profiles.length}</span>}
        </h1>
        <div className="page-actions">
          <TransferMenu />
          {profiles.length > 0 && newButton}
        </div>
      </div>
      {profiles.length === 0 ? (
        <EmptyState
          icon="profiles"
          title={t("Launch your whole setup with one click")}
          text={t("A profile can start apps on their own (Discord, Spotify, OBS), a game together with its apps, or a game with its own launch options. Apps that are already running are never started twice.")}
        >
          {newButton}
        </EmptyState>
      ) : (
        <div className="profile-cards">
          {profiles.map((p) => (
            <ProfileCard key={p.id} profile={p} games={games.filter((g) => usesProfile(g, p.id))} />
          ))}
        </div>
      )}
      {choosing && <NewProfileDialog onClose={() => setChoosing(false)} />}
    </div>
  );
}

/** Start/Stop (apps only) or Play (with a game) for a profile. */
function ProfileAction({ profile: p, games, compact = false }: { profile: Profile; games: Game[]; compact?: boolean }) {
  const run = useStore((s) => s.profileRuns[p.id]);
  const launches = useStore((s) => s.launches);
  const [busy, setBusy] = useState(false);
  const enabledApps = p.companions.filter((c) => c.enabled).length;

  if (p.kind === "apps") {
    const toggle = async () => {
      setBusy(true);
      if (run) await stopProfileApps(p.id, p.name);
      else await startProfileApps(p.id);
      setBusy(false);
    };
    const blocked = !p.enabled ? t("This profile is turned off") : enabledApps === 0 ? t("Add an app first") : undefined;
    return (
      <Button
        variant={run ? "secondary" : "primary"}
        icon={run ? "x" : "play"}
        busy={busy || run?.state === "starting"}
        disabled={!run && !!blocked}
        title={run ? t("Stop this profile. Its apps are closed if the profile is set to.") : blocked}
        onClick={() => void toggle()}
      >
        {run ? t("Stop") : compact ? t("Start") : t("Start apps")}
      </Button>
    );
  }

  const playable = games.filter((g) => !launches[g.id]);
  const blocked = !p.enabled ? t("This profile is turned off") : games.length === 0 ? t("Choose a game for this profile first") : playable.length === 0 ? t("Already running") : undefined;
  if (games.length > 1 && !blocked) {
    return (
      <MenuButton
        icon="play"
        label={t("Choose a game to play with {name}", { name: p.name })}
        text={t("Play")}
        className="btn btn-primary play-menu"
        items={playable.map((g) => ({ label: g.name, icon: "gamepad" as IconName, onSelect: () => void playWithProfile(g, p.id) }))}
      />
    );
  }
  return (
    <Button variant="primary" icon="play" disabled={!!blocked} title={blocked ?? t("Play {name} with this profile", { name: games[0]?.name })} onClick={() => void playWithProfile(games[0], p.id)}>
{t("Play")}
</Button>
  );
}

function ProfileCard({ profile: p, games }: { profile: Profile; games: Game[] }) {
  const apps = p.companions.filter((c) => c.enabled);
  const run = useStore((s) => s.profileRuns[p.id]);
  const open = () => setState({ selectedProfileId: p.id, profileMode: "view" });
  const stop = (e: React.SyntheticEvent) => e.stopPropagation();
  const summary = [KIND_LABEL[p.kind], p.kind === "apps" || apps.length ? appCount(apps.length) : null, p.kind !== "apps" ? gameCount(games.length) : null]
    .filter(Boolean)
    .join(" · ");
  return (
    <article
      className={`profile-card ${p.enabled ? "" : "is-off"} ${run ? "is-active" : ""}`}
      role="button"
      tabIndex={0}
      aria-label={t("{name}: view details", { name: p.name })}
      onClick={open}
      onKeyDown={(e) => {
        if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
          e.preventDefault();
          open();
        }
      }}
    >
      <div className="profile-card-head">
        <span className="profile-card-icon">
          <Icon name={KINDS.find((k) => k.kind === p.kind)!.icon} size={18} />
        </span>
        <div className="profile-card-title">
          <h3 className="truncate" title={p.name}>
            {p.name}
          </h3>
          <span className="faint truncate">{summary}</span>
        </div>
        {!p.enabled && <span className="badge">{t("Off")}</span>}
        {run && <span className="badge badge-on">{run.state === "running" ? t("Running") : t("Starting")}</span>}
        <span onClick={stop} onKeyDown={stop}>
          <MenuButton items={profileMenu(p)} label={t("Actions for {name}", { name: p.name })} />
        </span>
      </div>
      <div className="profile-card-apps">
        {apps.length === 0 && games.length > 0 ? (
          // A game profile without apps: show its games instead.
          <>
            {games.slice(0, 3).map((g) => (
              <span key={g.id} className="tag tag-static truncate">
                {g.name}
              </span>
            ))}
            {games.length > 3 && <span className="faint">+{games.length - 3}{" "}{t("more")}</span>}
          </>
        ) : apps.length === 0 ? (
          <span className="faint">{p.kind === "apps" ? t("No apps yet") : t("No apps or games yet")}</span>
        ) : (
          <>
            {apps.slice(0, 4).map((c) => (
              <span key={c.id ?? c.name} className="tag tag-static truncate">
                {c.name}
              </span>
            ))}
            {apps.length > 4 && <span className="faint">+{apps.length - 4}{" "}{t("more")}</span>}
          </>
        )}
      </div>
      <div className="profile-card-foot">
        <span className="faint truncate">
          {p.closeAppsOnExit && apps.length > 0 ? (p.kind === "apps" ? t("Closes its apps when stopped") : t("Closes its apps when the game exits")) : ""}
        </span>
        <span onClick={stop} onKeyDown={stop}>
          <ProfileAction profile={p} games={games} compact />
        </span>
      </div>
    </article>
  );
}

const PRIORITY_LABEL: Record<GamePriority, string> = { normal: t("Normal"), aboveNormal: t("Above normal"), high: t("High") };
const DAY_SHORT = [t("Mon"), t("Tue"), t("Wed"), t("Thu"), t("Fri"), t("Sat"), t("Sun")];

function minutes(m: number) {
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
}

function ruleText(r: AutoRule, profiles: Profile[]): string {
  if (r.kind === "profileRunning") return t("While \"{x}\" is running", { x: profiles.find((p) => p.id === r.profileId)?.name ?? "a deleted profile" });
  const days = r.days.length === 7 ? t("Every day") : r.days.map((d) => DAY_SHORT[d]).join(", ");
  return r.from === r.to ? days : `${days}, ${minutes(r.from)}–${minutes(r.to)}`;
}

/** Read-only overview of a profile. Editing happens in the editor. */
function ProfileDetails({ profile: p }: { profile: Profile }) {
  const allGames = useStore((s) => s.games);
  const profiles = useStore((s) => s.profiles);
  const run = useStore((s) => s.profileRuns[p.id]);
  const games = useMemo(() => allGames.filter((g) => usesProfile(g, p.id)), [allGames, p.id]);
  const showArtwork = useStore((s) => s.settings?.showArtwork ?? true);
  const enabledApps = p.companions.filter((c) => c.enabled).length;
  const hasGame = p.kind !== "apps";
  const options = hasGame && (p.gameArgs || p.gameWorkingDir || p.gameEnv.length > 0 || p.priority !== "normal" || p.gameDelayMs > 0);

  return (
    <section className="profile-details" aria-label={t("Profile {name}", { name: p.name })}>
      <div className="details-head">
        <IconButton icon="arrowLeft" label={t("Back to profiles")} onClick={() => setState({ selectedProfileId: null })} />
        <div className="details-title">
          <h1 className="truncate">{p.name}</h1>
          <span className="badge">{KIND_LABEL[p.kind]}</span>
          {!p.enabled && <span className="badge">{t("Off")}</span>}
        </div>
        <div className="page-actions">
          {p.kind === "gameApps" && (
            <Button
              icon="app"
              disabled={!!run || enabledApps === 0 || !p.enabled}
              title={run ? t("The apps are running") : enabledApps === 0 ? t("Add an app first") : t("Start this profile's apps now, without a game")}
              onClick={() => void startProfileApps(p.id)}
            >
{t("Start apps only")}
</Button>
          )}
          {p.kind === "gameApps" && run && (
            <Button icon="x" onClick={() => void stopProfileApps(p.id, p.name)}>
{t("Stop apps")}
</Button>
          )}
          <ProfileAction profile={p} games={games} />
          <Button icon="edit" onClick={() => setState({ profileMode: "edit" })}>
{t("Edit")}
</Button>
          <MenuButton items={profileMenu(p).filter((m) => m === "separator" || m.label !== t("Edit"))} label={t("More actions for {name}", { name: p.name })} />
        </div>
      </div>

      {run && <RunResult steps={run.steps} running={run.state === "running"} />}

      <div className="details-grid">
        <div className="panel">
          <h2 className="section-title">{p.kind === "apps" ? t("Apps to start") : t("Apps that start with the game")}</h2>
          {p.companions.length === 0 ? (
            <p className="faint">{t("This profile has no apps yet.")}</p>
          ) : (
            <ol className="details-apps">
              {p.companions.map((c, i) => (
                <li key={c.id ?? i} className={c.enabled ? "" : "is-off"}>
                  <span className="companion-index faint">{i + 1}</span>
                  <span className="details-app-text">
                    <strong className="truncate">{c.name}</strong>
                    <span className="faint truncate mono" title={c.exePath}>
                      {c.exePath}
                    </span>
                  </span>
                  <span className="details-app-badges">
                    {!c.enabled && <span className="badge">{t("Off")}</span>}
                    {c.delayMs > 0 && (
                      <span className="badge" title={t("Delay before starting")}>
                        <Icon name="clock" size={12} /> {c.delayMs / 1000}s
                      </span>
                    )}
                    {p.closeAppsOnExit && c.enabled && <span className="badge">{c.keepOpen ? t("Stays open") : p.kind === "apps" ? t("Closes on stop") : t("Closes with game")}</span>}
                  </span>
                </li>
              ))}
            </ol>
          )}
          <p className="faint details-note">
            {p.closeAppsOnExit
              ? (p.kind === "apps" ? t("When you stop the profile, LAMA closes its apps, also ones that were already running, except those marked to stay open.") : t("When the game exits, LAMA closes this profile's apps, also ones that were already running, except those marked to stay open."))
              : p.kind === "apps"
                ? t("Apps keep running when you stop the profile.")
                : t("Apps keep running after the game exits.")}
          </p>
        </div>
      

        {hasGame && (
          <div className="panel">
            <h2 className="section-title">{t("Games using this profile")}</h2>
            {games.length === 0 ? (
              <p className="faint">{t("No games use this profile yet. Choose games in the editor.")}</p>
            ) : (
              <ul className="details-games">
                {games.map((g) => (
                  <li key={g.id}>
                    <GameArt game={g} showArtwork={showArtwork} className="row-art" />
                    <span className="details-app-text">
                      <strong className="truncate">{g.name}</strong>
                      <span className="faint">{PLATFORM_LABELS[g.platform]}</span>
                    </span>
                    {g.profileId === p.id && g.profileIds.length > 1 && <span className="badge">{t("Default")}</span>}
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}

        {options && (
          <div className="panel">
            <h2 className="section-title">{t("Game options")}</h2>
            <dl className="details-options">
              {p.gameArgs && (
                <>
                  <dt>{t("Extra arguments")}</dt>
                  <dd className="mono">{p.gameArgs}</dd>
                </>
              )}
              {p.gameWorkingDir && (
                <>
                  <dt>{t("Working folder")}</dt>
                  <dd className="mono">{p.gameWorkingDir}</dd>
                </>
              )}
              {p.gameEnv.length > 0 && (
                <>
                  <dt>{t("Environment")}</dt>
                  <dd className="mono">{p.gameEnv.map((v) => `${v.key}=${v.value}`).join("  ")}</dd>
                </>
              )}
              {p.priority !== "normal" && (
                <>
                  <dt>{t("Priority")}</dt>
                  <dd>{PRIORITY_LABEL[p.priority]}</dd>
                </>
              )}
              {p.gameDelayMs > 0 && (
                <>
                  <dt>{t("Wait before game")}</dt>
                  <dd>{p.gameDelayMs / 1000} s</dd>
                </>
              )}
            </dl>
          </div>
        )}

        {hasGame && p.autoRules.length > 0 && (
          <div className="panel">
            <h2 className="section-title">{t("Picked automatically")}</h2>
            <ul className="details-rules">
              {p.autoRules.map((r, i) => (
                <li key={i}>{ruleText(r, profiles)}</li>
              ))}
            </ul>
          </div>
        )}

        {p.notes && (
          <div className="panel">
            <h2 className="section-title">{t("Notes")}</h2>
            <p className="details-notes">{p.notes}</p>
          </div>
        )}
      </div>
    </section>
  );
}

function RunResult({ steps, running }: { steps: LaunchStep[]; running: boolean }) {
  return (
    <div className="test-result">
      <div className="test-result-head">
        <strong>{running ? t("Apps running") : t("Starting apps…")}</strong>
      </div>
      <ul className="steps">
        {steps.map((s, i) => (
          <li key={i} className={`step step-${s.result}`}>
            <StepIcon result={s.result} />
            <span>{s.name}</span>
            <span className="faint">{stepText(s)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function AutoRules({ rules, selfId, onChange }: { rules: AutoRule[]; selfId: number; onChange: (r: AutoRule[]) => void }) {
  const profiles = useStore((s) => s.profiles);
  const appProfiles = profiles.filter((p) => p.kind === "apps" && p.id !== selfId);
  const set = (i: number, r: AutoRule) => onChange(rules.map((x, j) => (j === i ? r : x)));
  const toTime = (v: string) => {
    const [h, m] = v.split(":").map(Number);
    return Math.min(1439, (h || 0) * 60 + (m || 0));
  };
  return (
    <div className="env-list">
      <div className="section-row">
        <div>
          <span className="field-label">{t("Use this profile automatically")}</span>
          <p className="faint small">{t("When you press Play on one of its games and a rule matches, LAMA uses this profile instead of the game's usual one.")}</p>
        </div>
        <MenuButton
          icon="plus"
          label={t("Add a rule")}
          text={t("Add rule")}
          className="btn"
          items={[
            { label: t("On certain days and times"), icon: "clock", onSelect: () => onChange([...rules, { kind: "schedule", days: [0, 1, 2, 3, 4], from: 18 * 60, to: 23 * 60 }]) },
            {
              label: t("While an apps profile is running"),
              icon: "profiles",
              disabled: appProfiles.length === 0,
              onSelect: () => appProfiles[0] && onChange([...rules, { kind: "profileRunning", profileId: appProfiles[0].id }]),
            },
          ]}
        />
      </div>
      {rules.length === 0 && <p className="faint small">{t("No rules.")}</p>}
      {rules.map((r, i) => (
        <div key={i} className="rule-line">
          {r.kind === "profileRunning" ? (
            <>
              <span className="faint">{t("While")}</span>
              <Select<number>
                label={t("Apps profile")}
                value={r.profileId}
                onChange={(v) => set(i, { ...r, profileId: v })}
                options={(appProfiles.some((p) => p.id === r.profileId) ? appProfiles : [...appProfiles, { id: r.profileId, name: "Deleted profile" } as Profile]).map((p) => ({ value: p.id, label: p.name }))}
              />
              <span className="faint">{t("is running")}</span>
            </>
          ) : (
            <>
              <div className="day-chips" role="group" aria-label={t("Days")}>
                {DAY_SHORT.map((d, di) => (
                  <button
                    key={d}
                    type="button"
                    className={`chip ${r.days.includes(di) ? "is-active" : ""}`}
                    aria-pressed={r.days.includes(di)}
                    onClick={() => set(i, { ...r, days: r.days.includes(di) ? r.days.filter((x) => x !== di) : [...r.days, di].sort() })}
                  >
                    {d}
                  </button>
                ))}
              </div>
              <span className="rule-times">
                <input type="time" className="input" aria-label={t("From")} value={minutes(r.from)} onChange={(e) => set(i, { ...r, from: toTime(e.target.value) })} />
                <span className="faint">{t("to")}</span>
                <input type="time" className="input" aria-label={t("To")} value={minutes(r.to)} onChange={(e) => set(i, { ...r, to: toTime(e.target.value) })} />
              </span>
            </>
          )}
          <IconButton icon="x" label={t("Remove rule")} onClick={() => onChange(rules.filter((_, j) => j !== i))} />
        </div>
      ))}
    </div>
  );
}

function ProfileEditor({ profile, gameIds }: { profile: Profile; gameIds: number[] }) {
  const games = useStore((s) => s.games);
  const [original, setOriginal] = useState(() => toDraft(profile, gameIds));
  const [draft, setDraft] = useState<Draft>(original);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [picker, setPicker] = useState<"apps" | "presets" | "games" | null>(null);

  const dirty = useMemo(() => JSON.stringify(strip(draft)) !== JSON.stringify(strip(original)), [draft, original]);
  useEffect(() => {
    setState({ editorDirty: dirty });
  }, [dirty]);
  useEffect(() => () => setState({ editorDirty: false }), []);

  const hasGame = draft.kind !== "apps";

  const update = (patch: Partial<Draft>) => setDraft((d) => ({ ...d, ...patch }));
  const updateCompanion = (key: string, patch: Partial<Companion>) =>
    setDraft((d) => ({ ...d, companions: d.companions.map((c) => (c.key === key ? { ...c, ...patch } : c)) }));
  const move = (index: number, dir: -1 | 1) =>
    setDraft((d) => {
      const list = [...d.companions];
      const j = index + dir;
      if (j < 0 || j >= list.length) return d;
      [list[index], list[j]] = [list[j], list[index]];
      return { ...d, companions: list };
    });

  const addCandidate = (c: AppCandidate) => {
    const key = newKey();
    setDraft((d) => ({
      ...d,
      companions: [
        ...d.companions,
        { key, id: null, name: c.name, exePath: c.exePath, args: c.args, workingDir: c.workingDir ?? null, enabled: true, delayMs: 0, keepOpen: false, detectName: c.detectName },
      ],
    }));
    setExpanded(key);
  };

  const browseApp = async () => {
    const p = await pickExecutable(t("Choose an app for this profile"));
    if (!p) return;
    try {
      addCandidate(await api.inspectExecutable(p));
    } catch (e) {
      notifyError(e);
    }
  };

  const save = async () => {
    // The type hides some sections; say what that removes before saving.
    const lost: string[] = [];
    if (!hasGame && draft.gameIds.length) lost.push(tp(draft.gameIds.length, "the link to {count} game", "the link to {count} games"));
    if (!hasGame && (draft.gameArgs.trim() || draft.gameWorkingDir.trim() || draft.gameEnv.length || draft.priority !== "normal" || draft.gameDelayMs || draft.autoRules.length))
      lost.push(t("the game options"));
    if (lost.length) {
      const ok = await confirmAction({
        title: t("Save as \"{x}\"?", { x: KIND_LABEL[draft.kind] }),
        message: t("This profile type doesn't use: {list}. These are removed from the profile when you save. The apps and games themselves are not affected.", { list: lost.join(", ") }),
        confirmLabel: t("Save"),
      });
      if (!ok) return;
    }
    setSaving(true);
    setError(null);
    try {
      const { profile: saved, games: updatedGames } = await api.saveProfile(profile.id, strip(draft));
      setOriginal(draft);
      setState((s) => ({
        profiles: s.profiles.map((p) => (p.id === saved.id ? saved : p)).sort(byName),
        games: updatedGames,
        editorDirty: false,
        profileMode: "view",
      }));
      notify("success", t("Profile \"{name}\" saved.", { name: saved.name }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  const close = async () => {
    if (await leaveEditor()) setState({ profileMode: "view", editorDirty: false });
  };

  const assigned = draft.gameIds.map((id) => games.find((g) => g.id === id)).filter((g) => !!g);

  return (
    <section className="editor" aria-label={t("Profile editor")}>
      <div className="editor-scroll">
        <div className="editor-head">
          <IconButton icon="arrowLeft" label={t("Back to profile details")} onClick={() => void close()} />
          <input
            className="input title-input"
            aria-label={t("Profile name")}
            value={draft.name}
            onChange={(e) => update({ name: e.target.value })}
            maxLength={120}
          />
          <label className="inline-toggle" title={t("A turned-off profile starts nothing")}>
            <Toggle checked={draft.enabled} onChange={(v) => update({ enabled: v })} label={t("Profile enabled")} />
            <span>{draft.enabled ? t("Enabled") : t("Off")}</span>
          </label>
          <div className="editor-head-actions">
            <MenuButton
              items={[
                { label: t("Duplicate"), icon: "copy", disabled: dirty, onSelect: () => void duplicateProfile(profile) },
                "separator",
                { label: t("Delete"), icon: "trash", danger: true, onSelect: () => void deleteProfile(profile) },
              ]}
              label={t("Actions for {name}", { name: profile.name })}
            />
          </div>
        </div>

        <div className="editor-section">
          <h2 className="section-title">{t("What this profile starts")}</h2>
          <div className="kind-tabs" role="radiogroup" aria-label={t("Profile type")}>
            {KINDS.map((k) => (
              <button
                key={k.kind}
                type="button"
                role="radio"
                aria-checked={draft.kind === k.kind}
                aria-label={`${k.title}: ${k.text}`}
                className={`kind-tab ${draft.kind === k.kind ? "is-active" : ""}`}
                onClick={() => update({ kind: k.kind })}
              >
                <Icon name={k.icon} size={16} />
                <span className="pick-text">
                  <strong>{k.title}</strong>
                  <span className="faint">{k.text}</span>
                </span>
              </button>
            ))}
          </div>
        </div>

        {hasGame && (
          <div className="editor-section">
            <div className="section-row">
              <div>
                <h2 className="section-title">{t("Games")}</h2>
                <p className="faint section-sub">{t("The same profile can be used with several games. A game can also have several profiles.")}</p>
              </div>
              <Button icon="edit" onClick={() => setPicker("games")}>
{t("Choose games…")}
</Button>
            </div>
            {assigned.length === 0 ? (
              <p className="faint">{t("No games yet. Choose the games this profile starts.")}</p>
            ) : (
              <div className="tag-list">
                {assigned.map((g) => (
                  <span key={g.id} className="tag">
                    {g.name}
                    <IconButton icon="x" label={t("Remove {name}", { name: g.name })} size={12} onClick={() => update({ gameIds: draft.gameIds.filter((x) => x !== g.id) })} />
                  </span>
                ))}
              </div>
            )}
          </div>
        )}

        <div className="editor-section">
          <div className="section-row">
            <div>
              <h2 className="section-title">{t("Apps to start")}</h2>
              <p className="faint section-sub">
                {hasGame
                  ? t("Apps start from top to bottom, then the game starts. Apps already running are skipped.")
                  : t("Apps start from top to bottom. Apps already running are skipped.")}
              </p>
            </div>
            <div className="section-actions">
              <Button icon="zap" onClick={() => setPicker("presets")}>
{t("Common apps…")}
</Button>
              <Button icon="app" onClick={() => setPicker("apps")}>
{t("Running apps…")}
</Button>
              <Button icon="plus" onClick={() => void browseApp()}>
{t("Browse…")}
</Button>
            </div>
          </div>

          {draft.companions.length === 0 ? (
            <div className="hint-box">{t("Add apps such as Discord, Spotify, OBS or FACEIT.")}</div>
          ) : (
            <ol className="companions">
              {draft.companions.map((c, i) => (
                <CompanionItem
                  key={c.key}
                  companion={c}
                  index={i}
                  count={draft.companions.length}
                  expanded={expanded === c.key}
                  closeAppsOnExit={draft.closeAppsOnExit}
                  keepOpenText={
                    hasGame
                      ? "Don't close this app when the game exits, even though this profile closes its apps."
                      : "Don't close this app when you stop the profile, even though this profile closes its apps."
                  }
                  onToggleExpand={() => setExpanded(expanded === c.key ? null : c.key)}
                  onChange={(patch) => updateCompanion(c.key, patch)}
                  onMove={(dir) => move(i, dir)}
                  onRemove={() => setDraft((d) => ({ ...d, companions: d.companions.filter((x) => x.key !== c.key) }))}
                />
              ))}
            </ol>
          )}
        </div>
      

        {hasGame && (
          <div className="editor-section">
            <h2 className="section-title">{t("Game options")}</h2>
            <div className="field-pair">
              <Field label={t("Priority")} hint={t("Set once the game is running. Some games block this.")}>
                {(id) => (
                  <Select<GamePriority>
                    id={id}
                    label={t("Priority")}
                    value={draft.priority}
                    onChange={(v) => update({ priority: v })}
                    options={(["normal", "aboveNormal", "high"] as GamePriority[]).map((v) => ({ value: v, label: PRIORITY_LABEL[v] }))}
                  />
                )}
              </Field>
              <Field label={t("Wait before starting the game")} hint={t("After the apps start, for example to let Discord finish loading.")}>
                {(id) => (
                  <Select<number>
                    id={id}
                    label={t("Wait before starting the game")}
                    value={draft.gameDelayMs}
                    onChange={(v) => update({ gameDelayMs: v })}
                    options={[0, 2000, 5000, 10000, 15000, 30000, 60000].map((v) => ({ value: v, label: v === 0 ? t("Don't wait") : tp(v / 1000, "{count} second", "{count} seconds") }))}
                  />
                )}
              </Field>
            </div>
            <p className="faint section-sub options-note">{t("The options below apply when the game starts from its executable. Games started through Steam, Epic and other platforms ignore them.")}</p>
            <div className="field-pair">
              <Field label={t("Extra launch arguments")} hint={t("Added after the game's own arguments.")}>
                {(id) => (
                  <input
                    id={id}
                    className="input mono"
                    value={draft.gameArgs}
                    placeholder={t("-novid -high")}
                    spellCheck={false}
                    onChange={(e) => update({ gameArgs: e.target.value })}
                  />
                )}
              </Field>
              <Field label={t("Working folder")} hint={t("Leave empty to use the game's own.")}>
                {(id) => (
                  <PathInput
                    id={id}
                    value={draft.gameWorkingDir}
                    onChange={(v) => update({ gameWorkingDir: v })}
                    onClear={() => update({ gameWorkingDir: "" })}
                    onBrowse={async () => {
                      const d = await pickFolder("Choose the game's working folder");
                      if (d) update({ gameWorkingDir: d });
                    }}
                  />
                )}
              </Field>
            </div>
            <div className="env-list">
              <div className="section-row">
                <span className="field-label">{t("Environment variables")}</span>
                <Button icon="plus" disabled={draft.gameEnv.length >= 32} onClick={() => update({ gameEnv: [...draft.gameEnv, { key: "", value: "" }] })}>
{t("Add variable")}
</Button>
              </div>
              {draft.gameEnv.length === 0 ? (
                <p className="faint small">{t("None. Only add variables a game's documentation asks for.")}</p>
              ) : (
                draft.gameEnv.map((v, i) => (
                  <div key={i} className="env-row">
                    <input
                      className="input mono"
                      aria-label={t("Variable name")}
                      placeholder={t("NAME")}
                      value={v.key}
                      spellCheck={false}
                      onChange={(e) => update({ gameEnv: draft.gameEnv.map((x, j) => (j === i ? { ...x, key: e.target.value } : x)) })}
                    />
                    <input
                      className="input mono"
                      aria-label={t("Variable value")}
                      placeholder={t("value")}
                      value={v.value}
                      spellCheck={false}
                      onChange={(e) => update({ gameEnv: draft.gameEnv.map((x, j) => (j === i ? { ...x, value: e.target.value } : x)) })}
                    />
                    <IconButton icon="x" label={t("Remove variable")} onClick={() => update({ gameEnv: draft.gameEnv.filter((_, j) => j !== i) })} />
                  </div>
                ))
              )}
            </div>
            <AutoRules rules={draft.autoRules} selfId={profile.id} onChange={(autoRules) => update({ autoRules })} />
          </div>
        )}

        <div className="editor-section">
          <Field label={t("Notes")} hint={t("Only for you. Not used when launching.")}>
            {(id) => (
              <textarea
                id={id}
                className="input textarea"
                rows={3}
                maxLength={10000}
                value={draft.notes}
                placeholder={t("For example: practice config, server to join, settings to check")}
                onChange={(e) => update({ notes: e.target.value })}
              />
            )}
          </Field>
        </div>

        <div className="editor-section">
          <div className="setting-row">
            <div className="setting-text">
              <div className="setting-title">{hasGame ? t("Close apps when the game exits") : t("Close apps when you stop the profile")}</div>
              <div className="setting-desc">
{t("The apps in this profile are closed, also ones that were already running. Apps a running game or another profile still uses, and apps marked \"Keep this app open\", are left alone.")}
</div>
            </div>
            <div className="setting-control">
              <Toggle label={t("Close apps")} checked={draft.closeAppsOnExit} onChange={(v) => update({ closeAppsOnExit: v })} />
            </div>
          </div>
        </div>
      
      </div>

      <div className={`editor-foot ${dirty ? "is-dirty" : ""}`}>
        {error ? (
          <span className="form-error" role="alert">
            {error}
          </span>
        ) : (
          <span className="faint">{dirty ? t("You have unsaved changes.") : t("No changes.")}</span>
        )}
        <Button onClick={() => void close()} disabled={saving}>
          {dirty ? t("Cancel") : t("Done")}
        </Button>
        <Button variant="primary" busy={saving} disabled={!dirty} onClick={() => void save()}>
{t("Save")}
</Button>
      </div>

      {(picker === "apps" || picker === "presets") && (
        <RunningAppsPicker
          presets={picker === "presets"}
          onClose={() => setPicker(null)}
          onPick={(c) => {
            addCandidate(c);
            setPicker(null);
          }}
        />
      )}
      {picker === "games" && (
        <GamesPicker
          profileId={profile.id}
          selected={draft.gameIds}
          onClose={() => setPicker(null)}
          onDone={(ids) => {
            update({ gameIds: ids });
            setPicker(null);
          }}
        />
      )}
    </section>
  );
}

function stepText(s: LaunchStep): string {
  switch (s.result) {
    case "started":
      return t("Started by LAMA");
    case "alreadyRunning":
      // The backend sends this marker untranslated.
      return s.message === "Already started by LAMA" ? t("Already started by LAMA") : t("Was already running");
    case "failed":
      return s.message ?? t("Failed");
    case "starting":
      return t("Starting…");
    default:
      return t("Waiting");
  }
}

export function CompanionItem({
  companion: c,
  index,
  count,
  expanded,
  closeAppsOnExit,
  onToggleExpand,
  onChange,
  onMove,
  onRemove,
  keepOpenText = "Don't close this app when the game exits, even though this profile closes its apps.",
}: {
  keepOpenText?: string;
  companion: DraftCompanion;
  index: number;
  count: number;
  expanded: boolean;
  closeAppsOnExit: boolean;
  onToggleExpand: () => void;
  onChange: (patch: Partial<Companion>) => void;
  onMove: (dir: -1 | 1) => void;
  onRemove: () => void;
}) {
  return (
    <li className={`companion ${c.enabled ? "" : "is-off"} ${expanded ? "is-open" : ""}`}>
      <div className="companion-row">
        <span className="companion-index faint">{index + 1}</span>
        <Toggle checked={c.enabled} onChange={(v) => onChange({ enabled: v })} label={t("Start {name}", { name: c.name })} />
        <button className="companion-main" onClick={onToggleExpand} aria-expanded={expanded}>
          <span className="companion-name truncate">{c.name || t("Unnamed app")}</span>
          <span className="faint truncate companion-path">{fileName(c.exePath)}</span>
          {c.delayMs > 0 && (
            <span className="badge" title={t("Delay before starting")}>
              <Icon name="clock" size={12} /> {c.delayMs / 1000}s
            </span>
          )}
          {closeAppsOnExit && c.keepOpen && <span className="badge">{t("Stays open")}</span>}
          <Icon name={expanded ? "chevronUp" : "chevronDown"} size={15} className="faint" />
        </button>
        <IconButton icon="arrowUp" label={t("Move up")} disabled={index === 0} onClick={() => onMove(-1)} />
        <IconButton icon="arrowDown" label={t("Move down")} disabled={index === count - 1} onClick={() => onMove(1)} />
        <IconButton icon="trash" label={t("Remove {name}", { name: c.name })} onClick={onRemove} />
      </div>
      {expanded && (
        <div className="companion-details">
          <div className="field-pair">
            <Field label={t("Name")}>{(id) => <input id={id} className="input" value={c.name} onChange={(e) => onChange({ name: e.target.value })} />}</Field>
            <Field label={t("Delay before starting")} hint={t("Seconds to wait before this app starts.")}>
              {(id) => (
                <input
                  id={id}
                  className="input"
                  type="number"
                  min={0}
                  max={600}
                  step={0.5}
                  value={c.delayMs / 1000}
                  onChange={(e) => onChange({ delayMs: Math.round(Math.min(600, Math.max(0, Number(e.target.value) || 0)) * 1000) })}
                />
              )}
            </Field>
          </div>
          <Field label={t("Program")}>
            {(id) => (
              <PathInput
                id={id}
                value={c.exePath}
                onChange={(v) => onChange({ exePath: v })}
                onBrowse={async () => {
                  const p = await pickExecutable();
                  if (!p) return;
                  try {
                    const cand = await api.inspectExecutable(p);
                    onChange({ exePath: cand.exePath, args: cand.args || c.args, detectName: cand.detectName });
                  } catch (e) {
                    notifyError(e);
                  }
                }}
              />
            )}
          </Field>
          <Field label={t("Arguments")} hint={t("Optional command-line arguments.")}>
            {(id) => <input id={id} className="input mono" spellCheck={false} value={c.args} onChange={(e) => onChange({ args: e.target.value })} />}
          </Field>
          <div className="field-pair">
            <Field label={t("Working folder")} hint={t("Optional.")}>
              {(id) => (
                <PathInput
                  id={id}
                  value={c.workingDir ?? ""}
                  onChange={(v) => onChange({ workingDir: v || null })}
                  onClear={() => onChange({ workingDir: null })}
                  onBrowse={async () => {
                    const d = await pickFolder();
                    if (d) onChange({ workingDir: d });
                  }}
                />
              )}
            </Field>
            <Field label={t("Process name")} hint={t("Advanced. Used to detect if the app is already running.")}>
              {(id) => (
                <input
                  id={id}
                  className="input mono"
                  spellCheck={false}
                  placeholder={fileName(c.exePath)}
                  value={c.detectName ?? ""}
                  onChange={(e) => onChange({ detectName: e.target.value || null })}
                />
              )}
            </Field>
          </div>
          {closeAppsOnExit && (
            <label className="check-row">
              <input type="checkbox" checked={c.keepOpen} onChange={(e) => onChange({ keepOpen: e.target.checked })} />
              <span>
{t("Keep this app open")}
<span className="faint block">{keepOpenText}</span>
              </span>
            </label>
          )}
        </div>
      )}
    </li>
  );
}

export function RunningAppsPicker({ onClose, onPick, presets = false }: { onClose: () => void; onPick: (c: AppCandidate) => void; presets?: boolean }) {
  const [apps, setApps] = useState<AppCandidate[] | null>(null);
  const [filter, setFilter] = useState("");
  useEffect(() => {
    (presets ? api.listAppPresets() : api.listRunningApps()).then(setApps, (e) => {
      notifyError(e);
      setApps([]);
    });
  }, []);
  const q = filter.trim().toLowerCase();
  const list = (apps ?? []).filter((a) => !q || a.name.toLowerCase().includes(q) || a.exePath.toLowerCase().includes(q));
  return (
    <Modal title={presets ? t("Add a common app") : t("Add a running app")} onClose={onClose} width={560}>
      <p className="muted modal-intro">
        {presets
          ? t("Gaming apps found on this PC, already set up to start the right way (for example Discord through its updater, OBS in its own folder).")
          : t("Open the app you want to add (for example Discord), then pick it from this list.")}
      </p>
      <input className="input" placeholder={t("Filter apps")} value={filter} onChange={(e) => setFilter(e.target.value)} aria-label={t("Filter apps")} />
      <div className="pick-list">
        {apps === null ? (
          <div className="pick-empty faint">
            <Icon name="loader" className="spin" /> {presets ? t("Looking for installed apps…") : t("Looking for running apps…")}
          </div>
        ) : list.length === 0 ? (
          <div className="pick-empty faint">{presets ? t("None of the common apps LAMA knows were found. Use Browse… instead.") : t("No apps found.")}</div>
        ) : (
          list.map((a) => (
            <button key={`${a.exePath}|${a.args}`} className="pick-item" onClick={() => onPick(a)}>
              <Icon name="app" />
              <span className="pick-text">
                <strong className="truncate">{a.name}</strong>
                <span className="faint truncate">{a.detectName ? `${a.exePath} (${a.detectName})` : a.exePath}</span>
              </span>
              <Icon name="plus" className="faint" />
            </button>
          ))
        )}
      </div>
    </Modal>
  );
}

function GamesPicker({ profileId, selected, onClose, onDone }: { profileId: number; selected: number[]; onClose: () => void; onDone: (ids: number[]) => void }) {
  const games = useStore((s) => s.games);
  const profiles = useStore((s) => s.profiles);
  const [chosen, setChosen] = useState<Set<number>>(() => new Set(selected));
  const [filter, setFilter] = useState("");
  const q = filter.trim().toLowerCase();
  const list = games.filter((g) => !q || g.name.toLowerCase().includes(q));
  const toggle = (id: number) =>
    setChosen((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  return (
    <Modal
      title={t("Games using this profile")}
      onClose={onClose}
      width={560}
      footer={
        <>
          <span className="faint foot-left">{t("{size} selected", { size: chosen.size })}</span>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" onClick={() => onDone(Array.from(chosen))}>
{t("Done")}
</Button>
        </>
      }
    >
      <input className="input" placeholder={t("Filter games")} value={filter} onChange={(e) => setFilter(e.target.value)} aria-label={t("Filter games")} />
      <div className="pick-list">
        {list.length === 0 && <div className="pick-empty faint">{t("No games found.")}</div>}
        {list.map((g) => {
          const others = g.profileIds.filter((id) => id !== profileId).map((id) => profiles.find((p) => p.id === id)?.name).filter(Boolean);
          return (
            <label key={g.id} className="pick-item">
              <input type="checkbox" checked={chosen.has(g.id)} onChange={() => toggle(g.id)} />
              <span className="pick-text">
                <strong className="truncate">{g.name}</strong>
                <span className="faint truncate">
                  {PLATFORM_LABELS[g.platform]}
                  {others.length > 0 && t(" · also has {join}", { join: others.map((n) => `"${n}"`).join(", ") })}
                </span>
              </span>
            </label>
          );
        })}
      </div>
    </Modal>
  );
}
