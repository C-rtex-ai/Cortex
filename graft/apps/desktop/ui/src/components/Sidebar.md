# apps/desktop/ui/src/components/Sidebar.tsx

- Screen · type · L35-L45 — type Screen = | "agents" | "tasks" | "approvals" | "processes" | "runtimes" | "mcp" | "skills" | "hooks" | "behaviours" | "settings";
- isConfigScreen · function · L68-L70 — function isConfigScreen(screen: Screen): boolean
- SidebarProps · interface · L72-L84 — interface SidebarProps
- Sidebar · function · L86-L266 — function Sidebar({ core, screen, onNavigate, pendingAuthorizations = 0, pendingApprovals = 0, onSwitchWorkspace, onSendFeedback, }: SidebarProps)
