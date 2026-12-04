# apps/desktop/ui/src/components/TerminalView.tsx

- Status · type · L24-L24 — type Status = "idle" | "none" | "live" | "ended";
- Emulator · interface · L27-L34 — interface Emulator
- token · function · L36-L38 — function token(name: string): string | undefined
- terminalTheme · function · L41-L49 — function terminalTheme()
- createEmulator · function · L52-L83 — function createEmulator( box: HTMLElement, size: TerminalSize, onData: (data: string) => void, onBoxResize: () => void, ): Emulator
- setLive · function · L90-L95 — function setLive(term: Terminal, live: boolean)
- fontLoaded · function · L98-L102 — function fontLoaded(): Promise<unknown>
- measure · function · L105-L108 — function measure({ fit, box }: Emulator): TerminalSize | null
- emptyText · function · L110-L115 — function emptyText(agent: AgentDto, status: Status): string | null
- TerminalView · function · L126-L269 — function TerminalView({ agent }: { agent: AgentDto })
- repaint · function · L148-L150 — repaint = ()
- endSession · function · L166-L176 — endSession = ()
- attach · function · L192-L220 — attach = (info: TerminalInfoDto)
- keepKeys · function · L242-L242 — keepKeys = (event: KeyboardEvent<HTMLDivElement>)
