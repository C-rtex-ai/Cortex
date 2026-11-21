import { act, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { RuntimeUsageDto, UsageWindowDto } from "../api/types";
import { USAGE_BUSY_POLL_MS, USAGE_POLL_MS, UsageProvider, useOptionalUsage } from "../state/UsageProvider";
import { FakeCore } from "./fakeCore";
import { renderApp } from "./renderApp";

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

function indicator(id: string) {
  return within(screen.getByTestId(`usage-${id}`));
}

describe("the usage monitor in the topbar", () => {
  it("shows what each CLI reported and Unavailable where it reported nothing", async () => {
    const core = new FakeCore();
    threeClis(core);
    await renderApp(core);

    await screen.findByTestId("usage-codex");
    expect(indicator("codex").getByText("Weekly 58%")).toBeTruthy();
    expect(indicator("claude-code").getByText("Unavailable")).toBeTruthy();
    // No limits to report is no number: the consumption is in the details only.
    expect(indicator("opencode").getByText("Unavailable")).toBeTruthy();
    // An unavailable CLI never carries a number.
    expect(screen.getByTestId("usage-claude-code").textContent).not.toMatch(/\d/);
    expect(screen.getByTestId("usage-opencode").textContent).not.toMatch(/\d/);
  });

  it("opens every window with what is left and when it starts over", async () => {
    const core = new FakeCore();
    threeClis(core);
    const { user } = await renderApp(core);

    await user.click(await screen.findByRole("button", { name: "Agent CLI usage" }));

    const panel = within(screen.getByRole("region", { name: "Agent CLI usage" }));
    const codex = within(panel.getByRole("region", { name: "Codex" }));
    expect(codex.getByText("plus")).toBeTruthy();
    expect(codex.getByText("5h")).toBeTruthy();
    expect(codex.getByText("76% left")).toBeTruthy();
    expect(codex.getByText(/^resets in 2h 1[34]m · /)).toBeTruthy();
    expect(codex.getByText("Weekly")).toBeTruthy();
    expect(codex.getByText("58% left")).toBeTruthy();
    expect(codex.getByText(/^resets in 3d · /)).toBeTruthy();

    const opencode = within(panel.getByRole("region", { name: "OpenCode" }));
    expect(opencode.getByText("This CLI reports no plan limits.")).toBeTruthy();
    expect(opencode.getByText("Last 7 days: 110k in · 10.6k out · $0.08")).toBeTruthy();
    expect(opencode.queryByText(/% left/)).toBeNull();
  });

  it("says why a CLI is unavailable and offers the command to connect it", async () => {
    const core = new FakeCore();
    threeClis(core);
    const { user } = await renderApp(core);
    await user.click(await screen.findByRole("button", { name: "Agent CLI usage" }));

    const claude = within(screen.getByRole("region", { name: "Claude Code" }));
    expect(claude.getByText("Unavailable")).toBeTruthy();
    expect(claude.getByText(/only to its status line/)).toBeTruthy();
    expect(claude.queryByText(/% left/)).toBeNull();

    await user.click(claude.getByRole("button", { name: "Copy" }));

    expect(await navigator.clipboard.readText()).toBe('powershell -NoProfile -File "C:\\Cortex\\usage\\bridge.ps1"');
    expect(claude.getByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it("shows what Cortex's agents used on a CLI, even while its limits are unavailable", async () => {
    const core = new FakeCore();
    threeClis(core);
    core.usage.runtimes[0].agents = {
      since: new Date().toISOString(),
      turns: 1,
      input_tokens: 59_652,
      output_tokens: 4,
      cost_usd: 0.0119,
    };
    const { user } = await renderApp(core);
    await user.click(await screen.findByRole("button", { name: "Agent CLI usage" }));

    const claude = within(screen.getByRole("region", { name: "Claude Code" }));
    expect(claude.getByText("Unavailable")).toBeTruthy();
    expect(claude.getByText(/^Cortex agents since .+: 59\.7k in · 4 out · \$0\.01 at list price$/)).toBeTruthy();
    expect(within(screen.getByRole("region", { name: "Codex" })).queryByText(/Cortex agents/)).toBeNull();
  });

  it("marks an old reading stale, in words, with its age", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [
        runtime("claude-code", "Claude Code", {
          stale: true,
          observed_at: new Date(Date.now() - 3 * HOUR).toISOString(),
          windows: [window("5h", 50, HOUR)],
        }),
      ],
    };
    const { user } = await renderApp(core);

    expect((await screen.findByTestId("usage-claude-code")).textContent).toContain("5h 50% stale");
    await user.click(screen.getByRole("button", { name: "Agent CLI usage" }));

    expect(screen.getByText("Last reported 3h ago. It may have changed since.")).toBeTruthy();
  });

  it("keeps the earlier numbers and says why the latest read failed", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [runtime("codex", "Codex", { windows: [window("5h", 20, HOUR)], note: "Codex did not answer in time" })],
    };
    const { user } = await renderApp(core);
    await user.click(await screen.findByRole("button", { name: "Agent CLI usage" }));

    expect(screen.getByText("80% left")).toBeTruthy();
    expect(screen.getByText("The latest read failed: Codex did not answer in time")).toBeTruthy();
  });

  it("shows nothing without a CLI to show, or when the host has no monitor", async () => {
    const empty = new FakeCore();
    await renderApp(empty);
    await vi.waitFor(() => expect(empty.callsTo("usageSnapshot").length).toBeGreaterThan(0));
    expect(screen.queryByRole("button", { name: "Agent CLI usage" })).toBeNull();

    const failing = new FakeCore();
    failing.usageProblem = { code: "core.unavailable", message: "The Core did not start" };
    threeClis(failing);
    document.body.replaceChildren();
    await renderApp(failing);
    await vi.waitFor(() => expect(failing.callsTo("usageSnapshot").length).toBeGreaterThan(0));
    expect(screen.queryByRole("button", { name: "Agent CLI usage" })).toBeNull();
  });

  it("reads again on Refresh, and the button waits for the answer", async () => {
    const core = new FakeCore();
    threeClis(core);
    const { user } = await renderApp(core);
    await user.click(await screen.findByRole("button", { name: "Agent CLI usage" }));
    expect(core.callsTo("refreshUsage")).toHaveLength(0);

    await user.click(screen.getByRole("button", { name: "Refresh" }));

    expect(core.callsTo("refreshUsage")).toHaveLength(1);
    expect(await screen.findByRole("button", { name: "Refresh" })).toBeTruthy();
  });

  it("closes on Escape and on a click outside, giving the focus back", async () => {
    const core = new FakeCore();
    threeClis(core);
    const { user } = await renderApp(core);
    const trigger = await screen.findByRole("button", { name: "Agent CLI usage" });

    await user.click(trigger);
    expect(screen.getByRole("region", { name: "Agent CLI usage" })).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("region", { name: "Agent CLI usage" })).toBeNull();
    expect(document.activeElement).toBe(trigger);

    await user.click(trigger);
    await user.click(screen.getByRole("heading", { name: "Agents" }));
    expect(screen.queryByRole("region", { name: "Agent CLI usage" })).toBeNull();
  });
});

