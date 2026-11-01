# apps/desktop/ui/src/agentActions.ts

- isReplying · function · L20-L25 — function isReplying( agent: Pick<AgentDto, "state" | "interaction">, work: Pick<AgentWorkDto, "turn"> | undefined, ): boolean
- AgentActions · interface · L27-L39 — interface AgentActions
- agentActions · function · L47-L64 — function agentActions(state: AgentState): AgentActions
- MenuAction · type · L66-L66 — type MenuAction = "pause" | "resume" | "stop" | "start" | "edit" | "restart" | "remove";
- MenuEntry · interface · L69-L76 — interface MenuEntry
- agentMenu · function · L84-L137 — function agentMenu( agent: Pick<AgentDto, "state" | "interaction">, work: Pick<AgentWorkDto, "turn"> | undefined, pending: readonly CommandKind[], ): MenuEntry[]
- row · function · L94-L97 — row = (action: MenuAction, label: string, reason: string | undefined, destructive = false): MenuEntry
