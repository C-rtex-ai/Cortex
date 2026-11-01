import type { AgentDto, AgentState, AgentWorkDto } from "./api/types";
import type { CommandKind } from "./state/agentsReducer";

/** Why Send waits while a structured Agent answers an instruction (QUAL-002). */
export const REPLYING_NOTE = "The agent is replying. Send when it finishes.";

/** Why an Agent's controls wait: one of its commands is in flight. */
export const BUSY_REASON = "Waiting for the Core to finish the current command";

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
  /** Only a `READY` Agent is held (ADR 0035); that it is also idle and structured is for `agentMenu` to say. */
  canPause: boolean;
  canResume: boolean;
}

/**
 * Which actions the Core accepts in each state (ADR 0004, "Estados e ações"). A `BUSY` Agent hosts a Task
 * (ADR 0011): it takes no manual instruction; stopping or restarting it cancels the Task's attempt, and the
 * Task waits for an Agent again. A `PAUSED` Agent (ADR 0035) keeps its session, so like a live one it is stopped or
 * restarted but neither started, edited nor removed; it is resumed.
 */
export function agentActions(state: AgentState): AgentActions {
  return {
    canStart: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canStop: state === "STARTING" || state === "READY" || state === "BUSY" || state === "PAUSED",
    canRestart:
      state === "READY" ||
      state === "BUSY" ||
      state === "PAUSED" ||
      state === "STOPPED" ||
      state === "FAILED" ||
      state === "CRASHED",
    canSend: state === "READY",
    canEdit: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canRemove: state === "CREATED" || state === "STOPPED" || state === "FAILED" || state === "CRASHED",
    canPause: state === "READY",
    canResume: state === "PAUSED",
  };
}

export type MenuAction = "pause" | "resume" | "stop" | "start" | "edit" | "restart" | "remove";

/** One row of the Agent's context menu: what it does, whether the Core would accept it now, and why not. */
export interface MenuEntry {
  action: MenuAction;
  label: string;
  enabled: boolean;
  /** Set exactly when `enabled` is false: the sentence shown on hover and read by assistive technology. */
  reason?: string;
  destructive?: boolean;
}

/**
 * The rows of an Agent's context menu, in their fixed order (Pause, Stop, Start, Edit, Restart, Remove), each
 * enabled only by what the Core reported about the Agent and disabled while a command of it is in flight. Pause and
 * Resume share the first slot: a paused Agent offers Resume. Stop alone stays available while another command runs,
 * because it is how a start that hangs is cancelled (ADR 0003), like `AgentControls`.
 */
export function agentMenu(
  agent: Pick<AgentDto, "state" | "interaction">,
  work: Pick<AgentWorkDto, "turn"> | undefined,
  pending: readonly CommandKind[],
): MenuEntry[] {
  const can = agentActions(agent.state);
  const busy = pending.length > 0;
  const stopping = pending.includes("stop");

  /** `reason` is what disables the row, in order of what the person can do about it. */
  const row = (action: MenuAction, label: string, reason: string | undefined, destructive = false): MenuEntry =>
    reason === undefined
      ? { action, label, enabled: true, ...(destructive ? { destructive } : {}) }
      : { action, label, enabled: false, reason, ...(destructive ? { destructive } : {}) };

  const pauseReason = busy
    ? BUSY_REASON
    : agent.interaction === "terminal"
      ? "A terminal agent takes the keys typed in its terminal; stop it instead."
      : agent.state === "BUSY"
        ? "The agent is working on a task: pause it once the task ends."
        : isReplying(agent, work)
          ? "The agent is replying: pause it when it finishes."
          : can.canPause
            ? undefined
            : `Cannot pause an agent that is ${agent.state}`;

  const first = can.canResume
    ? row("resume", "Resume", busy ? BUSY_REASON : undefined)
    : row("pause", "Pause", pauseReason);

  return [
    first,
    row("stop", "Stop", stopping ? BUSY_REASON : can.canStop ? undefined : `Cannot stop an agent that is ${agent.state}`),
    row(
      "start",
      "Start",
      busy
        ? BUSY_REASON
        : can.canStart
          ? undefined
          : can.canResume
            ? "The agent is paused: resume it."
            : `Cannot start an agent that is ${agent.state}`,
    ),
    row("edit", "Edit", busy ? BUSY_REASON : can.canEdit ? undefined : "Stop the agent to edit it."),
    row(
      "restart",
      "Restart",
      busy ? BUSY_REASON : can.canRestart ? undefined : `Cannot restart an agent that is ${agent.state}`,
    ),
    row("remove", "Remove", busy ? BUSY_REASON : can.canRemove ? undefined : "Stop the agent to remove it.", true),
  ];
}
