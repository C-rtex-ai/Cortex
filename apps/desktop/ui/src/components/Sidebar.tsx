import type { CoreStatusDto } from "../api/types";
import logoUrl from "../assets/logo.png";
import { AccountMenu } from "./AccountMenu";
import styles from "./Sidebar.module.css";

const ICONS: Record<string, string> = {
  Agents: "M8 3.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5zM3 13.5c0-3 2-4.5 5-4.5s5 1.5 5 4.5",
  Tasks: "M4.5 2.5h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM5.5 8l2 2l3-4",
  Approvals: "M8 2.5l5 2v3.5c0 3-2.2 5-5 6c-2.8-1-5-3-5-6V4.5zM5.8 8l1.6 1.6L10.5 6.5",
  Processes:
    "M4 3h8a1.5 1.5 0 0 1 1.5 1.5v7A1.5 1.5 0 0 1 12 13H4a1.5 1.5 0 0 1-1.5-1.5v-7A1.5 1.5 0 0 1 4 3zM5 7l2 1.5L5 10M8.5 10.5h2.5",
  Runtimes: "M8 2.5l5.5 3l-5.5 3l-5.5-3zM2.5 8.5l5.5 3l5.5-3M2.5 11l5.5 3l5.5-3",
  Apps: "M2.5 2.5h4v4h-4zM9.5 2.5h4v4h-4zM2.5 9.5h4v4h-4zM9.5 9.5h4v4h-4z",
};

/**
 * The five places of the core loop (docs/ux-audit.md, section 4), in the order a new developer meets them. Everything
 * else (MCP, Skills, Hooks, Behaviours, Projects, the settings) is in the Configuration sidebar of Settings.
 */
const ITEMS: { name: string; screen: Screen }[] = [
  { name: "Agents", screen: "agents" },
  { name: "Tasks", screen: "tasks" },
  { name: "Approvals", screen: "approvals" },
  { name: "Processes", screen: "processes" },
  { name: "Runtimes", screen: "runtimes" },
  { name: "Apps", screen: "apps" },
];

export type Screen =
  | "agents"
  | "tasks"
  | "approvals"
  | "processes"
  | "runtimes"
  | "apps"
  | "mcp"
  | "skills"
  | "hooks"
  | "behaviours"
  | "projects"
  | "settings";

/** The Configuration sidebar of Settings, which the gear opens. `settings` is its General page. */
export const CONFIG_SECTIONS: { screen: Screen; label: string }[] = [
  { screen: "settings", label: "General" },
  { screen: "mcp", label: "MCP" },
  { screen: "skills", label: "Skills" },
  { screen: "hooks", label: "Hooks" },
  { screen: "behaviours", label: "Behaviours" },
  { screen: "projects", label: "Projects" },
];

export function isConfigScreen(screen: Screen): boolean {
  return CONFIG_SECTIONS.some((section) => section.screen === screen);
}

interface SidebarProps {
  core: CoreStatusDto;
  screen: Screen;
  onNavigate: (screen: Screen) => void;
  /** Remote MCP authorization requests waiting for the user; the Settings gear shows the count while it is not zero. */
  pendingAuthorizations?: number;
  /** Permission requests waiting for the user (S13.1); the Approvals item shows the count while it is not zero. */
  pendingApprovals?: number;
  /** Opens the workspace switch (ADR 0017); without it the WORKSPACE has no button. */
  onSwitchWorkspace?: () => void;
  /** Opens the question that restores the projects to their latest snapshot (ADR 0043); without it there is no button. */
  onRestoreSnapshot?: () => void;
  /** Opens the feedback form. Without it the footer offers no feedback button. */
  onSendFeedback?: () => void;
  /** The beta participant's name for the account row while no one is signed in; a dash while it is not known. */
  accountName?: string | null;
}

