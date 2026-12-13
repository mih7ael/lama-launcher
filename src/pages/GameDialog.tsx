// Add a game manually, or edit any game's launch configuration.
import { useState } from "react";
import { api, errorText } from "../api/client";
import type { Game, GameInput, LaunchMode, Platform, ProfilePick } from "../api/types";
import { Button, Field, PathInput, Segmented, Select } from "../components/Controls";
import { GameArt } from "../components/GameViews";
import { Modal } from "../components/Overlays";
import { PLATFORM_LABELS, fileName } from "../lib/format";
import { pickExecutable, pickFolder, pickImage } from "../lib/pickers";
import { notify, removeGame, upsertGame } from "../store/actions";
import { setState, useStore } from "../store/store";

import { t, tp } from "../i18n";
/** Platforms whose detected games start through the platform's own program. */
const CLIENT_LAUNCH: Platform[] = ["battlenet", "riot", "roblox"];
const MANUAL_PLATFORMS: Platform[] = ["manual", "steam", "epic", "gog", "ubisoft", "ea", "rockstar", "battlenet", "xbox", "riot", "amazon", "roblox"];

function inputFrom(g: Game | undefined): GameInput {
  return {
    name: g?.name ?? "",
    platform: g?.platform ?? "manual",
    exePath: g?.exePath ?? null,
    launchArgs: g?.launchArgs ?? "",
    workingDir: g?.workingDir ?? null,
    launchMode: g?.launchMode ?? "executable",
    tags: g?.tags ?? [],
    profileId: g?.profileId ?? null,
    profilePick: g?.profilePick ?? "default",
  };
}

export function GameDialog() {
  const editor = useStore((s) => s.gameEditor);
  const game = useStore((s) => (s.gameEditor?.mode === "edit" ? s.games.find((g) => g.id === (s.gameEditor as { id: number }).id) : undefined));
  if (!editor) return null;
  if (editor.mode === "edit" && !game) return null;
  return <GameForm key={game?.id ?? "new"} game={game} />;
}

