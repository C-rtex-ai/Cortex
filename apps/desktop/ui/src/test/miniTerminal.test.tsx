import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentState, OutputLineDto } from "../api/types";
import { FakeCore, makeAgent } from "./fakeCore";
import { card, openChat, openPage, renderApp } from "./renderApp";

function lines(...texts: string[]): OutputLineDto[] {
  return texts.map((text, seq) => ({ seq, stream: "stdout", text, at: null }));
}

function miniTerminal(name: string) {
  return within(within(card(name)).getByRole("log", { name: `${name} output` }));
}

describe("Mini-terminal on the card front", () => {
  // The card shows the agent's steps as a structured log (WIT-61): a run of stdout lines is one reply.
  it("shows the Agent's reply as one step, with no shell prompt and nothing to type into", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, lines("line 0", "line 1"));
    await renderApp(core);

    const terminal = miniTerminal("alpha");
    expect(await terminal.findByText(/line 0\s+line 1/)).toBeInTheDocument();
    expect(terminal.queryByText("$")).toBeNull();
    expect(terminal.queryByText("Waiting for its first step")).toBeNull();
    expect(within(card("alpha")).queryByRole("textbox")).toBeNull();
  });

  it.each<[AgentState, boolean]>([
    ["CREATED", false],
    ["STARTING", true],
    ["READY", true],
    ["BUSY", true],
    ["STOPPING", false],
    ["STOPPED", false],
    ["FAILED", false],
    ["CRASHED", false],
  ])("a %s Agent without output says so=%s and never draws a prompt", async (state, shown) => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state })] });
    await renderApp(core);

    const terminal = miniTerminal("alpha");
    await waitFor(() => expect(terminal.queryByText("Waiting for its first step") !== null).toBe(shown));
    expect(terminal.queryByText("$")).toBeNull();
  });

  it("waits for the first step once the Agent becomes live and stops saying it when it stops", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    await renderApp(core);
    expect(miniTerminal("alpha").queryByText("Waiting for its first step")).toBeNull();

    await act(async () => {
      core.transition(alpha.agent_id, "STARTING");
      core.transition(alpha.agent_id, "READY");
    });
    expect(await miniTerminal("alpha").findByText("Waiting for its first step")).toBeInTheDocument();

    await act(async () => {
      core.transition(alpha.agent_id, "STOPPING");
      core.transition(alpha.agent_id, "STOPPED");
    });
    await waitFor(() => expect(miniTerminal("alpha").queryByText("Waiting for its first step")).toBeNull());
  });

  it.each<AgentState>(["STARTING", "READY", "STOPPING"])("reads the output of a %s Agent", async (state) => {
    const alpha = makeAgent({ display_name: "alpha", state });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, lines("hello"));
    await renderApp(core);

    expect(await miniTerminal("alpha").findByText("hello")).toBeInTheDocument();
    expect(core.callsTo("agentOutput")[0]).toEqual([alpha.agent_id, null]);
  });

  it.each<AgentState>(["CREATED", "STOPPED", "FAILED", "CRASHED"])(
    "does not read the output of a %s Agent",
    async (state) => {
      const alpha = makeAgent({ display_name: "alpha", state });
      const core = new FakeCore({ agents: [alpha] });
      core.output.set(alpha.agent_id, lines("buffered in the Core"));
      await renderApp(core);
      await act(async () => {});

      expect(core.callsTo("agentOutput")).toEqual([]);
      expect(miniTerminal("alpha").queryByText("buffered in the Core")).toBeNull();
    },
  );

  it("reads once more when the Agent leaves the live states", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    await renderApp(core);
    await waitFor(() => expect(core.callsTo("agentOutput")).toHaveLength(1));

    core.output.set(alpha.agent_id, lines("last words"));
    await act(async () => core.transition(alpha.agent_id, "STOPPING"));
    await act(async () => core.transition(alpha.agent_id, "STOPPED"));

    expect(await miniTerminal("alpha").findByText("last words")).toBeInTheDocument();
  });

  it("renders the output as text, never as markup", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const hostile = "<img src=x onerror=alert(1)><b>bold</b>";
    core.output.set(alpha.agent_id, lines(hostile));
    await renderApp(core);

    const log = within(card("alpha")).getByRole("log", { name: "alpha output" });
    expect(await within(log).findByText(hostile)).toBeInTheDocument();
    expect(log.querySelector("img, b")).toBeNull();
  });

  it("shows stderr as an error step, apart from the reply", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, [
      { seq: 0, stream: "stdout", text: "compiling", at: null },
      { seq: 1, stream: "stderr", text: "warning: unused variable", at: null },
    ]);
    await renderApp(core);

    const terminal = miniTerminal("alpha");
    const warning = await terminal.findByText("warning: unused variable");
    expect(warning.parentElement).not.toContainElement(terminal.getByText("compiling"));
    expect(warning.parentElement?.querySelector("svg")).not.toBeNull();
  });

  it("shares the Agent's output with its direct chat without repeating lines", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, lines("one", "two"));
    const { user } = await renderApp(core);
    await openChat(user, "alpha");

    const consoleLog = within(await screen.findByRole("log", { name: "Agent output" }));
    // The chat draws the lines of one reply as one paragraph: each line is in it once.
    expect((await consoleLog.findByText(/two/)).textContent).toBe("onetwo");
    await openPage(user, "Agents");
    expect(miniTerminal("alpha").getAllByText(/one\s+two/)).toHaveLength(1);
  });

  it("gives each card its own output", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta] });
    core.output.set(alpha.agent_id, lines("from alpha"));
    core.output.set(beta.agent_id, lines("from beta"));
    await renderApp(core);

    expect(await miniTerminal("alpha").findByText("from alpha")).toBeInTheDocument();
    expect(await miniTerminal("beta").findByText("from beta")).toBeInTheDocument();
    expect(miniTerminal("alpha").queryByText("from beta")).toBeNull();
  });
});
