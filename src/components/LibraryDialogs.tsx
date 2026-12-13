// Library dialogs: create/edit collections (with smart rules), a game's
// collections, game notes, and adding games to a collection.
import { useMemo, useState } from "react";
import { api, errorText } from "../api/client";
import type { Collection, Platform, Rule, SmartRules } from "../api/types";
import { collectionGames, descendants, flatTree, smartMatches } from "../lib/collections";
import { PLATFORM_LABELS } from "../lib/format";
import { notify, notifyError, upsertGame } from "../store/actions";
import { getState, setState, useStore } from "../store/store";
import { Button, Field, IconButton, Segmented, Select } from "./Controls";
import { Modal } from "./Overlays";

import { t, tp } from "../i18n";
export function LibraryDialogs() {
  const dialog = useStore((s) => s.collectionDialog);
  const collectionsFor = useStore((s) => s.collectionsFor);
  const notesFor = useStore((s) => s.notesFor);
  return (
    <>
      {dialog && <CollectionDialog key={JSON.stringify(dialog)} />}
      {collectionsFor != null && <GameCollectionsDialog key={collectionsFor} gameId={collectionsFor} />}
      {notesFor != null && <NotesDialog key={notesFor} gameId={notesFor} />}
    </>
  );
}

type RuleKind = Rule["kind"];

const RULE_LABELS: Record<RuleKind, string> = {
  platform: t("Platform"),
  tag: t("Tag"),
  favorite: t("Favorite"),
  playedWithin: t("Played in the last…"),
  neverPlayed: t("Never played"),
  playtimeAtLeast: t("Play time at least…"),
  hasProfile: t("Has a profile"),
  missing: t("Not found by the last scan"),
};

function defaultRule(kind: RuleKind, platforms: Platform[], tags: string[]): Rule {
  switch (kind) {
    case "platform":
      return { kind, platform: platforms[0] ?? "steam", not: false };
    case "tag":
      return { kind, tag: tags[0] ?? "", not: false };
    case "playedWithin":
      return { kind, days: 14, not: false };
    case "playtimeAtLeast":
      return { kind, hours: 10, not: false };
    case "hasProfile":
      return { kind, profileId: null, not: false };
    default:
      return { kind, not: false } as Rule;
  }
}

