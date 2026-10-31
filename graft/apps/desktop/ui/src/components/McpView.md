# apps/desktop/ui/src/components/McpView.tsx

- useNow · function · L11-L20 — function useNow(active: boolean): number
- timeLeft · function · L22-L28 — function timeLeft(expiresAt: string, now: number): string
- timeAgo · function · L31-L36 — function timeAgo(requestedAt: string, now: number): string | null
- formatAuthorized · function · L39-L42 — function formatAuthorized(value: string): string
- Server · function · L44-L71 — function Server({ mcp }: { mcp: McpStatusDto | null })
- LocalToken · function · L78-L177 — function LocalToken()
- run · function · L101-L113 — run = async (action: () => Promise<{ enabled: boolean }>)
- copy · function · L115-L123 — copy = async ()
- RequestRowProps · interface · L179-L185 — interface RequestRowProps
- RequestRow · function · L192-L302 — function RequestRow({ request, now, deciding, onDecide }: RequestRowProps)
- cancel · function · L210-L214 — cancel = ()
- confirm · function · L216-L221 — confirm = async (event: FormEvent)
- onKeyDown · function · L223-L225 — onKeyDown = (event: KeyboardEvent)
- ClientRowProps · interface · L304-L311 — interface ClientRowProps
- ClientRow · function · L313-L348 — function ClientRow({ client, confirming, revoking, onAsk, onCancel, onConfirm }: ClientRowProps)
- McpView · function · L351-L500 — function McpView({ mcp }: { mcp: McpStatusDto | null })
- onDecide · function · L371-L392 — onDecide = async ( request: PendingAuthorizationDto, approve: boolean, userCode?: string, ): Promise<"mismatch" | undefined>
- onRevoke · function · L394-L405 — onRevoke = async (client: ConnectedClientDto)
