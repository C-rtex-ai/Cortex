# apps/landing/supabase/functions/beta/handler.ts

- Json · type · L9-L9 — type Json = Record<string, unknown>;
- Rpc · type · L11-L11 — type Rpc = (fn: string, args: Json) => Promise<Json>;
- Signer · type · L13-L13 — type Signer = (bucket: string, object: string, expiresIn: number) => Promise<string | null>;
- Deps · interface · L15-L27 — interface Deps
- pick · function · L67-L71 — pick = (source: Json, keys: readonly string[]): Json
- installerInfo · function · L78-L88 — function installerInfo(value: unknown): Json | null
- rateLimitKey · function · L94-L106 — function rateLimitKey(ip: string): string
- clientIp · function · L109-L117 — function clientIp(req: Request): string
- actionOf · function · L119-L124 — function actionOf(url: string): string | null
- Body · type · L126-L126 — type Body = { ok: true; value: Json } | { ok: false; error: string };
- readJson · function · L128-L144 — async function readJson(req: Request): Promise<Body>
- field · function · L146-L149 — field = (body: Json, key: string, max: number): string | null
- createHandler · function · L151-L330 — function createHandler(deps: Deps): (req: Request) => Promise<Response>
- respond · function · L157-L169 — respond = (status: number, body: Json, origin: string | null, extra: Record<string, string> = {})
- failure · function · L171-L176 — failure = (error: string, origin: string | null, details: Json = {})
- fromRpcError · function · L179-L184 — fromRpcError = (action: string, result: Json, origin: string | null)
- recordDelivery · function · L186-L193 — recordDelivery = async (codeId: string, delivered: boolean): Promise<Json | null>
- deliver · function · L196-L230 — deliver = async (action: string, result: Json, origin: string | null)
