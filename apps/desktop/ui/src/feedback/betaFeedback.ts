import { appVersion, inDesktopApp } from "../api/tauriClient";

/** The beta API of the landing site: the same Edge Function as the registration pages. */
export const BETA_API = "https://eooxtbkemotkrgvalman.supabase.co/functions/v1/beta";

export const FEEDBACK_MESSAGE_LIMIT = 4000;
const SEND_TIMEOUT_MS = 15_000;

/** An activation code is the 43 characters of base64url that the beta service issues. */
export const ACTIVATION_CODE = /^[A-Za-z0-9_-]{43}$/;

export const FEEDBACK_CATEGORIES = [
  { value: "bug", label: "Bug" },
  { value: "experience", label: "Experience" },
  { value: "feature_request", label: "Feature request" },
  { value: "other", label: "Other" },
] as const;

export type FeedbackCategory = (typeof FEEDBACK_CATEGORIES)[number]["value"];
export type FeedbackPlatform = "windows" | "macos" | "linux" | "other";

export interface FeedbackDraft {
  category: FeedbackCategory;
  message: string;
}

/** Why a draft cannot be sent, checked before any request. The limit counts characters, as the server does. */
export function draftProblem(message: string): "empty" | "too_long" | null {
  const text = message.trim();
  if (text.length === 0) return "empty";
  return [...text].length > FEEDBACK_MESSAGE_LIMIT ? "too_long" : null;
}

export function platformOf(userAgent: string): FeedbackPlatform {
  if (/Windows/i.test(userAgent)) return "windows";
  if (/Mac OS X|Macintosh/i.test(userAgent)) return "macos";
  if (/Linux/i.test(userAgent)) return "linux";
  return "other";
}

/** The version of this build. A plain browser (the dev server) has none, and no activation code either. */
export function currentVersion(): Promise<string> {
  return inDesktopApp() ? appVersion() : Promise.resolve("0.0.0-dev");
}

interface BetaReply {
  status: number;
  ok: boolean;
  body: { ok?: unknown; retry_after?: unknown; participant?: { name?: unknown } } | null;
}

/** One call to the beta API. `null` when no answer came: the network failed or the service did not answer in time. */
async function postBeta(path: string, payload: unknown, fetchFn: typeof fetch): Promise<BetaReply | null> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), SEND_TIMEOUT_MS);
  let response: Response;
  try {
    response = await fetchFn(`${BETA_API}${path}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
      signal: controller.signal,
    });
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
  const body = (await response.json().catch(() => null)) as BetaReply["body"];
  return { status: response.status, ok: response.ok && body?.ok === true, body };
}

function retryAfterSeconds(reply: BetaReply): number | null {
  return typeof reply.body?.retry_after === "number" ? reply.body.retry_after : null;
}

/** What a submission came to. Only `sent` clears the form; every other outcome keeps the message for another try. */
export type FeedbackOutcome =
  | { kind: "sent" }
  | { kind: "unauthorized" }
  | { kind: "rate_limited"; retryAfterSeconds: number | null }
  | { kind: "unreachable" }
  | { kind: "server" };

interface SubmitInput {
  token: string;
  draft: FeedbackDraft;
  appVersion: string;
  platform: FeedbackPlatform;
}

export async function submitFeedback(input: SubmitInput, fetchFn: typeof fetch = fetch): Promise<FeedbackOutcome> {
  const reply = await postBeta(
    "/feedback",
    {
      token: input.token,
      category: input.draft.category,
      message: input.draft.message.trim(),
      app_version: input.appVersion,
      platform: input.platform,
    },
    fetchFn,
  );
  if (reply === null) return { kind: "unreachable" };
  if (reply.ok) return { kind: "sent" };
  if (reply.status === 401) return { kind: "unauthorized" };
  if (reply.status === 429) return { kind: "rate_limited", retryAfterSeconds: retryAfterSeconds(reply) };
  return { kind: "server" };
}

/** What checking an activation code came to. Only `ok` keeps the code. */
export type ActivationOutcome =
  | { kind: "ok" }
  | { kind: "invalid" }
  | { kind: "rate_limited"; retryAfterSeconds: number | null }
  | { kind: "unreachable" }
  | { kind: "server" };

/**
 * Asks the beta service whether `code` is the access of a verified place: the same check the beta page makes. A code that
 * is not valid, or has expired, is `invalid`; nothing is kept here.
 */
export async function checkActivationCode(code: string, fetchFn: typeof fetch = fetch): Promise<ActivationOutcome> {
  const reply = await postBeta("/access", { token: code }, fetchFn);
  if (reply === null) return { kind: "unreachable" };
  if (reply.ok) return { kind: "ok" };
  if (reply.status === 401) return { kind: "invalid" };
  if (reply.status === 429) return { kind: "rate_limited", retryAfterSeconds: retryAfterSeconds(reply) };
  return { kind: "server" };
}

/** The name the beta service has for the participant of `token`; null when it cannot say (offline, or the access ended). */
export async function participantName(token: string, fetchFn: typeof fetch = fetch): Promise<string | null> {
  const reply = await postBeta("/access", { token }, fetchFn);
  const name = reply?.ok ? reply.body?.participant?.name : undefined;
  return typeof name === "string" && name.trim() !== "" ? name.trim() : null;
}
