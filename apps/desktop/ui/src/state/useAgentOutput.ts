import { useEffect, useRef } from "react";

import type { AgentDto, AgentState } from "../api/types";
import { useAgents } from "./AgentsProvider";

const POLL_INTERVAL_MS = 500;

/** Whether an Agent in this state can still produce output. */
export function isProducingOutput(state: AgentState): boolean {
  return state === "STARTING" || state === "READY" || state === "BUSY" || state === "STOPPING";
}

interface AgentOutputOptions {
  /** Time between reads while the Agent can produce output. */
  intervalMs?: number;
  /**
   * Whether to read once even if the Agent cannot produce output (the console
   * shows what the Core still holds). Without it nothing is read until the Agent
   * is producing, and again once when it stops.
   */
  readWhenIdle?: boolean;
}

/**
 * Keeps an Agent's output current. The Core has no output push (ADR 0003), so
 * it is read by cursor: once on mount, every `intervalMs` while the Agent can
 * still produce output and the window is visible, and once more when it stops
 * producing it. The console uses it for the selected Agent (500 ms), the card's
 * mini-terminal for each live card (slower, and never for an idle Agent).
 */
export function useAgentOutput(
  agent: AgentDto | null,
  { intervalMs = POLL_INTERVAL_MS, readWhenIdle = true }: AgentOutputOptions = {},
): void {
  const { readOutput } = useAgents();
  const agentId = agent?.agent_id ?? null;
  const producing = agent !== null && isProducingOutput(agent.state);
  const wasProducing = useRef(false);

  useEffect(() => {
    if (agentId === null) return;
    // Runs on mount and whenever `producing` flips, so leaving it is the final read.
    const stoppedProducing = wasProducing.current && !producing;
    wasProducing.current = producing;
    if (readWhenIdle || producing || stoppedProducing) void readOutput(agentId);
    if (!producing) return;

    let timer: ReturnType<typeof setInterval> | undefined;
    const startPolling = () => {
      timer ??= setInterval(() => void readOutput(agentId), intervalMs);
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
  }, [agentId, producing, readOutput, intervalMs, readWhenIdle]);
}
