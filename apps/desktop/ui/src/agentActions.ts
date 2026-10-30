import type { AgentDto, AgentState, AgentWorkDto } from "./api/types";

/** Why Send waits while a structured Agent answers an instruction (QUAL-002). */
export const REPLYING_NOTE = "The agent is replying. Send when it finishes.";

/** Why the console takes no instruction while the terminal asks the user something first (QA-001). */
export const TERMINAL_QUESTION_NOTE: Record<NonNullable<AgentDto["terminal_prompt"]>, string> = {
  trust_folder:
    "Claude Code is asking whether to trust this folder. Answer it in the terminal in the agent's card; instructions wait until then.",
};

/**
 * A structured Agent answering an instruction from the console (QUAL-001): the Core keeps it `READY` (`BUSY` is for a
 * Task, ADR 0011) but its turn runs, which the work snapshot says.
 */
export function isReplying(
  agent: Pick<AgentDto, "state" | "interaction">,
  work: Pick<AgentWorkDto, "turn"> | undefined,
): boolean {
  return agent.state === "READY" && agent.interaction === "structured" && work?.turn === "running";
}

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
