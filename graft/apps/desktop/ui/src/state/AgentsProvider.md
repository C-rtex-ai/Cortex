# apps/desktop/ui/src/state/AgentsProvider.tsx

- CommandOutcome · type · L35-L35 — type CommandOutcome = { ok: true } | { ok: false; error: ErrorDto | null };
- AgentsApi · interface · L37-L75 — interface AgentsApi
- typeInTerminal · function · L83-L88 — async function typeInTerminal(client: CortexClient, agentId: string, input: string): Promise<void>
- useAgents · function · L90-L94 — function useAgents(): AgentsApi
- AgentsProvider · function · L96-L331 — function AgentsProvider({ client, children }: { client: CortexClient; children: ReactNode })
- handle · function · L154-L172 — handle = (event: CortexEventDto)
