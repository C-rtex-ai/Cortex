// Supabase Edge Function "beta": the landing page's beta registration API (deployed with verify_jwt = false;
// the routes are public by design and authorise themselves: codes, access tokens, rate limits in the database).
//
// Environment (Edge Function secrets):
//   SUPABASE_URL, SUPABASE_SECRET_KEYS or SUPABASE_SERVICE_ROLE_KEY   provided by the platform
//   EMAILJS_SERVICE_ID, EMAILJS_TEMPLATE_ID, EMAILJS_PUBLIC_KEY, EMAILJS_PRIVATE_KEY
//                      EmailJS service (Gmail), verification template and account keys; without all four,
//                      registration answers email_not_configured. The account must allow API calls from
//                      non-browser applications (EmailJS Account > Security).
//   BETA_ALLOWED_ORIGINS       extra comma-separated origins (the production site, localhost dev origins and the
//                              desktop app's WebView origins are built in)

import { createEmailJsMailer } from "./email.ts";
import { createHandler, DESKTOP_ORIGINS } from "./handler.ts";
import type { Json } from "./handler.ts";

const PROGRAM = "cortex-beta";
const SITE_ORIGINS = [
  "https://cortex-ai.pntr.dev",
  "http://localhost:5173",
  "http://127.0.0.1:5173",
  "http://localhost:4173",
  "http://127.0.0.1:4173",
];

const env = (name: string): string | undefined => Deno.env.get(name)?.trim() || undefined;

function serverKey(): string | undefined {
  try {
    const keys = JSON.parse(env("SUPABASE_SECRET_KEYS") ?? "{}");
    if (typeof keys?.default === "string" && keys.default) return keys.default;
  } catch {
    // fall back to the legacy key
  }
  return env("SUPABASE_SERVICE_ROLE_KEY");
}

const supabaseUrl = env("SUPABASE_URL") ?? "";
const key = serverKey() ?? "";
// New secret keys (sb_secret_...) go only in the apikey header; legacy JWT keys also as a bearer token.
const authHeaders: Record<string, string> = key.startsWith("sb_")
  ? { apikey: key }
  : { apikey: key, Authorization: `Bearer ${key}` };

async function rpc(fn: string, args: Json): Promise<Json> {
  if (!supabaseUrl || !key) throw new Error("server key or URL missing");
  const response = await fetch(`${supabaseUrl}/rest/v1/rpc/${fn}`, {
    method: "POST",
    headers: { ...authHeaders, "Content-Type": "application/json", Accept: "application/json" },
    body: JSON.stringify(args),
    signal: AbortSignal.timeout(10_000),
  });
  if (!response.ok) {
    await response.body?.cancel();
    throw new Error(`rpc ${fn} http ${response.status}`);
  }
  return (await response.json()) as Json;
}

async function signer(bucket: string, object: string, expiresIn: number): Promise<string | null> {
  const path = object.split("/").map(encodeURIComponent).join("/");
  const response = await fetch(`${supabaseUrl}/storage/v1/object/sign/${encodeURIComponent(bucket)}/${path}`, {
    method: "POST",
    headers: { ...authHeaders, "Content-Type": "application/json" },
    body: JSON.stringify({ expiresIn }),
    signal: AbortSignal.timeout(10_000),
  });
  if (!response.ok) {
    await response.body?.cancel();
    return null;
  }
  const body = await response.json();
  const signed = body?.signedURL ?? body?.signedUrl;
  if (typeof signed !== "string" || !signed.startsWith("/")) return null;
  const fileName = object.split("/").pop() ?? object;
  const separator = signed.includes("?") ? "&" : "?";
  return `${supabaseUrl}/storage/v1${signed}${separator}download=${encodeURIComponent(fileName)}`;
}

// Secrets are read on every request, so ones added in the dashboard apply at once, even to a warm instance.
function mailer() {
  const serviceId = env("EMAILJS_SERVICE_ID");
  const templateId = env("EMAILJS_TEMPLATE_ID");
  const publicKey = env("EMAILJS_PUBLIC_KEY");
  const privateKey = env("EMAILJS_PRIVATE_KEY");
  return serviceId && templateId && publicKey && privateKey
    ? createEmailJsMailer({ serviceId, templateId, publicKey, privateKey })
    : null;
}

function allowedOrigins() {
  return new Set([
    ...SITE_ORIGINS,
    ...DESKTOP_ORIGINS,
    ...(env("BETA_ALLOWED_ORIGINS") ?? "").split(",").map((origin) => origin.trim().replace(/\/+$/, "")).filter(Boolean),
  ]);
}

const log = (event: string, detail: Json) => console.error(JSON.stringify({ event, ...detail }));

Deno.serve((req) =>
  createHandler({ rpc, mailer: mailer(), signer, allowedOrigins: allowedOrigins(), program: PROGRAM, log })(req)
);
