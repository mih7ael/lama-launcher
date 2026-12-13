// Collection helpers: tree building and smart-rule matching (done here
// because the whole library is already in memory).
import type { Collection, Game, Rule, SmartRules } from "../api/types";

const DAY = 86400;

export function ruleMatches(r: Rule, g: Game, now: number): boolean {
  let hit: boolean;
  switch (r.kind) {
    case "platform":
      hit = g.platform === r.platform;
      break;
    case "tag":
      hit = g.tags.some((t) => t.toLowerCase() === r.tag.toLowerCase());
      break;
    case "favorite":
      hit = g.favorite;
      break;
    case "playedWithin":
      hit = g.lastPlayedAt != null && now - g.lastPlayedAt <= r.days * DAY;
      break;
    case "neverPlayed":
      hit = g.lastPlayedAt == null;
      break;
    case "playtimeAtLeast":
      hit = g.playtimeSecs >= r.hours * 3600;
      break;
    case "hasProfile":
      hit = r.profileId == null ? g.profileIds.length > 0 : g.profileIds.includes(r.profileId);
      break;
    case "missing":
      hit = g.missing;
      break;
  }
  return r.not ? !hit : hit;
}

export function smartMatches(rules: SmartRules, g: Game, now = Date.now() / 1000): boolean {
  if (rules.rules.length === 0) return false;
  return rules.matchAll ? rules.rules.every((r) => ruleMatches(r, g, now)) : rules.rules.some((r) => ruleMatches(r, g, now));
}

export function childrenOf(all: Collection[], parentId: number | null): Collection[] {
  return all.filter((c) => c.parentId === parentId);
}

/** The collection and every collection inside it. */
export function descendants(all: Collection[], id: number): Collection[] {
  const out: Collection[] = [];
  const stack = [id];
  const seen = new Set<number>();
  while (stack.length) {
    const cur = stack.pop()!;
    if (seen.has(cur)) continue;
    seen.add(cur);
    const c = all.find((x) => x.id === cur);
    if (c) out.push(c);
    all.filter((x) => x.parentId === cur).forEach((x) => stack.push(x.id));
  }
  return out;
}

/** Games in a collection, including the collections inside it. Hidden games are left out. */
export function collectionGames(all: Collection[], id: number, games: Game[]): Game[] {
  const cols = descendants(all, id);
  const ids = new Set<number>();
  cols.forEach((c) => c.gameIds.forEach((g) => ids.add(g)));
  const smart = cols.filter((c) => c.rules);
  const now = Date.now() / 1000;
  return games.filter((g) => !g.hidden && (ids.has(g.id) || smart.some((c) => smartMatches(c.rules!, g, now))));
}

/** Flattened tree in display order, with depth. */
export function flatTree(all: Collection[]): { c: Collection; depth: number }[] {
  const out: { c: Collection; depth: number }[] = [];
  const walk = (parent: number | null, depth: number) => {
    childrenOf(all, parent)
      .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }))
      .forEach((c) => {
        out.push({ c, depth });
        walk(c.id, depth + 1);
      });
  };
  walk(null, 0);
  return out;
}

export function collectionPath(all: Collection[], id: number): string {
  const parts: string[] = [];
  let cur = all.find((c) => c.id === id);
  let guard = 0;
  while (cur && guard++ < 10) {
    parts.unshift(cur.name);
    const p = cur.parentId;
    cur = p == null ? undefined : all.find((c) => c.id === p);
  }
  return parts.join(" / ");
}
