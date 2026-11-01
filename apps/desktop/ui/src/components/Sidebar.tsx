import { useState } from "react";

import type { CoreStatusDto } from "../api/types";
import logoUrl from "../assets/logo.png";
import { NOT_AVAILABLE } from "../notAvailable";
import { AccountMenu } from "./AccountMenu";
import styles from "./Sidebar.module.css";

const ICONS: Record<string, string> = {
  Agents: "M8 3.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5zM3 13.5c0-3 2-4.5 5-4.5s5 1.5 5 4.5",
  Tasks: "M4.5 2.5h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM5.5 8l2 2l3-4",
  Context: "M2.5 4h11M2.5 8h11M2.5 12h7",
  Processes:
    "M4 3h8a1.5 1.5 0 0 1 1.5 1.5v7A1.5 1.5 0 0 1 12 13H4a1.5 1.5 0 0 1-1.5-1.5v-7A1.5 1.5 0 0 1 4 3zM5 7l2 1.5L5 10M8.5 10.5h2.5",
  Runtimes: "M8 2.5l5.5 3l-5.5 3l-5.5-3zM2.5 8.5l5.5 3l5.5-3M2.5 11l5.5 3l5.5-3",
  Resources: "M2.5 2.5h4.5v4.5h-4.5zM9 2.5h4.5v4.5h-4.5zM2.5 9h4.5v4.5h-4.5zM9 9h4.5v4.5h-4.5z",
  Events: "M6.5 4h7M6.5 8h7M6.5 12h7M2.5 4h.01M2.5 8h.01M2.5 12h.01",
  MCP: "M4 6a2 2 0 1 0 0 4a2 2 0 1 0 0-4zM12 6a2 2 0 1 0 0 4a2 2 0 1 0 0-4zM6 8h4",
  Tools:
    "M2.5 5h11M2.5 11h11M6 3.4a1.6 1.6 0 1 0 0 3.2a1.6 1.6 0 1 0 0-3.2zM10 9.4a1.6 1.6 0 1 0 0 3.2a1.6 1.6 0 1 0 0-3.2z",
  Skills: "M9 2.5L4 9h4l-1 4.5L12 7H8z",
  Hooks: "M6 3v6a3 3 0 1 0 6 0V8M4.5 3h3",
  Behaviours:
    "M4 3a1.5 1.5 0 1 0 0 3a1.5 1.5 0 1 0 0-3zM4 6v4M4 10a1.5 1.5 0 1 0 0 3a1.5 1.5 0 1 0 0-3zM12 3a1.5 1.5 0 1 0 0 3a1.5 1.5 0 1 0 0-3zM12 6c0 3-4 2-8 4",
  Approvals: "M8 2.5l5 2v3.5c0 3-2.2 5-5 6c-2.8-1-5-3-5-6V4.5zM5.8 8l1.6 1.6L10.5 6.5",
};

const SECTIONS: { label: string; items: string[] }[] = [
  { label: "CORE", items: ["Agents", "Tasks", "Approvals", "Context"] },
  { label: "SYSTEM", items: ["Processes", "Runtimes", "Resources", "Events"] },
  { label: "EXTENSIONS", items: ["MCP", "Tools"] },
  { label: "GLOBALS", items: ["Skills", "Hooks", "Behaviours"] },
];

export type Screen =
  | "agents"
  | "tasks"
  | "approvals"
  | "processes"
  | "runtimes"
  | "mcp"
  | "skills"
  | "hooks"
  | "behaviours"
  | "settings";

/** Only these items have a screen; the others are placeholders until their Core part exists. */
const SCREENS: Record<string, Screen> = {
  Agents: "agents",
  Tasks: "tasks",
  Approvals: "approvals",
  Processes: "processes",
  Runtimes: "runtimes",
  MCP: "mcp",
  Skills: "skills",
  Hooks: "hooks",
  Behaviours: "behaviours",
};

export const CONFIG_SECTIONS: { screen: Screen; label: string }[] = [
  { screen: "settings", label: "General" },
  { screen: "mcp", label: "MCP" },
  { screen: "skills", label: "Skills" },
  { screen: "hooks", label: "Hooks" },
  { screen: "behaviours", label: "Behaviours" },
];

export function isConfigScreen(screen: Screen): boolean {
  return CONFIG_SECTIONS.some((section) => section.screen === screen);
}

interface SidebarProps {
  core: CoreStatusDto;
  screen: Screen;
  onNavigate: (screen: Screen) => void;
  /** Remote MCP authorization requests waiting for the user; the MCP item shows the count while it is not zero. */
  pendingAuthorizations?: number;
  /** Permission requests waiting for the user (S13.1); the Approvals item shows the count while it is not zero. */
  pendingApprovals?: number;
  /** Opens the workspace switch (ADR 0017); without it the WORKSPACE has no button. */
  onSwitchWorkspace?: () => void;
  /** Opens the feedback form. Without it the footer offers no feedback button. */
  onSendFeedback?: () => void;
}

export function Sidebar({
  core,
  screen,
  onNavigate,
  pendingAuthorizations = 0,
  pendingApprovals = 0,
  onSwitchWorkspace,
  onSendFeedback,
}: SidebarProps) {
  const ready = core.phase === "READY";
  const [closed, setClosed] = useState<Record<string, boolean>>({});
  return (
    <nav className={styles.sidebar} aria-label="Primary">
      {/* The left end of the title bar: it drags the window. */}
      <div className={styles.brand} data-tauri-drag-region="deep">
        <img className={styles.mark} src={logoUrl} alt="" />
        <span className={styles.wordmark}>CORTEX</span>
      </div>
      <div className={styles.sections}>
        {SECTIONS.map((section) => (
          <div key={section.label}>
            <button
              type="button"
              className={styles.sectionLabel}
              aria-expanded={!closed[section.label]}
              onClick={() => setClosed((prev) => ({ ...prev, [section.label]: !prev[section.label] }))}
            >
              {section.label}
            </button>
            {closed[section.label] ? null : section.items.map((name) => {
              const target = SCREENS[name];
              const available = target !== undefined;
              const current = target === screen;
              return (
                <button
                  key={name}
                  type="button"
                  className={`${styles.item} ${current ? styles.selected : available ? styles.link : styles.unavailable}`}
                  aria-current={current ? "page" : undefined}
                  // Really disabled, so it takes no click and says so (QA-009).
                  disabled={!available}
                  title={available ? undefined : NOT_AVAILABLE}
                  onClick={available ? () => onNavigate(target) : undefined}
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
                  {name === "MCP" && pendingAuthorizations > 0 ? (
                    <>
                      {/* The space keeps the name of the button readable: "MCP 2 pending ...". */}{" "}
                      <span
                        className={styles.badge}
                        role="img"
                        aria-label={`${pendingAuthorizations} pending authorization ${pendingAuthorizations === 1 ? "request" : "requests"}`}
                      >
                        {pendingAuthorizations}
                      </span>
                    </>
                  ) : null}
                  {name === "Approvals" && pendingApprovals > 0 ? (
                    <>
                      {" "}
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
        ))}
      </div>
      <div className={styles.footer}>
        <button
          type="button"
          className={styles.settings}
          aria-label="Settings"
          title="Settings"
          aria-current={screen === "settings" ? "page" : undefined}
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
          </button>
        ) : null}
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
        <AccountMenu />
      </div>
    </nav>
  );
}
