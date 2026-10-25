import type { DecisionDto, OutputTailDto, TaskDto, VerificationDto } from "../api/types";
import { lastAttempt } from "../taskView";
import styles from "./TaskEvidence.module.css";

const STATUS_TEXT: Record<VerificationDto["status"], string> = {
  PENDING: "waiting to run",
  RUNNING: "running",
  PASSED: "passed",
  FAILED: "failed",
  TIMED_OUT: "timed out",
  NOT_RUN: "did not run",
  CANCELLED: "cancelled",
  ABORTED: "aborted with its agent",
  INTERRUPTED: "interrupted by a restart",
  NOT_CONFIGURED: "not configured for this project",
};

function formatTime(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

function seconds(millis: number): string {
  return `${(millis / 1000).toFixed(1)} s`;
}

/** "npm test exited with 1 (expected 0)": what the check did, in a line. */
function resultLine(verification: VerificationDto): string {
  const { spec, exit_code: code } = verification;
  const command = spec ? spec.command.join(" ") : null;
  if (verification.status === "FAILED" || verification.status === "PASSED") {
    const expected = spec ? ` (expected ${spec.expected_exit_code})` : "";
    return `${command ?? "check"} exit ${code ?? "?"}${expected}`;
  }
  return command ? `${command} ${STATUS_TEXT[verification.status]}` : STATUS_TEXT[verification.status];
}

function Tail({ title, tail }: { title: string; tail: OutputTailDto | null }) {
  if (!tail || tail.total_bytes === 0) return null;
  return (
    <>
      <dt className={styles.key}>{title}</dt>
      <dd className={styles.value}>
        <pre className={styles.text}>{tail.text}</pre>
        {tail.truncated ? <span className={styles.note}>{`last part of ${tail.total_bytes} bytes, redacted`}</span> : null}
      </dd>
    </>
  );
}

function decisionLine(decision: DecisionDto): string {
  const parts = [
    decision.decision,
    `${decision.approver.origin} · ${decision.approver.caller}`,
    formatTime(decision.decided_at),
  ];
  if (decision.note) parts.push(decision.note);
  return parts.join(" · ");
}

/**
 * What a person needs to decide a `BLOCKED` Task, and what they decided: the verification of its last attempt
 * (command, exit code, the redacted tails of its output, the result the agent reported) and the decisions
 * recorded about it. The line says what the check did; the disclosure has the rest.
 */
export function TaskEvidence({ task }: { task: TaskDto }) {
  const verification = lastAttempt(task)?.verification ?? null;
  const { decisions } = task;
  const summary = [
    verification ? `Verification · ${resultLine(verification)}` : null,
    decisions.length > 0 ? `${decisions.length} decision${decisions.length === 1 ? "" : "s"}` : null,
  ].filter((part): part is string => part !== null);
  const candidate = verification?.candidate_result ?? null;

  return (
    <details className={styles.details}>
      <summary className={styles.summary}>{summary.join(" · ")}</summary>
      <dl className={styles.body}>
        {verification?.spec ? (
          <>
            <dt className={styles.key}>Command</dt>
            <dd className={`${styles.value} ${styles.mono}`}>
              {`${verification.spec.command.join(" ")} (expected exit ${verification.spec.expected_exit_code}, timeout ${verification.spec.timeout_secs} s)`}
            </dd>
          </>
        ) : null}
        {verification ? (
          <>
            <dt className={styles.key}>Result</dt>
            <dd className={styles.value}>
              {[STATUS_TEXT[verification.status], verification.duration_ms !== null ? seconds(verification.duration_ms) : null]
                .filter(Boolean)
                .join(" · ")}
            </dd>
          </>
        ) : null}
        <Tail title="stderr" tail={verification?.stderr ?? null} />
        <Tail title="stdout" tail={verification?.stdout ?? null} />
        {candidate ? (
          <>
            <dt className={styles.key}>Agent said</dt>
            <dd className={styles.value}>
              {candidate.text ? <pre className={styles.text}>{candidate.text}</pre> : "Nothing: it ended without a final message."}
              {candidate.truncated ? <span className={styles.note}>cut by the Core</span> : null}
            </dd>
          </>
        ) : null}
        {decisions.length > 0 ? (
          <>
            <dt className={styles.key}>Decisions</dt>
            <dd className={styles.value}>
              <ul className={styles.list}>
                {decisions.map((decision, index) => (
                  <li key={index}>{decisionLine(decision)}</li>
                ))}
              </ul>
            </dd>
          </>
        ) : null}
      </dl>
    </details>
  );
}
