# apps/desktop/ui/src/taskView.ts

- isOpenTask · function · L4-L6 — function isOpenTask(task: TaskDto): boolean
- isApprovable · function · L9-L11 — function isApprovable(task: TaskDto): boolean
- hasEvidence · function · L14-L16 — function hasEvidence(task: TaskDto): boolean
- lastAttempt · function · L19-L24 — function lastAttempt(task: TaskDto): AttemptDto | null
- agentName · function · L30-L33 — function agentName(agentId: string, agents: AgentDto[], loaded: boolean): string
- routedAgentLabel · function · L39-L41 — function routedAgentLabel(agentId: string, agents: AgentDto[]): string
- routedAttempts · function · L44-L48 — function routedAttempts(task: TaskDto): { attempt: AttemptDto; routing: RoutingDecisionDto }[]
- TaskDetail · interface · L51-L59 — interface TaskDetail
- taskDetail · function · L65-L88 — function taskDetail(task: TaskDto): TaskDetail | null
- excerpt · function · L91-L95 — function excerpt(text: string, max = 140): string
