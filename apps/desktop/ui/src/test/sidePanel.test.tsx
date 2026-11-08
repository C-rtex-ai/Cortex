import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent } from "./fakeCore";
import { card, renderApp } from "./renderApp";

const agentConsole = () => within(screen.getByRole("complementary", { name: "Agent console" }));

describe("Right panel: the console", () => {
  it("is open by default, with no tabs, and asks to select an agent", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    await renderApp(core);

    expect(agentConsole().getByText("Select an agent.")).toBeInTheDocument();
    expect(screen.queryByRole("tab")).toBeNull();
    // The Orchestrator has no panel of its own any more.
    expect(screen.queryByRole("complementary", { name: "Orchestrator" })).toBeNull();
  });

  it("has the instruction field and Send of the selected agent, and Send waits for text", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    const panel = agentConsole();
    const field = panel.getByRole("textbox", { name: "Instruction for alpha" });
    expect(field).toBeEnabled();
    expect(field).toHaveAttribute("rows", "3");
    expect(panel.getByText("Enter to send")).toBeInTheDocument();
    const send = panel.getByRole("button", { name: "Send" });
    expect(send).toBeDisabled();
    expect(send).toHaveAttribute("title", "Type an instruction first");

    await user.type(field, "Pause alpha after this step");
    expect(send).toBeEnabled();
    expect(send).not.toHaveAttribute("title");
  });

  it("keeps the instruction field off, with the reason, until an agent is selected", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);

    const panel = agentConsole();
    const field = panel.getByRole("textbox", { name: "Instruction" });
    expect(field).toBeDisabled();
    expect(field).toHaveAttribute("title", "Select an agent first");
    expect(panel.getByRole("button", { name: "Send" })).toBeDisabled();

    await user.click(card("alpha"));
    expect(panel.getByRole("textbox", { name: "Instruction for alpha" })).toBeEnabled();
  });

  it("names the workspace as context with no agent and the selected agent otherwise", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" }), makeAgent({ display_name: "beta" })] });
    const { user } = await renderApp(core);
    expect(agentConsole().getByText("context: workspace")).toBeInTheDocument();

    await user.click(card("alpha"));
    expect(agentConsole().getByText(/^context: alpha \(/)).toBeInTheDocument();
    await user.click(card("beta"));
    expect(agentConsole().getByText(/^context: beta \(/)).toBeInTheDocument();
  });

  it("opens the Tasks screen from New task", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    await user.click(agentConsole().getByRole("button", { name: "New task" }));

    expect(await screen.findByRole("heading", { name: "Tasks" })).toBeInTheDocument();
    // The console stays beside the screen.
    expect(screen.getByRole("complementary", { name: "Agent console" })).toBeInTheDocument();
  });

  it("shows the console of the selected Agent", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    expect(agentConsole().getByRole("heading", { name: "alpha" })).toBeInTheDocument();
    expect(agentConsole().getByText("CREATED")).toBeInTheDocument();
  });

  it("starts, sends to and stops the selected Agent", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    await user.click(agentConsole().getByRole("button", { name: "Start" }));
    await waitFor(() => expect(within(card("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument());
    expect(core.callsTo("startAgent")).toEqual([[alpha.agent_id]]);

    await user.type(agentConsole().getByRole("textbox", { name: "Instruction for alpha" }), "hello{Enter}");
    expect(core.callsTo("sendToAgent")).toEqual([[alpha.agent_id, "hello"]]);

    await user.click(agentConsole().getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(within(card("alpha")).getByRole("img", { name: "STOPPED" })).toBeInTheDocument());
    expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]);
  });

  it("follows the selection", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" }), makeAgent({ display_name: "beta" })] });
    const { user } = await renderApp(core);

    await user.click(card("alpha"));
    expect(agentConsole().getByRole("heading", { name: "alpha" })).toBeInTheDocument();
    await user.click(card("beta"));
    expect(agentConsole().getByRole("heading", { name: "beta" })).toBeInTheDocument();
  });
});

describe("Right panel: visibility", () => {
  it("hides and shows the panel from the header toggle", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Hide console" }));
    expect(screen.queryByRole("complementary")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show console" }));
    expect(screen.getByRole("complementary", { name: "Agent console" })).toBeInTheDocument();
  });

  it("keeps the visibility when moving between Agents and Processes", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Processes" }));
    expect(screen.getByRole("heading", { name: "Processes" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Hide console" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Hide console" }));
    await user.click(screen.getByRole("button", { name: "Agents" }));
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.getByRole("button", { name: "Show console" })).toBeInTheDocument();
  });

  it("reads the selected Agent's output for the console only while the panel is open", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(screen.getByRole("button", { name: "Hide console" }));
    await user.click(card("alpha"));
    await act(async () => {});

    // With the panel hidden nothing reads the selected Agent's output (an idle card does not either).
    expect(core.callsTo("agentOutput")).toEqual([]);
    await user.click(screen.getByRole("button", { name: "Show console" }));
    await waitFor(() => expect(core.callsTo("agentOutput")).toHaveLength(1));
  });
});
