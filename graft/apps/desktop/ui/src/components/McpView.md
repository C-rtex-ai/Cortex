# apps/desktop/ui/src/components/McpView.tsx

- useNow · function · L12-L21 — function useNow(active: boolean): number
- timeLeft · function · L23-L29 — function timeLeft(expiresAt: string, now: number): string
- timeAgo · function · L32-L37 — function timeAgo(requestedAt: string, now: number): string | null
- formatAuthorized · function · L40-L43 — function formatAuthorized(value: string): string
- Server · function · L45-L82 — function Server({ mcp }: { mcp: McpStatusDto | null })
- LocalToken · function · L89-L188 — function LocalToken()
- run · function · L112-L124 — run = async (action: () => Promise<{ enabled: boolean }>)
- copy · function · L126-L134 — copy = async ()
- RequestRowProps · interface · L190-L196 — interface RequestRowProps
- RequestRow · function · L203-L313 — function RequestRow({ request, now, deciding, onDecide }: RequestRowProps)
- cancel · function · L221-L225 — cancel = ()
- confirm · function · L227-L232 — confirm = async (event: FormEvent)
- onKeyDown · function · L234-L236 — onKeyDown = (event: KeyboardEvent)
- ClientRowProps · interface · L315-L322 — interface ClientRowProps
- ClientRow · function · L324-L359 — function ClientRow({ client, confirming, revoking, onAsk, onCancel, onConfirm }: ClientRowProps)
- McpView · function · L362-L511 — function McpView({ mcp }: { mcp: McpStatusDto | null })
- onDecide · function · L382-L403 — onDecide = async ( request: PendingAuthorizationDto, approve: boolean, userCode?: string, ): Promise<"mismatch" | undefined>
- onRevoke · function · L405-L416 — onRevoke = async (client: ConnectedClientDto)
