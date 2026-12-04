// HTTP layer of the "beta" Edge Function (Cortex landing page beta registration).
// Every rule about places, codes, attempts and eligibility lives in the database functions (public.beta_*);
// this layer validates the request shape, applies origin rules, sends the code email, and answers with an
// explicit allow-list of fields so codes, hashes and storage details never reach the browser.
// Side effects come in through Deps, so the same code runs under Deno and under `node --test`.

import type { Mailer } from "./email.ts";

export type Json = Record<string, unknown>;
/** Calls public.<fn> with named arguments; throws on transport or HTTP errors. */
export type Rpc = (fn: string, args: Json) => Promise<Json>;
/** Returns a short-lived signed download URL, or null when the object cannot be signed. */
export type Signer = (bucket: string, object: string, expiresIn: number) => Promise<string | null>;

export interface Deps {
  rpc: Rpc;
  mailer: Mailer | null;
  signer: Signer;
  allowedOrigins: ReadonlySet<string>;
  program: string;
  /** Waits before answering requests that sent nothing, so they take as long as ones that sent an email. */
  pause?: (ms: number) => Promise<void>;
  random?: () => number;
  now?: () => number;
  /** Receives only event names and non-personal details (action, function, HTTP status). */
  log?: (event: string, detail: Json) => void;
}

const MAX_BODY_BYTES = 4096;
/** A 4,000-character message with its JSON escapes and the other fields; the message itself is checked below. */
const MAX_FEEDBACK_BODY_BYTES = 32_768;
const FEEDBACK_MESSAGE_CHARS = 4000;
const FEEDBACK_CATEGORIES = ["bug", "experience", "feature_request", "other"];
const FEEDBACK_PLATFORMS = ["windows", "macos", "linux", "other"];
const APP_VERSION = /^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$/;
const DOWNLOAD_TTL_SECONDS = 120;
/** Installers of the other apps in the beta bucket, by app name; each app has one fixed file. */
const APP_INSTALLERS: Record<string, string> = { mycortex: "mycortex_0.1.0_x64-setup.exe" };
/** file_size_limit of the private bucket beta-installers. */
const MAX_INSTALLER_BYTES = 209_715_200;

/**
 * The origins of the desktop app's WebView, which send feedback directly. Windows (WebView2) serves the app as
 * http://tauri.localhost, macOS and Linux as tauri://localhost. Exact origins only: nothing is allowed by pattern.
 */
export const DESKTOP_ORIGINS: readonly string[] = ["http://tauri.localhost", "tauri://localhost"];

const ERROR_STATUS: Record<string, number> = {
  invalid_request: 400,
  invalid_name: 400,
  invalid_email: 400,
  invalid_code: 400,
  code_expired: 400,
  unauthorized: 401,
  origin_not_allowed: 403,
  not_found: 404,
  method_not_allowed: 405,
  full: 409,
  expired: 410,
  payload_too_large: 413,
  unsupported_media_type: 415,
  rate_limited: 429,
  cooldown: 429,
  too_many_attempts: 429,
  server_error: 500,
  email_delivery_failed: 502,
  email_not_configured: 503,
  installer_not_available: 503,
};

const ACTIONS: Record<string, "GET" | "POST"> = {
  status: "GET",
  register: "POST",
  resend: "POST",
  restore: "POST",
  verify: "POST",
  access: "POST",
  download: "POST",
  app_download: "POST",
  feedback: "POST",
};

const pick = (source: Json, keys: readonly string[]): Json => {
  const out: Json = {};
  for (const key of keys) if (key in source) out[key] = source[key];
  return out;
};

/**
 * The public description of the published installer, picked through an explicit allow-list: exactly version,
 * file_name, size_bytes, sha256 and published_at, each of the expected form. Anything else (other keys, other types,
 * a partial object) gives null, so the browser never sees a half-described installer or a field it was not meant to.
 */
export function installerInfo(value: unknown): Json | null {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return null;
  const { version, file_name, size_bytes, sha256, published_at } = value as Json;
  if (typeof version !== "string" || !/^[0-9]+\.[0-9]+\.[0-9]+$/.test(version)) return null;
  if (typeof file_name !== "string" || file_name.length > 200 || !/^[A-Za-z0-9._-]+\.exe$/.test(file_name)) return null;
  if (typeof size_bytes !== "number" || !Number.isSafeInteger(size_bytes)) return null;
  if (size_bytes < 1 || size_bytes > MAX_INSTALLER_BYTES) return null;
  if (typeof sha256 !== "string" || !/^[0-9a-f]{64}$/.test(sha256)) return null;
  if (typeof published_at !== "string" || !Number.isFinite(Date.parse(published_at))) return null;
  return { version, file_name, size_bytes, sha256, published_at };
}

