# apps/desktop/ui/src/components/Sidebar.tsx

- Screen · type · L27-L37 — type Screen = | "agents" | "tasks" | "approvals" | "processes" | "runtimes" | "mcp" | "skills" | "hooks" | "behaviours" | "settings";
- isConfigScreen · function · L48-L50 — function isConfigScreen(screen: Screen): boolean
- SidebarProps · interface · L52-L66 — interface SidebarProps
- Sidebar · function · L68-L230 — function Sidebar({ core, screen, onNavigate, pendingAuthorizations = 0, pendingApprovals = 0, onSwitchWorkspace, onSendFeedback, accountName, }: SidebarProps)
