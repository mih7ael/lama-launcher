// Wrap visible interface texts in t("...") so they can be translated.
//
//   node tools/i18n-wrap.mjs            dry run: counts and texts to do by hand
//   node tools/i18n-wrap.mjs --write    edit the files
//
// Handles: JSX text (with simple {values} merged into placeholders), string
// attributes such as title/label/placeholder, object fields such as
// label/title/message, and strings/templates in those places (including
// inside ?: and ||). Code values (comparisons, keys, class names, event
// names) are left alone. Anything it can't do safely is listed.
import fs from "node:fs";
import path from "node:path";
import ts from "typescript";

import { fileURLToPath } from "node:url";
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "src");
const WRITE = process.argv.includes("--write");

const TEXT_ATTRS = new Set([
  "title", "label", "description", "aria-label", "placeholder", "hint", "text", "message",
  "confirmLabel", "cancelLabel", "emptyText", "subtitle", "heading", "caption", "alt", "busyLabel",
]);
const TEXT_PROPS = new Set([
  "title", "label", "message", "confirmLabel", "cancelLabel", "text", "description", "hint",
  "placeholder", "subtitle", "detail", "note", "reason", "heading", "caption", "tooltip", "help",
]);
const SKIP_FILES = new Set(["Icon.tsx", "client.ts", "types.ts", "gamepad.ts", "store.ts", "main.tsx", "index.ts"]);
const SKIP_CALLS = /^(api\.|invoke|console\.|document\.|localStorage|querySelector|getElementById|navigate|setTimeout|addEventListener|listen|emit|classList|t$|import)/;

const files = [];
(function walk(d) {
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) {
      if (e.name !== "i18n") walk(p);
    } else if (/\.(tsx|ts)$/.test(e.name) && !e.name.endsWith(".d.ts") && !SKIP_FILES.has(e.name)) files.push(p);
  }
})(ROOT);

const hasWords = (s) => /[A-Za-z]{2,}/.test(s);
const quote = (s) => JSON.stringify(s);
const manual = [];
let total = 0;

function placeholderName(expr, used) {
  let base = "x";
  if (ts.isIdentifier(expr)) base = expr.text;
  else if (ts.isPropertyAccessExpression(expr)) base = expr.name.text === "length" && ts.isPropertyAccessExpression(expr.expression) ? expr.expression.name.text : expr.name.text;
  else if (ts.isCallExpression(expr)) {
    const c = expr.expression;
    base = ts.isIdentifier(c) ? c.text : ts.isPropertyAccessExpression(c) ? c.name.text : "x";
  }
  base = base.replace(/[^A-Za-z0-9_]/g, "") || "x";
  let name = base;
  for (let i = 2; used.has(name); i++) name = base + i;
  used.add(name);
  return name;
}

function isSimpleValue(e) {
  return (
    ts.isIdentifier(e) ||
    ts.isPropertyAccessExpression(e) ||
    ts.isElementAccessExpression(e) ||
    ts.isNumericLiteral(e) ||
    (ts.isCallExpression(e) && !e.arguments.some((a) => ts.isArrowFunction(a) || ts.isFunctionExpression(a))) ||
    ts.isNonNullExpression(e)
  );
}

