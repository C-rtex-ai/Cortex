# apps/desktop/ui/src/components/SkillsView.tsx

- scopeLabel · function · L28-L32 — function scopeLabel(scope: SkillScopeDto): { text: string; title?: string }
- originLabel · function · L35-L39 — function originLabel(skill: SkillDto, projects: ProjectDto[]): string
- stateLabel · function · L41-L44 — function stateLabel(skill: SkillDto): string
- conflictKind · function · L46-L50 — function conflictKind(kind: SkillConflictDto["kind"]): string
- effectiveStatus · function · L52-L72 — function effectiveStatus(entry: EffectiveSkillDto): string
- emptyMessage · function · L75-L80 — function emptyMessage(dataDir: string | null): string
- agentLabel · function · L82-L84 — function agentLabel(agent: AgentDto): string
- SkillRowProps · interface · L86-L91 — interface SkillRowProps
- actionsFor · function · L94-L106 — function actionsFor(skill: SkillDto): { label: string; enable: boolean; title?: string }[]
- SkillRow · function · L108-L146 — function SkillRow({ skill, projects, changing, onDecide }: SkillRowProps)
- Effective · function · L148-L239 — function Effective({ agents }: { agents: AgentDto[] })
- SkillsView · function · L245-L393 — function SkillsView({ dataDir }: { dataDir: string | null })
- decide · function · L263-L273 — decide = async (skill: SkillDto, enable: boolean)
- agentName · function · L275-L275 — agentName = (id: string)
