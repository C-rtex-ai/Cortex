import type { AgentDto, AttemptDto, ObjectiveDto, ProjectDto, RoutingDecisionDto, TaskDto } from "./api/types";
import { plainReason } from "./plainError";

/** A Task that can still be cancelled: it has not completed, failed or been cancelled. */
export function isOpenTask(task: TaskDto): boolean {
  return task.status === "CREATED" || task.status === "READY" || task.status === "RUNNING" || task.status === "BLOCKED";
}

/** A `BLOCKED` Task a person may approve: its verification, not something else, holds it (ADR 0020). */
export function isApprovable(task: TaskDto): boolean {
  return task.status === "BLOCKED" && (task.cause?.code.startsWith("verification.") ?? false);
}

/** The Tasks, with their Objective, whose verification waits for a person's decision, in the order the Core lists them. */
export function approvableTasks(objectives: ObjectiveDto[] | null): { objective: ObjectiveDto; task: TaskDto }[] {
  return (objectives ?? []).flatMap((objective) =>
    objective.tasks.filter(isApprovable).map((task) => ({ objective, task })),
  );
}

/** A Task a person may move to another Agent: it waits (`CREATED`, `READY` or `BLOCKED`) and no attempt runs. */
export function isReassignable(task: TaskDto): boolean {
  const last = lastAttempt(task);
  return (task.status === "CREATED" || task.status === "READY" || task.status === "BLOCKED") && (last === null || last.outcome !== null);
}

/**
 * A Task with evidence to read: a person decides about it (`BLOCKED`, with a verification), has decided or moved
 * it, or it is complete and says why, what it handed over and where it ran.
 */
export function hasEvidence(task: TaskDto): boolean {
  const verification = lastAttempt(task)?.verification != null;
  return (
    task.decisions.length > 0 ||
    task.reassignments.length > 0 ||
    task.result?.evidence != null ||
    task.attempts.some((attempt) => attempt.handoff !== null || attempt.workspace !== null) ||
    ((task.status === "BLOCKED" || task.status === "COMPLETED") && verification)
  );
}

/** Where a Task stands in the graph of its Objective. */
export interface TaskLinks {
  /** 1 for a Task that waits for none, else 1 + the highest step of those it waits for: one step can run in parallel. */
  step: number;
  /** The Tasks it waits for, in the order it names them. */
  after: TaskDto[];
  /** The Tasks that wait for it. */
  unblocks: TaskDto[];
}

/** The graph of an Objective, from the `dependencies` of its Tasks, by `task_id`. */
export function taskLinks(objective: ObjectiveDto): Map<string, TaskLinks> {
  const byId = new Map(objective.tasks.map((task) => [task.task_id, task]));
  const steps = new Map<string, number>();
  // The Core refuses a cycle; `walking` keeps a damaged record from looping forever.
  const walking = new Set<string>();
  const stepOf = (task: TaskDto): number => {
    const known = steps.get(task.task_id);
    if (known !== undefined) return known;
    if (walking.has(task.task_id)) return 1;
    walking.add(task.task_id);
    const before = task.dependencies.flatMap((id) => (byId.has(id) ? [stepOf(byId.get(id)!)] : []));
    walking.delete(task.task_id);
    const step = 1 + Math.max(0, ...before);
    steps.set(task.task_id, step);
    return step;
  };
  return new Map(
    objective.tasks.map((task) => [
      task.task_id,
      {
        step: stepOf(task),
        after: task.dependencies.flatMap((id) => (byId.has(id) ? [byId.get(id)!] : [])),
        unblocks: objective.tasks.filter((other) => other.dependencies.includes(task.task_id)),
      },
    ]),
  );
}

/** The attempt with the highest number, or `null` before the first one starts. */
export function lastAttempt(task: TaskDto): AttemptDto | null {
  return task.attempts.reduce<AttemptDto | null>(
    (last, attempt) => (last === null || attempt.attempt_number > last.attempt_number ? attempt : last),
    null,
  );
}

/**
 * The Task an Agent works on and its attempt: the one it hosts now (`current_execution_id`, set while `BUSY`), else the
 * Task its latest turn reported. `null` when neither is among the Objectives the window has read.
 */
export function hostedTask(
  agent: Pick<AgentDto, "current_execution_id" | "work">,
  objectives: ObjectiveDto[] | null,
): { task: TaskDto; attempt: AttemptDto | null } | null {
  const executionId = agent.current_execution_id ?? agent.work.execution_id;
  for (const objective of objectives ?? []) {
    for (const task of objective.tasks) {
      const attempt = executionId ? task.attempts.find((candidate) => candidate.execution_id === executionId) : undefined;
      if (attempt) return { task, attempt };
      if (!executionId && task.task_id === agent.work.task_id) return { task, attempt: lastAttempt(task) };
    }
  }
  return null;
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
  /** What a person reads: plain English for a wait or a cause, the agent's own text for a result. */
  text: string;
  /** Stable code of the waiting reason or cause; for "Show details", never for the line itself. */
  code?: string;
  /** The Core's own wording behind `text`; for "Show details". */
  raw?: string;
  /** The result was cut by the Core. */
  truncated?: boolean;
}

