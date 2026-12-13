import { useEffect } from "react";
import { setControllerMode } from "./lib/gamepad";
import { LaunchDialog, LaunchReport } from "./components/LaunchViews";
import { ConfirmDialog, Toasts } from "./components/Overlays";
import { Sidebar, TitleBar } from "./components/Shell";
import { GameDialog } from "./pages/GameDialog";
import { HomePage } from "./pages/HomePage";
import { LibraryPage } from "./pages/LibraryPage";
import { LibraryDialogs } from "./components/LibraryDialogs";
import { ActivityPage } from "./pages/ActivityPage";
import { ProfilesPage } from "./pages/ProfilesPage";
import { SettingsPage } from "./pages/SettingsPage";
import { init, navigate } from "./store/actions";
import { getState, setState, useStore, type Page } from "./store/store";

import { t } from "./i18n";
const PAD_PAGES: Page[] = ["home", "library", "profiles", "activity", "settings"];

/** Controller buttons, shown while a controller is in use. */
function PadHints() {
  const hints: [string, string][] = [
    ["A", t("Select")],
    ["B", t("Back")],
    ["Y", t("Play")],
    ["X", t("Options")],
    ["LB RB", t("Pages")],
    ["☰", t("Search")],
  ];
  return (
    <div className="pad-hints" aria-hidden="true">
      {hints.map(([b, t]) => (
        <span key={b}>
          <kbd>{b}</kbd> {t}
        </span>
      ))}
    </div>
  );
}


/** Jump to the game search box (Ctrl+F, controller Menu button). */
function focusSearch() {
  if (getState().page !== "home" && getState().page !== "library") void navigate("library");
  window.setTimeout(() => document.getElementById("global-search")?.focus(), 0);
}

export function App() {
  const ready = useStore((s) => s.ready);
  const loadError = useStore((s) => s.loadError);
  const controllerMode = useStore((s) => s.settings?.controllerMode ?? false);
  const padActive = useStore((s) => s.padActive);
  const page = useStore((s) => s.page);

  useEffect(() => {
    void init();
  }, []);

  useEffect(() => {
    setControllerMode(controllerMode, {
      back: () => {
        const s = getState();
        if (s.page === "profiles" && s.selectedProfileId !== null) void navigate("profiles");
        else if (s.page !== "home") void navigate("home");
      },
      page: (step) => {
        const i = PAD_PAGES.indexOf(getState().page);
        void navigate(PAD_PAGES[(i + step + PAD_PAGES.length) % PAD_PAGES.length]);
      },
      search: focusSearch,
      active: (on) => setState({ padActive: on }),
    });
  }, [controllerMode]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key === "f") {
        e.preventDefault();
        focusSearch();
      }
    };
    // Block the browser's own context menu and reload shortcuts in production.
    // Right-clicking a game or a collection opens its ⋯ menu.
    const onContext = (e: MouseEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest("input, textarea")) return;
      const menu = t.closest("[data-game-id], .nav-subrow")?.querySelector<HTMLButtonElement>("button.game-more, button.lib-nav-menu");
      if (menu) {
        e.preventDefault();
        if (menu.getAttribute("aria-expanded") !== "true") menu.click();
        return;
      }
      if (import.meta.env.PROD) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("contextmenu", onContext);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("contextmenu", onContext);
    };
  }, []);

  if (loadError) {
    return (
      <div className="boot-error">
        <h1>{t("LAMA LAUNCHER could not start")}</h1>
        <p className="muted">{loadError}</p>
      </div>
    );
  }
  if (!ready) return <div className="boot" />;

  return (
    <div className="app">
      <Sidebar />
      <div className="main">
        <TitleBar />
        <main className="content">
          {page === "home" && <HomePage />}
          {page === "library" && <LibraryPage />}
          {page === "profiles" && <ProfilesPage />}
          {page === "activity" && <ActivityPage />}
          {page === "settings" && <SettingsPage />}
        </main>
      </div>
      <GameDialog />
      <LaunchDialog />
      <LaunchReport />
      <LibraryDialogs />
      {controllerMode && padActive && <PadHints />}
      <ConfirmDialog />
      <Toasts />
    </div>
  );
}