/**
 * Rate-limit key for a client address: IPv4 as is, IPv6 reduced to its /64 (one subscriber usually owns a whole /64,
 * so per-address limits would otherwise be trivially sidestepped).
 */
export function rateLimitKey(ip: string): string {
  const address = ip.split("%")[0].trim();
  if (!address.includes(":")) return address;
  const mapped = /^::ffff:(\d{1,3}(?:\.\d{1,3}){3})$/i.exec(address);
  if (mapped) return mapped[1];
  const halves = address.toLowerCase().split("::");
  if (halves.length > 2) return address;
  const head = halves[0] ? halves[0].split(":") : [];
  const tail = halves.length === 2 && halves[1] ? halves[1].split(":") : [];
  const groups = halves.length === 2 ? [...head, ...Array(Math.max(0, 8 - head.length - tail.length)).fill("0"), ...tail] : head;
  if (groups.length !== 8 || groups.some((g) => !/^[0-9a-f]{1,4}$/.test(g))) return address;
  return `${groups.slice(0, 4).map((g) => parseInt(g, 16).toString(16)).join(":")}::/64`;
}

/** The client address as seen by the platform proxy; only used (as an HMAC) for rate limiting. */
export function clientIp(req: Request): string {
  const cf = req.headers.get("cf-connecting-ip")?.trim();
  if (cf) return cf.slice(0, 64);
  const real = req.headers.get("x-real-ip")?.trim();
  if (real) return real.slice(0, 64);
  const forwarded = req.headers.get("x-forwarded-for")?.split(",")[0]?.trim();
  if (forwarded) return forwarded.slice(0, 64);
  return "unknown";
}

function actionOf(url: string): string | null {
  const parts = new URL(url).pathname.split("/").filter(Boolean);
  const at = parts.lastIndexOf("beta");
  if (at === -1) return parts.length === 1 ? parts[0] : null;
  return parts.length === at + 2 ? parts[at + 1] : null;
}

type Body = { ok: true; value: Json } | { ok: false; error: string };

async function readJson(req: Request, limit: number): Promise<Body> {
  const type = req.headers.get("content-type") ?? "";
  if (!/^application\/json\b/i.test(type)) return { ok: false, error: "unsupported_media_type" };
  const declared = Number(req.headers.get("content-length") ?? "0");
  if (declared > limit) return { ok: false, error: "payload_too_large" };
  const text = await req.text();
  if (new TextEncoder().encode(text).length > limit) return { ok: false, error: "payload_too_large" };
  try {
    const value: unknown = JSON.parse(text);
    if (value === null || typeof value !== "object" || Array.isArray(value)) {
      return { ok: false, error: "invalid_request" };
    }
    return { ok: true, value: value as Json };
  } catch {
    return { ok: false, error: "invalid_request" };
  }
}

const field = (body: Json, key: string, max: number): string | null => {
  const value = body[key];
  return typeof value === "string" && value.length <= max ? value : null;
};

