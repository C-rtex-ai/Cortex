import { describe, expect, it } from "vitest";

import type { RuntimeUsageDto, UsageWindowDto } from "../api/types";
import {
  formatAge,
  formatAgents,
  formatCost,
  formatDuration,
  formatRemaining,
  formatReset,
  formatTokens,
  summarize,
  tightestWindow,
} from "../usageFormat";

function window(label: string, remaining: number): UsageWindowDto {
  return { label, duration_minutes: null, used_percent: 100 - remaining, remaining_percent: remaining, resets_at: null };
}

function runtime(overrides: Partial<RuntimeUsageDto>): RuntimeUsageDto {
  return {
    runtime_id: "codex",
    display_name: "Codex",
    refreshing: false,
    status: "available",
    windows: [],
    amounts: [],
    plan: null,
    consumption: null,
    balance_usd: null,
    policy: null,
    observed_at: null,
    stale: false,
    note: null,
    reason: null,
    hint: null,
    command: null,
    agents: null,
    ...overrides,
  };
}

describe("usage formatting", () => {
  it("rounds what is left down, never up", () => {
    expect(formatRemaining(76.5)).toBe("76%");
    expect(formatRemaining(99.9)).toBe("99%");
    expect(formatRemaining(100)).toBe("100%");
    expect(formatRemaining(0.4)).toBe("<1%");
    expect(formatRemaining(0)).toBe("0%");
  });

  it("picks the window with the least left", () => {
    expect(tightestWindow([window("5h", 76), window("Weekly", 12), window("Monthly", 40)])?.label).toBe("Weekly");
    expect(tightestWindow([])).toBeNull();
  });

  it("writes a duration in its two largest units", () => {
    expect(formatDuration(30_000)).toBe("<1m");
    expect(formatDuration(14 * 60_000)).toBe("14m");
    expect(formatDuration(134 * 60_000)).toBe("2h 14m");
    expect(formatDuration(120 * 60_000)).toBe("2h");
    expect(formatDuration((3 * 1440 + 4 * 60) * 60_000)).toBe("3d 4h");
    expect(formatDuration(2 * 1440 * 60_000)).toBe("2d");
  });

  it("says when a window starts over, or that the CLI did not say", () => {
    const now = Date.parse("2026-11-17T12:00:00Z");
    expect(formatReset("2026-11-17T14:14:00Z", now)).toMatch(/^resets in 2h 14m · /);
    expect(formatReset("2026-11-20T16:00:00Z", now)).toMatch(/^resets in 3d 4h · /);
    expect(formatReset("2026-11-17T11:00:00Z", now)).toBe("Resetting");
    expect(formatReset(null, now)).toBe("Reset time not reported");
    expect(formatReset("not a date", now)).toBe("Reset time not reported");
  });

  it("says how old a reading is", () => {
    const now = Date.parse("2026-11-17T12:00:00Z");
    expect(formatAge("2026-11-17T11:59:40Z", now)).toBe("just now");
    expect(formatAge("2026-11-17T11:46:00Z", now)).toBe("14m ago");
    expect(formatAge("2026-11-17T09:00:00Z", now)).toBe("3h ago");
    expect(formatAge("2026-11-17T12:05:00Z", now)).toBe("just now");
    expect(formatAge(null, now)).toBeNull();
  });

  it("sums what Cortex's agents used since the Core started, and says when the cost is unknown", () => {
    const now = new Date(2026, 10, 21, 15, 0).getTime();
    const agents = {
      since: new Date(2026, 10, 21, 10, 32).toISOString(),
      turns: 2,
      input_tokens: 116_635,
      output_tokens: 8,
      cost_usd: 0.015_471,
    };
    expect(formatAgents(agents, now)).toMatch(/^Cortex agents since .+: 117k in · 8 out · \$0\.02 at list price$/);
    expect(formatAgents({ ...agents, cost_usd: null }, now)).toMatch(/: 117k in · 8 out · cost unavailable$/);
  });

  it("shortens tokens and keeps the cents", () => {
    expect(formatTokens(950)).toBe("950");
    expect(formatTokens(1234)).toBe("1.2k");
    expect(formatTokens(10_644)).toBe("10.6k");
    expect(formatTokens(109_923)).toBe("110k");
    expect(formatTokens(1_100_000)).toBe("1.1M");
    expect(formatCost(0.0774)).toBe("$0.08");
    expect(formatCost(0)).toBe("$0.00");
  });

  it("summarizes only what the CLI reported", () => {
    expect(summarize(runtime({ status: "checking" })).text).toBe("Checking…");
    expect(summarize(runtime({ status: "unavailable", reason: "x" }))).toMatchObject({ text: "Unavailable", remaining: null });
    // A CLI that reports no limits has nothing to show, whatever else it counted.
    expect(summarize(runtime({ windows: [] })).text).toBe("Unavailable");

    const ok = summarize(runtime({ windows: [window("5h", 76.5), window("Weekly", 58.8)] }));
    expect(ok).toMatchObject({ text: "Weekly 58%", remaining: 58.8, low: false, stale: false });

    const low = summarize(runtime({ windows: [window("5h", 9)] }));
    expect(low).toMatchObject({ text: "5h 9%", low: true });

    const stale = summarize(runtime({ windows: [window("5h", 50)], stale: true }));
    expect(stale.text).toBe("5h 50% stale");
    expect(stale.stale).toBe(true);
  });
});
