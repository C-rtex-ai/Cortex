import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import {
  FakeCore,
  deferred,
  errorDto,
  makeAgent,
  makeAttempt,
  makeObjective,
  makeProject,
  makeVerification,
} from "./fakeCore";
import { card, chatPane, openChat, openPage, renderApp } from "./renderApp";

/** The window on Chats, whose main group shows the Objectives that run (WIT-47: the console is gone). */
async function renderChats(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Chats");
  return rendered;
}

async function openTasks(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Tasks" }));
  await screen.findByRole("heading", { name: "Tasks" });
  return rendered;
}

const orchestrator = () => within(screen.getByRole("region", { name: "Main group" }));
const tasksStrip = () => orchestrator().getByRole("region", { name: "Tasks" });

/** The buttons a task row offers besides opening its details. */
const ACTIONS = /^(Approve|Retry|Move|Cancel) task /;

/** Opens the details of the task named `title` (closed by default, WIT-58). */
async function showTaskDetails(user: { click(element: Element): Promise<void> }, title: string) {
  await user.click(screen.getByRole("button", { name: `Show the details of task ${title}` }));
}

/** The cells of the row that holds `text`. */
function row(text: string): HTMLElement {
  const found = within(screen.getByRole("table", { name: "Tasks" }))
    .getAllByRole("row")
    .find((candidate) => within(candidate).queryByText(text) !== null);
  if (!found) throw new Error(`no row with ${text}`);
  return found;
}

function seed() {
  const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
  const core = new FakeCore({ agents: [alpha] });
  core.objectives = [
    makeObjective(
      [
        {
          title: "Write the parser",
          status: "RUNNING",
          assigned_agent_id: null,
          attempts: [makeAttempt(alpha.agent_id, { attempt_number: 1 })],
        },
        {
          title: "Document the parser",
          status: "CREATED",
          waiting: { code: "waiting.dependencies", message: "Waiting for Write the parser", excluded: [] },
        },
      ],
      { title: "Parser" },
    ),
    makeObjective(
      [
        {
          title: "Fix the login",
          status: "COMPLETED",
          attempts: [makeAttempt(alpha.agent_id, { outcome: "COMPLETED" })],
          result: { execution_id: "execution-x", text: "Fixed in auth.rs\nTests pass", truncated: false },
        },
      ],
      { title: "Login" },
    ),
    makeObjective(
      [
        {
          title: "Migrate the database",
          status: "FAILED",
          attempts: [
            makeAttempt(alpha.agent_id, { attempt_number: 1, outcome: "CRASHED" }),
            makeAttempt("0192a000-0000-7000-8000-00000000dead", { attempt_number: 2, outcome: "FAILED" }),
          ],
          cause: { code: "task.attempts_exhausted", message: "The runtime failed twice" },
        },
        {
          title: "Archive the old tables",
          status: "CANCELLED",
          cause: { code: "task.dependency_failed", message: "A dependency failed" },
        },
      ],
      { title: "Database" },
    ),
    makeObjective(
      [{ title: "Index the docs", status: "READY", waiting: { code: "waiting.no_available_agent", message: "No agent is ready to take it", excluded: [] } }],
      { title: "Docs" },
    ),
  ];
  return { core, alpha };
}

