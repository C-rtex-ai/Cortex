import type { AgentDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { isProducingOutput, useAgentOutput } from "../state/useAgentOutput";
import styles from "./MiniTerminal.module.css";

/** The box shows this many lines at most and clips from the top if it is shorter. */
const VISIBLE_LINES = 9;
/** One live card reads about once per second; live cards are bounded by `max_active_processes`. */
const CARD_POLL_MS = 1000;

/**
 * The tail of an Agent's structured output on the card front. It is read-only:
 * input stays in the console. The prompt and its cursor mark a live Agent and
 * are drawn only while it is `STARTING`, `READY` or `BUSY`; the interactive
 * terminal is `TerminalView` (ADR 0006). Lines are rendered as text; `event` lines belong to the console feed and
 * are never shown here.
 */
export function MiniTerminal({ agent }: { agent: AgentDto }) {
  const { state } = useAgents();
  // A live Agent's card reads once even while it is idle, so it shows what came before; it polls only while
  // output may come. A card of a stopped Agent reads nothing.
  useAgentOutput(agent, { intervalMs: CARD_POLL_MS, readWhenIdle: isProducingOutput(agent.state) });
  const lines = (state.output[agent.agent_id]?.lines ?? [])
    .filter((line) => line.stream !== "event")
    .slice(-VISIBLE_LINES);
  const live = agent.state === "STARTING" || agent.state === "READY" || agent.state === "BUSY";

  return (
    <div className={styles.terminal} role="log" aria-live="off" aria-label={`${agent.display_name} output`}>
      {lines.map((line) => (
        <div key={line.seq} className={`${styles.line} ${line.stream === "stderr" ? styles.stderr : ""}`}>
          {line.stream === "stderr" ? <span className={styles.tag}>stderr</span> : null}
          <span className={styles.text}>{line.text}</span>
        </div>
      ))}
      {live ? (
        <div className={styles.prompt} aria-hidden="true">
          <span>$</span>
          <span className={styles.cursor} />
        </div>
      ) : null}
    </div>
  );
}
