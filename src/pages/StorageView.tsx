// Storage overview: install folder sizes and free drive space. Sizes are only
// calculated when the user asks (it reads every file in the folders), one
// game at a time, and kept until LAMA restarts.
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api/client";
import type { DriveSpace, GameSize } from "../api/types";
import { Button } from "../components/Controls";
import { bytes, PLATFORM_LABELS } from "../lib/format";
import { notifyError, openGameFolder } from "../store/actions";
import { useStore } from "../store/store";

import { locale, t } from "../i18n";
const cache = new Map<number, GameSize>();
let calculatedAt: number | null = null;

export function StorageView() {
  const games = useStore((s) => s.games);
  const [sizes, setSizes] = useState<Map<number, GameSize>>(() => new Map(cache));
  const [drives, setDrives] = useState<DriveSpace[] | null>(null);
  const [running, setRunning] = useState(false);
  const [done, setDone] = useState(0);
  const stop = useRef(false);

  useEffect(() => {
    api.driveSpace().then(setDrives, notifyError);
    return () => {
      stop.current = true;
    };
  }, []);

  const calculate = async () => {
    stop.current = false;
    setRunning(true);
    setDone(0);
    for (const g of games) {
      if (stop.current) break;
      try {
        const s = await api.gameSize(g.id);
        cache.set(g.id, s);
        setSizes(new Map(cache));
      } catch {
        // Game removed meanwhile.
      }
      setDone((d) => d + 1);
    }
    calculatedAt = Date.now();
    setRunning(false);
    api.driveSpace().then(setDrives, () => undefined);
  };

  const rows = useMemo(
    () =>
      games
        .map((g) => ({ g, s: sizes.get(g.id) }))
        .sort((a, b) => (b.s?.size?.bytes ?? -1) - (a.s?.size?.bytes ?? -1) || a.g.name.localeCompare(b.g.name)),
    [games, sizes],
  );
  const total = rows.reduce((n, r) => n + (r.s?.size?.bytes ?? 0), 0);
  const largest = rows[0]?.s?.size?.bytes ?? 0;

  return (
    <div className="storage">
      {drives && drives.length > 0 && (
        <div className="drives">
          {drives.map((d) => {
            const used = d.total - d.free;
            const games = rows.filter((r) => r.s?.folder?.toUpperCase().startsWith(d.root)).reduce((n, r) => n + (r.s?.size?.bytes ?? 0), 0);
            return (
              <div key={d.root} className="drive">
                <div className="drive-head">
                  <strong>{d.root.replace("\\", "")}</strong>
                  <span className="faint small">
                    {t("{bytes} free of {bytes2}", { bytes: bytes(d.free), bytes2: bytes(d.total) })}
</span>
                </div>
                <div className="drive-bar" role="img" aria-label={t("{bytes} used, {bytes2} by games", { bytes: bytes(used), bytes2: bytes(games) })}>
                  <span className="drive-used" style={{ width: `${(used / d.total) * 100}%` }} />
                  <span className="drive-games" style={{ width: `${(games / d.total) * 100}%` }} />
                </div>
                <span className="faint small">{games > 0 ? t("{bytes} used by games in LAMA", { bytes: bytes(games) }) : calculatedAt ? t("No games in LAMA here") : " "}</span>
              </div>
            );
          })}
        </div>
      )}

      <div className="toolbar">
        <span className="faint">
          {running
            ? t("Calculating… {done} of {length}", { done, length: games.length })
            : calculatedAt
              ? t("Games in LAMA use {bytes}.", { bytes: bytes(total) })
              : t("Sizes are calculated when you ask. It reads every install folder, which can take a while on hard drives.")}
        </span>
        <div className="toolbar-fill" />
        {running ? (
          <Button onClick={() => (stop.current = true)}>{t("Stop")}</Button>
        ) : (
          <Button variant="primary" icon="refresh" onClick={() => void calculate()}>
            {calculatedAt ? t("Recalculate") : t("Calculate sizes")}
          </Button>
        )}
      </div>

      <div className="rows storage-rows" role="table" aria-label={t("Install sizes")}>
        <div className="row row-head" role="row">
          <span role="columnheader">{t("Game")}</span>
          <span role="columnheader" className="col-folder">{t("Install folder")}</span>
          <span role="columnheader">{t("Size")}</span>
          <span />
        </div>
        {rows.map(({ g, s }) => (
          <div key={g.id} className="row" role="row">
            <span className="storage-name">
              <strong className="truncate" title={g.name}>{g.name}</strong>
              <span className="faint small truncate">{PLATFORM_LABELS[g.platform]}</span>
            </span>
            <span className="faint truncate col-folder" title={s?.folder ?? g.installDir ?? undefined}>
              {s?.error ?? s?.folder ?? g.installDir ?? t("Not known")}
            </span>
            <span className="storage-size">
              {s?.size ? (
                <>
                  <span title={(s.size.incomplete ? t("{count} files (some could not be read)", { count: s.size.files.toLocaleString(locale()) }) : t("{count} files", { count: s.size.files.toLocaleString(locale()) }))}>
                    {bytes(s.size.bytes)}
                    {s.size.incomplete && " +"}
                  </span>
                  <span className="size-bar">
                    <span style={{ width: `${largest ? (s.size.bytes / largest) * 100 : 0}%` }} />
                  </span>
                </>
              ) : (
                <span className="faint">{s ? "—" : ""}</span>
              )}
            </span>
            <span>
              {(g.installDir || g.exePath) && (
                <Button className="btn-sm" onClick={() => void openGameFolder(g)}>
{t("Open")}
</Button>
              )}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
