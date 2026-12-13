// Button that records a key combination such as "Ctrl+Space".
import { useState } from "react";

import { t } from "../i18n";
const MOD_KEYS = new Set([t("Control"), t("Shift"), t("Alt"), t("Meta"), "OS"]);

/** Turn a key press into "Ctrl+Shift+Space"; null while only modifiers are held. */
export function shortcutFrom(e: React.KeyboardEvent): string | null {
  if (MOD_KEYS.has(e.key)) return null;
  let key = e.code.startsWith("Key") ? e.code.slice(3) : e.code.startsWith("Digit") ? e.code.slice(5) : e.code;
  if (key === "Backquote") key = "`";
  const parts = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win", key].filter(Boolean);
  return parts.join("+");
}

export function ShortcutButton({
  value,
  disabled = false,
  onChange,
  onRecording,
}: {
  value: string;
  disabled?: boolean;
  onChange: (shortcut: string) => void;
  onRecording?: (on: boolean) => void;
}) {
  const [recording, setRec] = useState(false);
  const set = (v: boolean) => {
    setRec(v);
    onRecording?.(v);
  };
  return (
    <button
      type="button"
      className={`btn btn-secondary shortcut-btn ${recording ? "is-recording" : ""}`}
      disabled={disabled}
      aria-label={recording ? t("Press the new key combination") : t("Shortcut {value}. Click to change", { value })}
      onClick={() => set(true)}
      onBlur={() => set(false)}
      onKeyDown={(e) => {
        if (!recording) return;
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") return set(false);
        const sc = shortcutFrom(e);
        if (!sc) return;
        set(false);
        onChange(sc);
      }}
    >
      {recording ? t("Press keys…") : <kbd>{value}</kbd>}
    </button>
  );
}
