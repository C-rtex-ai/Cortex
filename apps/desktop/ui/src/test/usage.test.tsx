import { act, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { RuntimeUsageDto, UsageWindowDto } from "../api/types";
import { USAGE_BUSY_POLL_MS, USAGE_POLL_MS, UsageProvider, useOptionalUsage } from "../state/UsageProvider";
import { FakeCore } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

const HOUR = 3_600_000;

function window(label: string, used: number, resetsInMs: number | null): UsageWindowDto {
  return {
    label,
    duration_minutes: null,
    used_percent: used,
    remaining_percent: 100 - used,
    resets_at: resetsInMs === null ? null : new Date(Date.now() + resetsInMs).toISOString(),
  };
}

function runtime(id: string, name: string, overrides: Partial<RuntimeUsageDto> = {}): RuntimeUsageDto {
  return {
    runtime_id: id,
    display_name: name,
    refreshing: false,
    status: "available",
    windows: [],
    amounts: [],
    plan: null,
    consumption: null,
    balance_usd: null,
    policy: null,
    observed_at: new Date().toISOString(),
    stale: false,
    note: null,
    reason: null,
    hint: null,
    command: null,
    agents: null,
    ...overrides,
  };
}

/** What this machine's three CLIs reported: limits, no data and consumption only. */
function threeClis(core: FakeCore) {
  core.usage = {
    runtimes: [
      runtime("claude-code", "Claude Code", {
        status: "unavailable",
        observed_at: null,
        reason: "Claude Code gives its plan limits only to its status line, and Cortex has not received any yet",
        hint: "Set this command as the statusLine of Claude Code.",
        command: 'powershell -NoProfile -File "C:\\Cortex\\usage\\bridge.ps1"',
      }),
      runtime("codex", "Codex", {
        plan: "plus",
        windows: [window("5h", 23.5, 2 * HOUR + 14 * 60_000), window("Weekly", 41.2, 3 * 24 * HOUR + 60_000)],
      }),
      runtime("opencode", "OpenCode", {
        consumption: { period_days: 7, input_tokens: 109_923, output_tokens: 10_644, cost_usd: 0.0774 },
      }),
    ],
  };
}

/** Opens Usage, then the CLI picked in its selector ("All CLIs" is the overview). */
async function openUsage(user: Awaited<ReturnType<typeof renderApp>>["user"], cli = "All CLIs") {
  await openPage(user, "Usage");
  await screen.findByRole("heading", { level: 1, name: "Usage" });
  if (cli !== "All CLIs") await user.click(within(screen.getByRole("tablist", { name: "CLIs" })).getByRole("tab", { name: cli }));
}

const overview = () => within(screen.getByRole("list", { name: "CLI usage" }));

describe("the Usage page (WIT-61)", () => {
  it("shows every CLI side by side with the window that stops it first", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [
        runtime("claude-code", "Claude Code", { windows: [window("5h", 24, HOUR), window("Weekly", 68, 4 * 24 * HOUR)] }),
        runtime("antigravity", "Antigravity", { windows: [window("3p-5h", 82, HOUR)] }),
      ],
    };
    const { user } = await renderApp(core);
    await openUsage(user);

    const cards = overview().getAllByRole("listitem");
    expect(cards.map((card) => card.querySelector("img")?.getAttribute("src"))).toEqual([
      expect.stringContaining("claude.svg"),
      expect.stringContaining("antigravity.svg"),
    ]);
    // The tightest window of Claude Code is the weekly one: 32% left.
    expect(within(cards[0]).getByText("32%")).toBeInTheDocument();
    expect(within(cards[0]).getByText(/left · Weekly/)).toBeInTheDocument();
    expect(within(cards[1]).getByText("18%")).toBeInTheDocument();
  });

  it("opens one CLI with each of its windows, from the selector or its card", async () => {
    const core = new FakeCore();
    threeClis(core);
    const { user } = await renderApp(core);
    await openUsage(user);

    await user.click(within(overview().getAllByRole("listitem")[1]).getByRole("button"));
    const limits = within(screen.getByRole("region", { name: "Codex limits" }));
    expect(limits.getByText("5h")).toBeInTheDocument();
    expect(limits.getByText("Weekly")).toBeInTheDocument();
    expect(limits.getByText("plus")).toBeInTheDocument();
    expect(within(screen.getByRole("tablist", { name: "CLIs" })).getByRole("tab", { name: "Codex" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("says why a CLI is unavailable and offers the command to connect it", async () => {
    const core = new FakeCore();
    threeClis(core);
    const { user } = await renderApp(core);
    await openUsage(user, "Claude Code");

    const claude = within(screen.getByRole("region", { name: "Claude Code" }));
    expect(claude.getByText(/only to its status line/)).toBeInTheDocument();
    await user.click(claude.getByRole("button", { name: "Copy" }));
    expect(await navigator.clipboard.readText()).toBe('powershell -NoProfile -File "C:\\Cortex\\usage\\bridge.ps1"');
    expect(claude.getByRole("button", { name: "Copied" })).toBeInTheDocument();
  });

  it("reads again on Refresh", async () => {
    const core = new FakeCore();
    core.usage = { runtimes: [runtime("codex", "Codex", { windows: [window("5h", 20, HOUR)] })] };
    const { user } = await renderApp(core);
    await openUsage(user);

    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(core.callsTo("refreshUsage")).toHaveLength(1);
  });

  it("disables Refresh while a CLI is still being read", async () => {
    const core = new FakeCore();
    core.usage = { runtimes: [runtime("claude-code", "Claude Code", { refreshing: true })] };
    const { user } = await renderApp(core);
    await openUsage(user);

    expect(screen.getByRole("button", { name: "Refreshing…" })).toBeDisabled();
  });

  it("keeps the earlier numbers of a CLI and says why the latest read failed, and when it is old", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [
        runtime("codex", "Codex", {
          windows: [window("5h", 20, HOUR)],
          note: "Codex did not answer in time",
          stale: true,
          observed_at: new Date(Date.now() - 3 * HOUR).toISOString(),
        }),
      ],
    };
    const { user } = await renderApp(core);
    await openUsage(user, "Codex");

    const limits = within(screen.getByRole("region", { name: "Codex limits" }));
    expect(limits.getByText("80% left")).toBeInTheDocument();
    expect(limits.getByText("The latest read failed: Codex did not answer in time")).toBeInTheDocument();
    expect(limits.getByText(/Last reported 3h ago/)).toBeInTheDocument();
  });
});

describe("the polling of the usage monitor", () => {
  afterEach(() => vi.useRealTimers());

  function Count() {
    const monitor = useOptionalUsage();
    return <p>{monitor?.usage ? `${monitor.usage.runtimes.length} clis` : "no answer"}</p>;
  }

  async function mount(core: FakeCore) {
    vi.useFakeTimers();
    render(
      <UsageProvider client={core}>
        <Count />
      </UsageProvider>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  }

  const advance = (ms: number) =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });

  it("asks at once, then every 2 seconds while a CLI has no answer, then every 30", async () => {
    const core = new FakeCore();
    core.usage = { runtimes: [runtime("codex", "Codex", { status: "checking", observed_at: null })] };
    await mount(core);
    expect(core.callsTo("usageSnapshot")).toHaveLength(1);

    await advance(USAGE_BUSY_POLL_MS);
    expect(core.callsTo("usageSnapshot")).toHaveLength(2);

    core.usage = { runtimes: [runtime("codex", "Codex", { windows: [window("5h", 10, HOUR)] })] };
    await advance(USAGE_BUSY_POLL_MS);
    expect(core.callsTo("usageSnapshot")).toHaveLength(3);
    expect(screen.getByText("1 clis")).toBeTruthy();

    await advance(USAGE_POLL_MS - 1);
    expect(core.callsTo("usageSnapshot")).toHaveLength(3);
    await advance(1);
    expect(core.callsTo("usageSnapshot")).toHaveLength(4);
  });

  it("asks for nothing while the window is hidden, and at once when it comes back", async () => {
    const core = new FakeCore();
    core.usage = { runtimes: [runtime("codex", "Codex", { windows: [window("5h", 10, HOUR)] })] };
    await mount(core);
    expect(core.callsTo("usageSnapshot")).toHaveLength(1);

    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    await advance(USAGE_POLL_MS * 3);
    expect(core.callsTo("usageSnapshot")).toHaveLength(1);

    visibility.mockReturnValue("visible");
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(core.callsTo("usageSnapshot")).toHaveLength(2);
    visibility.mockRestore();
  });

  it("keeps the last answer when a read fails, and tries again", async () => {
    const core = new FakeCore();
    core.usage = { runtimes: [runtime("codex", "Codex", { windows: [window("5h", 10, HOUR)] })] };
    await mount(core);

    core.usageProblem = { code: "core.unavailable", message: "gone" };
    await advance(USAGE_POLL_MS);
    expect(screen.getByText("1 clis")).toBeTruthy();

    core.usageProblem = null;
    await advance(USAGE_POLL_MS);
    expect(core.callsTo("usageSnapshot")).toHaveLength(3);
  });
});
