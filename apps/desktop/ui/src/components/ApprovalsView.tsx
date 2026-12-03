import { useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { ApprovalDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { plainApprovalReason } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useSettings } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import { agentName, approvableTasks, excerpt, lastAttempt, taskDetail } from "../taskView";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import { TaskEvidence } from "./TaskEvidence";
import styles from "./ApprovalsView.module.css";

const DECIDED_BY: Record<string, string> = {
  automatic: "allowed by Automatic Decisions",
  user: "by you",
  timeout: "nobody decided in time",
  turn_ended: "its turn ended first",
  withdrawn: "the agent stopped waiting",
  role: "decided by its role",
  yolo: "allowed by YOLO",
};

function Row({ approval, children }: { approval: ApprovalDto; children?: ReactNode }) {
  const { state } = useAgents();
  return (
    <li className={styles.row} aria-label={`${approval.tool} ${approval.summary}`}>
      <div className={styles.info}>
        <span className={styles.tool}>
          {approval.tool}{" "}
          <span className={`${styles.risk} ${styles[approval.risk]}`}>{approval.risk} risk</span>
        </span>
        <span className={styles.summary} title={approval.summary}>
          {approval.summary || "—"}
        </span>
        <span className={styles.meta}>
          {agentName(approval.agent_id, state.agents, state.loaded)} · {plainApprovalReason(approval.reason)}
        </span>
        <Details>
          <Fact label="Agent ID">{approval.agent_id}</Fact>
          <Fact label="Rule">{approval.reason}</Fact>
        </Details>
      </div>
      {children}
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
      <div className={styles.info}>
        <span className={styles.tool}>{task.title}</span>
        <span className={styles.summary} title={detail?.text}>
          {detail ? excerpt(detail.text) : "—"}
        </span>
        <span className={styles.meta}>
          {last ? `${objective.title} · ${agentName(last.agent_id, state.agents, state.loaded)}` : objective.title}
        </span>
        {detail?.raw !== undefined ? (
          <Details>
            <Fact label="Code">{detail.code}</Fact>
            <Fact label="Message">{detail.raw}</Fact>
          </Details>
        ) : null}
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
      <section className={styles.section} aria-label="Waiting for you">
        <h2 className={styles.title}>Waiting for you</h2>
        {approvals === null ? (
          <p className={styles.empty} data-loading>Loading…</p>
        ) : pending.length === 0 ? (
          <p className={styles.empty}>No agent is waiting for a permission.</p>
        ) : (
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
        )}
      </section>
      <section className={styles.section} aria-label="Task verification">
        <h2 className={styles.title}>Task verification</h2>
        {objectives === null ? (
          <p className={styles.empty} data-loading>Loading…</p>
        ) : verifications.length === 0 ? (
          <p className={styles.empty}>No task is waiting for a verification decision.</p>
        ) : (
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
        )}
      </section>
      <section className={styles.section} aria-label="Decided">
        <h2 className={styles.title}>Decided</h2>
        {decided.length === 0 ? (
          <p className={styles.empty}>Nothing decided yet.</p>
        ) : (
          <ul className={styles.list}>
            {decided.map((approval) => (
              <Row key={approval.approval_id} approval={approval}>
                <span className={styles.outcome}>
                  {approval.state}
                  {approval.decided_by ? ` · ${DECIDED_BY[approval.decided_by] ?? approval.decided_by}` : ""}
                </span>
              </Row>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
