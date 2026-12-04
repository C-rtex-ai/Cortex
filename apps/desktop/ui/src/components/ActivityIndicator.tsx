import type { AgentDto } from "../api/types";
import { activityOf } from "../chatPresentation";
import { useAgents } from "../state/AgentsProvider";
import { AgentAvatar } from "./Avatar";
import styles from "./ActivityIndicator.module.css";

/**
 * Who among `agents` is taking a turn now, live (WIT-58): picture, name, animated dots and what it does (typing,
 * thinking, running tools, waiting for an answer). Nothing when no one is.
 */
export function ActivityIndicator({ agents }: { agents: AgentDto[] }) {
  const { state } = useAgents();
  const active = agents
    .map((agent) => ({ agent, activity: activityOf(agent, state.work[agent.agent_id] ?? agent.work) }))
    .filter((entry): entry is { agent: AgentDto; activity: NonNullable<typeof entry.activity> } => entry.activity !== null);
  if (active.length === 0) return null;
  return (
    <ul className={styles.activity} aria-label="Activity" aria-live="polite">
      {active.map(({ agent, activity }) => (
        <li
          key={agent.agent_id}
          className={styles.entry}
          data-activity={activity.kind}
          aria-label={`${agent.display_name} is ${activity.label}`}
        >
          <AgentAvatar agent={agent} size={18} />
          <span className={styles.name}>{agent.display_name}</span>
          <span className={styles.dots} aria-hidden="true">
            <span />
            <span />
            <span />
          </span>
          <span className={styles.label}>{activity.label}</span>
        </li>
      ))}
    </ul>
  );
}
