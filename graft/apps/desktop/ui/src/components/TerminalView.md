# apps/desktop/ui/src/components/TerminalView.tsx

- Status · type · L23-L23 — type Status = "idle" | "none" | "live" | "ended";
- Emulator · interface · L26-L33 — interface Emulator
- token · function · L35-L37 — function token(name: string): string | undefined
- createEmulator · function · L40-L77 — function createEmulator( box: HTMLElement, size: TerminalSize, onData: (data: string) => void, onBoxResize: () => void, ): Emulator
- setLive · function · L84-L89 — function setLive(term: Terminal, live: boolean)
- fontLoaded · function · L92-L96 — function fontLoaded(): Promise<unknown>
- measure · function · L99-L102 — function measure({ fit, box }: Emulator): TerminalSize | null
- emptyText · function · L104-L109 — function emptyText(agent: AgentDto, status: Status): string | null
- TerminalView · function · L120-L254 — function TerminalView({ agent }: { agent: AgentDto })
- endSession · function · L151-L161 — endSession = ()
- attach · function · L177-L205 — attach = (info: TerminalInfoDto)
- keepKeys · function · L227-L227 — keepKeys = (event: KeyboardEvent<HTMLDivElement>)
