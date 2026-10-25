# apps/landing/supabase/functions/beta/email.ts

- OutgoingEmail · interface · L6-L10 — interface OutgoingEmail
- MailResult · type · L19-L21 — type MailResult = | { ok: true } | { ok: false; status: number | null; error: string; cause: "sender" | "message" };
- Mailer · type · L24-L24 — type Mailer = (email: OutgoingEmail) => Promise<MailResult>;
- redactEmails · function · L26-L26 — redactEmails = (text: string): string
- providerReason · function · L29-L45 — async function providerReason(response: Response): Promise<string>
- EmailJsOptions · interface · L47-L55 — interface EmailJsOptions
- createEmailJsMailer · function · L59-L101 — function createEmailJsMailer(options: EmailJsOptions): Mailer
- post · function · L63-L75 — post = (email: OutgoingEmail)
