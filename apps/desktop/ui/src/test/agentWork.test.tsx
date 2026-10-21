import { act, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { AgentDto, CortexEventDto, WorkPhaseId } from "../api/types";
import { workFromEvent } from "../state/agentWork";
import { FakeCore, makeAgent, makeWork, tick } from "./fakeCore";
import { card, renderApp } from "./renderApp";

// The terminal view needs a real emulator; the card's progress row does not depend on it.
vi.mock("../components/TerminalView", () => ({ TerminalView: () => null }));

function seeded(overrides: Partial<AgentDto>) {
  const alpha = makeAgent({ display_name: "alpha", state: "READY", ...overrides });
  return { alpha, core: new FakeCore({ agents: [alpha] }) };
}

const front = () => within(card("alpha"));

describe("Agent card: phase and progress", () => {
  it("draws a known plan as a progress bar with its values, and writes the step", async () => {
    const { core } = seeded({
      work: makeWork({ revision: 3, turn: "running", phase: "running_tests", progress: { completed: 1, total: 3 } }),
    });
    await renderApp(core);

    const bar = front().getByRole("progressbar", { name: "Plan progress" });
    expect(bar).toHaveAttribute("aria-valuemin", "0");
    expect(bar).toHaveAttribute("aria-valuemax", "3");
    expect(bar).toHaveAttribute("aria-valuenow", "1");
    expect(bar).toHaveAttribute("title", "Steps the runtime marked done in its own plan");
    expect(parseFloat((bar.firstElementChild as HTMLElement).style.width)).toBeCloseTo(100 / 3, 3);
    expect(front().getByText("step 1/3")).toHaveAttribute("title", "Steps the runtime marked done in its own plan");
    expect(front().getByText("Running tests")).toBeInTheDocument();
    expect(front().getByRole("group", { name: "Phase: Running tests" })).toBeInTheDocument();
  });

  it("leaves the track empty and says so when the runtime wrote no plan", async () => {
    const { core } = seeded({ work: makeWork({ revision: 1, turn: "running", phase: "unclassified" }) });
    await renderApp(core);

    expect(front().queryByRole("progressbar")).toBeNull();
    expect(front().getByText("step —")).toHaveAttribute("title", "The runtime reported no plan for this turn");
    expect(front().getByText("Working")).toBeInTheDocument();
  });

  it("shows a dash for an Agent that has not worked yet", async () => {
    const { core } = seeded({});
    await renderApp(core);

    expect(front().getByText("—")).toBeInTheDocument();
    expect(front().getByRole("group", { name: "Phase: none" })).toBeInTheDocument();
    expect(front().getByText("step —")).toBeInTheDocument();
  });

  it("shows no stale phase once the Agent is STOPPED", async () => {
    const { core } = seeded({
      state: "STOPPED",
      work: makeWork({ revision: 9, turn: "running", phase: "writing_code" }),
    });
    await renderApp(core);

    expect(front().getByText("—")).toBeInTheDocument();
    expect(front().queryByText("Writing code")).toBeNull();
    expect(front().getByRole("group", { name: "Phase: none" })).toBeInTheDocument();
  });

  it("reports nothing for a terminal-mode Agent and says why", async () => {
    const { core } = seeded({
      interaction: "terminal",
      work: makeWork({ revision: 2, turn: "running", phase: "reviewing", progress: { completed: 1, total: 2 } }),
    });
    await renderApp(core);

    expect(front().getByText("—")).toHaveAttribute("title", "Not reported in terminal mode");
    expect(front().queryByText("Reviewing")).toBeNull();
    expect(front().queryByRole("progressbar")).toBeNull();
    expect(front().getByText("step —")).toHaveAttribute("title", "Not reported in terminal mode");
  });

  it.each([
    ["Done", { turn: "completed", phase: "finished" }],
    ["Blocked", { turn: "running", phase: "blocked" }],
    ["Turn failed", { turn: "failed", phase: null }],
    ["Interrupted", { turn: "interrupted", phase: null }],
  ] as const)("writes %s in words", async (label, work) => {
    const { core } = seeded({ work: makeWork({ revision: 1, ...work }) });
    await renderApp(core);

    expect(front().getByText(label)).toBeInTheDocument();
    expect(front().getByRole("group", { name: `Phase: ${label}` })).toBeInTheDocument();
  });

  it("repeats the phase and the progress on the back of the card", async () => {
    const { core } = seeded({
      work: makeWork({ revision: 3, turn: "running", phase: "fixing", progress: { completed: 2, total: 5 } }),
    });
    const { user } = await renderApp(core);

    await user.click(front().getByRole("button", { name: "Stats" }));
    const rows = within(screen.getByRole("group", { name: "alpha details" }));
    expect(rows.getByText("phase").nextElementSibling).toHaveTextContent("Fixing");
    expect(rows.getByText("progress").nextElementSibling).toHaveTextContent("step 2/5");
  });
});

describe("Agent card: work from the Core's events", () => {
  it("follows agent.phase_changed then agent.progress_changed without reading the Agent again", async () => {
    const { alpha, core } = seeded({});
    await renderApp(core);
    expect(front().getByText("step —")).toBeInTheDocument();

    await act(async () => core.reportWork(alpha.agent_id, "agent.phase_changed", { turn: "running", phase: "planning" }));
    expect(front().getByText("Planning")).toBeInTheDocument();
    expect(front().queryByRole("progressbar")).toBeNull();

    await act(async () =>
      core.reportWork(alpha.agent_id, "agent.progress_changed", { progress: { completed: 2, total: 5 } }),
    );
    expect(front().getByText("Planning")).toBeInTheDocument();
    expect(front().getByText("step 2/5")).toBeInTheDocument();
    expect(front().getByRole("progressbar", { name: "Plan progress" })).toHaveAttribute("aria-valuenow", "2");

    expect(core.callsTo("getAgent")).toEqual([]);
  });

  it("ignores an event older than what the card shows", async () => {
    const { alpha, core } = seeded({});
    await renderApp(core);
    await act(async () =>
      core.reportWork(alpha.agent_id, "agent.progress_changed", { turn: "running", phase: "reviewing" }),
    );
    await act(async () => core.reportWork(alpha.agent_id, "agent.phase_changed", { phase: "fixing" }));
    expect(front().getByText("Fixing")).toBeInTheDocument();

    const stale = (revision: number): CortexEventDto["payload"] => ({
      agent_id: alpha.agent_id,
      session_id: "session-test",
      runtime_id: alpha.runtime_id,
      reason: "late",
      revision,
      turn: "running",
      phase: "reviewing",
      progress: null,
      from: null,
      to: "reviewing",
    });
    await act(async () => core.emit("agent.phase_changed", stale(1)));
    await act(async () => core.emit("agent.phase_changed", stale(2)));
    expect(front().getByText("Fixing")).toBeInTheDocument();
    expect(front().queryByText("Reviewing")).toBeNull();
  });

  it("keeps the newer work when a refetched snapshot is older", async () => {
    const { alpha, core } = seeded({});
    await renderApp(core);
    await act(async () =>
      core.reportWork(alpha.agent_id, "agent.progress_changed", {
        turn: "running",
        phase: "researching",
        progress: { completed: 1, total: 4 },
      }),
    );

    // The Core answers the refetch with a newer Agent state but work taken before the event.
    core.getAgent = async () => ({
      ...alpha,
      state: "BUSY",
      updated_at: tick(),
      work: makeWork({ revision: 0 }),
    });
    await act(async () =>
      core.emit("agent.state_changed", { agent_id: alpha.agent_id, from: "READY", to: "BUSY", reason: "test" }),
    );

    expect(within(card("alpha")).getByRole("img", { name: "BUSY" })).toBeInTheDocument();
    expect(front().getByText("Researching")).toBeInTheDocument();
    expect(front().getByText("step 1/4")).toBeInTheDocument();
  });

  it("drops the work of a removed Agent", async () => {
    const { alpha, core } = seeded({});
    await renderApp(core);
    await act(async () => core.reportWork(alpha.agent_id, "agent.phase_changed", { turn: "running", phase: "scoping" }));
    expect(front().getByText("Scoping")).toBeInTheDocument();

    await act(async () => core.emit("agent.removed", { agent_id: alpha.agent_id }));
    expect(screen.queryByRole("group", { name: "alpha" })).toBeNull();
    expect(screen.queryByText("Scoping")).toBeNull();
  });

  it("reads the Agent when an event does not carry a usable snapshot", async () => {
    const { alpha, core } = seeded({});
    await renderApp(core);

    await act(async () =>
      core.emit("agent.phase_changed", { agent_id: alpha.agent_id, revision: "x", turn: "running", phase: "planning" }),
    );
    expect(core.callsTo("getAgent")).toEqual([[alpha.agent_id]]);
  });
});

describe("workFromEvent", () => {
  const event = (payload: CortexEventDto["payload"]): CortexEventDto => ({
    event_type: "agent.phase_changed",
    timestamp: "2026-10-04T12:00:05Z",
    correlation_id: "corr",
    payload,
  });
  const complete = {
    agent_id: "a-1",
    session_id: "s-1",
    runtime_id: "claude-code",
    reason: "test",
    revision: 4,
    turn: "running",
    phase: "writing_code" as WorkPhaseId,
    progress: { completed: 1, total: 2 },
    execution_id: "e-1",
    task_id: "t-1",
    from: "planning",
    to: "writing_code",
  };

  it("builds the whole snapshot, stamped with the time of the event", () => {
    expect(workFromEvent(event(complete))).toEqual({
      agentId: "a-1",
      work: {
        revision: 4,
        turn: "running",
        phase: "writing_code",
        progress: { completed: 1, total: 2 },
        session_id: "s-1",
        execution_id: "e-1",
        task_id: "t-1",
        updated_at: "2026-10-04T12:00:05Z",
      },
    });
  });

  it("takes a missing execution and task as none, and a null phase and progress as such", () => {
    const { execution_id: _e, task_id: _t, ...rest } = complete;
    expect(workFromEvent(event({ ...rest, phase: null, progress: null }))?.work).toMatchObject({
      phase: null,
      progress: null,
      execution_id: null,
      task_id: null,
    });
  });

  it.each([
    ["a phase the UI does not know", { phase: "dreaming" }],
    ["a missing phase", { phase: undefined }],
    ["an unknown turn", { turn: "paused" }],
    ["a negative revision", { revision: -1 }],
    ["a progress without total", { progress: { completed: 1 } }],
    ["no agent id", { agent_id: 7 }],
  ])("refuses %s", (_name, patch) => {
    expect(workFromEvent(event({ ...complete, ...patch }))).toBeNull();
  });
});
