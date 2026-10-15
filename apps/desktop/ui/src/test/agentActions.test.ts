import { describe, expect, it } from "vitest";

import { agentActions } from "../agentActions";
import type { AgentState } from "../api/types";

describe("agentActions", () => {
  it.each<[AgentState, boolean, boolean, boolean, boolean, boolean]>([
    ["CREATED", true, false, false, false, true],
    ["STARTING", false, true, false, false, false],
    ["READY", false, true, true, true, false],
    ["BUSY", false, true, true, false, false],
    ["STOPPING", false, false, false, false, false],
    ["STOPPED", true, false, true, false, true],
    ["FAILED", true, false, true, false, true],
    ["CRASHED", true, false, true, false, true],
  ])(
    "%s allows start=%s stop=%s restart=%s send=%s edit=%s",
    (state, canStart, canStop, canRestart, canSend, canEdit) => {
      expect(agentActions(state)).toEqual({ canStart, canStop, canRestart, canSend, canEdit });
    },
  );
});
