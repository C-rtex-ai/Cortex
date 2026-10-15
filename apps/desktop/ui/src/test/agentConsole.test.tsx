import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentState } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent, makeProject } from "./fakeCore";
import { card, renderApp } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

async function selectAgent(user: User, name: string) {
  await user.click(card(name));
  return screen.getByRole("complementary", { name: "Agent console" });
}

describe("Agent console", () => {
  it("asks to select an Agent when none is selected", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    await renderApp(core, { tab: "console" });
    expect(within(screen.getByRole("complementary", { name: "Agent console" })).getByText("Select an agent.")).toBeInTheDocument();
  });

  it("shows the selected Agent: name, state, runtime and project, context and hint", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ projects: [makeProject({ name: "cortex" })], agents: [alpha] });
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));

    expect(panel.getByRole("heading", { name: "alpha" })).toBeInTheDocument();
    expect(panel.getByText("READY")).toBeInTheDocument();
    expect(panel.getByText("Claude Code · cortex")).toBeInTheDocument();
    expect(panel.getByText(`context: alpha (${alpha.agent_id.slice(-8)})`)).toBeInTheDocument();
    expect(panel.getByText("Enter to send")).toBeInTheDocument();
    expect(panel.getByPlaceholderText("Send an instruction to alpha")).toBeEnabled();
  });

  it.each<[AgentState, boolean, boolean, boolean, boolean]>([
    ["CREATED", true, false, false, false],
    ["STARTING", false, true, false, false],
    ["READY", false, true, true, true],
    ["BUSY", false, true, true, false],
    ["STOPPING", false, false, false, false],
    ["STOPPED", true, false, true, false],
    ["FAILED", true, false, true, false],
    ["CRASHED", true, false, true, false],
  ])("in %s enables Start=%s, Stop=%s, Restart=%s and the instruction box=%s", async (state, start, stop, restart, send) => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state })] });
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));

    expect(panel.getByRole("button", { name: "Start" }).hasAttribute("disabled")).toBe(!start);
    expect(panel.getByRole("button", { name: "Stop" }).hasAttribute("disabled")).toBe(!stop);
    expect(panel.getByRole("button", { name: "Restart" }).hasAttribute("disabled")).toBe(!restart);
    expect(panel.getByRole("textbox", { name: "Instruction for alpha" }).hasAttribute("disabled")).toBe(!send);
    expect(panel.getByRole("button", { name: "Send" })).toBeDisabled();
  });

  it("explains why an action is unavailable and tells a non-READY Agent to start", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));

    expect(panel.getByRole("button", { name: "Stop" })).toHaveAttribute("title", "Cannot stop an agent that is STOPPED");
    expect(panel.getByRole("button", { name: "Send" })).toHaveAttribute("title", "Start the agent to send instructions");
    expect(panel.getByPlaceholderText("Start the agent to send instructions")).toBeDisabled();
  });

  it("sends with Enter, keeps Shift+Enter as a new line, and clears the box only after success", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const answer = deferred<void>();
    core.sendToAgent = async (agentId, input) => {
      core.calls.push({ method: "sendToAgent", args: [agentId, input] });
      return answer.promise;
    };
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));
    const box = panel.getByRole("textbox", { name: "Instruction for alpha" });

    await user.type(box, "first line{Shift>}{Enter}{/Shift}second line");
    expect(box).toHaveValue("first line\nsecond line");
    expect(core.callsTo("sendToAgent")).toEqual([]);

    await user.keyboard("{Enter}");
    expect(core.callsTo("sendToAgent")).toEqual([[alpha.agent_id, "first line\nsecond line"]]);
    expect(box).toHaveValue("first line\nsecond line");
    expect(panel.getByRole("button", { name: "Send" })).toBeDisabled();

    await act(async () => answer.resolve());
    await waitFor(() => expect(box).toHaveValue(""));
  });

  it("does not send an empty or whitespace-only instruction", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));
    const box = panel.getByRole("textbox", { name: "Instruction for alpha" });

    await user.type(box, "   {Enter}");
    expect(panel.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(core.callsTo("sendToAgent")).toEqual([]);
  });

  it("sends with the Send button too", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));

    await user.type(panel.getByRole("textbox", { name: "Instruction for alpha" }), "run the tests");
    await user.click(panel.getByRole("button", { name: "Send" }));
    expect(core.callsTo("sendToAgent")).toEqual([[alpha.agent_id, "run the tests"]]);
  });

  it("keeps the text and shows the Core error when the send fails", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    core.sendToAgent = async () => {
      throw errorDto("agent.not_ready", "The agent cannot take input", {
        remediation: "Wait for READY.",
        correlation_id: "corr-5",
      });
    };
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));
    const box = panel.getByRole("textbox", { name: "Instruction for alpha" });

    await user.type(box, "do it{Enter}");
    const notice = await panel.findByRole("alert");
    expect(notice).toHaveTextContent("The agent cannot take input");
    expect(notice).toHaveTextContent("Wait for READY.");
    expect(notice).toHaveTextContent("agent.not_ready");
    expect(notice).toHaveTextContent("corr-5");
    expect(box).toHaveValue("do it");
  });

  it("keeps a separate draft for each Agent", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "READY" }), makeAgent({ display_name: "beta", state: "READY" })],
    });
    const { user } = await renderApp(core, { tab: "console" });
    await selectAgent(user, "alpha");
    await user.type(screen.getByRole("textbox", { name: "Instruction for alpha" }), "for alpha");
    await selectAgent(user, "beta");
    expect(screen.getByRole("textbox", { name: "Instruction for beta" })).toHaveValue("");
    await selectAgent(user, "alpha");
    expect(screen.getByRole("textbox", { name: "Instruction for alpha" })).toHaveValue("for alpha");
  });

  it("keeps the draft across a switch to the Orchestrator tab and back", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core, { tab: "console" });
    await selectAgent(user, "alpha");
    await user.type(screen.getByRole("textbox", { name: "Instruction for alpha" }), "half typed");

    await user.click(screen.getByRole("tab", { name: "Orchestrator" }));
    await user.click(screen.getByRole("tab", { name: "Console" }));

    expect(screen.getByRole("textbox", { name: "Instruction for alpha" })).toHaveValue("half typed");
  });

  it("shows the output with stderr marked apart from stdout", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, [
      { seq: 0, stream: "stdout", text: "compiling" },
      { seq: 1, stream: "stderr", text: "warning: unused variable" },
    ]);
    const { user } = await renderApp(core, { tab: "console" });
    await selectAgent(user, "alpha");

    const log = await screen.findByRole("log", { name: "Agent output" });
    expect(await within(log).findByText("compiling")).toBeInTheDocument();
    expect(within(log).getByText("warning: unused variable")).toBeInTheDocument();
    expect(within(log).getAllByText("stderr")).toHaveLength(1);
    expect(within(log).getByText("warning: unused variable").parentElement).toContainElement(
      within(log).getByText("stderr"),
    );
    expect(within(log).getByText("compiling").parentElement).not.toContainElement(within(log).getByText("stderr"));
  });

  it("tells the user when earlier output was dropped", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    core.agentOutput = async () => ({ lines: [{ seq: 40, stream: "stdout", text: "tail" }], dropped: 40 });
    const { user } = await renderApp(core, { tab: "console" });
    await selectAgent(user, "alpha");

    const log = await screen.findByRole("log", { name: "Agent output" });
    expect(await within(log).findByText("40 earlier lines were dropped")).toBeInTheDocument();
    expect(within(log).getByText("tail")).toBeInTheDocument();
  });

  it("has an empty state for each situation", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "READY" }), makeAgent({ display_name: "beta", state: "STOPPED" })],
    });
    const { user } = await renderApp(core, { tab: "console" });
    await selectAgent(user, "alpha");
    expect(await screen.findByText("No output yet.")).toBeInTheDocument();
    await selectAgent(user, "beta");
    expect(await screen.findByText("Start the agent to see its output.")).toBeInTheDocument();
  });

  it("shows the persisted last failure of a FAILED Agent", async () => {
    const core = new FakeCore({
      agents: [
        makeAgent({
          display_name: "alpha",
          state: "CRASHED",
          last_failure: { code: "agent.crashed", message: "process exited unexpectedly" },
        }),
      ],
    });
    const { user } = await renderApp(core, { tab: "console" });
    const panel = within(await selectAgent(user, "alpha"));

    const notice = panel.getByRole("alert");
    expect(notice).toHaveTextContent("process exited unexpectedly");
    expect(notice).toHaveTextContent("agent.crashed");
  });

  it("hides and shows the console from the header, keeping the selection", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core, { tab: "console" });
    await selectAgent(user, "alpha");

    await user.click(screen.getByRole("button", { name: "Hide console" }));
    expect(screen.queryByRole("complementary", { name: "Agent console" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show console" }));
    expect(within(screen.getByRole("complementary", { name: "Agent console" })).getByRole("heading", { name: "alpha" })).toBeInTheDocument();
  });
});
