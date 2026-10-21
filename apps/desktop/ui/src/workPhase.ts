import type { AgentDto, AgentWorkDto, WorkPhaseId, WorkProgressDto } from "./api/types";

/** The only place where a phase id becomes text. */
const PHASE_LABEL: Record<WorkPhaseId, string> = {
  unclassified: "Working",
  scoping: "Scoping",
  planning: "Planning",
  researching: "Researching",
  writing_code: "Writing code",
  running_commands: "Running commands",
  running_tests: "Running tests",
  reviewing: "Reviewing",
  fixing: "Fixing",
  awaiting_approval: "Awaiting approval",
  finished: "Done",
  blocked: "Blocked",
};

/** Shown where no phase applies. */
export const NO_PHASE = "—";

export const TERMINAL_MODE_TITLE = "Not reported in terminal mode";
export const PROGRESS_KNOWN_TITLE = "Steps the runtime marked done in its own plan";
export const PROGRESS_UNKNOWN_TITLE = "The runtime reported no plan for this turn";

/** What colours the phase; the text carries the meaning, the tone only reinforces it. */
export type PhaseTone = "neutral" | "healthy" | "failure";

export interface PhaseView {
  label: string;
  tone: PhaseTone;
  /** Tooltip, when the label alone does not explain itself. */
  title?: string;
  /** What a screen reader hears for the row. */
  speech: string;
}

export interface ProgressView {
  /** `step 1/3`, or `step —` while unknown. */
  text: string;
  /** Known progress only: `completed` is kept within `0..total`. */
  known: { completed: number; total: number; fraction: number } | null;
  title: string;
}

export interface WorkView {
  phase: PhaseView;
  progress: ProgressView;
}

/** The label for a phase id. */
export function phaseLabel(phase: WorkPhaseId): string {
  return PHASE_LABEL[phase];
}

/** What the work says when there is no phase: how the turn ended, else nothing. */
function fallbackLabel(work: AgentWorkDto): string {
  if (work.turn === "failed") return "Turn failed";
  if (work.turn === "interrupted") return "Interrupted";
  return NO_PHASE;
}

function phaseTone(work: AgentWorkDto): PhaseTone {
  if (work.phase === "finished") return "healthy";
  if (work.phase === "blocked" || (work.phase === null && work.turn === "failed")) return "failure";
  return "neutral";
}

function phaseView(label: string, tone: PhaseTone, title?: string): PhaseView {
  return { label, tone, title, speech: `Phase: ${label === NO_PHASE ? "none" : label}` };
}

/** `completed/total` as a text and a bar fraction. A plan without steps says nothing, so it counts as unknown. */
export function progressView(progress: WorkProgressDto | null): ProgressView {
  if (progress === null || !(progress.total > 0)) {
    return { text: "step —", known: null, title: PROGRESS_UNKNOWN_TITLE };
  }
  const completed = Math.min(Math.max(progress.completed, 0), progress.total);
  const known = { completed, total: progress.total, fraction: completed / progress.total };
  return { text: `step ${completed}/${progress.total}`, known, title: PROGRESS_KNOWN_TITLE };
}

/**
 * What an Agent card shows of the work the Core reported. Phase and progress count only while the Agent can be in a
 * turn (READY or BUSY), so nothing stale outlives a stop or a crash; a terminal-mode Agent reports neither.
 */
export function workView(agent: Pick<AgentDto, "state" | "interaction">, work: AgentWorkDto | undefined): WorkView {
  if (agent.interaction === "terminal") {
    return {
      phase: phaseView(NO_PHASE, "neutral", TERMINAL_MODE_TITLE),
      progress: { text: "step —", known: null, title: TERMINAL_MODE_TITLE },
    };
  }
  if (!work || (agent.state !== "READY" && agent.state !== "BUSY")) {
    return { phase: phaseView(NO_PHASE, "neutral"), progress: progressView(null) };
  }
  const label = work.phase === null ? fallbackLabel(work) : PHASE_LABEL[work.phase];
  return { phase: phaseView(label, phaseTone(work)), progress: progressView(work.progress) };
}
