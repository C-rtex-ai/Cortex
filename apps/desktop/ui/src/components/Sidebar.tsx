import { useEffect, useRef, useState, type FocusEvent, type KeyboardEvent as ReactKeyboardEvent } from "react";

import type { CoreStatusDto } from "../api/types";
import logoUrl from "../assets/logo.png";
import { AREAS, PAGE_LABELS, areaOf, pendingLabel, type AreaId, type AreaSpec, type PageId } from "../navigation";
import { CHATS_VISITED_KEY, markSeen, seen } from "../whatsNew";
import { recall, remember } from "../windowMemory";
import { AccountMenu } from "./AccountMenu";
import styles from "./Sidebar.module.css";

const ICONS: Record<AreaId, string> = {
  workspace: "M8 3.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5zM3 13.5c0-3 2-4.5 5-4.5s5 1.5 5 4.5",
  chats: "M3 3.5h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7l-3 2.5V11.5H3a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1zM5 7h6M5 9h4",
  activity:
    "M4 3h8a1.5 1.5 0 0 1 1.5 1.5v7A1.5 1.5 0 0 1 12 13H4a1.5 1.5 0 0 1-1.5-1.5v-7A1.5 1.5 0 0 1 4 3zM5 7l2 1.5L5 10M8.5 10.5h2.5",
  control: "M8 2.5l5 2v3.5c0 3-2.2 5-5 6c-2.8-1-5-3-5-6V4.5zM5.8 8l1.6 1.6L10.5 6.5",
  extensions: "M2.5 2.5h4v4h-4zM9.5 2.5h4v4h-4zM2.5 9.5h4v4h-4zM9.5 9.5h4v4h-4z",
  settings:
    "M6.6 3.41L7 1.68L9 1.68L9.4 3.41L10.25 3.76L11.76 2.82L13.18 4.24L12.24 5.75L12.59 6.6L14.32 7L14.32 9L12.59 9.4L12.24 10.25L13.18 11.76L11.76 13.18L10.25 12.24L9.4 12.59L9 14.32L7 14.32L6.6 12.59L5.75 12.24L4.24 13.18L2.82 11.76L3.76 10.25L3.41 9.4L1.68 9L1.68 7L3.41 6.6L3.76 5.75L2.82 4.24L4.24 2.82L5.75 3.76ZM10.2 8a2.2 2.2 0 1 0 -4.4 0a2.2 2.2 0 1 0 4.4 0",
};

/** Under this width the sidebar is a rail of icons, whatever the person chose (ADR 0054). */
export const NARROW_WIDTH = 900;

/** The groups the person left open, kept across starts. */
export const OPEN_GROUPS_KEY = "cortex.nav.groups";

function storedGroups(): AreaId[] {
  const kept = recall(OPEN_GROUPS_KEY, true)?.split(",") ?? [];
  return AREAS.filter((area) => kept.includes(area.id)).map((area) => area.id);
}

function useNarrowWindow(): boolean {
  const [narrow, setNarrow] = useState(() => window.innerWidth < NARROW_WIDTH);
  useEffect(() => {
    const measure = () => setNarrow(window.innerWidth < NARROW_WIDTH);
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);
  return narrow;
}

function Icon({ d, size = 14, className }: { d: string; size?: number; className?: string }) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={d} />
    </svg>
  );
}

/** A count of things waiting for the user. The space keeps the button's name readable: "Control 2 pending ...". */
function Badge({ count, what }: { count: number; what: string }) {
  if (count === 0) return null;
  return (
    <>
      {" "}
      <span className={styles.badge} role="img" aria-label={pendingLabel(count, what)}>
        {count}
      </span>
    </>
  );
}

/** Where the rail's menu of a group opens: beside its button, and never past the bottom of the window. */
interface Flyout {
  area: AreaId;
  top: number;
  left: number;
}

