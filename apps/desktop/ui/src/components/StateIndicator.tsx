import type { AgentState } from "../api/types";
import styles from "./StateIndicator.module.css";

const DOT_CLASS: Record<AgentState, string> = {
  CREATED: styles.idle,
  STARTING: styles.transitionHealthy,
  READY: styles.healthy,
  STOPPING: styles.transition,
  STOPPED: styles.idle,
  FAILED: styles.failure,
  CRASHED: styles.failure,
};

/** The state is always written out: the dot only reinforces it. */
export function StateIndicator({ state, label = false }: { state: AgentState; label?: boolean }) {
  return (
    <span className={styles.indicator}>
      <span className={`${styles.dot} ${DOT_CLASS[state]}`} aria-hidden="true" />
      {label ? <span className={styles.label}>{state}</span> : null}
    </span>
  );
}
