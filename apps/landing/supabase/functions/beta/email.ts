// Verification-code email and the Resend sender. No user-supplied text (such as the name) ever goes into an email,
// so the form cannot be used to send arbitrary content to arbitrary addresses.

export type CodePurpose = "register" | "restore";

export interface OutgoingEmail {
  to: string;
  subject: string;
  text: string;
  html: string;
  idempotencyKey: string;
}

/** Resolves true when the provider accepted the message; never throws and never exposes the provider's answer. */
export type Mailer = (email: OutgoingEmail) => Promise<boolean>;

export interface CodeEmailInput {
  code: string;
  purpose: CodePurpose;
  expiresAt: string;
  now?: number;
}

const escapeHtml = (value: string): string =>
  value.replace(/[&<>"']/g, (ch) => `&#${ch.charCodeAt(0)};`);

export function buildCodeEmail(input: CodeEmailInput): { subject: string; text: string; html: string } {
  const expires = new Date(input.expiresAt);
  const minutes = Math.max(1, Math.round((expires.getTime() - (input.now ?? Date.now())) / 60_000));
  const at = `${expires.toISOString().slice(11, 16)} UTC`;
  const lifetime = `It expires in ${minutes} minute${minutes === 1 ? "" : "s"} (at ${at}) and works only once.`;
  const why =
    input.purpose === "register"
      ? "You are receiving this because this address was entered in the Cortex beta registration form. " +
        "Entering the code on that page confirms the address and secures the beta place being held for it."
      : "You are receiving this because a sign-in code for the Cortex beta was requested for this address. " +
        "Entering the code on the Cortex page restores access to the beta installer in that browser.";
  const ignore =
    input.purpose === "register"
      ? "If this was not you, ignore this email: the held place is released when the code expires and nothing else happens."
      : "If this was not you, ignore this email: nothing changes without the code.";
  const never = "Cortex will never ask you for this code by email, chat or phone.";

  const text = [
    `Your Cortex beta verification code is ${input.code}`,
    "",
    lifetime,
    "",
    why,
    "",
    ignore,
    never,
  ].join("\n");

  const p = (s: string) => `<p style="margin:0 0 14px">${escapeHtml(s)}</p>`;
  const html = [
    '<div style="font-family:Inter,Segoe UI,Arial,sans-serif;font-size:15px;line-height:1.5;color:#1b1f1d">',
    p("Your Cortex beta verification code is"),
    `<p style="margin:0 0 18px;font-family:'JetBrains Mono',Consolas,monospace;font-size:28px;letter-spacing:6px">` +
      `${escapeHtml(input.code)}</p>`,
    p(lifetime),
    p(why),
    p(ignore),
    p(never),
    "</div>",
  ].join("");

  return { subject: `${input.code} is your Cortex beta code`, text, html };
}

export interface ResendOptions {
  apiKey: string;
  from: string;
  replyTo?: string;
  fetch?: typeof fetch;
  timeoutMs?: number;
}

export function createResendMailer(options: ResendOptions): Mailer {
  const send = options.fetch ?? fetch;
  const timeoutMs = options.timeoutMs ?? 8_000;
  return async (email) => {
    try {
      const response = await send("https://api.resend.com/emails", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${options.apiKey}`,
          "Content-Type": "application/json",
          "Idempotency-Key": email.idempotencyKey,
        },
        body: JSON.stringify({
          from: options.from,
          to: [email.to],
          subject: email.subject,
          text: email.text,
          html: email.html,
          ...(options.replyTo ? { reply_to: options.replyTo } : {}),
        }),
        signal: AbortSignal.timeout(timeoutMs),
      });
      await response.body?.cancel();
      return response.ok;
    } catch {
      return false;
    }
  };
}
