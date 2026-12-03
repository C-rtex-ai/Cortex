import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import type { CreateObjectiveRequest, RuntimeDto } from "../api/types";
import { firstTaskStep } from "../onboarding/model";
import {
  FakeCore,
  errorDto,
  makeAgent,
  makeAttempt,
  makeInsights,
  makeObjective,
  makeProject,
  makeRepository,
  makeSetupItem,
} from "./fakeCore";
import { renderApp } from "./renderApp";

/** Claude Code as its adapter declares it: its turns switch models (S13.1). */
function switching(core: FakeCore) {
  core.runtimes[0].capabilities.push("model_switching");
}

const CODEX: RuntimeDto = {
  runtime_id: "codex",
  display_name: "Codex",
  model_hint: null,
  capabilities: ["interrupt", "streaming", "turn_completion", "workspace_isolation"],
  health: "available",
};

async function openDialog(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Tasks" }));
  await screen.findByRole("heading", { name: "Tasks" });
  await rendered.user.click(within(screen.getByRole("banner")).getByRole("button", { name: "New task" }));
  const dialog = within(await screen.findByRole("dialog", { name: "New task" }));
  return { ...rendered, dialog };
}

async function openTasks(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Tasks" }));
  await screen.findByRole("heading", { name: "Tasks" });
  return rendered;
}

/** Opens the page of the task named `title` with a click on its row (WIT-61). */
async function openTask(user: { click(element: Element): Promise<void> }, title: string) {
  await user.click(await within(screen.getByRole("table", { name: "Tasks" })).findByRole("row", { name: title }));
  await screen.findByRole("heading", { level: 1, name: title });
}

const created = (core: FakeCore) =>
  core.callsTo("createObjective").map(([request]) => request as CreateObjectiveRequest);

describe("First task: choosing who runs it", () => {
  it("offers automatic mode first and only the workers of the chosen project, and pins the one picked", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const lead = makeAgent({ display_name: "lead", state: "READY", role: "orchestrator" });
    const elsewhere = makeAgent({ display_name: "elsewhere", state: "READY", project_id: "project-2" });
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "other" })],
      agents: [alpha, lead, elsewhere],
    });
    const { user, dialog } = await openDialog(core);

    const agent = dialog.getByRole("combobox", { name: "Agent" });
    expect(agent).toHaveValue("");
    const options = within(agent).getAllByRole("option").map((option) => option.textContent);
    expect(options).toEqual(["Automatic: Cortex picks a ready agent", "alpha · Claude Code · READY"]);

    await user.selectOptions(agent, alpha.agent_id);
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Add a retry");
    await user.click(dialog.getByRole("button", { name: "Create task" }));

    await waitFor(() => expect(created(core)).toHaveLength(1));
    expect(created(core)[0]).toEqual({
      project_id: "project-1",
      title: "Add a retry",
      tasks: [{ key: "task", title: "Add a retry", description: "Add a retry", assigned_agent_id: alpha.agent_id }],
    });
  });

  it("goes back to automatic mode when the project changes", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "other" })],
      agents: [alpha],
    });
    const { user, dialog } = await openDialog(core);

    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), alpha.agent_id);
    await user.selectOptions(dialog.getByRole("combobox", { name: "Project" }), "other");

    expect(dialog.getByRole("combobox", { name: "Agent" })).toHaveValue("");
  });
});

describe("First task: model and effort", () => {
  it("offers the models only when every agent that could take it switches models, with the default said", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    switching(core);
    const { user, dialog } = await openDialog(core);

    const model = dialog.getByRole("combobox", { name: "Model" });
    expect(within(model).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Default model (sonnet)",
      "sonnet",
      "opus",
      "haiku",
      "fable",
    ]);
    // No runtime contract carries an effort: nothing offers one.
    expect(dialog.queryByRole("combobox", { name: /effort/i })).toBeNull();

    await user.selectOptions(model, "opus");
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Refactor");
    await user.click(dialog.getByRole("button", { name: "Create task" }));
    await waitFor(() => expect(created(core)).toHaveLength(1));
    expect(created(core)[0].tasks[0]).toEqual({ key: "task", title: "Refactor", description: "Refactor", model: "opus" });
  });

  it("says that the Automatic Decisions choose when they are on", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    switching(core);
    core.settings = { ...core.settings, automatic_decisions: true, router: { name: "KEV-4B", state: "ready", detail: null } };
    const { dialog } = await openDialog(core);

    expect(await dialog.findByRole("option", { name: "Automatic Decisions choose (KEV-4B, else sonnet)" })).toBeInTheDocument();
  });

  it("hides the model while an agent that cannot switch could take it, and drops a model picked before", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY", runtime_id: "codex" });
    const core = new FakeCore({ agents: [alpha, beta] });
    switching(core);
    core.runtimes.push(CODEX);
    const { user, dialog } = await openDialog(core);

    // Automatic mode: beta (Codex) could take it, and Codex does not switch models.
    expect(dialog.queryByRole("combobox", { name: "Model" })).toBeNull();
    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), alpha.agent_id);
    await user.selectOptions(dialog.getByRole("combobox", { name: "Model" }), "haiku");
    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), beta.agent_id);
    expect(dialog.queryByRole("combobox", { name: "Model" })).toBeNull();

    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Port it");
    await user.click(dialog.getByRole("button", { name: "Create task" }));
    await waitFor(() => expect(created(core)).toHaveLength(1));
    expect(created(core)[0].tasks[0]).toEqual({
      key: "task",
      title: "Port it",
      description: "Port it",
      assigned_agent_id: beta.agent_id,
    });
  });

  it("keeps the dialog and shows the Core's reason when it refuses the configuration", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    switching(core);
    const { user, dialog } = await openDialog(core);
    await user.selectOptions(dialog.getByRole("combobox", { name: "Model" }), "fable");
    // The Core stopped offering it meanwhile.
    core.settings = { ...core.settings, models: ["sonnet"] };

    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Try it");
    await user.click(dialog.getByRole("button", { name: "Create task" }));

    expect(await dialog.findByText(/is not one a runtime can switch to/)).toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "New task" })).toBeInTheDocument();
    expect(core.objectives).toHaveLength(0);
  });
});

