# apps/desktop/ui/src/state/agentsReducer.ts

- CommandKind · type · L6-L6 — type CommandKind = "start" | "stop" | "restart" | "pause" | "resume" | "send" | "remove";
- AgentOutput · interface · L8-L14 — interface AgentOutput
- AgentsState · interface · L16-L37 — interface AgentsState
- AgentsAction · type · L39-L54 — type AgentsAction = | { type: "loadStarted" } | { type: "loaded"; projects: ProjectDto[]; runtimes: RuntimeDto[]; agents: AgentDto[] } | { type: "loadFailed"; error: ErrorDto } | { type: "syncFailed"; error: ErrorDto } | { type: "syncErrorDismissed" } | { type: "projectAdded"; project: ProjectDto } | { type: "projectRemoved"; projectId: string } | { type: "agentUpserted"; agent: AgentDto } | { type: "agentRemoved"; agentId: string } | { type: "selected"; agentId: string | null } | { type: "commandStarted"; agentId: string; command: CommandKind } | { type: "commandFinished"; agentId: string; command: CommandKind; agent?: AgentDto; error?: ErrorDto } | { type: "commandErrorDismissed"; agentId: string } | { type: "outputRead"; agentId: string; slice: OutputSliceDto } | { type: "workChanged"; agentId: string; work: AgentWorkDto };
- parseTimestamp · function · L72-L78 — function parseTimestamp(value: string): { seconds: number; fraction: string } | null
- isOlder · function · L81-L86 — function isOlder(candidate: string, current: string): boolean
- upsertAgent · function · L89-L95 — function upsertAgent(agents: AgentDto[], agent: AgentDto): AgentDto[]
- acceptWork · function · L98-L106 — function acceptWork( held: Record<string, AgentWorkDto>, agentId: string, work: AgentWorkDto, ): Record<string, AgentWorkDto>
- acceptSnapshots · function · L108-L110 — function acceptSnapshots(held: Record<string, AgentWorkDto>, agents: AgentDto[]): Record<string, AgentWorkDto>
- without · function · L112-L115 — function without<T>(record: Record<string, T>, key: string): Record<string, T>
- finishCommand · function · L117-L124 — function finishCommand( pending: Record<string, CommandKind[]>, agentId: string, command: CommandKind, ): Record<string, CommandKind[]>
- appendOutput · function · L126-L137 — function appendOutput(held: AgentOutput | undefined, slice: OutputSliceDto): AgentOutput | null
- agentsReducer · function · L139-L211 — function agentsReducer(state: AgentsState, action: AgentsAction): AgentsState
