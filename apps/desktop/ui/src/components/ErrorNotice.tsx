import type { FailureDto } from "../api/types";
import { Button } from "./Button";
import styles from "./ErrorNotice.module.css";

export interface NoticeError extends FailureDto {
  remediation?: string | null;
  causes?: string[];
  correlation_id?: string;
}

/** Shows an error from the Core in full; a state conflict is a neutral warning, not a failure. */
export function ErrorNotice({ error, onDismiss }: { error: NoticeError; onDismiss?: () => void }) {
  const warning = error.code === "agent.state_conflict";
  const causes = error.causes ?? [];
  return (
    <div
      role={warning ? "status" : "alert"}
      className={`${styles.notice} ${warning ? styles.warning : styles.error}`}
    >
      <div className={styles.head}>
        <p className={styles.message}>{error.message}</p>
        {onDismiss ? (
          <Button size="sm" onClick={onDismiss}>
            Dismiss
          </Button>
        ) : null}
      </div>
      {error.remediation ? <p className={styles.remediation}>{error.remediation}</p> : null}
      <p className={styles.meta}>
        <span className={styles.code}>{error.code}</span>
        {error.correlation_id ? <span>correlation {error.correlation_id}</span> : null}
      </p>
      {causes.length > 0 ? (
        <details className={styles.causes}>
          <summary>Causes ({causes.length})</summary>
          <ul>
            {causes.map((cause, index) => (
              <li key={index}>{cause}</li>
            ))}
          </ul>
        </details>
      ) : null}
    </div>
  );
}
