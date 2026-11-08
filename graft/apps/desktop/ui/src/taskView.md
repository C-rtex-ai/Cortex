# apps/desktop/ui/src/taskView.ts

- isOpenTask · function · L5-L7 — function isOpenTask(task: TaskDto): boolean
- isApprovable · function · L10-L12 — function isApprovable(task: TaskDto): boolean
- isReassignable · function · L15-L18 — function isReassignable(task: TaskDto): boolean
- hasEvidence · function · L24-L33 — function hasEvidence(task: TaskDto): boolean
- TaskLinks · interface · L36-L43 — interface TaskLinks
- taskLinks · function · L46-L72 — function taskLinks(objective: ObjectiveDto): Map<string, TaskLinks>
- stepOf · function · L51-L61 — stepOf = (task: TaskDto): number
- lastAttempt · function · L75-L80 — function lastAttempt(task: TaskDto): AttemptDto | null
- agentName · function · L86-L89 — function agentName(agentId: string, agents: AgentDto[], loaded: boolean): string
- routedAgentLabel · function · L95-L97 — function routedAgentLabel(agentId: string, agents: AgentDto[]): string
- routedAttempts · function · L100-L104 — function routedAttempts(task: TaskDto): { attempt: AttemptDto; routing: RoutingDecisionDto }[]
- TaskDetail · interface · L107-L117 — interface TaskDetail
- reason · function · L120-L126 — function reason(kind: "waiting" | "cause", code: string, message: string): TaskDetail
- taskDetail · function · L132-L155 — function taskDetail(task: TaskDto): TaskDetail | null
- excerpt · function · L158-L162 — function excerpt(text: string, max = 140): string
- titleOf · function · L174-L177 — function titleOf(text: string): string
