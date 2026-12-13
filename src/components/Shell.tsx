// Application frame: title bar with window controls and the sidebar.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import type { LaunchStatus } from "../api/types";
import { navigate, openLaunchReport, openProfile, openSettings, updateSettings } from "../store/actions";
import { setState, useSettings, useStore, type Page, type SettingsSection } from "../store/store";
import { IconButton } from "./Controls";
import { Icon, type IconName } from "./Icon";
import { LibraryNav } from "./LibraryNav";
import { LogoMark, Wordmark } from "./Logo";

import { t } from "../i18n";
const appWindow = getCurrentWindow();

export function TitleBar() {
  const page = useStore((s) => s.page);
  const search = useStore((s) => s.search);
  const closeToTray = useStore((s) => s.settings?.closeToTray ?? true);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let timer: number | undefined;
    void appWindow.isMaximized().then(setMaximized);
    // Resizing sends many events; ask once it settles.
    void appWindow
      .onResized(() => {
        window.clearTimeout(timer);
        timer = window.setTimeout(() => void appWindow.isMaximized().then(setMaximized), 120);
      })
      .then((u) => (unlisten = u));
    return () => {
      window.clearTimeout(timer);
      unlisten?.();
    };
  }, []);

  const showSearch = page === "home" || page === "library";

  return (
    <header className="titlebar" data-tauri-drag-region>
      {showSearch && (
        <div className="search">
          <Icon name="search" size={15} />
          <input
            id="global-search"
            type="search"
            placeholder={t("Search games")}
            aria-label={t("Search games")}
            value={search}
            spellCheck={false}
            onChange={(e) => {
              setState({ search: e.target.value });
              if (page === "home" && e.target.value) void navigate("library");
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") setState({ search: "" });
            }}
          />
          <kbd className="faint">{t("Ctrl F")}</kbd>
        </div>
      )}
      <div className="titlebar-fill" data-tauri-drag-region />
      <div className="window-controls">
        <button aria-label={t("Minimize")} title={t("Minimize")} onClick={() => void appWindow.minimize()}>
          <Icon name="minus" size={16} />
        </button>
        <button aria-label={maximized ? t("Restore") : t("Maximize")} title={maximized ? t("Restore") : t("Maximize")} onClick={() => void appWindow.toggleMaximize()}>
          <Icon name={maximized ? "restore" : "maximize"} size={14} />
        </button>
        <button className="close" aria-label={t("Close")} title={closeToTray ? t("Close to the tray (LAMA keeps running)") : t("Exit LAMA LAUNCHER (games keep running)")} onClick={() => void appWindow.close()}>
          <Icon name="x" size={16} />
        </button>
      </div>
    </header>
  );
}

const NAV: { page: Page; label: string; icon: IconName }[] = [
  { page: "home", label: t("Home"), icon: "home" },
  { page: "library", label: t("My Games"), icon: "library" },
  { page: "profiles", label: t("Profiles"), icon: "profiles" },
  { page: "activity", label: t("Activity"), icon: "activity" },
  { page: "settings", label: t("Settings"), icon: "settings" },
];

function stateLabel(s: LaunchStatus): string {
  switch (s.state) {
    case "launching":
      return t("Starting apps…");
    case "waitingForGame":
      return t("Waiting for game…");
    case "running":
      return t("Running");
    default:
      return "";
  }
}

function NowPlaying({ collapsed }: { collapsed: boolean }) {
  const launches = useStore((s) => s.launches);
  const runs = useStore((s) => s.profileRuns);
  const list = Object.values(launches);
  const runList = Object.values(runs);
  if (list.length === 0 && runList.length === 0) return null;
  return (
    <div className="now-playing" aria-live="polite">
      {runList.map((e) =>
        collapsed ? (
          <button key={`run-${e.profileId}`} type="button" className="np-dot" title={`${e.name}: ${e.state === "running" ? "apps running" : "starting"}`} onClick={() => void openProfile(e.profileId)}>
            <Icon name={e.state === "running" ? "profiles" : "loader"} className={e.state === "running" ? "" : "spin"} />
          </button>
        ) : (
          <button key={`run-${e.profileId}`} type="button" className="np-item" onClick={() => void openProfile(e.profileId)} title={t("Open profile")}>
            <div className="np-head">
              <span className={`np-state ${e.state === "running" ? "np-running" : ""}`} />
              <span className="truncate np-name">{e.name}</span>
            </div>
            <div className="np-label faint">{e.state === "running" ? t("Apps running") : t("Starting apps…")}</div>
          </button>
        ),
      )}
      {list.map((l) =>
        collapsed ? (
          <div key={l.gameId} className="np-dot" title={`${l.gameName}: ${stateLabel(l)}`}>
            <Icon name={l.state === "running" ? "gamepad" : "loader"} className={l.state === "running" ? "" : "spin"} />
          </div>
        ) : (
          <button key={l.gameId} type="button" className="np-item" onClick={() => openLaunchReport(l.gameId)} title={t("Launch details")}>
            <div className="np-head">
              <span className={`np-state np-${l.state}`} />
              <span className="truncate np-name">{l.gameName}</span>
            </div>
            <div className="np-label faint">{stateLabel(l)}</div>
            {l.state === "launching" && (
              <ul className="np-steps">
                {l.steps.map((st, i) => (
                  <li key={i} className={`step step-${st.result}`}>
                    <StepIcon result={st.result} />
                    <span className="truncate">{st.name}</span>
                  </li>
                ))}
              </ul>
            )}
          </button>
        ),
      )}
    </div>
  );
}

