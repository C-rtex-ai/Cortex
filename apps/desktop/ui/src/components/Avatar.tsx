import type { AgentDto } from "../api/types";
import { RUNTIME_LOGOS } from "../runtimeLogos";
import styles from "./Avatar.module.css";

/** Most logos a group's picture shows; past that, three and a `…`. */
const GROUP_SLOTS = 4;

/** An Agent's picture: the logo of the CLI it runs on, or its initial when Cortex has no logo for it. */
export function AgentAvatar({ agent, size = 28 }: { agent: Pick<AgentDto, "display_name" | "runtime_id">; size?: number }) {
  return (
    <span className={styles.avatar} style={{ width: size, height: size }} aria-hidden="true">
      <Face agent={agent} />
    </span>
  );
}

function Face({ agent }: { agent: Pick<AgentDto, "display_name" | "runtime_id"> }) {
  const logo = RUNTIME_LOGOS[agent.runtime_id];
  return logo ? (
    <img src={logo.src} alt="" className={`${styles.logo} ${logo.mark ? styles.mark : ""}`} />
  ) : (
    <span className={styles.initial}>{agent.display_name.trim().charAt(0).toUpperCase() || "?"}</span>
  );
}

/**
 * A group's picture: the logos of its Agents in a 2×2 grid. Up to four, each one; more than four, three and `…` in
 * the fourth place.
 */
export function GroupAvatar({ agents, size = 36 }: { agents: Pick<AgentDto, "agent_id" | "display_name" | "runtime_id">[]; size?: number }) {
  const shown = agents.length > GROUP_SLOTS ? agents.slice(0, GROUP_SLOTS - 1) : agents;
  return (
    <span
      className={`${styles.avatar} ${styles.group}`}
      style={{ width: size, height: size }}
      data-count={Math.min(agents.length, GROUP_SLOTS)}
      aria-hidden="true"
    >
      {shown.map((agent) => (
        <span key={agent.agent_id} className={styles.cell}>
          <Face agent={agent} />
        </span>
      ))}
      {agents.length > GROUP_SLOTS ? <span className={`${styles.cell} ${styles.more}`}>…</span> : null}
    </span>
  );
}
