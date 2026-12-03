import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { MENU_CLOSE_MS } from "./AgentContextMenu";
import { VIEWPORT_MARGIN, placeMenu, type Placement, type Point } from "./menuPlacement";
import styles from "./AgentContextMenu.module.css";

export interface MenuItem {
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  /** Drawn in the failure colour, after a separator. */
  destructive?: boolean;
  /** Why it cannot be chosen now; the row stays, greyed, with this as its tooltip. */
  disabled?: string;
}

const reducedMotion = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;

/**
 * Cortex's own right-click menu for what is not an Agent card (tasks, hooks, messages): the same look and keys as the
 * agent menu. Escape, a click elsewhere, a scroll or a resize close it; the arrow keys move, Enter chooses.
 */
export function ContextMenu({
  anchor,
  items,
  label,
  onClose,
  reactions,
}: {
  anchor: Point;
  items: MenuItem[];
  label: string;
  onClose: () => void;
  /** A message's menu opens with a row of emoji to react with (WIT-61). */
  reactions?: { choices: string[]; chosen: string[]; onPick: (emoji: string) => void };
}) {
  const menu = useRef<HTMLDivElement>(null);
  const rows = useRef<HTMLButtonElement[]>([]);
  const closing = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const closeOwner = useRef(onClose);
  useLayoutEffect(() => {
    closeOwner.current = onClose;
  });
  const [placement, setPlacement] = useState<Placement | null>(null);
  const [leaving, setLeaving] = useState(false);

  const dismiss = useCallback(() => {
    if (closing.current) return;
    closing.current = true;
    setLeaving(true);
    timer.current = setTimeout(() => closeOwner.current(), reducedMotion() ? 0 : MENU_CLOSE_MS);
  }, []);

  useEffect(() => () => clearTimeout(timer.current), []);

  useLayoutEffect(() => {
    const box = menu.current?.getBoundingClientRect();
    if (!box) return;
    setPlacement(placeMenu(anchor, { width: box.width, height: box.height }, { width: window.innerWidth, height: window.innerHeight }));
  }, [anchor]);

  useEffect(() => {
    if (placement) (rows.current.find((row) => row.getAttribute("aria-disabled") !== "true") ?? menu.current)?.focus();
  }, [placement]);

  useEffect(() => {
    const outside = (event: Event) => {
      if (event.target instanceof Node && !menu.current?.contains(event.target)) dismiss();
    };
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("contextmenu", outside, true);
    document.addEventListener("keydown", escape, true);
    document.addEventListener("wheel", dismiss, { capture: true, passive: true });
    window.addEventListener("resize", dismiss);
    window.addEventListener("blur", dismiss);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("contextmenu", outside, true);
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("wheel", dismiss, true);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("blur", dismiss);
    };
  }, [dismiss]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const enabled = rows.current.filter((row) => row.getAttribute("aria-disabled") !== "true");
    if (enabled.length === 0) return;
    const current = enabled.indexOf(document.activeElement as HTMLButtonElement);
    const go = (index: number) => enabled[(index + enabled.length) % enabled.length]?.focus();
    if (event.key === "ArrowDown") go(current + 1);
    else if (event.key === "ArrowUp") go(current < 0 ? -1 : current - 1);
    else if (event.key === "Home") go(0);
    else if (event.key === "End") go(-1);
    else if (event.key === "Tab") dismiss();
    else return;
    event.preventDefault();
  };

  rows.current = [];
  return createPortal(
    <div
      ref={menu}
      className={`${styles.menu} ${placement ? styles.placed : ""} ${leaving ? styles.leaving : ""}`}
      style={{
        left: placement?.left ?? anchor.x,
        top: placement?.top ?? anchor.y,
        transformOrigin: placement?.origin,
        maxHeight: `calc(100vh - ${VIEWPORT_MARGIN * 2}px)`,
      }}
      role="menu"
      aria-label={label}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {reactions ? (
        <div className={styles.emojiRow} role="group" aria-label="React">
          {reactions.choices.map((emoji) => (
            <button
              key={emoji}
              ref={(element) => {
                if (element) rows.current.push(element);
              }}
              type="button"
              role="menuitemcheckbox"
              aria-checked={reactions.chosen.includes(emoji)}
              aria-label={`React ${emoji}`}
              className={styles.emoji}
              tabIndex={-1}
              onClick={() => {
                if (closing.current) return;
                dismiss();
                reactions.onPick(emoji);
              }}
              onPointerEnter={(event) => event.currentTarget.focus()}
            >
              {emoji}
            </button>
          ))}
        </div>
      ) : null}
      {items.map((item, index) => (
        <Fragment key={item.label}>
          {item.destructive && index > 0 ? <div className={styles.separator} role="separator" /> : null}
          <button
            ref={(element) => {
              if (element) rows.current.push(element);
            }}
            type="button"
            role="menuitem"
            className={`${styles.row} ${item.destructive ? styles.destructive : ""}`}
            tabIndex={-1}
            aria-disabled={item.disabled ? true : undefined}
            title={item.disabled}
            onClick={() => {
              if (item.disabled || closing.current) return;
              dismiss();
              item.onSelect();
            }}
            onPointerEnter={(event) => !item.disabled && event.currentTarget.focus()}
          >
            {item.icon}
            <span className={styles.label}>{item.label}</span>
          </button>
        </Fragment>
      ))}
    </div>,
    document.body,
  );
}

/** What a right click on a row needs: where the menu opens, or `null` while it is closed. */
export function useContextMenu<T>() {
  const [open, setOpen] = useState<{ at: Point; target: T; id: number } | null>(null);
  const openings = useRef(0);
  const openAt = (event: { preventDefault: () => void; clientX: number; clientY: number; currentTarget: Element }, target: T) => {
    event.preventDefault();
    const box = event.currentTarget.getBoundingClientRect();
    const fromKeyboard = event.clientX === 0 && event.clientY === 0;
    setOpen({ at: fromKeyboard ? { x: box.left + 24, y: box.top + 16 } : { x: event.clientX, y: event.clientY }, target, id: ++openings.current });
  };
  return { open, openAt, close: () => setOpen(null) };
}
