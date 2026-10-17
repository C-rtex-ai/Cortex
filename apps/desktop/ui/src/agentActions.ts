import type { AgentState } from "./api/types";

export interface AgentActions {
  canStart: boolean;
  canStop: boolean;
  canRestart: boolean;
  canSend: boolean;
  /** The Core edits an Agent only while it has no live session. */
  canEdit: boolean;
  /** The Core removes an Agent only while it has no live session. */
  canRemove: boolean;
}

/**
 * Which actions the Core accepts in each state (ADR 0004, "Estados e ações"). A `BUSY` Agent hosts a Task
 * (ADR 0011): it takes no manual instruction; stopping or restarting it cancels the Task's attempt, and the
 * Task waits for an Agent again.
 */
export function agentActions(state: AgentState): AgentActions {
  return {
    canStart: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canStop: state === "STARTING" || state === "READY" || state === "BUSY",
    canRestart:
      state === "READY" || state === "BUSY" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canSend: state === "READY",
    canEdit: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canRemove: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
  };
}
