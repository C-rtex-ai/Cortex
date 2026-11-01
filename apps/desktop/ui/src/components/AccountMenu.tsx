import { useEffect, useId, useRef, useState } from "react";

import { NOT_AVAILABLE } from "../notAvailable";
import styles from "./AccountMenu.module.css";

const ITEMS = ["Account settings", "Switch account", "Sign out"];

/**
 * The account row of the sidebar footer and its popover. The name is the beta
 * participant's, when the beta service has it; otherwise every field is a dash.
 * Every item is disabled: the structure of the design stays, with nothing made up.
 */
export function AccountMenu({ name = null }: { name?: string | null }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menuId = useId();

  useEffect(() => {
    if (!open) return;
    const onMouseDown = (event: MouseEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div
      ref={root}
      className={styles.account}
      // The focus leaving the row and its menu closes it, like a click outside.
      onBlur={(event) => {
        const next = event.relatedTarget;
        if (!(next instanceof Node) || !event.currentTarget.contains(next)) setOpen(false);
      }}
    >
      <button
        ref={trigger}
        type="button"
        className={styles.trigger}
        aria-label="Account menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((value) => !value)}
      >
        <span className={styles.avatar} aria-hidden="true">
          {name ? name.charAt(0).toUpperCase() : "—"}
        </span>
        <span className={styles.who}>
          <span className={styles.name}>{name ?? "—"}</span>
          <span className={styles.role}>—</span>
        </span>
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M4 10l4-4l4 4" />
        </svg>
      </button>
      {open ? (
        // A disclosure, not an ARIA menu: its items are inert. Focusable so that a
        // click on its padding keeps the focus inside and does not close it.
        <div className={styles.menu} id={menuId} role="group" aria-label="Account" tabIndex={-1}>
          {ITEMS.map((item) => (
            <button
              key={item}
              type="button"
              className={styles.item}
              aria-disabled="true"
              title={NOT_AVAILABLE}
            >
              {item}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