describe("First task: checked before it is created", () => {
  const notes = (dialog: ReturnType<typeof within>) => within(dialog.getByRole("list", { name: "Before it can run" }));

  it("warns that a stopped agent would keep it waiting and starts it from the dialog", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user, dialog } = await openDialog(core);

    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), alpha.agent_id);
    expect(notes(dialog).getByText("alpha is not running: the task waits until you start it.")).toBeInTheDocument();
    // A warning, never a refusal: the Core accepts the task and queues it.
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Later");
    expect(dialog.getByRole("button", { name: "Create task" })).toBeEnabled();

    await user.click(notes(dialog).getByRole("button", { name: "Start alpha" }));
    await waitFor(() => expect(core.callsTo("startAgent")).toEqual([[alpha.agent_id]]));
    await waitFor(() => expect(dialog.queryByRole("list", { name: "Before it can run" })).toBeNull());
  });

  it("warns in automatic mode when no agent of the project runs, and when the project has none", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CRASHED" });
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "empty" })],
      agents: [alpha],
    });
    const { user, dialog } = await openDialog(core);

    expect(notes(dialog).getByText("No agent of this project is running: the task waits until one starts.")).toBeInTheDocument();
    expect(notes(dialog).getByRole("button", { name: "Start alpha" })).toBeInTheDocument();

    await user.selectOptions(dialog.getByRole("combobox", { name: "Project" }), "empty");
    expect(
      notes(dialog).getByText("No agent of this project can take tasks yet: it will wait until you add and start one."),
    ).toBeInTheDocument();
  });

  it("sends a CLI that needs signing in to Runtimes", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    core.setup = {
      first_run: false,
      installing: false,
      runtimes: [makeSetupItem({ runtime_id: "claude-code", status: "sign_in_required" })],
    };
    const { user, dialog } = await openDialog(core);

    expect(await dialog.findByText("Claude Code needs you to sign in. The task waits until it does.")).toBeInTheDocument();
    await user.click(dialog.getByRole("button", { name: "Open Runtimes" }));

    expect(await screen.findByRole("heading", { name: "Runtimes" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "New task" })).toBeNull();
    expect(created(core)).toHaveLength(0);
  });

  it("says nothing when the chosen agent is ready", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user, dialog } = await openDialog(core);
    await user.selectOptions(dialog.getByRole("combobox", { name: "Agent" }), alpha.agent_id);

    expect(dialog.queryByRole("list", { name: "Before it can run" })).toBeNull();
  });
});

describe("First task: following it", () => {
  function running() {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
    const core = new FakeCore({ agents: [alpha] });
    const attempt = makeAttempt(alpha.agent_id, { session_id: "session-7" });
    core.objectives = [makeObjective([{ title: "Write the parser", status: "RUNNING", attempts: [attempt] }], { title: "Parser" })];
    return { core, alpha, attempt };
  }

  it("shows a permission request of its turn as it arrives, and allows it from the task's page", async () => {
    const { core, alpha } = running();
    const { user } = await openTasks(core);
    await openTask(user, "Write the parser");
    expect(screen.queryByText(/Waiting for your permission/)).toBeNull();

    // A request of another session is not this task's.
    let approval = core.askApproval({ agent_id: alpha.agent_id, session_id: "session-other", tool: "Edit" });
    await act(async () => {
      approval = core.askApproval({ agent_id: alpha.agent_id, session_id: "session-7", tool: "Bash", summary: "npm test" });
    });

    expect(await screen.findByText("Waiting for your permission (uncertain risk): Bash")).toBeInTheDocument();
    expect(screen.getByText("npm test")).toBeInTheDocument();
    expect(screen.queryByText(/Waiting for your permission \(uncertain risk\): Edit/)).toBeNull();

    await user.click(screen.getByRole("button", { name: "Allow" }));
    await waitFor(() => expect(core.callsTo("decideApproval")).toEqual([[approval.approval_id, true]]));
    await waitFor(() => expect(screen.queryByText(/Waiting for your permission/)).toBeNull());
  });

  it("shows the phase and the steps the agent reported, and nothing made up before it reports", async () => {
    const { core, alpha } = running();
    const { user } = await openTasks(core);
    await openTask(user, "Write the parser");
    expect(screen.queryByText(/^Now:/)).toBeNull();

    const task = core.objectives[0].tasks[0];
    await act(async () =>
      core.reportWork(alpha.agent_id, "agent.phase_changed", {
        turn: "running",
        phase: "running_tests",
        progress: { completed: 2, total: 5 },
        task_id: task.task_id,
      }),
    );

    expect(await screen.findByText("Now: Running tests · step 2/5")).toBeInTheDocument();
  });
});

