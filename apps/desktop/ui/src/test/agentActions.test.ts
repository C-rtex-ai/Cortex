import { describe, expect, it } from "vitest";

import { BUSY_REASON, agentActions, agentMenu, type MenuAction } from "../agentActions";
import type { AgentState, InteractionMode } from "../api/types";
import type { CommandKind } from "../state/agentsReducer";

describe("agentActions", () => {
  it.each<[AgentState, boolean, boolean, boolean, boolean, boolean, boolean, boolean, boolean]>([
    ["CREATED", true, false, false, false, true, true, false, false],
    ["STARTING", false, true, false, false, false, false, false, false],
    ["READY", false, true, true, true, false, false, true, false],
    ["BUSY", false, true, true, false, false, false, false, false],
    ["PAUSED", false, true, true, false, false, false, false, true],
    ["STOPPING", false, false, false, false, false, false, false, false],
    ["STOPPED", true, false, true, false, true, true, false, false],
    ["FAILED", true, false, true, false, true, true, false, false],
    ["CRASHED", true, false, true, false, true, true, false, false],
  ])(
    "%s allows start=%s stop=%s restart=%s send=%s edit=%s remove=%s pause=%s resume=%s",
    (state, canStart, canStop, canRestart, canSend, canEdit, canRemove, canPause, canResume) => {
      expect(agentActions(state)).toEqual({
        canStart,
        canStop,
        canRestart,
        canSend,
        canEdit,
        canRemove,
        canPause,
        canResume,
      });
    },
  );
});

describe("agentMenu", () => {
  const menu = (
    state: AgentState,
    options: { interaction?: InteractionMode; replying?: boolean; pending?: CommandKind[] } = {},
  ) =>
    agentMenu(
      { state, interaction: options.interaction ?? "structured" },
      { turn: options.replying ? "running" : "idle" },
      options.pending ?? [],
    );
  const enabled = (state: AgentState, options?: Parameters<typeof menu>[1]): MenuAction[] =>
    menu(state, options)
      .filter((entry) => entry.enabled)
      .map((entry) => entry.action);

  it("always offers the six actions in the order Pause, Stop, Start, Edit, Restart, Remove", () => {
    const states: AgentState[] = ["CREATED", "STARTING", "READY", "BUSY", "STOPPING", "STOPPED", "FAILED", "CRASHED"];
    for (const state of states) {
      expect(menu(state).map((entry) => entry.label)).toEqual([
        "Pause",
        "Stop",
        "Start",
        "Edit",
        "Restart",
        "Remove",
      ]);
    }
  });

  it("offers Resume in the place of Pause for a paused agent, and nothing else changes order", () => {
    const entries = menu("PAUSED");
    expect(entries.map((entry) => entry.label)).toEqual(["Resume", "Stop", "Start", "Edit", "Restart", "Remove"]);
    expect(entries.map((entry) => entry.action)).toEqual(["resume", "stop", "start", "edit", "restart", "remove"]);
  });

  it.each<[AgentState, MenuAction[]]>([
    ["CREATED", ["start", "edit", "remove"]],
    ["STARTING", ["stop"]],
    ["READY", ["pause", "stop", "restart"]],
    ["BUSY", ["stop", "restart"]],
    ["PAUSED", ["resume", "stop", "restart"]],
    ["STOPPING", []],
    ["STOPPED", ["start", "edit", "restart", "remove"]],
    ["FAILED", ["start", "edit", "restart", "remove"]],
    ["CRASHED", ["start", "edit", "restart", "remove"]],
  ])("%s enables exactly what the Core would accept", (state, expected) => {
    expect(enabled(state)).toEqual(expected);
  });

  it("gives a reason for every disabled row and none for an enabled one", () => {
    const states: AgentState[] = [
      "CREATED",
      "STARTING",
      "READY",
      "BUSY",
      "PAUSED",
      "STOPPING",
      "STOPPED",
      "FAILED",
      "CRASHED",
    ];
    for (const state of states) {
      for (const entry of menu(state)) {
        if (entry.enabled) expect(entry.reason, `${state} ${entry.action}`).toBeUndefined();
        else expect(entry.reason, `${state} ${entry.action}`).toMatch(/\S/);
      }
    }
  });

  it("marks only Remove as destructive", () => {
    expect(
      menu("STOPPED")
        .filter((entry) => entry.destructive)
        .map((entry) => entry.action),
    ).toEqual(["remove"]);
  });

  it("does not offer Pause to an agent that is replying, working on a task or in a terminal, and says why", () => {
    const reason = (state: AgentState, options: Parameters<typeof menu>[1]) =>
      menu(state, options).find((entry) => entry.action === "pause");

    expect(reason("READY", { replying: true })).toMatchObject({ enabled: false, reason: expect.stringMatching(/replying/) });
    expect(reason("BUSY", {})).toMatchObject({ enabled: false, reason: expect.stringMatching(/task/) });
    expect(reason("READY", { interaction: "terminal" })).toMatchObject({
      enabled: false,
      reason: expect.stringMatching(/terminal/),
    });
    expect(reason("STOPPED", {})).toMatchObject({ enabled: false, reason: expect.stringMatching(/STOPPED/) });
    expect(reason("READY", {})).toMatchObject({ enabled: true });
  });

  it("disables everything but Stop while one of its commands is in flight, and Stop only while a stop is", () => {
    expect(enabled("READY", { pending: ["restart"] })).toEqual(["stop"]);
    expect(enabled("STARTING", { pending: ["start"] })).toEqual(["stop"]);
    expect(enabled("PAUSED", { pending: ["pause"] })).toEqual(["stop"]);
    expect(enabled("READY", { pending: ["stop"] })).toEqual([]);
    const reasons = menu("STOPPED", { pending: ["start"] }).map((entry) => entry.reason);
    expect(reasons.filter((reason) => reason === BUSY_REASON).length).toBe(5);
  });

  it("tells a paused agent's person to resume instead of starting it", () => {
    const start = menu("PAUSED").find((entry) => entry.action === "start");
    expect(start).toMatchObject({ enabled: false, reason: expect.stringMatching(/resume/i) });
  });
});
