# apps/desktop/ui/src/components/AgentCard.tsx

- shortId · function · L24-L26 — function shortId(agentId: string): string
- formatTimestamp · function · L29-L32 — function formatTimestamp(value: string): string
- Row · function · L34-L43 — function Row({ label, value, title }: { label: string; value: ReactNode; title?: string })
- AgentCardProps · interface · L61-L70 — interface AgentCardProps
- AgentCard · function · L72-L339 — function AgentCard({ agent, project, selected, onSelect, size, onResize, onResizeEnd }: AgentCardProps)
- stopSelection · function · L111-L111 — stopSelection = (event: { stopPropagation: () => void })
- start · function · L112-L115 — start = (event: { stopPropagation: () => void })
- flip · function · L116-L119 — flip = (event: { stopPropagation: () => void })
- selectOnKey · function · L120-L126 — selectOnKey = (event: KeyboardEvent<HTMLDivElement>)
- faceClass · function · L127-L127 — faceClass = (extra: string)
- openMenu · function · L130-L141 — openMenu = (event: MouseEvent<HTMLDivElement>)
- ResizeCornerProps · interface · L341-L345 — interface ResizeCornerProps
- ResizeCorner · function · L351-L385 — function ResizeCorner({ size, onResize, onResizeEnd }: ResizeCornerProps)
- sizeAt · function · L353-L360 — sizeAt = (event: PointerEvent<HTMLDivElement>)
- begin · function · L361-L364 — begin = (event: PointerEvent<HTMLDivElement>)
- move · function · L365-L368 — move = (event: PointerEvent<HTMLDivElement>)
- end · function · L369-L373 — end = (event: PointerEvent<HTMLDivElement>)
