# apps/desktop/ui/src/components/RuntimesView.tsx

- Shown · interface · L16-L19 — interface Shown
- copyText · function · L46-L69 — async function copyText(text: string): Promise<boolean>
- CopyValue · function · L72-L99 — function CopyValue({ value, what }: { value: string; what: string })
- copy · function · L78-L84 — copy = async ()
- Dot · function · L101-L103 — function Dot({ className }: { className: string })
- needsSignIn · function · L109-L111 — function needsSignIn(item: RuntimeSetupItemDto): boolean
- showsInstall · function · L117-L119 — function showsInstall(item: RuntimeSetupItemDto): boolean
- TaskDetail · function · L124-L162 — function TaskDetail({ task, name }: { task: RuntimeInstallTaskDto; name: string })
- RowProps · interface · L164-L169 — interface RowProps
- RuntimeRow · function · L171-L245 — function RuntimeRow({ item, selected, disabled, onToggle }: RowProps)
- RuntimesViewProps · interface · L247-L252 — interface RuntimesViewProps
- RuntimesView · function · L258-L400 — function RuntimesView({ firstRun, onFirstRunDone }: RuntimesViewProps)
- toggle · function · L286-L292 — toggle = (runtimeId: string)
- startInstall · function · L294-L301 — startInstall = async ()
- leaveFirstRun · function · L303-L305 — leaveFirstRun = async ()