describe("the CLI usage page", () => {
  it("lists the CLIs from the most spent window, each window with what is left", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [
        runtime("claude-code", "Claude Code", {
          windows: [window("5h", 24, HOUR), window("Weekly", 68, 4 * 24 * HOUR)],
        }),
        runtime("antigravity", "Antigravity", {
          windows: [window("3p-5h", 82, HOUR), window("gemini-weekly", 32, 5 * 24 * HOUR)],
        }),
      ],
    };
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "CLI usage" }));

    const page = within(screen.getByRole("list", { name: "CLI usage" }));
    const cards = page.getAllByRole("listitem").filter((item) => item.querySelector("h2"));
    expect(cards.map((card) => card.querySelector("h2")?.textContent)).toEqual(["Antigravity", "Claude Code"]);
    expect(within(cards[0]).getByText("18% left")).toBeTruthy();
    expect(within(cards[1]).getByText("Weekly")).toBeTruthy();
    expect(within(cards[1]).getByText("76% left")).toBeTruthy();
    expect(within(cards[1]).getByText("32% left")).toBeTruthy();
  });

  it("shows an estimate as a window of its own, with its basis, the balance and no rank of a CLI without data", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [
        runtime("claude-code", "Claude Code", {
          status: "unavailable",
          observed_at: null,
          reason: "No usage snapshot yet",
        }),
        runtime("kilo", "Kilo", {
          windows: [{ ...window("1h (est.)", 20, null), duration_minutes: 60 }],
          balance_usd: 12.5,
          policy: "Estimated: this computer's requests to Kilo's free models in the last hour.",
        }),
      ],
    };
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "CLI usage" }));

    const kilo = within(screen.getByRole("heading", { name: "Kilo" }).closest("li") as HTMLElement);
    expect(kilo.getByText("1h (est.)")).toBeTruthy();
    expect(kilo.getByText("80% left")).toBeTruthy();
    expect(kilo.getByText("Gateway balance: $12.50")).toBeTruthy();
    expect(kilo.getByText(/^Estimated: this computer's requests/)).toBeTruthy();
    const claude = within(screen.getByRole("heading", { name: "Claude Code" }).closest("li") as HTMLElement);
    expect(claude.getByText("No usage snapshot yet")).toBeTruthy();
    expect(claude.queryByText(/\d+%/)).toBeNull();
  });

  it("marks an old reading and reads again on Refresh", async () => {
    const core = new FakeCore();
    core.usage = {
      runtimes: [
        runtime("antigravity", "Antigravity", {
          stale: true,
          observed_at: new Date(Date.now() - 3 * HOUR).toISOString(),
          windows: [window("3p-5h", 50, HOUR)],
        }),
      ],
    };
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "CLI usage" }));
    expect(screen.getByText(/Last reported 3h ago/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(core.callsTo("refreshUsage")).toHaveLength(1);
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
