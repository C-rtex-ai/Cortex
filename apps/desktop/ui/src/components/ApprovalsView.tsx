import { Check, ShieldAlert, ShieldCheck, ShieldQuestion, X } from "lucide-react";
import { useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { ApprovalDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { plainApprovalReason } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useSettings } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import { agentName, approvableTasks, excerpt, lastAttempt, taskDetail } from "../taskView";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { TaskEvidence } from "./TaskEvidence";
import styles from "./ApprovalsView.module.css";

const DECIDED_BY: Record<string, string> = {
  // Safe requests are allowed by rule (WIT-61), whatever the model toggle says.
  automatic: "automatically",
  user: "by you",
  timeout: "nobody decided in time",
  turn_ended: "its turn ended first",
  withdrawn: "the agent stopped waiting",
  role: "decided by its role",
  yolo: "allowed by YOLO",
};

const RISK_ICON = { high: ShieldAlert, uncertain: ShieldQuestion, low: ShieldCheck };

/** A permission an agent asked for: what it would run, who asks and why it asks. */
function Row({ approval, children }: { approval: ApprovalDto; children?: ReactNode }) {
  const { state } = useAgents();
  const Icon = RISK_ICON[approval.risk];
  return (
    <li className={styles.row} aria-label={`${approval.tool} ${approval.summary}`}>
      <span className={`${styles.badge} ${styles[approval.risk]}`} title={`${approval.risk} risk`}>
        <Icon size={16} strokeWidth={1.8} aria-hidden="true" />
      </span>
      <div className={styles.info}>
        <span className={styles.tool}>
          {approval.tool}
          <span className={`${styles.risk} ${styles[approval.risk]}`}>{approval.risk} risk</span>
        </span>
        <code className={styles.summary} title={approval.summary}>
          {approval.summary || "—"}
        </code>
        <span className={styles.meta}>
          {agentName(approval.agent_id, state.agents, state.loaded)} · {plainApprovalReason(approval.reason)}
        </span>
      </div>
      {children}
    </li>
  );
}

/** A permission already decided: one line, allowed or denied, and by whom. */
function DecidedRow({ approval }: { approval: ApprovalDto }) {
  const allowed = approval.state === "allowed";
  return (
    <li className={styles.decided} aria-label={`${approval.tool} ${approval.summary}`}>
      <span className={styles.mark} data-allowed={allowed || undefined}>
        {allowed ? <Check size={13} aria-hidden="true" /> : <X size={13} aria-hidden="true" />}
      </span>
      <span className={styles.decidedText} title={approval.summary}>
        <strong>{approval.tool}</strong> {approval.summary}
      </span>
      <span className={styles.outcome}>
        {approval.state}
        {approval.decided_by ? ` · ${DECIDED_BY[approval.decided_by] ?? approval.decided_by}` : ""}
      </span>
    </li>
  );
}

/**
 * A Task whose verification holds it (ADR 0020), with what the check found beside the three decisions the Tasks row
 * offers: nothing happens until a person picks one, and each goes through the Core like the row's button.
 */
function VerificationRow({
  objective,
  task,
  busy,
  onDecide,
}: {
  objective: ObjectiveDto;
  task: TaskDto;
  busy: boolean;
  onDecide: (action: (taskId: string, executionId?: string) => Promise<void>, task: TaskDto) => Promise<void>;
}) {
  const { state } = useAgents();
  const { approveTask, retryTask, cancelTask } = useTasks();
  const detail = taskDetail(task);
  const last = lastAttempt(task);
  return (
    <li className={styles.row} aria-label={`Task ${task.title}`}>
      <span className={`${styles.badge} ${styles.uncertain}`}>
        <ShieldQuestion size={16} strokeWidth={1.8} aria-hidden="true" />
      </span>
      <div className={styles.info}>
        <span className={styles.tool}>{task.title}</span>
        <span className={styles.detail} title={detail?.text}>
          {detail ? excerpt(detail.text) : "—"}
        </span>
        <span className={styles.meta}>
          {last ? `${objective.title} · ${agentName(last.agent_id, state.agents, state.loaded)}` : objective.title}
        </span>
      </div>
      <div className={styles.actions}>
        <Button
          size="sm"
          variant="primary"
          aria-label={`Approve task ${task.title}`}
          disabled={busy}
          onClick={() => void onDecide(approveTask, task)}
        >
          Approve
        </Button>
        <Button
          size="sm"
          aria-label={`Retry task ${task.title}`}
          disabled={busy}
          onClick={() => void onDecide(retryTask, task)}
        >
          Retry
        </Button>
        <Button
          size="sm"
          aria-label={`Cancel task ${task.title}`}
          disabled={busy}
          onClick={() => void onDecide(cancelTask, task)}
        >
          Cancel
        </Button>
      </div>
      <div className={styles.evidence}>
        <TaskEvidence task={task} agents={state.agents} />
      </div>
    </li>
  );
}

/**
 * What waits for the user. The tool permission requests of the running turns (S13.1, ADR 0030) come first, with Allow
 * and Deny, then the Tasks whose verification a person decides (ADR 0020, ADR 0044), then the latest permissions
 * decided and who decided them. A permission request that waits too long, or whose turn ends, is denied by the Core;
 * a Task waits as long as it takes.
 */
export function ApprovalsView() {
  const { approvals, error, decide } = useSettings();
  const { objectives, cancelling } = useTasks();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [deciding, setDeciding] = useState<string | null>(null);

  /** A decision about a Task, as of the attempt shown; a refusal shows above the lists. */
  const decideTask = async (action: (taskId: string, executionId?: string) => Promise<void>, task: TaskDto) => {
    setFailure(null);
    try {
      await action(task.task_id, lastAttempt(task)?.execution_id);
    } catch (reason) {
      setFailure(toErrorDto(reason));
    }
  };

  const answer = async (approvalId: string, allow: boolean) => {
    setDeciding(approvalId);
    setFailure(null);
    try {
      await decide(approvalId, allow);
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setDeciding(null);
    }
  };

  const pending = (approvals ?? []).filter((approval) => approval.state === "pending");
  const decided = (approvals ?? []).filter((approval) => approval.state !== "pending");
  const verifications = approvableTasks(objectives);
  return (
    <div className={styles.area}>
      {failure ? (
        <div className={styles.notice}>
          <ErrorNotice error={failure} onDismiss={() => setFailure(null)} />
        </div>
      ) : null}
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
      {approvals === null || objectives === null ? (
        <p className={styles.loading} data-loading>
          Loading…
        </p>
      ) : pending.length === 0 && verifications.length === 0 ? (
        <div className={styles.clear}>
          <span className={styles.clearIcon}>
            <ShieldCheck size={22} strokeWidth={1.6} aria-hidden="true" />
          </span>
          <p className={styles.clearTitle}>All clear</p>
          <p className={styles.clearText}>Nothing waits for you. Requests show up here.</p>
        </div>
      ) : null}
      {pending.length > 0 ? (
        <section className={styles.section} aria-label="Waiting for you">
          <h2 className={styles.title}>Waiting for you</h2>
          <ul className={styles.list}>
            {pending.map((approval) => (
              <Row key={approval.approval_id} approval={approval}>
                <div className={styles.actions}>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={deciding !== null}
                    onClick={() => void answer(approval.approval_id, true)}
                  >
                    Allow
                  </Button>
                  <Button
                    size="sm"
                    disabled={deciding !== null}
                    onClick={() => void answer(approval.approval_id, false)}
                  >
                    Deny
                  </Button>
                </div>
              </Row>
            ))}
          </ul>
        </section>
      ) : null}
      {verifications.length > 0 ? (
        <section className={styles.section} aria-label="Task verification">
          <h2 className={styles.title}>Task checks that failed</h2>
          <ul className={styles.list}>
            {verifications.map(({ objective, task }) => (
              <VerificationRow
                key={task.task_id}
                objective={objective}
                task={task}
                busy={cancelling.has(task.task_id)}
                onDecide={decideTask}
              />
            ))}
          </ul>
        </section>
      ) : null}
      {decided.length > 0 ? (
        <section className={styles.section} aria-label="Decided">
          <h2 className={styles.title}>Recently decided</h2>
          <ul className={styles.decidedList}>
            {decided.slice(0, 12).map((approval) => (
              <DecidedRow key={approval.approval_id} approval={approval} />
            ))}
          </ul>
        </section>
      ) : null}
    </div>
  );
}
