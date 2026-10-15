import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentDto } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent, makeProject } from "./fakeCore";
import { card, renderApp } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

async function openDialog(user: User) {
  await user.click(screen.getAllByRole("button", { name: "New agent" })[0]);
  return screen.getByRole("dialog", { name: "Add agent" });
}

function methods(core: FakeCore) {
  return core.calls.map((call) => call.method).filter((method) => method.startsWith("create") || method === "startAgent");
}

describe("Add agent dialog", () => {
  it("opens on the name, with a read-only runtime and an optional model", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveFocus();
    const runtime = within(dialog).getByRole("textbox", { name: "Runtime" });
    expect(runtime).toHaveValue("Claude Code");
    expect(runtime).toHaveAttribute("readonly");
    const model = within(dialog).getByRole("textbox", { name: "Model" });
    expect(model).toHaveAttribute("placeholder", "default");
    expect(within(dialog).getByText("Model name or alias passed to Claude Code, e.g. sonnet")).toBeInTheDocument();
    // Interaction is the only choice here: with no Project yet there is no Project select.
    const interaction = within(dialog).getByRole("combobox", { name: "Interaction" });
    expect(interaction).toHaveValue("structured");
    expect(within(interaction).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Structured",
      "Terminal",
    ]);
    expect(within(dialog).getByText(/^A console in the right panel/)).toBeInTheDocument();
    expect(within(dialog).getAllByRole("combobox")).toHaveLength(1);
  });

  it("creates a terminal-mode Agent when Terminal is chosen, and says what that means", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Interaction" }), "Terminal");
    expect(within(dialog).getByText(/^The real Claude Code terminal in the agent's card/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/^A console in the right panel/)).toBeNull();
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "shell");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "shell", project_id: "p1", runtime_id: "claude-code", config: {}, interaction: "terminal" }],
    ]);
    expect(core.agents[0].interaction).toBe("terminal");
  });

  it("asks for the required fields instead of calling the Core", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));
    expect(within(dialog).getByText("Name is required.")).toBeInTheDocument();
    expect(within(dialog).getByText("Project name is required.")).toBeInTheDocument();
    expect(within(dialog).getByText("Folder path is required.")).toBeInTheDocument();
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveFocus();
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveAttribute("aria-invalid", "true");
    expect(methods(core)).toEqual([]);
  });

  it("creates the Project, then the Agent, selects it as CREATED and starts nothing", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), " planner ");
    await user.type(within(dialog).getByRole("textbox", { name: "Project name" }), "Cortex");
    await user.type(within(dialog).getByRole("textbox", { name: "Folder path" }), "C:\\work\\cortex");
    await user.type(within(dialog).getByRole("textbox", { name: "Model" }), "sonnet");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(methods(core)).toEqual(["createProject", "createAgent"]);
    expect(core.callsTo("createProject")).toEqual([[{ name: "Cortex", root_path: "C:\\work\\cortex" }]]);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "planner", project_id: "project-new-1", runtime_id: "claude-code", config: { model: "sonnet" }, interaction: "structured" }],
    ]);
    expect(within(card("planner")).getByRole("img", { name: "CREATED" })).toBeInTheDocument();
    expect(card("planner")).toHaveAttribute("aria-current", "true");
    // The Orchestrator sends to the project of the selected Agent.
    expect(screen.getByText("context: project Cortex")).toBeInTheDocument();
    expect(screen.getByText("1 agent")).toBeInTheDocument();
  });

  it("uses an existing Project and sends an empty config when no model is given", async () => {
    const core = new FakeCore({
      projects: [makeProject({ project_id: "p1", name: "cortex", root_path: "C:\\work\\cortex" })],
      agents: [],
    });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    const project = within(dialog).getByRole("combobox", { name: "Project" });
    expect(within(project).getByRole("option", { name: "cortex — C:\\work\\cortex" })).toBeInTheDocument();
    expect(within(project).getByRole("option", { name: "New project…" })).toBeInTheDocument();
    expect(within(dialog).queryByRole("textbox", { name: "Project name" })).toBeNull();

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "planner");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(methods(core)).toEqual(["createAgent"]);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "planner", project_id: "p1", runtime_id: "claude-code", config: {}, interaction: "structured" }],
    ]);
  });

  it("reveals the new-Project fields on New project…", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Project" }), "New project…");
    expect(within(dialog).getByRole("textbox", { name: "Project name" })).toBeInTheDocument();
    expect(within(dialog).getByText("Absolute path of the folder the agent works in.")).toBeInTheDocument();
  });

  it("shows the Core error inline, keeps the fields, and reuses the Project it created on retry", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const createAgent = core.createAgent.bind(core);
    let attempts = 0;
    core.createAgent = async (request) => {
      attempts += 1;
      if (attempts === 1) {
        throw errorDto("agent.invalid", "The name is not allowed", {
          remediation: "Use letters and digits.",
          correlation_id: "corr-9",
        });
      }
      return createAgent(request);
    };
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "bad name!");
    await user.type(within(dialog).getByRole("textbox", { name: "Project name" }), "Cortex");
    await user.type(within(dialog).getByRole("textbox", { name: "Folder path" }), "C:\\work\\cortex");
    await user.type(within(dialog).getByRole("textbox", { name: "Model" }), "opus");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    const notice = await within(dialog).findByRole("alert");
    expect(notice).toHaveTextContent("The name is not allowed");
    expect(notice).toHaveTextContent("Use letters and digits.");
    expect(notice).toHaveTextContent("agent.invalid");
    expect(notice).toHaveTextContent("corr-9");
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveValue("bad name!");
    expect(within(dialog).getByRole("textbox", { name: "Model" })).toHaveValue("opus");
    expect(within(dialog).getByRole("combobox", { name: "Project" })).toHaveValue("project-new-1");
    expect(within(dialog).getByRole("button", { name: "Create agent" })).toBeEnabled();

    await user.clear(within(dialog).getByRole("textbox", { name: "Name" }));
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "good");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createProject")).toHaveLength(1);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "good", project_id: "project-new-1", runtime_id: "claude-code", config: { model: "opus" }, interaction: "structured" }],
    ]);
  });

  it("closes on Escape and on Cancel, handing focus back to the New agent button", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const trigger = screen.getAllByRole("button", { name: "New agent" })[0];

    await openDialog(user);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(trigger).toHaveFocus();

    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(methods(core)).toEqual([]);
  });

  it("does not close while the Agent is being created", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const finish = deferred<AgentDto>();
    core.createAgent = () => finish.promise;
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "planner");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    expect(within(dialog).getByRole("button", { name: "Creating…" })).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();

    await act(async () => finish.resolve(makeAgent({ display_name: "planner" })));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("keeps Tab inside the dialog", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    within(dialog).getByRole("button", { name: "Create agent" }).focus();
    await user.tab();
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveFocus();
    await user.tab({ shift: true });
    expect(within(dialog).getByRole("button", { name: "Create agent" })).toHaveFocus();
  });
});
