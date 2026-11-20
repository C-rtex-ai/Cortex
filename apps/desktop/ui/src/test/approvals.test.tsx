import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent, makeApproval, makeAttempt, makeObjective, makeVerification } from "./fakeCore";
import { renderApp, openPage } from "./renderApp";

describe("Approvals", () => {
  it("counts the waiting requests in the sidebar as they arrive", async () => {
    const core = new FakeCore();
    await renderApp(core);
    expect(screen.queryByRole("img", { name: /pending approval/ })).toBeNull();

    act(() => {
      core.askApproval();
      core.askApproval();
    });

    expect(await screen.findByRole("img", { name: "2 pending approval requests" })).toBeInTheDocument();
  });

  it("lists what waits with its risk, and Allow or Deny decides it", async () => {
    const core = new FakeCore();
    const shell = core.askApproval({ summary: "cargo test", risk: "uncertain" });
    const push = core.askApproval({ summary: "git push --force", risk: "high", reason: "approval.dangerous_command" });
    core.approvals.push(makeApproval({ state: "allowed", decided_by: "automatic", tool: "Read", summary: "src/a.rs", risk: "low" }));
    const { user } = await renderApp(core);
    await openPage(user, "Approvals");
    await screen.findByText("2 waiting");

    const waiting = within(screen.getByRole("region", { name: "Waiting for you" }));
    const pushRow = within(waiting.getByRole("listitem", { name: "Bash git push --force" }));
    expect(pushRow.getByText("high risk")).toBeInTheDocument();
    // Why it is risky is said in words; the rule's code and the agent's id are behind Show details.
    expect(pushRow.getByText(/Looks like a dangerous command/)).toBeInTheDocument();
    expect(pushRow.queryByText("approval.dangerous_command")).toBeNull();
    await user.click(pushRow.getByRole("button", { name: "Show details" }));
    expect(pushRow.getByText("approval.dangerous_command")).toBeInTheDocument();
    const decided = within(screen.getByRole("region", { name: "Decided" }));
    expect(decided.getByText(/allowed by Automatic Decisions/)).toBeInTheDocument();

    await user.click(pushRow.getByRole("button", { name: "Deny" }));
    await user.click(within(waiting.getByRole("listitem", { name: "Bash cargo test" })).getByRole("button", { name: "Allow" }));

    expect(core.callsTo("decideApproval")).toEqual([
      [push.approval_id, false],
      [shell.approval_id, true],
    ]);
    expect(await screen.findByText("No agent is waiting for a permission.")).toBeInTheDocument();
    expect(decided.getAllByText(/by you/)).toHaveLength(2);
  });

  it("shows an in-app notice for a request, and Review opens the screen", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);

    act(() => {
      core.askApproval({ tool: "WebFetch" });
    });

    const notices = within(await screen.findByRole("log", { name: "Notices" }));
    expect(notices.getByText("WebFetch waits for your approval")).toBeInTheDocument();
    await user.click(notices.getByRole("button", { name: "Review" }));
    expect(await screen.findByRole("heading", { name: "Approvals" })).toBeInTheDocument();
    expect(screen.queryByRole("log", { name: "Notices" })).toBeNull();
  });

  it("notices a task that completed or failed, as the preferences allow", async () => {
    const core = new FakeCore();
    core.preferences.notify_task_failed = false;
    const { user } = await renderApp(core);

    act(() => {
      core.emit("task.completed", { task_id: "task-9", to: "COMPLETED" });
      core.emit("task.failed", { task_id: "task-8", to: "FAILED" });
    });

    const notices = within(await screen.findByRole("log", { name: "Notices" }));
    expect(notices.getByText("Task task-9 completed")).toBeInTheDocument();
    expect(notices.queryByText(/task-8/)).toBeNull();
    await user.click(notices.getByRole("button", { name: "Dismiss notice" }));
    await waitFor(() => expect(screen.queryByRole("log", { name: "Notices" })).toBeNull());
  });

  it("shows no notice for a request when approval notices are off", async () => {
    const core = new FakeCore();
    core.preferences.notify_approval_required = false;
    await renderApp(core);
    await waitFor(() => expect(core.callsTo("getPreferences")).toHaveLength(1));

    act(() => {
      core.askApproval();
    });

    await screen.findByRole("img", { name: "1 pending approval request" });
    expect(screen.queryByRole("log", { name: "Notices" })).toBeNull();
  });
});

