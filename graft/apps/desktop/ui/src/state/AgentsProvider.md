# apps/desktop/ui/src/state/AgentsProvider.tsx

- CommandOutcome · type · L33-L33 — type CommandOutcome = { ok: true } | { ok: false; error: ErrorDto | null };
- AgentsApi · interface · L35-L65 — interface AgentsApi
- typeInTerminal · function · L73-L78 — async function typeInTerminal(client: CortexClient, agentId: string, input: string): Promise<void>
- useAgents · function · L80-L84 — function useAgents(): AgentsApi
- AgentsProvider · function · L86-L314 — function AgentsProvider({ client, children }: { client: CortexClient; children: ReactNode })
- handle · function · L144-L162 — handle = (event: CortexEventDto)
