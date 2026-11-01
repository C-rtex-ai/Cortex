import {
  Fragment,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { createPortal } from "react-dom";

import { agentMenu, type MenuEntry } from "../agentActions";
import type { AgentDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { MenuIcon } from "./menuIcons";
import { VIEWPORT_MARGIN, placeMenu, type Placement, type Point } from "./menuPlacement";
import { useAgentCommands } from "./useAgentCommands";
import styles from "./AgentContextMenu.module.css";

/** How long the closing animation runs before the menu is gone. */
export const MENU_CLOSE_MS = 90;

interface AgentContextMenuProps {
  agent: AgentDto;
  /** Where the menu was asked for, in viewport coordinates. */
  anchor: Point;
  /** The menu is gone: the owner stops rendering it. */
  onClose: () => void;
  /** Edit opens the card's dialog; the menu only asks. */
  onEdit: () => void;
  /** Remove asks for confirmation; the menu only asks. */
  onRemove: () => void;
}

const reducedMotion = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;

/**
 * The menu of an Agent card, opened with the right button (or the context-menu key): Pause, Stop, Start, Edit,
 * Restart and Remove, each enabled only by what the Core would accept (`agentMenu`) and carrying its reason when it
 * is not. It is Cortex's own: the browser's menu is never shown for an Agent.
 *
 * It renders into `document.body` at the pointer, kept inside the window (`placeMenu`), because the card's flip
 * transform would otherwise anchor and clip a fixed element. Escape, a click or a right click anywhere else, a
 * scroll, a resize and the window losing focus close it, and so does choosing a row, which returns the focus to
 * where it was. The arrow keys, Home and End move between the enabled rows, Enter and Space choose one.
 */
export function AgentContextMenu({ agent, anchor, onClose, onEdit, onRemove }: AgentContextMenuProps) {
  const { state } = useAgents();
  const runCommand = useAgentCommands();
  const menu = useRef<HTMLDivElement>(null);
  const rows = useRef(new Map<string, HTMLButtonElement>());
  const opener = useRef<Element | null>(null);
  const closing = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  /** The latest `onClose`, so the listeners below do not depend on a function the owner makes anew each render. */
  const closeOwner = useRef(onClose);
  useLayoutEffect(() => {
    closeOwner.current = onClose;
  });
  const [placement, setPlacement] = useState<Placement | null>(null);
  const [leaving, setLeaving] = useState(false);
  const reasonId = useId();

  const entries = agentMenu(agent, state.work[agent.agent_id] ?? agent.work, state.pending[agent.agent_id] ?? []);
  const enabled = entries.filter((entry) => entry.enabled);

  // Who had the focus: it comes back when the menu is dismissed from the keyboard or by choosing a row.
  useLayoutEffect(() => {
    opener.current = document.activeElement;
  }, []);

  const restoreFocus = useCallback(() => {
    const target = opener.current;
    if (target instanceof HTMLElement && target.isConnected && target !== document.body) target.focus();
  }, []);

  /** Starts the closing animation; the owner is told when it ends. Idempotent. */
  const dismiss = useCallback(
    (returnFocus: boolean) => {
      if (closing.current) return;
      closing.current = true;
      setLeaving(true);
      if (returnFocus) restoreFocus();
      timer.current = setTimeout(() => closeOwner.current(), reducedMotion() ? 0 : MENU_CLOSE_MS);
    },
    [restoreFocus],
  );

  // A menu replaced by another one (or removed with its card) must not close what comes after it.
  useEffect(() => () => clearTimeout(timer.current), []);

  // Measured once it is in the document, before it is painted, so it never shows at the wrong place.
  useLayoutEffect(() => {
    const box = menu.current?.getBoundingClientRect();
    if (!box) return;
    setPlacement(
      placeMenu(
        anchor,
        { width: box.width, height: box.height },
        { width: window.innerWidth, height: window.innerHeight },
      ),
    );
  }, [anchor]);

  const focusRow = useCallback((action: string | undefined) => {
    (action ? rows.current.get(action) : menu.current)?.focus();
  }, []);

  // The first enabled row has the focus once the menu is in place; with none (a stopping agent) the menu has it.
  useEffect(() => {
    if (placement) focusRow(enabled[0]?.action);
    // Only when the menu is placed: a state change while it is open must not pull the focus back to the top.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [placement]);

  useEffect(() => {
    const outside = (event: Event) => {
      if (event.target instanceof Node && !menu.current?.contains(event.target)) dismiss(false);
    };
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      dismiss(true);
    };
    // The person scrolling the page moves what the menu points at. A `wheel` event is theirs; a `scroll` event is
    // not necessarily (an agent's terminal scrolls itself as it prints), so it must not close the menu.
    const away = (event: Event) => {
      // The menu scrolling its own rows is not a reason to close it.
      if (event.target instanceof Node && menu.current?.contains(event.target)) return;
      dismiss(false);
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("contextmenu", outside, true);
    document.addEventListener("keydown", escape, true);
    document.addEventListener("wheel", away, { capture: true, passive: true });
    window.addEventListener("resize", away);
    window.addEventListener("blur", away);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("contextmenu", outside, true);
      document.removeEventListener("keydown", escape, true);
      document.removeEventListener("wheel", away, true);
      window.removeEventListener("resize", away);
      window.removeEventListener("blur", away);
    };
  }, [dismiss]);

  const choose = (entry: MenuEntry) => {
    if (!entry.enabled || closing.current) return;
    // The focus goes back first, so a dialog the row opens remembers the card and not a row about to disappear.
    dismiss(true);
    if (entry.action === "edit") onEdit();
    else if (entry.action === "remove") onRemove();
    else void runCommand(entry.action, agent);
  };

  /** The index among the enabled rows of the one with the focus, `-1` when none has it. */
  const focusedIndex = (event: KeyboardEvent<HTMLElement>) =>
    enabled.findIndex((entry) => rows.current.get(entry.action) === event.target);

  const move = (step: 1 | -1 | "first" | "last") => {
    if (enabled.length === 0) return;
    const current = enabled.findIndex((entry) => rows.current.get(entry.action) === document.activeElement);
    const next =
      step === "first"
        ? 0
        : step === "last"
          ? enabled.length - 1
          : (current + step + enabled.length) % enabled.length;
    focusRow(enabled[next]?.action);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        move(focusedIndex(event) === -1 ? "first" : 1);
        break;
      case "ArrowUp":
        event.preventDefault();
        move(focusedIndex(event) === -1 ? "last" : -1);
        break;
      case "Home":
        event.preventDefault();
        move("first");
        break;
      case "End":
        event.preventDefault();
        move("last");
        break;
      case "Tab":
        // A menu is not a place to tab through: leaving it closes it.
        event.preventDefault();
        dismiss(true);
        break;
    }
  };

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
      aria-label={`Actions for ${agent.display_name}`}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      // Our menu on top of ours: the browser's menu never opens inside it either.
      onContextMenu={(event) => event.preventDefault()}
    >
      {entries.map((entry) => (
        <Fragment key={entry.action}>
          {entry.destructive ? <div className={styles.separator} role="separator" /> : null}
          <button
            ref={(element) => {
              if (element) rows.current.set(entry.action, element);
              else rows.current.delete(entry.action);
            }}
            type="button"
            role="menuitem"
            data-action={entry.action}
            className={`${styles.row} ${entry.destructive ? styles.destructive : ""}`}
            tabIndex={-1}
            // Disabled rows stay in the tree so their reason can be read; they simply do nothing.
            aria-disabled={entry.enabled ? undefined : true}
            aria-describedby={entry.reason ? `${reasonId}-${entry.action}` : undefined}
            title={entry.reason}
            onClick={() => choose(entry)}
            onPointerEnter={() => entry.enabled && rows.current.get(entry.action)?.focus()}
          >
            <MenuIcon action={entry.action} />
            <span className={styles.label}>{entry.label}</span>
          </button>
          {/* The row's description, outside the button so it is not part of the row's name; the same sentence is its tooltip. */}
          {entry.reason ? (
            <span id={`${reasonId}-${entry.action}`} hidden>
              {entry.reason}
            </span>
          ) : null}
        </Fragment>
      ))}
    </div>,
    document.body,
  );
}
