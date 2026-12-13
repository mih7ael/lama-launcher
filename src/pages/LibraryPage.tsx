import { useEffect, useMemo, useState } from "react";
import type { Game, Platform } from "../api/types";
import { Button, EmptyState, Segmented, Select } from "../components/Controls";
import { GameCard, GameRow } from "../components/GameViews";
import { AddGamesDialog } from "../components/LibraryDialogs";
import { collectionMenu, RECENT_DAYS, scopeGames, VIEWS } from "../components/LibraryNav";
import { MenuButton } from "../components/Overlays";
import { collectionPath } from "../lib/collections";
import { PLATFORM_LABELS } from "../lib/format";
import { byCustomOrder, reorderGame, scanLibrary, updateSettings } from "../store/actions";
import { setReorder } from "../lib/drag";
import { setState, useSettings, useStore } from "../store/store";
import { StorageView } from "./StorageView";

import { t } from "../i18n";
type Sort = "name" | "recent" | "added" | "playtime" | "custom";

const SORTERS: Record<Sort, (a: Game, b: Game) => number> = {
  name: (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
  recent: (a, b) => (b.lastPlayedAt ?? 0) - (a.lastPlayedAt ?? 0) || SORTERS.name(a, b),
  added: (a, b) => b.addedAt - a.addedAt || b.id - a.id,
  playtime: (a, b) => b.playtimeSecs - a.playtimeSecs || SORTERS.name(a, b),
  custom: byCustomOrder,
};

// The chosen sort is remembered on this PC (a few bytes in the webview's storage).
const SORT_KEY = "lama.librarySort";
function savedSort(): Sort {
  const s = localStorage.getItem(SORT_KEY);
  return s && s in SORTERS ? (s as Sort) : "name";
}

export function LibraryPage() {
  const games = useStore((s) => s.games);
  const collections = useStore((s) => s.collections);
  const scope = useStore((s) => s.libraryScope);
  const search = useStore((s) => s.search);
  const scanning = useStore((s) => s.scanning);
  const settings = useSettings();
  const [platform, setPlatform] = useState<Platform | "all">("all");
  const [sort, setSortState] = useState<Sort>(savedSort);
  const setSort = (s: Sort) => {
    setSortState(s);
    localStorage.setItem(SORT_KEY, s);
  };
  // Dragging a game onto another one moves it, only in the custom order.
  useEffect(() => {
    setReorder(sort === "custom" ? (id, target, after) => void reorderGame(id, target, after) : null);
    return () => setReorder(null);
  }, [sort]);
  const [adding, setAdding] = useState(false);

  const collection = scope.kind === "collection" ? collections.find((c) => c.id === scope.id) : undefined;
  const inScope = useMemo(() => scopeGames(scope, games, collections), [scope, games, collections]);
  const platforms = useMemo(() => Array.from(new Set(inScope.map((g) => g.platform))), [inScope]);

  const visible = useMemo(() => {
    const q = search.trim().toLowerCase();
    return inScope
      .filter(
        (g) =>
          (!q || g.name.toLowerCase().includes(q)) && (platform === "all" || g.platform === platform),
      )
      .sort(SORTERS[sort]);
  }, [inScope, search, platform, sort]);

  const filtered = search || platform !== "all";
  const clear = () => {
    setPlatform("all");
    setState({ search: "" });
  };

  const title =
    scope.kind === "collection" ? (collection ? collectionPath(collections, collection.id) : "Collection") : (VIEWS.find((v) => v.kind === scope.kind)?.label ?? "My Games");

  let empty: { title: string; text: string; action?: React.ReactNode };
  switch (scope.kind) {
    case "favorites":
      empty = { title: t("No favorites yet"), text: t("Mark games with the star to find them here.") };
      break;
    case "recent":
      empty = { title: t("Nothing played recently"), text: t("Games you played in the last {RECENT_DAYS} days show up here.", { RECENT_DAYS }) };
      break;
    case "hidden":
      empty = { title: t("No hidden games"), text: t("Games you hide are kept here, out of Home and the library.") };
      break;
    case "missing":
      empty = { title: t("Every game was found"), text: t("Games the last scan could not find show up here.") };
      break;
    case "collection":
      empty = collection?.rules
        ? { title: t("No games match"), text: t("No games match this smart collection's rules yet."), action: <Button onClick={() => setState({ collectionDialog: { mode: "edit", id: collection.id } })}>{t("Edit rules")}</Button> }
        : {
            title: t("This collection is empty"),
            text: t("Drag games onto this collection in the sidebar, or add them here."),
            action: collection && (
              <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>
{t("Add games")}
</Button>
            ),
          };
      break;
    default:
      empty = { title: t("No games"), text: "" };
  }

  if (games.length === 0) {
    return (
      <div className="page page-library">
        <div className="page-head">
          <h1>{t("My Games")}</h1>
        </div>
        <EmptyState icon="gamepad" title={t("No games yet")} text={t("Scan your PC for installed games, or add one manually.")}>
          <Button variant="primary" icon="refresh" busy={scanning} onClick={() => void scanLibrary()}>
{t("Scan for games")}
</Button>
          <Button icon="plus" onClick={() => setState({ gameEditor: { mode: "add" } })}>
{t("Add a game manually")}
</Button>
        </EmptyState>
      </div>
    );
  }

  return (
    <div className="page page-library">
      <div className="library-main">
        <div className="page-head">
          <h1 className="truncate">
            {title} {scope.kind !== "storage" && <span className="count">{inScope.length}</span>}
          </h1>
          <div className="page-actions">
            {collection && !collection.rules && (
              <Button icon="plus" onClick={() => setAdding(true)}>
{t("Add games")}
</Button>
            )}
            {collection && (
              <MenuButton items={collectionMenu(collection)} label={t("Actions for {name}", { name: collection.name })} />
            )}
            {!collection && scope.kind !== "storage" && (
              <>
                <Button icon="refresh" busy={scanning} onClick={() => void scanLibrary()} title={t("Look for newly installed or moved games")}>
                  {scanning ? t("Scanning…") : t("Scan")}
                </Button>
                <Button variant="primary" icon="plus" onClick={() => setState({ gameEditor: { mode: "add" } })}>
{t("Add game")}
</Button>
              </>
            )}
          </div>
        </div>

        {scope.kind === "storage" ? (
          <StorageView />
        ) : (
          <>
            {inScope.length > 0 && (
              <div className="toolbar">
                {platforms.length > 1 && (
                  <Select<Platform | "all">
                    label={t("Platform")}
                    value={platform}
                    onChange={setPlatform}
                    options={[{ value: "all", label: t("All platforms") }, ...platforms.map((p) => ({ value: p, label: PLATFORM_LABELS[p] }))]}
                  />
                )}
                <div className="toolbar-fill">
                  {sort === "custom" && visible.length > 1 && <span className="faint small toolbar-hint">{t("Drag games to change their order.")}</span>}
                </div>
                <Select<Sort>
                  label={t("Sort by")}
                  value={sort}
                  onChange={setSort}
                  options={[
                    { value: "name", label: t("Name") },
                    { value: "recent", label: t("Recently played") },
                    { value: "added", label: t("Recently added") },
                    { value: "playtime", label: t("Most played") },
                    { value: "custom", label: t("Custom order") },
                  ]}
                />
                <Segmented
                  label={t("Layout")}
                  value={settings.libraryView}
                  onChange={(v) => updateSettings({ libraryView: v })}
                  options={[
                    { value: "grid", label: "", icon: "library", title: t("Grid") },
                    { value: "list", label: "", icon: "list", title: t("List") },
                  ]}
                />
              </div>
            )}

            {inScope.length === 0 ? (
              <EmptyState icon={scope.kind === "collection" ? "folder" : "gamepad"} title={empty.title} text={empty.text}>
                {empty.action}
              </EmptyState>
            ) : visible.length === 0 ? (
              <EmptyState icon="search" title={t("No matching games")} text={t("Nothing here matches the current search and filters.")}>
                {filtered && <Button onClick={clear}>{t("Clear filters")}</Button>}
              </EmptyState>
            ) : settings.libraryView === "grid" ? (
              <div className={`grid size-${settings.cardSize}`}>
                {visible.map((g) => (
                  <GameCard key={g.id} game={g} showArtwork={settings.showArtwork} />
                ))}
              </div>
            ) : (
              <div className="rows with-art" role="table" aria-label={t("Games")}>
                <div className="row row-head" role="row">
                  <span />
                  <span role="columnheader">{t("Name")}</span>
                  <span role="columnheader" className="col-platform truncate" title={t("Platform")}>{t("Platform")}</span>
                  <span role="columnheader" className="col-profile truncate" title={t("Profile")}>{t("Profile")}</span>
                  <span role="columnheader" className="col-last truncate" title={t("Last played")}>{t("Last played")}</span>
                  <span role="columnheader" className="col-time truncate" title={t("Play time")}>{t("Play time")}</span>
                  <span />
                </div>
                {visible.map((g) => (
                  <GameRow key={g.id} game={g} />
                ))}
              </div>
            )}
          </>
        )}
      </div>
      {adding && collection && <AddGamesDialog collection={collection} onClose={() => setAdding(false)} />}
    </div>
  );
}