describe("Tasks screen", () => {
  it("is reached from the sidebar and lists every Task with its status, attempts and detail", async () => {
    const { core } = seed();
    await openTasks(core);

    expect(screen.getByRole("button", { name: "Tasks" })).toHaveAttribute("aria-current", "page");
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
    expect(await screen.findByText("6 tasks")).toBeInTheDocument();
    expect(screen.getAllByRole("columnheader").map((header) => header.textContent)).toEqual([
      "",
      "Task",
      "Status",
      "Attempts",
      "Detail",
      "",
    ]);
    expect(screen.getByRole("columnheader", { name: "Actions" })).toBeInTheDocument();
    // No panel beside the screen any more (WIT-47).
    expect(screen.queryByRole("complementary")).toBeNull();

    // Tasks sit under their Objective, which says how many are done (WIT-58).
    expect(within(row("Parser")).getByText("0 of 2 done")).toBeInTheDocument();
    const running = within(row("Write the parser"));
    expect(running.getByText("RUNNING")).toBeInTheDocument();
    expect(running.getByText("1 · RUNNING · alpha")).toBeInTheDocument();

    const waiting = within(row("Document the parser"));
    expect(waiting.getByText("CREATED")).toBeInTheDocument();
    // Before its first attempt the column says who takes it.
    expect(waiting.getByText("0 · automatic")).toBeInTheDocument();
    // The tooltip repeats the plain text; the code is not there, it is behind Show details.
    expect(waiting.getByText("Waiting for Write the parser")).toHaveAttribute("title", "Waiting for Write the parser");

    const completed = within(row("Fix the login"));
    expect(completed.getByText("COMPLETED")).toBeInTheDocument();
    expect(completed.getByText("1 · COMPLETED · alpha")).toBeInTheDocument();
    // A result is shortened to one line; the full text stays in the tooltip.
    expect(completed.getByText("Fixed in auth.rs Tests pass")).toHaveAttribute("title", "Fixed in auth.rs\nTests pass");

    const failed = within(row("Migrate the database"));
    expect(failed.getByText("FAILED")).toBeInTheDocument();
    // The last attempt ran on an Agent the Core no longer lists.
    expect(failed.getByText("2 · FAILED · removed agent")).toBeInTheDocument();
    expect(failed.getByText("The runtime failed twice")).toBeInTheDocument();

    const cancelled = within(row("Archive the old tables"));
    expect(cancelled.getByText("CANCELLED")).toBeInTheDocument();
    expect(cancelled.getByText("A dependency failed")).toBeInTheDocument();

    expect(within(row("Index the docs")).getByText("No agent is ready to take it")).toBeInTheDocument();
  });

  it("shortens a long result and says when the Core truncated it", async () => {
    const core = new FakeCore();
    core.objectives = [
      makeObjective([{ title: "Long one", status: "COMPLETED", result: { execution_id: "e", text: "x".repeat(400), truncated: true } }]),
    ];
    await openTasks(core);

    const cell = within(row("Long one")).getByText(/^x+… \(truncated\)$/);
    expect(cell.textContent!.length).toBeLessThan(160);
    expect(cell).toHaveAttribute("title", "x".repeat(400));
  });

  it("says when a completed Task reported no final message", async () => {
    const core = new FakeCore();
    core.objectives = [makeObjective([{ title: "Silent", status: "COMPLETED", result: { execution_id: "e", text: null, truncated: false } }])];
    await openTasks(core);

    expect(within(row("Silent")).getByText("Finished without a final message.")).toBeInTheDocument();
  });

  it("shows an empty state with the next action", async () => {
    await openTasks(new FakeCore());

    expect(await screen.findByText("0 tasks")).toBeInTheDocument();
    expect(screen.getByText("No tasks yet. Create one with New task.")).toBeInTheDocument();
  });

  it("shows the Core error and keeps the previous list when a read fails", async () => {
    const { core } = seed();
    const { user } = await openTasks(core);
    await screen.findByText("6 tasks");

    core.listObjectives = async () => {
      throw errorDto("core.unavailable", "The Core did not answer", { remediation: "Restart Cortex." });
    };
    await user.click(screen.getByRole("button", { name: "Refresh" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("The Core did not answer");
    expect(within(screen.getByRole("table", { name: "Tasks" })).getByText("Write the parser")).toBeInTheDocument();
  });

  it("follows the Core without polling: a Task that moves updates its row", async () => {
    const { core, alpha } = seed();
    await openTasks(core);
    await within(screen.getByRole("table", { name: "Tasks" })).findByText("Index the docs");
    const reads = core.callsTo("listObjectives").length;
    const task = core.objectives[3].tasks[0];

    act(() =>
      core.updateTask(task.task_id, {
        status: "RUNNING",
        waiting: null,
        attempts: [makeAttempt(alpha.agent_id)],
      }),
    );

    await waitFor(() => expect(within(row("Index the docs")).getByText("1 · RUNNING · alpha")).toBeInTheDocument());
    expect(core.callsTo("listObjectives").length).toBe(reads + 1);
  });

  describe("Cancel", () => {
    it("is offered only for Tasks that have not ended, named after the Task", async () => {
      const { core } = seed();
      await openTasks(core);
      await screen.findByText("6 tasks");

      const names = screen.getAllByRole("button", { name: /^Cancel task / }).map((button) => button.getAttribute("aria-label"));
      expect(names).toEqual([
        "Cancel task Write the parser",
        "Cancel task Document the parser",
        "Cancel task Index the docs",
      ]);
      expect(within(row("Fix the login")).queryByRole("button", { name: ACTIONS })).toBeNull();
      expect(within(row("Migrate the database")).queryByRole("button", { name: ACTIONS })).toBeNull();
      expect(within(row("Archive the old tables")).queryByRole("button", { name: ACTIONS })).toBeNull();
    });

    it("cancels through the Core and shows the Task cancelled", async () => {
      const { core } = seed();
      const { user } = await openTasks(core);
      await screen.findByText("6 tasks");
      const target = core.objectives[3].tasks[0];

      await user.click(screen.getByRole("button", { name: "Cancel task Index the docs" }));

      expect(core.callsTo("cancelTask")).toEqual([[target.task_id]]);
      await waitFor(() => expect(within(row("Index the docs")).getByText("CANCELLED")).toBeInTheDocument());
      expect(within(row("Index the docs")).getByText("Cancelled by the user")).toBeInTheDocument();
      expect(within(row("Index the docs")).queryByRole("button", { name: ACTIONS })).toBeNull();
    });

    it("is disabled while the cancellation is in flight", async () => {
      const { core } = seed();
      const answer = deferred<void>();
      const cancelTask = core.cancelTask.bind(core);
      core.cancelTask = async (taskId) => {
        await answer.promise;
        return cancelTask(taskId);
      };
      const { user } = await openTasks(core);
      await screen.findByText("6 tasks");

      await user.click(screen.getByRole("button", { name: "Cancel task Index the docs" }));
      const button = screen.getByRole("button", { name: "Cancel task Index the docs" });
      expect(button).toBeDisabled();
      expect(button).toHaveAttribute("title", "Cancelling…");
      expect(screen.getByRole("button", { name: "Cancel task Write the parser" })).toBeEnabled();

      answer.resolve();
      await waitFor(() => expect(within(row("Index the docs")).queryByRole("button", { name: ACTIONS })).toBeNull());
    });

    it("shows the Core's refusal and lets it be dismissed", async () => {
      const { core } = seed();
      core.cancelTask = async () => {
        throw errorDto("task.state_conflict", "The task already completed", { remediation: "Nothing to cancel." });
      };
      const { user } = await openTasks(core);
      await screen.findByText("6 tasks");

      await user.click(screen.getByRole("button", { name: "Cancel task Index the docs" }));

      const notice = await screen.findByRole("alert");
      expect(notice).toHaveTextContent("The task already completed");
      expect(notice).toHaveTextContent("Nothing to cancel.");
      await user.click(within(notice).getByRole("button", { name: "Dismiss" }));
      expect(screen.queryByRole("alert")).toBeNull();
      expect(screen.getByRole("button", { name: "Cancel task Index the docs" })).toBeEnabled();
    });
  });
});

describe("Tasks screen: New task", () => {
  /** The Tasks screen with the New task dialog open. */
  async function openDialog(core: FakeCore, selectAgent?: string) {
    const rendered = await renderApp(core);
    if (selectAgent) await rendered.user.click(card(selectAgent));
    await rendered.user.click(screen.getByRole("button", { name: "Tasks" }));
    await screen.findByRole("heading", { name: "Tasks" });
    await rendered.user.click(within(screen.getByRole("banner")).getByRole("button", { name: "New task" }));
    const dialog = within(await screen.findByRole("dialog", { name: "New task" }));
    return { ...rendered, dialog };
  }
  const create = (dialog: ReturnType<typeof within>) => dialog.getByRole("button", { name: "Create task" });

  it("creates an Objective with one Task from a title and a description, in the chosen project", async () => {
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "other" })],
      agents: [makeAgent({ display_name: "alpha", state: "READY" })],
    });
    const { user, dialog } = await openDialog(core);

    await user.selectOptions(dialog.getByRole("combobox", { name: "Project" }), "other");
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Add a retry to the uploader");
    await user.type(dialog.getByRole("textbox", { name: "Description" }), "It must back off,{Enter}and log each attempt.");
    await user.click(create(dialog));

    await waitFor(() => expect(core.callsTo("createObjective")).toHaveLength(1));
    // The task is not assigned to any Agent: the dispatcher chooses.
    expect(core.callsTo("createObjective")[0]).toEqual([
      {
        project_id: "project-2",
        title: "Add a retry to the uploader",
        tasks: [
          {
            key: "task",
            title: "Add a retry to the uploader",
            description: "It must back off,\nand log each attempt.",
          },
        ],
      },
    ]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // The Objective and its Task share the title, so it shows twice.
    expect(within(screen.getByRole("table", { name: "Tasks" })).getAllByText("Add a retry to the uploader")[0]).toBeInTheDocument();
  });

  it("starts on the project of the selected Agent", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY", project_id: "project-2" });
    const core = new FakeCore({
      projects: [makeProject(), makeProject({ project_id: "project-2", name: "other" })],
      agents: [alpha],
    });
    const { dialog } = await openDialog(core, "alpha");

    expect(dialog.getByRole("combobox", { name: "Project" })).toHaveValue("project-2");
  });

  it("waits for a title, and a task with no description is told its title", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user, dialog } = await openDialog(core);

    expect(create(dialog)).toBeDisabled();
    expect(create(dialog)).toHaveAttribute("title", "Write a title first");
    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Review the build");
    expect(create(dialog)).toBeEnabled();
    await user.click(create(dialog));

    await waitFor(() => expect(core.callsTo("createObjective")).toHaveLength(1));
    expect(core.callsTo("createObjective")[0][0]).toMatchObject({
      project_id: "project-1",
      tasks: [{ title: "Review the build", description: "Review the build" }],
    });
  });

  it("limits the title to 200 characters and turns control characters into spaces", async () => {
    const core = new FakeCore();
    const { user, dialog } = await openDialog(core);
    const title = dialog.getByRole("textbox", { name: "Title" });

    expect(title).toHaveAttribute("maxlength", "200");
    fireEvent.change(title, { target: { value: "Name\tValue" } });
    await user.click(create(dialog));

    await waitFor(() => expect(core.callsTo("createObjective")).toHaveLength(1));
    expect(core.callsTo("createObjective")[0][0]).toMatchObject({ title: "Name Value" });
  });

  it("creates with Ctrl+Enter and keeps Enter as a new line in the description", async () => {
    const core = new FakeCore();
    const { user, dialog } = await openDialog(core);

    await user.type(dialog.getByRole("textbox", { name: "Title" }), "First task");
    await user.type(dialog.getByRole("textbox", { name: "Description" }), "line one{Enter}line two");
    expect(core.callsTo("createObjective")).toEqual([]);
    await user.keyboard("{Control>}{Enter}{/Control}");

    await waitFor(() => expect(core.callsTo("createObjective")).toHaveLength(1));
    expect(core.callsTo("createObjective")[0][0]).toMatchObject({
      tasks: [{ description: "line one\nline two" }],
    });
  });

  it("keeps the dialog and its text and shows the Core's error when the Objective is refused", async () => {
    const core = new FakeCore();
    core.createObjective = async () => {
      throw errorDto("objective.invalid", "The description is too long", { remediation: "Shorten the instruction." });
    };
    const { user, dialog } = await openDialog(core);

    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Do everything");
    await user.click(create(dialog));

    const notice = await dialog.findByRole("alert");
    expect(notice).toHaveTextContent("The description is too long");
    expect(dialog.getByRole("textbox", { name: "Title" })).toHaveValue("Do everything");
    expect(create(dialog)).toBeEnabled();
    await user.click(within(notice).getByRole("button", { name: "Dismiss" }));
    expect(dialog.queryByRole("alert")).toBeNull();
  });

  it("creates once while the Core is answering", async () => {
    const core = new FakeCore();
    const answer = deferred<void>();
    const createObjective = core.createObjective.bind(core);
    core.createObjective = async (request) => {
      await answer.promise;
      return createObjective(request);
    };
    const { user, dialog } = await openDialog(core);

    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Slow one");
    await user.click(create(dialog));
    expect(create(dialog)).toBeDisabled();
    await user.keyboard("{Control>}{Enter}{/Control}");

    answer.resolve();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createObjective")).toHaveLength(1);
  });

  it("closes with Cancel or Escape and creates nothing", async () => {
    const core = new FakeCore();
    const { user, dialog } = await openDialog(core);

    await user.type(dialog.getByRole("textbox", { name: "Title" }), "Never mind");
    await user.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();

    await user.click(within(screen.getByRole("banner")).getByRole("button", { name: "New task" }));
    expect(await screen.findByRole("dialog", { name: "New task" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(core.callsTo("createObjective")).toEqual([]);
  });

  it("is reached from the New task button of a direct chat", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    await openChat(user, "alpha");

    await user.click(within(chatPane()).getByRole("button", { name: "New task" }));

    expect(await screen.findByRole("heading", { name: "Tasks" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Tasks" })).toHaveAttribute("aria-current", "page");
  });
});

describe("Chats: tasks strip", () => {
  it("lists only the Objectives that run or wait, and drops one once it ends", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    core.objectives = [makeObjective([{ title: "Summarise the repo", status: "RUNNING" }], { title: "Summarise" })];
    await renderChats(core);
    await within(tasksStrip()).findByRole("group", { name: "Objective Summarise" });
    const task = core.objectives[0].tasks[0];

    act(() =>
      core.updateTask(task.task_id, {
        status: "COMPLETED",
        result: { execution_id: "e-1", text: "The repo has 3 crates.", truncated: false },
      }),
    );

    // What the Task did is in the feed of the Agent that ran it, and in the Tasks list.
    await waitFor(() => expect(orchestrator().queryByRole("region", { name: "Tasks" })).toBeNull());
  });

  it("leads to the Tasks screen", async () => {
    const core = new FakeCore();
    core.objectives = [makeObjective([{ title: "Long job", status: "RUNNING" }], { title: "Jobs" })];
    const { user } = await renderChats(core);

    await user.click(await within(tasksStrip()).findByRole("button", { name: "View all tasks" }));

    expect(await screen.findByRole("heading", { name: "Tasks" })).toBeInTheDocument();
  });

  it("cancels a running Objective through the Core and drops it from the strip", async () => {
    const core = new FakeCore();
    const running = makeObjective([{ title: "Long job", status: "RUNNING" }, { title: "Next job", status: "CREATED" }], { title: "Jobs" });
    const done = makeObjective([{ title: "Old job", status: "COMPLETED" }], { title: "Done" });
    core.objectives = [running, done];
    const { user } = await renderChats(core);

    const cancel = await within(tasksStrip()).findByRole("button", { name: "Cancel objective Jobs" });
    expect(within(tasksStrip()).queryByRole("group", { name: "Objective Done" })).toBeNull();
    await user.click(cancel);

    expect(core.callsTo("cancelObjective")).toEqual([[running.objective_id]]);
    await waitFor(() => expect(orchestrator().queryByRole("region", { name: "Tasks" })).toBeNull());
  });

  it("shows the Core's error when a cancellation is refused", async () => {
    const core = new FakeCore();
    core.objectives = [makeObjective([{ title: "Long job", status: "RUNNING" }], { title: "Jobs" })];
    core.cancelObjective = async () => {
      throw errorDto("objective.not_found", "No such objective", { category: "internal" });
    };
    const { user } = await renderChats(core);

    await user.click(await within(tasksStrip()).findByRole("button", { name: "Cancel objective Jobs" }));

    expect(await orchestrator().findByRole("alert")).toHaveTextContent("No such objective");
    expect(within(tasksStrip()).getByRole("button", { name: "Cancel objective Jobs" })).toBeEnabled();
  });
});

describe("BUSY Agent", () => {
  it("shows BUSY on its card, takes no instruction and still stops", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY", current_execution_id: "execution-1" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);

    const inCard = within(card("alpha"));
    expect(inCard.getByRole("img", { name: "BUSY" })).toBeInTheDocument();

    await openChat(user, "alpha");
    const panel = within(chatPane());
    const box = panel.getByRole("textbox", { name: "Instruction for alpha" });
    expect(box).toBeDisabled();
    expect(box).toHaveAttribute("placeholder", "This agent is running a task. Cancel the task to send instructions.");
    expect(panel.getByRole("button", { name: "Send" })).toBeDisabled();
    expect(panel.getByRole("button", { name: "Send" })).toHaveAttribute(
      "title",
      "This agent is running a task. Cancel the task to send instructions.",
    );
    expect(panel.getByRole("button", { name: "Stop" })).toBeEnabled();

    await user.click(panel.getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]));
    expect(core.callsTo("sendToAgent")).toEqual([]);
  });

  it("frees the instruction box when the Task ends", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY", current_execution_id: "execution-1" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    const panel = within(chatPane());
    expect(panel.getByRole("textbox", { name: "Instruction for alpha" })).toBeDisabled();

    act(() => core.transition(alpha.agent_id, "READY", { current_execution_id: null }));

    await waitFor(() => expect(panel.getByRole("textbox", { name: "Instruction for alpha" })).toBeEnabled());
  });
});

