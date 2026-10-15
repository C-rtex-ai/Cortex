// Unit tests for the beta Edge Function's HTTP layer and email. Run from the repository root:
//   node --test apps/landing/supabase/functions/beta/handler.test.ts
// (Node 23.6+ strips the TypeScript types natively.) The database rules are tested in supabase/tests/.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { buildCodeEmail, createResendMailer } from "./email.ts";
import type { MailResult, OutgoingEmail } from "./email.ts";
import { clientIp, createHandler, rateLimitKey } from "./handler.ts";
import type { Deps, Json } from "./handler.ts";

const BASE = "https://example.supabase.co/functions/v1/beta";
const ORIGIN = "http://localhost:5173";
const CODE_ID = "11111111-2222-3333-4444-555555555555";

type Call = { fn: string; args: Json };

function setup(answers: Record<string, Json | Error> = {}, overrides: Partial<Deps> = {}) {
  const calls: Call[] = [];
  const emails: OutgoingEmail[] = [];
  const logs: { event: string; detail: Json }[] = [];
  const pauses: number[] = [];
  const signed: string[] = [];
  let mailResult: MailResult = { ok: true };
  const deps: Deps = {
    rpc: async (fn, args) => {
      calls.push({ fn, args });
      const answer = answers[fn] ?? { ok: true };
      if (answer instanceof Error) throw answer;
      return answer;
    },
    mailer: async (email) => {
      emails.push(email);
      return mailResult;
    },
    signer: async (bucket, object, ttl) => {
      signed.push(`${bucket}/${object}/${ttl}`);
      return `https://example.supabase.co/storage/v1/object/sign/${bucket}/${object}?token=t`;
    },
    allowedOrigins: new Set([ORIGIN]),
    program: "cortex-beta",
    pause: async (ms) => {
      pauses.push(ms);
    },
    random: () => 0,
    now: () => Date.parse("2026-10-14T22:00:00Z"),
    log: (event, detail) => logs.push({ event, detail }),
    ...overrides,
  };
  return {
    handle: createHandler(deps),
    calls,
    emails,
    logs,
    pauses,
    signed,
    failMail: (
      status: number | null = 422,
      error = "validation_error: Invalid `to` field",
      cause: "sender" | "message" = "message",
    ) => {
      mailResult = { ok: false, status, error, cause };
    },
  };
}

