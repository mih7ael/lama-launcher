import { useMemo } from "react";
import type { Game } from "../api/types";
import { Button, EmptyState } from "../components/Controls";
import { GameCard } from "../components/GameViews";
import { Icon } from "../components/Icon";
import { navigate, openProfile, scanLibrary } from "../store/actions";
import { setState, useSettings, useStore } from "../store/store";

import { t, tp } from "../i18n";
const ROW = 6;

function Shelf({ title, games, showArtwork }: { title: string; games: Game[]; showArtwork: boolean }) {
  if (games.length === 0) return null;
  return (
    <section className="shelf">
      <h2 className="section-title">{title}</h2>
      <div className="grid shelf-grid">
        {games.map((g) => (
          <GameCard key={g.id} game={g} showArtwork={showArtwork} />
        ))}
      </div>
    </section>
  );
}

export function HomePage() {
  const allGames = useStore((s) => s.games);
  const games = useMemo(() => allGames.filter((g) => !g.hidden), [allGames]);
  const profiles = useStore((s) => s.profiles);
  const scanning = useStore((s) => s.scanning);
  const settings = useSettings();

  const { recent, favorites, added } = useMemo(() => {
    const recent = games.filter((g) => g.lastPlayedAt).sort((a, b) => (b.lastPlayedAt ?? 0) - (a.lastPlayedAt ?? 0)).slice(0, ROW);
    const favorites = games.filter((g) => g.favorite).slice(0, ROW * 2);
    const added = [...games].sort((a, b) => b.addedAt - a.addedAt || b.id - a.id).slice(0, ROW);
    return { recent, favorites, added };
  }, [games]);

  if (games.length === 0) {
    return (
      <div className="page">
        <EmptyState
          icon="gamepad"
          title={t("Your library is empty")}
          text={t("LAMA can find games installed with Steam, Epic Games, GOG, Ubisoft Connect, EA app, Rockstar, Battle.net, Xbox, Riot Games, Amazon Games and Roblox. You can also add any game manually.")}
        >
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
    <div className="page">
      <div className="page-head">
        <h1>{t("Home")}</h1>
        <Button icon="library" onClick={() => void navigate("library")}>
{t("Open library")}
</Button>
      </div>

      <Shelf title={t("Continue playing")} games={recent} showArtwork={settings.showArtwork} />
      <Shelf title={t("Favorites")} games={favorites} showArtwork={settings.showArtwork} />

      <section className="shelf">
        <h2 className="section-title">{t("Profiles")}</h2>
        <div className="profile-chips">
          {profiles.map((p) => {
            const used = games.filter((g) => g.profileId === p.id).length;
            const apps = p.companions.filter((c) => c.enabled).length;
            return (
              <button
                key={p.id}
                className={`profile-chip ${p.enabled ? "" : "is-off"}`}
                onClick={() => void openProfile(p.id)}
              >
                <Icon name="profiles" size={16} />
                <span className="profile-chip-text">
                  <strong className="truncate">{p.name}</strong>
                  <span className="faint">
                    {tp(apps, "{count} app", "{count} apps")} · {tp(used, "{count} game", "{count} games")}
                    {!p.enabled && t(" · off")}
                  </span>
                </span>
              </button>
            );
          })}
          <button
            className="profile-chip is-new"
            onClick={() => void openProfile(null)}
          >
            <Icon name="plus" size={16} />
            <span className="profile-chip-text">
              <strong>{profiles.length ? t("Manage profiles") : t("Create a profile")}</strong>
              <span className="faint">{t("Start apps with your games")}</span>
            </span>
          </button>
        </div>
      </section>

      <Shelf title={t("Recently added")} games={added} showArtwork={settings.showArtwork} />
    </div>
  );
}
