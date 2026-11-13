import { Fragment, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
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
import { changesFolder, FolderCheck, TaskApproval, taskProgress, waitingApprovals } from "./TaskFollowUp";
import { TaskStatus } from "./TaskStatus";
import styles from "./TaskTable.module.css";

const COLUMNS = ["Objective", "Task", "Status", "Attempts", "Detail"];

/** "2 · FAILED · alpha": how many attempts there were, and how the last one went on which Agent. */
function attemptsLabel(task: TaskDto, agents: AgentDto[], loaded: boolean): string {
  const last = lastAttempt(task);
  if (!last) return "0";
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
  const { approvals, decide: decideApproval } = useSettings();
  const [actionError, setActionError] = useState<ErrorDto | null>(null);

  /** Allows or denies a request a task waits on; a refusal (it expired, it was decided) shows above the table. */
  const answer = async (approvalId: string, allow: boolean) => {
    setActionError(null);
    try {
      await decideApproval(approvalId, allow);
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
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

  const rows = (objectives ?? []).flatMap((objective: ObjectiveDto) => {
    const links = taskLinks(objective);
    return objective.tasks.map((task) => ({
      objective,
      task,
      // A Task alone in its Objective has no graph to show.
      graph: objective.tasks.length > 1 ? links.get(task.task_id)! : null,
    }));
  });

  let empty: string | null = null;
  if (objectives === null) empty = error ? null : "Loading tasks…";
  else if (rows.length === 0) empty = "No tasks yet. Create one with New task.";

  return (
    <div className={styles.area}>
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
          {COLUMNS.map((name) => (
            <span key={name} role="columnheader">
              {name}
            </span>
          ))}
          <span role="columnheader" aria-label="Actions" />
        </div>
        {rows.map(({ objective, task, graph }) => {
          const detail = taskDetail(task);
          const attempts = attemptsLabel(task, state.agents, state.loaded);
          const progress = taskProgress(task, state.agents, state.work);
          const waiting = waitingApprovals(task, approvals);
          return (
            <Fragment key={task.task_id}>
              <div role="row" className={`${styles.row} ${styles.data}`}>
                <span role="cell" className={styles.name} title={objective.title}>
                  {objective.title}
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
              {detail?.raw !== undefined ? (
                <div role="row" className={styles.routing}>
                  <div role="cell" aria-colspan={6}>
                    <Details>
                      <Fact label="Code">{detail.code}</Fact>
                      <Fact label="Message">{detail.raw}</Fact>
                    </Details>
                  </div>
                </div>
              ) : null}
              {graph ? (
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
              {hasEvidence(task) ? (
                <div role="row" className={styles.detailRow}>
                  <div role="cell" aria-colspan={6}>
                    <TaskEvidence task={task} agents={state.agents} />
                  </div>
                </div>
              ) : null}
              {changesFolder(task) ? (
                <div role="row" className={styles.routing}>
                  <div role="cell" aria-colspan={6}>
                    <FolderCheck projectId={objective.project_id} />
                  </div>
                </div>
              ) : null}
              {detail?.kind === "waiting" && task.waiting && task.waiting.excluded.length > 0 ? (
                <div role="row" className={styles.routing}>
                  <div role="cell" aria-colspan={6}>
                    <WaitingExclusions excluded={task.waiting.excluded} agents={state.agents} />
                  </div>
                </div>
              ) : null}
              {routedAttempts(task).map(({ attempt, routing }) => (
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
        })}
      </div>
      {empty ? <p className={styles.empty}>{empty}</p> : null}
    </div>
  );
}