interface SidebarProps {
  core: CoreStatusDto;
  /** The page on screen: it is marked, and its group is opened. */
  page: PageId;
  /** Opens one page. Opening or closing a group never changes the page. */
  onNavigate: (page: PageId) => void;
  /** Remote MCP authorization requests waiting for the user; MCP shows the count while it is not zero. */
  pendingAuthorizations?: number;
  /** Permission requests waiting for the user (S13.1); Approvals shows the count while it is not zero. */
  pendingApprovals?: number;
  /** Opens the workspace switch (ADR 0017); without it the WORKSPACE has no button. */
  onSwitchWorkspace?: () => void;
  /** Opens the question that restores the projects to their latest snapshot (ADR 0043); without it there is no button. */
  onRestoreSnapshot?: () => void;
  /** Opens the feedback form. Without it the footer offers no feedback button. */
  onSendFeedback?: () => void;
  /** The beta participant's name for the account row while no one is signed in; a dash while it is not known. */
  accountName?: string | null;
  /** Only the icons show, so the page beside it has the room. */
  collapsed?: boolean;
  /** Collapses or expands it (also Ctrl+B). Without it there is no button for that. */
  onToggleCollapsed?: () => void;
}

/** The one navigation of the window (ADR 0054): every group, each showing its pages in place. */
export function Sidebar({
  core,
  page,
  onNavigate,
  pendingAuthorizations = 0,
  pendingApprovals = 0,
  onSwitchWorkspace,
  onRestoreSnapshot,
  onSendFeedback,
  accountName,
  collapsed = false,
  onToggleCollapsed,
}: SidebarProps) {
  const ready = core.phase === "READY";
  const currentArea = areaOf(page);
  const narrow = useNarrowWindow();
  const rail = collapsed || narrow;
  const list = useRef<HTMLDivElement>(null);

  const [openGroups, setOpenGroups] = useState<ReadonlySet<AreaId>>(() => new Set([...storedGroups(), currentArea]));
  useEffect(() => remember(OPEN_GROUPS_KEY, [...openGroups].join(",") || null, true), [openGroups]);
  const setOpen = (area: AreaId, open: boolean) =>
    setOpenGroups((held) => {
      if (held.has(area) === open) return held;
      const next = new Set(held);
      if (open) next.add(area);
      else next.delete(area);
      return next;
    });
  // Wherever the page was opened from (a fix of an error, the tour, the account menu), its group shows it.
  useEffect(() => setOpen(currentArea, true), [page]);

  const currentShown = openGroups.has(currentArea);
  useEffect(() => {
    list.current?.querySelector('[aria-current="page"]')?.scrollIntoView?.({ block: "nearest" });
  }, [page, currentShown]);

  const [flyout, setFlyout] = useState<Flyout | null>(null);
  useEffect(() => setFlyout(null), [rail, page]);
  useEffect(() => {
    if (!flyout) return;
    // Two queries: one list of selectors would take the first button, current or not.
    const menu = list.current?.querySelector<HTMLElement>("[data-flyout]");
    (menu?.querySelector<HTMLElement>('[aria-current="page"]') ?? menu?.querySelector<HTMLElement>("button"))?.focus();
    const close = (event: Event) => {
      const group = (event.target as Element | null)?.closest?.("[data-group]");
      if (group?.getAttribute("data-group") !== flyout.area) setFlyout(null);
    };
    const dismiss = () => setFlyout(null);
    document.addEventListener("mousedown", close);
    window.addEventListener("resize", dismiss);
    return () => {
      document.removeEventListener("mousedown", close);
      window.removeEventListener("resize", dismiss);
    };
  }, [flyout]);

  const openFlyout = (area: AreaSpec, button: HTMLElement) => {
    const box = button.getBoundingClientRect();
    const height = (area.pages.length + 1) * 28 + 10;
    setFlyout({ area: area.id, left: box.right + 6, top: Math.max(8, Math.min(box.top, window.innerHeight - height - 8)) });
  };

  const select = (target: PageId) => {
    setFlyout(null);
    onNavigate(target);
  };

  // Ctrl+B collapses and expands. Fields and terminals keep their own Ctrl+B (the agent CLIs use it).
  const toggle = useRef(onToggleCollapsed);
  toggle.current = onToggleCollapsed;
  useEffect(() => {
    if (narrow) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.repeat) return;
      if (event.key.toLowerCase() !== "b" || event.defaultPrevented || !toggle.current) return;
      const target = event.target instanceof Element ? event.target : null;
      if (target?.closest("input, textarea, select, [contenteditable], .xterm")) return;
      if (document.querySelector('[aria-modal="true"]')) return;
      event.preventDefault();
      toggle.current();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [narrow]);

  /** The arrow keys of a tree, over the groups and the pages that show. Tab keeps its order. */
  const onListKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const item = (event.target as Element).closest<HTMLButtonElement>("[data-nav-item]");
    if (!item) return;
    const area = AREAS.find((spec) => spec.id === item.closest("[data-group]")?.getAttribute("data-group"));
    if (!area) return;
    const header = list.current!.querySelector<HTMLButtonElement>(`[data-group="${area.id}"] > [data-nav-item]`)!;
    const isHeader = item === header;
    const items = [...list.current!.querySelectorAll<HTMLButtonElement>("[data-nav-item]")];
    const at = items.indexOf(item);
    const move: Record<string, HTMLButtonElement | undefined> = {
      ArrowDown: items[at + 1],
      ArrowUp: items[at - 1],
      Home: items[0],
      End: items[items.length - 1],
    };
    if (event.key in move) {
      move[event.key]?.focus();
    } else if (event.key === "ArrowRight" && isHeader && area.pages.length > 1) {
      if (rail) openFlyout(area, header);
      else if (!openGroups.has(area.id)) setOpen(area.id, true);
      else items[at + 1]?.focus();
    } else if (event.key === "ArrowLeft") {
      if (!isHeader) header.focus();
      else if (!rail) setOpen(area.id, false);
      if (rail) setFlyout(null);
    } else if (event.key === "Escape" && flyout) {
      setFlyout(null);
      header.focus();
    } else {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
  };

  const onListBlur = (event: FocusEvent<HTMLDivElement>) => {
    if (!flyout || !event.relatedTarget) return;
    const group = (event.relatedTarget as Element).closest("[data-group]");
    if (group?.getAttribute("data-group") !== flyout.area) setFlyout(null);
  };

  // The counts only inform: opening a page decides nothing.
  const waiting: Partial<Record<PageId, [number, string]>> = {
    "control/approvals": [pendingApprovals, "approval"],
    "extensions/mcp": [pendingAuthorizations, "authorization"],
  };
  // Chats is new (WIT-48): marked until it is opened once.
  const [chatsNew, setChatsNew] = useState(() => !seen(CHATS_VISITED_KEY));
  useEffect(() => {
    if (currentArea === "chats" && chatsNew) {
      markSeen(CHATS_VISITED_KEY);
      setChatsNew(false);
    }
  }, [currentArea, chatsNew]);

  const collapseLabel = collapsed ? "Expand sidebar" : "Collapse sidebar";

  return (
    <nav className={`${styles.sidebar} ${rail ? styles.collapsed : ""}`} data-rail={rail ? "" : undefined} aria-label="Primary">
      {/* The left end of the title bar: it drags the window. */}
      <div className={styles.brand} data-tauri-drag-region="deep">
        <img className={styles.mark} src={logoUrl} alt="" />
        <span className={styles.wordmark}>CORTEX</span>
      </div>
      <div
        className={styles.sections}
        ref={list}
        onKeyDown={onListKeyDown}
        onBlur={onListBlur}
        onScroll={() => setFlyout(null)}
      >
        {(AREAS as readonly AreaSpec[]).map((area) => {
          const { id, label, pages } = area;
          const single = pages.length === 1;
          const active = id === currentArea;
          const expanded = !single && (rail ? flyout?.area === id : openGroups.has(id));
          const pagesId = `nav-${id}-pages`;
          const isNew = id === "chats" && chatsNew;
          // The group counts for its pages only while they are out of sight.
          const hidden = rail || !expanded ? pages.flatMap((target) => (waiting[target] ? [waiting[target]] : [])) : [];
          return (
            <div key={id} data-group={id} className={`${styles.group} ${id === "settings" ? styles.apart : ""}`}>
              <button
                type="button"
                className={`${styles.item} ${active ? styles.active : ""} ${active && single ? styles.selected : ""}`}
                aria-current={active ? (single ? "page" : "true") : undefined}
                aria-expanded={single ? undefined : expanded}
                aria-controls={expanded ? pagesId : undefined}
                data-nav-item
                data-tour={`area-${id}`}
                title={rail && !expanded ? (isNew ? `${label} (new)` : label) : undefined}
                onClick={(event) => {
                  if (single) select(pages[0]);
                  else if (!rail) setOpen(id, !expanded);
                  else if (expanded) setFlyout(null);
                  else openFlyout(area, event.currentTarget);
                }}
              >
                <Icon d={ICONS[id]} className={styles.icon} />
                <span className={styles.label}>{label}</span>
                {isNew ? (
                  <span className={styles.newTag} aria-hidden="true">
                    New
                  </span>
                ) : null}
                {hidden.map(([count, what]) => (
                  <Badge key={what} count={count} what={what} />
                ))}
                {single ? null : <Icon d="M6 4l4 4l-4 4" size={12} className={styles.chevron} />}
              </button>
              {expanded ? (
                <div
                  id={pagesId}
                  role="group"
                  aria-label={`${label} pages`}
                  className={rail ? styles.flyout : styles.pages}
                  data-flyout={rail ? "" : undefined}
                  style={rail ? { top: flyout!.top, left: flyout!.left } : undefined}
                >
                  {rail ? (
                    <span className={styles.flyoutTitle} aria-hidden="true">
                      {label}
                    </span>
                  ) : null}
                  {pages.map((target) => (
                    <button
                      key={target}
                      type="button"
                      className={`${styles.page} ${target === page ? styles.selected : ""}`}
                      aria-current={target === page ? "page" : undefined}
                      data-nav-item
                      data-tour={target}
                      onClick={() => select(target)}
                    >
                      <span className={styles.pageName}>{PAGE_LABELS[target]}</span>
                      {waiting[target] ? <Badge count={waiting[target][0]} what={waiting[target][1]} /> : null}
                    </button>
                  ))}
                </div>
              ) : null}
            </div>
          );
        })}
      </div>
      <div className={styles.footer}>
        <div className={styles.footerActions}>
          {onSendFeedback ? (
            <button type="button" className={styles.action} aria-label="Send feedback" title="Send feedback" onClick={onSendFeedback}>
              <Icon d="M3 3h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7l-3 2.5V11H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z" size={16} />
            </button>
          ) : null}
          {onRestoreSnapshot ? (
            <button
              type="button"
              className={styles.action}
              aria-label="Restore snapshot"
              title="Restore snapshot: put the projects back as they were before their latest session"
              onClick={onRestoreSnapshot}
            >
              <Icon d="M2.5 8a5.5 5.5 0 1 0 1.7-4M2.5 2.5v3h3M8 5v3.2l2 1.3" size={16} />
            </button>
          ) : null}
          {onToggleCollapsed && !narrow ? (
            <button
              type="button"
              className={`${styles.action} ${styles.toggle}`}
              aria-label={collapseLabel}
              aria-expanded={!collapsed}
              aria-keyshortcuts="Control+B"
              title={`${collapseLabel} (Ctrl+B)`}
              onClick={onToggleCollapsed}
            >
              <Icon
                d={collapsed ? "M2.5 3h11v10h-11zM6 3v10M8.5 6.5L10 8l-1.5 1.5" : "M2.5 3h11v10h-11zM6 3v10M10 6.5L8.5 8l1.5 1.5"}
                size={16}
              />
            </button>
          ) : null}
        </div>
        <div className={styles.footerBase}>
          <div className={styles.workspace}>
            <div className={styles.workspaceHead}>
              <span className={styles.footerLabel}>WORKSPACE</span>
              <span
                className={styles.status}
                role="group"
                aria-label="Core status"
                title={rail ? `Core ${core.phase ? core.phase.toLowerCase() : "—"}` : undefined}
              >
                <span className={`${styles.dot} ${ready ? styles.dotReady : ""}`} aria-hidden="true" />
                <span className={styles.statusText}>{core.phase ? core.phase.toLowerCase() : "—"}</span>
                <span className={`${styles.statusText} ${styles.version}`}>v{core.version}</span>
              </span>
            </div>
            {onSwitchWorkspace ? (
              // The whole row opens the switch, so the path keeps the width of the sidebar.
              <button
                type="button"
                className={styles.workspaceSwitch}
                aria-label={`Switch workspace: ${core.data_dir_display ?? "—"}`}
                title={rail ? `Switch workspace: ${core.data_dir_display ?? "—"}` : undefined}
                onClick={onSwitchWorkspace}
              >
                <span className={styles.path} title={core.data_dir ?? undefined}>
                  {core.data_dir_display ?? "—"}
                </span>
                <Icon d="M5 6l3-3l3 3M5 10l3 3l3-3" size={12} className={styles.selector} />
              </button>
            ) : (
              <span className={styles.path} title={core.data_dir ?? undefined}>
                {core.data_dir_display ?? "—"}
              </span>
            )}
          </div>
          <AccountMenu name={accountName ?? null} onOpenSettings={() => onNavigate("settings/account")} />
        </div>
      </div>
    </nav>
  );
}
