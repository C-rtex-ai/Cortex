import type { FailureDto } from "../api/types";
import { plainError } from "../plainError";
import { useRunFix } from "../state/ErrorFixes";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import styles from "./ErrorNotice.module.css";

export interface NoticeError extends FailureDto {
  category?: "user" | "integration" | "internal";
  remediation?: string | null;
  causes?: string[];
  correlation_id?: string;
}

/**
 * Shows an error from the Core in plain English: what happened, what to do next, and a button when one click fixes it.
 * The Core's own wording, the code, the reference and the causes are for a report (QA-006): they stay behind
 * "Show details", which the person opens on purpose. A state conflict is a neutral warning, not a failure.
 */
export function ErrorNotice({ error, onDismiss }: { error: NoticeError; onDismiss?: () => void }) {
  const plain = plainError(error);
  const runFix = useRunFix();
  const causes = error.causes ?? [];
  const fix = plain.fix;
  return (
    <div
      role={plain.warning ? "status" : "alert"}
      className={`${styles.notice} ${plain.warning ? styles.warning : styles.error}`}
    >
      <div className={styles.head}>
        <p className={styles.message}>{plain.title}</p>
        {onDismiss ? (
          <Button size="sm" onClick={onDismiss}>
            Dismiss
          </Button>
        ) : null}
      </div>
      <p className={styles.remediation}>{plain.next}</p>
      {fix && runFix ? (
        <div className={styles.actions}>
          <Button size="sm" onClick={() => runFix(fix.id)}>
            {fix.label}
          </Button>
        </div>
      ) : null}
      <Details>
        <Fact label="Code">{error.code}</Fact>
        <Fact label="Message">{error.message}</Fact>
        {error.remediation ? <Fact label="Suggested">{error.remediation}</Fact> : null}
        {error.correlation_id ? <Fact label="Reference">{error.correlation_id}</Fact> : null}
        {causes.map((cause, index) => (
          <Fact key={index} label="Cause">
            {cause}
          </Fact>
        ))}
      </Details>
    </div>
  );
}
