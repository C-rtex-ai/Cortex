# apps/desktop/ui/src/state/AgentsProvider.tsx

- CommandOutcome · type · L33-L33 — type CommandOutcome = { ok: true } | { ok: false; error: ErrorDto | null };
- AgentsApi · interface · L35-L63 — interface AgentsApi
- typeInTerminal · function · L71-L76 — async function typeInTerminal(client: CortexClient, agentId: string, input: string): Promise<void>
- useAgents · function · L78-L82 — function useAgents(): AgentsApi
- AgentsProvider · function · L84-L304 — function AgentsProvider({ client, children }: { client: CortexClient; children: ReactNode })
- handle · function · L142-L160 — handle = (event: CortexEventDto)
