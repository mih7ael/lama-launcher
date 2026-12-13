import { StrictMode, type ComponentType } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { setupLanguage } from "./i18n";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/layout.css";
import "./styles/components.css";
import "./styles/pages.css";

// The same page serves the main window and the small quick menu window
// (index.html#quick). Each loads only its own code.
const quick = location.hash === "#quick";
if (quick) document.documentElement.classList.add("is-quick");

// Keyboard shortcuts must never press the focused button or switch.
// - The system-wide quick menu shortcut swallows its key press, but Windows
//   still delivers the key release, and a Space release clicks a focused
//   button. So a Space release only counts if this window also saw the press.
// - Space / Enter held with Ctrl, Alt or Win is a shortcut, not a click.
let spacePressed = false;
const withModifier = (e: KeyboardEvent) => e.ctrlKey || e.altKey || e.metaKey;
window.addEventListener(
  "keydown",
  (e) => {
    if (e.key === " ") spacePressed = !withModifier(e);
    if (withModifier(e) && (e.key === " " || e.key === "Enter")) e.preventDefault();
  },
  true,
);
window.addEventListener(
  "keyup",
  (e) => {
    if (e.key !== " ") return;
    if (!spacePressed || withModifier(e)) e.preventDefault();
    spacePressed = false;
  },
  true,
);
window.addEventListener("blur", () => (spacePressed = false));

// The interface language (the Windows display language) is loaded before any
// page code, so texts computed when a module loads are translated too.
const load: Promise<ComponentType> = invoke<string>("ui_language")
  .catch(() => "en")
  .then(setupLanguage)
  .then(() =>
  quick ? import("./QuickWindow").then((m) => m.QuickWindow) : import("./App").then((m) => m.App),
);

void load.then((View) =>
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <View />
    </StrictMode>,
  ),
);