for (const file of files) {
  const src = fs.readFileSync(file, "utf8");
  const sf = ts.createSourceFile(file, src, ts.ScriptTarget.Latest, true, file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const edits = [];
  const rel = path.relative(ROOT, file);
  const where = (n) => `${rel}:${sf.getLineAndCharacterOfPosition(n.getStart(sf)).line + 1}`;

  // Is this string/template in a place where it is shown to the user?
  function textContext(node) {
    let n = node;
    let p = n.parent;
    while (p && (ts.isParenthesizedExpression(p) || (ts.isConditionalExpression(p) && p.condition !== n) || (ts.isBinaryExpression(p) && [ts.SyntaxKind.BarBarToken, ts.SyntaxKind.QuestionQuestionToken, ts.SyntaxKind.AmpersandAmpersandToken].includes(p.operatorToken.kind) && p.right === n) || ts.isAsExpression(p))) {
      n = p;
      p = p.parent;
    }
    if (!p) return false;
    if (ts.isJsxExpression(p)) {
      const gp = p.parent;
      if (ts.isJsxAttribute(gp)) return TEXT_ATTRS.has(gp.name.getText(sf));
      return ts.isJsxElement(gp) || ts.isJsxFragment(gp);
    }
    if (ts.isJsxAttribute(p)) return TEXT_ATTRS.has(p.name.getText(sf));
    if (ts.isPropertyAssignment(p) && p.initializer === n) return TEXT_PROPS.has(p.name.getText(sf).replace(/["']/g, ""));
    if (ts.isCallExpression(p) && p.arguments.includes(n)) {
      const callee = p.expression.getText(sf);
      if (SKIP_CALLS.test(callee)) return false;
      if (/^(notify|notifyError|setError|setNote|setMessage|setStatus|alert|confirm)$/.test(callee)) return true;
      if (callee === "lines.push" || callee.endsWith(".push")) return /^[A-Z]/.test(n.getText(sf).slice(1));
      return false;
    }
    if (ts.isNewExpression(p) && p.expression.getText(sf) === "Error") return true;
    if (ts.isReturnStatement(p) || (ts.isArrowFunction(p) && p.body === n)) {
      // Returned text from a label helper ("Running", "Never", ...).
      const s = n.getText(sf);
      return /^["'`][A-Z]/.test(s) && hasWords(s);
    }
    if (ts.isArrayLiteralExpression(p)) {
      const s = n.getText(sf);
      return /^["'`][A-Z][a-z]+[ ,.]/.test(s) || /^["'`][A-Z][a-z]+["'`]$/.test(s) ? "array" : false;
    }
    return false;
  }

  function insideT(node) {
    for (let p = node.parent; p; p = p.parent) {
      if (ts.isCallExpression(p) && p.expression.getText(sf) === "t") return true;
      if (ts.isImportDeclaration(p) || ts.isTypeNode(p)) return true;
    }
    return false;
  }

  function wrapTemplate(node) {
    // `Closed ${name} at ${time}` -> t("Closed {name} at {time}", { name, time })
    const used = new Set();
    let text = node.head.text;
    const vars = [];
    for (const span of node.templateSpans) {
      const e = span.expression;
      const name = placeholderName(e, used);
      text += `{${name}}` + span.literal.text;
      vars.push(ts.isIdentifier(e) && e.text === name ? name : `${name}: ${e.getText(sf)}`);
    }
    return `t(${quote(text)}, { ${vars.join(", ")} })`;
  }

  function visit(node) {
    // JSX children: merge text and simple {values} into one translated text.
    if ((ts.isJsxElement(node) || ts.isJsxFragment(node)) && node.children.some((c) => ts.isJsxText(c) && hasWords(c.text))) {
      const kids = node.children;
      let i = 0;
      while (i < kids.length) {
        if (!(ts.isJsxText(kids[i]) && hasWords(kids[i].text))) {
          i++;
          continue;
        }
        // A run: JsxText and simple JsxExpressions.
        let j = i;
        while (
          j + 1 < kids.length &&
          (ts.isJsxText(kids[j + 1]) || (ts.isJsxExpression(kids[j + 1]) && kids[j + 1].expression && isSimpleValue(kids[j + 1].expression) && !ts.isStringLiteral(kids[j + 1].expression)))
        )
          j++;
        // Extend backwards over simple expressions directly before the text.
        let s = i;
        while (s - 1 >= 0 && ts.isJsxExpression(kids[s - 1]) && kids[s - 1].expression && isSimpleValue(kids[s - 1].expression) && !ts.isStringLiteral(kids[s - 1].expression)) s--;
        // Trim trailing expressions that aren't followed by text? Keep: "{n} games".
        const used = new Set();
        let text = "";
        const vars = [];
        for (let k = s; k <= j; k++) {
          const c = kids[k];
          if (ts.isJsxText(c)) {
            // JSX whitespace rules: lines are trimmed and joined with a space.
            const lines = c.text.split(/\r?\n/);
            let piece = lines.length === 1 ? lines[0] : lines.map((l, idx) => (idx === 0 ? l.trimEnd() : idx === lines.length - 1 ? l.trimStart() : l.trim())).filter((l, idx, arr) => l !== "" || idx === 0 || idx === arr.length - 1).join(" ");
            text += piece;
          } else {
            const name = placeholderName(c.expression, used);
            text += `{${name}}`;
            vars.push(ts.isIdentifier(c.expression) && c.expression.text === name ? name : `${name}: ${c.expression.getText(sf)}`);
          }
        }
        // Whitespace around the run, from the raw JSX: whitespace that
        // contains a line break disappears in JSX, a plain space stays.
        const rawFirst = ts.isJsxText(kids[s]) ? kids[s].text : "";
        const rawLast = ts.isJsxText(kids[j]) ? kids[j].text : "";
        const lead = rawFirst.match(/^\s*/)[0];
        const trail = rawLast.match(/\s*$/)[0];
        const core = text.trim().replace(/\s+/g, " ");
        if (core && hasWords(core)) {
          const start = kids[s].getStart(sf, false) ;
          const realStart = ts.isJsxText(kids[s]) ? kids[s].pos : kids[s].getStart(sf);
          const end = kids[j].end;
          const leadOut = lead && !/\n/.test(lead) ? lead : "";
          const trailOut = trail && !/\n/.test(trail) ? trail : "";
          const call = vars.length ? `t(${quote(core)}, { ${vars.join(", ")} })` : `t(${quote(core)})`;
          const sep = (x) => (x ? `{${quote(x)}}` : "");
          // Keep a space between the text and neighbouring elements.
          const before = lead ? (/\n/.test(lead) ? "\n" : sep(" ")) : "";
          const after = trail ? (/\n/.test(trail) ? "\n" : sep(" ")) : "";
          edits.push({ start: realStart, end, text: `${before}{${call}}${after}` });
          total++;
          void start; void leadOut; void trailOut;
        }
        i = j + 1;
      }
    }

    if ((ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) && hasWords(node.text) && !insideT(node)) {
      const ctx = textContext(node);
      if (ctx) {
        const p = node.parent;
        const inJsxAttr = ts.isJsxAttribute(p);
        edits.push({ start: node.getStart(sf), end: node.end, text: inJsxAttr ? `{t(${quote(node.text)})}` : `t(${quote(node.text)})` });
        total++;
      }
    }
    if (ts.isTemplateExpression(node) && !insideT(node)) {
      const staticText = node.head.text + node.templateSpans.map((s) => s.literal.text).join("");
      if (hasWords(staticText) && /[A-Za-z]{2,}.*\s|\s.*[A-Za-z]{2,}/.test(staticText)) {
        const ctx = textContext(node);
        if (ctx) {
          edits.push({ start: node.getStart(sf), end: node.end, text: wrapTemplate(node) });
          total++;
          return; // don't descend
        } else if (/^[A-Z]/.test(node.head.text) || /\b(the|and|is|are|was|of|to)\b/.test(staticText)) {
          manual.push(`${where(node)}  template  ${node.getText(sf).slice(0, 100)}`);
        }
      }
    }
    if ((ts.isStringLiteral(node)) && /^[A-Z][a-z]+( [a-z]+)+[.!?]?$/.test(node.text) && !insideT(node) && !textContext(node)) {
      const p = node.parent;
      const cmp = ts.isBinaryExpression(p) && [ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsEqualsToken].includes(p.operatorToken.kind);
      if (!cmp && !ts.isCaseClause(p) && !ts.isPropertyAssignment(p)) manual.push(`${where(node)}  string  ${node.getText(sf).slice(0, 100)}`);
      else if (cmp || ts.isCaseClause(p)) manual.push(`${where(node)}  COMPARED  ${node.getText(sf).slice(0, 100)}`);
    }
    ts.forEachChild(node, visit);
  }
  visit(sf);

  if (!edits.length) continue;
  // Drop edits nested inside others (keep the outer one).
  edits.sort((a, b) => a.start - b.start || b.end - a.end);
  const kept = [];
  for (const e of edits) {
    const last = kept[kept.length - 1];
    if (last && e.start >= last.start && e.end <= last.end) continue;
    kept.push(e);
  }
  let out = src;
  for (const e of kept.reverse()) out = out.slice(0, e.start) + e.text + out.slice(e.end);
  if (!/import \{[^}]*\bt\b[^}]*\} from "[./]+i18n"/.test(out)) {
    const rel18 = path.relative(path.dirname(file), path.join(ROOT, "i18n")).replace(/\\/g, "/");
    const spec = rel18.startsWith(".") ? rel18 : "./" + rel18;
    const m = out.match(/import \{([^}]*)\} from "(\.\.?\/)+i18n";/);
    if (m) out = out.replace(m[0], `import { t,${m[1]}} from "${spec}";`);
    else {
      const lastImport = [...out.matchAll(/^import [^;]+;\s*$/gm)].pop();
      const at = lastImport ? lastImport.index + lastImport[0].length : 0;
      out = out.slice(0, at) + `\nimport { t } from "${spec}";` + out.slice(at);
    }
  }
  console.log(`${String(kept.length).padStart(4)}  ${rel}`);
  if (WRITE) fs.writeFileSync(file, out);
}
console.log(`\n${total} texts${WRITE ? " wrapped" : " (dry run)"}.`);
if (manual.length) {
  console.log(`\nTo check by hand (${manual.length}):`);
  for (const m of manual) console.log("  " + m);
}
