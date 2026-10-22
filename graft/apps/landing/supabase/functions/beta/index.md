# apps/landing/supabase/functions/beta/index.ts

- env · function · L25-L25 — env = (name: string): string | undefined
- serverKey · function · L27-L35 — function serverKey(): string | undefined
- rpc · function · L44-L57 — async function rpc(fn: string, args: Json): Promise<Json>
- signer · function · L59-L77 — async function signer(bucket: string, object: string, expiresIn: number): Promise<string | null>
- mailer · function · L80-L88 — function mailer()
- allowedOrigins · function · L90-L95 — function allowedOrigins()
- log · function · L97-L97 — log = (event: string, detail: Json)
