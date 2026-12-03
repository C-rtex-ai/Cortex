import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { HandoffDto } from "../api/types";
import {
  FakeCore,
  deferred,
  errorDto,
  makeAgent,
  makeAttempt,
  makeObjective,
} from "./fakeCore";
import { openPage, renderApp as renderWindow } from "./renderApp";

/** The window on Chats, whose main group shows the Objectives that run (WIT-47: the console is gone). */
async function renderApp(...args: Parameters<typeof renderWindow>) {
  const rendered = await renderWindow(...args);
  await openPage(rendered.user, "Chats");
  return rendered;
}

const orchestrator = () => within(screen.getByRole("region", { name: "Main group" }));
const log = () => orchestrator().getByRole("region", { name: "Tasks" });

async function openTasks(core: FakeCore) {
  const rendered = await renderWindow(core);
  await rendered.user.click(screen.getByRole("button", { name: "Tasks" }));
  await screen.findByRole("heading", { name: "Tasks" });
  return rendered;
}

/** One running Task and one that waits for it, in the Objective "Jobs". */
function jobs() {
  const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
  const core = new FakeCore({ agents: [alpha] });
  const objective = makeObjective(
    [
      {
        task_id: "t-run",
        title: "Long job",
        status: "RUNNING",
        attempts: [makeAttempt(alpha.agent_id, { attempt_number: 1 })],
      },
      {
        task_id: "t-next",
        title: "Next job",
        status: "CREATED",
        dependencies: ["t-run"],
        waiting: { code: "waiting.dependencies", message: "Waiting for Long job", excluded: [] },
      },
    ],
    { title: "Jobs" },
  );
  core.objectives = [objective];
  return { core, alpha, objective };
}

