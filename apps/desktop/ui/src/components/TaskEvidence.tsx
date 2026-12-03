import type {
  AgentDto,
  AttemptDto,
  DecisionDto,
  EvidenceDto,
  OutputTailDto,
  ReassignmentDto,
  TaskDto,
  VerificationDto,
} from "../api/types";
import { lastAttempt, routedAgentLabel } from "../taskView";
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

/** Why a Task is complete: the check that passed, or the person who approved it. */
function evidenceLine(evidence: EvidenceDto): string {
  return evidence.kind === "verification"
    ? `verification passed (exit ${evidence.exit_code})`
    : `approved by ${evidence.approver.caller} (${evidence.approver.origin}) · ${formatTime(evidence.decided_at)}`;
}

/** What the attempt that handed over published: its artifacts, what was refused, or why there was nothing. */
function handoffLines(attempt: AttemptDto): string[] {
  const handoff = attempt.handoff;
  if (!handoff) return [];
  const { outcome } = handoff;
  if (outcome.status !== "completed") {
    return [`attempt ${attempt.attempt_number} handed over nothing: ${outcome.status}${outcome.cause ? ` (${outcome.cause.code})` : ""}`];
  }
  return [
    `attempt ${attempt.attempt_number}: ${outcome.summary || "no message"}`,
    ...(outcome.artifacts ?? []).map((artifact) => `${artifact.path} · ${artifact.bytes} bytes`),
    ...(outcome.refused ?? []).map((refused) => `${refused.path} not handed over: ${refused.reason}`),
  ];
}

function reassignmentLine(move: ReassignmentDto, agents: AgentDto[]): string {
  const side = (id: string | null) => (id === null ? "any eligible agent" : routedAgentLabel(id, agents));
  const parts = [
    `${side(move.from)} → ${side(move.to)}`,
    `${move.decided_by.origin} · ${move.decided_by.caller}`,
    formatTime(move.decided_at),
  ];
  if (move.reason) parts.push(move.reason);
  return parts.join(" · ");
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
export function TaskEvidence({ task, agents }: { task: TaskDto; agents: AgentDto[] }) {
  const verification = lastAttempt(task)?.verification ?? null;
  const { decisions, reassignments } = task;
  const evidence = task.result?.evidence ?? null;
  const handed = task.attempts.flatMap(handoffLines);
  const workspace = [...task.attempts].reverse().find((attempt) => attempt.workspace !== null)?.workspace ?? null;
  const candidate = verification?.candidate_result ?? null;
  const summary = [
    evidence ? `Evidence · ${evidenceLine(evidence)}` : null,
    verification ? `Verification · ${resultLine(verification)}` : null,
    handed.length > 0 ? "Handed over" : null,
    decisions.length > 0 ? `${decisions.length} decision${decisions.length === 1 ? "" : "s"}` : null,
    reassignments.length > 0 ? `${reassignments.length} move${reassignments.length === 1 ? "" : "s"}` : null,
  ].filter((part): part is string => part !== null);
  // Nothing recorded yet: an empty disclosure would only be a stray arrow.
  if (summary.length === 0 && !workspace) return null;

  return (
    // Open while a person must decide: what the agent said and what the check did come before Approve.
    <details className={styles.details} open={task.status === "BLOCKED"}>
      <summary className={styles.summary}>{summary.join(" · ")}</summary>
      <dl className={styles.body}>
        {evidence ? (
          <>
            <dt className={styles.key}>Evidence</dt>
            <dd className={styles.value}>{evidenceLine(evidence)}</dd>
          </>
        ) : null}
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
        {handed.length > 0 ? (
          <>
            <dt className={styles.key}>Handoff</dt>
            <dd className={styles.value}>
              <ul className={styles.list}>
                {handed.map((line, index) => (
                  <li key={index}>{line}</li>
                ))}
              </ul>
            </dd>
          </>
        ) : null}
        {workspace ? (
          <>
            <dt className={styles.key}>Worktree</dt>
            <dd className={`${styles.value} ${styles.mono}`}>
              {[workspace.branch, workspace.path].filter(Boolean).join(" · ")}
            </dd>
          </>
        ) : null}
        {reassignments.length > 0 ? (
          <>
            <dt className={styles.key}>Moves</dt>
            <dd className={styles.value}>
              <ul className={styles.list}>
                {reassignments.map((move, index) => (
                  <li key={index}>{reassignmentLine(move, agents)}</li>
                ))}
              </ul>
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