export function Sidebar({
  core,
  screen,
  onNavigate,
  pendingAuthorizations = 0,
  pendingApprovals = 0,
  onSwitchWorkspace,
  onRestoreSnapshot,
  onSendFeedback,
  accountName,
}: SidebarProps) {
  const ready = core.phase === "READY";
  return (
    <nav className={styles.sidebar} aria-label="Primary">
      {/* The left end of the title bar: it drags the window. */}
      <div className={styles.brand} data-tauri-drag-region="deep">
        <img className={styles.mark} src={logoUrl} alt="" />
        <span className={styles.wordmark}>CORTEX</span>
      </div>
      <div className={styles.sections}>
        {ITEMS.map(({ name, screen: target }) => {
          const current = target === screen;
          return (
            <button
              key={name}
              type="button"
              className={`${styles.item} ${current ? styles.selected : styles.link}`}
              aria-current={current ? "page" : undefined}
              data-tour={target}
              onClick={() => onNavigate(target)}
            >
              <svg
                className={styles.icon}
                width="14"
                height="14"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.4"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d={ICONS[name]} />
              </svg>
              <span>{name}</span>
              {name === "Approvals" && pendingApprovals > 0 ? (
                <>
                  {/* The space keeps the name of the button readable: "Approvals 2 pending ...". */}{" "}
                  <span
                    className={styles.badge}
                    role="img"
                    aria-label={`${pendingApprovals} pending approval ${pendingApprovals === 1 ? "request" : "requests"}`}
                  >
                    {pendingApprovals}
                  </span>
                </>
              ) : null}
            </button>
          );
        })}
      </div>
      <div className={styles.footer}>
        <div className={styles.footerActions}>
          {onRestoreSnapshot ? (
            <button
              type="button"
              className={styles.settings}
              aria-label="Restore snapshot"
              title="Put the projects back as they were before their latest session"
              onClick={onRestoreSnapshot}
            >
              <svg
                width="18"
                height="18"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.3"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M2.5 8a5.5 5.5 0 1 0 1.7-4M2.5 2.5v3h3M8 5v3.2l2 1.3" />
              </svg>
              <span>Restore</span>
            </button>
          ) : null}
          <button
            type="button"
            className={styles.settings}
            aria-label={
              pendingAuthorizations > 0
                ? `Settings ${pendingAuthorizations} pending authorization ${pendingAuthorizations === 1 ? "request" : "requests"}`
                : "Settings"
            }
            title="Settings"
            aria-current={isConfigScreen(screen) ? "page" : undefined}
            onClick={() => onNavigate("settings")}
          >
            <svg
              width="18"
              height="18"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.3"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M6.6 3.41L7 1.68L9 1.68L9.4 3.41L10.25 3.76L11.76 2.82L13.18 4.24L12.24 5.75L12.59 6.6L14.32 7L14.32 9L12.59 9.4L12.24 10.25L13.18 11.76L11.76 13.18L10.25 12.24L9.4 12.59L9 14.32L7 14.32L6.6 12.59L5.75 12.24L4.24 13.18L2.82 11.76L3.76 10.25L3.41 9.4L1.68 9L1.68 7L3.41 6.6L3.76 5.75L2.82 4.24L4.24 2.82L5.75 3.76ZM10.2 8a2.2 2.2 0 1 0 -4.4 0a2.2 2.2 0 1 0 4.4 0" />
            </svg>
            <span>Settings</span>
            {/* The MCP screen is in Settings now: a request waiting for approval stays visible here. */}
            {pendingAuthorizations > 0 ? (
              <span className={styles.badge} aria-hidden="true">
                {pendingAuthorizations}
              </span>
            ) : null}
          </button>
          {onSendFeedback ? (
            <button
              type="button"
              className={styles.settings}
              aria-label="Send feedback"
              title="Send feedback"
              onClick={onSendFeedback}
            >
              <svg
                width="18"
                height="18"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.3"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M3 3h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H7l-3 2.5V11H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z" />
              </svg>
              <span>Feedback</span>
            </button>
          ) : null}
        </div>
        <div className={styles.footerBase}>
          <div className={styles.workspace}>
            <div className={styles.workspaceHead}>
              <span className={styles.footerLabel}>WORKSPACE</span>
              <span className={styles.status} role="group" aria-label="Core status">
                <span className={`${styles.dot} ${ready ? styles.dotReady : ""}`} aria-hidden="true" />
                <span>{core.phase ? core.phase.toLowerCase() : "—"}</span>
                <span className={styles.version}>v{core.version}</span>
              </span>
            </div>
            {onSwitchWorkspace ? (
              // The whole row opens the switch, so the path keeps the width of the sidebar.
              <button
                type="button"
                className={styles.workspaceSwitch}
                aria-label={`Switch workspace: ${core.data_dir_display ?? "—"}`}
                onClick={onSwitchWorkspace}
              >
                <span className={styles.path} title={core.data_dir ?? undefined}>
                  {core.data_dir_display ?? "—"}
                </span>
                <svg
                  className={styles.selector}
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
                  <path d="M5 6l3-3l3 3M5 10l3 3l3-3" />
                </svg>
              </button>
            ) : (
              <span className={styles.path} title={core.data_dir ?? undefined}>
                {core.data_dir_display ?? "—"}
              </span>
            )}
          </div>
          <AccountMenu name={accountName ?? null} onOpenSettings={() => onNavigate("settings")} />
        </div>
      </div>
    </nav>
  );
}
