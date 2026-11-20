import { useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto, ObjectiveDto } from "../api/types";
import { useTasks } from "../state/TasksProvider";
import { Button } from "./Button";
import styles from "./ConsoleTasks.module.css";
import { ErrorNotice } from "./ErrorNotice";
import { TaskStatus } from "./TaskStatus";

/** What a pause did and why, in a line: "Paused · running turns interrupted · lunch". */
function pauseLine(objective: ObjectiveDto): string {
  const { policy, reason } = objective.flow;
  return [
    "Paused",
    policy === "interrupt" ? "running turns interrupted" : "running attempts end by themselves",
    reason,
  ]
    .filter(Boolean)
    .join(" · ");
}

/**
 * An open Objective none of whose Tasks runs: what its Tasks wait for, so RUNNING is not read as work under way.
 * `null` while one of them runs.
 */
function idleLine(objective: ObjectiveDto): string | null {
  const count = (statuses: string[]) => objective.tasks.filter((task) => statuses.includes(task.status)).length;
  if (count(["RUNNING"]) > 0) return null;
  const waiting = count(["READY", "CREATED"]);
  const blocked = count(["BLOCKED"]);
  const parts = [
    waiting > 0 ? `${waiting} waiting to start` : null,
    blocked > 0 ? `${blocked} waiting for your decision` : null,
  ].filter(Boolean);
  return parts.length > 0 ? `No task is running: ${parts.join(", ")}.` : null;
}

/**
 * The Objectives of the current conversation that still run or wait for a resume, each with the decisions a person
 * can take: pause, resume, interrupt, cancel. What a Task did is in the feed of the Agent that ran it.
 */
export function ConsoleTasks({ onOpenTasks }: { onOpenTasks: () => void }) {
  const { conversation, error: readError, cancelling, cancelObjective, pauseObjective, resumeObjective } = useTasks();
  const [error, setError] = useState<ErrorDto | null>(null);

  /** Runs a decision about an Objective; a refusal shows under the list. */
  const decide = async (action: () => Promise<void>) => {
    setError(null);
    try {
      await action();
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  };

  const active = (conversation ?? []).filter(
    (objective) => objective.status === "RUNNING" || objective.status === "PAUSED",
  );
  const notice = error ?? (conversation === null ? readError : null);
  if (active.length === 0 && !notice) return null;

  return (
    <section className={styles.tasks} aria-label="Tasks">
      <div className={styles.bar}>
        <span className={styles.barTitle}>Tasks</span>
        <Button size="sm" onClick={onOpenTasks}>
          View all tasks
        </Button>
      </div>
      {active.map((objective) => {
        const busy = cancelling.has(objective.objective_id);
        const running = objective.status === "RUNNING";
        return (
          <div
            key={objective.objective_id}
            role="group"
            aria-label={`Objective ${objective.title}`}
            className={styles.objective}
          >
            <div className={styles.head}>
              <span className={styles.title} title={objective.title}>
                {objective.title}
              </span>
              <TaskStatus status={objective.status} />
            </div>
            {objective.flow.state === "PAUSED" ? (
              <p className={styles.note} title={`generation ${objective.flow.generation}`}>
                {pauseLine(objective)}
              </p>
            ) : running && idleLine(objective) ? (
              <p className={styles.note}>{idleLine(objective)}</p>
            ) : null}
            <div className={styles.actions}>
              {objective.status === "PAUSED" ? (
                <Button
                  size="sm"
                  aria-label={`Resume objective ${objective.title}`}
                  disabled={busy}
                  onClick={() => void decide(() => resumeObjective(objective.objective_id))}
                >
                  Resume
                </Button>
              ) : null}
              {running ? (
                <Button
                  size="sm"
                  aria-label={`Pause objective ${objective.title}`}
                  title="Nothing new starts; running attempts end by themselves"
                  disabled={busy}
                  onClick={() => void decide(() => pauseObjective(objective.objective_id))}
                >
                  Pause
                </Button>
              ) : null}
              {running || objective.flow.policy === "drain" ? (
                <Button
                  size="sm"
                  aria-label={`Pause objective ${objective.title} and interrupt its running turns`}
                  title="Nothing new starts and the running turns are interrupted"
                  disabled={busy}
                  onClick={() => void decide(() => pauseObjective(objective.objective_id, "interrupt"))}
                >
                  Interrupt
                </Button>
              ) : null}
              <Button
                size="sm"
                aria-label={`Cancel objective ${objective.title}`}
                disabled={busy}
                title={busy ? "Cancelling…" : undefined}
                onClick={() => void decide(() => cancelObjective(objective.objective_id))}
              >
                Cancel
              </Button>
            </div>
          </div>
        );
      })}
      {notice ? <ErrorNotice error={notice} onDismiss={error ? () => setError(null) : undefined} /> : null}
    </section>
  );
}
