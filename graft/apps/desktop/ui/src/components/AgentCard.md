# apps/desktop/ui/src/components/AgentCard.tsx

- shortId · function · L20-L22 — function shortId(agentId: string): string
- formatTimestamp · function · L25-L28 — function formatTimestamp(value: string): string
- Row · function · L30-L39 — function Row({ label, value, title }: { label: string; value: ReactNode; title?: string })
- AgentCardProps · interface · L47-L56 — interface AgentCardProps
- AgentCard · function · L58-L249 — function AgentCard({ agent, project, selected, onSelect, size, onResize, onResizeEnd }: AgentCardProps)
- stopSelection · function · L83-L83 — stopSelection = (event: { stopPropagation: () => void })
- flip · function · L84-L87 — flip = (event: { stopPropagation: () => void })
- selectOnKey · function · L88-L94 — selectOnKey = (event: KeyboardEvent<HTMLDivElement>)
- faceClass · function · L95-L95 — faceClass = (extra: string)
- ResizeCornerProps · interface · L251-L255 — interface ResizeCornerProps
- ResizeCorner · function · L261-L295 — function ResizeCorner({ size, onResize, onResizeEnd }: ResizeCornerProps)
- sizeAt · function · L263-L270 — sizeAt = (event: PointerEvent<HTMLDivElement>)
- begin · function · L271-L274 — begin = (event: PointerEvent<HTMLDivElement>)
- move · function · L275-L278 — move = (event: PointerEvent<HTMLDivElement>)
- end · function · L279-L283 — end = (event: PointerEvent<HTMLDivElement>)
