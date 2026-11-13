// Unit tests for the beta Edge Function's HTTP layer and email. Run from the repository root:
//   node --test apps/landing/supabase/functions/beta/handler.test.ts
// (Node 23.6+ strips the TypeScript types natively.) The database rules are tested in supabase/tests/.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { createEmailJsMailer, EMAILJS_SEND_URL } from "./email.ts";
import type { MailResult, OutgoingEmail } from "./email.ts";
import { clientIp, createHandler, DESKTOP_ORIGINS, rateLimitKey } from "./handler.ts";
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
      error = "The recipients address is corrupted",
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
  send_to: "ana@example.com",
  send_name: "Ana",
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
    assert.deepEqual(t.emails[0], { to: "ana@example.com", name: "Ana", code: "042117" });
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
      provider_error: "The recipients address is corrupted",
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

  it("a sender-side refusal (API disabled for servers) is reported as email unavailable, not as a bad address", async () => {
    const t = setup({ beta_register: issued, beta_record_delivery: { ok: true, released: true } });
    t.failMail(403, "API calls are disabled for non-browser applications", "sender");
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana@example.com" })));
    assert.equal(res.status, 503);
    assert.deepEqual(res.body, { ok: false, error: "email_not_configured", released: true });
    assert.deepEqual(t.calls[1], { fn: "beta_record_delivery", args: { p_code_id: CODE_ID, p_delivered: false } });
    assert.equal(t.logs.find((l) => l.event === "beta_email_failed")?.detail.cause, "sender");
    assert.ok(!JSON.stringify(res.body).includes("browser"));
  });

  it("sends the code to the address that registered, not the alias typed now", async () => {
    const t = setup({ beta_register: { ...issued, email: "ana+x@example.com", send_to: "ana@example.com" } });
    const res = await read(await t.handle(post("register", { name: "Ana", email: "ana+x@example.com" })));
    assert.equal(res.status, 200);
    assert.equal(t.emails[0].to, "ana@example.com");
    assert.equal(res.body.email, "ana+x@example.com");
    assert.equal(res.body.send_to, undefined);
  });

  it("greets the recipient by the stored name, never the one typed in this request", async () => {
    const member = setup({ beta_register: { ...issued, purpose: "restore", send_name: "Ana Lima" } });
    const res = await read(await member.handle(post("register", { name: "Someone else", email: "ana@example.com" })));
    assert.equal(res.status, 200);
    assert.equal(member.emails[0].name, "Ana Lima");
    assert.equal(res.body.send_name, undefined);

    const unnamed = setup({ beta_resend: { ...issued, send_name: undefined } });
    await unnamed.handle(post("resend", { email: "ana@example.com" }));
    assert.equal(unnamed.emails[0].name, "");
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
    assert.deepEqual(member.emails[0], { to: "ana@example.com", name: "Ana", code: "042117" });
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
  const SHA = "0123456789abcdef".repeat(4);
  const installer: Json = {
    version: "0.2.0",
    file_name: "Cortex_0.2.0_x64-setup.exe",
    size_bytes: 88_342_123,
    sha256: SHA,
    published_at: "2026-10-16T12:00:00.123456+00:00",
  };
  const OBJECT = "windows/x64/0.2.0/Cortex_0.2.0_x64-setup.exe";
  const eligible: Json = {
    ok: true,
    capacity: 15,
    access_expires_at: "2026-11-13T22:00:00Z",
    participant: { name: "Ana", email: "ana@example.com", slot_no: 4, verified_at: "2026-10-14T22:00:00Z" },
    installer_available: true,
    installer_bucket: "beta-installers",
    installer_object: OBJECT,
    installer,
  };
  const unpublished: Json = { ...eligible, installer_available: false, installer_object: null, installer: null };
  const token = { token: "t".repeat(43) };
  const leaks = (body: Json) => {
    const raw = JSON.stringify(body);
    return ["installer_bucket", "installer_object", "beta-installers", "windows/x64/"].filter((s) => raw.includes(s));
  };

  it("access forwards the installer metadata through the allow-list and never exposes storage details", async () => {
    const t = setup({ beta_access: { ...eligible, installer: { ...installer, object: OBJECT, bucket: "beta-installers", extra: 1 } } });
    const res = await read(await t.handle(post("access", token)));
    assert.equal(res.status, 200);
    assert.deepEqual(res.body, {
      ok: true,
      capacity: 15,
      access_expires_at: "2026-11-13T22:00:00Z",
      participant: eligible.participant,
      installer_available: true,
      installer,
    });
    assert.deepEqual(Object.keys(res.body.installer as Json).sort(), ["file_name", "published_at", "sha256", "size_bytes", "version"]);
    assert.deepEqual(leaks(res.body), []);
    assert.equal(t.signed.length, 0);
  });

  it("access answers installer null while nothing is published", async () => {
    const t = setup({ beta_access: unpublished });
    const res = await read(await t.handle(post("access", token)));
    assert.equal(res.status, 200);
    assert.equal(res.body.installer, null);
    assert.equal(res.body.installer_available, false);
    assert.deepEqual(leaks(res.body), []);

    const absent = setup({ beta_access: { ...unpublished, installer: undefined } });
    const res2 = await read(await absent.handle(post("access", token)));
    assert.equal(res2.body.installer, null);
  });

  it("drops installer metadata of unexpected types or form, and then offers no download", async () => {
    const bad: Json[] = [
      { ...installer, size_bytes: "88342123" },
      { ...installer, size_bytes: 1.5 },
      { ...installer, size_bytes: 0 },
      { ...installer, size_bytes: 209_715_201 },
      { ...installer, version: 2 },
      { ...installer, version: "v0.2.0" },
      { ...installer, sha256: SHA.toUpperCase() },
      { ...installer, sha256: ["x"] },
      { ...installer, file_name: "windows/x64/0.2.0/Cortex_0.2.0_x64-setup.exe" },
      { ...installer, file_name: "<script>.exe" },
      { ...installer, published_at: "yesterday" },
      { ...installer, published_at: undefined },
      "0.2.0",
      [installer],
    ];
    for (const value of bad) {
      const t = setup({ beta_access: { ...eligible, installer: value } });
      const res = await read(await t.handle(post("access", token)));
      assert.equal(res.status, 200, JSON.stringify(value));
      assert.equal(res.body.installer, null, JSON.stringify(value));
      assert.equal(res.body.installer_available, false, JSON.stringify(value));
      assert.deepEqual(leaks(res.body), []);
      assert.equal(t.logs.at(-1)?.event, "beta_installer_metadata_missing");

      const dl = await read(await t.handle(post("download", token)));
      assert.equal(dl.status, 503, JSON.stringify(value));
      assert.equal(dl.body.error, "installer_not_available");
      assert.equal(t.signed.length, 0);
    }
  });

  it("download signs a short-lived URL only for an eligible token and returns the same metadata", async () => {
    const t = setup({ beta_access: eligible });
    const res = await read(await t.handle(post("download", token)));
    assert.equal(res.status, 200);
    assert.equal(res.body.expires_in, 120);
    assert.match(String(res.body.url), /^https:\/\//);
    assert.deepEqual(res.body.installer, installer);
    assert.deepEqual(Object.keys(res.body).sort(), ["expires_in", "installer", "ok", "url"]);
    assert.deepEqual(t.signed, [`beta-installers/${OBJECT}/120`]);
    // The signed URL itself names the object (it is the file being downloaded); no other field does.
    assert.deepEqual(leaks({ ...res.body, url: null }), []);
  });

  it("app_download signs the named app's installer only for an eligible token", async () => {
    const t = setup({ beta_access: eligible });
    const res = await read(await t.handle(post("app_download", { ...token, app: "mycortex" })));
    assert.equal(res.status, 200);
    assert.equal(res.body.expires_in, 120);
    assert.equal(res.body.file_name, "mycortex_0.1.0_x64-setup.exe");
    assert.deepEqual(Object.keys(res.body).sort(), ["expires_in", "file_name", "ok", "url"]);
    assert.deepEqual(t.signed, ["beta-installers/mycortex_0.1.0_x64-setup.exe/120"]);
  });

  it("app_download refuses an unknown app, an inherited name, or a forged token", async () => {
    const t = setup({ beta_access: eligible });
    for (const app of ["unknown", "constructor", "__proto__"]) {
      const res = await read(await t.handle(post("app_download", { ...token, app })));
      assert.equal(res.status, 400, app);
    }
    assert.equal(t.signed.length, 0);
    const forged = setup({ beta_access: { ok: false, error: "unauthorized" } });
    const res = await read(await forged.handle(post("app_download", { token: "forged", app: "mycortex" })));
    assert.equal(res.status, 401);
    assert.equal(forged.signed.length, 0);
  });

  it("an unverified, expired or forged token gets nothing", async () => {
    const t = setup({ beta_access: { ok: false, error: "unauthorized" } });
    const res = await read(await t.handle(post("download", { token: "forged" })));
    assert.equal(res.status, 401);
    assert.deepEqual(res.body, { ok: false, error: "unauthorized" });
    assert.equal(t.signed.length, 0);
    const access = await read(await t.handle(post("access", { token: "forged" })));
    assert.deepEqual(access.body, { ok: false, error: "unauthorized" });
    const missing = await read(await t.handle(post("download", {})));
    assert.equal(missing.status, 400);
  });

  it("download reports installer_not_available while nothing is published, instead of inventing a link", async () => {
    const none = setup({ beta_access: unpublished });
    const res = await read(await none.handle(post("download", token)));
    assert.equal(res.status, 503);
    assert.deepEqual(res.body, { ok: false, error: "installer_not_available" });
    assert.equal(none.signed.length, 0);

    // An object recorded without its metadata (set by hand) is not offered either.
    const bare = setup({ beta_access: { ...eligible, installer: null } });
    const res2 = await read(await bare.handle(post("download", token)));
    assert.equal(res2.status, 503);
    assert.equal(bare.signed.length, 0);

    const unsigned = setup({ beta_access: eligible }, { signer: async () => null });
    const res3 = await read(await unsigned.handle(post("download", token)));
    assert.equal(res3.status, 503);
    assert.deepEqual(res3.body, { ok: false, error: "installer_not_available" });
  });

  it("never puts the bucket or object path in any answer", async () => {
    const answers: [string, Json][] = [
      ["access", eligible],
      ["access", unpublished],
      ["download", eligible],
      ["download", unpublished],
    ];
    for (const [action, answer] of answers) {
      const t = setup({ beta_access: answer });
      const res = await read(await t.handle(post(action, token)));
      const body = action === "download" && res.status === 200 ? { ...res.body, url: null } : res.body;
      assert.deepEqual(leaks(body), [], `${action} ${res.status}`);
    }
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
  const options = { serviceId: "service_x", templateId: "template_x", publicKey: "pub_x", privateKey: "priv_x" };
  const message = { to: "ana@example.com", name: "Ana", code: "042117" };
  const answering = (...responses: (() => Response)[]) => {
    const seen: { url: string; init: RequestInit }[] = [];
    const waits: number[] = [];
    const mailer = createEmailJsMailer({
      ...options,
      fetch: async (url, init) => {
        seen.push({ url: String(url), init: init ?? {} });
        return responses[Math.min(seen.length - 1, responses.length - 1)]();
      },
      wait: async (ms) => {
        waits.push(ms);
      },
    });
    return { mailer, seen, waits };
  };

  it("sends exactly the template variables through the EmailJS REST API", async () => {
    const t = answering(() => new Response("OK", { status: 200 }));
    assert.deepEqual(await t.mailer(message), { ok: true });
    assert.equal(t.seen.length, 1);
    assert.equal(t.seen[0].url, EMAILJS_SEND_URL);
    assert.equal(t.seen[0].url, "https://api.emailjs.com/api/v1.0/email/send");
    assert.equal(t.seen[0].init.method, "POST");
    assert.deepEqual(t.seen[0].init.headers, { "Content-Type": "application/json" });
    assert.deepEqual(JSON.parse(String(t.seen[0].init.body)), {
      service_id: "service_x",
      template_id: "template_x",
      user_id: "pub_x",
      accessToken: "priv_x",
      template_params: { to_email: "ana@example.com", name: "Ana", verification_code: "042117" },
    });
    assert.deepEqual(t.waits, []);
  });

  it("reports refusals and outages as failures and never throws", async () => {
    const corrupted = answering(() => new Response("The recipients address is corrupted", { status: 422 }));
    assert.deepEqual(await corrupted.mailer(message), {
      ok: false, status: 422, error: "The recipients address is corrupted", cause: "message",
    });
    const down = answering(() => new Response("Bad Gateway", { status: 502 }));
    assert.deepEqual(await down.mailer(message), { ok: false, status: 502, error: "Bad Gateway", cause: "message" });
    const offline = createEmailJsMailer({ ...options, fetch: async () => { throw new TypeError("offline"); } });
    assert.deepEqual(await offline(message), { ok: false, status: null, error: "TypeError", cause: "message" });
    const redirected = answering(() => new Response("", { status: 301 }));
    assert.equal((await redirected.mailer(message)).ok, false);
  });

  it("tells configuration refusals from message-side ones", async () => {
    const cause = async (status: number, text: string) => {
      const result = await answering(() => new Response(text, { status })).mailer(message);
      return result.ok ? "ok" : result.cause;
    };
    assert.equal(await cause(400, "The Public Key is invalid"), "sender");
    assert.equal(await cause(400, "The service ID is invalid"), "sender");
    assert.equal(await cause(403, "API calls are disabled for non-browser applications"), "sender");
    assert.equal(await cause(412, "Gmail_API: Invalid grant. Please reconnect your Gmail account"), "sender");
    assert.equal(await cause(422, "The recipients address is empty"), "sender");
    assert.equal(await cause(422, "The recipients address is corrupted"), "message");
    assert.equal(await cause(500, "Internal error"), "message");
  });

  it("retries once after the one-request-per-second limit, then gives up", async () => {
    const later = answering(() => new Response("Too Many Requests", { status: 429 }), () => new Response("OK"));
    assert.deepEqual(await later.mailer(message), { ok: true });
    assert.equal(later.seen.length, 2);
    assert.deepEqual(later.waits, [1100]);

    const busy = answering(() => new Response("Too Many Requests", { status: 429 }));
    assert.deepEqual(await busy.mailer(message), { ok: false, status: 429, error: "Too Many Requests", cause: "message" });
    assert.equal(busy.seen.length, 2);
  });

  it("explains a refusal without leaking addresses, keys or the code", async () => {
    const t = answering(() => new Response("Account owner@example.com: sending is blocked", { status: 412 }));
    const result = await t.mailer(message);
    assert.deepEqual(result, { ok: false, status: 412, error: "Account [email]: sending is blocked", cause: "sender" });
    for (const secret of ["priv_x", "042117", "ana@example.com"]) assert.ok(!JSON.stringify(result).includes(secret));
  });
});

describe("feedback", () => {
  const TOKEN = "A".repeat(43);
  const MESSAGE = "The window freezes when I open Settings.";
  const feedback = (fields: Json = {}, headers: Record<string, string> = {}) =>
    post("feedback", {
      token: TOKEN, category: "bug", message: MESSAGE, app_version: "0.2.0", platform: "windows", ...fields,
    }, headers);

  it("stores the trimmed message through the token RPC and answers only ok", async () => {
    const t = setup({ beta_submit_feedback: { ok: true } });
    const res = await read(await t.handle(feedback({ message: "  Crash on save.\n" })));
    assert.equal(res.status, 200);
    assert.deepEqual(res.body, { ok: true });
    assert.equal(t.calls.length, 1);
    assert.equal(t.calls[0].fn, "beta_submit_feedback");
    assert.deepEqual(t.calls[0].args, {
      p_program: "cortex-beta", p_token: TOKEN, p_category: "bug", p_message: "Crash on save.",
      p_app_version: "0.2.0", p_platform: "windows", p_ip: "unknown",
    });
  });

  it("answers an unknown or expired token as unauthorized", async () => {
    const t = setup({ beta_submit_feedback: { ok: false, error: "unauthorized" } });
    const res = await read(await t.handle(feedback()));
    assert.equal(res.status, 401);
    assert.deepEqual(res.body, { ok: false, error: "unauthorized" });
  });

  it("refuses bad input before the database is called", async () => {
    const cases: [string, Json][] = [
      ["an unknown category", { category: "praise" }],
      ["an unknown platform", { platform: "ios" }],
      ["a version that is not semantic", { app_version: "0.2" }],
      ["an empty message", { message: "" }],
      ["a message of spaces and line breaks", { message: " \n\t " }],
      ["a message over 4,000 characters", { message: "a".repeat(4001) }],
      ["a missing token", { token: undefined }],
      ["a token that is not a string", { token: 42 }],
    ];
    for (const [name, fields] of cases) {
      const t = setup({ beta_submit_feedback: { ok: true } });
      const res = await read(await t.handle(feedback(fields)));
      assert.equal(res.status, 400, name);
      assert.equal(res.body.error, "invalid_request", name);
      assert.equal(t.calls.length, 0, name);
    }
  });

  it("allows 4,000 characters, counted as characters and within the feedback body limit", async () => {
    const t = setup({ beta_submit_feedback: { ok: true } });
    // Over the 4 KB limit of the other routes once it is in JSON.
    assert.equal((await read(await t.handle(feedback({ message: "a".repeat(4000) })))).status, 200);
    // 4,000 emoji are 8,000 UTF-16 units and 16,000 bytes: characters, not units, are what counts.
    assert.equal((await read(await t.handle(feedback({ message: "😀".repeat(4000) })))).status, 200);
    assert.equal((await read(await t.handle(feedback({ message: "😀".repeat(4001) })))).status, 400);
    assert.equal((await read(await t.handle(feedback({ message: "a".repeat(40_000) })))).status, 413);
  });

  it("answers rate limits with 429 and Retry-After", async () => {
    const t = setup({ beta_submit_feedback: { ok: false, error: "rate_limited", retry_after: 1800 } });
    const res = await read(await t.handle(feedback()));
    assert.equal(res.status, 429);
    assert.equal(res.headers.get("Retry-After"), "1800");
    assert.deepEqual(res.body, { ok: false, error: "rate_limited", retry_after: 1800 });
  });

  it("answers an unreachable database or an unexpected answer as server_error, logging no content", async () => {
    const down = setup({ beta_submit_feedback: new Error("fetch failed") });
    const res = await read(await down.handle(feedback()));
    assert.equal(res.status, 500);
    assert.deepEqual(res.body, { ok: false, error: "server_error" });
    const odd = setup({ beta_submit_feedback: { ok: false, error: "weird" } });
    assert.equal((await read(await odd.handle(feedback()))).status, 500);
    const logged = JSON.stringify([...down.logs, ...odd.logs]);
    assert.ok(!logged.includes(TOKEN));
    assert.ok(!logged.includes("freezes"));
  });

  it("accepts the desktop app's WebView origins exactly and no other origin", async () => {
    const t = setup({ beta_submit_feedback: { ok: true } }, { allowedOrigins: new Set(DESKTOP_ORIGINS) });
    for (const origin of DESKTOP_ORIGINS) {
      const res = await read(await t.handle(feedback({}, { Origin: origin })));
      assert.equal(res.status, 200, origin);
      assert.equal(res.headers.get("Access-Control-Allow-Origin"), origin);
    }
    const preflight = await t.handle(new Request(`${BASE}/feedback`, {
      method: "OPTIONS",
      headers: { Origin: "http://tauri.localhost", "Access-Control-Request-Method": "POST" },
    }));
    assert.equal(preflight.status, 204);
    assert.equal(preflight.headers.get("Access-Control-Allow-Origin"), "http://tauri.localhost");
    assert.match(preflight.headers.get("Access-Control-Allow-Methods") ?? "", /POST/);
    const other = await read(await t.handle(feedback({}, { Origin: "https://evil.example" })));
    assert.equal(other.status, 403);
    assert.equal(t.calls.length, DESKTOP_ORIGINS.length);
  });

  it("accepts only POST", async () => {
    const t = setup();
    const res = await read(await t.handle(new Request(`${BASE}/feedback`, { method: "GET", headers: { Origin: ORIGIN } })));
    assert.equal(res.status, 405);
    assert.equal(t.calls.length, 0);
  });
});
