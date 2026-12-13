// Game artwork, grid card and list row.
import { memo, useState } from "react";
import { artworkUrl, programIconUrl } from "../api/client";
import type { Game, LaunchStatus } from "../api/types";
import { PLATFORM_LABELS, playtime, timeAgo } from "../lib/format";
import { createDesktopShortcut, launchGame, openActivity, openGameFolder, openLaunchReport, removeGame, stopGame, toggleFavorite, toggleHidden } from "../store/actions";
import { setState, useStore } from "../store/store";
import { IconButton } from "./Controls";
import { Icon } from "./Icon";
import { MenuButton, type MenuItem } from "./Overlays";

import { t } from "../i18n";
export function GameArt({ game, showArtwork, className = "" }: { game: Game; showArtwork: boolean; className?: string }) {
  const url = showArtwork ? artworkUrl(game) : null;
  const [failed, setFailed] = useState<string | null>(null);
  if (url && failed !== url && game.artworkIsIcon) {
    // No cover was found: show the game's own icon on a tile, not stretched.
    return (
      <div className={`art art-icon ${className}`} aria-hidden="true">
        <img src={url} alt="" decoding="async" draggable={false} onError={() => setFailed(url)} />
        <span className="truncate">{game.name}</span>
      </div>
    );
  }
  if (url && failed !== url) {
    return (
      <img
        className={`art ${className}`}
        src={url}
        alt=""
        loading="lazy"
        decoding="async"
        draggable={false}
        onError={() => setFailed(url)}
      />
    );
  }
  return (
    <div className={`art art-fallback ${className}`} aria-hidden="true" data-initial={game.name.trim().charAt(0).toUpperCase()}>
      <span>{game.name}</span>
    </div>
  );
}

/** List view: the game's program icon, or its artwork if it has none. */
function ProgramIcon({ game }: { game: Game }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <GameArt game={game} showArtwork className="row-art" />;
  return (
    <div className="row-art row-icon" aria-hidden="true">
      <img src={programIconUrl(game.id)} alt="" decoding="async" draggable={false} onError={() => setFailed(true)} />
    </div>
  );
}

function launchLabel(l: LaunchStatus | undefined): string | null {
  if (!l) return null;
  if (l.state === "running") return t("Running");
  if (l.state === "waitingForGame") return t("Starting…");
  return t("Launching…");
}

function PlayButton({ game, launch, compact }: { game: Game; launch?: LaunchStatus; compact?: boolean }) {
  const running = launch?.state === "running";
  const busy = !!launch && !running;
  const label = running ? t("Close {name}", { name: game.name }) : launchLabel(launch);
  return (
    <button
      type="button"
      className={`play-btn ${busy ? "is-busy" : ""} ${running ? "is-running" : ""} ${compact ? "is-compact" : ""}`}
      disabled={busy}
      onClick={(e) => {
        e.stopPropagation();
        void (running ? stopGame(game) : launchGame(game));
      }}
      aria-label={label ?? t("Play {name}", { name: game.name })}
      title={running ? t("{name} is running. Click to close the game.", { name: game.name }) : (label ?? t("Play {name}", { name: game.name }))}
    >
      {running ? (
        <>
          <Icon name="gamepad" size={15} className="when-idle" />
          <Icon name="x" size={15} className="when-hover" />
        </>
      ) : busy ? (
        <Icon name="loader" size={15} className="spin" />
      ) : (
        <Icon name="play" size={14} />
      )}
      {!compact &&
        (running ? (
          <>
            <span className="when-idle">{t("Running")}</span>
            <span className="when-hover">{t("Close")}</span>
          </>
        ) : (
          <span>{label ?? t("Play")}</span>
        ))}
    </button>
  );
}

