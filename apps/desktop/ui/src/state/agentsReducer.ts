import type { AgentDto, AgentWorkDto, ErrorDto, OutputLineDto, OutputSliceDto, ProjectDto, RuntimeDto } from "../api/types";

/** Lines kept per Agent in the console; older ones are counted as dropped. */
export const OUTPUT_LINE_LIMIT = 2000;

export type CommandKind = "start" | "stop" | "restart" | "pause" | "resume" | "send" | "remove";

export interface AgentOutput {
  lines: OutputLineDto[];
  /** Greatest `seq` received; `null` until a line arrives. */
  cursor: number | null;
  /** Earlier lines lost, either by the Core buffer or by the line limit. */
  dropped: number;
}

export interface AgentsState {
  loaded: boolean;
  loadError: ErrorDto | null;
  /** The live-update path (events, snapshot refresh) failed. */
  syncError: ErrorDto | null;
  projects: ProjectDto[];
  /** The runtimes the Core registered, for their names and model hints. */
  runtimes: RuntimeDto[];
  /** Latest Core snapshot per Agent, in creation order. */
  agents: AgentDto[];
  selectedId: string | null;
  /** Commands in flight per Agent. */
  pending: Record<string, CommandKind[]>;
  /** Error of the last command per Agent, until dismissed or superseded. */
  commandError: Record<string, ErrorDto>;
  output: Record<string, AgentOutput>;
  /**
   * The work each Agent reported, apart from the snapshots so that a refetched snapshot never overwrites a
   * newer revision. Read it from here, not from `agent.work`, which only holds the snapshot's own copy.
   */
  work: Record<string, AgentWorkDto>;
}

export type AgentsAction =
  | { type: "loadStarted" }
  | { type: "loaded"; projects: ProjectDto[]; runtimes: RuntimeDto[]; agents: AgentDto[] }
  | { type: "loadFailed"; error: ErrorDto }
  | { type: "syncFailed"; error: ErrorDto }
  | { type: "syncErrorDismissed" }
  | { type: "projectAdded"; project: ProjectDto }
  | { type: "projectRemoved"; projectId: string }
  | { type: "agentUpserted"; agent: AgentDto }
  | { type: "agentRemoved"; agentId: string }
  | { type: "selected"; agentId: string | null }
  | { type: "commandStarted"; agentId: string; command: CommandKind }
  | { type: "commandFinished"; agentId: string; command: CommandKind; agent?: AgentDto; error?: ErrorDto }
  | { type: "commandErrorDismissed"; agentId: string }
  | { type: "outputRead"; agentId: string; slice: OutputSliceDto }
  | { type: "workChanged"; agentId: string; work: AgentWorkDto };

export const initialAgentsState: AgentsState = {
  loaded: false,
  loadError: null,
  syncError: null,
  projects: [],
  runtimes: [],
  agents: [],
  selectedId: null,
  pending: {},
  commandError: {},
  output: {},
  work: {},
};

const RFC3339 = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d+))?(Z|[+-]\d{2}:\d{2})$/;

function parseTimestamp(value: string): { seconds: number; fraction: string } | null {
  const match = RFC3339.exec(value);
  if (!match) return null;
  const seconds = Date.parse(`${match[1]}${match[3]}`);
  if (Number.isNaN(seconds)) return null;
  return { seconds, fraction: (match[2] ?? "").padEnd(9, "0") };
}

/** Sub-millisecond aware: the Core stamps with nanosecond precision. */
function isOlder(candidate: string, current: string): boolean {
  const a = parseTimestamp(candidate);
  const b = parseTimestamp(current);
  if (!a || !b) return false;
  return a.seconds !== b.seconds ? a.seconds < b.seconds : a.fraction < b.fraction;
}

/** Replaces the Agent's snapshot unless the held one is newer. */
function upsertAgent(agents: AgentDto[], agent: AgentDto): AgentDto[] {
  const index = agents.findIndex((held) => held.agent_id === agent.agent_id);
  if (index < 0) return [...agents, agent];
  const held = agents[index];
  if (held && isOlder(agent.updated_at, held.updated_at)) return agents;
  return agents.map((candidate, i) => (i === index ? agent : candidate));
}

/** Keeps the greatest revision: a stale or repeated report is ignored, and the same record is returned. */
function acceptWork(
  held: Record<string, AgentWorkDto>,
  agentId: string,
  work: AgentWorkDto,
): Record<string, AgentWorkDto> {
  const current = held[agentId];
  if (current && work.revision <= current.revision) return held;
  return { ...held, [agentId]: work };
}

