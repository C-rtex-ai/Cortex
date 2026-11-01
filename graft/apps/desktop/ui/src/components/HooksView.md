# apps/desktop/ui/src/components/HooksView.tsx

- formatTime · function · L13-L16 — function formatTime(value: string): string
- policyScopeLabel · function · L19-L31 — function policyScopeLabel( scope: PolicyScopeDto, projects: ProjectDto[], agents: AgentDto[], ): { text: string; title?: string }
- agentName · function · L33-L35 — function agentName(id: string, agents: AgentDto[]): string
- actionLabel · function · L38-L49 — function actionLabel(action: HookActionDto, agents: AgentDto[]): string
- runDetail · function · L52-L56 — function runDetail(run: HookRunDto): string
- HookRow · function · L58-L91 — function HookRow({ hook, projects, agents }: { hook: HookDto; projects: ProjectDto[]; agents: AgentDto[] })
- InvalidEntries · function · L94-L136 — function InvalidEntries({ invalid, file, label }: { invalid: InvalidEntryDto[]; file: string; label: string })
- policyFile · function · L139-L141 — function policyFile(dataDir: string | null, file: string): string
- Runs · function · L143-L206 — function Runs({ runs }: { runs: HookRunDto[] })
- HooksView · function · L212-L253 — function HooksView({ dataDir }: { dataDir: string | null })
