# apps/landing/supabase/functions/beta/handler.ts

- Json · type · L9-L9 — type Json = Record<string, unknown>;
- Rpc · type · L11-L11 — type Rpc = (fn: string, args: Json) => Promise<Json>;
- Signer · type · L13-L13 — type Signer = (bucket: string, object: string, expiresIn: number) => Promise<string | null>;
- Deps · interface · L15-L27 — interface Deps
- pick · function · L83-L87 — pick = (source: Json, keys: readonly string[]): Json
- installerInfo · function · L94-L104 — function installerInfo(value: unknown): Json | null
- rateLimitKey · function · L110-L122 — function rateLimitKey(ip: string): string
- clientIp · function · L125-L133 — function clientIp(req: Request): string
- actionOf · function · L135-L140 — function actionOf(url: string): string | null
- Body · type · L142-L142 — type Body = { ok: true; value: Json } | { ok: false; error: string };
- readJson · function · L144-L160 — async function readJson(req: Request, limit: number): Promise<Body>
- field · function · L162-L165 — field = (body: Json, key: string, max: number): string | null
- createHandler · function · L167-L391 — function createHandler(deps: Deps): (req: Request) => Promise<Response>
- respond · function · L173-L185 — respond = (status: number, body: Json, origin: string | null, extra: Record<string, string> = {})
- failure · function · L187-L192 — failure = (error: string, origin: string | null, details: Json = {})
- fromRpcError · function · L195-L200 — fromRpcError = (action: string, result: Json, origin: string | null)
- recordDelivery · function · L202-L209 — recordDelivery = async (codeId: string, delivered: boolean): Promise<Json | null>
- deliver · function · L212-L246 — deliver = async (action: string, result: Json, origin: string | null)
