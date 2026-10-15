import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent, makeProject } from "./fakeCore";
import { card, renderApp } from "./renderApp";

const orchestrator = () => within(screen.getByRole("complementary", { name: "Orchestrator" }));
const agentConsole = () => within(screen.getByRole("complementary", { name: "Agent console" }));
const tab = (name: "Orchestrator" | "Console") => screen.getByRole("tab", { name });

describe("Right panel: Orchestrator", () => {
  it("is open by default on the Orchestrator, which is ready and has no messages", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    await renderApp(core);

    const panel = orchestrator();
    expect(tab("Orchestrator")).toHaveAttribute("aria-selected", "true");
    expect(tab("Console")).toHaveAttribute("aria-selected", "false");
    expect(await panel.findByText("ready")).toBeInTheDocument();
    expect(panel.queryByText("unavailable")).toBeNull();
    // The empty state is all the list holds: the design's sample conversation never reaches the product.
    const list = panel.getByRole("log", { name: "Orchestrator messages" });
    expect(await within(list).findByText("No instructions yet. Describe a task below.")).toBeInTheDocument();
    expect(list).toHaveTextContent(/^No instructions yet. Describe a task below.$/);
    expect(screen.queryByText(/Overall progress/)).toBeNull();
    expect(screen.queryByText(/Queued./)).toBeNull();
  });

  it("has the instruction field and Send of the design; Send waits for an instruction", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    const panel = orchestrator();
    // The workspace has exactly one project, so the field is usable without selecting an Agent.
    const field = panel.getByRole("textbox", { name: "Instruction for the orchestrator" });
    expect(field).toBeEnabled();
    expect(field).toHaveAttribute("placeholder", "Instruct the orchestrator");
    expect(field).toHaveAttribute("rows", "3");
    expect(panel.getByText("Enter to send")).toBeInTheDocument();
    const send = panel.getByRole("button", { name: "Send" });
    expect(send).toBeDisabled();
    expect(send).toHaveAttribute("title", "Type an instruction first");

    await user.type(field, "Pause alpha after this step");
    expect(send).toBeEnabled();
    expect(send).not.toHaveAttribute("title");
  });

  it("disables the field with the reason while the project is ambiguous, and enables it with a selected Agent", async () => {
    const alpha = makeAgent({ display_name: "alpha", project_id: "project-2" });
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "other" })],
      agents: [alpha],
    });
    const { user } = await renderApp(core);

    const panel = orchestrator();
    const field = panel.getByRole("textbox", { name: "Instruction for the orchestrator" });
    expect(field).toBeDisabled();
    expect(field).toHaveAttribute("title", "Select an agent to choose the project of the task");
    expect(panel.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(panel.getByRole("button", { name: "Send" })).toHaveAttribute(
      "title",
      "Select an agent to choose the project of the task",
    );

    await user.click(card("alpha"));
    expect(panel.getByRole("textbox", { name: "Instruction for the orchestrator" })).toBeEnabled();
  });

  it("shows the workspace as context while the project is ambiguous and follows the selected Agent's project", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const beta = makeAgent({ display_name: "beta", project_id: "project-2" });
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "other" })],
      agents: [alpha, beta],
    });
    const { user } = await renderApp(core);
    expect(orchestrator().getByText("context: workspace")).toBeInTheDocument();

    await user.click(card("alpha"));
    expect(orchestrator().getByText("context: project cortex")).toBeInTheDocument();
    // Selecting an Agent does not switch the tab.
    expect(tab("Orchestrator")).toHaveAttribute("aria-selected", "true");

    await user.click(card("beta"));
    expect(orchestrator().getByText("context: project other")).toBeInTheDocument();
  });
});

