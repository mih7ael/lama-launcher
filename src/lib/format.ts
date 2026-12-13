import type { Platform } from "../api/types";

import { locale, t, tp } from "../i18n";
export const PLATFORM_LABELS: Record<Platform, string> = {
  steam: "Steam",
  epic: "Epic Games",
  gog: "GOG",
  ubisoft: "Ubisoft Connect",
  ea: "EA app",
  rockstar: "Rockstar",
  battlenet: "Battle.net",
  xbox: "Xbox",
  riot: "Riot Games",
  amazon: "Amazon Games",
  roblox: "Roblox",
  folder: t("Folder"),
  manual: t("Custom"),
};

/** Platforms that can be detected automatically, in settings order. */
export const DETECTABLE: Exclude<Platform, "folder" | "manual">[] = [
  "steam", "epic", "gog", "ubisoft", "ea", "rockstar", "battlenet", "xbox", "riot", "amazon", "roblox",
];

export function timeAgo(secs: number | null): string {
  if (!secs) return t("Never");
  const diff = Date.now() / 1000 - secs;
  if (diff < 60) return t("Just now");
  if (diff < 3600) return t("{count} min ago", { count: Math.floor(diff / 60) });
  if (diff < 86400) return t("{count} h ago", { count: Math.floor(diff / 3600) });
  if (diff < 86400 * 2) return t("Yesterday");
  if (diff < 86400 * 30) return tp(Math.floor(diff / 86400), "{count} day ago", "{count} days ago");
  return new Date(secs * 1000).toLocaleDateString(locale());
}

export function playtime(secs: number): string {
  if (secs < 60) return secs > 0 ? t("< 1 min") : "—";
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  return h > 0 ? t("{h} h {m} min", { h, m }) : t("{m} min", { m });
}

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  if (n < 1024 ** 4) return `${(n / 1024 ** 3).toFixed(1)} GB`;
  return `${(n / 1024 ** 4).toFixed(2)} TB`;
}
