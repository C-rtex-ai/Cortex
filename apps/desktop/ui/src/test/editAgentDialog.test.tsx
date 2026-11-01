import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentState, InteractionMode } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent } from "./fakeCore";
import { card, renderApp } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

async function openBack(user: User, name: string) {
  await user.click(within(card(name)).getByRole("button", { name: "Stats" }));
  return within(screen.getByRole("group", { name: `${name} details` }));
}

async function openDialog(user: User, name: string) {
  const back = await openBack(user, name);
  await user.click(back.getByRole("button", { name: "Edit" }));
  return within(screen.getByRole("dialog", { name: "Edit agent" }));
}

/** The front is hidden from the accessibility tree while the card is flipped, so it is found by its label. */
function front(name: string) {
  return within(document.querySelector<HTMLElement>(`[aria-label="${name}"]`)!);
}

function interactionRow(back: ReturnType<typeof within>) {
  return within(back.getByText("interaction").parentElement as HTMLElement);
}

function agentIn(state: AgentState, interaction: InteractionMode = "structured") {
  return makeAgent({ display_name: "alpha", state, interaction });
}

describe("Edit button on the back of the card", () => {
  it.each<[AgentState, boolean]>([
    ["CREATED", true],
    ["STARTING", false],
    ["READY", false],
    ["BUSY", false],
    ["STOPPING", false],
    ["STOPPED", true],
    ["FAILED", true],
    ["CRASHED", true],
  ])("in %s is enabled=%s, and says how to enable it when it is not", async (state, enabled) => {
    const core = new FakeCore({ agents: [agentIn(state)] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    const edit = back.getByRole("button", { name: "Edit" });
    expect(edit.hasAttribute("disabled")).toBe(!enabled);
    if (enabled) expect(edit).not.toHaveAttribute("title");
    else expect(edit).toHaveAttribute("title", "Stop the agent to edit it.");
  });
});

describe("Edit agent dialog", () => {
  it("shows the name read-only and the current mode, and saves nothing until the mode changes", async () => {
    const core = new FakeCore({ agents: [agentIn("STOPPED")] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user, "alpha");

    expect(screen.getByRole("dialog", { name: "Edit agent" })).toHaveAttribute("aria-modal", "true");
    const name = dialog.getByRole("textbox", { name: "Name" });
    expect(name).toHaveValue("alpha");
    expect(name).toHaveAttribute("readonly");
    const interaction = dialog.getByRole("combobox", { name: "Interaction" });
    expect(interaction).toHaveValue("structured");
    expect(interaction).toHaveFocus();
    expect(within(interaction).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Structured",
      "Terminal",
    ]);
    expect(dialog.getByText(/^A console in the right panel/)).toBeInTheDocument();
    expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();

    await user.selectOptions(interaction, "Terminal");
    expect(dialog.getByText(/^The runtime's own terminal in the agent's card/)).toBeInTheDocument();
    expect(dialog.getByRole("button", { name: "Save" })).toBeEnabled();
    await user.selectOptions(interaction, "Structured");
    expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(core.callsTo("updateAgentConfig")).toEqual([]);
  });

  // QUAL-004: the model of an existing agent can be changed, and back to the default.
  it("changes the model and sends it only when it changed", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED", config: { model: "sonnet" } });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user, "alpha");
    const model = dialog.getByRole("combobox", { name: "Model" });
    await waitFor(() => expect(model).toBeEnabled());
    expect(model).toHaveValue("sonnet");

    await user.selectOptions(model, "haiku");
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(core.callsTo("updateAgentConfig")).toEqual([
        [alpha.agent_id, { interaction: "structured", model: "haiku" }],
      ]),
    );
    expect(core.agents[0].config.model).toBe("haiku");

    // The card is still turned to its back after a save.
    const back = within(screen.getByRole("group", { name: "alpha details" }));
    await user.click(back.getByRole("button", { name: "Edit" }));
    const again = within(screen.getByRole("dialog", { name: "Edit agent" }));
    const reopened = again.getByRole("combobox", { name: "Model" });
    await waitFor(() => expect(reopened).toBeEnabled());
    await user.selectOptions(reopened, "Default");
    await user.click(again.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(core.agents[0].config.model).toBeUndefined());
  });

  it("offers Terminal only when the agent's runtime has an interactive terminal", async () => {
    const plain = makeAgent({ display_name: "beta", runtime_id: "plain", state: "CREATED" });
    const core = new FakeCore({ agents: [agentIn("CREATED"), plain] });
    core.runtimes.push({
      runtime_id: "plain",
      display_name: "Plain CLI",
      model_hint: null,
      capabilities: ["interrupt", "streaming", "turn_completion"],
      health: "available",
    });
    const { user } = await renderApp(core);

    const withTerminal = await openDialog(user, "alpha");
    const claudeCode = withTerminal.getByRole("option", { name: "Terminal" });
    expect(claudeCode).toBeEnabled();
    expect(claudeCode).not.toHaveAttribute("title");
    await user.click(withTerminal.getByRole("button", { name: "Cancel" }));

    const without = await openDialog(user, "beta");
    const option = without.getByRole("option", { name: "Terminal" });
    expect(option).toBeDisabled();
    expect(option).toHaveAttribute("title", "Plain CLI has no interactive terminal.");
    expect(without.getByRole("option", { name: "Structured" })).toBeEnabled();
  });

  it("saves Terminal for a Codex or an OpenCode agent, whose runtimes declare an interactive terminal too", async () => {
    const codex = makeAgent({ display_name: "beta", runtime_id: "codex", state: "STOPPED" });
    const opencode = makeAgent({ display_name: "gamma", runtime_id: "opencode", state: "STOPPED" });
    const core = new FakeCore({ agents: [codex, opencode] });
    core.runtimes.push(
      {
        runtime_id: "codex",
        display_name: "Codex",
        model_hint: null,
        capabilities: ["interactive_terminal", "interrupt", "streaming", "turn_completion"],
        health: "available",
      },
      {
        runtime_id: "opencode",
        display_name: "OpenCode",
        model_hint: null,
        capabilities: ["interactive_terminal", "interrupt", "streaming", "turn_completion"],
        health: "available",
      },
    );
    const { user } = await renderApp(core);

    for (const agent of [codex, opencode]) {
      const dialog = await openDialog(user, agent.display_name);
      expect(dialog.getByRole("option", { name: "Terminal" })).toBeEnabled();
      await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Terminal");
      await user.click(dialog.getByRole("button", { name: "Save" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    }

    expect(core.callsTo("updateAgentConfig")).toEqual([
      [codex.agent_id, { interaction: "terminal" }],
      [opencode.agent_id, { interaction: "terminal" }],
    ]);
  });

  it("saves the mode, closes, and shows it on the front line and the back row of the card", async () => {
    const alpha = agentIn("STOPPED");
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");
    await user.click(back.getByRole("button", { name: "Edit" }));
    const dialog = within(screen.getByRole("dialog", { name: "Edit agent" }));

    await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Terminal");
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("updateAgentConfig")).toEqual([[alpha.agent_id, { interaction: "terminal" }]]);
    expect(core.agents[0].interaction).toBe("terminal");
    expect(interactionRow(back).getByText("terminal")).toBeInTheDocument();
    expect(front("alpha").getByText("STOPPED · Claude Code · cortex · terminal")).toBeInTheDocument();
    // The slot of the card is now the terminal's, not the mini-terminal's.
    expect(front("alpha").getByText("Start the agent to open its terminal.")).toBeInTheDocument();
    expect(front("alpha").queryByRole("log", { hidden: true })).toBeNull();
    expect(back.getByRole("button", { name: "Edit" })).toHaveFocus();
  });

  it("switches a terminal agent back to structured", async () => {
    const alpha = agentIn("CRASHED", "terminal");
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");
    await user.click(back.getByRole("button", { name: "Edit" }));
    const dialog = within(screen.getByRole("dialog", { name: "Edit agent" }));
    expect(dialog.getByRole("combobox", { name: "Interaction" })).toHaveValue("terminal");

    await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Structured");
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("updateAgentConfig")).toEqual([[alpha.agent_id, { interaction: "structured" }]]);
    expect(front("alpha").getByText("CRASHED · Claude Code · cortex · structured")).toBeInTheDocument();
    expect(front("alpha").getByRole("log", { name: "alpha output", hidden: true })).toBeInTheDocument();
  });

  it("disables Save and Cancel while the Core answers, then closes", async () => {
    const core = new FakeCore({ agents: [agentIn("CREATED")] });
    const slow = deferred<Awaited<ReturnType<FakeCore["updateAgentConfig"]>>>();
    core.updateAgentConfig = () => slow.promise;
    const { user } = await renderApp(core);
    const dialog = await openDialog(user, "alpha");
    await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Terminal");

    await user.click(dialog.getByRole("button", { name: "Save" }));

    expect(dialog.getByRole("button", { name: "Saving…" })).toBeDisabled();
    expect(dialog.getByRole("button", { name: "Cancel" })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog", { name: "Edit agent" })).toBeInTheDocument();

    await act(async () => slow.resolve({ ...core.agents[0], interaction: "terminal", updated_at: "2099-01-01T00:00:00.000Z" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("shows the Core's error in the dialog as it is, keeps it open and lets the user try again", async () => {
    const core = new FakeCore({ agents: [agentIn("STOPPED")] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user, "alpha");
    await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Terminal");
    // The Agent is started elsewhere while the dialog is open: the Core refuses the change.
    await act(async () => core.transition(core.agents[0].agent_id, "STARTING"));

    await user.click(dialog.getByRole("button", { name: "Save" }));

    const notice = await dialog.findByRole("status");
    expect(notice).toHaveTextContent("The agent is not in a state that allows that.");
    expect(notice).toHaveTextContent("Stop the agent first.");
    expect(notice).not.toHaveTextContent("STARTING");
    expect(notice).not.toHaveTextContent("agent.state_conflict");
    await user.click(dialog.getByRole("button", { name: "Show details" }));
    expect(notice).toHaveTextContent("is STARTING");
    expect(notice).toHaveTextContent("agent.state_conflict");
    expect(core.agents[0].interaction).toBe("structured");
    expect(dialog.getByRole("button", { name: "Save" })).toBeEnabled();
    expect(dialog.getByRole("button", { name: "Cancel" })).toBeEnabled();

    await user.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows an error that is not a conflict as an alert, and clears it on the next attempt", async () => {
    const core = new FakeCore({ agents: [agentIn("CREATED")] });
    core.updateAgentConfig = async () => {
      throw errorDto("runtime.capability_missing", "Claude Code has no interactive terminal", {
        remediation: "Use the structured interaction mode.",
      });
    };
    const { user } = await renderApp(core);
    const dialog = await openDialog(user, "alpha");
    await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Terminal");

    await user.click(dialog.getByRole("button", { name: "Save" }));

    const alert = await dialog.findByRole("alert");
    expect(alert).toHaveTextContent("Claude Code has no interactive terminal");
    expect(alert).toHaveTextContent("Use the structured interaction mode.");
    expect(alert).not.toHaveTextContent("runtime.capability_missing");
    await user.click(dialog.getByRole("button", { name: "Show details" }));
    expect(alert).toHaveTextContent("runtime.capability_missing");

    const slow = deferred<Awaited<ReturnType<FakeCore["updateAgentConfig"]>>>();
    core.updateAgentConfig = () => slow.promise;
    await user.click(dialog.getByRole("button", { name: "Save" }));
    expect(dialog.queryByRole("alert")).toBeNull();
    await act(async () => slow.reject(errorDto("agent.not_found", "gone")));
  });

  it("neither selects nor flips the card when the dialog or its buttons are clicked", async () => {
    const core = new FakeCore({ agents: [agentIn("STOPPED")] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");
    const backCard = screen.getByRole("group", { name: "alpha details" });
    expect(backCard).not.toHaveAttribute("aria-current");

    await user.click(back.getByRole("button", { name: "Edit" }));
    const dialog = screen.getByRole("dialog", { name: "Edit agent" });
    // It lives in document.body, outside the card, whose flip transform would anchor and clip it.
    expect(dialog.closest('[aria-label="alpha details"]')).toBeNull();
    expect(dialog.parentElement?.parentElement).toBe(document.body);
    await user.click(within(dialog).getByRole("heading", { name: "Edit agent" }));
    await user.click(within(dialog).getByRole("textbox", { name: "Name" }));
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(backCard).not.toHaveAttribute("aria-current");
    expect(backCard).not.toHaveAttribute("aria-hidden", "true");
    expect(document.querySelector('[aria-label="alpha"]')).toHaveAttribute("aria-hidden", "true");
    expect(core.callsTo("updateAgentConfig")).toEqual([]);
  });

  it("closes on Escape and gives the focus back to Edit", async () => {
    const core = new FakeCore({ agents: [agentIn("STOPPED")] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");
    await user.click(back.getByRole("button", { name: "Edit" }));
    expect(screen.getByRole("dialog", { name: "Edit agent" })).toBeInTheDocument();

    await user.keyboard("{Escape}");

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(back.getByRole("button", { name: "Edit" })).toHaveFocus();
  });

  it("keeps Tab inside the dialog", async () => {
    const core = new FakeCore({ agents: [agentIn("STOPPED")] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user, "alpha");
    await user.selectOptions(dialog.getByRole("combobox", { name: "Interaction" }), "Terminal");
    await waitFor(() => expect(dialog.getByRole("combobox", { name: "Model" })).toBeEnabled());

    await user.tab();
    expect(dialog.getByRole("combobox", { name: "Model" })).toHaveFocus();
    await user.tab();
    expect(dialog.getByRole("button", { name: "Cancel" })).toHaveFocus();
    await user.tab();
    expect(dialog.getByRole("button", { name: "Save" })).toHaveFocus();
    await user.tab();
    expect(dialog.getByRole("textbox", { name: "Name" })).toHaveFocus();
    await user.tab({ shift: true });
    expect(dialog.getByRole("button", { name: "Save" })).toHaveFocus();
  });
});
