import { useState } from "react";

import { NOT_AVAILABLE } from "../notAvailable";
import { useAgents } from "../state/AgentsProvider";
import { shortId } from "./AgentCard";
import { Composer } from "./Composer";
import styles from "./OrchestratorPanel.module.css";

/** Header status of the Orchestrator tab. The Core has no Orchestrator until S8, so it is never "ready". */
export function OrchestratorStatus() {
  return (
    <span className={styles.status}>
      <span className={styles.dot} aria-hidden="true" />
      unavailable
    </span>
  );
}

/**
 * The Orchestrator tab, with the structure of the design: the message list, the
 * context line, the instruction field and Send. Without an Orchestrator in the
 * Core nothing is sent and nothing is ever answered: the list stays empty.
 */
export function OrchestratorPanel() {
  const { state } = useAgents();
  const agent = state.agents.find((candidate) => candidate.agent_id === state.selectedId);
  const [draft, setDraft] = useState("");

  return (
    <div className={styles.orchestrator}>
      <div className={styles.list} role="log" aria-label="Orchestrator messages" aria-live="off">
        <p className={styles.empty}>The orchestrator is not available yet.</p>
      </div>
      <Composer
        context={agent ? `${agent.display_name} (${shortId(agent.agent_id)})` : "workspace"}
        label="Instruction for the orchestrator"
        placeholder="Instruct the orchestrator"
        value={draft}
        onChange={setDraft}
        // Enter reaches this like the Send button does; with no Orchestrator there is nowhere to send to.
        onSubmit={() => undefined}
        inputDisabled
        inputTitle={NOT_AVAILABLE}
        sendDisabled
        sendTitle={NOT_AVAILABLE}
      />
    </div>
  );
}
