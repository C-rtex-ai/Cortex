import type { AgentState } from "./api/types";

export interface AgentActions {
  canStart: boolean;
  canStop: boolean;
  canSend: boolean;
}

/** Which actions the Core accepts in each state (ADR 0004, "Estados e ações"). */
export function agentActions(state: AgentState): AgentActions {
  return {
    canStart: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canStop: state === "STARTING" || state === "READY",
    canSend: state === "READY",
  };
}
