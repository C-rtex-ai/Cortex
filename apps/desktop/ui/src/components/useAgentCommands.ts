import { useCallback } from "react";

import type { AgentDto } from "../api/types";
import { useAgents, type CommandOutcome } from "../state/AgentsProvider";
import { useFeedback } from "../state/FeedbackProvider";

/** The commands of the Agent's menu that run in the Core (Edit opens a dialog and Remove asks first). */
export type AgentCommand = "pause" | "resume" | "stop" | "start" | "restart" | "remove";

const VERB: Record<AgentCommand, { doing: string | null; done: string; fail: string }> = {
  pause: { doing: null, done: "Paused", fail: "pause" },
  resume: { doing: null, done: "Resumed", fail: "resume" },
  // These end a process or wait for a runtime, which takes seconds: a note says it is under way.
  stop: { doing: "Stopping", done: "Stopped", fail: "stop" },
  start: { doing: "Starting", done: "Started", fail: "start" },
  restart: { doing: "Restarting", done: "Restarted", fail: "restart" },
  remove: { doing: null, done: "Removed", fail: "remove" },
};

/**
 * Runs a command of an Agent through the Agents state and tells the person how it went: a note while a slow one runs,
 * then its outcome, or the Core's own reason and remediation when it refuses. A command skipped because another of
 * the same Agent is still in flight says so instead of looking like nothing happened.
 */
export function useAgentCommands() {
  const agents = useAgents();
  const feedback = useFeedback();

  return useCallback(
    async (command: AgentCommand, agent: Pick<AgentDto, "agent_id" | "display_name">): Promise<CommandOutcome> => {
      const { doing, done, fail } = VERB[command];
      const name = agent.display_name;
      const note = doing ? feedback.show({ tone: "progress", text: `${doing} ${name}…` }) : null;
      const outcome = await agents[`${command}Agent`](agent.agent_id);
      const result = outcome.ok
        ? { tone: "success" as const, text: `${done} ${name}` }
        : outcome.error
          ? {
              tone: "error" as const,
              text: `Could not ${fail} ${name}`,
              detail: [outcome.error.message, outcome.error.remediation].filter(Boolean).join(" "),
            }
          : { tone: "info" as const, text: `${name} is still busy with another command` };
      if (note === null) feedback.show(result);
      else feedback.update(note, result);
      return outcome;
    },
    [agents, feedback],
  );
}
