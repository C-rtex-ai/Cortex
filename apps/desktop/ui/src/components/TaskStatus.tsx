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

const ICON_CLASS: Record<TaskStatusValue | ObjectiveStatus, string> = {
  CREATED: styles.iconBacklog,
  READY: styles.iconBacklog,
  RUNNING: styles.iconProgress,
  PAUSED: styles.iconBacklog,
  BLOCKED: styles.iconReview,
  COMPLETED: styles.iconDone,
  FAILED: styles.iconFailed,
  CANCELLED: styles.iconCancelled,
};

/** The status as a small ring, the way an issue tracker draws it: dashed, half, ringed, ticked or crossed. */
export function TaskStatusIcon({ status, size = 14 }: { status: TaskStatusValue | ObjectiveStatus; size?: number }) {
  const r = size / 2 - 1.25;
  const c = size / 2;
  return (
    <svg className={`${styles.icon} ${ICON_CLASS[status]}`} width={size} height={size} viewBox={`0 0 ${size} ${size}`} role="img" aria-label={status}>
      <circle cx={c} cy={c} r={r} fill="none" stroke="currentColor" strokeWidth="1.5" strokeDasharray={status === "CREATED" || status === "READY" ? "2 2" : undefined} />
      {status === "RUNNING" ? <path d={`M ${c} ${c - r + 2.2} A ${r - 2.2} ${r - 2.2} 0 0 1 ${c} ${c + r - 2.2} Z`} fill="currentColor" /> : null}
      {status === "BLOCKED" || status === "PAUSED" ? <circle cx={c} cy={c} r={r - 3} fill="currentColor" /> : null}
      {status === "COMPLETED" ? <path d={`M ${c - 2.6} ${c + 0.2} L ${c - 0.6} ${c + 2.1} L ${c + 2.8} ${c - 2}`} fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" /> : null}
      {status === "FAILED" || status === "CANCELLED" ? <path d={`M ${c - 2.2} ${c - 2.2} L ${c + 2.2} ${c + 2.2} M ${c + 2.2} ${c - 2.2} L ${c - 2.2} ${c + 2.2}`} stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /> : null}
    </svg>
  );
}
