import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { OutputSliceDto } from "../api/types";
import { AgentsProvider, useAgents } from "../state/AgentsProvider";
import { useAgentOutput } from "../state/useAgentOutput";
import { FakeCore, deferred, makeAgent, makeWork } from "./fakeCore";

/** A structured Agent in the middle of a reply: READY, its turn running. */
function replying() {
  return makeAgent({ state: "READY", work: makeWork({ revision: 1, turn: "running", phase: "unclassified" }) });
}

let visibility: DocumentVisibilityState = "visible";

function setVisibility(next: DocumentVisibilityState) {
  visibility = next;
  document.dispatchEvent(new Event("visibilitychange"));
}

function Probe({ agentId, options }: { agentId: string; options?: Parameters<typeof useAgentOutput>[1] }) {
  const { state } = useAgents();
  useAgentOutput(state.agents.find((agent) => agent.agent_id === agentId) ?? null, options);
  return <pre data-testid="output">{(state.output[agentId]?.lines ?? []).map((line) => line.text).join("|")}</pre>;
}

async function advance(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

async function mount(core: FakeCore, agentId: string, options?: Parameters<typeof useAgentOutput>[1]) {
  render(
    <AgentsProvider client={core}>
      <Probe agentId={agentId} options={options} />
    </AgentsProvider>,
  );
  await advance(0);
}

function lines(...texts: string[]) {
  return texts.map((text, seq) => ({ seq, stream: "stdout" as const, text, at: null }));
}

describe("useAgentOutput", () => {
  beforeEach(() => {
    visibility = "visible";
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    Reflect.deleteProperty(document, "visibilityState");
  });

  it("reads everything on selection, then continues from the cursor every 500 ms while a reply runs", async () => {
    const agent = replying();
    const core = new FakeCore({ agents: [agent] });
    core.output.set(agent.agent_id, lines("one", "two"));
    await mount(core, agent.agent_id);

    expect(core.callsTo("agentOutput")).toEqual([[agent.agent_id, null]]);
    expect(screen.getByTestId("output")).toHaveTextContent("one|two");

    core.output.set(agent.agent_id, lines("one", "two", "three"));
    await advance(500);
    expect(core.callsTo("agentOutput").at(-1)).toEqual([agent.agent_id, 1]);
    expect(screen.getByTestId("output")).toHaveTextContent("one|two|three");

    await advance(500);
    expect(core.callsTo("agentOutput").at(-1)).toEqual([agent.agent_id, 2]);
    expect(core.callsTo("agentOutput")).toHaveLength(3);
  });

  it("reads a STOPPED Agent once and never polls it", async () => {
    const agent = makeAgent({ state: "STOPPED" });
    const core = new FakeCore({ agents: [agent] });
    core.output.set(agent.agent_id, lines("last words"));
    await mount(core, agent.agent_id);
    await advance(5000);

    expect(core.callsTo("agentOutput")).toHaveLength(1);
    expect(screen.getByTestId("output")).toHaveTextContent("last words");
  });

  // QUAL-013: an idle READY Agent writes nothing, so it is read once and not polled; a reply is polled to its end.
  it("does not poll an idle READY Agent, polls while it replies, and reads once more when the reply ends", async () => {
    const agent = makeAgent({ state: "READY" });
    const core = new FakeCore({ agents: [agent] });
    await mount(core, agent.agent_id);
    await advance(5000);
    expect(core.callsTo("agentOutput")).toHaveLength(1);

    await act(async () => core.reportWork(agent.agent_id, "agent.phase_changed", { turn: "running", phase: "unclassified" }));
    await advance(1000);
    expect(core.callsTo("agentOutput").length).toBeGreaterThanOrEqual(3);

    core.output.set(agent.agent_id, lines("PONG"));
    await act(async () => core.reportWork(agent.agent_id, "agent.phase_changed", { turn: "completed", phase: "finished" }));
    await advance(0);
    expect(screen.getByTestId("output")).toHaveTextContent("PONG");
    const after = core.callsTo("agentOutput").length;
    await advance(5000);
    expect(core.callsTo("agentOutput")).toHaveLength(after);
  });

  it("does not poll while the window is hidden and reads again when it becomes visible", async () => {
    const agent = replying();
    const core = new FakeCore({ agents: [agent] });
    await mount(core, agent.agent_id);

    setVisibility("hidden");
    const before = core.callsTo("agentOutput").length;
    await advance(3000);
    expect(core.callsTo("agentOutput")).toHaveLength(before);

    core.output.set(agent.agent_id, lines("while away"));
    await act(async () => setVisibility("visible"));
    await advance(0);
    expect(core.callsTo("agentOutput")).toHaveLength(before + 1);
    expect(screen.getByTestId("output")).toHaveTextContent("while away");

    await advance(500);
    expect(core.callsTo("agentOutput")).toHaveLength(before + 2);
  });

  it("makes one final read when the Agent leaves READY, then stops", async () => {
    const agent = makeAgent({ state: "READY" });
    const core = new FakeCore({ agents: [agent] });
    await mount(core, agent.agent_id);

    core.output.set(agent.agent_id, lines("goodbye"));
    await act(async () => core.transition(agent.agent_id, "STOPPING"));
    await act(async () => core.transition(agent.agent_id, "STOPPED"));
    await advance(0);
    expect(screen.getByTestId("output")).toHaveTextContent("goodbye");

    const after = core.callsTo("agentOutput").length;
    await advance(5000);
    expect(core.callsTo("agentOutput")).toHaveLength(after);
  });

  it("reads at the interval it is given", async () => {
    const agent = replying();
    const core = new FakeCore({ agents: [agent] });
    await mount(core, agent.agent_id, { intervalMs: 1000 });
    expect(core.callsTo("agentOutput")).toHaveLength(1);

    await advance(999);
    expect(core.callsTo("agentOutput")).toHaveLength(1);
    await advance(1);
    expect(core.callsTo("agentOutput")).toHaveLength(2);
    await advance(1000);
    expect(core.callsTo("agentOutput")).toHaveLength(3);
  });

  describe("without reading an idle Agent", () => {
    const options = { intervalMs: 1000, readWhenIdle: false };

    it("reads nothing from an Agent that cannot produce output", async () => {
      for (const state of ["CREATED", "STOPPED", "FAILED", "CRASHED"] as const) {
        const agent = makeAgent({ state });
        const core = new FakeCore({ agents: [agent] });
        core.output.set(agent.agent_id, lines("buffered"));
        await mount(core, agent.agent_id, options);
        await advance(5000);

        expect(core.callsTo("agentOutput")).toEqual([]);
        cleanup();
      }
    });

    it("reads when the Agent starts producing, polls while it does, and reads once more when it stops", async () => {
      const agent = makeAgent({ state: "STOPPED" });
      const core = new FakeCore({ agents: [agent] });
      await mount(core, agent.agent_id, options);
      expect(core.callsTo("agentOutput")).toEqual([]);

      await act(async () => core.transition(agent.agent_id, "STARTING"));
      await advance(0);
      expect(core.callsTo("agentOutput")).toHaveLength(1);
      // READY and idle: the read when starting ends, then nothing until a reply runs.
      await act(async () => core.transition(agent.agent_id, "READY"));
      await advance(2000);
      expect(core.callsTo("agentOutput")).toHaveLength(2);
      await act(async () => core.reportWork(agent.agent_id, "agent.phase_changed", { turn: "running", phase: "unclassified" }));
      await advance(2000);
      expect(core.callsTo("agentOutput").length).toBeGreaterThanOrEqual(4);

      core.output.set(agent.agent_id, lines("goodbye"));
      await act(async () => core.transition(agent.agent_id, "STOPPING"));
      await act(async () => core.transition(agent.agent_id, "STOPPED"));
      await advance(0);
      expect(screen.getByTestId("output")).toHaveTextContent("goodbye");

      const after = core.callsTo("agentOutput").length;
      await advance(5000);
      expect(core.callsTo("agentOutput")).toHaveLength(after);
    });
  });

  it("never overlaps reads of the same Agent", async () => {
    const agent = replying();
    const core = new FakeCore({ agents: [agent] });
    const pending: ReturnType<typeof deferred<OutputSliceDto>>[] = [];
    let running = 0;
    let mostAtOnce = 0;
    core.agentOutput = async () => {
      running += 1;
      mostAtOnce = Math.max(mostAtOnce, running);
      const slow = deferred<OutputSliceDto>();
      pending.push(slow);
      try {
        return await slow.promise;
      } finally {
        running -= 1;
      }
    };
    await mount(core, agent.agent_id);

    await advance(3000);
    expect(pending).toHaveLength(1);

    await act(async () => pending[0]?.resolve({ lines: lines("late"), dropped: 0 }));
    await advance(1500);
    expect(mostAtOnce).toBe(1);
  });
});
