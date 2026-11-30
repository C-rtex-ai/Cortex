import { act, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent, makeAttempt, makeObjective, makeWork } from "./fakeCore";
import { card, openPage, renderApp } from "./renderApp";

/** CORE EVOLUTION session 4: what each card says about the Task its Agent works on, from the Core's own records. */
describe("Agent card › current Task", () => {
  it("shows the hosted Task's title, status and how long its attempt has run", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
    const started = new Date(Date.now() - 14 * 60_000).toISOString();
    const attempt = makeAttempt(alpha.agent_id, { started_at: started });
    const core = new FakeCore({
      agents: [{ ...alpha, current_execution_id: attempt.execution_id }],
    });
    core.objectives = [makeObjective([{ title: "Fix the slug", status: "RUNNING", attempts: [attempt] }])];
    await renderApp(core);

    const front = within(card("alpha"));
    expect(await front.findByText("Fix the slug")).toBeInTheDocument();
    expect(front.getByText("running")).toBeInTheDocument();
    expect(front.getByLabelText("attempt ran 14m")).toBeInTheDocument();
  });

  it("keeps the last Task its turn reported, with the ended attempt's own duration", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const attempt = makeAttempt(alpha.agent_id, {
      started_at: "2026-11-30T10:00:00.000Z",
      finished_at: "2026-11-30T12:05:00.000Z",
      outcome: "FAILED",
    });
    const core = new FakeCore({
      agents: [{ ...alpha, work: makeWork({ execution_id: attempt.execution_id }) }],
    });
    core.objectives = [
      makeObjective([
        { title: "Migrate", status: "FAILED", attempts: [attempt], cause: { code: "x", message: "tests failed" } },
      ]),
    ];
    await renderApp(core);

    const front = within(card("alpha"));
    expect(await front.findByText("Migrate")).toBeInTheDocument();
    expect(front.getByText("failed")).toBeInTheDocument();
    expect(front.getByLabelText("attempt ran 2h 5m")).toBeInTheDocument();
  });

  it("draws no Task line for an Agent that hosts none", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    core.objectives = [makeObjective([{ title: "Someone else's", status: "READY" }])];
    await renderApp(core);

    await screen.findByRole("group", { name: "alpha" });
    expect(within(card("alpha")).queryByText("Someone else's")).toBeNull();
  });
});

describe("Activity › Events › diagnosis", () => {
  it("shows the states, reason, code and exit code an event carried, and nothing else of its payload", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    act(() => {
      core.emit("agent.state_changed", {
        agent_id: alpha.agent_id,
        from: "BUSY",
        to: "CRASHED",
        reason: "process exited",
        failure_code: "runtime.crashed",
      });
      core.emit("process.exited", { agent_id: alpha.agent_id, exit_code: 3, command: "secret --token abc" });
    });

    const list = within(await screen.findByRole("list", { name: "Events" }));
    expect(list.getByText("BUSY → CRASHED · process exited · runtime.crashed")).toBeInTheDocument();
    expect(list.getByText("exit 3")).toBeInTheDocument();
    expect(list.queryByText(/secret/)).toBeNull();
  });

  it("filters by agent and to problems only", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const beta = makeAgent({ display_name: "beta" });
    const core = new FakeCore({ agents: [alpha, beta] });
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    act(() => {
      core.emit("agent.state_changed", { agent_id: alpha.agent_id, from: "READY", to: "BUSY", reason: "task" });
      core.emit("task.failed", { agent_id: beta.agent_id, task_id: "t1", cause_code: "verification.failed" });
      core.emit("message.sent", { agent_id: alpha.agent_id, topic: "blocker" });
    });
    const rows = () => within(screen.getByRole("list", { name: "Events" })).getAllByRole("listitem");
    expect(await screen.findByText("3 events")).toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: "Problems only" }));
    expect(rows()).toHaveLength(2);
    expect(screen.getByText("2 of 3 shown")).toBeInTheDocument();

    await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), "alpha");
    expect(rows()).toHaveLength(1);
    expect(within(rows()[0]).getByText("topic blocker")).toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: "Problems only" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), "beta");
    expect(rows()).toHaveLength(1);
    await user.click(screen.getByRole("checkbox", { name: "Problems only" }));
    expect(rows()).toHaveLength(1);
    await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), "All agents");
    expect(rows()).toHaveLength(2);
  });
});

describe("Chats › who works on what", () => {
  it("names the Task an Agent hosts under its direct chat entry", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
    const attempt = makeAttempt(alpha.agent_id);
    const core = new FakeCore({ agents: [{ ...alpha, current_execution_id: attempt.execution_id }] });
    core.objectives = [makeObjective([{ title: "Fix the slug", status: "RUNNING", attempts: [attempt] }])];
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const chats = within(screen.getByRole("navigation", { name: "Chats" }));
    expect(await chats.findByRole("button", { name: /^alpha BUSY working on Fix the slug$/ })).toBeInTheDocument();
  });
});