describe("Right panel: Console tab", () => {
  it("shows the console of the selected Agent in place of the Orchestrator", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    await user.click(tab("Console"));
    expect(tab("Console")).toHaveAttribute("aria-selected", "true");
    expect(screen.queryByRole("complementary", { name: "Orchestrator" })).toBeNull();
    expect(agentConsole().getByRole("heading", { name: "alpha" })).toBeInTheDocument();
    expect(agentConsole().getByText("CREATED")).toBeInTheDocument();
  });

  it("asks to select an Agent when none is selected", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);
    await user.click(tab("Console"));
    expect(agentConsole().getByText("Select an agent.")).toBeInTheDocument();
    // The Orchestrator's status belongs to its own tab.
    expect(screen.queryByText("unavailable")).toBeNull();
  });

  it("starts, sends to and stops the selected Agent from the tab", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));
    await user.click(tab("Console"));

    await user.click(agentConsole().getByRole("button", { name: "Start" }));
    await waitFor(() => expect(within(card("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument());
    expect(core.callsTo("startAgent")).toEqual([[alpha.agent_id]]);

    await user.type(agentConsole().getByRole("textbox", { name: "Instruction for alpha" }), "hello{Enter}");
    expect(core.callsTo("sendToAgent")).toEqual([[alpha.agent_id, "hello"]]);

    await user.click(agentConsole().getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(within(card("alpha")).getByRole("img", { name: "STOPPED" })).toBeInTheDocument());
    expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]);
  });

  it("follows the selection while the tab stays", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" }), makeAgent({ display_name: "beta" })] });
    const { user } = await renderApp(core, { tab: "console" });

    await user.click(card("alpha"));
    expect(agentConsole().getByRole("heading", { name: "alpha" })).toBeInTheDocument();
    await user.click(card("beta"));
    expect(agentConsole().getByRole("heading", { name: "beta" })).toBeInTheDocument();
    expect(tab("Console")).toHaveAttribute("aria-selected", "true");
  });
});

describe("Right panel: tabs and visibility", () => {
  it("names the header toggle after the active tab and hides and shows the panel", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Hide orchestrator" }));
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.queryByRole("tab")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show orchestrator" }));
    expect(screen.getByRole("complementary", { name: "Orchestrator" })).toBeInTheDocument();

    await user.click(tab("Console"));
    expect(screen.queryByRole("button", { name: /orchestrator$/ })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Hide console" }));
    expect(screen.queryByRole("complementary")).toBeNull();
    // The tab survives the panel being hidden.
    await user.click(screen.getByRole("button", { name: "Show console" }));
    expect(screen.getByRole("complementary", { name: "Agent console" })).toBeInTheDocument();
    expect(tab("Console")).toHaveAttribute("aria-selected", "true");
  });

  it("keeps the chosen tab and the visibility when moving between Agents and Processes", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);
    await user.click(tab("Console"));

    await user.click(screen.getByRole("button", { name: "Processes" }));
    expect(screen.getByRole("heading", { name: "Processes" })).toBeInTheDocument();
    expect(tab("Console")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("button", { name: "Hide console" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Hide console" }));
    await user.click(screen.getByRole("button", { name: "Agents" }));
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.getByRole("button", { name: "Show console" })).toBeInTheDocument();
  });

  it("moves between the tabs with the arrow keys, Home and End", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    tab("Orchestrator").focus();
    await user.keyboard("{ArrowRight}");
    expect(tab("Console")).toHaveAttribute("aria-selected", "true");
    expect(tab("Console")).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    expect(tab("Orchestrator")).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{End}");
    expect(tab("Console")).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{Home}");
    expect(tab("Orchestrator")).toHaveFocus();
    // Only the selected tab is in the tab order.
    expect(tab("Console")).toHaveAttribute("tabindex", "-1");
  });

  it("reads the selected Agent's output for the console only while its tab is open", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));
    await act(async () => {});

    // Without the Console tab nothing reads the selected Agent's output (an idle card does not either).
    expect(core.callsTo("agentOutput")).toEqual([]);
    await user.click(tab("Console"));
    await waitFor(() => expect(core.callsTo("agentOutput")).toHaveLength(1));
  });
});
