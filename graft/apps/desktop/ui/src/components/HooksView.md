# apps/desktop/ui/src/components/HooksView.tsx

- formatTime · function · L9-L12 — function formatTime(value: string): string
- policyScopeLabel · function · L15-L27 — function policyScopeLabel( scope: PolicyScopeDto, projects: ProjectDto[], agents: AgentDto[], ): { text: string; title?: string }
- agentName · function · L29-L31 — function agentName(id: string, agents: AgentDto[]): string
- actionLabel · function · L34-L45 — function actionLabel(action: HookActionDto, agents: AgentDto[]): string
- runDetail · function · L48-L52 — function runDetail(run: HookRunDto): string
- HookRow · function · L54-L87 — function HookRow({ hook, projects, agents }: { hook: HookDto; projects: ProjectDto[]; agents: AgentDto[] })
- InvalidEntries · function · L90-L132 — function InvalidEntries({ invalid, file, label }: { invalid: InvalidEntryDto[]; file: string; label: string })
- policyFile · function · L135-L137 — function policyFile(dataDir: string | null, file: string): string
- Runs · function · L139-L194 — function Runs({ runs }: { runs: HookRunDto[] })
- HooksView · function · L200-L241 — function HooksView({ dataDir }: { dataDir: string | null })
