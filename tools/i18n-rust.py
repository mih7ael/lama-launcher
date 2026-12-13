"""Make Rust messages translatable: format!("text {}", x) / "text" -> tr!(...).

    py tools/i18n-rust.py            dry run (prints the changes)
    py tools/i18n-rust.py --write

Converts the message inside AppError::new(...) and check(Level::..., ...),
plus the format!/literal messages listed in EXTRA (file, start of the text).
Placeholders get names from their argument (game.name -> {name}); a format
spec such as {:.1} is applied before translating.
"""
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src-tauri", "src")
WRITE = "--write" in sys.argv

# Other user-facing messages: (file, start of the string literal).
EXTRA = [
    ("error.rs", "Database error"), ("error.rs", "File error"), ("error.rs", "Invalid data"), ("error.rs", "Application error"),
    ("launch/apps.rs", "Could not start"),
    ("launch/checks.rs", "This profile's game arguments"),
    ("launch/mod.rs", "Priority set to"), ("launch/mod.rs", "The priority could not be changed"),
    ("launch/mod.rs", "Install or repair the"), ("launch/mod.rs", "Left {} open"),
    ("launch/stores.rs", "Closed {}"), ("launch/stores.rs", "Tried to close"),
    ("storage/mod.rs", "Your data was restored"),
    ("transfer.rs", "It used the game's profile"), ("transfer.rs", "Extra launch arguments"), ("transfer.rs", "Working folder: {d}"),
    ("transfer.rs", "The game working folder"), ("transfer.rs", "Environment variable"), ("transfer.rs", "Game priority"),
    ("transfer.rs", "Wait {} s before"),
]


def find_close(s, i):
    """Index of the ')' matching the '(' at s[i-1] (strings and chars skipped)."""
    depth = 1
    while i < len(s):
        c = s[i]
        if c == '"':
            i += 1
            while s[i] != '"':
                i += 2 if s[i] == "\\" else 1
        elif c == "'" and re.match(r"'(\\.|[^\\'])'", s[i:i + 4]):
            i = s.index("'", i + 1)
        elif c == "(" or c == "[" or c == "{":
            depth += 1
        elif c == ")" or c == "]" or c == "}":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    raise ValueError("unbalanced")


def split_args(s):
    """Split a comma-separated argument list at top level."""
    out, depth, cur, i = [], 0, "", 0
    while i < len(s):
        c = s[i]
        if c == '"':
            j = i + 1
            while s[j] != '"':
                j += 2 if s[j] == "\\" else 1
            cur += s[i:j + 1]
            i = j + 1
            continue
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        if c == "," and depth == 0:
            out.append(cur.strip())
            cur = ""
        else:
            cur += c
        i += 1
    if cur.strip():
        out.append(cur.strip())
    return out


def name_for(expr, used):
    e = expr.strip().lstrip("&*")
    e = re.sub(r"(\.(display|trim|to_string|to_string_lossy|as_str|as_deref|unwrap_or_default|clone|len)\(\))+$", "", e)
    if e.endswith(".len()"):
        e = e[:-6]
    m = re.findall(r"[A-Za-z_][A-Za-z0-9_]*", e.split("(")[0].split("::")[-1])
    base = m[-1] if m else "x"
    if base in ("self", "s", "p", "g", "x"):
        base = (m[-1] if len(m) == 1 else m[-1]) if base != "s" else "name"
    name = base
    k = 2
    while name in used:
        name, k = f"{base}{k}", k + 1
    used.add(name)
    return name


