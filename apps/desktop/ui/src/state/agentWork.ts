import type { AgentWorkDto, CortexEventDto, WorkPhaseId, WorkProgressDto, WorkTurn } from "../api/types";

/** The events that carry the whole work snapshot after a change. */
export const WORK_EVENTS: ReadonlySet<string> = new Set(["agent.phase_changed", "agent.progress_changed"]);

const TURNS: ReadonlySet<string> = new Set<WorkTurn>(["idle", "running", "completed", "interrupted", "failed"]);
const PHASES: ReadonlySet<string> = new Set<WorkPhaseId>([
  "unclassified",
  "scoping",
  "planning",
  "researching",
  "writing_code",
  "running_commands",
  "running_tests",
  "reviewing",
  "fixing",
  "awaiting_approval",
  "finished",
  "blocked",
]);

function isCount(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 0;
}

function optionalId(value: unknown): string | null | undefined {
  if (value === undefined || value === null) return null;
  return typeof value === "string" ? value : undefined;
}

/**
 * The Agent and the work an `agent.phase_changed` or `agent.progress_changed` event carries, stamped with the
 * event's time. `null` when the payload is not what the Core promises: the caller then reads the Agent instead of
 * showing a guess.
 */
export function workFromEvent(event: CortexEventDto): { agentId: string; work: AgentWorkDto } | null {
  const { payload } = event;
  const { agent_id: agentId, revision, turn, phase, progress } = payload;
  if (typeof agentId !== "string" || !isCount(revision)) return null;
  if (typeof turn !== "string" || !TURNS.has(turn)) return null;
  if (phase !== null && (typeof phase !== "string" || !PHASES.has(phase))) return null;

  let steps: WorkProgressDto | null = null;
  if (progress !== null && progress !== undefined) {
    const { completed, total } = progress as Partial<WorkProgressDto>;
    if (!isCount(completed) || !isCount(total)) return null;
    steps = { completed, total };
  }

  const sessionId = optionalId(payload.session_id);
  const executionId = optionalId(payload.execution_id);
  const taskId = optionalId(payload.task_id);
  if (sessionId === undefined || executionId === undefined || taskId === undefined) return null;

  return {
    agentId,
    work: {
      revision,
      turn: turn as WorkTurn,
      phase: phase as WorkPhaseId | null,
      progress: steps,
      session_id: sessionId,
      execution_id: executionId,
      task_id: taskId,
      updated_at: event.timestamp,
    },
  };
}
