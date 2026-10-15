import type { AgentDto, AttemptDto, TaskDto } from "./api/types";

/** A Task that can still be cancelled: it has not completed, failed or been cancelled. */
export function isOpenTask(task: TaskDto): boolean {
  return task.status === "CREATED" || task.status === "READY" || task.status === "RUNNING";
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
