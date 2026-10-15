// Verification-code email, sent through an EmailJS template (REST API, server side, with the account's private
// key). The template owns the wording; the only values sent are `to_email`, `verification_code` and `name`, the
// name stored for that participant (at most 80 characters, no control characters; the template must use the
// double-brace `{{name}}`, which EmailJS HTML-escapes, never the raw triple-brace form).

export interface OutgoingEmail {
  to: string;
  name: string;
  code: string;
}

/**
 * Outcome of handing a message to the provider. `ok` means the provider accepted it (not that it was delivered).
 * On failure, `status` is the provider's HTTP status (null when no answer came back) and `error` a short reason
 * for the server log, with any email address in it redacted; neither ever reaches the browser. `cause` says whose
 * problem it is: "sender" when the provider refuses our account, keys, service or template, so no recipient could
 * get mail; "message" for everything else (this recipient, limits, outages).
 */
export type MailResult =
  | { ok: true }
  | { ok: false; status: number | null; error: string; cause: "sender" | "message" };

/** Never throws. */
export type Mailer = (email: OutgoingEmail) => Promise<MailResult>;

const redactEmails = (text: string): string => text.replace(/[^\s@<>"'(),;:]+@[^\s@<>"'(),;:]+/g, "[email]");

/** Short, log-safe reason from a provider error body: EmailJS answers errors in plain text. */
async function providerReason(response: Response): Promise<string> {
  try {
    const text = (await response.text()).slice(0, 2000);
    let reason = text;
    try {
      const body = JSON.parse(text);
      if (body && typeof body === "object") {
        reason = [body.name, body.message].filter((part) => typeof part === "string" && part).join(": ") || text;
      }
    } catch {
      // not JSON: keep the raw text
    }
    return redactEmails(reason).replace(/\s+/g, " ").trim().slice(0, 300) || "no details";
  } catch {
    return "unreadable response";
  }
}

export interface EmailJsOptions {
  serviceId: string;
  templateId: string;
  publicKey: string;
  privateKey: string;
  fetch?: typeof fetch;
  wait?: (ms: number) => Promise<void>;
  timeoutMs?: number;
}

export const EMAILJS_SEND_URL = "https://api.emailjs.com/api/v1.0/email/send";

export function createEmailJsMailer(options: EmailJsOptions): Mailer {
  const send = options.fetch ?? fetch;
  const wait = options.wait ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  const timeoutMs = options.timeoutMs ?? 8_000;
  const post = (email: OutgoingEmail) =>
    send(EMAILJS_SEND_URL, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        service_id: options.serviceId,
        template_id: options.templateId,
        user_id: options.publicKey,
        accessToken: options.privateKey,
        template_params: { to_email: email.to, name: email.name, verification_code: email.code },
      }),
      signal: AbortSignal.timeout(timeoutMs),
    });
  return async (email) => {
    try {
      let response = await post(email);
      // EmailJS allows one request per second per account; a refused request was not sent, so retry it once.
      if (response.status === 429) {
        await response.body?.cancel();
        await wait(1_100);
        response = await post(email);
      }
      if (response.ok) {
        await response.body?.cancel();
        return { ok: true };
      }
      const error = await providerReason(response);
      // 400: invalid or missing public key, service or template ID. 401/403: private key refused, or API calls
      // from non-browser applications not enabled (Account > Security). 404: unknown account. 412: the email
      // service itself cannot send (e.g. the Gmail connection must be renewed). 422 "recipients address is
      // empty": the template's To field does not use {{to_email}}. None of these depend on the recipient.
      const sender = [400, 401, 403, 404, 412].includes(response.status) ||
        (response.status === 422 && /recipients? address is empty/i.test(error));
      return { ok: false, status: response.status, error, cause: sender ? "sender" : "message" };
    } catch (e) {
      return { ok: false, status: null, error: e instanceof Error ? e.name : "request failed", cause: "message" };
    }
  };
}
