import { useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { ApprovalDto, ErrorDto } from "../api/types";
import { plainApprovalReason } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useSettings } from "../state/SettingsProvider";
import { agentName } from "../taskView";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./ApprovalsView.module.css";

const DECIDED_BY: Record<string, string> = {
  automatic: "allowed by Automatic Decisions",
  user: "by you",
  timeout: "nobody decided in time",
  turn_ended: "its turn ended first",
  withdrawn: "the agent stopped waiting",
};

/** Who decided, in words. The collaboration command is allowed with Automatic Decisions on or off, so it says so. */
function decidedBy(approval: ApprovalDto): string {
  if (approval.decided_by === "automatic" && approval.reason.startsWith("approval.cortex_")) {
    return "allowed for collaboration";
  }
  return approval.decided_by ? (DECIDED_BY[approval.decided_by] ?? approval.decided_by) : "";
}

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
 * The tool permission requests of the running turns (S13.1, ADR 0030): the ones that wait for the user, with Allow and
 * Deny, then the latest decided ones and who decided them. A request that waits too long, or whose turn ends, is
 * denied by the Core.
 */
export function ApprovalsView() {
  const { approvals, error, decide } = useSettings();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [deciding, setDeciding] = useState<string | null>(null);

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
          <p className={styles.empty}>Loading…</p>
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
                  {approval.decided_by ? ` · ${decidedBy(approval)}` : ""}
                </span>
              </Row>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