function gameMenu(game: Game, busy: boolean): (MenuItem | "separator")[] {
  return [
    { label: t("Play with options…"), icon: "play", onSelect: () => void launchGame(game, true), disabled: busy },
    { label: t("Launch details"), icon: "info", onSelect: () => openLaunchReport(game.id) },
    "separator",
    { label: t("Edit…"), icon: "edit", onSelect: () => setState({ gameEditor: { mode: "edit", id: game.id } }) },
    { label: game.favorite ? t("Remove from favorites") : t("Add to favorites"), icon: "star", onSelect: () => void toggleFavorite(game) },
    { label: t("Collections…"), icon: "folder", onSelect: () => setState({ collectionsFor: game.id }) },
    { label: game.notes ? t("Notes…") : t("Add notes…"), icon: "edit", onSelect: () => setState({ notesFor: game.id }) },
    { label: t("Play history"), icon: "activity", onSelect: () => void openActivity(game.id) },
    { label: game.hidden ? t("Show in library") : t("Hide"), icon: game.hidden ? "eye" : "eyeOff", onSelect: () => void toggleHidden(game) },
    { label: t("Open install folder"), icon: "folder", onSelect: () => void openGameFolder(game), disabled: !game.installDir && !game.exePath },
    { label: t("Add desktop shortcut"), icon: "monitor", onSelect: () => void createDesktopShortcut("game", game.id) },
    "separator",
    { label: t("Remove from library"), icon: "trash", danger: true, onSelect: () => void removeGame(game) },
  ];
}

export const GameCard = memo(function GameCard({ game, showArtwork }: { game: Game; showArtwork: boolean }) {
  const launch = useStore((s) => s.launches[game.id]);
  const profileName = useStore((s) => (game.profileId ? s.profiles.find((p) => p.id === game.profileId)?.name : undefined));
  return (
    <article className={`card ${game.missing ? "is-missing" : ""}`} data-game-id={game.id} onDoubleClick={() => !launch && void launchGame(game)}>
      <div className="card-art">
        <GameArt game={game} showArtwork={showArtwork} />
        {game.missing && <span className="badge badge-warn card-badge">{t("Not found")}</span>}
        <IconButton
          icon={game.favorite ? "starFilled" : "star"}
          label={game.favorite ? t("Remove from favorites") : t("Add to favorites")}
          className={`card-fav ${game.favorite ? "is-on" : ""}`}
          onClick={() => void toggleFavorite(game)}
        />
      </div>
      <div className="card-body">
        <div className="card-text">
          <h3 className="truncate" title={game.name}>
            {game.name}
          </h3>
          <div className="card-meta faint truncate">
            {PLATFORM_LABELS[game.platform]}
            {profileName && <> · {profileName}</>}
          </div>
        </div>
        <div className="card-actions">
          <PlayButton game={game} launch={launch} compact />
          <MenuButton className="game-more" items={gameMenu(game, !!launch)} label={t("More actions for {name}", { name: game.name })} />
        </div>
      </div>
    </article>
  );
});

export const GameRow = memo(function GameRow({ game }: { game: Game }) {
  const launch = useStore((s) => s.launches[game.id]);
  const profileName = useStore((s) => (game.profileId ? s.profiles.find((p) => p.id === game.profileId)?.name : undefined));
  return (
    <div className={`row ${game.missing ? "is-missing" : ""}`} role="row" data-game-id={game.id} onDoubleClick={() => !launch && void launchGame(game)}>
      <ProgramIcon game={game} />
      <div className="row-name" role="cell">
        <span className="truncate" title={game.name}>
          {game.name}
        </span>
        {game.missing && <span className="badge badge-warn">{t("Not found")}</span>}
      </div>
      <div className="row-col col-platform muted truncate" role="cell">
        {PLATFORM_LABELS[game.platform]}
      </div>
      <div className="row-col col-profile muted truncate" role="cell">
        {profileName ?? <span className="faint">{t("No profile")}</span>}
      </div>
      <div className="row-col col-last muted truncate" role="cell">
        {timeAgo(game.lastPlayedAt)}
      </div>
      <div className="row-col col-time muted truncate" role="cell">
        {playtime(game.playtimeSecs)}
      </div>
      <div className="row-actions" role="cell">
        <IconButton
          icon={game.favorite ? "starFilled" : "star"}
          label={game.favorite ? t("Remove from favorites") : t("Add to favorites")}
          className={`fav ${game.favorite ? "is-on" : ""}`}
          onClick={() => void toggleFavorite(game)}
        />
        <PlayButton game={game} launch={launch} />
        <MenuButton className="game-more" items={gameMenu(game, !!launch)} label={t("More actions for {name}", { name: game.name })} />
      </div>
    </div>
  );
});
