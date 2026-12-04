# apps/desktop/ui/src/components/Sidebar.tsx

- storedGroups · function · L28-L31 — function storedGroups(): AreaId[]
- useNarrowWindow · function · L33-L41 — function useNarrowWindow(): boolean
- measure · function · L36-L36 — measure = ()
- Icon · function · L43-L60 — function Icon({ d, size = 14, className }: { d: string; size?: number; className?: string })
- Badge · function · L63-L73 — function Badge({ count, what }: { count: number; what: string })
- Flyout · interface · L76-L80 — interface Flyout
- SidebarProps · interface · L82-L104 — interface SidebarProps
- Sidebar · function · L107-L413 — function Sidebar({ core, page, onNavigate, pendingAuthorizations = 0, pendingApprovals = 0, onSwitchWorkspace, onRestoreSnapshot, onSendFeedback, accountName, collapsed = false, onToggleCollapsed, }: SidebarProps)
- setOpen · function · L128-L135 — setOpen = (area: AreaId, open: boolean)
- close · function · L151-L154 — close = (event: Event)
- dismiss · function · L155-L155 — dismiss = ()
- openFlyout · function · L164-L168 — openFlyout = (area: AreaSpec, button: HTMLElement)
- select · function · L170-L173 — select = (target: PageId)
- onKeyDown · function · L180-L188 — onKeyDown = (event: KeyboardEvent)
- onListKeyDown · function · L194-L227 — onListKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>)
- onListBlur · function · L229-L233 — onListBlur = (event: FocusEvent<HTMLDivElement>)