describe("Console tasks: pause and resume (S15 actions, S16 surface)", () => {
  it("pauses an Objective, says what the pause does, and resumes it", async () => {
    const { core, objective } = jobs();
    const { user } = await renderApp(core);

    await user.click(await within(log()).findByRole("button", { name: "Pause objective Jobs" }));

    expect(core.callsTo("pauseObjective")).toEqual([[objective.objective_id, "drain", undefined]]);
    const entry = within(await within(log()).findByRole("group", { name: "Objective Jobs" }));
    expect(await entry.findByText("PAUSED")).toBeInTheDocument();
    expect(entry.getByText("Paused · running attempts end by themselves")).toBeInTheDocument();
    expect(entry.queryByRole("button", { name: "Pause objective Jobs" })).toBeNull();
    // A pause that only drains may still be tightened, and the Objective still cancels.
    expect(entry.getByRole("button", { name: /^Pause objective Jobs and interrupt/ })).toBeEnabled();
    expect(entry.getByRole("button", { name: "Cancel objective Jobs" })).toBeEnabled();

    await user.click(entry.getByRole("button", { name: "Resume objective Jobs" }));

    expect(core.callsTo("resumeObjective")).toEqual([[objective.objective_id, undefined]]);
    await waitFor(() => expect(entry.queryByText(/^Paused/)).toBeNull());
    expect(entry.getByRole("button", { name: "Pause objective Jobs" })).toBeEnabled();
  });

  it("interrupts the running turns when asked, and then offers only the resume", async () => {
    const { core, objective } = jobs();
    const { user } = await renderApp(core);

    await user.click(await within(log()).findByRole("button", { name: /^Pause objective Jobs and interrupt/ }));

    expect(core.callsTo("pauseObjective")).toEqual([[objective.objective_id, "interrupt", undefined]]);
    const entry = within(await within(log()).findByRole("group", { name: "Objective Jobs" }));
    expect(await entry.findByText("Paused · running turns interrupted")).toBeInTheDocument();
    expect(entry.queryByRole("button", { name: /and interrupt/ })).toBeNull();
    expect(entry.getByRole("button", { name: "Resume objective Jobs" })).toBeEnabled();
    expect(core.objectives[0].tasks[0].attempts[0].outcome).toBe("CANCELLED");
  });

  it("works from the keyboard", async () => {
    const { core, objective } = jobs();
    const { user } = await renderApp(core);
    const pause = await within(log()).findByRole("button", { name: "Pause objective Jobs" });

    pause.focus();
    await user.keyboard("{Enter}");

    await waitFor(() => expect(core.callsTo("pauseObjective")).toEqual([[objective.objective_id, "drain", undefined]]));
    const resume = await within(log()).findByRole("button", { name: "Resume objective Jobs" });
    resume.focus();
    await user.keyboard(" ");
    await waitFor(() => expect(core.callsTo("resumeObjective")).toHaveLength(1));
  });

  it("holds the controls of an Objective while a decision about it is in flight", async () => {
    const { core } = jobs();
    const answer = deferred<void>();
    const pause = core.pauseObjective.bind(core);
    core.pauseObjective = async (objectiveId, policy, note) => {
      await answer.promise;
      return pause(objectiveId, policy, note);
    };
    const { user } = await renderApp(core);
    const button = await within(log()).findByRole("button", { name: "Pause objective Jobs" });

    await user.click(button);

    expect(button).toBeDisabled();
    expect(within(log()).getByRole("button", { name: "Cancel objective Jobs" })).toBeDisabled();
    await user.click(button);
    answer.resolve();
    await within(log()).findByRole("button", { name: "Resume objective Jobs" });
    expect(core.callsTo("pauseObjective")).toHaveLength(1);
  });

  it("shows the Core's refusal and keeps the controls", async () => {
    const { core } = jobs();
    core.pauseObjective = async () => {
      throw errorDto("objective.state_conflict", "Every task of the objective has ended");
    };
    const { user } = await renderApp(core);

    await user.click(await within(log()).findByRole("button", { name: "Pause objective Jobs" }));

    expect(await orchestrator().findByRole("alert")).toHaveTextContent("Every task of the objective has ended");
    expect(within(log()).getByRole("button", { name: "Pause objective Jobs" })).toBeEnabled();
  });

  it("shows a pause made somewhere else (an MCP client) without any action here", async () => {
    const { core, objective } = jobs();
    await renderApp(core);
    await within(log()).findByRole("button", { name: "Pause objective Jobs" });

    await act(async () => {
      await core.pauseObjective(objective.objective_id, "drain", "lunch");
    });

    expect(await within(log()).findByText("Paused · running attempts end by themselves · lunch")).toBeInTheDocument();
  });

  it("shows the Core's state whatever the order or the number of its events", async () => {
    const { core, objective } = jobs();
    await renderApp(core);
    await within(log()).findByRole("button", { name: "Pause objective Jobs" });
    await act(async () => {
      await core.pauseObjective(objective.objective_id);
      await core.resumeObjective(objective.objective_id);
    });

    // The announcements of both decisions arrive again, late and in the wrong order.
    act(() => {
      core.emit("objective.paused", { objective_id: objective.objective_id, generation: 1 });
      core.emit("objective.resumed", { objective_id: objective.objective_id, generation: 2 });
      core.emit("objective.paused", { objective_id: objective.objective_id, generation: 1 });
      core.emit("objective.paused", { objective_id: objective.objective_id, generation: 1 });
    });

    await within(log()).findByRole("button", { name: "Pause objective Jobs" });
    await waitFor(() => expect(core.callsTo("listObjectives").length).toBeGreaterThan(4));
    expect(within(log()).queryByRole("button", { name: "Resume objective Jobs" })).toBeNull();
    expect(within(log()).queryByText(/^Paused/)).toBeNull();
    expect(core.objectives[0].flow.generation).toBe(2);
  });

  it("catches up on what happened before it was listening", async () => {
    const { core, objective } = jobs();
    const subscribed = deferred<void>();
    const onEvent = core.onEvent.bind(core);
    core.onEvent = async (handler) => {
      await subscribed.promise;
      return onEvent(handler);
    };
    await renderApp(core, { awaitLoad: false });
    // The strip appears once the Objectives are read.
    await within(await orchestrator().findByRole("region", { name: "Tasks" })).findByRole("button", {
      name: "Pause objective Jobs",
    });

    // Nobody hears this announcement: the subscription is not made yet.
    await act(async () => {
      await core.pauseObjective(objective.objective_id);
    });
    await act(async () => subscribed.resolve());

    expect(await within(log()).findByRole("button", { name: "Resume objective Jobs" })).toBeEnabled();
  });
});

