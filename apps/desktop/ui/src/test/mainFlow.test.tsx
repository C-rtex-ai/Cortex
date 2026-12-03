import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent, makeAttempt, makeObjective, makeProject } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

// S14 Day 5: the main flow from the project to the review, with the gaps a real run showed (WIT-39).

async function openTasks(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Tasks" }));
  await screen.findByRole("heading", { name: "Tasks" });
  return rendered;
}

async function openDialog(core: FakeCore) {
  const rendered = await openTasks(core);
  await rendered.user.click(within(screen.getByRole("banner")).getByRole("button", { name: "New task" }));
  return { ...rendered, dialog: within(await screen.findByRole("dialog", { name: "New task" })) };
}

/** The cells of the row that holds `text`. */
function row(text: string): HTMLElement {
  const found = within(screen.getByRole("table", { name: "Tasks" }))
    .getAllByRole("row")
    .find((candidate) => within(candidate).queryByText(text) !== null);
  if (!found) throw new Error(`no row with ${text}`);
  return found;
}

describe("Main flow: choosing the project", () => {
  it("offers to connect a folder when there is no project, and the task can then be created in it", async () => {
    const core = new FakeCore({ projects: [] });
    core.pickedProjectFolder = "C:\\work\\shop";
    const { user, dialog } = await openDialog(core);

    expect(dialog.getByRole("button", { name: "Create task" })).toHaveAttribute("title", "Connect a project folder first");
    await user.click(dialog.getByRole("button", { name: "Connect folder…" }));

    await waitFor(() => expect(core.callsTo("pickProjectFolder")).toHaveLength(1));
    await waitFor(() => expect(core.callsTo("createProject")).toEqual([[{ name: "shop", root_path: "C:\\work\\shop" }]]));
    expect(await dialog.findByRole("option", { name: "shop" })).toBeInTheDocument();
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "First task");
    await user.click(dialog.getByRole("button", { name: "Create task" }));

    await waitFor(() => expect(core.callsTo("createObjective")).toHaveLength(1));
    expect(core.callsTo("createObjective")[0][0]).toMatchObject({ project_id: core.projects[0].project_id });
  });

  it("changes nothing when the folder dialog is cancelled", async () => {
    const core = new FakeCore({ projects: [] });
    core.pickedProjectFolder = null;
    const { user, dialog } = await openDialog(core);

    await user.click(dialog.getByRole("button", { name: "Connect folder…" }));

    await waitFor(() => expect(core.callsTo("pickProjectFolder")).toHaveLength(1));
    expect(core.callsTo("createProject")).toEqual([]);
    expect(dialog.getByRole("button", { name: "Create task" })).toBeDisabled();
  });
});

describe("Main flow: who takes the task", () => {
  // A real run: a model picked for a terminal-mode agent left the task waiting for ever (routing.capability_missing).
  it("offers no model while a terminal-mode agent could take the task, and creates it without one", async () => {
    const shell = makeAgent({ display_name: "shell", state: "CREATED", interaction: "terminal" });
    const core = new FakeCore({ agents: [shell] });
    core.runtimes[0].capabilities.push("model_switching");
    const { user, dialog } = await openDialog(core);

    // Its task is typed into the CLI (ADR 0032): it is offered, it just cannot switch models.
    expect(dialog.getByRole("option", { name: "shell · Claude Code · CREATED" })).toBeInTheDocument();
    expect(dialog.queryByRole("combobox", { name: "Model" })).toBeNull();
    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), shell.agent_id);
    expect(dialog.queryByRole("combobox", { name: "Model" })).toBeNull();
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Typed task");
    await user.click(dialog.getByRole("button", { name: "Create task" }));

    await waitFor(() => expect(core.callsTo("createObjective")).toHaveLength(1));
    expect(core.callsTo("createObjective")[0][0]).toMatchObject({
      tasks: [{ title: "Typed task", assigned_agent_id: shell.agent_id }],
    });
    expect(JSON.stringify(core.callsTo("createObjective")[0][0])).not.toContain('"model"');
  });

  it("offers the model again once a structured agent is chosen beside a terminal one", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const shell = makeAgent({ display_name: "shell", state: "READY", interaction: "terminal" });
    const core = new FakeCore({ agents: [alpha, shell] });
    core.runtimes[0].capabilities.push("model_switching");
    const { user, dialog } = await openDialog(core);

    // Automatic mode: shell could take it.
    expect(dialog.queryByRole("combobox", { name: "Model" })).toBeNull();
    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), alpha.agent_id);

    expect(dialog.getByRole("combobox", { name: "Model" })).toBeInTheDocument();
  });
});

