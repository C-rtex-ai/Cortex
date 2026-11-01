import type { AgentState } from "../api/types";
import styles from "./StateIndicator.module.css";

const DOT_CLASS: Record<AgentState, string> = {
  CREATED: styles.idle,
  STARTING: styles.transitionHealthy,
  READY: styles.healthy,
  BUSY: styles.busy,
  PAUSED: styles.paused,
  STOPPING: styles.transition,
  STOPPED: styles.idle,
  FAILED: styles.failure,
  CRASHED: styles.failure,
};

/** The state is always written out (label, or the name and title of the dot alone): colour only reinforces it. */
export function StateIndicator({ state, label = false }: { state: AgentState; label?: boolean }) {
  return (
    <span
      className={styles.indicator}
      title={state}
      role={label ? undefined : "img"}
      aria-label={label ? undefined : state}
    >
      <span className={`${styles.dot} ${DOT_CLASS[state]}`} aria-hidden="true" />
      {label ? <span className={styles.label}>{state}</span> : null}
    </span>
  );
}
