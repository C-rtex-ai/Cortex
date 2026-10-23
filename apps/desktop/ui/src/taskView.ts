import type { AgentDto, AttemptDto, RoutingDecisionDto, TaskDto } from "./api/types";

/** A Task that can still be cancelled: it has not completed, failed or been cancelled. */
export function isOpenTask(task: TaskDto): boolean {
  return task.status === "CREATED" || task.status === "READY" || task.status === "RUNNING" || task.status === "BLOCKED";
}

/** A `BLOCKED` Task a person may approve: its verification, not something else, holds it (ADR 0020). */
export function isApprovable(task: TaskDto): boolean {
  return task.status === "BLOCKED" && (task.cause?.code.startsWith("verification.") ?? false);
}

/** A Task with evidence to read: a person decides about it (`BLOCKED`, with a verification), or has decided. */
export function hasEvidence(task: TaskDto): boolean {
  return task.decisions.length > 0 || (task.status === "BLOCKED" && lastAttempt(task)?.verification != null);
}

/** The attempt with the highest number, or `null` before the first one starts. */
export function lastAttempt(task: TaskDto): AttemptDto | null {
  return task.attempts.reduce<AttemptDto | null>(
    (last, attempt) => (last === null || attempt.attempt_number > last.attempt_number ? attempt : last),
    null,
  );
}

/**
 * The Agent's name when the Core still lists it; an attempt can outlive its Agent. Until the list has been read
 * nothing is known: "—", never "removed agent".
 */
export function agentName(agentId: string, agents: AgentDto[], loaded: boolean): string {
  const name = agents.find((agent) => agent.agent_id === agentId)?.display_name;
  return name ?? (loaded ? "removed agent" : "—");
}

/**
 * The name of an Agent a routing decision mentions: the Core's name for it when still listed, else its id (the
 * decision keeps naming an Agent that was removed meanwhile).
 */
export function routedAgentLabel(agentId: string, agents: AgentDto[]): string {
  return agents.some((agent) => agent.agent_id === agentId) ? agentName(agentId, agents, true) : agentId;
}

/** The attempts of a Task that carry a routing decision, in the order they were made. */
export function routedAttempts(task: TaskDto): { attempt: AttemptDto; routing: RoutingDecisionDto }[] {
  return task.attempts
    .flatMap((attempt) => (attempt.routing ? [{ attempt, routing: attempt.routing }] : []))
    .sort((a, b) => a.attempt.attempt_number - b.attempt.attempt_number);
}

/** What is worth reading about a Task now: why it waits, what it reported, or why it ended without a result. */
export interface TaskDetail {
  kind: "waiting" | "result" | "cause";
  /** The full text; the screens shorten it where space is tight. */
  text: string;
  /** Stable code of the waiting reason or cause, for the tooltip. */
  code?: string;
  /** The result was cut by the Core. */
  truncated?: boolean;
}

/**
 * A waiting Task says why, a completed one says what it reported, and a failed or cancelled one says why it
 * ended. A running one has nothing to add: its attempt line is the information.
 */
export function taskDetail(task: TaskDto): TaskDetail | null {
  if ((task.status === "CREATED" || task.status === "READY") && task.waiting) {
    return { kind: "waiting", text: task.waiting.message, code: task.waiting.code };
  }
  if (task.status === "RUNNING") {
    const verification = lastAttempt(task)?.verification;
    if (verification && (verification.status === "PENDING" || verification.status === "RUNNING")) {
      return { kind: "waiting", text: "Turn completed — verifying" };
    }
  }
  if (task.status === "BLOCKED" && task.cause) {
    return { kind: "cause", text: task.cause.message, code: task.cause.code };
  }
  if (task.status === "COMPLETED") {
    return task.result?.text
      ? { kind: "result", text: task.result.text, truncated: task.result.truncated }
      : { kind: "result", text: "Finished without a final message." };
  }
  if (task.status === "FAILED" || task.status === "CANCELLED") {
    const cause = task.cause ?? lastAttempt(task)?.cause ?? null;
    if (cause) return { kind: "cause", text: cause.message, code: cause.code };
  }
  return null;
}

/** One line of at most `max` characters: whitespace collapsed, cut with an ellipsis. */
export function excerpt(text: string, max = 140): string {
  const line = text.replace(/\s+/g, " ").trim();
  const chars = Array.from(line);
  return chars.length <= max ? line : `${chars.slice(0, max - 1).join("")}…`;
}
