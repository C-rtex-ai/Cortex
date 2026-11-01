import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { RuntimeDto } from "../api/types";
import { FakeCore, errorDto, makeAgent, makeProject } from "./fakeCore";
import { card, renderApp, showDetails } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

/** A runtime that cannot keep an orchestrator to coordinating: it does not declare the role. */
const CODEX: RuntimeDto = {
  runtime_id: "codex",
  display_name: "Codex",
  model_hint: null,
  capabilities: ["interactive_terminal", "streaming", "turn_completion"],
  health: "available",
};

async function openAddDialog(user: User) {
  await user.click(screen.getAllByRole("button", { name: "New agent" })[0]);
  return within(screen.getByRole("dialog", { name: "Add agent" }));
}

/** The front is hidden from the accessibility tree while the card is flipped, so it is found by its label. */
function front(name: string) {
  return within(document.querySelector<HTMLElement>(`[aria-label="${name}"]`)!);
}

async function openEditDialog(user: User, name: string) {
  await user.click(within(card(name)).getByRole("button", { name: "Stats" }));
  const back = within(screen.getByRole("group", { name: `${name} details` }));
  await user.click(back.getByRole("button", { name: "Edit" }));
  return within(screen.getByRole("dialog", { name: "Edit agent" }));
}

describe("Set orchestrator role when adding an agent", () => {
  it("offers the option, off by default, where the runtime can host an orchestrator", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openAddDialog(user);

    const option = dialog.getByRole("checkbox", { name: "Set orchestrator role" });

    expect(option).toBeEnabled();
    expect(option).not.toBeChecked();
    expect(option).toHaveAccessibleDescription(/Coordinates other agents/);
    expect(option).toHaveAccessibleDescription(/no tool to read, change or run anything/);
  });

  it("creates a worker as before when the option is not set: the request names no role", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openAddDialog(user);
    await user.type(dialog.getByRole("textbox", { name: "Name" }), "Builder");

    await user.click(dialog.getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(core.callsTo("createAgent")).toHaveLength(1));
    const [request] = core.callsTo("createAgent")[0] as [Record<string, unknown>];
    expect(request).not.toHaveProperty("role");
    expect(core.agents[0]).toMatchObject({ display_name: "Builder", role: "worker" });
    expect(within(card("Builder")).queryByText("Orchestrator")).toBeNull();
  });

  it("creates an orchestrator: structured, the role in the request, and a badge on its card", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openAddDialog(user);
    await user.type(dialog.getByRole("textbox", { name: "Name" }), "Conductor");
    // Terminal is the default for a runtime that has one; its choice sits behind Advanced options.
    await user.click(dialog.getByRole("button", { name: "Advanced options" }));
    expect(dialog.getByRole("combobox", { name: "Interaction" })).toHaveValue("terminal");

    await user.click(dialog.getByRole("checkbox", { name: "Set orchestrator role" }));

    const interaction = dialog.getByRole("combobox", { name: "Interaction" });
    expect(interaction).toHaveValue("structured");
    expect(interaction).toBeDisabled();
    expect(interaction).toHaveAccessibleDescription(/structured mode: it has no terminal/);
    await user.click(dialog.getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(core.callsTo("createAgent")).toHaveLength(1));
    expect(core.callsTo("createAgent")[0]).toEqual([
      {
        display_name: "Conductor",
        project_id: "project-1",
        runtime_id: "claude-code",
        config: {},
        interaction: "structured",
        role: "orchestrator",
      },
    ]);
    expect(core.agents[0]).toMatchObject({ role: "orchestrator", interaction: "structured", state: "CREATED" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(within(card("Conductor")).getByText("Orchestrator")).toBeInTheDocument();
    expect(within(card("Conductor")).getByTitle(/no tool to read, change or run anything/)).toBeInTheDocument();
  });

  it("gives the terminal choice back when the option is cleared", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openAddDialog(user);
    const option = dialog.getByRole("checkbox", { name: "Set orchestrator role" });
    await user.click(dialog.getByRole("button", { name: "Advanced options" }));

    await user.click(option);
    await user.click(option);

    expect(dialog.getByRole("combobox", { name: "Interaction" })).toBeEnabled();
    expect(dialog.getByRole("combobox", { name: "Interaction" })).toHaveValue("terminal");
  });

  it("is unavailable, with the reason, on a runtime that cannot host an orchestrator, and is dropped when the runtime changes to one", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    core.runtimes.push(CODEX);
    const { user } = await renderApp(core);
    const dialog = await openAddDialog(user);
    const option = dialog.getByRole("checkbox", { name: "Set orchestrator role" });
    await user.click(option);
    expect(option).toBeChecked();

    await user.selectOptions(dialog.getByRole("combobox", { name: "Runtime" }), "codex");

    expect(option).toBeDisabled();
    expect(option).not.toBeChecked();
    expect(option).toHaveAccessibleDescription("Codex cannot host an orchestrator.");
    await user.type(dialog.getByRole("textbox", { name: "Name" }), "Plain");
    await user.click(dialog.getByRole("button", { name: "Create agent" }));
    await waitFor(() => expect(core.callsTo("createAgent")).toHaveLength(1));
    expect(core.callsTo("createAgent")[0]![0]).not.toHaveProperty("role");
    expect(core.agents[0]).toMatchObject({ runtime_id: "codex", role: "worker" });
  });

  it("shows the Core's refusal and keeps the dialog open", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    core.createAgent = async (request) => {
      core.calls.push({ method: "createAgent", args: [request] });
      throw errorDto("runtime.capability_missing", "Runtime \"claude-code\" does not support `orchestrator_role`", {
        remediation: "Use a runtime that declares `orchestrator_role`.",
      });
    };
    const { user } = await renderApp(core);
    const dialog = await openAddDialog(user);
    await user.type(dialog.getByRole("textbox", { name: "Name" }), "Conductor");
    await user.click(dialog.getByRole("checkbox", { name: "Set orchestrator role" }));

    await user.click(dialog.getByRole("button", { name: "Create agent" }));

    await showDetails(user, screen.getByRole("dialog", { name: "Add agent" }));
    expect(await dialog.findByText(/does not support `orchestrator_role`/)).toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Add agent" })).toBeInTheDocument();
    expect(core.agents).toEqual([]);
  });
});

