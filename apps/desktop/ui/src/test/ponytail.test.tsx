import { act, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { PONYTAIL_POLL_MS, formatMinutes } from "../components/PonytailView";
import { FakeCore, errorDto, ponytailRuntime } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

const runtimes = () => within(screen.getByRole("table", { name: "Ponytail per runtime" }));
const row = (name: string) => runtimes().getByRole("row", { name: new RegExp(`^${name}`) });

describe("The Ponytail page (WIT-59, ADR 0058)", () => {
  it("shows each runtime's real state, the level and the band ledger", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Ponytail");

    expect(await screen.findByText("Incomplete")).toBeInTheDocument();
    expect(screen.getByText(/1 of 3 runtimes on this machine · Cortex installs 5\.3\.3 · Level full/)).toBeInTheDocument();
    expect(within(row("Claude Code")).getByText("Running")).toBeInTheDocument();
    expect(within(row("Codex")).getByText("Waiting: trust them in codex /hooks")).toBeInTheDocument();
    expect(within(row("OpenCode")).getByText("Not installed")).toBeInTheDocument();

    const ledger = within(screen.getByRole("region", { name: "Band ledger" }));
    expect(ledger.getByText("1 task · $1.79 · 8 turns · 15.7 min · 4.9M tokens · 48.9k output")).toBeInTheDocument();
    expect(ledger.getByRole("row", { name: /Fix the login retry/ })).toHaveTextContent("passed");
  });

  it("installs for one runtime with the runtime's CLI and shows the result", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Ponytail");

    await user.click(within(await screen.findByRole("row", { name: /^OpenCode/ })).getByRole("button", { name: "Install" }));
    expect(core.callsTo("installPonytail")).toEqual([[["opencode"]]]);
    expect(await screen.findByText(/^Installed\. Start a new session/)).toBeInTheDocument();
    expect(within(row("OpenCode")).queryByRole("button", { name: "Install" })).not.toBeInTheDocument();
  });

  it("offers the manual command where Cortex cannot install, and says an error plainly", async () => {
    const core = new FakeCore();
    core.ponytail.state = "integration_error";
    core.ponytail.runtimes = [
      ponytailRuntime("cursor", "Cursor", { mechanism: "hooks", can_install: false, manual_install: "node ponytail/scripts/cursor-hooks.js install" }),
      ponytailRuntime("claude-code", "Claude Code", { problem: "settings.json is not valid JSON" }),
    ];
    const { user } = await renderApp(core);
    await openPage(user, "Ponytail");

    expect(await screen.findByText("Integration error")).toBeInTheDocument();
    expect(screen.getByText("Cannot read: settings.json is not valid JSON")).toBeInTheDocument();
    expect(screen.getByText("node ponytail/scripts/cursor-hooks.js install")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Install" })).not.toBeInTheDocument();
  });

  it("keeps the buttons off while an install runs", async () => {
    const core = new FakeCore();
    core.ponytail.installing = true;
    const { user } = await renderApp(core);
    await openPage(user, "Ponytail");
    const install = within(await screen.findByRole("row", { name: /^OpenCode/ })).getByRole("button", { name: "Install" });
    expect(install).toBeDisabled();
    expect(install).toHaveAttribute("title", "An install is running");
  });

  it("says why an install was refused", async () => {
    const core = new FakeCore();
    vi.spyOn(core, "installPonytail").mockRejectedValueOnce(errorDto("setup.busy", "An install is already running"));
    const { user } = await renderApp(core);
    await openPage(user, "Ponytail");
    await user.click(within(await screen.findByRole("row", { name: /^OpenCode/ })).getByRole("button", { name: "Install" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("An install is already running");
  });

  it("reads the files again by itself, so a new ledger row appears without a click", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const core = new FakeCore();
      const { user } = await renderApp(core);
      await openPage(user, "Ponytail");
      await screen.findByText("Incomplete");
      const reads = core.callsTo("ponytailStatus").length;
      core.ponytail.ledger.totals.turns = 9;
      await act(async () => {
        await vi.advanceTimersByTimeAsync(PONYTAIL_POLL_MS);
      });
      expect(core.callsTo("ponytailStatus").length).toBeGreaterThan(reads);
      expect(await screen.findByText(/· 9 turns ·/)).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("says when Claude Code has it only in some projects, and offers what the Core says is missing", async () => {
    const core = new FakeCore();
    core.ponytail.runtimes = [
      ponytailRuntime("claude-code", "Claude Code", {
        installed: true,
        enabled: false,
        version: "5.3.3",
        scopes: ["project C:\\work\\app", "user (disabled)"],
      }),
    ];
    const { user } = await renderApp(core);
    await openPage(user, "Ponytail");

    const claude = await screen.findByRole("row", { name: /^Claude Code/ });
    expect(claude).toHaveTextContent("Not on for every project: project C:\\work\\app, user (disabled)");
    await user.click(within(claude).getByRole("button", { name: "Turn on" }));
    expect(core.callsTo("installPonytail")).toEqual([[["claude-code"]]]);
  });

  it("formats agent time in minutes, then hours", () => {
    expect(formatMinutes(15.7)).toBe("15.7 min");
    expect(formatMinutes(159.4)).toBe("2 h 39 min");
  });
});
