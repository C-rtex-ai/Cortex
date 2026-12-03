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
  it("shows the last 9 lines of the Agent output and no shell prompt", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, lines(...Array.from({ length: 12 }, (_, index) => `line ${index}`)));
    await renderApp(core);

    const terminal = miniTerminal("alpha");
    expect(await terminal.findByText("line 11")).toBeInTheDocument();
    for (let index = 3; index <= 11; index += 1) expect(terminal.getByText(`line ${index}`)).toBeInTheDocument();
    for (let index = 0; index <= 2; index += 1) expect(terminal.queryByText(`line ${index}`)).toBeNull();
    // Structured output is not a terminal: no prompt or cursor pretends otherwise.
    expect(terminal.queryByText("$")).toBeNull();
    expect(terminal.queryByText("No output yet")).toBeNull();
    // Input stays in the console: nothing in the card takes keystrokes.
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
    await waitFor(() => expect(terminal.queryByText("No output yet") !== null).toBe(shown));
    expect(terminal.queryByText("$")).toBeNull();
  });

  it("says there is no output yet once the Agent becomes live and stops saying it when it stops", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    await renderApp(core);
    expect(miniTerminal("alpha").queryByText("No output yet")).toBeNull();

    await act(async () => {
      core.transition(alpha.agent_id, "STARTING");
      core.transition(alpha.agent_id, "READY");
    });
    expect(await miniTerminal("alpha").findByText("No output yet")).toBeInTheDocument();

    await act(async () => {
      core.transition(alpha.agent_id, "STOPPING");
      core.transition(alpha.agent_id, "STOPPED");
    });
    await waitFor(() => expect(miniTerminal("alpha").queryByText("No output yet")).toBeNull());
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

  it("marks stderr apart from stdout", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, [
      { seq: 0, stream: "stdout", text: "compiling", at: null },
      { seq: 1, stream: "stderr", text: "warning: unused variable", at: null },
    ]);
    await renderApp(core);

    const terminal = miniTerminal("alpha");
    const warning = await terminal.findByText("warning: unused variable");
    expect(warning.parentElement).toContainElement(terminal.getByText("stderr"));
    expect(terminal.getByText("compiling").parentElement).not.toContainElement(terminal.getByText("stderr"));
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
    expect(miniTerminal("alpha").getAllByText("one")).toHaveLength(1);
    expect(miniTerminal("alpha").getAllByText("two")).toHaveLength(1);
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