function CollectionDialog() {
  const dialog = useStore((s) => s.collectionDialog)!;
  const collections = useStore((s) => s.collections);
  const games = useStore((s) => s.games);
  const profiles = useStore((s) => s.profiles);
  const editing = dialog.mode === "edit" ? collections.find((c) => c.id === dialog.id) : undefined;
  const smart = dialog.mode === "new" ? dialog.smart : !!editing?.rules;

  const platforms = useMemo(() => Array.from(new Set(games.map((g) => g.platform))), [games]);
  const tags = useMemo(() => Array.from(new Set(games.flatMap((g) => g.tags))).sort((a, b) => a.localeCompare(b)), [games]);

  const [name, setName] = useState(editing?.name ?? (smart ? t("New smart collection") : t("New collection")));
  const [parentId, setParentId] = useState<number | null>(editing ? editing.parentId : dialog.mode === "new" ? dialog.parentId : null);
  const [rules, setRules] = useState<SmartRules>(
    editing?.rules ?? { matchAll: true, rules: [{ kind: "favorite", not: false }] },
  );
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const close = () => setState({ collectionDialog: null });
  if (dialog.mode === "edit" && !editing) return null;

  // A collection can't be moved into itself or a collection inside it.
  const blocked = new Set(editing ? descendants(collections, editing.id).map((c) => c.id) : []);
  const parentOptions = [
    { value: 0, label: t("Top level") },
    ...flatTree(collections)
      .filter(({ c }) => !blocked.has(c.id))
      .map(({ c, depth }) => ({ value: c.id, label: `${" ".repeat(depth)}${c.name}` })),
  ];

  const matching = smart ? games.filter((g) => !g.hidden && smartMatches(rules, g)).length : 0;

  const setRule = (i: number, r: Rule) => setRules((x) => ({ ...x, rules: x.rules.map((y, j) => (j === i ? r : y)) }));
  // Game tags were removed; a tag rule saved earlier still shows (so it can be
  // seen and removed), but no new one can be made.
  const kindOptions = (current: RuleKind) =>
    (Object.keys(RULE_LABELS) as RuleKind[]).filter((k) => k !== "tag" || current === "tag").map((k) => ({ value: k, label: RULE_LABELS[k] }));

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const r = smart ? rules : null;
      const saved = editing
        ? await api.updateCollection(editing.id, name, parentId, r)
        : await api.createCollection(name, parentId, r);
      setState((s) => ({
        collections: editing ? s.collections.map((c) => (c.id === saved.id ? saved : c)) : [...s.collections, saved],
        collectionDialog: null,
        ...(editing ? {} : { libraryScope: { kind: "collection" as const, id: saved.id } }),
      }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      title={editing ? t("Edit \"{name}\"", { name: editing.name }) : smart ? t("New smart collection") : t("New collection")}
      onClose={close}
      width={smart ? 640 : 480}
      footer={
        <>
          {error ? (
            <span className="form-error foot-left" role="alert">
              {error}
            </span>
          ) : (
            smart && <span className="faint foot-left">{tp(matching, "{count} game matches", "{count} games match")}</span>
          )}
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button variant="primary" busy={saving} onClick={() => void save()}>
            {editing ? t("Save") : t("Create")}
          </Button>
        </>
      }
    >
      <div className="form-grid">
        <Field label={t("Name")}>
          {(id) => <input id={id} className="input" value={name} maxLength={120} onChange={(e) => setName(e.target.value)} />}
        </Field>
        <Field label={t("Inside")} hint={t("Collections can hold other collections, like folders.")}>
          {(id) => <Select<number> id={id} label={t("Inside")} value={parentId ?? 0} onChange={(v) => setParentId(v === 0 ? null : v)} options={parentOptions} />}
        </Field>
        {smart && (
          <div className="rules">
            <div className="rules-head">
              <span>{t("Games that match")}</span>
              <Segmented<"all" | "any">
                label={t("Match")}
                value={rules.matchAll ? "all" : "any"}
                onChange={(v) => setRules((x) => ({ ...x, matchAll: v === "all" }))}
                options={[
                  { value: "all", label: t("All rules") },
                  { value: "any", label: t("Any rule") },
                ]}
              />
            </div>
            {rules.rules.map((r, i) => (
              <div key={i} className="rule-row">
                <Select<RuleKind>
                  label={t("Rule")}
                  value={r.kind}
                  onChange={(k) => setRule(i, defaultRule(k, platforms, tags))}
                  options={kindOptions(r.kind)}
                />
                <Select<"is" | "not">
                  label={t("Is or is not")}
                  className="rule-not"
                  value={r.not ? "not" : "is"}
                  onChange={(v) => setRule(i, { ...r, not: v === "not" })}
                  options={[
                    { value: "is", label: t("is") },
                    { value: "not", label: t("is not") },
                  ]}
                />
                <div className="rule-value">
                  {r.kind === "platform" && (
                    <Select<Platform>
                      label={t("Platform")}
                      value={r.platform}
                      onChange={(v) => setRule(i, { ...r, platform: v })}
                      options={(Object.keys(PLATFORM_LABELS) as Platform[]).map((p) => ({ value: p, label: PLATFORM_LABELS[p] }))}
                    />
                  )}
                  {r.kind === "tag" && (
                    <Select<string> label={t("Tag")} value={r.tag} onChange={(v) => setRule(i, { ...r, tag: v })} options={tags.map((t) => ({ value: t, label: t }))} />
                  )}
                  {r.kind === "playedWithin" && (
                    <span className="rule-num">
                      <input
                        type="number"
                        className="input"
                        aria-label={t("Days")}
                        min={1}
                        max={3650}
                        value={r.days}
                        onChange={(e) => setRule(i, { ...r, days: Math.max(1, Math.min(3650, Number(e.target.value) || 1)) })}
                      />
{t("days")}
</span>
                  )}
                  {r.kind === "playtimeAtLeast" && (
                    <span className="rule-num">
                      <input
                        type="number"
                        className="input"
                        aria-label={t("Hours")}
                        min={0}
                        max={100000}
                        value={r.hours}
                        onChange={(e) => setRule(i, { ...r, hours: Math.max(0, Math.min(100000, Number(e.target.value) || 0)) })}
                      />
{t("hours")}
</span>
                  )}
                  {r.kind === "hasProfile" && (
                    <Select<number>
                      label={t("Profile")}
                      value={r.profileId ?? 0}
                      onChange={(v) => setRule(i, { ...r, profileId: v === 0 ? null : v })}
                      options={[{ value: 0, label: t("Any profile") }, ...profiles.map((p) => ({ value: p.id, label: p.name }))]}
                    />
                  )}
                </div>
                <IconButton
                  icon="trash"
                  label={t("Remove rule")}
                  disabled={rules.rules.length === 1}
                  onClick={() => setRules((x) => ({ ...x, rules: x.rules.filter((_, j) => j !== i) }))}
                />
              </div>
            ))}
            {rules.rules.length < 20 && (
              <Button icon="plus" onClick={() => setRules((x) => ({ ...x, rules: [...x.rules, defaultRule("platform", platforms, tags)] }))}>
{t("Add rule")}
</Button>
            )}
          </div>
        )}
      </div>
    </Modal>
  );
}

function GameCollectionsDialog({ gameId }: { gameId: number }) {
  const game = useStore((s) => s.games.find((g) => g.id === gameId));
  const collections = useStore((s) => s.collections);
  const [chosen, setChosen] = useState<Set<number>>(() => new Set(collections.filter((c) => c.gameIds.includes(gameId)).map((c) => c.id)));
  const [saving, setSaving] = useState(false);
  const close = () => setState({ collectionsFor: null });
  if (!game) return null;
  const tree = flatTree(collections);
  const smartIn = tree.filter(({ c }) => c.rules && smartMatches(c.rules, game));

  const save = async () => {
    setSaving(true);
    try {
      const list = await api.setGameCollections(gameId, Array.from(chosen));
      setState({ collections: list, collectionsFor: null });
    } catch (e) {
      notifyError(e);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      title={t("Collections for {name}", { name: game.name })}
      onClose={close}
      width={480}
      footer={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button variant="primary" busy={saving} onClick={() => void save()}>
{t("Save")}
</Button>
        </>
      }
    >
      {tree.filter(({ c }) => !c.rules).length === 0 ? (
        <div className="hint-box">{t("You have no collections yet. Create one from the My Games page.")}</div>
      ) : (
        <div className="pick-list">
          {tree
            .filter(({ c }) => !c.rules)
            .map(({ c, depth }) => (
              <label key={c.id} className="pick-item" style={{ paddingLeft: 10 + depth * 18 }}>
                <input
                  type="checkbox"
                  checked={chosen.has(c.id)}
                  onChange={() =>
                    setChosen((s) => {
                      const n = new Set(s);
                      if (n.has(c.id)) n.delete(c.id);
                      else n.add(c.id);
                      return n;
                    })
                  }
                />
                <span className="pick-text">
                  <strong className="truncate">{c.name}</strong>
                </span>
              </label>
            ))}
        </div>
      )}
      {smartIn.length > 0 && (
        <p className="faint small">{t("Also in smart collections (by their rules): {join}", { join: smartIn.map(({ c }) => c.name).join(", ") })}</p>
      )}
    </Modal>
  );
}

function NotesDialog({ gameId }: { gameId: number }) {
  const game = useStore((s) => s.games.find((g) => g.id === gameId));
  const [text, setText] = useState(game?.notes ?? "");
  const [saving, setSaving] = useState(false);
  const close = () => setState({ notesFor: null });
  if (!game) return null;
  const save = async () => {
    setSaving(true);
    try {
      upsertGame(await api.setGameNotes(gameId, text));
      setState({ notesFor: null });
    } catch (e) {
      notifyError(e);
    } finally {
      setSaving(false);
    }
  };
  return (
    <Modal
      title={t("Notes for {name}", { name: game.name })}
      onClose={close}
      width={560}
      footer={
        <>
          <span className="faint foot-left">{t("Only for you. Stored on this PC.")}</span>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button variant="primary" busy={saving} disabled={text === game.notes} onClick={() => void save()}>
{t("Save")}
</Button>
        </>
      }
    >
      <textarea
        className="input textarea"
        aria-label={t("Notes")}
        rows={10}
        maxLength={10000}
        value={text}
        placeholder={t("Settings you use, keybinds, mods, where you left off…")}
        onChange={(e) => setText(e.target.value)}
      />
    </Modal>
  );
}

/** Pick games to put in a manual collection. */
export function AddGamesDialog({ collection, onClose }: { collection: Collection; onClose: () => void }) {
  const games = useStore((s) => s.games);
  const [chosen, setChosen] = useState<Set<number>>(() => new Set(collection.gameIds));
  const [filter, setFilter] = useState("");
  const [saving, setSaving] = useState(false);
  const q = filter.trim().toLowerCase();
  const list = games.filter((g) => !g.hidden && (!q || g.name.toLowerCase().includes(q)));
  const save = async () => {
    const before = new Set(collection.gameIds);
    const add = Array.from(chosen).filter((id) => !before.has(id));
    const remove = collection.gameIds.filter((id) => !chosen.has(id));
    setSaving(true);
    try {
      const saved = await api.changeCollectionGames(collection.id, add, remove);
      setState((s) => ({ collections: s.collections.map((c) => (c.id === saved.id ? saved : c)) }));
      onClose();
    } catch (e) {
      notifyError(e);
    } finally {
      setSaving(false);
    }
  };
  return (
    <Modal
      title={t("Games in {name}", { name: collection.name })}
      onClose={onClose}
      width={560}
      footer={
        <>
          <span className="faint foot-left">{t("{size} selected", { size: chosen.size })}</span>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={saving} onClick={() => void save()}>
{t("Save")}
</Button>
        </>
      }
    >
      <input className="input" placeholder={t("Filter games")} value={filter} onChange={(e) => setFilter(e.target.value)} aria-label={t("Filter games")} />
      <div className="pick-list">
        {list.length === 0 && <div className="pick-empty faint">{t("No games found.")}</div>}
        {list.map((g) => (
          <label key={g.id} className="pick-item">
            <input
              type="checkbox"
              checked={chosen.has(g.id)}
              onChange={() =>
                setChosen((s) => {
                  const n = new Set(s);
                  if (n.has(g.id)) n.delete(g.id);
                  else n.add(g.id);
                  return n;
                })
              }
            />
            <span className="pick-text">
              <strong className="truncate">{g.name}</strong>
              <span className="faint truncate">{PLATFORM_LABELS[g.platform]}</span>
            </span>
          </label>
        ))}
      </div>
    </Modal>
  );
}

export async function deleteCollection(c: Collection, confirm: (o: { title: string; message: string; confirmLabel: string }) => Promise<boolean>) {
  const all = getState().collections;
  const kids = all.filter((x) => x.parentId === c.id).length;
  const ok = await confirm({
    title: t("Delete \"{name}\"?", { name: c.name }),
    message: kids
      ? t("Only the collection is deleted; your games stay in your library.") + " " + tp(kids, "The collection inside it moves up one level.", "The {count} collections inside it move up one level.")
      : t("Only the collection is deleted; your games stay in your library."),
    confirmLabel: t("Delete collection"),
  });
  if (!ok) return;
  try {
    const list = await api.deleteCollection(c.id);
    setState((s) => ({
      collections: list,
      libraryScope: s.libraryScope.kind === "collection" && s.libraryScope.id === c.id ? { kind: "all" } : s.libraryScope,
    }));
    notify("info", t("\"{name}\" was deleted.", { name: c.name }));
  } catch (e) {
    notifyError(e);
  }
}

export { collectionGames };
