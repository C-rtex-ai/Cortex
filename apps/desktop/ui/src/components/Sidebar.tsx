import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import {
  Bot,
  ChartPie,
  ChevronsUpDown,
  FolderGit2,
  History,
  ListTodo,
  MessageSquareHeart,
  MessagesSquare,
  PanelLeftClose,
  PanelLeftOpen,
  ScrollText,
  Settings,
  ShieldCheck,
  Sparkles,
  Webhook,
  type LucideIcon,
} from "lucide-react";

import type { CoreStatusDto } from "../api/types";
import logoUrl from "../assets/logo.png";
import { AREAS, PAGE_LABELS, isSettingsPage, pendingLabel, type AreaSpec, type PageId } from "../navigation";
import { CHATS_VISITED_KEY, markSeen, seen } from "../whatsNew";
import { AccountMenu } from "./AccountMenu";
import styles from "./Sidebar.module.css";

/** The symbol of each page: what a person finds it by when the sidebar is a rail of icons. */
export const PAGE_ICONS: Partial<Record<PageId, LucideIcon>> = {
  "workspace/agents": Bot,
  "chats/main": MessagesSquare,
  "workspace/tasks": ListTodo,
  "workspace/usage": ChartPie,
  "workspace/projects": FolderGit2,
  "control/approvals": ShieldCheck,
  "extensions/skills": Sparkles,
  "extensions/hooks": Webhook,
  "extensions/behaviours": ScrollText,
};

/** Under this width the sidebar is a rail of icons, whatever the person chose (ADR 0054). */
export const NARROW_WIDTH = 900;

function useNarrowWindow(): boolean {
  const [narrow, setNarrow] = useState(() => window.innerWidth < NARROW_WIDTH);
  useEffect(() => {
    const measure = () => setNarrow(window.innerWidth < NARROW_WIDTH);
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);
  return narrow;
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

interface SidebarProps {
  core: CoreStatusDto;
  /** The page on screen: it is marked. */
  page: PageId;
  /** Opens one page, or Settings over it. */
  onNavigate: (page: PageId) => void;
  /** Permission requests and task verifications waiting for the user; Control shows the count while it is not zero. */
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

/** The one navigation of the window (ADR 0054, WIT-61): every page in reach, one click away. */
export function Sidebar({
  core,
  page,
  onNavigate,
  pendingApprovals = 0,
  onSwitchWorkspace,
  onRestoreSnapshot,
  onSendFeedback,
  accountName,
  collapsed = false,
  onToggleCollapsed,
}: SidebarProps) {
  const ready = core.phase === "READY";
  const narrow = useNarrowWindow();
  const rail = collapsed || narrow;
  const list = useRef<HTMLDivElement>(null);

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

  /** Up and down walk the pages; Tab keeps its order. */
  const onListKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const item = (event.target as Element).closest<HTMLButtonElement>("[data-nav-item]");
    if (!item) return;
    const items = [...list.current!.querySelectorAll<HTMLButtonElement>("[data-nav-item]")];
    const at = items.indexOf(item);
    const move: Record<string, HTMLButtonElement | undefined> = {
      ArrowDown: items[at + 1],
      ArrowUp: items[at - 1],
      Home: items[0],
      End: items[items.length - 1],
    };
    if (!(event.key in move)) return;
    move[event.key]?.focus();
    event.preventDefault();
  };

  // The counts only inform: opening a page decides nothing.
  const waiting: Partial<Record<PageId, [number, string]>> = { "control/approvals": [pendingApprovals, "approval"] };
  // Chats is new (WIT-48): marked until it is opened once.
  const [chatsNew, setChatsNew] = useState(() => !seen(CHATS_VISITED_KEY));
  useEffect(() => {
    if (page === "chats/main" && chatsNew) {
      markSeen(CHATS_VISITED_KEY);
      setChatsNew(false);
    }
  }, [page, chatsNew]);

  const collapseLabel = collapsed ? "Expand sidebar" : "Collapse sidebar";
  const sections = (AREAS as readonly AreaSpec[]).filter((area) => area.id !== "settings");

  return (
    <nav className={`${styles.sidebar} ${rail ? styles.collapsed : ""}`} data-rail={rail ? "" : undefined} aria-label="Primary">
      {/* The left end of the title bar: it drags the window. */}
      <div className={styles.brand} data-tauri-drag-region="deep">
        <img className={styles.mark} src={logoUrl} alt="" />
        <span className={styles.wordmark}>CORTEX</span>
      </div>
      <div className={styles.sections} ref={list} onKeyDown={onListKeyDown}>
        {sections.map((area) => (
          <div key={area.id} data-group={area.id} className={styles.group} role="group" aria-label={area.label}>
            <span className={styles.sectionTitle} aria-hidden="true">
              {area.label}
            </span>
            {area.pages.map((target) => {
              const Icon = PAGE_ICONS[target]!;
              const label = PAGE_LABELS[target];
              const isNew = target === "chats/main" && chatsNew;
              const count = waiting[target];
              return (
                <button
                  key={target}
                  type="button"
                  className={`${styles.item} ${target === page ? styles.selected : ""}`}
                  aria-current={target === page ? "page" : undefined}
                  data-nav-item
                  data-tour={target}
                  title={rail ? (isNew ? `${label} (new)` : label) : undefined}
                  onClick={() => onNavigate(target)}
                >
                  <Icon size={16} strokeWidth={1.75} className={styles.icon} aria-hidden="true" />
                  <span className={styles.label}>{label}</span>
                  {isNew ? (
                    <span className={styles.newTag} aria-hidden="true">
                      New
                    </span>
                  ) : null}
                  {count ? <Badge count={count[0]} what={count[1]} /> : null}
                </button>
              );
            })}
          </div>
        ))}
      </div>
      <div className={styles.footer}>
        <button
          type="button"
          className={`${styles.item} ${isSettingsPage(page) ? styles.selected : ""}`}
          data-tour="area-settings"
          title={rail ? "Settings" : undefined}
          onClick={() => onNavigate("settings/general")}
        >
          <Settings size={16} strokeWidth={1.75} className={styles.icon} aria-hidden="true" />
          <span className={styles.label}>Settings</span>
        </button>
        <div className={styles.footerActions}>
          {onSendFeedback ? (
            <button type="button" className={styles.action} aria-label="Send feedback" title="Send feedback" onClick={onSendFeedback}>
              <MessageSquareHeart size={16} strokeWidth={1.75} aria-hidden="true" />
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
              <History size={16} strokeWidth={1.75} aria-hidden="true" />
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
              {collapsed ? (
                <PanelLeftOpen size={16} strokeWidth={1.75} aria-hidden="true" />
              ) : (
                <PanelLeftClose size={16} strokeWidth={1.75} aria-hidden="true" />
              )}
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
                <ChevronsUpDown size={12} className={styles.selector} aria-hidden="true" />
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
