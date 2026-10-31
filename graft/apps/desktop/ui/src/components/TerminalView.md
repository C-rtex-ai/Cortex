# apps/desktop/ui/src/components/TerminalView.tsx

- Status · type · L22-L22 — type Status = "idle" | "none" | "live" | "ended";
- Emulator · interface · L25-L32 — interface Emulator
- token · function · L34-L36 — function token(name: string): string | undefined
- createEmulator · function · L39-L76 — function createEmulator( box: HTMLElement, size: TerminalSize, onData: (data: string) => void, onBoxResize: () => void, ): Emulator
- setLive · function · L83-L88 — function setLive(term: Terminal, live: boolean)
- fontLoaded · function · L91-L95 — function fontLoaded(): Promise<unknown>
- measure · function · L98-L101 — function measure({ fit, box }: Emulator): TerminalSize | null
- emptyText · function · L103-L108 — function emptyText(agent: AgentDto, status: Status): string | null
- TerminalView · function · L119-L254 — function TerminalView({ agent }: { agent: AgentDto })
- endSession · function · L150-L160 — endSession = ()
- attach · function · L176-L204 — attach = (info: TerminalInfoDto)
- keepKeys · function · L226-L226 — keepKeys = (event: KeyboardEvent<HTMLDivElement>)
