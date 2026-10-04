import { describe, expect, it } from "vitest";

import { agentActions } from "../agentActions";
import type { AgentState } from "../api/types";

describe("agentActions", () => {
  it.each<[AgentState, boolean, boolean, boolean]>([
    ["CREATED", true, false, false],
    ["STARTING", false, true, false],
    ["READY", false, true, true],
    ["STOPPING", false, false, false],
    ["STOPPED", true, false, false],
    ["FAILED", true, false, false],
    ["CRASHED", true, false, false],
  ])("%s allows start=%s stop=%s send=%s", (state, canStart, canStop, canSend) => {
    expect(agentActions(state)).toEqual({ canStart, canStop, canSend });
  });
});