describe("Tasks screen: routing decisions", () => {
  const GONE = "0192a000-0000-7000-8000-00000000dead";

  function routed() {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
    const beta = makeAgent({ display_name: "beta", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta] });
    core.objectives = [
      makeObjective([
        {
          title: "Route me",
          status: "RUNNING",
          attempts: [
            makeAttempt(alpha.agent_id, {
              attempt_number: 1,
              routing: {
                decision_id: "decision-1",
                mode: "auto",
                decided_at: "2026-10-04T12:00:00Z",
                considered: [
                  { agent_id: alpha.agent_id, runtime_id: "claude-code" },
                  { agent_id: beta.agent_id, runtime_id: "codex" },
                ],
                excluded: [
                  {
                    agent_id: GONE,
                    runtime_id: "opencode",
                    code: "route.missing_capability",
                    message: "The runtime has no interactive terminal",
                    rule: "needs-terminal",
                    missing: [],
                  },
                ],
                selected: { agent_id: alpha.agent_id, runtime_id: "claude-code" },
                fallbacks: [{ agent_id: beta.agent_id, runtime_id: "codex" }],
                selected_by: "routing.least_loaded",
                rule_applied: "prefer-idle",
                reasons: ["Least loaded agent that can take the task"],
              },
            }),
          ],
        },
        {
          title: "Old attempt",
          status: "COMPLETED",
          attempts: [makeAttempt(alpha.agent_id, { outcome: "COMPLETED" })],
        },
        {
          title: "Nobody fits",
          status: "READY",
          waiting: { code: "waiting.not_routable", message: "No agent can take it: none has the git capability", excluded: [] },
        },
      ]),
    ];
    return { core, alpha, beta };
  }

  const routingRows = () =>
    within(screen.getByRole("table", { name: "Tasks" }))
      .getAllByRole("row")
      .filter((candidate) => within(candidate).queryByText(/^Attempt \d+$/) !== null);

  it("shows the mode, the selected Agent and runtime and the rule applied, only for an attempt that has a decision", async () => {
    const { core } = routed();
    const { user } = await openTasks(core);
    // Closed by default: the table shows one line per task (WIT-58).
    expect(routingRows()).toHaveLength(0);
    await showTaskDetails(user, "Route me");
    await showTaskDetails(user, "Old attempt");

    const rows = routingRows();
    expect(rows).toHaveLength(1);
    const decision = within(rows[0]);
    expect(decision.getByText("Attempt 1")).toBeInTheDocument();
    expect(decision.getByText("auto")).toBeInTheDocument();
    expect(decision.getByText("alpha")).toBeInTheDocument();
    expect(decision.getByText("Claude Code")).toBeInTheDocument();
    expect(decision.getByText("rule prefer-idle")).toBeInTheDocument();
    // The attempt without a decision keeps its row as it was.
    expect(within(row("Old attempt")).getByText("1 · COMPLETED · alpha")).toBeInTheDocument();
  });

  it("keeps the fallbacks, the exclusions and the reasons behind a disclosure", async () => {
    const { core } = routed();
    const { user } = await openTasks(core);
    await showTaskDetails(user, "Route me");
    const decision = within(routingRows()[0]);
    const excluded = decision.getByText(/The runtime has no interactive terminal/);
    expect(excluded).not.toBeVisible();

    await user.click(decision.getByText("auto"));

    expect(excluded).toBeVisible();
    // An Agent the Core no longer lists is named by its id.
    expect(decision.getByText(GONE)).toBeVisible();
    expect(decision.getByText("route.missing_capability, rule needs-terminal")).toBeVisible();
    expect(decision.getByText("beta · codex")).toBeVisible();
    expect(decision.getByText("Least loaded agent that can take the task")).toBeVisible();
    // The stable code of why the selected Agent went first.
    expect(decision.getByText("Selected by")).toBeVisible();
    expect(decision.getByText("routing.least_loaded")).toBeVisible();
  });

  it("lists the Agents the Router excluded for a Task that waits, each with its code", async () => {
    const { core, beta } = routed();
    core.objectives = [
      makeObjective([
        {
          title: "Needs a heartbeat",
          status: "READY",
          waiting: {
            code: "waiting.no_eligible_agent",
            message: "No agent of the project can run it",
            excluded: [
              {
                agent_id: beta.agent_id,
                runtime_id: "codex",
                code: "routing.capability_missing",
                message: "runtime codex does not declare heartbeat",
                rule: null,
                missing: ["heartbeat"],
              },
            ],
          },
        },
        { title: "Plain wait", status: "READY", waiting: { code: "waiting.dependencies", message: "Waiting", excluded: [] } },
      ]),
    ];
    const { user } = await openTasks(core);
    await showTaskDetails(user, "Needs a heartbeat");
    await showTaskDetails(user, "Plain wait");

    const table = within(screen.getByRole("table", { name: "Tasks" }));
    expect(table.getAllByText(/^Router excluded/)).toHaveLength(1);
    const summary = table.getByText("Router excluded 1 agent");
    const reason = table.getByText(/runtime codex does not declare heartbeat/);
    expect(reason).not.toBeVisible();

    await user.click(summary);

    expect(reason).toBeVisible();
    expect(table.getByText("routing.capability_missing")).toBeVisible();
    expect(table.getByText("beta")).toBeVisible();
  });

  it("says when the Router selected nobody, and still shows a Task that waits because nothing is routable", async () => {
    const { core, alpha } = routed();
    core.objectives = [
      makeObjective([
        {
          title: "Nobody fits",
          status: "READY",
          waiting: { code: "waiting.not_routable", message: "No agent can take it: none has the git capability", excluded: [] },
          attempts: [
            makeAttempt(alpha.agent_id, {
              routing: {
                decision_id: "decision-2",
                mode: "policy",
                decided_at: "2026-10-04T12:00:00Z",
                considered: [],
                excluded: [],
                selected: null,
                fallbacks: [],
                selected_by: null,
                rule_applied: null,
                reasons: [],
              },
            }),
          ],
        },
      ]),
    ];
    const { user } = await openTasks(core);
    await showTaskDetails(user, "Nobody fits");

    const waiting = within(row("Nobody fits"));
    expect(waiting.getByText("No agent can take it: none has the git capability")).toHaveAttribute(
      "title",
      "No agent can take it: none has the git capability",
    );
    const decision = within(routingRows()[0]);
    expect(decision.getByText("policy")).toBeInTheDocument();
    expect(decision.getByText("No agent selected")).toBeInTheDocument();
    expect(decision.queryByText(/^rule /)).toBeNull();

    await user.click(decision.getByText("policy"));
    expect(decision.getAllByText("None")).toHaveLength(3);
  });
});

