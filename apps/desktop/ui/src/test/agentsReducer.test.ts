import { describe, expect, it } from "vitest";

import type { OutputLineDto } from "../api/types";
import {
  OUTPUT_LINE_LIMIT,
  agentsReducer,
  initialAgentsState,
  type AgentsAction,
  type AgentsState,
} from "../state/agentsReducer";
import { errorDto, makeAgent, makeProject, makeWork } from "./fakeCore";

function run(state: AgentsState, ...actions: AgentsAction[]): AgentsState {
  return actions.reduce(agentsReducer, state);
}

describe("projects", () => {
  const first = makeProject({ project_id: "p1" });
  const second = makeProject({ project_id: "p2" });
  const listed = run(initialAgentsState, { type: "projectAdded", project: first }, { type: "projectAdded", project: second });

  it("drops a removed project and keeps the others in order", () => {
    expect(run(listed, { type: "projectRemoved", projectId: "p1" }).projects).toEqual([second]);
  });

  it("leaves the list as it is when the removed project is not in it", () => {
    expect(run(listed, { type: "projectRemoved", projectId: "p3" }).projects).toEqual([first, second]);
  });
});

const line = (seq: number, text = `line ${seq}`, stream: OutputLineDto["stream"] = "stdout"): OutputLineDto => ({
  seq,
  stream,
  text,
  at: null,
});

describe("snapshots", () => {
  const base = makeAgent({ state: "READY", updated_at: "2026-10-04T12:00:00.000000200Z" });
  const loaded = run(initialAgentsState, { type: "agentUpserted", agent: base });

  it("discards an older snapshot even when only the nanoseconds differ", () => {
    const older = { ...base, state: "STARTING" as const, updated_at: "2026-10-04T12:00:00.000000100Z" };
    expect(run(loaded, { type: "agentUpserted", agent: older }).agents[0]?.state).toBe("READY");
  });

  it("discards an older snapshot written with a different offset", () => {
    const older = { ...base, state: "STARTING" as const, updated_at: "2026-10-04T08:59:59-03:00" };
    expect(run(loaded, { type: "agentUpserted", agent: older }).agents[0]?.state).toBe("READY");
  });

  it("applies a newer or equally recent snapshot", () => {
    const newer = { ...base, state: "STOPPING" as const, updated_at: "2026-10-04T12:00:00.000000300Z" };
    expect(run(loaded, { type: "agentUpserted", agent: newer }).agents[0]?.state).toBe("STOPPING");
    const same = { ...base, state: "STOPPED" as const };
    expect(run(loaded, { type: "agentUpserted", agent: same }).agents[0]?.state).toBe("STOPPED");
  });

  it("keeps the order of creation when a snapshot replaces another", () => {
    const second = makeAgent();
    const state = run(loaded, { type: "agentUpserted", agent: second }, { type: "agentUpserted", agent: { ...base, state: "STOPPED" } });
    expect(state.agents.map((agent) => agent.agent_id)).toEqual([base.agent_id, second.agent_id]);
  });
});

describe("commands", () => {
  const agent = makeAgent();

  it("tracks the command in flight and the error of the last one", () => {
    const failure = errorDto("agent.start_failed", "no");
    let state = run(initialAgentsState, { type: "commandStarted", agentId: agent.agent_id, command: "start" });
    expect(state.pending[agent.agent_id]).toEqual(["start"]);
    state = run(state, { type: "commandStarted", agentId: agent.agent_id, command: "stop" });
    expect(state.pending[agent.agent_id]).toEqual(["start", "stop"]);
    state = run(state, { type: "commandFinished", agentId: agent.agent_id, command: "stop" });
    expect(state.pending[agent.agent_id]).toEqual(["start"]);
    state = run(state, { type: "commandFinished", agentId: agent.agent_id, command: "start", error: failure });
    expect(state.pending[agent.agent_id]).toBeUndefined();
    expect(state.commandError[agent.agent_id]).toBe(failure);
    state = run(state, { type: "commandStarted", agentId: agent.agent_id, command: "start" });
    expect(state.commandError[agent.agent_id]).toBeUndefined();
  });

  it("forgets everything about a removed Agent", () => {
    const state = run(
      initialAgentsState,
      { type: "agentUpserted", agent },
      { type: "selected", agentId: agent.agent_id },
      { type: "commandStarted", agentId: agent.agent_id, command: "start" },
      { type: "outputRead", agentId: agent.agent_id, slice: { lines: [line(0)], dropped: 0 } },
      { type: "agentRemoved", agentId: agent.agent_id },
    );
    expect(state.agents).toEqual([]);
    expect(state.selectedId).toBeNull();
    expect(state.pending).toEqual({});
    expect(state.output).toEqual({});
  });
});

