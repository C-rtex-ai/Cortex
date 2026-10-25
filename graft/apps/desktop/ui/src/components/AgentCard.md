# apps/desktop/ui/src/components/AgentCard.tsx

- shortId · function · L19-L21 — function shortId(agentId: string): string
- formatTimestamp · function · L24-L27 — function formatTimestamp(value: string): string
- Row · function · L29-L38 — function Row({ label, value, title }: { label: string; value: ReactNode; title?: string })
- AgentCardProps · interface · L46-L51 — interface AgentCardProps
- AgentCard · function · L53-L234 — function AgentCard({ agent, project, selected, onSelect }: AgentCardProps)
- stopSelection · function · L74-L74 — stopSelection = (event: { stopPropagation: () => void })
- flip · function · L75-L78 — flip = (event: { stopPropagation: () => void })
- selectOnKey · function · L79-L85 — selectOnKey = (event: KeyboardEvent<HTMLDivElement>)
- faceClass · function · L86-L86 — faceClass = (extra: string)
