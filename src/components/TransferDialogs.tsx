// Export / import of profiles. Importing shows exactly what
// will be added first, starts nothing, and keeps imported apps turned off
// unless the user turns them on.
import { useState } from "react";
import { api, errorText } from "../api/client";
import type { PreviewItem } from "../api/types";
import { pickJsonToOpen, pickJsonToSave } from "../lib/pickers";
import { notify, notifyError, refreshFromBackend } from "../store/actions";
import { useStore } from "../store/store";
import { Button } from "./Controls";
import { MenuButton, Modal } from "./Overlays";

import { t, tp } from "../i18n";
export const KIND_LABEL: Record<"apps" | "gameApps", string> = { apps: t("Apps only"), gameApps: t("Game + apps") };

export function TransferMenu() {
  const [exporting, setExporting] = useState(false);
  const [preview, setPreview] = useState<{ path: string; items: PreviewItem[] } | null>(null);
  const startImport = async () => {
    const path = await pickJsonToOpen();
    if (!path) return;
    try {
      const pv = await api.previewImport(path);
      setPreview({ path, items: pv.items });
    } catch (e) {
      notifyError(e);
    }
  };
  return (
    <>
      <MenuButton
        label={t("Import or export")}
        items={[
          { label: t("Import from file…"), icon: "download", onSelect: () => void startImport() },
          { label: t("Export to file…"), icon: "upload", onSelect: () => setExporting(true) },
        ]}
      />
      {exporting && <ExportDialog onClose={() => setExporting(false)} />}
      {preview && <ImportDialog path={preview.path} items={preview.items} onClose={() => setPreview(null)} />}
    </>
  );
}

function toggle(set: Set<number>, id: number): Set<number> {
  const n = new Set(set);
  if (n.has(id)) n.delete(id);
  else n.add(id);
  return n;
}

function ExportDialog({ onClose }: { onClose: () => void }) {
  const profiles = useStore((s) => s.profiles);
  const [p, setP] = useState<Set<number>>(() => new Set(profiles.map((x) => x.id)));
  const [busy, setBusy] = useState(false);
  const save = async () => {
    const path = await pickJsonToSave(t("Export profiles"));
    if (!path) return;
    setBusy(true);
    try {
      await api.exportItems(path, Array.from(p));
      notify("success", tp(p.size, "Exported {count} profile.", "Exported {count} profiles."));
      onClose();
    } catch (err) {
      notifyError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      title={t("Export profiles")}
      onClose={onClose}
      width={520}
      footer={
        <>
          <span className="faint foot-left">{t("{size} selected", { size: p.size })}</span>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={busy} disabled={p.size === 0} onClick={() => void save()}>
{t("Export…")}
</Button>
        </>
      }
    >
      <p className="faint small">
{t("The file contains names, app paths and arguments, launch options and notes, and the names of linked games. Share it only with people you trust with that information.")}
</p>
      <div className="pick-list">
        {profiles.map((x) => (
          <label key={x.id} className="pick-item">
            <input type="checkbox" checked={p.has(x.id)} onChange={() => setP((s) => toggle(s, x.id))} />
            <span className="pick-text">
              <strong className="truncate">{x.name}</strong>
              <span className="faint truncate">
                {KIND_LABEL[x.kind]}
                {" · " + tp(x.companions.length, "{count} app", "{count} apps")}
              </span>
            </span>
          </label>
        ))}
        {profiles.length === 0 && <div className="pick-empty faint">{t("Nothing to export yet.")}</div>}
      </div>
    </Modal>
  );
}

function ImportDialog({ path, items, onClose }: { path: string; items: PreviewItem[]; onClose: () => void }) {
  const key = (i: PreviewItem) => String(i.index);
  const [chosen, setChosen] = useState<Set<string>>(() => new Set(items.filter((i) => !i.error).map(key)));
  const [enableApps, setEnableApps] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.applyImport(path, items.filter((i) => chosen.has(key(i))).map((i) => i.index), enableApps);
      await refreshFromBackend();
      notify(
        "success",
        tp(r.profiles, "Imported {count} profile.", "Imported {count} profiles.") + (r.skippedApps ? " " + tp(r.skippedApps, "{count} app was left out.", "{count} apps were left out.") : ""),
      );
      onClose();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const allApps = items.filter((i) => chosen.has(key(i))).flatMap((i) => i.apps.filter((a) => !a.problem));
  return (
    <Modal
      title={t("Import profiles")}
      onClose={onClose}
      width={640}
      footer={
        <>
          {error ? (
            <span className="form-error foot-left" role="alert">
              {error}
            </span>
          ) : (
            <span className="faint foot-left">{t("{size} selected", { size: chosen.size })}</span>
          )}
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={busy} disabled={chosen.size === 0} onClick={() => void run()}>
{t("Import")}
</Button>
        </>
      }
    >
      <p className="faint small">{t("Nothing is started while importing. Check the apps and launch options below before you use them.")}</p>
      <div className="import-list">
        {items.map((it) => (
          <div key={key(it)} className={`import-item ${it.error ? "is-error" : ""}`}>
            <label className="check-row">
              <input type="checkbox" disabled={!!it.error} checked={chosen.has(key(it))} onChange={() => setChosen((s) => { const n = new Set(s); if (n.has(key(it))) n.delete(key(it)); else n.add(key(it)); return n; })} />
              <span>
                <strong>{it.newName}</strong>
                <span className="faint"> · {KIND_LABEL[it.kind]}</span>
                {it.newName !== it.name && <span className="faint block small">{t("\"{name}\" already exists, so it gets a new name.", { name: it.name })}</span>}
              </span>
            </label>
            {it.error && <div className="form-error small">{it.error}</div>}
            {it.apps.length > 0 && (
              <ul className="import-apps">
                {it.apps.map((a, i) => (
                  <li key={i} className={a.problem ? "is-skipped" : ""} title={a.exePath}>
                    <span className="truncate">
                      {a.name}
                      <span className="faint"> {a.exePath}{a.args ? ` ${a.args}` : ""}</span>
                    </span>
                    {a.problem && <span className="import-tag">{t("Left out: {problem}", { problem: a.problem })}</span>}
                  </li>
                ))}
              </ul>
            )}
            {it.gameOptions.length > 0 && (
              <ul className="import-apps">
                {it.gameOptions.map((o, i) => (
                  <li key={i}>
                    <span className="truncate">{o}</span>
                  </li>
                ))}
              </ul>
            )}
            {(it.games.length > 0 || it.missingGames.length > 0) && (
              <div className="faint small">
                {it.games.length > 0 && <>{t("Games: {join}.", { join: it.games.join(", ") })}{" "}</>}
                {it.missingGames.length > 0 && <>{t("Not in your library (skipped): {join}.", { join: it.missingGames.join(", ") })}</>}
              </div>
            )}
            {it.warnings.map((w, i) => (
              <div key={i} className="faint small">
                {w}
              </div>
            ))}
          </div>
        ))}
      </div>
      {allApps.length > 0 && (
        <label className="check-row">
          <input type="checkbox" checked={enableApps} onChange={(e) => setEnableApps(e.target.checked)} />
          <span>
{t("Turn the imported apps on")}
<span className="faint block">{t("Off: the apps are added turned off, so they don't start until you turn each one on.")}</span>
          </span>
        </label>
      )}
    </Modal>
  );
}