function post(action: string, body: unknown, headers: Record<string, string> = {}) {
  return new Request(`${BASE}/${action}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Origin: ORIGIN, ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
}

const read = async (res: Response) => ({ status: res.status, body: (await res.json()) as Json, headers: res.headers });

const issued: Json = {
  ok: true,
  state: "code_sent",
  email: "ana@example.com",
  purpose: "register",
  code: "042117",
  code_id: CODE_ID,
  code_expires_at: "2026-10-14T22:10:00Z",
  hold_expires_at: "2026-10-14T22:10:00Z",
  resend_at: "2026-10-14T22:01:00Z",
};

describe("status", () => {
  it("answers only the public counters", async () => {
    const t = setup({ beta_status: { ok: true, capacity: 15, occupied: 3, held: 2, available: 10, secret: "x" } });
    const res = await read(await t.handle(new Request(`${BASE}/status`, { headers: { Origin: ORIGIN } })));
    assert.equal(res.status, 200);
    assert.deepEqual(res.body, { ok: true, capacity: 15, occupied: 3, held: 2, available: 10 });
    assert.deepEqual(t.calls, [{ fn: "beta_status", args: { p_program: "cortex-beta" } }]);
    assert.equal(res.headers.get("access-control-allow-origin"), ORIGIN);
    assert.equal(res.headers.get("cache-control"), "no-store");
  });

  it("rejects the wrong method and unknown routes", async () => {
    const t = setup();
    assert.equal((await t.handle(post("status", {}))).status, 405);
    assert.equal((await t.handle(new Request(`${BASE}/register`))).status, 405);
    assert.equal((await t.handle(new Request(`${BASE}/admin`))).status, 404);
    assert.equal((await t.handle(new Request(`${BASE}/status/extra`))).status, 404);
    assert.equal(t.calls.length, 0);
  });
});

describe("origin and request shape", () => {
  it("answers the preflight of an allowed origin", async () => {
    const t = setup();
    const res = await t.handle(new Request(`${BASE}/register`, { method: "OPTIONS", headers: { Origin: ORIGIN } }));
    assert.equal(res.status, 204);
    assert.equal(res.headers.get("access-control-allow-origin"), ORIGIN);
    assert.match(res.headers.get("access-control-allow-headers") ?? "", /content-type/);
  });

  it("refuses other origins before touching the database", async () => {
    const t = setup();
    const res = await read(await t.handle(post("register", { name: "A", email: "a@b.co" }, { Origin: "https://evil.example" })));
    assert.equal(res.status, 403);
    assert.equal(res.body.error, "origin_not_allowed");
    assert.equal(res.headers.get("access-control-allow-origin"), null);
    assert.equal(t.calls.length, 0);
  });

  it("allows calls without an Origin header (non-browser clients), without CORS headers", async () => {
    const t = setup({ beta_status: { ok: true, capacity: 15, occupied: 0, held: 0, available: 15 } });
    const res = await t.handle(new Request(`${BASE}/status`));
    assert.equal(res.status, 200);
    assert.equal(res.headers.get("access-control-allow-origin"), null);
  });

  it("requires JSON, a small body and an object", async () => {
    const t = setup();
    const form = await read(await t.handle(post("register", "name=a", { "Content-Type": "text/plain" })));
    assert.equal(form.status, 415);
    const big = await read(await t.handle(post("register", { name: "a".repeat(5000), email: "a@b.co" })));
    assert.equal(big.status, 413);
    const arr = await read(await t.handle(post("register", "[1,2]")));
    assert.equal(arr.status, 400);
    const broken = await read(await t.handle(post("register", "{")));
    assert.equal(broken.body.error, "invalid_request");
    const typed = await read(await t.handle(post("register", { name: 5, email: "a@b.co" })));
    assert.equal(typed.body.error, "invalid_request");
    assert.equal(t.calls.length, 0);
  });
});

describe("register", () => {
  it("does not reserve anything when email is not configured", async () => {
    const t = setup({}, { mailer: null });
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res.status, 503);
    assert.equal(res.body.error, "email_not_configured");
    assert.equal(t.calls.length, 0);
  });

  it("emails the code and never returns it", async () => {
    const t = setup({ beta_register: issued });
    const res = await read(await t.handle(post("register", { name: "Ana", email: "Ana@Example.com" }, { "cf-connecting-ip": "203.0.113.9" })));
    assert.equal(res.status, 200);
    assert.deepEqual(res.body, {
      ok: true,
      state: "code_sent",
      email: "ana@example.com",
      code_expires_at: "2026-10-14T22:10:00Z",
      resend_at: "2026-10-14T22:01:00Z",
      hold_expires_at: "2026-10-14T22:10:00Z",
      server_time: "2026-10-14T22:00:00.000Z",
    });
    assert.deepEqual(t.calls[0], {
      fn: "beta_register",
      args: { p_program: "cortex-beta", p_name: "Ana", p_email: "Ana@Example.com", p_ip: "203.0.113.9" },
    });
    assert.equal(t.emails.length, 1);
    const email = t.emails[0];
    assert.equal(email.to, "ana@example.com");
    assert.equal(email.idempotencyKey, CODE_ID);
    assert.match(email.subject, /042117/);
    assert.match(email.text, /042117/);
    assert.match(email.text, /expires in 10 minutes/);
    assert.match(email.text, /registration form/);
    assert.deepEqual(t.calls[1], { fn: "beta_record_delivery", args: { p_code_id: CODE_ID, p_delivered: true } });
    assert.equal(t.pauses.length, 0);
  });

  it("reports a failed email and whether the database released the place", async () => {
    const t = setup({ beta_register: issued, beta_record_delivery: { ok: true, released: true } });
    t.failMail();
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res.status, 502);
    assert.deepEqual(res.body, { ok: false, error: "email_delivery_failed", released: true });
    assert.deepEqual(t.calls[1], { fn: "beta_record_delivery", args: { p_code_id: CODE_ID, p_delivered: false } });
    assert.ok(t.logs.every((l) => !JSON.stringify(l).includes("ana@") && !JSON.stringify(l).includes("042117")));
    // The provider's reason reaches the server log (so the failure can be diagnosed), never the browser.
    assert.deepEqual(t.logs.find((l) => l.event === "beta_email_failed")?.detail, {
      action: "register",
      purpose: "register",
      cause: "message",
      provider_status: 422,
      provider_error: "validation_error: Invalid `to` field",
    });

    const kept = setup({ beta_resend: issued, beta_record_delivery: { ok: true, released: false } });
    kept.failMail();
    const res2 = await read(await kept.handle(post("resend", { email: "ana@example.com" })));
    assert.deepEqual(res2.body, { ok: false, error: "email_delivery_failed", released: false });

    const unknown = setup({ beta_register: issued, beta_record_delivery: new Error("rpc down") });
    unknown.failMail();
    const res3 = await read(await unknown.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.deepEqual(res3.body, { ok: false, error: "email_delivery_failed", released: false });
  });

  it("a sender-side refusal (unverified domain) is reported as email unavailable, not as a bad address", async () => {
    const t = setup({ beta_register: issued, beta_record_delivery: { ok: true, released: true } });
    t.failMail(403, "validation_error: The cortex-ai.example domain is not verified", "sender");
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res.status, 503);
    assert.deepEqual(res.body, { ok: false, error: "email_not_configured", released: true });
    assert.deepEqual(t.calls[1], { fn: "beta_record_delivery", args: { p_code_id: CODE_ID, p_delivered: false } });
    assert.equal(t.logs.find((l) => l.event === "beta_email_failed")?.detail.cause, "sender");
    assert.ok(!JSON.stringify(res.body).includes("domain"));
  });

  it("sends the code to the address that registered, not the alias typed now", async () => {
    const t = setup({ beta_register: { ...issued, email: "ana+x@example.com", send_to: "ana@example.com" } });
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana+x@example.com" })));
    assert.equal(res.status, 200);
    assert.equal(t.emails[0].to, "ana@example.com");
    assert.equal(res.body.email, "ana+x@example.com");
    assert.equal(res.body.send_to, undefined);
  });

  it("does not email again for an answer without a new code, and takes as long as a send", async () => {
    const t = setup({ beta_register: { ...issued, code: undefined, code_id: undefined } });
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res.status, 200);
    assert.equal(t.emails.length, 0);
    assert.deepEqual(t.pauses, [250]);
    assert.equal(t.calls.length, 1);
  });

  it("maps database refusals to HTTP", async () => {
    const cases: [Json, number, Json][] = [
      [{ ok: false, error: "full" }, 409, { ok: false, error: "full" }],
      [{ ok: false, error: "invalid_email" }, 400, { ok: false, error: "invalid_email" }],
      [{ ok: false, error: "cooldown", retry_after: 42 }, 429, { ok: false, error: "cooldown", retry_after: 42 }],
      [{ ok: false, error: "rate_limited", retry_after: 900 }, 429, { ok: false, error: "rate_limited", retry_after: 900 }],
    ];
    for (const [answer, status, body] of cases) {
      const t = setup({ beta_register: answer });
      const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
      assert.equal(res.status, status);
      assert.deepEqual(res.body, body);
      if (answer.retry_after) assert.equal(res.headers.get("retry-after"), String(answer.retry_after));
      assert.equal(t.emails.length, 0);
    }
  });

  it("turns unexpected answers and failures into a logged server_error", async () => {
    const t = setup({ beta_register: { ok: false, error: "unknown_program" } });
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res.status, 500);
    assert.deepEqual(res.body, { ok: false, error: "server_error" });
    const down = setup({ beta_register: new Error("rpc beta_register http 503") });
    const res2 = await read(await down.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res2.status, 500);
    assert.equal(down.logs[0].event, "beta_error");
    assert.ok(!JSON.stringify(down.logs).includes("ana@example.com"));
  });
});

describe("resend and restore", () => {
  it("resend emails a new code", async () => {
    const t = setup({ beta_resend: issued });
    const res = await read(await t.handle(post("resend", { email: "ana@example.com" })));
    assert.equal(res.status, 200);
    assert.equal(t.calls[0].fn, "beta_resend");
    assert.equal(t.emails.length, 1);
  });

  it("restore answers alike whether or not a code was issued", async () => {
    const member = setup({ beta_restore: { ...issued, purpose: "restore", hold_expires_at: null } });
    const stranger = setup({
      beta_restore: { ok: true, state: "code_sent", email: "x@example.com", purpose: "restore", code_expires_at: "2026-10-14T22:10:00Z", hold_expires_at: null, resend_at: "2026-10-14T22:01:00Z" },
    });
    const a = await read(await member.handle(post("restore", { email: "ana@example.com" })));
    const b = await read(await stranger.handle(post("restore", { email: "x@example.com" })));
    assert.equal(a.status, b.status);
    assert.deepEqual(Object.keys(a.body).sort(), Object.keys(b.body).sort());
    assert.match(member.emails[0].text, /sign-in code/);
    assert.equal(stranger.emails.length, 0);
    assert.equal(stranger.pauses.length, 1);
  });

  it("maps an expired pending registration to 410", async () => {
    const t = setup({ beta_resend: { ok: false, error: "expired" } });
    const res = await read(await t.handle(post("resend", { email: "ana@example.com" })));
    assert.equal(res.status, 410);
  });
});

describe("verify", () => {
  const verified: Json = {
    ok: true,
    state: "verified",
    already_registered: false,
    access_token: "t".repeat(43),
    access_expires_at: "2026-11-13T22:00:00Z",
    capacity: 15,
    participant: { name: "Ana", email: "ana@example.com", slot_no: 4, verified_at: "2026-10-14T22:00:00Z" },
    installer_available: false,
  };

  it("returns the access token and participant", async () => {
    const t = setup({ beta_verify: { ...verified, internal: 1 } });
    const res = await read(await t.handle(post("verify", { email: "ana@example.com", code: " 042117 " })));
    assert.equal(res.status, 200);
    assert.deepEqual(res.body, verified);
    assert.equal(t.calls[0].args.p_code, "042117");
  });

  it("maps code errors", async () => {
    const cases: [Json, number][] = [
      [{ ok: false, error: "invalid_code", attempts_left: 3 }, 400],
      [{ ok: false, error: "code_expired" }, 400],
      [{ ok: false, error: "expired" }, 410],
      [{ ok: false, error: "too_many_attempts" }, 429],
    ];
    for (const [answer, status] of cases) {
      const t = setup({ beta_verify: answer });
      const res = await read(await t.handle(post("verify", { email: "ana@example.com", code: "000000" })));
      assert.equal(res.status, status);
      assert.deepEqual(res.body, answer);
    }
  });
});

describe("installer access", () => {
  const eligible: Json = {
    ok: true,
    capacity: 15,
    access_expires_at: "2026-11-13T22:00:00Z",
    participant: { name: "Ana", email: "ana@example.com", slot_no: 4, verified_at: "2026-10-14T22:00:00Z" },
    installer_available: true,
    installer_bucket: "beta-installers",
    installer_object: "Cortex_0.1.0_x64-setup.exe",
  };

  it("access never exposes storage details", async () => {
    const t = setup({ beta_access: eligible });
    const res = await read(await t.handle(post("access", { token: "t".repeat(43) })));
    assert.equal(res.status, 200);
    assert.equal(res.body.installer_bucket, undefined);
    assert.equal(res.body.installer_object, undefined);
    assert.equal(res.body.installer_available, true);
  });

  it("download signs a short-lived URL only for an eligible token", async () => {
    const t = setup({ beta_access: eligible });
    const res = await read(await t.handle(post("download", { token: "t".repeat(43) })));
    assert.equal(res.status, 200);
    assert.equal(res.body.expires_in, 120);
    assert.match(String(res.body.url), /^https:\/\//);
    assert.deepEqual(t.signed, ["beta-installers/Cortex_0.1.0_x64-setup.exe/120"]);
  });

  it("an unverified, expired or forged token gets nothing", async () => {
    const t = setup({ beta_access: { ok: false, error: "unauthorized" } });
    const res = await read(await t.handle(post("download", { token: "forged" })));
    assert.equal(res.status, 401);
    assert.deepEqual(res.body, { ok: false, error: "unauthorized" });
    assert.equal(t.signed.length, 0);
    const missing = await read(await t.handle(post("download", {})));
    assert.equal(missing.status, 400);
  });

  it("reports a missing installer instead of inventing a link", async () => {
    const none = setup({ beta_access: { ...eligible, installer_available: false, installer_object: null } });
    const res = await read(await none.handle(post("download", { token: "t".repeat(43) })));
    assert.equal(res.status, 503);
    assert.equal(res.body.error, "installer_not_available");
    assert.equal(none.signed.length, 0);
    const unsigned = setup({ beta_access: eligible }, { signer: async () => null });
    const res2 = await read(await unsigned.handle(post("download", { token: "t".repeat(43) })));
    assert.equal(res2.status, 503);
  });
});

describe("client address", () => {
  it("prefers the proxy's connecting-ip header", () => {
    const req = (headers: Record<string, string>) => new Request(BASE, { headers });
    assert.equal(clientIp(req({ "cf-connecting-ip": "203.0.113.1", "x-forwarded-for": "1.1.1.1" })), "203.0.113.1");
    assert.equal(clientIp(req({ "x-forwarded-for": "198.51.100.7, 10.0.0.1" })), "198.51.100.7");
    assert.equal(clientIp(req({})), "unknown");
  });

  it("groups IPv6 clients by /64 and leaves IPv4 alone", () => {
    assert.equal(rateLimitKey("203.0.113.9"), "203.0.113.9");
    assert.equal(rateLimitKey("2001:db8:1:2:aaaa:bbbb:cccc:dddd"), "2001:db8:1:2::/64");
    assert.equal(rateLimitKey("2001:0db8:0001:0002::1"), "2001:db8:1:2::/64");
    assert.equal(rateLimitKey("2001:db8::1"), "2001:db8:0:0::/64");
    assert.equal(rateLimitKey("fe80::1%eth0"), "fe80:0:0:0::/64");
    assert.equal(rateLimitKey("::ffff:198.51.100.4"), "198.51.100.4");
    assert.equal(rateLimitKey("not:an::ip::x"), "not:an::ip::x");
  });

  it("passes the /64 to the database as the client key", async () => {
    const t = setup({ beta_verify: { ok: false, error: "invalid_code" } });
    await t.handle(post("verify", { email: "a@b.co", code: "000000" }, { "cf-connecting-ip": "2001:db8:1:2:3:4:5:6" }));
    assert.equal(t.calls[0].args.p_ip, "2001:db8:1:2::/64");
  });
});

describe("email", () => {
  it("explains the code, its expiry and why it was sent, without any user text", () => {
    const mail = buildCodeEmail({
      code: "042117",
      purpose: "register",
      expiresAt: "2026-10-14T22:10:00Z",
      now: Date.parse("2026-10-14T22:00:00Z"),
    });
    assert.equal(mail.subject, "042117 is your Cortex beta code");
    assert.match(mail.text, /expires in 10 minutes \(at 22:10 UTC\) and works only once/);
    assert.match(mail.text, /registration form/);
    assert.match(mail.text, /ignore this email/);
    assert.match(mail.html, /042117/);
    assert.doesNotMatch(mail.html, /<script/i);
  });

  it("the Resend sender reports acceptance and never throws", async () => {
    const seen: { url: string; init: RequestInit }[] = [];
    const ok = createResendMailer({
      apiKey: "re_test",
      from: "Cortex <beta@example.com>",
      fetch: async (url, init) => {
        seen.push({ url: String(url), init: init ?? {} });
        return new Response("{}", { status: 200 });
      },
    });
    const message = { to: "ana@example.com", subject: "s", text: "t", html: "h", idempotencyKey: CODE_ID };
    assert.deepEqual(await ok(message), { ok: true });
    assert.equal(seen[0].url, "https://api.resend.com/emails");
    const headers = seen[0].init.headers as Record<string, string>;
    assert.equal(headers.Authorization, "Bearer re_test");
    assert.equal(headers["Idempotency-Key"], CODE_ID);
    assert.deepEqual(JSON.parse(String(seen[0].init.body)).to, ["ana@example.com"]);

    const rejected = createResendMailer({ apiKey: "k", from: "f", fetch: async () => new Response("{}", { status: 422 }) });
    assert.deepEqual(await rejected(message), { ok: false, status: 422, error: "{}", cause: "message" });
    const offline = createResendMailer({ apiKey: "k", from: "f", fetch: async () => { throw new TypeError("offline"); } });
    assert.deepEqual(await offline(message), { ok: false, status: null, error: "TypeError", cause: "message" });
  });

  it("the Resend sender tells sender-side refusals from message-side ones", async () => {
    const answer = (status: number, name: string, text: string) =>
      createResendMailer({
        apiKey: "k",
        from: "f",
        fetch: async () => new Response(JSON.stringify({ statusCode: status, name, message: text }), { status }),
      });
    const message = { to: "ana@example.com", subject: "s", text: "t", html: "h", idempotencyKey: CODE_ID };
    const cause = async (status: number, name: string, text: string) => {
      const result = await answer(status, name, text)(message);
      return result.ok ? "ok" : result.cause;
    };
    assert.equal(await cause(403, "validation_error", "The cortex-ai.example domain is not verified."), "sender");
    assert.equal(await cause(401, "missing_api_key", "Missing API key in the authorization header"), "sender");
    assert.equal(await cause(422, "validation_error", "Invalid `from` field. The email address needs to follow ..."), "sender");
    assert.equal(await cause(422, "validation_error", "Invalid `to` field. The email address needs to follow ..."), "message");
    assert.equal(await cause(429, "rate_limit_exceeded", "Too many requests"), "message");
    assert.equal(await cause(500, "internal_server_error", "Unexpected error"), "message");
  });

  it("the Resend sender explains a refusal without leaking addresses", async () => {
    const body = JSON.stringify({
      statusCode: 403,
      name: "validation_error",
      message: "You can only send testing emails to your own email address (owner@example.com).",
    });
    const refused = createResendMailer({ apiKey: "k", from: "f", fetch: async () => new Response(body, { status: 403 }) });
    const message = { to: "ana@example.com", subject: "s", text: "t", html: "h", idempotencyKey: CODE_ID };
    assert.deepEqual(await refused(message), {
      ok: false,
      status: 403,
      error: "validation_error: You can only send testing emails to your own email address ([email]).",
      cause: "sender",
    });
    const plain = createResendMailer({ apiKey: "k", from: "f", fetch: async () => new Response("Bad Gateway", { status: 502 }) });
    assert.deepEqual(await plain(message), { ok: false, status: 502, error: "Bad Gateway", cause: "message" });
  });
});
