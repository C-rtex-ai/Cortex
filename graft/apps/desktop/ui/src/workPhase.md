# apps/desktop/ui/src/workPhase.ts

- PhaseTone · type · L27-L27 — type PhaseTone = "neutral" | "healthy" | "failure";
- PhaseView · interface · L29-L36 — interface PhaseView
- ProgressView · interface · L38-L44 — interface ProgressView
- WorkView · interface · L46-L49 — interface WorkView
- phaseLabel · function · L52-L54 — function phaseLabel(phase: WorkPhaseId): string
- fallbackLabel · function · L57-L61 — function fallbackLabel(work: AgentWorkDto): string
- phaseTone · function · L63-L67 — function phaseTone(work: AgentWorkDto): PhaseTone
- phaseView · function · L69-L71 — function phaseView(label: string, tone: PhaseTone, title?: string): PhaseView
- progressView · function · L74-L81 — function progressView(progress: WorkProgressDto | null): ProgressView
- workView · function · L87-L99 — function workView(agent: Pick<AgentDto, "state" | "interaction">, work: AgentWorkDto | undefined): WorkView
