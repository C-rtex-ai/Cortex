import { Fragment, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useTasks } from "../state/TasksProvider";
import {
  agentName,
  excerpt,
  hasEvidence,
  isApprovable,
  isOpenTask,
  lastAttempt,
  routedAttempts,
  taskDetail,
} from "../taskView";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { RoutingDecision, WaitingExclusions } from "./RoutingDecision";
import { TaskEvidence } from "./TaskEvidence";
import { TaskStatus } from "./TaskStatus";
import styles from "./TaskTable.module.css";

const COLUMNS = ["Objective", "Task", "Status", "Attempts", "Detail"];

/** "2 · FAILED · alpha": how many attempts there were, and how the last one went on which Agent. */
function attemptsLabel(task: TaskDto, agents: AgentDto[], loaded: boolean): string {
  const last = lastAttempt(task);
  if (!last) return "0";
  return `${task.attempts.length} · ${last.outcome ?? "RUNNING"} · ${agentName(last.agent_id, agents, loaded)}`;
}

/** The Tasks screen body: every Task of every Objective, oldest first, with its attempts and what it reported. */
export function TaskTable() {
  const { objectives, error, cancelling, cancelTask, approveTask, retryTask } = useTasks();
  const { state } = useAgents();
  const [actionError, setActionError] = useState<ErrorDto | null>(null);

  /** Runs a decision about `task`, as of the attempt shown; a refusal shows above the table. */
  const decide = async (action: (taskId: string, executionId?: string) => Promise<void>, task: TaskDto) => {
    setActionError(null);
    try {
      await action(task.task_id, lastAttempt(task)?.execution_id);
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
  };

  const rows = (objectives ?? []).flatMap((objective: ObjectiveDto) =>
    objective.tasks.map((task) => ({ objective, task })),
  );

  let empty: string | null = null;
  if (objectives === null) empty = error ? null : "Loading tasks…";
  else if (rows.length === 0) empty = "No tasks yet. Send an instruction to the orchestrator.";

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
        {rows.map(({ objective, task }) => {
          const detail = taskDetail(task);
          const attempts = attemptsLabel(task, state.agents, state.loaded);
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
                  title={detail ? (detail.code ? `${detail.text} (${detail.code})` : detail.text) : undefined}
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
              {hasEvidence(task) ? (
                <div role="row" className={styles.detailRow}>
                  <div role="cell" aria-colspan={6}>
                    <TaskEvidence task={task} />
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
