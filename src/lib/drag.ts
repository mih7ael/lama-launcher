// Drag games in the library: onto a collection in the sidebar (adds the game)
// or, when the library is in custom order, onto another game (moves it).
//
// Uses pointer events, not HTML5 drag and drop (the webview keeps that for
// files). One listener; nothing runs until a game is pressed, and a drag only
// starts after the pointer moves a few pixels, so clicks work as before.

const START_DISTANCE = 6;

type Reorder = (gameId: number, targetId: number, after: boolean) => void;
type AddToCollection = (gameId: number, collectionId: number) => void;

let reorder: Reorder | null = null;
let addToCollection: AddToCollection | null = null;

/** Set while the library shows its custom order (null otherwise). */
export function setReorder(fn: Reorder | null) {
  reorder = fn;
}

interface Drag {
  id: number;
  source: HTMLElement;
  x0: number;
  y0: number;
  pointer: number;
  started: boolean;
  ghost?: HTMLElement;
  target?: HTMLElement;
  after: boolean;
}

let drag: Drag | null = null;

export function initGameDrag(onAdd: AddToCollection, nameOf: (id: number) => string) {
  addToCollection = onAdd;

  const clearTarget = () => {
    drag?.target?.classList.remove("is-drop-target", "drop-before", "drop-after");
    if (drag) drag.target = undefined;
  };

  const end = () => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", onKey, true);
    if (drag?.started) {
      clearTarget();
      drag.ghost?.remove();
      drag.source.classList.remove("is-drag-source");
      document.body.classList.remove("is-dragging-game");
      // The click that ends a drag must not open or launch anything.
      const stop = (e: Event) => {
        e.stopPropagation();
        e.preventDefault();
      };
      window.addEventListener("click", stop, { capture: true, once: true });
      window.setTimeout(() => window.removeEventListener("click", stop, true), 0);
    }
    drag = null;
  };

  const cancel = () => end();
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && drag) {
      e.stopPropagation();
      end();
    }
  };

  const onMove = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.pointer) return;
    if (!drag.started) {
      if (Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < START_DISTANCE) return;
      drag.started = true;
      window.getSelection()?.removeAllRanges();
      const ghost = document.createElement("div");
      ghost.className = "drag-ghost";
      ghost.textContent = nameOf(drag.id);
      document.body.appendChild(ghost);
      drag.ghost = ghost;
      drag.source.classList.add("is-drag-source");
      document.body.classList.add("is-dragging-game");
    }
    drag.ghost!.style.transform = `translate(${e.clientX + 14}px, ${e.clientY + 10}px)`;

    const el = document.elementFromPoint(e.clientX, e.clientY);
    let target = el?.closest<HTMLElement>("[data-drop-collection]") ?? undefined;
    let after = false;
    if (!target && reorder) {
      const card = el?.closest<HTMLElement>(".library-main [data-game-id]");
      if (card && card !== drag.source) {
        const r = card.getBoundingClientRect();
        // Grid: left or right half; list: top or bottom half.
        after = card.classList.contains("row") ? e.clientY > r.top + r.height / 2 : e.clientX > r.left + r.width / 2;
        target = card;
      }
    }
    if (target !== drag.target || after !== drag.after) {
      clearTarget();
      if (target) {
        target.classList.add(target.dataset.dropCollection ? "is-drop-target" : after ? "drop-after" : "drop-before");
        drag.target = target;
        drag.after = after;
      }
    }
  };

  const onUp = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.pointer) return;
    const { started, target, id, after } = drag;
    if (started && target) {
      const col = Number(target.dataset.dropCollection);
      const gameId = Number(target.dataset.gameId);
      if (col) addToCollection?.(id, col);
      else if (gameId && reorder) reorder(id, gameId, after);
    }
    end();
  };

  document.addEventListener("pointerdown", (e) => {
    if (drag || e.button !== 0) return;
    const t = e.target as HTMLElement;
    // Buttons, menus and fields keep their normal behavior.
    if (t.closest("button, a, input, select, textarea, [role='menu']")) return;
    const source = t.closest<HTMLElement>(".library-main [data-game-id]");
    if (!source) return;
    drag = { id: Number(source.dataset.gameId), source, x0: e.clientX, y0: e.clientY, pointer: e.pointerId, started: false, after: false };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", onKey, true);
  });
}
