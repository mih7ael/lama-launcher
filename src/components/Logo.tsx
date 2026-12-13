// The LAMA logo: the llama forms the "L" of "LAMA", with "LAUNCHER"
// underneath. It is one image so the lettering matches the llama exactly.
// The same llama is the app icon (window, taskbar, tray, shortcuts and
// installer). Both images come from `generate_brand_assets` in icons.rs.
import llama from "../assets/brand/llama.png";
import wordmark from "../assets/brand/wordmark.png";

import { t } from "../i18n";
const WORD_RATIO = 596 / 270;
const LLAMA_RATIO = 97 / 128;

/** Full logo. */
export function Wordmark({ height, className = "" }: { height: number; className?: string }) {
  return (
    <img
      src={wordmark}
      height={height}
      width={Math.round(height * WORD_RATIO)}
      alt={t("LAMA LAUNCHER")}
      className={`wordmark ${className}`}
      draggable={false}
      decoding="async"
    />
  );
}

/** The llama on its own (collapsed sidebar). */
export function LogoMark({ height, className = "" }: { height: number; className?: string }) {
  return (
    <img
      src={llama}
      height={height}
      width={Math.round(height * LLAMA_RATIO)}
      alt={t("LAMA LAUNCHER")}
      className={`logo-mark ${className}`}
      draggable={false}
    />
  );
}
