import { useState, type KeyboardEvent } from "react";

import { agentActions } from "../agentActions";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { isProducingOutput, useAgentOutput } from "../state/useAgentOutput";
import { shortId } from "./AgentCard";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { OutputLog } from "./OutputLog";
import { StateIndicator } from "./StateIndicator";
import styles from "./AgentConsole.module.css";

const BUSY_REASON = "Waiting for the Core to finish the current command";

export function AgentConsole() {
  const { state, startAgent, stopAgent, sendInstruction, dismissCommandError } = useAgents();
  const agent = state.agents.find((candidate) => candidate.agent_id === state.selectedId) ?? null;
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  useAgentOutput(agent);

  if (!agent) {
    return (
      <aside className={styles.console} aria-label="Agent console">
        <div className={styles.head}>
          <h2 className={styles.name}>Console</h2>
        </div>
        <p className={styles.placeholder}>Select an agent.</p>
      </aside>
    );
  }

  const id = agent.agent_id;
  const { canStart, canStop, canSend } = agentActions(agent.state);
  const pending = state.pending[id] ?? [];
  const busy = pending.length > 0;
  const stopping = pending.includes("stop");
  const project = state.projects.find((candidate) => candidate.project_id === agent.project_id);
  const output = state.output[id];
  const draft = drafts[id] ?? "";
  const canSubmit = canSend && !busy && draft.trim() !== "";
  const commandError = state.commandError[id];
  const persistedFailure =
    (agent.state === "FAILED" || agent.state === "CRASHED") &&
    agent.last_failure &&
    agent.last_failure.code !== commandError?.code
      ? agent.last_failure
      : null;

  const submit = async () => {
    if (!canSubmit) return;
    const sent = draft;
    if (await sendInstruction(id, sent)) {
      // Keep whatever was typed while the Core was answering.
      setDrafts((held) => (held[id] === sent ? { ...held, [id]: "" } : held));
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void submit();
    }
  };

  const startTitle = busy ? BUSY_REASON : canStart ? undefined : `Cannot start an agent that is ${agent.state}`;
  const stopTitle = stopping ? BUSY_REASON : canStop ? undefined : `Cannot stop an agent that is ${agent.state}`;
  const sendTitle = !canSend
    ? "Start the agent to send instructions"
    : busy
      ? BUSY_REASON
      : draft.trim() === ""
        ? "Type an instruction first"
        : undefined;

  return (
    <aside className={styles.console} aria-label="Agent console">
      <div className={styles.head}>
        <h2 className={styles.name} title={agent.display_name}>
          {agent.display_name}
        </h2>
        <span className={styles.state}>
          <StateIndicator state={agent.state} label />
        </span>
      </div>
      <div className={styles.actions}>
        <span className={styles.meta}>
          {runtimeLabel(agent.runtime_id)} · {project?.name ?? "—"}
        </span>
        <Button variant="primary" disabled={busy || !canStart} title={startTitle} onClick={() => void startAgent(id)}>
          Start
        </Button>
        <Button disabled={stopping || !canStop} title={stopTitle} onClick={() => void stopAgent(id)}>
          Stop
        </Button>
      </div>
      {commandError || persistedFailure ? (
        <div className={styles.notices}>
          {commandError ? <ErrorNotice error={commandError} onDismiss={() => dismissCommandError(id)} /> : null}
          {persistedFailure ? <ErrorNotice error={persistedFailure} /> : null}
        </div>
      ) : null}
      <OutputLog
        key={id}
        lines={output?.lines ?? []}
        dropped={output?.dropped ?? 0}
        emptyText={isProducingOutput(agent.state) ? "No output yet." : "Start the agent to see its output."}
      />
      <div className={styles.composer}>
        <div className={styles.context}>
          context: {agent.display_name} ({shortId(id)})
        </div>
        <textarea
          className={styles.input}
          rows={3}
          aria-label={`Instruction for ${agent.display_name}`}
          placeholder={canSend ? `Send an instruction to ${agent.display_name}` : "Start the agent to send instructions"}
          disabled={!canSend}
          value={draft}
          onChange={(event) => setDrafts((held) => ({ ...held, [id]: event.target.value }))}
          onKeyDown={onKeyDown}
        />
        <div className={styles.send}>
          <span className={styles.hint}>Enter to send</span>
          <Button variant="primary" disabled={!canSubmit} title={sendTitle} onClick={() => void submit()}>
            Send
          </Button>
        </div>
      </div>
    </aside>
  );
}
