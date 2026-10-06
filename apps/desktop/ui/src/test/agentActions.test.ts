import { describe, expect, it } from "vitest";

import { agentActions } from "../agentActions";
import type { AgentState } from "../api/types";

describe("agentActions", () => {
  it.each<[AgentState, boolean, boolean, boolean, boolean]>([
    ["CREATED", true, false, false, false],
    ["STARTING", false, true, false, false],
    ["READY", false, true, true, true],
    ["STOPPING", false, false, false, false],
    ["STOPPED", true, false, true, false],
    ["FAILED", true, false, true, false],
    ["CRASHED", true, false, true, false],
  ])("%s allows start=%s stop=%s restart=%s send=%s", (state, canStart, canStop, canRestart, canSend) => {
    expect(agentActions(state)).toEqual({ canStart, canStop, canRestart, canSend });
  });
});
