import { useEffect } from "react";

import type { AgentDto, AgentState } from "../api/types";
import { useAgents } from "./AgentsProvider";

const POLL_INTERVAL_MS = 500;

/** Whether an Agent in this state can still produce output. */
export function isProducingOutput(state: AgentState): boolean {
  return state === "STARTING" || state === "READY" || state === "STOPPING";
}

/**
 * Keeps the selected Agent's output current. The Core has no output push
 * (ADR 0003), so it is read by cursor: once on selection, every
 * `POLL_INTERVAL_MS` while the Agent can still produce output and the window
 * is visible, and once more when it stops producing it.
 */
export function useAgentOutput(agent: AgentDto | null): void {
  const { readOutput } = useAgents();
  const agentId = agent?.agent_id ?? null;
  const producing = agent !== null && isProducingOutput(agent.state);

  useEffect(() => {
    if (agentId === null) return;
    // Runs on selection and whenever `producing` flips, so leaving it is the final read.
    void readOutput(agentId);
    if (!producing) return;

    let timer: ReturnType<typeof setInterval> | undefined;
    const startPolling = () => {
      timer ??= setInterval(() => void readOutput(agentId), POLL_INTERVAL_MS);
    };
    const stopPolling = () => {
      clearInterval(timer);
      timer = undefined;
    };
    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") {
        void readOutput(agentId);
        startPolling();
      } else {
        stopPolling();
      }
    };

    if (document.visibilityState === "visible") startPolling();
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      stopPolling();
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [agentId, producing, readOutput]);
}
