# apps/landing/supabase/functions/beta/handler.ts

- Json · type · L9-L9 — type Json = Record<string, unknown>;
- Rpc · type · L11-L11 — type Rpc = (fn: string, args: Json) => Promise<Json>;
- Signer · type · L13-L13 — type Signer = (bucket: string, object: string, expiresIn: number) => Promise<string | null>;
- Deps · interface · L15-L27 — interface Deps
- pick · function · L80-L84 — pick = (source: Json, keys: readonly string[]): Json
- installerInfo · function · L91-L101 — function installerInfo(value: unknown): Json | null
- rateLimitKey · function · L107-L119 — function rateLimitKey(ip: string): string
- clientIp · function · L122-L130 — function clientIp(req: Request): string
- actionOf · function · L132-L137 — function actionOf(url: string): string | null
- Body · type · L139-L139 — type Body = { ok: true; value: Json } | { ok: false; error: string };
- readJson · function · L141-L157 — async function readJson(req: Request, limit: number): Promise<Body>
- field · function · L159-L162 — field = (body: Json, key: string, max: number): string | null
- createHandler · function · L164-L374 — function createHandler(deps: Deps): (req: Request) => Promise<Response>
- respond · function · L170-L182 — respond = (status: number, body: Json, origin: string | null, extra: Record<string, string> = {})
- failure · function · L184-L189 — failure = (error: string, origin: string | null, details: Json = {})
- fromRpcError · function · L192-L197 — fromRpcError = (action: string, result: Json, origin: string | null)
- recordDelivery · function · L199-L206 — recordDelivery = async (codeId: string, delivered: boolean): Promise<Json | null>
- deliver · function · L209-L243 — deliver = async (action: string, result: Json, origin: string | null)