function acceptSnapshots(held: Record<string, AgentWorkDto>, agents: AgentDto[]): Record<string, AgentWorkDto> {
  return agents.reduce((work, agent) => acceptWork(work, agent.agent_id, agent.work), held);
}

function without<T>(record: Record<string, T>, key: string): Record<string, T> {
  const { [key]: _removed, ...rest } = record;
  return rest;
}

function finishCommand(
  pending: Record<string, CommandKind[]>,
  agentId: string,
  command: CommandKind,
): Record<string, CommandKind[]> {
  const left = (pending[agentId] ?? []).filter((kind) => kind !== command);
  return left.length > 0 ? { ...pending, [agentId]: left } : without(pending, agentId);
}

function appendOutput(held: AgentOutput | undefined, slice: OutputSliceDto): AgentOutput | null {
  const current = held ?? { lines: [], cursor: null, dropped: 0 };
  const fresh = slice.lines.filter((line) => current.cursor === null || line.seq > current.cursor);
  if (fresh.length === 0) return null;
  const all = [...current.lines, ...fresh];
  const trimmed = Math.max(0, all.length - OUTPUT_LINE_LIMIT);
  return {
    lines: trimmed > 0 ? all.slice(trimmed) : all,
    cursor: fresh.reduce((greatest, line) => Math.max(greatest, line.seq), current.cursor ?? -1),
    dropped: current.dropped + slice.dropped + trimmed,
  };
}

export function agentsReducer(state: AgentsState, action: AgentsAction): AgentsState {
  switch (action.type) {
    case "loadStarted":
      return { ...state, loadError: null };
    case "loaded":
      return {
        ...state,
        loaded: true,
        loadError: null,
        projects: action.projects,
        runtimes: action.runtimes,
        agents: action.agents.reduce(upsertAgent, state.agents),
        work: acceptSnapshots(state.work, action.agents),
      };
    case "loadFailed":
      return { ...state, loadError: action.error };
    case "syncFailed":
      return { ...state, syncError: action.error };
    case "syncErrorDismissed":
      return { ...state, syncError: null };
    case "projectAdded":
      return state.projects.some((project) => project.project_id === action.project.project_id)
        ? state
        : { ...state, projects: [...state.projects, action.project] };
    case "projectRemoved":
      return { ...state, projects: state.projects.filter((project) => project.project_id !== action.projectId) };
    case "agentUpserted": {
      const agents = upsertAgent(state.agents, action.agent);
      const work = acceptWork(state.work, action.agent.agent_id, action.agent.work);
      return agents === state.agents && work === state.work ? state : { ...state, agents, work };
    }
    case "agentRemoved":
      return {
        ...state,
        agents: state.agents.filter((agent) => agent.agent_id !== action.agentId),
        selectedId: state.selectedId === action.agentId ? null : state.selectedId,
        pending: without(state.pending, action.agentId),
        commandError: without(state.commandError, action.agentId),
        output: without(state.output, action.agentId),
        work: without(state.work, action.agentId),
      };
    case "selected":
      return { ...state, selectedId: action.agentId };
    case "commandStarted":
      return {
        ...state,
        pending: { ...state.pending, [action.agentId]: [...(state.pending[action.agentId] ?? []), action.command] },
        commandError: without(state.commandError, action.agentId),
      };
    case "commandFinished":
      return {
        ...state,
        agents: action.agent ? upsertAgent(state.agents, action.agent) : state.agents,
        work: action.agent ? acceptWork(state.work, action.agent.agent_id, action.agent.work) : state.work,
        pending: finishCommand(state.pending, action.agentId, action.command),
        commandError: action.error
          ? { ...state.commandError, [action.agentId]: action.error }
          : state.commandError,
      };
    case "commandErrorDismissed":
      return { ...state, commandError: without(state.commandError, action.agentId) };
    case "outputRead": {
      // A read that finishes after the Agent was removed must not resurrect its output.
      if (!state.agents.some((agent) => agent.agent_id === action.agentId)) return state;
      const next = appendOutput(state.output[action.agentId], action.slice);
      return next ? { ...state, output: { ...state.output, [action.agentId]: next } } : state;
    }
    case "workChanged": {
      const work = acceptWork(state.work, action.agentId, action.work);
      return work === state.work ? state : { ...state, work };
    }
  }
}
