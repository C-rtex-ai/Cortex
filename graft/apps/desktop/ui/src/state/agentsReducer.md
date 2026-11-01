# apps/desktop/ui/src/state/agentsReducer.ts

- CommandKind · type · L6-L6 — type CommandKind = "start" | "stop" | "restart" | "pause" | "resume" | "send" | "remove";
- AgentOutput · interface · L8-L14 — interface AgentOutput
- AgentsState · interface · L16-L37 — interface AgentsState
- AgentsAction · type · L39-L53 — type AgentsAction = | { type: "loadStarted" } | { type: "loaded"; projects: ProjectDto[]; runtimes: RuntimeDto[]; agents: AgentDto[] } | { type: "loadFailed"; error: ErrorDto } | { type: "syncFailed"; error: ErrorDto } | { type: "syncErrorDismissed" } | { type: "projectAdded"; project: ProjectDto } | { type: "agentUpserted"; agent: AgentDto } | { type: "agentRemoved"; agentId: string } | { type: "selected"; agentId: string | null } | { type: "commandStarted"; agentId: string; command: CommandKind } | { type: "commandFinished"; agentId: string; command: CommandKind; agent?: AgentDto; error?: ErrorDto } | { type: "commandErrorDismissed"; agentId: string } | { type: "outputRead"; agentId: string; slice: OutputSliceDto } | { type: "workChanged"; agentId: string; work: AgentWorkDto };
- parseTimestamp · function · L71-L77 — function parseTimestamp(value: string): { seconds: number; fraction: string } | null
- isOlder · function · L80-L85 — function isOlder(candidate: string, current: string): boolean
- upsertAgent · function · L88-L94 — function upsertAgent(agents: AgentDto[], agent: AgentDto): AgentDto[]
- acceptWork · function · L97-L105 — function acceptWork( held: Record<string, AgentWorkDto>, agentId: string, work: AgentWorkDto, ): Record<string, AgentWorkDto>
- acceptSnapshots · function · L107-L109 — function acceptSnapshots(held: Record<string, AgentWorkDto>, agents: AgentDto[]): Record<string, AgentWorkDto>
- without · function · L111-L114 — function without<T>(record: Record<string, T>, key: string): Record<string, T>
- finishCommand · function · L116-L123 — function finishCommand( pending: Record<string, CommandKind[]>, agentId: string, command: CommandKind, ): Record<string, CommandKind[]>
- appendOutput · function · L125-L136 — function appendOutput(held: AgentOutput | undefined, slice: OutputSliceDto): AgentOutput | null
- agentsReducer · function · L138-L208 — function agentsReducer(state: AgentsState, action: AgentsAction): AgentsState
