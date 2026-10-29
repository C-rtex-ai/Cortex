# apps/desktop/ui/src/components/AgentCard.tsx

- shortId · function · L20-L22 — function shortId(agentId: string): string
- formatTimestamp · function · L25-L28 — function formatTimestamp(value: string): string
- Row · function · L30-L39 — function Row({ label, value, title }: { label: string; value: ReactNode; title?: string })
- AgentCardProps · interface · L47-L56 — interface AgentCardProps
- AgentCard · function · L58-L240 — function AgentCard({ agent, project, selected, onSelect, size, onResize, onResizeEnd }: AgentCardProps)
- stopSelection · function · L79-L79 — stopSelection = (event: { stopPropagation: () => void })
- flip · function · L80-L83 — flip = (event: { stopPropagation: () => void })
- selectOnKey · function · L84-L90 — selectOnKey = (event: KeyboardEvent<HTMLDivElement>)
- faceClass · function · L91-L91 — faceClass = (extra: string)
- ResizeCornerProps · interface · L242-L246 — interface ResizeCornerProps
- ResizeCorner · function · L252-L286 — function ResizeCorner({ size, onResize, onResizeEnd }: ResizeCornerProps)
- sizeAt · function · L254-L261 — sizeAt = (event: PointerEvent<HTMLDivElement>)
- begin · function · L262-L265 — begin = (event: PointerEvent<HTMLDivElement>)
- move · function · L266-L269 — move = (event: PointerEvent<HTMLDivElement>)
- end · function · L270-L274 — end = (event: PointerEvent<HTMLDivElement>)
