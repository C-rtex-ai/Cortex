# apps/desktop/ui/src/components/Sidebar.tsx

- Screen · type · L29-L41 — type Screen = | "agents" | "tasks" | "approvals" | "processes" | "runtimes" | "apps" | "mcp" | "skills" | "hooks" | "behaviours" | "projects" | "settings";
- isConfigScreen · function · L53-L55 — function isConfigScreen(screen: Screen): boolean
- SidebarProps · interface · L57-L71 — interface SidebarProps
- Sidebar · function · L73-L241 — function Sidebar({ core, screen, onNavigate, pendingAuthorizations = 0, pendingApprovals = 0, onSwitchWorkspace, onSendFeedback, accountName, }: SidebarProps)
