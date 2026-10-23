# apps/desktop/ui/src/components/RuntimesView.tsx

- Shown · interface · L14-L17 — interface Shown
- copyText · function · L44-L67 — async function copyText(text: string): Promise<boolean>
- CopyValue · function · L70-L97 — function CopyValue({ value, what }: { value: string; what: string })
- copy · function · L76-L82 — copy = async ()
- Dot · function · L99-L101 — function Dot({ className }: { className: string })
- needsSignIn · function · L107-L109 — function needsSignIn(item: RuntimeSetupItemDto): boolean
- showsInstall · function · L115-L117 — function showsInstall(item: RuntimeSetupItemDto): boolean
- TaskDetail · function · L119-L136 — function TaskDetail({ task, name }: { task: RuntimeInstallTaskDto; name: string })
- RowProps · interface · L138-L143 — interface RowProps
- RuntimeRow · function · L145-L219 — function RuntimeRow({ item, selected, disabled, onToggle }: RowProps)
- RuntimesViewProps · interface · L221-L226 — interface RuntimesViewProps
- RuntimesView · function · L232-L374 — function RuntimesView({ firstRun, onFirstRunDone }: RuntimesViewProps)
- toggle · function · L260-L266 — toggle = (runtimeId: string)
- startInstall · function · L268-L275 — startInstall = async ()
- leaveFirstRun · function · L277-L279 — leaveFirstRun = async ()