describe("output", () => {
  const agent = makeAgent();
  const withAgent = run(initialAgentsState, { type: "agentUpserted", agent });
  const read = (state: AgentsState, lines: OutputLineDto[], dropped = 0) =>
    run(state, { type: "outputRead", agentId: agent.agent_id, slice: { lines, dropped } });

  it("accumulates by seq, treating 0 as a real cursor", () => {
    let state = read(withAgent, [line(0), line(1)]);
    expect(state.output[agent.agent_id]?.cursor).toBe(1);
    state = read(state, [line(1), line(2)]);
    expect(state.output[agent.agent_id]?.lines.map((l) => l.seq)).toEqual([0, 1, 2]);

    const first = read(withAgent, [line(0)]);
    expect(first.output[agent.agent_id]?.cursor).toBe(0);
    expect(read(first, [line(0), line(1)]).output[agent.agent_id]?.lines.map((l) => l.seq)).toEqual([0, 1]);
  });

  it("returns the same state for a read with nothing new, so the UI does not re-render", () => {
    const state = read(withAgent, [line(0)]);
    expect(read(state, [])).toBe(state);
    expect(read(state, [line(0)])).toBe(state);
  });

  it("keeps the last lines up to the limit and counts what it dropped", () => {
    const burst = Array.from({ length: OUTPUT_LINE_LIMIT + 50 }, (_, seq) => line(seq));
    const state = read(read(withAgent, burst, 7), [line(OUTPUT_LINE_LIMIT + 50)], 0);
    const output = state.output[agent.agent_id];
    expect(output?.lines).toHaveLength(OUTPUT_LINE_LIMIT);
    expect(output?.lines.at(-1)?.seq).toBe(OUTPUT_LINE_LIMIT + 50);
    expect(output?.dropped).toBe(7 + 51);
  });

  it("ignores a read that finishes after its Agent was removed", () => {
    const state = run(withAgent, { type: "agentRemoved", agentId: agent.agent_id });
    expect(read(state, [line(0)])).toBe(state);
  });
});

describe("work", () => {
  const work = (revision: number, phase: "planning" | "fixing" = "planning") =>
    makeWork({ revision, turn: "running", phase, progress: { completed: revision, total: 9 } });
  const agent = makeAgent({ state: "BUSY", work: work(2) });
  const held = run(initialAgentsState, { type: "agentUpserted", agent });

  it("holds the work of every loaded and upserted Agent, and of a finished command snapshot", () => {
    const other = makeAgent({ work: work(1) });
    const loaded = run(initialAgentsState, { type: "loaded", projects: [], runtimes: [], agents: [agent, other] });
    expect(loaded.work).toEqual({ [agent.agent_id]: work(2), [other.agent_id]: work(1) });
    const finished = run(initialAgentsState, {
      type: "commandFinished",
      agentId: agent.agent_id,
      command: "start",
      agent,
    });
    expect(finished.work[agent.agent_id]).toEqual(work(2));
  });

  it("replaces the work with a greater revision", () => {
    const state = run(held, { type: "workChanged", agentId: agent.agent_id, work: work(3, "fixing") });
    expect(state.work[agent.agent_id]).toEqual(work(3, "fixing"));
    expect(state.agents).toBe(held.agents);
  });

  it("ignores a report whose revision is older or equal, without touching the state", () => {
    const equal = run(held, { type: "workChanged", agentId: agent.agent_id, work: work(2, "fixing") });
    expect(equal).toBe(held);
    const older = run(held, { type: "workChanged", agentId: agent.agent_id, work: work(1, "fixing") });
    expect(older).toBe(held);
    expect(held.work[agent.agent_id]).toEqual(work(2));
  });

  it("keeps the greater revision when a refetched snapshot is older than an event", () => {
    const newer = run(held, { type: "workChanged", agentId: agent.agent_id, work: work(5, "fixing") });
    // The snapshot is newer as an Agent (its state moved) but was taken before revision 5.
    const refetched = { ...agent, state: "READY" as const, updated_at: "2099-01-01T00:00:00Z", work: work(3) };
    const state = run(newer, { type: "agentUpserted", agent: refetched });
    expect(state.agents[0]?.state).toBe("READY");
    expect(state.work[agent.agent_id]).toEqual(work(5, "fixing"));
  });

  it("takes the work of a snapshot newer than the held report, and drops an event older than it", () => {
    const snapshot = { ...agent, work: work(7, "fixing") };
    const state = run(held, { type: "agentUpserted", agent: snapshot });
    expect(state.work[agent.agent_id]).toEqual(work(7, "fixing"));
    const late = run(state, { type: "workChanged", agentId: agent.agent_id, work: work(6) });
    expect(late).toBe(state);
  });

  it("takes the work of a snapshot even when the Agent snapshot itself is older than the one held", () => {
    const olderSnapshot = { ...agent, state: "STARTING" as const, updated_at: "2000-01-01T00:00:00Z", work: work(4) };
    const state = run(held, { type: "agentUpserted", agent: olderSnapshot });
    expect(state.agents[0]?.state).toBe("BUSY");
    expect(state.work[agent.agent_id]).toEqual(work(4));
  });

  it("drops the work of a removed Agent", () => {
    const state = run(held, { type: "agentRemoved", agentId: agent.agent_id });
    expect(state.work).toEqual({});
  });
});
