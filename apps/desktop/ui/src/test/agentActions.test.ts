import { describe, expect, it } from "vitest";

import { agentActions } from "../agentActions";
import type { AgentState } from "../api/types";

describe("agentActions", () => {
  it.each<[AgentState, boolean, boolean, boolean, boolean, boolean, boolean]>([
    ["CREATED", true, false, false, false, true, true],
    ["STARTING", false, true, false, false, false, false],
    ["READY", false, true, true, true, false, false],
    ["BUSY", false, true, true, false, false, false],
    ["STOPPING", false, false, false, false, false, false],
    ["STOPPED", true, false, true, false, true, true],
    ["FAILED", true, false, true, false, true, true],
    ["CRASHED", true, false, true, false, true, true],
  ])(
    "%s allows start=%s stop=%s restart=%s send=%s edit=%s remove=%s",
    (state, canStart, canStop, canRestart, canSend, canEdit, canRemove) => {
      expect(agentActions(state)).toEqual({ canStart, canStop, canRestart, canSend, canEdit, canRemove });
    },
  );
});
