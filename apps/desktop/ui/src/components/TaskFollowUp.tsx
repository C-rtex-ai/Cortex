import { useState } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, AgentWorkDto, ApprovalDto, ErrorDto, ProjectInsightsDto, TaskDto } from "../api/types";
import type { ReadinessNote } from "../newTask";
import { useRunFix } from "../state/ErrorFixes";
import { useProjects } from "../state/ProjectsProvider";
import { lastAttempt } from "../taskView";
import { workView } from "../workPhase";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import noteStyles from "./NewTaskDialog.module.css";
import styles from "./TaskFollowUp.module.css";
import { useAgentCommands } from "./useAgentCommands";

type NoteAction = NonNullable<ReadinessNote["action"]>;

function actionLabel(action: NoteAction): string {
  if (action.kind === "open-runtimes") return "Open Runtimes";
  if (action.kind === "connect-project") return "Connect folder…";
  return `${action.kind === "start" ? "Start" : "Resume"} ${action.agent.display_name}`;
}

/**
 * What keeps a task from running, each with the one action that fixes it here, through the same commands as the
 * Agents, Projects and Runtimes screens. `onLeave` runs before an action that opens another screen.
 */
export function ReadinessNotes({
  notes,
  disabled = false,
  onLeave,
}: {
  notes: ReadinessNote[];
  disabled?: boolean;
  onLeave?: () => void;
}) {
  const { connect, connecting, problem, dismissProblem } = useProjects();
  const runFix = useRunFix();
  const runCommand = useAgentCommands();
  const [error, setError] = useState<ErrorDto | null>(null);
  const [acting, setActing] = useState(false);

  const act = async (action: NoteAction) => {
    setError(null);
    if (action.kind === "open-runtimes") {
      onLeave?.();
      runFix?.("open-runtimes");
      return;
    }
    setActing(true);
    try {
      if (action.kind === "connect-project") await connect();
      else await runCommand(action.kind, action.agent);
    } catch (reason) {
      setError(toErrorDto(reason));
    } finally {
      setActing(false);
    }
  };

  if (notes.length === 0) return null;
  const connectProblem = notes.some((note) => note.action?.kind === "connect-project") ? problem : null;
  return (
    <>
      <ul className={noteStyles.notes} aria-label="Before it can run">
        {notes.map((note) => (
          <li key={note.text} className={noteStyles.note}>
            <span>{note.text}</span>
            {note.action ? (
              <Button size="sm" disabled={disabled || acting || connecting} onClick={() => void act(note.action!)}>
                {actionLabel(note.action)}
              </Button>
            ) : null}
          </li>
        ))}
      </ul>
      {error ? <ErrorNotice error={error} onDismiss={() => setError(null)} /> : null}
      {connectProblem ? <ErrorNotice error={connectProblem} onDismiss={dismissProblem} /> : null}
    </>
  );
}

/** The permission requests the running attempt of `task` waits on: same Agent, same runtime session. */
export function waitingApprovals(task: TaskDto, approvals: ApprovalDto[] | null): ApprovalDto[] {
  const last = lastAttempt(task);
  if (task.status !== "RUNNING" || !last || last.outcome !== null) return [];
  return (approvals ?? []).filter(
    (approval) =>
      approval.state === "pending" && approval.agent_id === last.agent_id && approval.session_id === last.session_id,
  );
}

/** A request the task's turn waits on, decided here exactly as on the Approvals screen. */
export function TaskApproval({
  approval,
  onDecide,
}: {
  approval: ApprovalDto;
  onDecide: (approvalId: string, allow: boolean) => Promise<void>;
}) {
  const [deciding, setDeciding] = useState(false);
  const decide = async (allow: boolean) => {
    setDeciding(true);
    try {
      await onDecide(approval.approval_id, allow);
    } finally {
      setDeciding(false);
    }
  };
  return (
    <div className={styles.line}>
      <span className={styles.text}>
        {`Waiting for your permission (${approval.risk} risk): ${approval.tool}`}
        {approval.summary ? <code className={styles.code}>{approval.summary}</code> : null}
      </span>
      <span className={styles.buttons}>
        <Button size="sm" variant="primary" disabled={deciding} onClick={() => void decide(true)}>
          Allow
        </Button>
        <Button size="sm" disabled={deciding} onClick={() => void decide(false)}>
          Deny
        </Button>
      </span>
    </div>
  );
}

/**
 * What the Agent running the task last reported: its phase and the steps of its own plan. Nothing is shown before it
 * reports, and a plan without steps says "step —": no percentage is made up.
 */
