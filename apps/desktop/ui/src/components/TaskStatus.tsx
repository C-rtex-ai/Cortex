import type { ObjectiveStatus, TaskStatus as TaskStatusValue } from "../api/types";
import styles from "./TaskStatus.module.css";

const DOT_CLASS: Record<TaskStatusValue | ObjectiveStatus, string> = {
  CREATED: styles.pending,
  READY: styles.waiting,
  RUNNING: styles.running,
  // An Objective a person paused: nothing of it starts until they resume it.
  PAUSED: styles.waiting,
  // Stopped until a person decides; the label says it.
  BLOCKED: styles.pending,
  COMPLETED: styles.healthy,
  FAILED: styles.failure,
  CANCELLED: styles.idle,
};

/** The status of a Task or Objective, always written out: the dot only reinforces it. */
export function TaskStatus({ status }: { status: TaskStatusValue | ObjectiveStatus }) {
  return (
    <span className={styles.status}>
      <span className={`${styles.dot} ${DOT_CLASS[status]}`} aria-hidden="true" />
      <span className={styles.label}>{status}</span>
    </span>
  );
}
