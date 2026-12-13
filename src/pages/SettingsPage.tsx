import { useEffect, useState } from "react";
import { t } from "../i18n";
import { ShortcutButton } from "../components/ShortcutButton";
import { api } from "../api/client";
import type { CardSize, CloseStore, HotkeyStatus, LibraryView, PowerPlan } from "../api/types";
import { Button, IconButton, Segmented, Select, SettingRow, Toggle } from "../components/Controls";
import { Wordmark } from "../components/Logo";
import { SETTINGS_SECTIONS } from "../components/Shell";
import { DETECTABLE, PLATFORM_LABELS } from "../lib/format";
import { pickFolder } from "../lib/pickers";
import { confirmAction, notify, notifyError, replaceSettings, scanLibrary, updateSettings } from "../store/actions";
import { useSettings, useStore } from "../store/store";

/** One section at a time; the section is chosen under Settings in the sidebar. */
export function SettingsPage() {
  const section = useStore((s) => s.settingsSection);
  const title = SETTINGS_SECTIONS.find((x) => x.id === section)?.label ?? t("Settings");
  return (
    <div className="page page-settings">
      <div className="page-head">
        <h1>
{t("Settings")}<span className="count">{title}</span>
        </h1>
      </div>
      <div className="settings-body">
        {section === "general" && <GeneralSection />}
        {section === "appearance" && <AppearanceSection />}
        {section === "detection" && <DetectionSection />}
        {section === "launching" && <LaunchingSection />}
        {section === "quick" && <QuickSection />}
        {section === "controller" && <ControllerSection />}
        {section === "about" && <AboutSection />}
      </div>
    </div>
  );
}