describe("First task: review", () => {
  it("explains a task that waits for review when no check is configured, and offers approve and retry", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective([
        {
          title: "Fix the login",
          status: "BLOCKED",
          attempts: [makeAttempt(alpha.agent_id, { outcome: "COMPLETED", finished_at: "2026-11-13T10:00:00Z" })],
          // The Core's own sentence (orchestrator.rs), plain enough to show as it is.
          cause: {
            code: "verification.not_configured",
            message:
              "The project has no verification configured, so the result is not verified: approve it, retry the task or cancel it",
          },
        },
      ]),
    ];
    const { user } = await openTasks(core);
    await openTask(user, "Fix the login");

    expect(screen.getByText(/The project has no verification configured/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Approve task Fix the login" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry task Fix the login" })).toBeInTheDocument();
  });

  it("looks at the project's folder on request and never commits", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const project = makeProject();
    const core = new FakeCore({ projects: [project], agents: [alpha] });
    core.insights.set(
      project.project_id,
      makeInsights(project, {
        repository: makeRepository({
          branch: "main",
          changes: { staged: 0, modified: 2, untracked: 1, conflicted: 0, partial: false, clean: false },
        }),
      }),
    );
    core.objectives = [
      makeObjective([
        {
          title: "Fix the login",
          status: "COMPLETED",
          attempts: [makeAttempt(alpha.agent_id, { outcome: "COMPLETED" })],
          result: { execution_id: "execution-x", text: "Fixed in auth.rs", truncated: false },
        },
      ]),
    ];
    const { user } = await openTasks(core);
    await openTask(user, "Fix the login");

    expect(await screen.findByText("The agent worked in the project's folder. Cortex did not commit anything.")).toBeInTheDocument();
    expect(core.callsTo("inspectProject")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: "Check the folder" }));

    expect(await screen.findByText("Project folder now: main · 2 modified, 1 untracked")).toBeInTheDocument();
    expect(core.callsTo("inspectProject")).toEqual([[project.project_id]]);
  });

  it("shows why the folder could not be read", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective([{ title: "Fix it", status: "FAILED", attempts: [makeAttempt(alpha.agent_id, { outcome: "FAILED" })] }]),
    ];
    core.inspectProject = async () => {
      throw errorDto("project.not_found", "Project project-1 does not exist");
    };
    const { user } = await openTasks(core);
    await openTask(user, "Fix it");

    await user.click(await screen.findByRole("button", { name: "Check the folder" }));
    expect(await screen.findByText(/does not exist|no longer|not found/i)).toBeInTheDocument();
  });
});

describe("First task: the guide", () => {
  const task = (status: "CREATED" | "RUNNING" | "BLOCKED" | "COMPLETED" | "FAILED") =>
    makeObjective([{ title: "t", status }]);

  it("is done only once a task completed, and points at the review while one waits for it", () => {
    expect(firstTaskStep(null).state).toBe("checking");
    expect(firstTaskStep([]).action?.kind).toBe("new-task");
    expect(firstTaskStep([task("FAILED")]).action?.kind).toBe("new-task");
    expect(firstTaskStep([task("RUNNING")]).action).toEqual({ kind: "open-tasks", label: "Open Tasks" });
    expect(firstTaskStep([task("BLOCKED"), task("RUNNING")]).action).toEqual({ kind: "open-tasks", label: "Review it" });
    expect(firstTaskStep([task("COMPLETED")])).toMatchObject({ state: "done", action: null });
  });

  it("opens the New task dialog from the guide", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    core.onboarding = {
      ...core.onboarding,
      remembered: true,
      started: true,
      parts: { interview: "done", guide: "done", notifications: "open" },
    };
    const user = userEvent.setup();
    render(<App client={core} />);

    const section = (await screen.findByText("Your first task")).closest("section")!;
    await user.click(within(section).getByRole("button", { name: "New task" }));

    expect(await screen.findByRole("dialog", { name: "New task" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Tasks" })).toBeInTheDocument();
  });
});
