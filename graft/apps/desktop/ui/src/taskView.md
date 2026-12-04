# apps/desktop/ui/src/taskView.ts

- isOpenTask · function · L5-L7 — function isOpenTask(task: TaskDto): boolean
- isApprovable · function · L10-L12 — function isApprovable(task: TaskDto): boolean
- approvableTasks · function · L15-L19 — function approvableTasks(objectives: ObjectiveDto[] | null): { objective: ObjectiveDto; task: TaskDto }[]
- isReassignable · function · L22-L25 — function isReassignable(task: TaskDto): boolean
- hasEvidence · function · L31-L40 — function hasEvidence(task: TaskDto): boolean
- TaskLinks · interface · L43-L50 — interface TaskLinks
- taskLinks · function · L53-L79 — function taskLinks(objective: ObjectiveDto): Map<string, TaskLinks>
- stepOf · function · L58-L68 — stepOf = (task: TaskDto): number
- lastAttempt · function · L82-L87 — function lastAttempt(task: TaskDto): AttemptDto | null
- agentName · function · L93-L96 — function agentName(agentId: string, agents: AgentDto[], loaded: boolean): string
- routedAgentLabel · function · L102-L104 — function routedAgentLabel(agentId: string, agents: AgentDto[]): string
- routedAttempts · function · L107-L111 — function routedAttempts(task: TaskDto): { attempt: AttemptDto; routing: RoutingDecisionDto }[]
- TaskDetail · interface · L114-L124 — interface TaskDetail
- reason · function · L127-L133 — function reason(kind: "waiting" | "cause", code: string, message: string): TaskDetail
- taskDetail · function · L139-L162 — function taskDetail(task: TaskDto): TaskDetail | null
- excerpt · function · L165-L169 — function excerpt(text: string, max = 140): string
- titleOf · function · L181-L184 — function titleOf(text: string): string
