# apps/desktop/ui/src/components/RoutingDecision.tsx

- Context · interface · L16-L19 — interface Context
- choiceLabel · function · L21-L23 — function choiceLabel(choice: RouteChoiceDto, { agents, runtimes }: Context): string
- List · function · L25-L42 — function List({ title, items }: { title: string; items: ReactNode[] })
- exclusionItems · function · L44-L52 — function exclusionItems(excluded: RouteExclusionDto[], agents: AgentDto[]): ReactNode[]
- WaitingExclusions · function · L55-L66 — function WaitingExclusions({ excluded, agents }: { excluded: RouteExclusionDto[]; agents: AgentDto[] })
- modelDetail · function · L76-L90 — function modelDetail(model: ModelDecisionDto): string
- RoutingDecision · function · L93-L174 — function RoutingDecision({ attempt, routing, context, }: { attempt: AttemptDto; routing: RoutingDecisionDto; context: Context; })
