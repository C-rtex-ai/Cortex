# apps/desktop/ui/src/components/SkillsView.tsx

- scopeLabel · function · L29-L33 — function scopeLabel(scope: SkillScopeDto): { text: string; title?: string }
- originLabel · function · L36-L40 — function originLabel(skill: SkillDto, projects: ProjectDto[]): string
- stateLabel · function · L42-L45 — function stateLabel(skill: SkillDto): string
- conflictKind · function · L47-L51 — function conflictKind(kind: SkillConflictDto["kind"]): string
- effectiveStatus · function · L53-L73 — function effectiveStatus(entry: EffectiveSkillDto): string
- emptyMessage · function · L76-L81 — function emptyMessage(dataDir: string | null): string
- agentLabel · function · L83-L85 — function agentLabel(agent: AgentDto): string
- SkillRowProps · interface · L87-L92 — interface SkillRowProps
- actionsFor · function · L95-L107 — function actionsFor(skill: SkillDto): { label: string; enable: boolean; title?: string }[]
- SkillRow · function · L109-L147 — function SkillRow({ skill, projects, changing, onDecide }: SkillRowProps)
- Effective · function · L149-L240 — function Effective({ agents }: { agents: AgentDto[] })
- SkillsView · function · L246-L395 — function SkillsView({ dataDir }: { dataDir: string | null })
- decide · function · L264-L274 — decide = async (skill: SkillDto, enable: boolean)
- agentName · function · L276-L276 — agentName = (id: string)
