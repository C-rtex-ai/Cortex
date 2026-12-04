# apps/desktop/ui/src/components/RuntimesView.tsx

- Shown · interface · L18-L21 — interface Shown
- copyText · function · L48-L71 — async function copyText(text: string): Promise<boolean>
- CopyValue · function · L74-L101 — function CopyValue({ value, what }: { value: string; what: string })
- copy · function · L80-L86 — copy = async ()
- Dot · function · L103-L105 — function Dot({ className }: { className: string })
- needsSignIn · function · L111-L113 — function needsSignIn(item: RuntimeSetupItemDto): boolean
- showsInstall · function · L119-L121 — function showsInstall(item: RuntimeSetupItemDto): boolean
- TaskDetail · function · L126-L164 — function TaskDetail({ task, name }: { task: RuntimeInstallTaskDto; name: string })
- RowProps · interface · L166-L171 — interface RowProps
- RuntimeRow · function · L173-L247 — function RuntimeRow({ item, selected, disabled, onToggle }: RowProps)
- RuntimesViewProps · interface · L249-L254 — interface RuntimesViewProps
- RuntimesView · function · L260-L446 — function RuntimesView({ firstRun, onFirstRunDone }: RuntimesViewProps)
- toggle · function · L290-L296 — toggle = (runtimeId: string)
- startInstall · function · L298-L305 — startInstall = async ()
- leaveFirstRun · function · L307-L309 — leaveFirstRun = async ()
