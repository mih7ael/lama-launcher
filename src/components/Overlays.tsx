// Modal dialog, popup menu, confirm dialog and toasts.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { dismissToast } from "../store/actions";
import { useStore } from "../store/store";
import { Button, IconButton } from "./Controls";
import { Icon, type IconName } from "./Icon";

import { t } from "../i18n";
export function Modal({
  title,
  onClose,
  children,
  footer,
  width = 520,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: number;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const prev = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>("input, select, textarea, button:not(.modal-close)");
    first?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      prev?.focus?.();
    };
  }, [onClose]);
  return createPortal(
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal" role="dialog" aria-modal="true" aria-label={title} style={{ width }} ref={ref}>
        <div className="modal-head">
          <h2>{title}</h2>
          <IconButton icon="x" label={t("Close")} className="modal-close" onClick={onClose} />
        </div>
        <div className="modal-body">{children}</div>
        {footer && <div className="modal-foot">{footer}</div>}
      </div>
    </div>,
    document.body,
  );
}

export interface MenuItem {
  label: string;
  icon?: IconName;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
}

/** Icon button that opens a small menu positioned next to it. */
/** `text` turns it into a labelled button (otherwise icon only). */
export function MenuButton({
  items,
  label,
  icon = "more",
  className = "",
  text,
}: {
  items: (MenuItem | "separator")[];
  label: string;
  icon?: IconName;
  className?: string;
  text?: string;
}) {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ top: number; left: number }>({ top: 0, left: 0 });
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (!open || !btn.current || !menu.current) return;
    const r = btn.current.getBoundingClientRect();
    const m = menu.current.getBoundingClientRect();
    let top = r.bottom + 4;
    let left = r.right - m.width;
    if (top + m.height > window.innerHeight - 8) top = r.top - m.height - 4;
    if (left < 8) left = 8;
    setPos({ top, left });
    menu.current.querySelector<HTMLElement>("button:not(:disabled)")?.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!menu.current?.contains(e.target as Node) && !btn.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        btn.current?.focus();
      }
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const list = Array.from(menu.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? []);
        const i = list.indexOf(document.activeElement as HTMLElement);
        const next = e.key === "ArrowDown" ? (i + 1) % list.length : (i - 1 + list.length) % list.length;
        list[next]?.focus();
      }
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", () => setOpen(false), { once: true });
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return (
    <>
      {text ? (
        <button
          ref={btn}
          type="button"
          className={className}
          title={label}
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={(e) => {
            e.stopPropagation();
            setOpen((o) => !o);
          }}
        >
          <Icon name={icon} size={15} />
          <span>{text}</span>
          <Icon name="chevronDown" size={13} />
        </button>
      ) : (
        <IconButton
          ref={btn}
          icon={icon}
          label={label}
          className={className}
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={(e) => {
            e.stopPropagation();
            setOpen((o) => !o);
          }}
        />
      )}
      {open &&
        createPortal(
          <div className="menu" role="menu" ref={menu} style={{ top: pos.top, left: pos.left }}>
            {items.map((it, i) =>
              it === "separator" ? (
                <div key={i} className="menu-sep" />
              ) : (
                <button
                  key={i}
                  role="menuitem"
                  className={it.danger ? "is-danger" : ""}
                  disabled={it.disabled}
                  onClick={() => {
                    setOpen(false);
                    it.onSelect();
                  }}
                >
                  {it.icon ? <Icon name={it.icon} size={15} /> : <span className="menu-gap" />}
                  {it.label}
                </button>
              ),
            )}
          </div>,
          document.body,
        )}
    </>
  );
}

export function ConfirmDialog() {
  const c = useStore((s) => s.confirm);
  if (!c) return null;
  return (
    <Modal
      title={c.title}
      onClose={() => c.resolve(false)}
      width={440}
      footer={
        <>
          <Button onClick={() => c.resolve(false)}>{t("Cancel")}</Button>
          <Button variant={c.danger ? "danger" : "primary"} onClick={() => c.resolve(true)}>
            {c.confirmLabel}
          </Button>
        </>
      }
    >
      <p className="muted">{c.message}</p>
    </Modal>
  );
}

export function Toasts() {
  const toasts = useStore((s) => s.toasts);
  return (
    <div className="toasts" role="status" aria-live="polite">
      {toasts.map((toast) => (
        <div key={toast.id} className={`toast toast-${toast.kind}`}>
          <Icon name={toast.kind === "error" ? "alert" : toast.kind === "success" ? "check" : "info"} />
          <span>{toast.text}</span>
          {toast.action && (
            <button
              type="button"
              className="toast-action"
              onClick={() => {
                toast.action!.run();
                dismissToast(toast.id);
              }}
            >
              {toast.action.label}
            </button>
          )}
          <IconButton icon="x" label={t("Dismiss")} size={14} onClick={() => dismissToast(toast.id)} />
        </div>
      ))}
    </div>
  );
}
