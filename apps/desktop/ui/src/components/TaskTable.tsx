import { Fragment, useRef, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { taskAgents, taskReadiness } from "../newTask";
import { useAgents } from "../state/AgentsProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useSettings } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import {
  agentName,
  excerpt,
  hasEvidence,
  isApprovable,
  isOpenTask,
  isReassignable,
  lastAttempt,
  routedAttempts,
  taskDetail,
  taskLinks,
  type TaskLinks,
} from "../taskView";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import { RoutingDecision, WaitingExclusions } from "./RoutingDecision";
import { TaskEvidence } from "./TaskEvidence";
import {
  changesFolder,
  FolderCheck,
  ReadinessNotes,
  TaskApproval,
  taskProgress,
  waitingApprovals,
  WorktreeNote,
} from "./TaskFollowUp";
import { TaskStatus } from "./TaskStatus";
import styles from "./TaskTable.module.css";

const COLUMNS = ["Task", "Status", "Attempts", "Detail"];

/** Tasks that ended: an Objective whose tasks all did can be folded away. */
const ENDED = new Set(["COMPLETED", "FAILED", "CANCELLED"]);

/** A task opens its details by itself only when a person must decide about it (it is BLOCKED). */
const opensByItself = (task: TaskDto) => task.status === "BLOCKED";

/**
 * The waits for an Agent that could run the task but is not free: starting or resuming it, or fixing its CLI, ends
 * them. An ineligible Agent (a capability the task needs) is not one: starting it would change nothing.
 */
const AGENT_WAITS = new Set(["waiting.agent_unavailable", "waiting.no_available_agent"]);

/** "2 · FAILED · alpha": how many attempts there were, and how the last one went on which Agent; before the first, who takes it. */
function attemptsLabel(task: TaskDto, agents: AgentDto[], loaded: boolean): string {
  const last = lastAttempt(task);
  if (!last) return `0 · ${task.assigned_agent_id ? agentName(task.assigned_agent_id, agents, loaded) : "automatic"}`;
  return `${task.attempts.length} · ${last.outcome ?? "RUNNING"} · ${agentName(last.agent_id, agents, loaded)}`;
}

