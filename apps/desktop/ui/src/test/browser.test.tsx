import { act, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { BROWSER_POLL_MS } from "../components/BrowserView";
import { FakeCore, errorDto, makeAgent } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

describe("The Browser page (WIT-59, ADR 0058)", () => {
  it("installs the pinned Obscura and never offers another browser", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Browser");

    expect(await screen.findByText("Obscura 0.2.8 is not installed")).toBeInTheDocument();
    expect(screen.getByText(/keeps it only if its SHA-256 matches/)).toBeInTheDocument();
    expect(screen.getByText(/never falls back to another browser/)).toBeInTheDocument();
    expect(screen.getByText("No session is open. The orchestrator opens one with browser_open.")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Install Obscura" }));
    expect(core.callsTo("installBrowser")).toHaveLength(1);
    expect(await screen.findByText("Obscura 0.2.8 installed")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Install Obscura" })).not.toBeInTheDocument();
  });

  it("lists the open sessions with their agent and closes one", async () => {
    const core = new FakeCore();
    const orchestrator = makeAgent({ agent_id: "agt_orch", display_name: "Planner" });
    core.agents = [orchestrator];
    core.obscura.install.installed = true;
    core.obscura.sessions = [
      {
        session_id: "proc_1",
        agent_id: "agt_orch",
        pid: 4242,
        started_at: Date.UTC(2026, 11, 2, 12, 0, 0),
        last_used_at: Date.UTC(2026, 11, 2, 12, 1, 0),
        url: "https://example.com/docs",
        calls: 3,
      },
    ];
    const { user } = await renderApp(core);
    await openPage(user, "Browser");

    const table = within(await screen.findByRole("table", { name: "Browser sessions" }));
    const session = table.getByRole("row", { name: /^Planner/ });
    expect(session).toHaveTextContent("https://example.com/docs");
    expect(session).toHaveTextContent("4242");

    await user.click(within(session).getByRole("button", { name: "Close the session of Planner" }));
    expect(core.callsTo("closeBrowserSession")).toEqual([["proc_1"]]);
    expect(await screen.findByText(/No session is open/)).toBeInTheDocument();
  });

  it("shows the download's progress, then a failed install's reason", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const core = new FakeCore();
      core.obscura.installing = true;
      core.obscura.task = { state: "downloading", done_bytes: 10 * 1_048_576, total_bytes: 72738380, message: null };
      const { user } = await renderApp(core);
      await openPage(user, "Browser");
      expect(await screen.findByRole("status")).toHaveTextContent("Downloading 10.0 MB of 69.4 MB…");
      expect(screen.getByRole("button", { name: "Install Obscura" })).toBeDisabled();

      core.obscura.installing = false;
      core.obscura.task = {
        state: "failed",
        done_bytes: 0,
        total_bytes: 72738380,
        message: "Obscura could not be installed: the download is not the archive Cortex expects",
      };
      await act(async () => {
        await vi.advanceTimersByTimeAsync(BROWSER_POLL_MS);
      });
      expect(await screen.findByText(/Install failed: Obscura could not be installed/)).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Install Obscura" })).toBeEnabled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("says why an install was refused", async () => {
    const core = new FakeCore();
    vi.spyOn(core, "installBrowser").mockRejectedValueOnce(errorDto("setup.busy", "An install is already running"));
    const { user } = await renderApp(core);
    await openPage(user, "Browser");
    await user.click(await screen.findByRole("button", { name: "Install Obscura" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("An install is already running");
  });
});
