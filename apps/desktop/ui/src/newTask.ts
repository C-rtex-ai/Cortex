import type { AgentDto, RuntimeDto, RuntimeSetupDto, SettingsDto } from "./api/types";

/** The capability of a runtime whose turns can run on a model a Task names (S13.1). */
export const MODEL_SWITCHING = "model_switching";

/** The Agents of a project that may take a Task: its Workers (an Orchestrator never runs one). */
export function taskAgents(projectId: string, agents: AgentDto[]): AgentDto[] {
  return agents.filter((agent) => agent.project_id === projectId && agent.role === "worker");
}

/**
 * The models a Task may name, or `null` when the choice does not apply: the Core uses a Task's model only on a
 * runtime that switches models, so it is offered only when every Agent that could take the Task (the chosen one,
 * or every Worker of the project in automatic mode) runs on such a runtime. The names are the ones the Core accepts.
 * A terminal-mode Agent never switches: its Task is typed into the CLI (ADR 0032), and the Router would refuse it one.
 */
export function taskModels(candidates: AgentDto[], runtimes: RuntimeDto[], settings: SettingsDto | null): string[] | null {
  if (settings === null || settings.models.length === 0 || candidates.length === 0) return null;
  const switching = candidates.every(
    (agent) =>
      agent.interaction === "structured" &&
      runtimes.some((runtime) => runtime.runtime_id === agent.runtime_id && runtime.capabilities.includes(MODEL_SWITCHING)),
  );
  return switching ? settings.models : null;
}

/** What an unset model means, said explicitly: the Automatic Decisions choose, or the Default Model runs. */
export function defaultModelLabel(settings: SettingsDto): string {
  return settings.automatic_decisions
    ? `Automatic Decisions choose (${settings.router.name ?? "router"}, else ${settings.default_model})`
    : `Default model (${settings.default_model})`;
}

/** Something that would keep the Task waiting once created, with the one action that fixes it here. */
export interface ReadinessNote {
  text: string;
  action: { kind: "start" | "resume"; agent: AgentDto } | { kind: "open-runtimes" } | { kind: "connect-project" } | null;
}

const RUNS = new Set(["READY", "BUSY", "STARTING"]);
const STARTABLE = new Set(["CREATED", "STOPPED", "FAILED", "CRASHED"]);

function runtimeName(runtimeId: string, runtimes: RuntimeDto[]): string {
  return runtimes.find((runtime) => runtime.runtime_id === runtimeId)?.display_name ?? runtimeId;
}

/** Why the runtime of an Agent could not run it now, from the health the Core saw and the CLI check; `null` when fine. */
function runtimeProblem(agent: AgentDto, runtimes: RuntimeDto[], setup: RuntimeSetupDto | null): string | null {
  const name = runtimeName(agent.runtime_id, runtimes);
  const item = setup?.runtimes.find((candidate) => candidate.runtime_id === agent.runtime_id);
  if (item?.status === "not_installed") return `${name} is not installed.`;
  if (item?.status === "sign_in_required") return `${name} needs you to sign in.`;
  if (item?.status === "unavailable") return `${name} does not answer.`;
  if (runtimes.find((runtime) => runtime.runtime_id === agent.runtime_id)?.health === "unavailable") {
    return `${name} does not answer.`;
  }
  return null;
}

/**
 * What would keep a new Task from running at once, checked before it is created: the Core accepts it anyway and
 * queues it (Agents are never started on their own), so these are warnings with the fix, never a refusal. `agentId`
 * is the chosen Agent, or `""` for automatic mode.
 */
export function taskReadiness(
  agentId: string,
  candidates: AgentDto[],
  runtimes: RuntimeDto[],
  setup: RuntimeSetupDto | null,
): ReadinessNote[] {
  if (candidates.length === 0) {
    return [{ text: "No agent of this project can take tasks yet: it will wait until you add and start one.", action: null }];
  }
  const chosen = agentId === "" ? null : candidates.find((agent) => agent.agent_id === agentId);
  if (agentId !== "" && !chosen) return [{ text: "The chosen agent is no longer in this project.", action: null }];
  const pool = chosen ? [chosen] : candidates;
  const notes: ReadinessNote[] = [];
  const problems = pool.map((agent) => runtimeProblem(agent, runtimes, setup));
  if (problems.every((problem) => problem !== null)) {
    notes.push({ text: `${problems[0]} The task waits until it does.`, action: { kind: "open-runtimes" } });
  }
  if (chosen) {
    const name = chosen.display_name;
    if (chosen.state === "PAUSED") {
      notes.push({ text: `${name} is paused: the task waits until you resume it.`, action: { kind: "resume", agent: chosen } });
    } else if (chosen.state === "BUSY") {
      notes.push({ text: `${name} is busy: the task starts when its current work ends.`, action: null });
    } else if (STARTABLE.has(chosen.state)) {
      notes.push({ text: `${name} is not running: the task waits until you start it.`, action: { kind: "start", agent: chosen } });
    } else if (chosen.state === "STOPPING") {
      notes.push({ text: `${name} is stopping: the task waits until you start it again.`, action: null });
    }
  } else if (!candidates.some((agent) => RUNS.has(agent.state))) {
    const startable = candidates.find((agent) => STARTABLE.has(agent.state));
    notes.push({
      text: "No agent of this project is running: the task waits until one starts.",
      action: startable ? { kind: "start", agent: startable } : null,
    });
  }
  return notes;
}
