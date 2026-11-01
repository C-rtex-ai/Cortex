import { BUSY_REASON, agentActions } from "../agentActions";
import type { AgentDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { Button } from "./Button";

// Shared with the context menu, which gives the same reason for the same wait.
export { BUSY_REASON };

interface AgentControlsProps {
  agent: AgentDto;
  size?: "md" | "sm";
  /** Draws Start as the primary action (the console); the card keeps all three quiet. */
  primaryStart?: boolean;
}

/**
 * Start, Stop and Restart of one Agent. Each is enabled only by the state the
 * Core reported, and disabled while a command of that Agent is in flight; Stop
 * alone stays available then, because it is how a start that hangs is cancelled
 * (ADR 0003).
 */
export function AgentControls({ agent, size = "md", primaryStart = false }: AgentControlsProps) {
  const { state, startAgent, stopAgent, restartAgent } = useAgents();
  const id = agent.agent_id;
  const { canStart, canStop, canRestart } = agentActions(agent.state);
  const pending = state.pending[id] ?? [];
  const busy = pending.length > 0;
  const stopping = pending.includes("stop");

  return (
    <>
      <Button
        variant={primaryStart ? "primary" : "secondary"}
        size={size}
        disabled={busy || !canStart}
        title={busy ? BUSY_REASON : canStart ? undefined : `Cannot start an agent that is ${agent.state}`}
        onClick={() => void startAgent(id)}
      >
        Start
      </Button>
      <Button
        size={size}
        disabled={stopping || !canStop}
        title={stopping ? BUSY_REASON : canStop ? undefined : `Cannot stop an agent that is ${agent.state}`}
        onClick={() => void stopAgent(id)}
      >
        Stop
      </Button>
      <Button
        size={size}
        disabled={busy || !canRestart}
        title={busy ? BUSY_REASON : canRestart ? undefined : `Cannot restart an agent that is ${agent.state}`}
        onClick={() => void restartAgent(id)}
      >
        Restart
      </Button>
    </>
  );
}
