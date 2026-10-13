import { describe, expect, it, vi } from "vitest";
import { deliver } from "../src/webhooks/deliver";

describe("deliver", () => {
  it("backs off before retrying a 503", async () => {
    const calls: number[] = [];
    vi.stubGlobal("fetch", async () => {
      calls.push(Date.now());
      return { ok: calls.length === 3, status: 503 } as Response;
    });

    await deliver({ url: "https://hooks.example/test", body: { event: "invoice.paid" } });

    expect(calls).toHaveLength(3);
    // The second retry waits at least the 4 s backoff.
    expect(calls[2] - calls[1]).toBeGreaterThanOrEqual(4000);
  });
});