export function createHandler(deps: Deps): (req: Request) => Promise<Response> {
  const log = deps.log ?? (() => {});
  const pause = deps.pause ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  const random = deps.random ?? Math.random;
  const now = deps.now ?? Date.now;

  const respond = (status: number, body: Json, origin: string | null, extra: Record<string, string> = {}) => {
    const headers: Record<string, string> = {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
      "X-Content-Type-Options": "nosniff",
      ...extra,
    };
    if (origin) {
      headers["Access-Control-Allow-Origin"] = origin;
      headers["Vary"] = "Origin";
    }
    return new Response(status === 204 ? null : JSON.stringify(body), { status, headers });
  };

  const failure = (error: string, origin: string | null, details: Json = {}) => {
    const body: Json = { ok: false, error, ...pick(details, ["retry_after", "attempts_left", "released"]) };
    const extra: Record<string, string> = {};
    if (typeof body.retry_after === "number") extra["Retry-After"] = String(body.retry_after);
    return respond(ERROR_STATUS[error] ?? 500, body, origin, extra);
  };

  /** Maps a database error answer; codes this layer does not expect become a logged server_error. */
  const fromRpcError = (action: string, result: Json, origin: string | null) => {
    const error = typeof result.error === "string" ? result.error : "";
    if (error in ERROR_STATUS && error !== "server_error") return failure(error, origin, result);
    log("beta_unexpected_answer", { action, error: error || "missing" });
    return failure("server_error", origin);
  };

  const recordDelivery = async (codeId: string, delivered: boolean): Promise<Json | null> => {
    try {
      return await deps.rpc("beta_record_delivery", { p_code_id: codeId, p_delivered: delivered });
    } catch (e) {
      log("beta_record_delivery_failed", { delivered, reason: e instanceof Error ? e.message : "unknown" });
      return null;
    }
  };

  /** Emails the code when the database issued one, then answers with the public part of the result. */
  const deliver = async (action: string, result: Json, origin: string | null) => {
    if (result.ok !== true) return fromRpcError(action, result, origin);
    const code = result.code;
    const codeId = result.code_id;
    if (typeof code === "string" && typeof codeId === "string") {
      const purpose = result.purpose === "restore" ? "restore" : "register";
      // The registered address, which may differ from the alias typed now (same mailbox by canonical form), and
      // the name stored with it (a member is greeted by their own name, not one typed in this request).
      const to = typeof result.send_to === "string" ? result.send_to : String(result.email);
      const name = typeof result.send_name === "string" ? result.send_name : "";
      const sent = await deps.mailer!({ to, name, code });
      if (!sent.ok) {
        const recorded = await recordDelivery(codeId, false);
        log("beta_email_failed", {
          action, purpose, cause: sent.cause, provider_status: sent.status, provider_error: sent.error,
        });
        // A sender-side refusal is our configuration, not the visitor's address: say email is unavailable.
        const error = sent.cause === "sender" ? "email_not_configured" : "email_delivery_failed";
        return failure(error, origin, { released: recorded?.released === true });
      }
      await recordDelivery(codeId, true);
    } else {
      await pause(250 + Math.floor(random() * 350));
    }
    return respond(200, {
      ok: true,
      state: "code_sent",
      email: result.email,
      code_expires_at: result.code_expires_at ?? null,
      resend_at: result.resend_at ?? null,
      hold_expires_at: result.hold_expires_at ?? null,
      // Lets the page correct its countdowns for a client clock that is off.
      server_time: new Date(now()).toISOString(),
    }, origin);
  };

  return async function handle(req: Request): Promise<Response> {
    const requestOrigin = req.headers.get("origin");
    const origin = requestOrigin && deps.allowedOrigins.has(requestOrigin) ? requestOrigin : null;
    if (requestOrigin && !origin) return failure("origin_not_allowed", null);

    if (req.method === "OPTIONS") {
      return respond(204, {}, origin, {
        "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
        "Access-Control-Allow-Headers": "content-type",
        "Access-Control-Max-Age": "600",
      });
    }

    const action = actionOf(req.url);
    if (!action || !(action in ACTIONS)) return failure("not_found", origin);
    if (req.method !== ACTIONS[action]) return failure("method_not_allowed", origin, {});

    const program = deps.program;
    const ip = rateLimitKey(clientIp(req));
    try {
      if (action === "status") {
        const result = await deps.rpc("beta_status", { p_program: program });
        if (result.ok !== true) return fromRpcError(action, result, origin);
        return respond(200, pick(result, ["ok", "capacity", "occupied", "held", "available"]), origin);
      }

      const body = await readJson(req, action === "feedback" ? MAX_FEEDBACK_BODY_BYTES : MAX_BODY_BYTES);
      if (!body.ok) return failure(body.error, origin);
      const input = body.value;

      switch (action) {
        case "feedback": {
          const token = field(input, "token", 128);
          const category = field(input, "category", 32);
          // Up to 4,000 code points is 8,000 UTF-16 units; the exact count is checked after the trim.
          const message = field(input, "message", 2 * FEEDBACK_MESSAGE_CHARS);
          const appVersion = field(input, "app_version", 64);
          const platform = field(input, "platform", 16);
          if (token === null || category === null || message === null || appVersion === null || platform === null) {
            return failure("invalid_request", origin);
          }
          const text = message.trim();
          if (
            text.length === 0 || [...text].length > FEEDBACK_MESSAGE_CHARS ||
            !FEEDBACK_CATEGORIES.includes(category) || !FEEDBACK_PLATFORMS.includes(platform) ||
            !APP_VERSION.test(appVersion)
          ) {
            return failure("invalid_request", origin);
          }
          const result = await deps.rpc("beta_submit_feedback", {
            p_program: program,
            p_token: token,
            p_category: category,
            p_message: text,
            p_app_version: appVersion,
            p_platform: platform,
            p_ip: ip,
          });
          if (result.ok !== true) return fromRpcError(action, result, origin);
          // The participant and the stored row are not part of the answer.
          return respond(200, { ok: true }, origin);
        }
        case "register": {
          const name = field(input, "name", 200);
          const email = field(input, "email", 320);
          if (name === null || email === null) return failure("invalid_request", origin);
          // Without a mailer nothing is reserved: the database is not called at all.
          if (!deps.mailer) return failure("email_not_configured", origin);
          const result = await deps.rpc("beta_register", { p_program: program, p_name: name, p_email: email, p_ip: ip });
          return deliver(action, result, origin);
        }
        case "resend":
        case "restore": {
          const email = field(input, "email", 320);
          if (email === null) return failure("invalid_request", origin);
          if (!deps.mailer) return failure("email_not_configured", origin);
          const result = await deps.rpc(`beta_${action}`, { p_program: program, p_email: email, p_ip: ip });
          return deliver(action, result, origin);
        }
        case "verify": {
          const email = field(input, "email", 320);
          const code = field(input, "code", 16);
          if (email === null || code === null) return failure("invalid_request", origin);
          const result = await deps.rpc("beta_verify", {
            p_program: program, p_email: email, p_code: code.trim(), p_ip: ip,
          });
          if (result.ok !== true) return fromRpcError(action, result, origin);
          return respond(200, pick(result, [
            "ok", "state", "already_registered", "access_token", "access_expires_at", "capacity", "participant",
            "installer_available",
          ]), origin);
        }
        case "app_download": {
          const token = field(input, "token", 128);
          const app = field(input, "app", 64);
          const object = app !== null && Object.hasOwn(APP_INSTALLERS, app) ? APP_INSTALLERS[app] : null;
          if (token === null || object === null) return failure("invalid_request", origin);
          const result = await deps.rpc("beta_access", { p_program: program, p_token: token, p_ip: ip });
          if (result.ok !== true) return fromRpcError(action, result, origin);
          const url = await deps.signer("beta-installers", object, DOWNLOAD_TTL_SECONDS);
          if (!url) {
            log("beta_sign_failed", { action });
            return failure("installer_not_available", origin);
          }
          return respond(200, { ok: true, url, expires_in: DOWNLOAD_TTL_SECONDS, file_name: object }, origin);
        }
        case "access":
        case "download": {
          const token = field(input, "token", 128);
          if (token === null) return failure("invalid_request", origin);
          const result = await deps.rpc("beta_access", { p_program: program, p_token: token, p_ip: ip });
          if (result.ok !== true) return fromRpcError(action, result, origin);
          // Only an installer published with its metadata is offered; installer_bucket and installer_object are
          // used here to sign and never forwarded.
          const installer = installerInfo(result.installer);
          const available = result.installer_available === true && installer !== null;
          if (result.installer_available === true && installer === null) log("beta_installer_metadata_missing", { action });
          if (action === "access") {
            return respond(200, {
              ...pick(result, ["ok", "capacity", "access_expires_at", "participant"]),
              installer_available: available,
              installer,
            }, origin);
          }
          const bucket = result.installer_bucket;
          const object = result.installer_object;
          if (!available || typeof bucket !== "string" || typeof object !== "string") {
            return failure("installer_not_available", origin);
          }
          const url = await deps.signer(bucket, object, DOWNLOAD_TTL_SECONDS);
          if (!url) {
            log("beta_sign_failed", { action });
            return failure("installer_not_available", origin);
          }
          return respond(200, { ok: true, url, expires_in: DOWNLOAD_TTL_SECONDS, installer }, origin);
        }
      }
      return failure("not_found", origin);
    } catch (e) {
      log("beta_error", { action, reason: e instanceof Error ? e.message : "unknown" });
      return failure("server_error", origin);
    }
  };
}
