# apps/desktop/ui/src/components/McpView.tsx

- useNow · function · L11-L20 — function useNow(active: boolean): number
- timeLeft · function · L22-L28 — function timeLeft(expiresAt: string, now: number): string
- timeAgo · function · L31-L36 — function timeAgo(requestedAt: string, now: number): string | null
- formatAuthorized · function · L39-L42 — function formatAuthorized(value: string): string
- Server · function · L44-L71 — function Server({ mcp }: { mcp: McpStatusDto | null })
- RequestRowProps · interface · L73-L79 — interface RequestRowProps
- RequestRow · function · L86-L194 — function RequestRow({ request, now, deciding, onDecide }: RequestRowProps)
- cancel · function · L104-L108 — cancel = ()
- confirm · function · L110-L115 — confirm = async (event: FormEvent)
- onKeyDown · function · L117-L119 — onKeyDown = (event: KeyboardEvent)
- ClientRowProps · interface · L196-L203 — interface ClientRowProps
- ClientRow · function · L205-L240 — function ClientRow({ client, confirming, revoking, onAsk, onCancel, onConfirm }: ClientRowProps)
- McpView · function · L243-L391 — function McpView({ mcp }: { mcp: McpStatusDto | null })
- onDecide · function · L263-L284 — onDecide = async ( request: PendingAuthorizationDto, approve: boolean, userCode?: string, ): Promise<"mismatch" | undefined>
- onRevoke · function · L286-L297 — onRevoke = async (client: ConnectedClientDto)
