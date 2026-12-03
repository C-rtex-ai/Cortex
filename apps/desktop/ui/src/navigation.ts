/**
 * The navigation of the window (ADR 0044, ADR 0054): one sidebar with every area as a group, and its pages inside it.
 * There is no URL router: the Shell keeps the current page. A route carries no action and no decision: opening a page
 * never changes anything in the Core.
 */

export type AreaId = "workspace" | "chats" | "activity" | "control" | "extensions" | "settings";

export type PageId =
  | "workspace/agents"
  | "workspace/usage"
  | "workspace/tasks"
  | "workspace/projects"
  | "chats/main"
  | "activity/processes"
  | "activity/events"
  | "control/approvals"
  | "control/permissions"
  | "extensions/mcp"
  | "extensions/skills"
  | "extensions/hooks"
  | "extensions/behaviours"
  | "extensions/ponytail"
  | "extensions/browser"
  | "settings/general"
  | "settings/runtimes"
  | "settings/models"
  | "settings/account"
  | "settings/apps";

export interface AreaSpec {
  id: AreaId;
  label: string;
  /** In sidebar order. An area of one page is that page: it has nothing to open or close. */
  pages: readonly PageId[];
}

export const AREAS = [
  { id: "workspace", label: "Workspace", pages: ["workspace/agents", "workspace/usage", "workspace/tasks", "workspace/projects"] },
  { id: "chats", label: "Chats", pages: ["chats/main"] },
  { id: "activity", label: "Activity", pages: ["activity/processes", "activity/events"] },
  { id: "control", label: "Control", pages: ["control/approvals", "control/permissions"] },
  {
    id: "extensions",
    label: "Extensions",
    pages: [
      "extensions/mcp",
      "extensions/skills",
      "extensions/hooks",
      "extensions/behaviours",
      "extensions/ponytail",
      "extensions/browser",
    ],
  },
  {
    id: "settings",
    label: "Settings",
    pages: ["settings/general", "settings/runtimes", "settings/models", "settings/account", "settings/apps"],
  },
] as const satisfies readonly AreaSpec[];

/** The name of each page: the same names the screens had, so messages, the guide and the docs stay true. */
export const PAGE_LABELS: Record<PageId, string> = {
  "workspace/agents": "Agents",
  "workspace/usage": "CLI usage",
  "workspace/tasks": "Tasks",
  "workspace/projects": "Projects",
  "chats/main": "Chats",
  "activity/processes": "Processes",
  "activity/events": "Events",
  "control/approvals": "Approvals",
  "control/permissions": "Permissions",
  "extensions/mcp": "MCP",
  "extensions/skills": "Skills",
  "extensions/hooks": "Hooks",
  "extensions/behaviours": "Behaviours",
  "extensions/ponytail": "Ponytail",
  "extensions/browser": "Browser",
  "settings/general": "General",
  "settings/runtimes": "Runtimes",
  "settings/models": "Models",
  "settings/account": "Account",
  "settings/apps": "Apps",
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
  processes: "activity/processes",
  approvals: "control/approvals",
  mcp: "extensions/mcp",
  skills: "extensions/skills",
  hooks: "extensions/hooks",
  behaviours: "extensions/behaviours",
  settings: "settings/general",
  runtimes: "settings/runtimes",
  apps: "settings/apps",
} as const satisfies Record<Screen, PageId>;

export const HOME: PageId = "workspace/agents";

/** "2 pending approval requests": what a badge of the navigation counts, as its accessible name. */
export function pendingLabel(count: number, what: string): string {
  return `${count} pending ${what} ${count === 1 ? "request" : "requests"}`;
}

export function areaOf(page: PageId): AreaId {
  return page.split("/")[0] as AreaId;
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
  return Object.hasOwn(PAGE_LABELS, page) ? (page as PageId) : null;
}