/** Setup, then Backend and Frontend in parallel, then Ship: the graph of the Objective "Build". */
function build() {
  const alpha = makeAgent({ display_name: "alpha", state: "READY" });
  const beta = makeAgent({ display_name: "beta", state: "READY" });
  const core = new FakeCore({ agents: [alpha, beta] });
  const handoff: HandoffDto = {
    version: 1,
    source: {
      execution_id: "execution-setup",
      task_id: "t-setup",
      objective_id: "objective-build",
      project_id: "project-1",
      attempt_number: 1,
    },
    outcome: {
      status: "completed",
      summary: "Added the parser",
      truncated: false,
      artifacts: [{ path: "src/parser.rs", bytes: 120, sha256: "ab12" }],
      refused: [{ path: "docs/parser.md", reason: "missing" }],
      evidence: { kind: "verification", execution_id: "execution-setup", fingerprint: "f1", exit_code: 0 },
    },
  };
  core.objectives = [
    makeObjective(
      [
        {
          task_id: "t-setup",
          title: "Setup",
          status: "COMPLETED",
          attempts: [
            makeAttempt(alpha.agent_id, {
              execution_id: "execution-setup",
              outcome: "COMPLETED",
              handoff,
              workspace: { path: "C:/work/wt/t-setup", branch: "cortex/t-setup", base: "c0ffee" },
            }),
          ],
          result: {
            execution_id: "execution-setup",
            text: "Done",
            truncated: false,
            evidence: { kind: "verification", execution_id: "execution-setup", fingerprint: "f1", exit_code: 0 },
          },
        },
        {
          task_id: "t-back",
          title: "Backend",
          status: "RUNNING",
          dependencies: ["t-setup"],
          attempts: [makeAttempt(alpha.agent_id, { attempt_number: 1 })],
        },
        {
          task_id: "t-front",
          title: "Frontend",
          status: "READY",
          dependencies: ["t-setup"],
          waiting: { code: "waiting.no_available_agent", message: "No agent is ready to take it", excluded: [] },
        },
        {
          task_id: "t-ship",
          title: "Ship",
          status: "CREATED",
          dependencies: ["t-back", "t-front"],
          waiting: { code: "waiting.dependencies", message: "Waiting for Backend, Frontend", excluded: [] },
        },
      ],
      { title: "Build", objective_id: "objective-build" },
    ),
  ];
  return { core, alpha, beta };
}

/** Opens the page of the task named `title` with a click on its row (WIT-61). */
async function openTask(user: { click(element: Element): Promise<void> }, title: string) {
  await user.click(await within(screen.getByRole("table", { name: "Tasks" })).findByRole("row", { name: title }));
  await screen.findByRole("heading", { level: 1, name: title });
}

async function backToList(user: { click(element: Element): Promise<void> }) {
  await user.click(within(screen.getByRole("navigation", { name: "Breadcrumb" })).getByRole("button", { name: "Tasks" }));
}

/** The tasks a property of the open task's page names ("Waits for", "Unblocks"), or null without it. */
function linked(property: string): string[] | null {
  const term = screen.queryByText(property, { selector: "dt" });
  if (!term) return null;
  return Array.from(term.nextElementSibling!.children).map((item) => item.textContent ?? "");
}