describe("the orchestrator role of an existing agent", () => {
  it("is edited while the agent is stopped: only the role is sent, and the badge follows", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    const { user } = await renderApp(core);
    const dialog = await openEditDialog(user, "alpha");
    const option = dialog.getByRole("checkbox", { name: "Set orchestrator role" });
    expect(option).not.toBeChecked();
    expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();

    await user.click(option);
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(core.callsTo("updateAgentConfig")).toHaveLength(1));
    expect(core.callsTo("updateAgentConfig")[0]).toEqual([
      core.agents[0]!.agent_id,
      { interaction: "structured", role: "orchestrator" },
    ]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.agents[0]!.role).toBe("orchestrator");
    expect(front("alpha").getByText("Orchestrator")).toBeInTheDocument();
  });

  it("starts checked for an orchestrator, and a change of the model alone names no role", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "STOPPED", role: "orchestrator" })],
    });
    const { user } = await renderApp(core);
    const dialog = await openEditDialog(user, "alpha");
    expect(dialog.getByRole("checkbox", { name: "Set orchestrator role" })).toBeChecked();
    expect(dialog.getByRole("combobox", { name: "Interaction" })).toBeDisabled();
    await waitFor(() => expect(dialog.getByRole("combobox", { name: "Model" })).toBeEnabled());

    await user.selectOptions(dialog.getByRole("combobox", { name: "Model" }), "opus");
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(core.callsTo("updateAgentConfig")).toHaveLength(1));
    expect(core.callsTo("updateAgentConfig")[0]![1]).toEqual({ interaction: "structured", model: "opus" });
    expect(core.agents[0]).toMatchObject({ role: "orchestrator", config: { model: "opus" } });
  });

  it("is cleared to make the agent a worker again", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "STOPPED", role: "orchestrator" })],
    });
    const { user } = await renderApp(core);
    const dialog = await openEditDialog(user, "alpha");

    await user.click(dialog.getByRole("checkbox", { name: "Set orchestrator role" }));
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(core.callsTo("updateAgentConfig")).toHaveLength(1));
    expect(core.callsTo("updateAgentConfig")[0]![1]).toEqual({ interaction: "structured", role: "worker" });
    await waitFor(() => expect(core.agents[0]!.role).toBe("worker"));
    await waitFor(() => expect(front("alpha").queryByText("Orchestrator")).toBeNull());
  });

  it("is unavailable, with the reason, on a runtime that cannot host an orchestrator", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "STOPPED", runtime_id: "codex" })],
    });
    core.runtimes.push(CODEX);
    const { user } = await renderApp(core);
    const dialog = await openEditDialog(user, "alpha");

    const option = dialog.getByRole("checkbox", { name: "Set orchestrator role" });

    expect(option).toBeDisabled();
    expect(option).not.toBeChecked();
    expect(option).toHaveAccessibleDescription("Codex cannot host an orchestrator.");
  });

  it("is refused by the Core while the agent has a live session, and the dialog says why", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const dialog = await openEditDialog(user, "alpha");
    core.transition(alpha.agent_id, "STARTING");
    core.transition(alpha.agent_id, "READY");

    await user.click(dialog.getByRole("checkbox", { name: "Set orchestrator role" }));
    await user.click(dialog.getByRole("button", { name: "Save" }));

    await showDetails(user, screen.getByRole("dialog", { name: "Edit agent" }));
    expect(await dialog.findByText(/READY/)).toBeInTheDocument();
    expect(core.agents[0]!.role).toBe("worker");
  });
});