export function taskProgress(task: TaskDto, agents: AgentDto[], reported: Record<string, AgentWorkDto>): string | null {
  const last = lastAttempt(task);
  if (task.status !== "RUNNING" || !last || last.outcome !== null) return null;
  const agent = agents.find((candidate) => candidate.agent_id === last.agent_id);
  const work = reported[last.agent_id];
  if (!agent || !work || work.task_id !== task.task_id || work.phase === null) return null;
  const view = workView(agent, work);
  return `Now: ${view.phase.label} · ${view.progress.text}`;
}

/** A Task whose turns may have changed the project's folder, and which ran in it rather than in a worktree. */
export function changesFolder(task: TaskDto): boolean {
  const last = lastAttempt(task);
  return last !== null && last.workspace === null && task.status !== "RUNNING" && task.status !== "READY";
}

/**
 * Where the result of a task that ran in its own worktree is (ADR 0027): there until a person integrates it, which
 * the window does not do (`integrate_task` over MCP stages it in the project folder, uncommitted).
 */
export function WorktreeNote({ task }: { task: TaskDto }) {
  const workspace = [...task.attempts].reverse().find((attempt) => attempt.workspace !== null)?.workspace ?? null;
  if (!workspace || task.status === "RUNNING" || task.status === "READY" || task.status === "CREATED") return null;
  const where = workspace.branch ? `${workspace.branch} (${workspace.path})` : workspace.path;
  const text = task.integration
    ? `Integrated into the project folder: ${task.integration.files} file${task.integration.files === 1 ? "" : "s"} staged, not committed.`
    : task.status === "COMPLETED"
      ? `The result is in the worktree ${where}, not in the project folder. Only a person integrates it, with the MCP tool integrate_task.`
      : `The agent worked in the worktree ${where}, not in the project folder.`;
  return (
    <div role="row" className={styles.worktree}>
      <div role="cell" aria-colspan={6} className={styles.text}>
        {text}
      </div>
    </div>
  );
}

function plural(count: number, word: string): string | null {
  return count > 0 ? `${count} ${word}` : null;
}

/** What Git says of the folder, in one line. */
function folderLine(insights: ProjectInsightsDto): string {
  const { repository } = insights;
  if (insights.access === "denied") return `Cortex cannot read the folder: ${insights.access_reason ?? "access denied"}.`;
  if (insights.access !== "readable") return "The folder is gone or is not a folder any more.";
  if (repository.state === "none") return "Not a Git repository: Cortex cannot list what changed.";
  if (repository.state === "git_missing") return "Git is not installed: Cortex cannot list what changed.";
  if (repository.state === "unreadable") return `Git could not read it: ${repository.reason ?? "unknown reason"}.`;
  const where = repository.branch ?? (repository.detached ? `detached at ${repository.head ?? "?"}` : "no commit yet");
  const changes = repository.changes;
  if (!changes || changes.clean) return `${where} · no uncommitted changes`;
  const counts = [
    plural(changes.staged, "staged"),
    plural(changes.modified, "modified"),
    plural(changes.untracked, "untracked"),
    plural(changes.conflicted, "conflicted"),
  ].filter(Boolean);
  return `${where} · ${counts.join(", ")}${changes.partial ? " (at least)" : ""}`;
}

/**
 * The project's folder as Git sees it now, read on request (a look runs Git): the changes a task made in the shared
 * folder are not recorded per task, so this is the whole folder, earlier changes included. Nothing is committed.
 */
export function FolderCheck({ projectId }: { projectId: string }) {
  const { inspect } = useProjects();
  const [insights, setInsights] = useState<ProjectInsightsDto | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [reading, setReading] = useState(false);
  const look = async () => {
    setReading(true);
    setError(null);
    try {
      setInsights(await inspect(projectId));
    } catch (reason) {
      setError(toErrorDto(reason));
    } finally {
      setReading(false);
    }
  };
  return (
    <div className={styles.folder}>
      <div className={styles.line}>
        <span className={styles.text}>
          {insights
            ? `Project folder now: ${folderLine(insights)}`
            : "The agent worked in the project's folder. Cortex did not commit anything."}
        </span>
        <Button size="sm" disabled={reading} onClick={() => void look()}>
          {insights ? "Check again" : "Check the folder"}
        </Button>
      </div>
      {insights ? (
        <p className={styles.note}>
          The whole folder, including changes made before this task. Review them with your own Git tools.
        </p>
      ) : null}
      {error ? <ErrorNotice error={error} onDismiss={() => setError(null)} /> : null}
    </div>
  );
}
