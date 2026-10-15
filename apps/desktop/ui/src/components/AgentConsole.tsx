import { agentActions } from "../agentActions";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { isProducingOutput, useAgentOutput } from "../state/useAgentOutput";
import { shortId } from "./AgentCard";
import { AgentControls, BUSY_REASON } from "./AgentControls";
import { Composer } from "./Composer";
import { ErrorNotice } from "./ErrorNotice";
import { OutputLog } from "./OutputLog";
import { StateIndicator } from "./StateIndicator";
import styles from "./AgentConsole.module.css";

/** What the console says in place of the output and the instruction field of a terminal-mode Agent. */
export const TERMINAL_MODE_NOTE = "This agent runs in terminal mode: use the terminal in its card.";

/** Why a `BUSY` Agent takes no instruction: it hosts a Task, and only cancelling the Task frees it (ADR 0011). */
export const TASK_RUNNING_NOTE = "This agent is running a task. Cancel the task to send instructions.";

/** Unsent instructions by Agent id, kept by the right panel so a tab switch does not lose them. */
export type Drafts = Record<string, string>;

interface AgentConsoleProps {
  drafts: Drafts;
  setDrafts: (update: (held: Drafts) => Drafts) => void;
}

/** The console of the selected Agent: the "Console" tab of the right panel. */
export function AgentConsole({ drafts, setDrafts }: AgentConsoleProps) {
  const { state, sendInstruction, dismissCommandError } = useAgents();
  const agent = state.agents.find((candidate) => candidate.agent_id === state.selectedId) ?? null;
  // A terminal-mode Agent has no structured output to read: its terminal is in its card.
  useAgentOutput(agent?.interaction === "terminal" ? null : agent);

  if (!agent) {
    return <p className={styles.placeholder}>Select an agent.</p>;
  }

  const id = agent.agent_id;
  const terminalMode = agent.interaction === "terminal";
  const canSend = agentActions(agent.state).canSend && !terminalMode;
  const busy = (state.pending[id] ?? []).length > 0;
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
  const sendTitle = terminalMode
    ? TERMINAL_MODE_NOTE
    : agent.state === "BUSY"
      ? TASK_RUNNING_NOTE
      : !canSend
        ? "Start the agent to send instructions"
        : busy
          ? BUSY_REASON
          : draft.trim() === ""
            ? "Type an instruction first"
            : undefined;

  return (
    <div className={styles.console}>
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
          {runtimeLabel(agent.runtime_id, state.runtimes)} · {project?.name ?? "—"}
        </span>
        <AgentControls agent={agent} primaryStart />
      </div>
      {commandError || persistedFailure ? (
        <div className={styles.notices}>
          {commandError ? <ErrorNotice error={commandError} onDismiss={() => dismissCommandError(id)} /> : null}
          {persistedFailure ? <ErrorNotice error={persistedFailure} /> : null}
        </div>
      ) : null}
      {terminalMode ? (
        <p className={styles.terminalNote}>{TERMINAL_MODE_NOTE}</p>
      ) : (
        <OutputLog
          key={id}
          lines={output?.lines ?? []}
          dropped={output?.dropped ?? 0}
          emptyText={isProducingOutput(agent.state) ? "No output yet." : "Start the agent to see its output."}
        />
      )}
      <Composer
        context={`${agent.display_name} (${shortId(id)})`}
        label={`Instruction for ${agent.display_name}`}
        placeholder={
          terminalMode
            ? "Not available in terminal mode"
            : canSend
              ? `Send an instruction to ${agent.display_name}`
              : agent.state === "BUSY"
                ? TASK_RUNNING_NOTE
                : "Start the agent to send instructions"
        }
        value={draft}
        onChange={(value) => setDrafts((held) => ({ ...held, [id]: value }))}
        onSubmit={() => void submit()}
        inputDisabled={!canSend}
        inputTitle={terminalMode ? TERMINAL_MODE_NOTE : undefined}
        sendDisabled={!canSubmit}
        sendTitle={sendTitle}
      />
    </div>
  );
}
