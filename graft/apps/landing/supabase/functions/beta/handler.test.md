# apps/landing/supabase/functions/beta/handler.test.ts

- Call · type · L17-L17 — type Call = { fn: string; args: Json };
- setup · function · L19-L66 — function setup(answers: Record<string, Json | Error> = {}, overrides: Partial<Deps> = {})
- post · function · L68-L74 — function post(action: string, body: unknown, headers: Record<string, string> = {})
- read · function · L76-L76 — read = async (res: Response)
- leaks · function · L373-L376 — leaks = (body: Json)
- req · function · L526-L526 — req = (headers: Record<string, string>)
- answering · function · L552-L566 — answering = (...responses: (() => Response)[])
- cause · function · L600-L603 — cause = async (status: number, text: string)
- feedback · function · L635-L638 — feedback = (fields: Json = {}, headers: Record<string, string> = {})
