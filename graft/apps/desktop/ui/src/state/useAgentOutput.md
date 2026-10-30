# apps/desktop/ui/src/state/useAgentOutput.ts

- isProducingOutput · function · L10-L12 — function isProducingOutput(state: AgentState): boolean
- pollsOutput · function · L18-L20 — function pollsOutput(agent: Pick<AgentDto, "state" | "interaction">, work: AgentWorkDto | undefined): boolean
- AgentOutputOptions · interface · L22-L31 — interface AgentOutputOptions
- useAgentOutput · function · L40-L81 — function useAgentOutput( agent: AgentDto | null, { intervalMs = POLL_INTERVAL_MS, readWhenIdle = true }: AgentOutputOptions = {}, ): void
- startPolling · function · L58-L60 — startPolling = ()
- stopPolling · function · L61-L64 — stopPolling = ()
- onVisibilityChange · function · L65-L72 — onVisibilityChange = ()
