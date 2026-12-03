# apps/desktop/ui/src/components/McpView.tsx

- useNow · function · L12-L21 — function useNow(active: boolean): number
- timeLeft · function · L23-L29 — function timeLeft(expiresAt: string, now: number): string
- timeAgo · function · L32-L37 — function timeAgo(requestedAt: string, now: number): string | null
- formatAuthorized · function · L40-L43 — function formatAuthorized(value: string): string
- Server · function · L45-L82 — function Server({ mcp }: { mcp: McpStatusDto | null })
- LocalToken · function · L92-L192 — function LocalToken()
- run · function · L115-L127 — run = async (action: () => Promise<{ enabled: boolean }>)
- copy · function · L129-L137 — copy = async ()
- RequestRowProps · interface · L194-L200 — interface RequestRowProps
- RequestRow · function · L207-L317 — function RequestRow({ request, now, deciding, onDecide }: RequestRowProps)
- cancel · function · L225-L229 — cancel = ()
- confirm · function · L231-L236 — confirm = async (event: FormEvent)
- onKeyDown · function · L238-L240 — onKeyDown = (event: KeyboardEvent)
- ClientRowProps · interface · L319-L326 — interface ClientRowProps
- ClientRow · function · L328-L363 — function ClientRow({ client, confirming, revoking, onAsk, onCancel, onConfirm }: ClientRowProps)
- McpView · function · L366-L515 — function McpView({ mcp }: { mcp: McpStatusDto | null })
- onDecide · function · L386-L407 — onDecide = async ( request: PendingAuthorizationDto, approve: boolean, userCode?: string, ): Promise<"mismatch" | undefined>
- onRevoke · function · L409-L420 — onRevoke = async (client: ConnectedClientDto)
