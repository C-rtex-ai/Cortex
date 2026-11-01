# apps/desktop/ui/src/components/AgentCard.tsx

- shortId · function · L22-L24 — function shortId(agentId: string): string
- formatTimestamp · function · L27-L30 — function formatTimestamp(value: string): string
- Row · function · L32-L41 — function Row({ label, value, title }: { label: string; value: ReactNode; title?: string })
- AgentCardProps · interface · L59-L68 — interface AgentCardProps
- AgentCard · function · L70-L308 — function AgentCard({ agent, project, selected, onSelect, size, onResize, onResizeEnd }: AgentCardProps)
- stopSelection · function · L105-L105 — stopSelection = (event: { stopPropagation: () => void })
- flip · function · L106-L109 — flip = (event: { stopPropagation: () => void })
- selectOnKey · function · L110-L116 — selectOnKey = (event: KeyboardEvent<HTMLDivElement>)
- faceClass · function · L117-L117 — faceClass = (extra: string)
- openMenu · function · L120-L131 — openMenu = (event: MouseEvent<HTMLDivElement>)
- ResizeCornerProps · interface · L310-L314 — interface ResizeCornerProps
- ResizeCorner · function · L320-L354 — function ResizeCorner({ size, onResize, onResizeEnd }: ResizeCornerProps)
- sizeAt · function · L322-L329 — sizeAt = (event: PointerEvent<HTMLDivElement>)
- begin · function · L330-L333 — begin = (event: PointerEvent<HTMLDivElement>)
- move · function · L334-L337 — move = (event: PointerEvent<HTMLDivElement>)
- end · function · L338-L342 — end = (event: PointerEvent<HTMLDivElement>)