/** "Step 2 · after Setup (COMPLETED) · unblocks Tests": where the Task stands in the graph of its Objective. */
function graphLine(links: TaskLinks): string {
  const named = (tasks: TaskDto[]) => tasks.map((task) => `${task.title} (${task.status})`).join(", ");
  return [
    `Step ${links.step}`,
    links.after.length > 0 ? `after ${named(links.after)}` : null,
    links.unblocks.length > 0 ? `unblocks ${named(links.unblocks)}` : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");
}

/** The Tasks screen body: every Task of every Objective, oldest first, with its attempts and what it reported. */
export function TaskTable() {
  const { objectives, error, cancelling, cancelTask, approveTask, retryTask, reassignTask } = useTasks();
  const { state } = useAgents();
  const { setup } = useRuntimeSetup();
  const { approvals, decide: decideApproval } = useSettings();
  const [actionError, setActionError] = useState<ErrorDto | null>(null);
  // The project the table is narrowed to; "" shows every project. Offered only with two projects or more.
  const [projectFilter, setProjectFilter] = useState("");
  const manyProjects = state.projects.length > 1;
  const shownProject = manyProjects && state.projects.some((project) => project.project_id === projectFilter) ? projectFilter : "";
  const projectName = (projectId: string) =>
    state.projects.find((project) => project.project_id === projectId)?.name ?? projectId;

  /** Allows or denies a request a task waits on; a refusal (it expired, it was decided) shows above the table. */
  const answer = async (approvalId: string, allow: boolean) => {
    setActionError(null);
    try {
      await decideApproval(approvalId, allow);
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
  };
  // The tasks and Objectives the person opened or closed against their default (details closed, Objectives open).
  const [flippedTasks, setFlippedTasks] = useState<Set<string>>(() => new Set());
  const [foldedObjectives, setFoldedObjectives] = useState<Set<string>>(() => new Set());
  const flip = (set: Set<string>, id: string) => {
    const next = new Set(set);
    if (!next.delete(id)) next.add(id);
    return next;
  };
  // A task that opened by itself stays open once decided, so what the person just read does not jump away.
  const openedByItself = useRef<Set<string>>(new Set());
  const isOpen = (task: TaskDto) => {
    if (opensByItself(task)) openedByItself.current.add(task.task_id);
    return openedByItself.current.has(task.task_id) !== flippedTasks.has(task.task_id);
  };
  // The Task whose "move to another Agent" form is open, and the Agent chosen in it ("" is any eligible Agent).
  const [moving, setMoving] = useState<{ taskId: string; target: string } | null>(null);

  /** Moves `task` as of the attempt shown; a refusal shows above the table, and the form stays open. */
  const move = async (task: TaskDto) => {
    if (moving === null) return;
    setActionError(null);
    try {
      await reassignTask(task.task_id, moving.target === "" ? null : moving.target, lastAttempt(task)?.execution_id);
      setMoving(null);
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
  };

  /** Runs a decision about `task`, as of the attempt shown; a refusal shows above the table. */
  const decide = async (action: (taskId: string, executionId?: string) => Promise<void>, task: TaskDto) => {
    setActionError(null);
    try {
      await action(task.task_id, lastAttempt(task)?.execution_id);
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
  };

  const shown = (objectives ?? []).filter((objective) => shownProject === "" || objective.project_id === shownProject);
  const taskCount = shown.reduce((count, objective) => count + objective.tasks.length, 0);

  let empty: string | null = null;
  if (objectives === null) empty = error ? null : "Loading tasks…";
  else if (taskCount === 0) empty = shownProject === "" ? "No tasks yet. Create one with New task." : "No tasks in this project.";

  /** One task: its row, what it waits on from a person, and, when open, everything it reported. */
  function taskRows(objective: ObjectiveDto, task: TaskDto, graph: TaskLinks | null) {
    const detail = taskDetail(task);
    const attempts = attemptsLabel(task, state.agents, state.loaded);
    const progress = taskProgress(task, state.agents, state.work);
    const waiting = waitingApprovals(task, approvals);
    // Only a wait an Agent of the project can end gets the fixes; the Core's reason stays in the Detail column.
    const notes =
      (task.status === "READY" || task.status === "CREATED") && task.waiting && AGENT_WAITS.has(task.waiting.code)
        ? taskReadiness(
            task.assigned_agent_id ?? "",
            taskAgents(objective.project_id, state.agents),
            state.runtimes,
            setup,
          )
        : [];
    const open = isOpen(task);
    return (
      <Fragment key={task.task_id}>
        <div role="row" className={`${styles.row} ${styles.data}`}>
          <span role="cell">
            <button
              type="button"
              className={styles.toggle}
              aria-expanded={open}
              aria-label={`${open ? "Hide" : "Show"} the details of task ${task.title}`}
              onClick={() => setFlippedTasks((held) => flip(held, task.task_id))}
            >
              <span className={styles.chevron} data-open={open || undefined} aria-hidden="true" />
            </button>
          </span>
          <span role="cell" className={`${styles.name} ${styles.task}`} title={task.title}>
            {task.title}
          </span>
          <span role="cell">
            <TaskStatus status={task.status} />
          </span>
          <span role="cell" className={styles.name} title={attempts}>
            {attempts}
          </span>
          <span
            role="cell"
            className={`${styles.name} ${task.status === "FAILED" || task.status === "BLOCKED" ? styles.cause : ""}`}
            title={detail?.text}
          >
            {detail ? excerpt(detail.text) : ""}
            {detail?.truncated ? " (truncated)" : ""}
          </span>
          <span role="cell" className={styles.actions}>
            {isApprovable(task) ? (
              <Button
                size="sm"
                aria-label={`Approve task ${task.title}`}
                disabled={cancelling.has(task.task_id)}
                onClick={() => void decide(approveTask, task)}
              >
                Approve
              </Button>
            ) : null}
            {task.status === "BLOCKED" ? (
              <Button
                size="sm"
                aria-label={`Retry task ${task.title}`}
                disabled={cancelling.has(task.task_id)}
                onClick={() => void decide(retryTask, task)}
              >
                Retry
              </Button>
            ) : null}
            {isReassignable(task) ? (
              <Button
                size="sm"
                aria-label={`Move task ${task.title} to another agent`}
                aria-expanded={moving?.taskId === task.task_id}
                disabled={cancelling.has(task.task_id)}
                onClick={() =>
                  setMoving(
                    moving?.taskId === task.task_id
                      ? null
                      : { taskId: task.task_id, target: task.assigned_agent_id ?? "" },
                  )
                }
              >
                Move
              </Button>
            ) : null}
            {isOpenTask(task) ? (
              <Button
                size="sm"
                aria-label={`Cancel task ${task.title}`}
                disabled={cancelling.has(task.task_id)}
                title={cancelling.has(task.task_id) ? "Cancelling…" : undefined}
                onClick={() => void decide(cancelTask, task)}
              >
                Cancel
              </Button>
            ) : null}
          </span>
        </div>
        {open && detail?.raw !== undefined ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6}>
              <Details>
                <Fact label="Code">{detail.code}</Fact>
                <Fact label="Message">{detail.raw}</Fact>
              </Details>
            </div>
          </div>
        ) : null}
        {open && graph ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6} className={styles.graph}>
              {graphLine(graph)}
            </div>
          </div>
        ) : null}
        {moving?.taskId === task.task_id ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6} className={styles.move}>
              <select
                className={styles.select}
                aria-label={`Agent for task ${task.title}`}
                value={moving.target}
                onChange={(event) => setMoving({ taskId: task.task_id, target: event.target.value })}
              >
                <option value="">Any eligible agent</option>
                {state.agents
                  .filter((agent) => agent.project_id === objective.project_id)
                  .map((agent) => (
                    <option key={agent.agent_id} value={agent.agent_id}>
                      {agent.display_name}
                    </option>
                  ))}
              </select>
              <Button
                size="sm"
                aria-label={`Confirm the move of task ${task.title}`}
                disabled={cancelling.has(task.task_id)}
                onClick={() => void move(task)}
              >
                Confirm
              </Button>
              <Button size="sm" aria-label={`Close the move of task ${task.title}`} onClick={() => setMoving(null)}>
                Close
              </Button>
            </div>
          </div>
        ) : null}
        {progress ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6} className={styles.graph}>
              {progress}
            </div>
          </div>
        ) : null}
        {waiting.map((approval) => (
          <div key={approval.approval_id} role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6}>
              <TaskApproval approval={approval} onDecide={answer} />
            </div>
          </div>
        ))}
        {open && hasEvidence(task) ? (
          <div role="row" className={styles.detailRow}>
            <div role="cell" aria-colspan={6}>
              <TaskEvidence task={task} agents={state.agents} />
            </div>
          </div>
        ) : null}
        {notes.length > 0 ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6}>
              <ReadinessNotes notes={notes} disabled={cancelling.has(task.task_id)} />
            </div>
          </div>
        ) : null}
        {open && changesFolder(task) ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6}>
              <FolderCheck projectId={objective.project_id} />
            </div>
          </div>
        ) : null}
        <WorktreeNote task={task} />
        {open && detail?.kind === "waiting" && task.waiting && task.waiting.excluded.length > 0 ? (
          <div role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6}>
              <WaitingExclusions excluded={task.waiting.excluded} agents={state.agents} />
            </div>
          </div>
        ) : null}
        {(open ? routedAttempts(task) : []).map(({ attempt, routing }) => (
          <div key={attempt.execution_id} role="row" className={styles.routing}>
            <div role="cell" aria-colspan={6}>
              <RoutingDecision
                attempt={attempt}
                routing={routing}
                context={{ agents: state.agents, runtimes: state.runtimes }}
              />
            </div>
          </div>
        ))}
      </Fragment>
    );
  }

  return (
    <div className={styles.area}>
      {manyProjects ? (
        <div className={styles.filter}>
          <select
            className={styles.select}
            aria-label="Project filter"
            value={shownProject}
            onChange={(event) => setProjectFilter(event.target.value)}
          >
            <option value="">All projects</option>
            {state.projects.map((project) => (
              <option key={project.project_id} value={project.project_id}>
                {project.name}
              </option>
            ))}
          </select>
        </div>
      ) : null}
      {actionError || error ? (
        <div className={styles.notice}>
          <ErrorNotice
            error={actionError ?? error!}
            onDismiss={actionError ? () => setActionError(null) : undefined}
          />
        </div>
      ) : null}
      <div role="table" aria-label="Tasks" className={styles.table}>
        <div role="row" className={`${styles.row} ${styles.head}`}>
          <span role="columnheader" aria-label="Details" />
          {COLUMNS.map((name) => (
            <span key={name} role="columnheader">
              {name}
            </span>
          ))}
          <span role="columnheader" aria-label="Actions" />
        </div>
        {shown.map((objective: ObjectiveDto) => {
          const links = taskLinks(objective);
          const done = objective.tasks.filter((task) => task.status === "COMPLETED").length;
          const folded = foldedObjectives.has(objective.objective_id);
          const objectiveLabel = manyProjects ? `${projectName(objective.project_id)} · ${objective.title}` : objective.title;
          const ended = objective.tasks.every((task) => ENDED.has(task.status));
          return (
            <Fragment key={objective.objective_id}>
              <div role="row" className={styles.objective}>
                <div role="cell" aria-colspan={6} className={styles.objectiveCell}>
                  <button
                    type="button"
                    className={styles.toggle}
                    aria-expanded={!folded}
                    aria-label={`${folded ? "Show" : "Hide"} the tasks of ${objective.title}`}
                    onClick={() => setFoldedObjectives((held) => flip(held, objective.objective_id))}
                  >
                    <span className={styles.chevron} data-open={!folded || undefined} aria-hidden="true" />
                  </button>
                  <span className={styles.objectiveTitle} title={objectiveLabel}>
                    {objectiveLabel}
                  </span>
                  <span className={styles.objectiveMeta}>
                    {`${done} of ${objective.tasks.length} done${ended && done < objective.tasks.length ? " · ended" : ""}`}
                  </span>
                </div>
              </div>
              {folded
                ? null
                : objective.tasks.map((task) =>
                    taskRows(objective, task, objective.tasks.length > 1 ? links.get(task.task_id)! : null),
                  )}
            </Fragment>
          );
        })}
      </div>
      {empty ? (
          <p className={styles.empty} data-loading={objectives === null || undefined}>
            {empty}
          </p>
        ) : null}
    </div>
  );
}
