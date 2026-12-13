// Library views and collections, shown under "My Games" in the sidebar.
import { useMemo } from "react";
import type { Collection, Game } from "../api/types";
import { collectionGames, flatTree } from "../lib/collections";
import { confirmAction, navigate } from "../store/actions";
import { setState, useStore, type LibraryScope } from "../store/store";
import { Icon, type IconName } from "./Icon";
import { deleteCollection } from "./LibraryDialogs";
import { MenuButton, type MenuItem } from "./Overlays";

import { t } from "../i18n";

export const RECENT_DAYS = 30;

export const VIEWS: { kind: Exclude<LibraryScope["kind"], "collection">; label: string; icon: IconName }[] = [
  { kind: "all", label: t("All games"), icon: "library" },
  { kind: "favorites", label: t("Favorites"), icon: "star" },
  { kind: "recent", label: t("Recently played"), icon: "clock" },
  { kind: "missing", label: t("Not found"), icon: "alert" },
  { kind: "hidden", label: t("Hidden"), icon: "eyeOff" },
  { kind: "storage", label: t("Storage"), icon: "drive" },
];

export function scopeGames(scope: LibraryScope, games: Game[], collections: Collection[]): Game[] {
  const now = Date.now() / 1000;
  switch (scope.kind) {
    case "all":
      return games.filter((g) => !g.hidden);
    case "favorites":
      return games.filter((g) => !g.hidden && g.favorite);
    case "recent":
      return games.filter((g) => !g.hidden && g.lastPlayedAt != null && now - g.lastPlayedAt <= RECENT_DAYS * 86400);
    case "missing":
      return games.filter((g) => g.missing);
    case "hidden":
      return games.filter((g) => g.hidden);
    case "collection":
      return collectionGames(collections, scope.id, games);
    default:
      return [];
  }
}

const sameScope = (a: LibraryScope, b: LibraryScope) => a.kind === b.kind && (a.kind !== "collection" || (b.kind === "collection" && a.id === b.id));

export function collectionMenu(c: Collection): (MenuItem | "separator")[] {
  return [
    { label: t("Edit…"), icon: "edit", onSelect: () => setState({ collectionDialog: { mode: "edit", id: c.id } }) },
    { label: t("New collection inside"), icon: "plus", onSelect: () => setState({ collectionDialog: { mode: "new", parentId: c.id, smart: false } }) },
    { label: t("New smart collection inside"), icon: "zap", onSelect: () => setState({ collectionDialog: { mode: "new", parentId: c.id, smart: true } }) },
    "separator",
    { label: t("Delete"), icon: "trash", danger: true, onSelect: () => void deleteCollection(c, confirmAction) },
  ];
}

const NEW_ITEMS: MenuItem[] = [
  { label: t("New collection"), icon: "folder", onSelect: () => setState({ collectionDialog: { mode: "new", parentId: null, smart: false } }) },
  { label: t("New smart collection"), icon: "zap", onSelect: () => setState({ collectionDialog: { mode: "new", parentId: null, smart: true } }) },
];

function open(target: LibraryScope) {
  setState({ libraryScope: target });
  void navigate("library");
}

/** Sub-menu of "My Games" in the sidebar. `compact`: the sidebar is collapsed. */
export function LibraryNav({ compact }: { compact: boolean }) {
  const scope = useStore((s) => s.libraryScope);
  const games = useStore((s) => s.games);
  const collections = useStore((s) => s.collections);
  const counts = useMemo(() => {
    const m = new Map<string, number>();
    VIEWS.forEach((v) => v.kind !== "storage" && m.set(v.kind, scopeGames({ kind: v.kind }, games, collections).length));
    collections.forEach((c) => m.set(`c${c.id}`, collectionGames(collections, c.id, games).length));
    return m;
  }, [games, collections]);
  const tree = useMemo(() => flatTree(collections), [collections]);
  const hasManual = collections.some((c) => !c.rules);

  return (
    <div className="nav-sub lib-sub" role="group" aria-label={t("Library views")}>
      {VIEWS.filter((v) => (v.kind !== "missing" || counts.get("missing")) && (v.kind !== "hidden" || counts.get("hidden"))).map((v) => {
        const active = sameScope(scope, { kind: v.kind });
        const n = counts.get(v.kind);
        return (
          <button
            key={v.kind}
            className={`nav-subitem ${active ? "is-active" : ""}`}
            aria-current={active ? "true" : undefined}
            title={compact ? v.label : undefined}
            onClick={() => open({ kind: v.kind })}
          >
            {compact ? (
              <Icon name={v.icon} size={15} />
            ) : (
              <>
                <span className="truncate">{v.label}</span>
                {n != null && <span className="nav-count">{n}</span>}
              </>
            )}
          </button>
        );
      })}
      <div className="nav-subhead">
        {!compact && <span className="section-label truncate">{t("Collections")}</span>}
        <MenuButton icon="plus" label={t("New collection")} items={NEW_ITEMS} className="nav-subhead-btn" />
      </div>
      {tree.map(({ c, depth }) => {
        const active = sameScope(scope, { kind: "collection", id: c.id });
        return (
          <div
            key={c.id}
            className={`nav-subrow ${active ? "is-active" : ""}`}
            // Plain collections accept games dragged from the library.
            data-drop-collection={c.rules ? undefined : c.id}
            style={compact ? undefined : { paddingLeft: depth * 12 }}
          >
            <button
              className={`nav-subitem ${active ? "is-active" : ""}`}
              aria-current={active ? "true" : undefined}
              title={compact || c.rules ? c.name + (c.rules ? ` · ${t("Smart collection")}` : "") : undefined}
              onClick={() => open({ kind: "collection", id: c.id })}
            >
              {compact ? (
                <Icon name={c.rules ? "zap" : "folder"} size={15} />
              ) : (
                <>
                  {c.rules && <Icon name="zap" size={12} className="nav-subicon" />}
                  <span className="truncate">{c.name}</span>
                  <span className="nav-count">{counts.get(`c${c.id}`)}</span>
                </>
              )}
            </button>
            {/* Collapsed sidebar: no ⋯ button, but right-click still opens the menu. */}
            <MenuButton items={collectionMenu(c)} label={t("Actions for {name}", { name: c.name })} className={`lib-nav-menu ${compact ? "is-offscreen" : ""}`} />
          </div>
        );
      })}
      {!compact && (
        <p className="nav-hint faint">
          {tree.length === 0 ? t("Make one with +, then drag games onto it.") : hasManual ? t("Drag games onto a collection to add them.") : null}
        </p>
      )}
    </div>
  );
}
