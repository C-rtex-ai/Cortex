/**
 * The navigation of the window (ADR 0044, ADR 0054, WIT-61): one flat sidebar of pages in two sections, and Settings,
 * which opens as a window over the page instead of being a page itself.
 * There is no URL router: the Shell keeps the current page. A route carries no action and no decision: opening a page
 * never changes anything in the Core.
 */

export type AreaId = "workspace" | "extensions" | "settings";

export type PageId =
  | "workspace/agents"
  | "workspace/usage"
  | "workspace/tasks"
  | "workspace/projects"
  | "chats/main"
  | "control/approvals"
  | "extensions/skills"
  | "extensions/hooks"
  | "extensions/behaviours"
  | "settings/general"
  | "settings/runtimes"
  | "settings/models"
  | "settings/account"
  | "settings/help";

export interface AreaSpec {
  id: AreaId;
  label: string;
  /** In sidebar order. */
  pages: readonly PageId[];
}

export const AREAS = [
  {
    id: "workspace",
    label: "Workspace",
    pages: ["workspace/agents", "chats/main", "workspace/tasks", "workspace/usage", "workspace/projects", "control/approvals"],
  },
  { id: "extensions", label: "Extensions", pages: ["extensions/skills", "extensions/hooks", "extensions/behaviours"] },
  {
    id: "settings",
    label: "Settings",
    pages: ["settings/general", "settings/models", "settings/runtimes", "settings/account", "settings/help"],
  },
] as const satisfies readonly AreaSpec[];

export const PAGE_LABELS: Record<PageId, string> = {
  "workspace/agents": "Agents",
  "workspace/usage": "Usage",
  "workspace/tasks": "Tasks",
  "workspace/projects": "Projects",
  "chats/main": "Chats",
  "control/approvals": "Control",
  "extensions/skills": "Skills",
  "extensions/hooks": "Hooks",
  "extensions/behaviours": "Behaviours",
  "settings/general": "General",
  "settings/runtimes": "Runtimes",
  "settings/models": "Models",
  "settings/account": "Account",
  "settings/help": "Help",
};

/** The screen ids from before the areas. Every caller that still names one lands on the page that holds it now. */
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

export const LEGACY_SCREEN = {
  agents: "workspace/agents",
  tasks: "workspace/tasks",
  projects: "workspace/projects",
  // The processes are on each agent's card now.
  processes: "workspace/agents",
  approvals: "control/approvals",
  // The MCP server runs by itself; what a person can fix about the agent CLIs is in Runtimes.
  mcp: "settings/runtimes",
  skills: "extensions/skills",
  hooks: "extensions/hooks",
  behaviours: "extensions/behaviours",
  settings: "settings/general",
  runtimes: "settings/runtimes",
  apps: "settings/general",
} as const satisfies Record<Screen, PageId>;

export const HOME: PageId = "workspace/agents";

/** "2 pending approval requests": what a badge of the navigation counts, as its accessible name. */
export function pendingLabel(count: number, what: string): string {
  return `${count} pending ${what} ${count === 1 ? "request" : "requests"}`;
}

export function areaOf(page: PageId): AreaId {
  return (AREAS as readonly AreaSpec[]).find((area) => area.pages.includes(page))!.id;
}

/** Settings opens over the page, as its own window; it is never the page on screen. */
export function isSettingsPage(page: PageId): boolean {
  return areaOf(page) === "settings";
}

/** The page a target names: a page as it is, an old screen id through `LEGACY_SCREEN`. */
export function pageOf(target: PageId | Screen): PageId {
  return Object.hasOwn(LEGACY_SCREEN, target) ? LEGACY_SCREEN[target as Screen] : (target as PageId);
}

/** Window-scoped memory of the last page (session storage, like the selected agent). A value it cannot read is ignored. */
export const ROUTE_KEY = "cortex.route";
export const ROUTE_VERSION = "v1";

export function storedRoute(page: PageId): string {
  return `${ROUTE_VERSION}:${page}`;
}

export function parseRoute(stored: string | null): PageId | null {
  if (stored === null || !stored.startsWith(`${ROUTE_VERSION}:`)) return null;
  const page = stored.slice(ROUTE_VERSION.length + 1);
  return Object.hasOwn(PAGE_LABELS, page) && !isSettingsPage(page as PageId) ? (page as PageId) : null;
}
