// Interface languages. English text is the key: t("Close game") looks the
// text up in the chosen language's dictionary (i18n/<code>.json, shared with
// the Rust side) and falls back to English when a text has no translation.
// Placeholders are written {name} and filled from `vars`.
//
// The language is always the Windows display language, as the backend reports
// it (ui_language), and is loaded before any page code runs.

export const LANGUAGES = [
  { code: "en", name: "English" },
  { code: "de", name: "Deutsch" },
  { code: "hr", name: "Hrvatski" },
  { code: "fr", name: "Français" },
  { code: "es", name: "Español" },
  { code: "ru", name: "Русский" },
  { code: "nb", name: "Norsk" },
] as const;

export type LanguageCode = (typeof LANGUAGES)[number]["code"];
const dictionaries = import.meta.glob<{ default: Record<string, string> }>("./*.json");

let current: LanguageCode = "en";
let dict: Record<string, string> = {};

export function t(text: string, vars?: Record<string, string | number | null | undefined>): string {
  const out = dict[text] || text;
  return vars ? fill(out, vars) : out;
}

function fill(text: string, vars: Record<string, string | number | null | undefined>): string {
  return text.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k] ?? "") : m));
}

/**
 * A text with a count: tp(n, "{count} game", "{count} games"). Languages with
 * more plural forms add them to their dictionary under the plural text plus
 * "|few" or "|many" (Croatian, Russian: 2-4 and 5+ use different words).
 */
export function tp(n: number, one: string, other: string, vars: Record<string, string | number | null | undefined> = {}): string {
  const v = { count: n, ...vars };
  if (current === "en") return fill(n === 1 ? one : other, v);
  const form = new Intl.PluralRules(locale()).select(n);
  if (form === "one") return fill(dict[one] || one, v);
  const special = dict[`${other}|${form}`];
  return fill(special || dict[other] || other, v);
}

/** The language in use (for number and date formatting). */
export function language(): LanguageCode {
  return current;
}

/** Locale for dates and numbers ("nb-NO", "de", ...). English uses the
 *  European (UK) style: day before month, 24-hour clock. */
export function locale(): string {
  return current === "nb" ? "nb-NO" : current === "en" ? "en-GB" : current;
}

function isCode(x: string): x is LanguageCode {
  return LANGUAGES.some((l) => l.code === x);
}

/** Load the dictionary for `code` (from the backend). Called once, before any page code runs. */
export async function setupLanguage(code: string): Promise<void> {
  current = isCode(code) ? code : "en";
  document.documentElement.lang = current;
  if (current === "en") return;
  const load = dictionaries[`./${current}.json`];
  if (load) dict = (await load()).default;
}