describe("Main flow: following a task that waits", () => {
  it("offers to start the stopped agent from the row of a waiting task, and says who takes it", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CRASHED" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective(
        [
          {
            title: "Rename the param",
            status: "READY",
            attempts: [makeAttempt(alpha.agent_id, { outcome: "CRASHED" })],
            waiting: { code: "waiting.no_available_agent", message: "No eligible agent is READY and free", excluded: [] },
          },
          {
            title: "Write the docs",
            status: "READY",
            assigned_agent_id: alpha.agent_id,
            waiting: { code: "waiting.agent_unavailable", message: "alpha is not READY", excluded: [] },
          },
        ],
        { title: "Params" },
      ),
    ];
    const { user } = await openTasks(core);

    expect(within(row("Write the docs")).getByText("0 · alpha")).toBeInTheDocument();
    const start = screen.getAllByRole("button", { name: "Start alpha" });
    expect(start).toHaveLength(2);
    await user.click(start[0]);

    await waitFor(() => expect(core.callsTo("startAgent")).toEqual([[alpha.agent_id]]));
  });

  it("gives no agent fix to a task that waits for something else", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    core.objectives = [
      makeObjective([
        { title: "Later", status: "CREATED", waiting: { code: "waiting.dependencies", message: "Waiting for Earlier", excluded: [] } },
      ]),
    ];
    await openTasks(core);

    expect(within(row("Later")).getByText("0 · automatic")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Start alpha" })).toBeNull();
  });

  it("says in Chats when an open objective has no task running", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    core.objectives = [
      makeObjective([{ title: "Index", status: "READY" }, { title: "Check", status: "BLOCKED" }], { title: "Docs" }),
    ];
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const strip = within(await screen.findByRole("group", { name: "Objective Docs" }));
    expect(strip.getByText("No task is running: 1 waiting to start, 1 waiting for your decision.")).toBeInTheDocument();
  });

  it("drops the notice of a permission request once it is decided", async () => {
    const core = new FakeCore();
    await renderApp(core);
    let approvalId = "";
    act(() => {
      approvalId = core.askApproval({ tool: "Bash" }).approval_id;
    });
    expect(await within(await screen.findByRole("log", { name: "Notices" })).findByText("Bash waits for your approval")).toBeInTheDocument();

    await act(async () => {
      await core.decideApproval(approvalId, true);
    });

    await waitFor(() => expect(screen.queryByRole("log", { name: "Notices" })).toBeNull());
  });
});

describe("Main flow: reviewing the result", () => {
  const workspace = { path: "C:\\data\\worktrees\\t-1", branch: "cortex/t-1", base: "c0ffee" };

  it("says where the result of an isolated task is until a person integrates it", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective([
        {
          title: "Isolated change",
          status: "COMPLETED",
          attempts: [makeAttempt(alpha.agent_id, { outcome: "COMPLETED", workspace })],
          result: { execution_id: "e-1", text: "Done", truncated: false },
        },
      ]),
    ];
    await openTasks(core);

    expect(
      screen.getByText(
        "The result is in the worktree cortex/t-1 (C:\\data\\worktrees\\t-1), not in the project folder. Only a person integrates it, with the MCP tool integrate_task.",
      ),
    ).toBeInTheDocument();
    // It did not run in the project folder, so there is nothing to check there.
    expect(screen.queryByRole("button", { name: "Check the folder" })).toBeNull();
  });

  it("says what an integration staged", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective([
        {
          title: "Integrated change",
          status: "COMPLETED",
          attempts: [makeAttempt(alpha.agent_id, { outcome: "COMPLETED", workspace })],
          result: { execution_id: "e-1", text: "Done", truncated: false },
          integration: { execution_id: "e-1", commit: "abc1234", files: 2, integrated_at: "2026-11-20T10:00:00Z", note: null },
        },
      ]),
    ];
    await openTasks(core);

    expect(screen.getByText("Integrated into the project folder: 2 files staged, not committed.")).toBeInTheDocument();
  });

  it("narrows the table to one project when there are several, and names the project on each row", async () => {
    const core = new FakeCore({ projects: [makeProject(), makeProject({ project_id: "project-2", name: "shop" })] });
    core.objectives = [
      makeObjective([{ title: "Site task", status: "COMPLETED" }], { title: "Site", project_id: "project-1" }),
      makeObjective([{ title: "Shop task", status: "COMPLETED" }], { title: "Shop", project_id: "project-2" }),
    ];
    const { user } = await openTasks(core);

    expect(screen.getByText("shop · Shop")).toBeInTheDocument();
    await user.selectOptions(screen.getByRole("combobox", { name: "Project filter" }), "shop");

    expect(screen.queryByText("Site task")).toBeNull();
    expect(screen.getByText("Shop task")).toBeInTheDocument();
  });

  it("has no project filter with a single project", async () => {
    const core = new FakeCore();
    core.objectives = [makeObjective([{ title: "Only task", status: "COMPLETED" }], { title: "Only" })];
    await openTasks(core);

    expect(screen.queryByRole("combobox", { name: "Project filter" })).toBeNull();
    expect(screen.getByText("Only")).toBeInTheDocument();
  });
});
