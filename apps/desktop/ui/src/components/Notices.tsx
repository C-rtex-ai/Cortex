import { useSettings, type Notice } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import { Button } from "./Button";
import styles from "./Notices.module.css";

/**
 * The in-app notices (S13.1): a task completed or failed, a tool waits for approval. Only the ones the Notifications
 * preferences allow, inside the window, never as Windows notifications.
 */
export function Notices({ onReviewApprovals }: { onReviewApprovals: () => void }) {
  const { notices: held, dismiss, approvals } = useSettings();
  const { objectives } = useTasks();
  // A request decided since (by a person, a rule, YOLO or a timeout) no longer waits: its notice goes.
  const notices = held.filter(
    (notice) =>
      notice.kind !== "approval_required" ||
      !approvals?.some((approval) => approval.approval_id === notice.subject && approval.state !== "pending"),
  );
  if (notices.length === 0) return null;

  const titleOf = (taskId: string) =>
    objectives?.flatMap((objective) => objective.tasks).find((task) => task.task_id === taskId)?.title ?? taskId;
  const text = (notice: Notice) =>
    notice.kind === "approval_required"
      ? `${notice.detail ?? "A tool"} waits for your approval`
      : `Task ${titleOf(notice.subject)} ${notice.kind === "task_completed" ? "completed" : "failed"}`;

  return (
    <div className={styles.stack} role="log" aria-label="Notices">
      {notices.map((notice) => (
        <div
          key={notice.id}
          className={`${styles.notice} ${notice.kind === "task_failed" ? styles.failed : ""}`}
          role="status"
        >
          <span className={styles.text}>{text(notice)}</span>
          {notice.kind === "approval_required" ? (
            <Button
              size="sm"
              variant="primary"
              onClick={() => {
                dismiss(notice.id);
                onReviewApprovals();
              }}
            >
              Review
            </Button>
          ) : null}
          <Button size="sm" onClick={() => dismiss(notice.id)} aria-label="Dismiss notice">
            Dismiss
          </Button>
        </div>
      ))}
    </div>
  );
}
