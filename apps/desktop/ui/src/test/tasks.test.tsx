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

/** The buttons a task's page offers to decide on it. */
const ACTIONS = /^(Approve|Retry|Move|Cancel) task /;

type User = { click(element: Element): Promise<void> };

/** The row of the list named `title`: a Task, or an Objective whose Tasks sit under it. */
const row = (title: string) => within(screen.getByRole("table", { name: "Tasks" })).getByRole("row", { name: title });

/** The titles of the rows in one group of the list (In progress, In review, Backlog, Done), sorted. */
const titles = (group: string) =>
  within(screen.getByRole("region", { name: group }))
    .getAllByRole("row")
    .map((candidate) => candidate.getAttribute("aria-label"))
    .sort();

/** Opens the page of the task named `title` with a click on its row (WIT-61), the way an issue opens. */
async function openTask(user: User, title: string) {
  await user.click(await within(screen.getByRole("table", { name: "Tasks" })).findByRole("row", { name: title }));
  await screen.findByRole("heading", { level: 1, name: title });
}

/** Back from a task's page to the list. */
async function backToList(user: User) {
  await user.click(within(screen.getByRole("navigation", { name: "Breadcrumb" })).getByRole("button", { name: "Tasks" }));
}

/** The status the open task's page writes out. */
const statusWord = () => screen.getByText("Status", { selector: "dt" }).nextElementSibling?.textContent;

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
  it("is reached from the sidebar and lists every Task in its group, a parent with how many of its Tasks are done", async () => {
    const { core } = seed();
    await openTasks(core);

    expect(screen.getByRole("button", { name: "Tasks" })).toHaveAttribute("aria-current", "page");
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
    expect(await screen.findByText("6 tasks")).toBeInTheDocument();
    // No panel beside the list (WIT-47).
    expect(screen.queryByRole("complementary")).toBeNull();

    // An Objective sits where its most urgent Task does, with its Tasks under it (WIT-61).
    expect(titles("In progress")).toEqual(["Document the parser", "Parser", "Write the parser"]);
    expect(titles("Backlog")).toEqual(["Index the docs"]);
    expect(titles("Done")).toEqual(["Archive the old tables", "Database", "Fix the login", "Migrate the database"]);
    expect(screen.queryByRole("region", { name: "In review" })).toBeNull();
    expect(within(row("Parser")).getByText("0/2")).toHaveAttribute("title", "0 of 2 done");
    expect(row("Parser")).toHaveAttribute("aria-expanded", "true");
  });

  it("opens a Task on a click with why it waits or ended, and goes back to the list", async () => {
    const { core } = seed();
    const { user } = await openTasks(core);

    await openTask(user, "Index the docs");
    expect(screen.getByText("No agent is ready to take it")).toBeInTheDocument();
    expect(statusWord()).toBe("Ready");

    await backToList(user);
    await openTask(user, "Migrate the database");
    expect(screen.getByText("The runtime failed twice")).toBeInTheDocument();
    expect(statusWord()).toBe("Failed");

    await backToList(user);
    await openTask(user, "Fix the login");
    expect(screen.getByText(/^Fixed in auth\.rs/)).toBeInTheDocument();
    expect(statusWord()).toBe("Done");
  });

  it("shows a long result in full and says when the Core truncated it", async () => {
    const core = new FakeCore();
    core.objectives = [
      makeObjective([{ title: "Long one", status: "COMPLETED", result: { execution_id: "e", text: "x".repeat(400), truncated: true } }]),
    ];
    const { user } = await openTasks(core);
    await openTask(user, "Long one");

    expect(screen.getByText("x".repeat(400))).toBeInTheDocument();
    expect(screen.getByText("(truncated)")).toBeInTheDocument();
  });

  it("says when a completed Task reported no final message", async () => {
    const core = new FakeCore();
    core.objectives = [makeObjective([{ title: "Silent", status: "COMPLETED", result: { execution_id: "e", text: null, truncated: false } }])];
    const { user } = await openTasks(core);
    await openTask(user, "Silent");

    expect(screen.getByText("Finished without a final message.")).toBeInTheDocument();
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

  it("follows the Core without polling: a Task that moves changes group", async () => {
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

    await waitFor(() => expect(titles("In progress")).toContain("Index the docs"));
    expect(screen.queryByRole("region", { name: "Backlog" })).toBeNull();
    expect(core.callsTo("listObjectives").length).toBe(reads + 1);
  });

  describe("Cancel", () => {
    it("is offered only for Tasks that have not ended, named after the Task", async () => {
      const { core } = seed();
      const { user } = await openTasks(core);

      for (const title of ["Write the parser", "Document the parser", "Index the docs"]) {
        await openTask(user, title);
        expect(screen.getByRole("button", { name: `Cancel task ${title}` })).toBeInTheDocument();
        await backToList(user);
      }
      for (const title of ["Fix the login", "Migrate the database", "Archive the old tables"]) {
        await openTask(user, title);
        expect(screen.queryByRole("button", { name: ACTIONS })).toBeNull();
        await backToList(user);
      }
    });

    it("is in the right-click menu of a Task that has not ended", async () => {
      const { core } = seed();
      const { user } = await openTasks(core);
      await screen.findByText("6 tasks");

      fireEvent.contextMenu(row("Index the docs"));
      expect(await screen.findByRole("menuitem", { name: "Cancel" })).toBeInTheDocument();
      fireEvent.contextMenu(row("Fix the login"));
      expect(await screen.findByRole("menu", { name: "Actions for Fix the login" })).toBeInTheDocument();
      expect(screen.queryByRole("menuitem", { name: "Cancel" })).toBeNull();

      await user.click(screen.getByRole("menuitem", { name: "Open" }));
      expect(await screen.findByRole("heading", { level: 1, name: "Fix the login" })).toBeInTheDocument();
    });

    it("cancels through the Core and shows the Task cancelled", async () => {
      const { core } = seed();
      const { user } = await openTasks(core);
      const target = core.objectives[3].tasks[0];
      await openTask(user, "Index the docs");

      await user.click(screen.getByRole("button", { name: "Cancel task Index the docs" }));

      expect(core.callsTo("cancelTask")).toEqual([[target.task_id]]);
      await waitFor(() => expect(statusWord()).toBe("Cancelled"));
      expect(screen.getByText("Cancelled by the user")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: ACTIONS })).toBeNull();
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
      await openTask(user, "Index the docs");

      await user.click(screen.getByRole("button", { name: "Cancel task Index the docs" }));
      expect(screen.getByRole("button", { name: "Cancel task Index the docs" })).toBeDisabled();

      answer.resolve();
      await waitFor(() => expect(screen.queryByRole("button", { name: ACTIONS })).toBeNull());
    });

    it("shows the Core's refusal and lets it be dismissed", async () => {
      const { core } = seed();
      core.cancelTask = async () => {
        throw errorDto("task.state_conflict", "The task already completed", { remediation: "Nothing to cancel." });
      };
      const { user } = await openTasks(core);
      await openTask(user, "Index the docs");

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

  /** The routing decisions on the open task's page, one disclosure per attempt that has one. */
  const decisions = () => screen.queryAllByText(/^Attempt \d+$/).map((attempt) => attempt.closest("details") as HTMLElement);

  it("shows the mode, the selected Agent and runtime and the rule applied, only for an attempt that has a decision", async () => {
    const { core } = routed();
    const { user } = await openTasks(core);
    // The list shows one line per task; the decision is on the task's page.
    await openTask(user, "Old attempt");
    expect(decisions()).toHaveLength(0);
    await backToList(user);
    await openTask(user, "Route me");

    expect(decisions()).toHaveLength(1);
    const decision = within(decisions()[0]);
    expect(decision.getByText("Attempt 1")).toBeInTheDocument();
    expect(decision.getByText("auto")).toBeInTheDocument();
    expect(decision.getByText("alpha")).toBeInTheDocument();
    expect(decision.getByText("Claude Code")).toBeInTheDocument();
    expect(decision.getByText("rule prefer-idle")).toBeInTheDocument();
  });

  it("keeps the fallbacks, the exclusions and the reasons behind a disclosure", async () => {
    const { core } = routed();
    const { user } = await openTasks(core);
    await openTask(user, "Route me");
    const decision = within(decisions()[0]);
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
    await openTask(user, "Plain wait");
    expect(screen.queryByText(/^Router excluded/)).toBeNull();
    await backToList(user);
    await openTask(user, "Needs a heartbeat");

    const summary = screen.getByText("Router excluded 1 agent");
    const exclusions = within(summary.closest("details") as HTMLElement);
    const reason = exclusions.getByText(/runtime codex does not declare heartbeat/);
    expect(reason).not.toBeVisible();

    await user.click(summary);

    expect(reason).toBeVisible();
    expect(exclusions.getByText("routing.capability_missing")).toBeVisible();
    expect(exclusions.getByText("beta")).toBeVisible();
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
    await openTask(user, "Nobody fits");

    expect(screen.getByText("No agent can take it: none has the git capability")).toBeInTheDocument();
    const decision = within(decisions()[0]);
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

  it("sits under In review, shows why it is blocked and lets a person approve it through the Core", async () => {
    const core = blocked("verification.failed", "`npm test` exited with 1 (expected 0)");
    const { user } = await openTasks(core);
    await waitFor(() => expect(titles("In review")).toEqual(["Fix the slug"]));
    // The list offers the approval at once, beside the row.
    expect(within(row("Fix the slug")).getByRole("button", { name: "Approve task Fix the slug" })).toBeInTheDocument();
    await openTask(user, "Fix the slug");
    expect(statusWord()).toBe("In review");
    // The Core's sentence is a command line: the plain one shows, and the command is behind Show details.
    expect(screen.getByText(/The check for this task failed\./)).toBeInTheDocument();
    expect(screen.queryByText("`npm test` exited with 1 (expected 0)")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText("`npm test` exited with 1 (expected 0)")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry task Fix the slug" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel task Fix the slug" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Approve task Fix the slug" }));

    expect(core.callsTo("approveTask")).toHaveLength(1);
    await waitFor(() => expect(statusWord()).toBe("Done"));
  });

  it("offers only a retry when something other than the verification blocks it", async () => {
    const core = blocked("runtime.turn_failed", "The runtime said no");
    const { user } = await openTasks(core);
    await openTask(user, "Fix the slug");
    expect(screen.queryByRole("button", { name: "Approve task Fix the slug" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "Retry task Fix the slug" }));

    expect(core.callsTo("retryTask")).toHaveLength(1);
    await waitFor(() => expect(statusWord()).toBe("Ready"));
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
    await openTask(user, "Fix the slug");
    // A BLOCKED task waits for the person: what the check did and the agent said are open before Approve.
    expect(screen.getByText("Verification · npm test exit 1 (expected 0)")).toBeInTheDocument();

    expect(screen.getByText("npm test (expected exit 0, timeout 120 s)")).toBeVisible();
    expect(screen.getByText("failed · 1.9 s")).toBeVisible();
    expect(screen.getByText("AssertionError: 'ação-rápida' == 'acao-rapida'")).toBeVisible();
    expect(screen.getByText("I changed slug.js")).toBeVisible();

    await user.click(screen.getByRole("button", { name: "Approve task Fix the slug" }));

    expect(core.callsTo("approveTask")).toEqual([[task.task_id, task.attempts[0].execution_id]]);
    await waitFor(() => expect(statusWord()).toBe("Done"));
    expect(await screen.findByText("Verification · npm test exit 1 (expected 0) · 1 decision")).toBeInTheDocument();
    await user.click(screen.getByText(/1 decision/));
    expect(screen.getByText(/^approve · desktop · user · /)).toBeInTheDocument();
  });

  it("shows the Core's refusal when the task moved on from the attempt shown, and decides nothing", async () => {
    const { core, task } = failed();
    const { user } = await openTasks(core);
    await openTask(user, "Fix the slug");
    // The Core got a newer attempt that the screen has not read yet.
    core.objectives[0].tasks[0].attempts.push(makeAttempt(task.attempts[0].agent_id, { attempt_number: 2 }));

    await user.click(screen.getByRole("button", { name: "Retry task Fix the slug" }));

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
    await openTask(user, "Fix the slug");
    const button = screen.getByRole("button", { name: "Approve task Fix the slug" });

    await user.click(button);

    expect(button).toBeDisabled();
    expect(screen.getByRole("button", { name: "Retry task Fix the slug" })).toBeDisabled();
    await user.click(button);
    answer.resolve();
    await waitFor(() => expect(statusWord()).toBe("Done"));
    expect(core.callsTo("approveTask")).toHaveLength(1);
  });
});
