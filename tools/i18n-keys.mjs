// List every translatable text and check the dictionaries.
//
//   node tools/i18n-keys.mjs              keys + per-language status
//   node tools/i18n-keys.mjs --missing de  texts German still lacks (JSON)
//   node tools/i18n-keys.mjs --prune       drop dictionary entries no longer used
//
// Texts come from t("...") / tp(n, "...", "...") in src and from tr!("...")
// plus check(..., Some("hint")) in src-tauri/src. A dictionary entry must keep
// the same {placeholders} as its English text.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const LANGS = ["de", "hr", "fr", "es", "ru", "nb"];
const PLURAL_FORMS = { hr: ["few"], ru: ["few", "many"] };
const keys = new Map(); // text -> { plural: bool, where }
const add = (text, where, plural = false) => {
  const k = keys.get(text);
  if (!k) keys.set(text, { plural, where });
  else if (plural) k.plural = true;
};

function walk(dir, ext, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, ext, out);
    else if (ext.test(e.name)) out.push(p);
  }
  return out;
}

for (const file of walk(path.join(ROOT, "src"), /\.(tsx?)$/)) {
  const sf = ts.createSourceFile(file, fs.readFileSync(file, "utf8"), ts.ScriptTarget.Latest, true, file.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const rel = path.relative(ROOT, file);
  (function visit(n) {
    if (ts.isCallExpression(n) && ts.isIdentifier(n.expression)) {
      const fn = n.expression.text;
      const lit = (a) => a && (ts.isStringLiteral(a) || ts.isNoSubstitutionTemplateLiteral(a)) ? a.text : null;
      if (fn === "t" && lit(n.arguments[0]) != null) add(lit(n.arguments[0]), rel);
      if (fn === "tp") {
        if (lit(n.arguments[1]) != null) add(lit(n.arguments[1]), rel);
        if (lit(n.arguments[2]) != null) add(lit(n.arguments[2]), rel, true);
      }
    }
    ts.forEachChild(n, visit);
  })(sf);
}

const rustUnescape = (s) => s.replace(/\\(["\\nt])/g, (_, c) => (c === "n" ? "\n" : c === "t" ? "\t" : c));
for (const file of walk(path.join(ROOT, "src-tauri", "src"), /\.rs$/)) {
  let src = fs.readFileSync(file, "utf8");
  const cut = src.search(/#\[cfg\(test\)\]\s*mod tests/);
  if (cut !== -1) src = src.slice(0, cut);
  const rel = path.relative(ROOT, file);
  for (const m of src.matchAll(/\btr!\(\s*"((?:\\.|[^"\\])*)"/g)) add(rustUnescape(m[1]), rel);
  // Launch check hints: plain Some("...") texts, translated inside check().
  if (rel.endsWith("checks.rs")) for (const m of src.matchAll(/Some\("((?:\\.|[^"\\])*)"\)/g)) add(rustUnescape(m[1]), rel);
}

const placeholders = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(",");
const dictPath = (c) => path.join(ROOT, "src", "i18n", `${c}.json`);
const load = (c) => JSON.parse(fs.readFileSync(dictPath(c), "utf8"));

const arg = process.argv[2];
if (arg === "--missing") {
  const code = process.argv[3];
  const d = load(code);
  const out = {};
  for (const [k, v] of keys) {
    if (!d[k]) out[k] = "";
    for (const f of v.plural ? PLURAL_FORMS[code] ?? [] : []) if (!d[`${k}|${f}`]) out[`${k}|${f}`] = "";
  }
  console.log(JSON.stringify(out, null, 1));
  process.exit(0);
}

console.log(`${keys.size} texts (${[...keys.values()].filter((k) => k.plural).length} with plural forms)`);
let bad = 0;
for (const code of LANGS) {
  const d = load(code);
  let missing = 0;
  const unused = [];
  for (const [k, v] of keys) {
    if (!d[k]) missing++;
    for (const f of v.plural ? PLURAL_FORMS[code] ?? [] : []) if (!d[`${k}|${f}`]) missing++;
  }
  for (const [k, v] of Object.entries(d)) {
    const base = k.replace(/\|(few|many)$/, "");
    if (!keys.has(base)) unused.push(k);
    else if (v && placeholders(v) !== placeholders(base)) {
      bad++;
      console.log(`  ${code}: placeholders differ: ${JSON.stringify(k)} -> ${JSON.stringify(v)}`);
    }
  }
  if (arg === "--prune" && unused.length) {
    for (const k of unused) delete d[k];
    fs.writeFileSync(dictPath(code), JSON.stringify(d, null, 1) + "\n");
  }
  console.log(`${code}: ${missing} missing, ${unused.length} unused`);
}
if (bad) process.exitCode = 1;
