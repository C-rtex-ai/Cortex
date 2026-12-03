# apps/desktop/ui/src/components/SkillsView.tsx

- scopeLabel · function · L29-L33 — function scopeLabel(scope: SkillScopeDto): { text: string; title?: string }
- originLabel · function · L36-L40 — function originLabel(skill: SkillDto, projects: ProjectDto[]): string
- projectName · function · L42-L45 — function projectName(skill: SkillDto, projects: ProjectDto[]): string
- toolFolder · function · L56-L60 — function toolFolder(skill: SkillDto): string | null
- stateLabel · function · L62-L65 — function stateLabel(skill: SkillDto): string
- conflictKind · function · L67-L71 — function conflictKind(kind: SkillConflictDto["kind"]): string
- effectiveStatus · function · L73-L93 — function effectiveStatus(entry: EffectiveSkillDto): string
- emptyMessage · function · L96-L101 — function emptyMessage(dataDir: string | null): string
- agentLabel · function · L103-L105 — function agentLabel(agent: AgentDto): string
- SkillRowProps · interface · L107-L112 — interface SkillRowProps
- actionsFor · function · L115-L127 — function actionsFor(skill: SkillDto): { label: string; enable: boolean; title?: string }[]
- SkillRow · function · L129-L167 — function SkillRow({ skill, projects, changing, onDecide }: SkillRowProps)
- Effective · function · L169-L260 — function Effective({ agents }: { agents: AgentDto[] })
- SkillsView · function · L266-L419 — function SkillsView({ dataDir }: { dataDir: string | null })
- decide · function · L284-L294 — decide = async (skill: SkillDto, enable: boolean)
- agentName · function · L296-L296 — agentName = (id: string)