describe("Approvals: task verification (ADR 0020, ADR 0044)", () => {
  /** One Task held by a failed check, one held by something else, and a running one. */
  function held() {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [
      makeObjective(
        [
          {
            title: "Fix the slug",
            status: "BLOCKED",
            // A command line in the Core's sentence: the plain title shows, the command waits behind Show details.
            cause: { code: "verification.failed", message: "`npm test` exited with 1 (expected 0)" },
            attempts: [makeAttempt(alpha.agent_id, { outcome: "FAILED", verification: makeVerification() })],
          },
          { title: "Other", status: "BLOCKED", cause: { code: "runtime.turn_failed", message: "The runtime said no" } },
          { title: "Busy", status: "RUNNING" },
        ],
        { title: "Slug" },
      ),
    ];
    return { core, task: core.objectives[0].tasks[0] };
  }

  const group = () => within(screen.getByRole("region", { name: "Task verification" }));

  it("lists only the tasks the check holds, with what it found, and counts them with the permissions", async () => {
    const { core } = held();
    core.askApproval({ summary: "cargo test" });
    const { user } = await renderApp(core);
    await openPage(user, "Approvals");

    expect(await screen.findByText("2 waiting")).toBeInTheDocument();
    // The area in the sidebar and the page in its own column both count.
    expect(await screen.findAllByRole("img", { name: "2 pending approval requests" })).toHaveLength(2);
    const row = within(await group().findByRole("listitem", { name: "Task Fix the slug" }));
    expect(row.getByText(/The check for this task failed\./)).toBeInTheDocument();
    expect(row.getByText("Slug · alpha")).toBeInTheDocument();
    expect(row.getByText("Verification · npm test exit 1 (expected 0)")).toBeInTheDocument();
    expect(group().queryByText("Other")).toBeNull();
    expect(group().queryByText("Busy")).toBeNull();
  });

  it("does nothing until a person decides, and Approve goes through the Core for the attempt shown", async () => {
    const { core, task } = held();
    const { user } = await renderApp(core);
    await openPage(user, "Approvals");
    const row = within(await group().findByRole("listitem", { name: "Task Fix the slug" }));
    expect(core.callsTo("approveTask")).toEqual([]);
    expect(core.callsTo("retryTask")).toEqual([]);
    expect(core.callsTo("cancelTask")).toEqual([]);

    await user.click(row.getByRole("button", { name: "Approve task Fix the slug" }));

    expect(core.callsTo("approveTask")).toEqual([[task.task_id, task.attempts[0].execution_id]]);
    expect(await group().findByText("No task is waiting for a verification decision.")).toBeInTheDocument();
    expect(screen.queryByRole("img", { name: /pending approval/ })).toBeNull();
  });

  it("offers Retry as well, through the Core", async () => {
    const { core, task } = held();
    const { user } = await renderApp(core);
    await openPage(user, "Approvals");
    const row = within(await group().findByRole("listitem", { name: "Task Fix the slug" }));

    await user.click(row.getByRole("button", { name: "Retry task Fix the slug" }));

    expect(core.callsTo("retryTask")).toEqual([[task.task_id, task.attempts[0].execution_id]]);
    expect(await group().findByText("No task is waiting for a verification decision.")).toBeInTheDocument();
  });

  it("says so when no task waits for a decision", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Approvals");

    expect(await group().findByText("No task is waiting for a verification decision.")).toBeInTheDocument();
    expect(screen.queryByRole("img", { name: /pending approval/ })).toBeNull();
  });
});