/** A wait or a cause, said in plain English; the code and the Core's sentence ride along for "Show details". */
function reason(kind: "waiting" | "cause", code: string, message: string): TaskDetail {
  const fallback =
    kind === "waiting"
      ? "This task is waiting. Open Show details for the reason."
      : "This task did not finish. Open Show details for the reason.";
  return { kind, text: plainReason(code, message, fallback), code, raw: message };
}

/**
 * A waiting Task says why, a completed one says what it reported, and a failed or cancelled one says why it
 * ended. A running one has nothing to add: its attempt line is the information.
 */
export function taskDetail(task: TaskDto): TaskDetail | null {
  if ((task.status === "CREATED" || task.status === "READY") && task.waiting) {
    return reason("waiting", task.waiting.code, task.waiting.message);
  }
  if (task.status === "RUNNING") {
    const verification = lastAttempt(task)?.verification;
    if (verification && (verification.status === "PENDING" || verification.status === "RUNNING")) {
      return { kind: "waiting", text: "Turn completed — verifying" };
    }
  }
  if (task.status === "BLOCKED" && task.cause) {
    return reason("cause", task.cause.code, task.cause.message);
  }
  if (task.status === "COMPLETED") {
    return task.result?.text
      ? { kind: "result", text: task.result.text, truncated: task.result.truncated }
      : { kind: "result", text: "Finished without a final message." };
  }
  if (task.status === "FAILED" || task.status === "CANCELLED") {
    const cause = task.cause ?? lastAttempt(task)?.cause ?? null;
    if (cause) return reason("cause", cause.code, cause.message);
  }
  return null;
}

/** One line of at most `max` characters: whitespace collapsed, cut with an ellipsis. */
export function excerpt(text: string, max = 140): string {
  const line = text.replace(/\s+/g, " ").trim();
  const chars = Array.from(line);
  return chars.length <= max ? line : `${chars.slice(0, max - 1).join("")}…`;
}

/** The Core's limit for a Task title; the first line of the instruction is cut to it. */
export const MAX_TITLE_CHARS = 200;

/** Control characters (a tab included), which the Core refuses in a title. */
const CONTROL = /[\u0000-\u001f\u007f-\u009f]+/g;

/**
 * The title of the Objective and its Task: the first line of the instruction that is not blank, with control
 * characters turned into spaces. The description keeps the text as typed.
 */
export function titleOf(text: string): string {
  const line = text.split(/\r?\n/).find((candidate) => candidate.trim() !== "") ?? "";
  return Array.from(line.replace(CONTROL, " ").trim()).slice(0, MAX_TITLE_CHARS).join("").trimEnd();
}

/** The four groups of the Tasks list, in the order they are shown. */
export type TaskGroup = "progress" | "review" | "backlog" | "done";
export const TASK_GROUPS: { id: TaskGroup; label: string }[] = [
  { id: "progress", label: "In progress" },
  { id: "review", label: "In review" },
  { id: "backlog", label: "Backlog" },
  { id: "done", label: "Done" },
];

/** Where a Task sits: running, waiting for a person's decision, not started yet, or ended. */
export function taskGroup(task: TaskDto): TaskGroup {
  if (task.status === "RUNNING") return "progress";
  if (task.status === "BLOCKED") return "review";
  if (task.status === "CREATED" || task.status === "READY") return "backlog";
  return "done";
}

/** Where an Objective sits: as its most urgent Task, and done only when every Task ended. */
export function objectiveGroup(objective: ObjectiveDto): TaskGroup {
  const groups = new Set(objective.tasks.map(taskGroup));
  for (const group of ["progress", "review", "backlog"] as const) if (groups.has(group)) return group;
  return "done";
}

/** A short key for a project, from its name: `Landing-Machine` → `LM`, `Cortex` → `COR`. */
export function projectKey(name: string): string {
  const words = name.split(/[^A-Za-z0-9]+|(?<=[a-z])(?=[A-Z])/).filter(Boolean);
  const key = words.length > 1 ? words.map((word) => word[0]).join("") : (words[0] ?? "T").slice(0, 3);
  return key.slice(0, 4).toUpperCase();
}

/**
 * `LM-7`: each Objective with several Tasks and each Task gets the next number of its project, by creation. The
 * numbers are worked out here from what the Core lists; they stay put as long as nothing older is gone.
 */
export function taskKeys(objectives: ObjectiveDto[], projects: ProjectDto[]): Map<string, string> {
  const keys = new Map<string, string>();
  const byProject = new Map<string, { id: string; at: string }[]>();
  for (const objective of objectives) {
    const items = byProject.get(objective.project_id) ?? [];
    // The parent takes its number just before its first Task, whatever clock stamped it.
    const first = objective.tasks.reduce((at, task) => (task.created_at < at ? task.created_at : at), objective.created_at);
    if (objective.tasks.length > 1) items.push({ id: objective.objective_id, at: first });
    for (const task of objective.tasks) items.push({ id: task.task_id, at: task.created_at });
    byProject.set(objective.project_id, items);
  }
  for (const [projectId, items] of byProject) {
    const name = projects.find((project) => project.project_id === projectId)?.name ?? "Task";
    const key = projectKey(name);
    items
      .sort((a, b) => a.at.localeCompare(b.at))
      .forEach((item, index) => keys.set(item.id, `${key}-${index + 1}`));
  }
  return keys;
}