describe("Tasks screen: the graph, the evidence and the move (S16)", () => {
  it("shows what each Task waits for and what it unblocks", async () => {
    const { core } = build();
    const { user } = await openTasks(core);

    await openTask(user, "Setup");
    expect(linked("Waits for")).toBeNull();
    expect(linked("Unblocks")).toEqual(["Backend", "Frontend"]);
    await backToList(user);
    // Backend and Frontend wait for the same Task and are waited for by the same Task: they run in parallel.
    await openTask(user, "Frontend");
    expect(linked("Waits for")).toEqual(["Setup"]);
    expect(linked("Unblocks")).toEqual(["Ship"]);
    await backToList(user);
    await openTask(user, "Ship");
    expect(linked("Waits for")).toEqual(["Backend", "Frontend"]);
    expect(linked("Unblocks")).toBeNull();
  });

  it("shows no graph for a Task alone in its Objective", async () => {
    const core = new FakeCore();
    core.objectives = [makeObjective([{ title: "Alone", status: "READY" }])];
    const { user } = await openTasks(core);
    await openTask(user, "Alone");

    expect(linked("Waits for")).toBeNull();
    expect(linked("Unblocks")).toBeNull();
  });

  it("gives access to why a Task is complete, what it handed over and where it ran", async () => {
    const { core } = build();
    const { user } = await openTasks(core);
    await openTask(user, "Setup");

    expect(await screen.findByText("Evidence · verification passed (exit 0) · Handed over")).toBeInTheDocument();
    expect(screen.getByText("src/parser.rs · 120 bytes")).toBeInTheDocument();
    expect(screen.getByText("docs/parser.md not handed over: missing")).toBeInTheDocument();
    expect(screen.getByText("attempt 1: Added the parser")).toBeInTheDocument();
    expect(screen.getByText("cortex/t-setup · C:/work/wt/t-setup")).toBeInTheDocument();
  });

  it("moves a Task that waits to another Agent of its project, as of the attempt shown", async () => {
    const { core, beta } = build();
    const { user } = await openTasks(core);
    await openTask(user, "Frontend");

    await user.click(screen.getByRole("button", { name: "Move task Frontend to another agent" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Agent for task Frontend" }), beta.agent_id);
    await user.click(screen.getByRole("button", { name: "Confirm the move of task Frontend" }));

    expect(core.callsTo("reassignTask")).toEqual([["t-front", beta.agent_id, undefined, undefined]]);
    await waitFor(() => expect(screen.queryByRole("combobox", { name: "Agent for task Frontend" })).toBeNull());
    expect(await screen.findByText("1 move")).toBeInTheDocument();
    expect(core.objectives[0].tasks[2].assigned_agent_id).toBe(beta.agent_id);
  });

  it("moves a Task to any eligible Agent when none is chosen", async () => {
    const { core, beta } = build();
    core.objectives[0].tasks[2].assigned_agent_id = beta.agent_id;
    const { user } = await openTasks(core);
    await openTask(user, "Frontend");

    await user.click(screen.getByRole("button", { name: "Move task Frontend to another agent" }));
    const choice = screen.getByRole("combobox", { name: "Agent for task Frontend" });
    expect(choice).toHaveValue(beta.agent_id);
    await user.selectOptions(choice, "");
    await user.click(screen.getByRole("button", { name: "Confirm the move of task Frontend" }));

    expect(core.callsTo("reassignTask")).toEqual([["t-front", null, undefined, undefined]]);
  });

  it("offers the move only for a Task that waits", async () => {
    const { core } = build();
    const { user } = await openTasks(core);

    for (const [title, offered] of [["Frontend", true], ["Ship", true], ["Backend", false], ["Setup", false]] as const) {
      await openTask(user, title);
      const move = screen.queryByRole("button", { name: `Move task ${title} to another agent` });
      if (offered) expect(move).toBeEnabled();
      else expect(move).toBeNull();
      await backToList(user);
    }
  });

  it("shows the Core's refusal of a move and keeps the form open", async () => {
    const { core } = build();
    core.reassignTask = async () => {
      throw errorDto("task.state_conflict", "Its last attempt is still ending on agent alpha");
    };
    const { user } = await openTasks(core);
    await openTask(user, "Frontend");

    await user.click(screen.getByRole("button", { name: "Move task Frontend to another agent" }));
    await user.click(screen.getByRole("button", { name: "Confirm the move of task Frontend" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Its last attempt is still ending on agent alpha");
    expect(screen.getByRole("combobox", { name: "Agent for task Frontend" })).toBeInTheDocument();
  });

  it("closes the form without moving anything", async () => {
    const { core } = build();
    const { user } = await openTasks(core);
    await openTask(user, "Frontend");

    const move = screen.getByRole("button", { name: "Move task Frontend to another agent" });
    await user.click(move);
    expect(move).toHaveAttribute("aria-expanded", "true");
    await user.click(move);

    expect(screen.queryByRole("combobox", { name: "Agent for task Frontend" })).toBeNull();
    expect(core.callsTo("reassignTask")).toEqual([]);
  });
});