function GameForm({ game }: { game?: Game }) {
  const profiles = useStore((s) => s.profiles);
  const [form, setForm] = useState<GameInput>(() => inputFrom(game));
  const [pendingArt, setPendingArt] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const close = () => setState({ gameEditor: null });
  const set = (patch: Partial<GameInput>) => setForm((f) => ({ ...f, ...patch }));

  const canPlatformLaunch = !!game?.detected && (!!game.launchUri || CLIENT_LAUNCH.includes(game.platform));
  const usesExe = form.launchMode === "executable" || !canPlatformLaunch;

  const browseExe = async () => {
    const p = await pickExecutable("Choose the game's program file");
    if (!p) return;
    set({ exePath: p, ...(form.name.trim() ? {} : { name: fileName(p).replace(/\.exe$/i, "") }) });
  };

  const save = async () => {
    setSaving(true);
    setError(null);
    const input: GameInput = {
      ...form,
      launchMode: usesExe ? "executable" : "platform",
    };
    try {
      let saved = game ? await api.updateGame(game.id, input) : await api.addGame(input);
      if (pendingArt) {
        try {
          saved = await api.setGameArtwork(saved.id, pendingArt);
        } catch (e) {
          notify("error", t("The game was saved, but the artwork could not be set: {errorText}", { errorText: errorText(e) }));
        }
      }
      upsertGame(saved);
      notify("success", game ? t("{name} was updated.", { name: saved.name }) : t("{name} was added to your library.", { name: saved.name }));
      close();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  const chooseArt = async () => {
    const p = await pickImage();
    if (!p) return;
    if (!game) {
      setPendingArt(p);
      return;
    }
    try {
      upsertGame(await api.setGameArtwork(game.id, p));
    } catch (e) {
      setError(errorText(e));
    }
  };

  const [finding, setFinding] = useState(false);
  const findArt = async () => {
    if (!game) return;
    setFinding(true);
    try {
      const r = await api.findGameArtwork(game.id);
      if (r === "cover") notify("success", t("Found cover art for {name}.", { name: game.name }));
      else if (r === "icon") notify("info", t("No cover art was found for {name}. Its program icon is used instead.", { name: game.name }));
      else notify("info", t("No cover art was found for {name}. You can choose an image instead.", { name: game.name }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setFinding(false);
    }
  };

  const resetArt = async () => {
    if (!game) return setPendingArt(null);
    try {
      upsertGame(await api.clearGameArtwork(game.id));
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <Modal
      title={game ? t("Edit {name}", { name: game.name }) : t("Add a game")}
      onClose={close}
      width={640}
      footer={
        <>
          {game && (
            <Button
              variant="ghost"
              icon="trash"
              className="foot-left danger-text"
              onClick={() => {
                close();
                void removeGame(game);
              }}
            >
{t("Remove from library")}
</Button>
          )}
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button variant="primary" busy={saving} onClick={() => void save()}>
            {game ? t("Save") : t("Add game")}
          </Button>
        </>
      }
    >
      <form
        className="game-form"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <div className="game-form-art">
          {game ? (
            <GameArt game={game} showArtwork />
          ) : (
            <div className="art art-fallback">
              <span>{pendingArt ? fileName(pendingArt) : t("No artwork")}</span>
            </div>
          )}
          <Button icon="image" onClick={() => void chooseArt()}>
{t("Choose image…")}
</Button>
          {game && !game.customArtwork && (game.artworkIsIcon || game.artworkVersion === null) && (
            <Button variant="ghost" icon="search" busy={finding} onClick={() => void findArt()}>
{t("Find cover art")}
</Button>
          )}
          {(game?.customArtwork || pendingArt) && (
            <Button variant="ghost" onClick={() => void resetArt()}>
              {game?.detected ? t("Use detected artwork") : t("Remove image")}
            </Button>
          )}
        </div>

        <div className="game-form-fields">
          <Field label={t("Name")}>
            {(id) => <input id={id} className="input" value={form.name} onChange={(e) => set({ name: e.target.value })} />}
          </Field>

          {game?.detected ? (
            <div className="field">
              <span className="field-label">{t("Platform")}</span>
              <div className="static-value">
                {PLATFORM_LABELS[game.platform]}
                {game.installDir && <span className="faint truncate"> · {game.installDir}</span>}
              </div>
            </div>
          ) : (
            <Field label={t("Platform")} hint={t("Optional. Used for filtering and display.")}>
              {(id) => (
                <Select<Platform>
                  id={id}
                  label={t("Platform")}
                  value={form.platform}
                  onChange={(v) => set({ platform: v })}
                  options={MANUAL_PLATFORMS.map((p) => ({ value: p, label: p === "manual" ? t("None / other") : PLATFORM_LABELS[p] }))}
                />
              )}
            </Field>
          )}

          {canPlatformLaunch && (
            <div className="field">
              <span className="field-label">{t("Launch method")}</span>
              <Segmented<LaunchMode>
                label={t("Launch method")}
                value={form.launchMode}
                onChange={(v) => set({ launchMode: v })}
                options={[
                  { value: "platform", label: t("Through {x}", { x: PLATFORM_LABELS[game!.platform] }) },
                  { value: "executable", label: t("Run executable") },
                ]}
              />
              <div className="field-hint">
                {form.launchMode === "platform"
                  ? t("Recommended. The platform handles updates, sign-in and anti-cheat.")
                  : t("Starts the .exe directly. Some games still need their platform running.")}
              </div>
            </div>
          )}

          {usesExe && (
            <>
              <Field label={t("Executable")}>
                {(id) => (
                  <PathInput
                    id={id}
                    value={form.exePath ?? ""}
                    placeholder={t("C:\\Games\\MyGame\\game.exe")}
                    onChange={(v) => set({ exePath: v || null })}
                    onBrowse={() => void browseExe()}
                  />
                )}
              </Field>
              <Field label={t("Launch arguments")} hint={t("Optional, e.g. -fullscreen -novid. Use quotes for values with spaces.")}>
                {(id) => (
                  <input id={id} className="input mono" value={form.launchArgs} spellCheck={false} onChange={(e) => set({ launchArgs: e.target.value })} />
                )}
              </Field>
              <Field label={t("Working folder")} hint={t("Optional. Defaults to the executable's folder.")}>
                {(id) => (
                  <PathInput
                    id={id}
                    value={form.workingDir ?? ""}
                    onChange={(v) => set({ workingDir: v || null })}
                    onClear={() => set({ workingDir: null })}
                    onBrowse={async () => {
                      const d = await pickFolder(t("Choose the working folder"));
                      if (d) set({ workingDir: d });
                    }}
                  />
                )}
              </Field>
            </>
          )}

          <div className="field-pair">
            <Field
              label={t("Default profile")}
              hint={
                game && game.profileIds.length > 1
                  ? tp(game.profileIds.length, "{count} profile is set up for this game.", "{count} profiles are set up for this game.")
                  : t("Apps and options to use with this game.")
              }
            >
              {(id) => (
                <Select<number>
                  id={id}
                  label={t("Default profile")}
                  value={form.profileId ?? 0}
                  onChange={(v) => set({ profileId: v === 0 ? null : v })}
                  options={[{ value: 0, label: t("No profile") }, ...profiles.map((p) => ({ value: p.id, label: p.name }))]}
                />
              )}
            </Field>
            <Field label={t("When you press Play")} hint={t("You can always pick another profile with Play with options.")}>
              {(id) => (
                <Select<ProfilePick>
                  id={id}
                  label={t("When you press Play")}
                  value={form.profilePick}
                  onChange={(v) => set({ profilePick: v })}
                  options={[
                    { value: "default", label: t("Use the default profile") },
                    { value: "last", label: t("Use the last profile used") },
                    { value: "ask", label: t("Ask every time") },
                  ]}
                />
              )}
            </Field>
          </div>

          {error && (
            <div className="form-error" role="alert">
              {error}
            </div>
          )}
        </div>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}
