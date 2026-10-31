# apps/desktop/ui/src/taskView.ts

- isOpenTask · function · L4-L6 — function isOpenTask(task: TaskDto): boolean
- isApprovable · function · L9-L11 — function isApprovable(task: TaskDto): boolean
- isReassignable · function · L14-L17 — function isReassignable(task: TaskDto): boolean
- hasEvidence · function · L23-L32 — function hasEvidence(task: TaskDto): boolean
- TaskLinks · interface · L35-L42 — interface TaskLinks
- taskLinks · function · L45-L71 — function taskLinks(objective: ObjectiveDto): Map<string, TaskLinks>
- stepOf · function · L50-L60 — stepOf = (task: TaskDto): number
- lastAttempt · function · L74-L79 — function lastAttempt(task: TaskDto): AttemptDto | null
- agentName · function · L85-L88 — function agentName(agentId: string, agents: AgentDto[], loaded: boolean): string
- routedAgentLabel · function · L94-L96 — function routedAgentLabel(agentId: string, agents: AgentDto[]): string
- routedAttempts · function · L99-L103 — function routedAttempts(task: TaskDto): { attempt: AttemptDto; routing: RoutingDecisionDto }[]
- TaskDetail · interface · L106-L114 — interface TaskDetail
- taskDetail · function · L120-L143 — function taskDetail(task: TaskDto): TaskDetail | null
- excerpt · function · L146-L150 — function excerpt(text: string, max = 140): string