export function StepIcon({ result }: { result: string }) {
  switch (result) {
    case "starting":
      return <Icon name="loader" size={13} className="spin" />;
    case "started":
      return <Icon name="check" size={13} />;
    case "alreadyRunning":
      return <Icon name="check" size={13} />;
    case "failed":
      return <Icon name="alert" size={13} />;
    case "skipped":
      return <Icon name="ban" size={13} />;
    default:
      return <Icon name="dot" size={13} />;
  }
}

export const SETTINGS_SECTIONS: { id: SettingsSection; label: string; icon: IconName }[] = [
  { id: "general", label: t("General"), icon: "settings" },
  { id: "appearance", label: t("Appearance"), icon: "sun" },
  { id: "detection", label: t("Game detection"), icon: "search" },
  { id: "launching", label: t("Launching"), icon: "zap" },
  { id: "quick", label: t("Quick menu"), icon: "search" },
  { id: "controller", label: t("Controller"), icon: "gamepad" },
  { id: "about", label: t("About"), icon: "info" },
];

function NavItems({ compact }: { compact: boolean }) {
  const page = useStore((s) => s.page);
  const section = useStore((s) => s.settingsSection);
  return (
    <>
      {NAV.map((n) => (
        <div key={n.page} className="nav-group">
          <button
            className={`nav-item ${page === n.page ? "is-active" : ""}`}
            aria-current={page === n.page ? "page" : undefined}
            aria-expanded={n.page === "settings" || n.page === "library" ? page === n.page : undefined}
            title={compact ? n.label : undefined}
            onClick={() => void (n.page === "settings" ? openSettings(page === "settings" ? section : "general") : navigate(n.page))}
          >
            <Icon name={n.icon} size={18} />
            {!compact && <span>{n.label}</span>}
            {!compact && (n.page === "settings" || n.page === "library") && (
              <Icon name="chevronDown" size={14} className={`nav-chevron ${page === "settings" ? "is-open" : ""}`} />
            )}
          </button>
          {n.page === "library" && page === "library" && <LibraryNav compact={compact} />}
          {n.page === "settings" && page === "settings" && (
            <div className="nav-sub" role="group" aria-label={t("Settings sections")}>
              {SETTINGS_SECTIONS.map((x) => (
                <button
                  key={x.id}
                  className={`nav-subitem ${section === x.id ? "is-active" : ""}`}
                  aria-current={section === x.id ? "true" : undefined}
                  title={compact ? x.label : undefined}
                  onClick={() => setState({ settingsSection: x.id })}
                >
                  {compact ? <Icon name={x.icon} size={15} /> : <span>{x.label}</span>}
                </button>
              ))}
            </div>
          )}
        </div>
      ))}
    </>
  );
}

/** Left sidebar navigation. */
export function Sidebar() {
  const collapsed = useSettings().sidebarCollapsed;
  return (
    <nav className={`sidebar ${collapsed ? "is-collapsed" : ""}`} aria-label={t("Main")}>
      <div className="brand" data-tauri-drag-region>
        {collapsed ? <LogoMark height={42} /> : <Wordmark height={80} />}
      </div>
      <div className="nav">
        <NavItems compact={collapsed} />
      </div>
      <div className="sidebar-fill" data-tauri-drag-region />
      <NowPlaying collapsed={collapsed} />
      <div className="sidebar-foot">
        <IconButton
          icon="sidebar"
          label={collapsed ? t("Expand sidebar") : t("Collapse sidebar")}
          onClick={() => updateSettings({ sidebarCollapsed: !collapsed })}
        />
      </div>
    </nav>
  );
}
