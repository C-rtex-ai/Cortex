import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, errorDto, makeAgent } from "./fakeCore";
import { card, renderApp } from "./renderApp";

describe("Start on the front of the card", () => {
  it("is on the front of a new agent, without flipping the card or opening the console", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    const { user } = await renderApp(core);

    // The orchestrator is the open tab, so the console's own Start is not on screen: this is the only one.
    const start = within(card("alpha")).getByRole("button", { name: "Start" });
    expect(start).toBeEnabled();
    await user.click(start);

    expect(core.callsTo("startAgent")).toEqual([[core.agents[0].agent_id]]);
    await waitFor(() => expect(core.agents[0].state).toBe("READY"));
    // The click did not select the card, nor flip it.
    expect(card("alpha")).not.toHaveAttribute("aria-current");
    expect(screen.queryByRole("group", { name: "alpha details" })).toBeNull();
  });

  it.each(["CREATED", "STOPPED", "FAILED", "CRASHED"] as const)("is offered while the agent is %s", async (state) => {
    await renderApp(new FakeCore({ agents: [makeAgent({ display_name: "alpha", state })] }));
    expect(within(card("alpha")).getByRole("button", { name: "Start" })).toBeEnabled();
  });

  it.each(["STARTING", "READY", "BUSY", "STOPPING"] as const)("is not offered while the agent is %s", async (state) => {
    await renderApp(new FakeCore({ agents: [makeAgent({ display_name: "alpha", state })] }));
    expect(within(card("alpha")).queryByRole("button", { name: "Start" })).toBeNull();
  });

  it("goes away once the agent runs", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    const { user } = await renderApp(core);

    await user.click(within(card("alpha")).getByRole("button", { name: "Start" }));

    await waitFor(() => expect(within(card("alpha")).queryByRole("button", { name: "Start" })).toBeNull());
  });

  it("is disabled while another command of the agent is in flight", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    let release!: () => void;
    core.startAgent = (agentId) =>
      new Promise((resolve) => {
        release = () => resolve(core.snapshot(agentId));
      });
    const { user } = await renderApp(core);

    await user.click(within(card("alpha")).getByRole("button", { name: "Start" }));

    expect(within(card("alpha")).getByRole("button", { name: "Start" })).toBeDisabled();
    await act(async () => release());
  });

  it("shows on the card, in plain words, why a start was refused: nothing is silent when no console is open", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    core.startAgent = async () => {
      throw errorDto("resource.limit_reached", "6 of 6 process slots are in use", {
        remediation: "Raise resources.max_active_processes in config.json.",
        correlation_id: "corr-9",
      });
    };
    const { user } = await renderApp(core);

    await user.click(within(card("alpha")).getByRole("button", { name: "Start" }));

    const front = within(card("alpha"));
    expect(await front.findByText("6 of 6 process slots are in use")).toBeInTheDocument();
    expect(front.getByText("Stop one, then start this agent again.")).toBeInTheDocument();
    expect(card("alpha")).not.toHaveTextContent("resources.max_active_processes");
    expect(card("alpha")).not.toHaveTextContent("resource.limit_reached");
    expect(card("alpha")).not.toHaveTextContent("corr-9");
    // The agent can be started again.
    expect(front.getByRole("button", { name: "Start" })).toBeEnabled();
  });

  it("says what a failed agent needs, in plain words, on its front", async () => {
    const core = new FakeCore({
      agents: [
        makeAgent({
          display_name: "alpha",
          state: "FAILED",
          last_failure: { code: "runtime.not_installed", message: "Claude Code (claude.exe) was not found in PATH" },
        }),
      ],
    });
    await renderApp(core);

    const front = within(card("alpha"));
    expect(front.getByText("The agent CLI is not installed.")).toBeInTheDocument();
    expect(front.getByText("Install it in Runtimes, then start the agent again.")).toBeInTheDocument();
    expect(card("alpha")).not.toHaveTextContent("claude.exe");
    expect(card("alpha")).not.toHaveTextContent("runtime.not_installed");
  });

  it("keeps the code and the Core's words on the back of the card, behind Show details", async () => {
    const core = new FakeCore({
      agents: [
        makeAgent({
          display_name: "alpha",
          state: "FAILED",
          last_failure: { code: "runtime.not_installed", message: "Claude Code (claude.exe) was not found in PATH" },
        }),
      ],
    });
    const { user } = await renderApp(core);
    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));
    const back = within(screen.getByRole("group", { name: "alpha details" }));

    expect(back.getByText("The agent CLI is not installed.")).toBeInTheDocument();
    expect(back.queryByText("runtime.not_installed")).toBeNull();
    await user.click(back.getByRole("button", { name: "Show details" }));
    expect(back.getByText("runtime.not_installed")).toBeInTheDocument();
    expect(back.getByText("Claude Code (claude.exe) was not found in PATH")).toBeInTheDocument();
  });
});