function GeneralSection() {
  const s = useSettings();
  const [busy, setBusy] = useState(false);
  const resetDefaults = async () => {
    const ok = await confirmAction({
      title: t("Restore default settings?"),
      message: t("All settings go back to their defaults. Your games and profiles are kept."),
      confirmLabel: t("Restore defaults"),
    });
    if (!ok) return;
    setBusy(true);
    try {
      replaceSettings(await api.resetSettings());
      notify("success", t("Settings were reset to their defaults."));
    } catch (e) {
      notifyError(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="settings-section">
      <SettingRow title={t("Start with Windows")} description={t("Open LAMA LAUNCHER when you sign in to Windows.")}>
        <Toggle label={t("Start with Windows")} checked={s.startWithWindows} onChange={(v) => updateSettings({ startWithWindows: v })} />
      </SettingRow>
      <SettingRow
        title={t("Start in the system tray")}
        description={t("When started with Windows, stay in the tray instead of opening the window.")}
        disabled={!s.startWithWindows}
      >
        <Toggle label={t("Start in the system tray")} disabled={!s.startWithWindows} checked={s.startMinimized} onChange={(v) => updateSettings({ startMinimized: v })} />
      </SettingRow>
      <SettingRow
        title={t("Keep running in the tray when closed")}
        description={t("The close button hides LAMA to the tray, so the quick menu and play time tracking keep working. It uses very little while hidden. To quit, right-click the tray icon and choose Exit.")}
      >
        <Toggle label={t("Keep running in the tray when closed")} checked={s.closeToTray} onChange={(v) => updateSettings({ closeToTray: v })} />
      </SettingRow>
      <SettingRow title={t("Restore default settings")} description={t("Your games and profiles are not affected.")}>
        <Button busy={busy} onClick={() => void resetDefaults()}>
{t("Restore defaults")}
</Button>
      </SettingRow>
    </section>
  );
}

function AppearanceSection() {
  const s = useSettings();
  return (
    <section className="settings-section">
      <SettingRow title={t("Library layout")} description={t("The list shows each game's program icon; the grid shows cover art.")}>
        <Segmented<LibraryView>
          label={t("Library layout")}
          value={s.libraryView}
          onChange={(v) => updateSettings({ libraryView: v })}
          options={[
            { value: "grid", label: t("Grid"), icon: "library" },
            { value: "list", label: t("List"), icon: "list" },
          ]}
        />
      </SettingRow>
      <SettingRow title={t("Card size")} description={t("Size of game cards in grid view.")}>
        <Segmented<CardSize>
          label={t("Card size")}
          value={s.cardSize}
          onChange={(v) => updateSettings({ cardSize: v })}
          options={[
            { value: "small", label: t("Small") },
            { value: "medium", label: t("Medium") },
            { value: "large", label: t("Large") },
          ]}
        />
      </SettingRow>
      <SettingRow title={t("Show cover art")} description={t("Turn off to show simple name tiles. Uses less memory with large libraries.")}>
        <Toggle label={t("Show cover art")} checked={s.showArtwork} onChange={(v) => updateSettings({ showArtwork: v })} />
      </SettingRow>
    </section>
  );
}

function PowerPlanRow() {
  const s = useSettings();
  // Read from Windows when the section opens (the user may add plans there).
  const [plans, setPlans] = useState<PowerPlan[] | null>(null);
  useEffect(() => {
    let live = true;
    api.listPowerPlans().then((p) => live && setPlans(p), () => live && setPlans([]));
    return () => {
      live = false;
    };
  }, []);
  const chosen = s.gamingPowerPlan ?? "";
  const options = [
    { value: "", label: t("Don't change it") },
    ...(plans ?? []).map((p) => ({ value: p.id, label: p.active ? t("{name} (current)", { name: p.name }) : p.name })),
  ];
  if (chosen && plans && !plans.some((p) => p.id === chosen)) options.push({ value: chosen, label: t("A plan that no longer exists") });
  return (
    <SettingRow
      title={t("Power plan while playing")}
      description={t("Switches Windows to this power plan when a game starts and back to your usual plan when the last game closes. \"Don't change it\" keeps whatever plan you use.")}
    >
      <Select<string> label={t("Power plan while playing")} value={chosen} onChange={(v) => updateSettings({ gamingPowerPlan: v || null })} options={options} />
    </SettingRow>
  );
}

function LaunchingSection() {
  const s = useSettings();
  return (
    <section className="settings-section">
      <PowerPlanRow />
      <SettingRow
        title={t("Wait for game to start")}
        description={t("How long LAMA waits for a game that starts through a platform or launcher before it stops watching for it.")}
      >
        <Select<number>
          label={t("Wait for game to start")}
          value={s.gameStartTimeoutSecs}
          onChange={(v) => updateSettings({ gameStartTimeoutSecs: v })}
          options={[60, 120, 180, 300, 600, 900].map((v) => ({ value: v, label: t("{m} min", { m: v / 60 }) }))}
        />
      </SettingRow>
      <SettingRow
        title={t("Close store apps when playing")}
        description={t("Closes the game's store app, such as Epic Games Launcher or Steam, so it doesn't stay in the background. It is never closed while another game from that store is running.")}
      >
        <Select<CloseStore>
          label={t("Close store apps when playing")}
          value={s.closeStore}
          onChange={(v) => updateSettings({ closeStore: v })}
          options={[
            { value: "off", label: t("Never") },
            { value: "afterGame", label: t("After the game closes") },
            { value: "whenRunning", label: t("As soon as the game runs") },
          ]}
        />
      </SettingRow>
      {s.closeStore === "whenRunning" && (
        <p className="setting-note faint">
{t("Closed about 20 seconds after the game starts for Epic Games, GOG Galaxy and Battle.net, whose games keep running without them. Steam, EA app and Ubisoft Connect games need their app, so those are closed after the game instead. If a game stops working without its store app, choose \"After the game closes\".")}
</p>
      )}
    </section>
  );
}

function DetectionSection() {
  const s = useSettings();
  const scanning = useStore((st) => st.scanning);
  const lastScan = useStore((st) => st.lastScan);

  return (
    <section className="settings-section">
      <SettingRow
        title={t("Scan for games")}
        description={
          lastScan
            ? t("Last scan: {found} games found in {toFixed} s.", { found: lastScan.found, toFixed: (lastScan.durationMs / 1000).toFixed(1) })
            : t("Look for newly installed, moved or uninstalled games.")
        }
      >
        <Button icon="refresh" busy={scanning} onClick={() => void scanLibrary()}>
          {scanning ? t("Scanning…") : t("Scan now")}
        </Button>
      </SettingRow>
      <SettingRow title={t("Scan when LAMA starts")} description={t("A quick, one-time check of installed games each time LAMA opens.")}>
        <Toggle label={t("Scan when LAMA starts")} checked={s.scanOnStartup} onChange={(v) => updateSettings({ scanOnStartup: v })} />
      </SettingRow>
      <div className="setting-block">
        <div className="setting-title">{t("Platforms")}</div>
        <div className="setting-desc">{t("Choose which platforms are checked for installed games.")}</div>
        <div className="platform-grid">
          {DETECTABLE.map((p) => (
            <label key={p} className="check-row">
              <input
                type="checkbox"
                checked={s.sources[p]}
                onChange={(e) => updateSettings({ sources: { ...s.sources, [p]: e.target.checked } })}
              />
              <span>{PLATFORM_LABELS[p]}</span>
            </label>
          ))}
        </div>
      </div>
      <div className="setting-block">
        <div className="section-row">
          <div>
            <div className="setting-title">{t("Extra game folders")}</div>
            <div className="setting-desc">{t("Each sub-folder with a game program is added to your library — useful for games without a platform.")}</div>
          </div>
          <Button
            icon="plus"
            onClick={async () => {
              const d = await pickFolder(t("Choose a folder that contains games"));
              if (d) updateSettings({ scanFolders: [...s.scanFolders, d] });
            }}
          >
{t("Add folder")}
</Button>
        </div>
        {s.scanFolders.length > 0 && (
          <ul className="folder-list">
            {s.scanFolders.map((f) => (
              <li key={f}>
                <span className="truncate mono">{f}</span>
                <IconButton icon="x" label={t("Remove {f}", { f })} onClick={() => updateSettings({ scanFolders: s.scanFolders.filter((x) => x !== f) })} />
              </li>
            ))}
          </ul>
        )}
      </div>
      <SettingRow
        title={t("Download cover art")}
        description={t("Look up covers for games without artwork from Steam, GOG and Epic Games. Only the image is downloaded; it is stored in the LAMA data folder. When nothing matches, the game's own icon is used.")}
      >
        <Toggle label={t("Download cover art")} checked={s.downloadArtwork} onChange={(v) => updateSettings({ downloadArtwork: v })} />
      </SettingRow>
      <SettingRow
        title={t("Import playtime from Steam and GOG Galaxy")}
        description={t("During each scan, reads the playtime Steam and GOG Galaxy keep on this PC. LAMA keeps the larger number, so time is never counted twice. Other stores keep playtime only online.")}
      >
        <Toggle
          label={t("Import playtime from Steam and GOG Galaxy")}
          checked={s.importPlaytime}
          onChange={(v) => {
            // Import right away: scan once the setting is saved.
            void updateSettings({ importPlaytime: v }).then(() => {
              if (v) void scanLibrary(true);
            });
          }}
        />
      </SettingRow>
      <p className="setting-note faint">
{t("Detection reads each platform's own install records on every drive, plus the extra folders above. Games installed by copying files without a platform, or by platforms not listed here, can be added with an extra folder or manually. Xbox / Microsoft Store games are found when installed in an Xbox games folder.")}
</p>
    </section>
  );
}

/** Versions before 1.0 are betas. */
function displayVersion(v: string): string {
  return v.startsWith("0.") ? `${v} beta` : v;
}

function AboutSection() {
  const version = useStore((s) => s.version);
  const dataDir = useStore((s) => s.dataDir);
  return (
    <section className="settings-section">
      <div className="about">
        <Wordmark height={96} className="about-logo" />
        <div className="about-text">
          <div>{t("Version {version}", { version: displayVersion(version) })}</div>
          <div className="faint">{t("No account, no tracking. The only network access is the optional cover art download.")}</div>
          <div className="faint about-path">
{t("Data folder:")}{" "}<span className="mono">{dataDir}</span>
          </div>
          <div className="about-actions">
            <Button icon="external" onClick={() => void api.openLink("discord").catch(notifyError)}>
{t("Discord: help and bug reports")}
</Button>
            <Button icon="download" onClick={() => void api.openLink("releases").catch(notifyError)}>
{t("Check for updates")}
</Button>
            <Button icon="folder" onClick={() => void api.openDataFolder().catch(notifyError)}>
{t("Open data folder")}
</Button>
          </div>
        </div>
      </div>
    </section>
  );
}

function QuickSection() {
  const s = useSettings();
  const [status, setStatus] = useState<HotkeyStatus | null>(null);
  const [recording, setRecording] = useState(false);
  useEffect(() => {
    api.hotkeyStatus().then(setStatus, () => setStatus(null));
  }, [s.quickLauncher, s.quickLauncherShortcut]);
  return (
    <section className="settings-section">
      <SettingRow
        title={t("Quick menu shortcut")}
        description={t("Opens a small quick menu from anywhere in Windows, without opening LAMA: search, play or stop games and switch profiles. While it is on, other programs can't use this key combination.")}
      >
        <Toggle label={t("Quick menu shortcut")} checked={s.quickLauncher} onChange={(v) => updateSettings({ quickLauncher: v })} />
      </SettingRow>
      <SettingRow title={t("Shortcut")} description={recording ? t("Press the new key combination. Esc cancels.") : t("Use Ctrl, Alt or Win with one other key.")} disabled={!s.quickLauncher}>
        <ShortcutButton
          value={s.quickLauncherShortcut}
          disabled={!s.quickLauncher}
          onRecording={setRecording}
          onChange={(sc) => updateSettings({ quickLauncherShortcut: sc })}
        />
      </SettingRow>
      {s.quickLauncher && status && (status.error ? <div className="hint-box is-warn" role="alert">{status.error}</div> : status.active && <p className="setting-note faint">{t("{shortcut} is ready.", { shortcut: status.shortcut })}</p>)}
    </section>
  );
}

const PAD_ACTIONS: [string, string][] = [
  [t("D-pad / left stick"), t("Move between items")],
  ["A", t("Select")],
  ["B", t("Back / close")],
  ["Y", t("Play the selected game")],
  ["X", t("More actions for the selected game")],
  ["LB / RB", t("Previous / next page")],
  [t("Menu"), t("Search games")],
];

function ControllerSection() {
  const s = useSettings();
  return (
    <section className="settings-section">
      <SettingRow
        title={t("Controller mode")}
        description={t("Use an Xbox-compatible controller to move around LAMA, open profiles and play games. Mouse and keyboard keep working. When this is off, LAMA doesn't read the controller at all; when it's on, only while LAMA is in front.")}
      >
        <Toggle label={t("Controller mode")} checked={s.controllerMode} onChange={(v) => updateSettings({ controllerMode: v })} />
      </SettingRow>
      <div className="pad-map" aria-label={t("Controller buttons")}>
        {PAD_ACTIONS.map(([b, a]) => (
          <div key={b} className="pad-map-row">
            <kbd>{b}</kbd>
            <span>{a}</span>
          </div>
        ))}
      </div>
      {s.controllerMode && <p className="setting-note faint">{t("Press any button on the controller so Windows hands it to LAMA. A bar with the buttons appears at the bottom while a controller is in use.")}</p>}
    </section>
  );
}