describe("Tasks screen: BLOCKED tasks (ADR 0020)", () => {
  function blocked(code: string, message: string) {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.objectives = [
      makeObjective([{ title: "Fix the slug", status: "BLOCKED", cause: { code, message } }], { title: "Slug" }),
    ];
    return core;
  }

  it("shows why it is blocked and lets a person approve it through the Core", async () => {
    const core = blocked("verification.failed", "`npm test` exited with 1 (expected 0)");
    const { user } = await openTasks(core);
    const cells = within(await waitFor(() => row("Fix the slug")));
    expect(cells.getByText("BLOCKED")).toBeInTheDocument();
    // The Core's sentence is a command line: the plain one shows, and the command is behind Show details.
    expect(cells.getByText(/The check for this task failed\./)).toBeInTheDocument();
    const table = within(screen.getByRole("table", { name: "Tasks" }));
    expect(table.queryByText("`npm test` exited with 1 (expected 0)")).toBeNull();
    await user.click(table.getByRole("button", { name: "Show details" }));
    expect(table.getByText("`npm test` exited with 1 (expected 0)")).toBeInTheDocument();
    expect(cells.getByRole("button", { name: "Retry task Fix the slug" })).toBeInTheDocument();
    expect(cells.getByRole("button", { name: "Cancel task Fix the slug" })).toBeInTheDocument();

    await user.click(cells.getByRole("button", { name: "Approve task Fix the slug" }));

    expect(core.callsTo("approveTask")).toHaveLength(1);
    await waitFor(() => expect(within(row("Fix the slug")).getByText("COMPLETED")).toBeInTheDocument());
  });

  it("offers only a retry when something other than the verification blocks it", async () => {
    const core = blocked("runtime.turn_failed", "The runtime said no");
    const { user } = await openTasks(core);
    const cells = within(await waitFor(() => row("Fix the slug")));
    expect(cells.queryByRole("button", { name: "Approve task Fix the slug" })).toBeNull();

    await user.click(cells.getByRole("button", { name: "Retry task Fix the slug" }));

    expect(core.callsTo("retryTask")).toHaveLength(1);
    await waitFor(() => expect(within(row("Fix the slug")).getByText("READY")).toBeInTheDocument());
  });

  /** A Task blocked by a failed `npm test`, with the attempt that ran it. */
  function failed() {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective(
        [
          {
            title: "Fix the slug",
            status: "BLOCKED",
            cause: { code: "verification.failed", message: "npm test exited with 1 (expected 0)" },
            attempts: [
              makeAttempt(alpha.agent_id, { outcome: "FAILED", verification: makeVerification() }),
            ],
          },
        ],
        { title: "Slug" },
      ),
    ];
    return { core, task: core.objectives[0].tasks[0] };
  }

  it("shows what the check did and the agent reported, and approves the attempt it showed", async () => {
    const { core, task } = failed();
    const { user } = await openTasks(core);
    // A BLOCKED task waits for the person: what the check did and the agent said are open before Approve.
    await screen.findByText("Verification · npm test exit 1 (expected 0)");

    expect(screen.getByText("npm test (expected exit 0, timeout 120 s)")).toBeVisible();
    expect(screen.getByText("failed · 1.9 s")).toBeVisible();
    expect(screen.getByText("AssertionError: 'ação-rápida' == 'acao-rapida'")).toBeVisible();
    expect(screen.getByText("I changed slug.js")).toBeVisible();

    await user.click(within(row("Fix the slug")).getByRole("button", { name: "Approve task Fix the slug" }));

    expect(core.callsTo("approveTask")).toEqual([[task.task_id, task.attempts[0].execution_id]]);
    await waitFor(() => expect(within(row("Fix the slug")).getByText("COMPLETED")).toBeInTheDocument());
    expect(await screen.findByText("Verification · npm test exit 1 (expected 0) · 1 decision")).toBeInTheDocument();
    await user.click(screen.getByText(/1 decision/));
    expect(screen.getByText(/^approve · desktop · user · /)).toBeInTheDocument();
  });

  it("shows the Core's refusal when the task moved on from the attempt shown, and decides nothing", async () => {
    const { core, task } = failed();
    const { user } = await openTasks(core);
    await screen.findByText("Verification · npm test exit 1 (expected 0)");
    // The Core got a newer attempt that the screen has not read yet.
    core.objectives[0].tasks[0].attempts.push(makeAttempt(task.attempts[0].agent_id, { attempt_number: 2 }));

    await user.click(within(row("Fix the slug")).getByRole("button", { name: "Retry task Fix the slug" }));

    expect(await screen.findByText("The task has moved on from the attempt you looked at")).toBeInTheDocument();
    expect(core.objectives[0].tasks[0].decisions).toEqual([]);
    expect(core.objectives[0].tasks[0].status).toBe("BLOCKED");
  });

  it("holds the buttons of a task while its decision is in flight, so a second click cannot repeat it", async () => {
    const { core } = failed();
    const answer = deferred<void>();
    const approveTask = core.approveTask.bind(core);
    core.approveTask = async (taskId, executionId) => {
      await answer.promise;
      return approveTask(taskId, executionId);
    };
    const { user } = await openTasks(core);
    const button = await screen.findByRole("button", { name: "Approve task Fix the slug" });

    await user.click(button);

    expect(button).toBeDisabled();
    expect(screen.getByRole("button", { name: "Retry task Fix the slug" })).toBeDisabled();
    await user.click(button);
    answer.resolve();
    await waitFor(() => expect(within(row("Fix the slug")).getByText("COMPLETED")).toBeInTheDocument());
    expect(core.callsTo("approveTask")).toHaveLength(1);
  });
});
