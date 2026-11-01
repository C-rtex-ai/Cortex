import { describe, expect, it, vi } from "vitest";

import {
  ACTIVATION_CODE,
  BETA_API,
  checkActivationCode,
  draftProblem,
  FEEDBACK_MESSAGE_LIMIT,
  participantName,
  platformOf,
  submitFeedback,
} from "../feedback/betaFeedback";

const INPUT = {
  token: "T".repeat(43),
  draft: { category: "bug" as const, message: "  The window freezes.  " },
  appVersion: "0.2.0",
  platform: "windows" as const,
};

type FetchArgs = [RequestInfo | URL, RequestInit | undefined];

function answering(status: number, body: unknown) {
  return vi.fn(
    async (_url: RequestInfo | URL, _init?: RequestInit) =>
      new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }),
  );
}

describe("draftProblem", () => {
  it("refuses a blank description and counts characters, not UTF-16 units", () => {
    expect(draftProblem(" \n\t ")).toBe("empty");
    expect(draftProblem("a".repeat(FEEDBACK_MESSAGE_LIMIT))).toBeNull();
    expect(draftProblem("😀".repeat(FEEDBACK_MESSAGE_LIMIT))).toBeNull();
    expect(draftProblem("😀".repeat(FEEDBACK_MESSAGE_LIMIT + 1))).toBe("too_long");
  });
});

describe("platformOf", () => {
  it("names the platform from the WebView's user agent", () => {
    expect(platformOf("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Edg/120")).toBe("windows");
    expect(platformOf("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)")).toBe("macos");
    expect(platformOf("Mozilla/5.0 (X11; Linux x86_64)")).toBe("linux");
    expect(platformOf("SomeBrowser/1.0")).toBe("other");
  });
});

describe("submitFeedback", () => {
  it("posts the trimmed entry and nothing else to the beta function", async () => {
    const fetchFn = answering(200, { ok: true });
    expect(await submitFeedback(INPUT, fetchFn as typeof fetch)).toEqual({ kind: "sent" });

    const [url, init] = fetchFn.mock.calls[0] as FetchArgs;
    expect(url).toBe(`${BETA_API}/feedback`);
    expect(init?.method).toBe("POST");
    expect(JSON.parse(String(init?.body))).toEqual({
      token: INPUT.token,
      category: "bug",
      message: "The window freezes.",
      app_version: "0.2.0",
      platform: "windows",
    });
  });

  it("maps each refusal to its own outcome, keeping the wait of a rate limit", async () => {
    const outcomeOf = async (status: number, body: unknown) =>
      submitFeedback(INPUT, answering(status, body) as typeof fetch);

    expect(await outcomeOf(401, { ok: false, error: "unauthorized" })).toEqual({ kind: "unauthorized" });
    expect(await outcomeOf(429, { ok: false, error: "rate_limited", retry_after: 1800 })).toEqual({
      kind: "rate_limited",
      retryAfterSeconds: 1800,
    });
    expect(await outcomeOf(429, { ok: false, error: "rate_limited" })).toEqual({
      kind: "rate_limited",
      retryAfterSeconds: null,
    });
    expect(await outcomeOf(400, { ok: false, error: "invalid_request" })).toEqual({ kind: "server" });
    expect(await outcomeOf(500, { ok: false, error: "server_error" })).toEqual({ kind: "server" });
    expect(await outcomeOf(502, "<html>bad gateway</html>")).toEqual({ kind: "server" });
  });

  it("reports a network failure as unreachable, not as a refusal", async () => {
    const offline = vi.fn(async () => {
      throw new TypeError("Failed to fetch");
    });
    expect(await submitFeedback(INPUT, offline as unknown as typeof fetch)).toEqual({ kind: "unreachable" });
  });
});

describe("activation codes", () => {
  it("accepts the 43 characters of base64url that the beta service issues, and nothing else", () => {
    expect(ACTIVATION_CODE.test("AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde")).toBe(true);
    expect(ACTIVATION_CODE.test("A".repeat(42))).toBe(false);
    expect(ACTIVATION_CODE.test("A".repeat(44))).toBe(false);
    expect(ACTIVATION_CODE.test("A".repeat(42) + "+")).toBe(false);
    expect(ACTIVATION_CODE.test(" " + "A".repeat(42))).toBe(false);
  });

  it("asks the access route with the code, and says ok only for a verified place", async () => {
    const fetchFn = answering(200, { ok: true, participant: { name: "Ana" } });
    expect(await checkActivationCode("A".repeat(43), fetchFn as typeof fetch)).toEqual({ kind: "ok" });

    const [url, init] = fetchFn.mock.calls[0] as FetchArgs;
    expect(url).toBe(`${BETA_API}/access`);
    expect(JSON.parse(String(init?.body))).toEqual({ token: "A".repeat(43) });
  });

  it("maps an invalid or expired code, a rate limit and an outage to their own outcomes", async () => {
    const outcomeOf = (status: number, body: unknown) => checkActivationCode("A".repeat(43), answering(status, body) as typeof fetch);

    expect(await outcomeOf(401, { ok: false, error: "unauthorized" })).toEqual({ kind: "invalid" });
    expect(await outcomeOf(429, { ok: false, error: "rate_limited", retry_after: 600 })).toEqual({
      kind: "rate_limited",
      retryAfterSeconds: 600,
    });
    expect(await outcomeOf(503, { ok: false, error: "installer_not_available" })).toEqual({ kind: "server" });
    const offline = vi.fn(async () => {
      throw new TypeError("Failed to fetch");
    });
    expect(await checkActivationCode("A".repeat(43), offline as unknown as typeof fetch)).toEqual({ kind: "unreachable" });
  });

  it("reads the participant's name from the access route, and says nothing when it cannot", async () => {
    expect(await participantName("A".repeat(43), answering(200, { ok: true, participant: { name: " Ana " } }) as typeof fetch)).toBe("Ana");
    expect(await participantName("A".repeat(43), answering(200, { ok: true, participant: {} }) as typeof fetch)).toBeNull();
    expect(await participantName("A".repeat(43), answering(401, { ok: false, error: "unauthorized" }) as typeof fetch)).toBeNull();
  });
});
