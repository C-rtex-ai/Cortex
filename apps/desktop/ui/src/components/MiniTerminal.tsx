import type { AgentDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useAgentOutput } from "../state/useAgentOutput";
import styles from "./MiniTerminal.module.css";

/** The box shows this many lines at most and clips from the top if it is shorter. */
const VISIBLE_LINES = 9;
/** One live card reads about once per second; live cards are bounded by `max_active_processes`. */
const CARD_POLL_MS = 1000;

/**
 * The tail of an Agent's structured output on the card front. It is read-only:
 * the prompt and its cursor are decoration of the terminal the PTY session
 * (S5.1) will bring, and input stays in the console. Lines are rendered as text.
 */
export function MiniTerminal({ agent }: { agent: AgentDto }) {
  const { state } = useAgents();
  useAgentOutput(agent, { intervalMs: CARD_POLL_MS, readWhenIdle: false });
  const lines = (state.output[agent.agent_id]?.lines ?? []).slice(-VISIBLE_LINES);

  return (
    <div className={styles.terminal} role="log" aria-live="off" aria-label={`${agent.display_name} output`}>
      {lines.map((line) => (
        <div key={line.seq} className={`${styles.line} ${line.stream === "stderr" ? styles.stderr : ""}`}>
          {line.stream === "stderr" ? <span className={styles.tag}>stderr</span> : null}
          <span className={styles.text}>{line.text}</span>
        </div>
      ))}
      <div className={styles.prompt} aria-hidden="true">
        <span>$</span>
        <span className={styles.cursor} />
      </div>
    </div>
  );
}