def to_tr(literal, args):
    """'"text {} {x:?}"', ['a'] -> 'tr!("text {a} {x}", a = a, x = format!("{:?}", x))'."""
    body = literal[1:-1]
    used, pos, pairs, out = set(), 0, [], ""
    i = 0
    while i < len(body):
        if body.startswith("{{", i):
            out += "{"; i += 2; continue
        if body.startswith("}}", i):
            out += "}"; i += 2; continue
        if body[i] == "{":
            j = body.index("}", i)
            inner = body[i + 1:j]
            name_part, _, spec = inner.partition(":")
            if name_part == "" or name_part.isdigit():
                idx = int(name_part) if name_part.isdigit() else pos
                if name_part == "":
                    pos += 1
                expr = args[idx]
                nm = name_for(expr, used)
            else:
                expr = name_part
                nm = name_part
                used.add(nm)
            value = f'format!("{{:{spec}}}", {expr})' if spec else expr
            if (nm, value) not in pairs:
                pairs.append((nm, value))
            out += "{" + nm + "}"
            i = j + 1
            continue
        out += body[i]
        i += 1
    if not pairs:
        return f'tr!("{out}")'
    return 'tr!("' + out + '", ' + ", ".join(f"{n} = {v}" for n, v in pairs) + ")"


def convert_arg(a):
    """A message argument: string literal or format!(...) -> tr!(...)."""
    a = a.strip()
    if a.startswith("tr!("):
        return None
    m = re.match(r'^format!\(\s*("(?:\\.|[^"\\])*")\s*(,(.*))?\)$', a, re.S)
    if m:
        args = split_args(m.group(3)) if m.group(3) else []
        return to_tr(m.group(1), args)
    if re.match(r'^"(?:\\.|[^"\\])*"$', a) and re.search(r"[A-Za-z]{2,}", a):
        return to_tr(a, [])
    return None


def process(path, rel):
    s = open(path, encoding="utf-8").read()
    orig = s
    test_at = s.find("#[cfg(test)]")
    edits = []
    # AppError::new(arg) and check(Level::X, arg, ...)
    for m in re.finditer(r"AppError::new\(|\bcheck\(\s*Level::\w+,\s*", s):
        if test_at != -1 and m.start() > test_at:
            continue
        start = m.end()
        open_at = s.rindex("(", 0, m.end()) + 1
        close = find_close(s, open_at)
        if m.group(0).startswith("AppError"):
            arg_start, arg_end = start, close
        else:
            rest = s[start:close]
            first = split_args(rest)[0]
            arg_start = start
            arg_end = start + rest.index(first) + len(first)
        arg = s[arg_start:arg_end]
        new = convert_arg(arg)
        if new:
            edits.append((arg_start, arg_end, new))
    # Listed extra messages.
    for f, prefix in EXTRA:
        if f != rel:
            continue
        for m in re.finditer(r'format!\(\s*"' + re.escape(prefix), s):
            if test_at != -1 and m.start() > test_at:
                continue
            close = find_close(s, m.start() + len("format!("))
            new = convert_arg(s[m.start():close + 1])
            if new:
                edits.append((m.start(), close + 1, new))
        for m in re.finditer(r'(?<!format!\()(?<!tr!\()"' + re.escape(prefix) + r'(?:\\.|[^"\\])*"', s):
            if s[max(0, m.start() - 8):m.start()].endswith("format!(") or (test_at != -1 and m.start() > test_at):
                continue
            new = convert_arg(m.group(0))
            if new:
                edits.append((m.start(), m.end(), new))
    if not edits:
        return 0
    edits.sort(key=lambda e: e[0], reverse=True)
    seen = []
    for a, b, new in edits:
        if any(a >= x and b <= y for x, y in seen):
            continue
        s = s[:a] + new + s[b:]
        seen.append((a, b))
        print(f"{rel}: {new[:140]}")
    if WRITE and s != orig:
        open(path, "w", encoding="utf-8", newline="").write(s)
    return len(seen)


total = 0
for dp, _, fs in os.walk(ROOT):
    for f in fs:
        if f.endswith(".rs") and f != "i18n.rs":
            p = os.path.join(dp, f)
            total += process(p, os.path.relpath(p, ROOT).replace("\\", "/"))
print(f"\n{total} messages{' converted' if WRITE else ' (dry run)'}")
