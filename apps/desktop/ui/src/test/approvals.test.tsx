import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeApproval } from "./fakeCore";
import { renderApp } from "./renderApp";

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
    await user.click(screen.getByRole("button", { name: /^Approvals/ }));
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

  it("says the collaboration command was allowed for collaboration, not by Automatic Decisions", async () => {
    const core = new FakeCore();
    core.approvals.push(
      makeApproval({
        state: "allowed",
        decided_by: "automatic",
        tool: "Bash",
        summary: "cortex peers",
        risk: "low",
        reason: "approval.cortex_cli",
      }),
    );
    const { user } = await renderApp(core);
    await user.click(screen.getByRole("button", { name: /^Approvals/ }));

    const decided = within(await screen.findByRole("region", { name: "Decided" }));
    expect(decided.getByText(/allowed for collaboration/)).toBeInTheDocument();
    expect(decided.queryByText(/Automatic Decisions/)).toBeNull();
    expect(decided.getByText(/Runs the cortex command of collaboration/)).toBeInTheDocument();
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
