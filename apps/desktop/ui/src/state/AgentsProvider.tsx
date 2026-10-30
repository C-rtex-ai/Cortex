import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  type ReactNode,
} from "react";

import type { CortexClient, TerminalClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type {
  AgentDto,
  CortexEventDto,
  CreateAgentRequest,
  CreateProjectRequest,
  ProjectDto,
  UpdateAgentRequest,
} from "../api/types";
import { SELECTED_AGENT_KEY, recall, remember } from "../windowMemory";
import { WORK_EVENTS, workFromEvent } from "./agentWork";
import { agentsReducer, initialAgentsState, type AgentsState, type CommandKind } from "./agentsReducer";

interface AgentsApi {
  state: AgentsState;
  selectAgent(agentId: string | null): void;
  startAgent(agentId: string): Promise<void>;
  stopAgent(agentId: string): Promise<void>;
  restartAgent(agentId: string): Promise<void>;
  /** Drops the Agent's card once the Core has removed it; a refusal stays on the card as its command error. */
  removeAgent(agentId: string): Promise<void>;
  /** The model names a runtime offers in the New agent dialog. Rejects with an `ErrorDto`. */
  listRuntimeModels(runtimeId: string): Promise<string[]>;
  /** Resolves `true` once the Core accepted the instruction; `typed` types it into the Agent's terminal and submits it. */
  sendInstruction(agentId: string, input: string, typed?: boolean): Promise<boolean>;
  /** Reject with an `ErrorDto`. */
  createProject(request: CreateProjectRequest): Promise<ProjectDto>;
  createAgent(request: CreateAgentRequest): Promise<AgentDto>;
  /** Rejects with an `ErrorDto`, e.g. `agent.state_conflict` while the Agent has a live session. */
  updateAgent(agentId: string, request: UpdateAgentRequest): Promise<AgentDto>;
  dismissCommandError(agentId: string): void;
  dismissSyncError(): void;
  /** Reads the output after the Agent's cursor and accumulates it. */
  readOutput(agentId: string): Promise<void>;
  /** The terminal commands for the Agent cards; their sessions are not part of the Agents state. */
  terminal: TerminalClient;
  reload(): void;
}

const AgentsContext = createContext<AgentsApi | null>(null);

const PASTE_START = "\x1b[200~";
const PASTE_END = "\x1b[201~";

/** Types an instruction into the live terminal of a terminal-mode Agent and presses Enter; a multi-line one goes in as a bracketed paste, so its newlines do not submit it. */
async function typeInTerminal(client: CortexClient, agentId: string, input: string): Promise<void> {
  const info = await client.agentTerminal(agentId);
  if (!info) throw { code: "terminal.no_session", message: "The agent has no terminal session to type into." };
  const text = input.includes("\n") ? `${PASTE_START}${input}${PASTE_END}` : input;
  await client.writeTerminal(agentId, info.session_id, `${text}\r`);
}

export function useAgents(): AgentsApi {
  const api = useContext(AgentsContext);
  if (!api) throw new Error("useAgents must be used inside <AgentsProvider>");
  return api;
}

export function AgentsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [state, dispatch] = useReducer(agentsReducer, initialAgentsState);
  const stateRef = useRef(state);
  const inFlight = useRef(new Map<string, Set<CommandKind>>());
  const reads = useRef(new Map<string, { again: boolean }>());

  useLayoutEffect(() => {
    stateRef.current = state;
  });

  /** An Agent that vanished meanwhile is not a sync failure. */
  const reportSyncFailure = useCallback((reason: unknown) => {
    const error = toErrorDto(reason);
    if (error.code !== "agent.not_found") dispatch({ type: "syncFailed", error });
  }, []);

  /** Pulls the Core's current snapshot of one Agent. */
  const refreshAgent = useCallback(
    async (agentId: string) => {
      try {
        dispatch({ type: "agentUpserted", agent: await client.getAgent(agentId) });
      } catch (reason) {
        reportSyncFailure(reason);
      }
    },
    [client, reportSyncFailure],
  );

  const load = useCallback(async () => {
    dispatch({ type: "loadStarted" });
    try {
      const [projects, runtimes, agents] = await Promise.all([
        client.listProjects(),
        client.listRuntimes(),
        client.listAgents(),
      ]);
      dispatch({ type: "loaded", projects, runtimes, agents });
      // A reload of the page keeps the Agent that was selected, if it is still there (QA-012).
      const remembered = recall(SELECTED_AGENT_KEY);
      if (remembered && agents.some((agent) => agent.agent_id === remembered)) {
        dispatch({ type: "selected", agentId: remembered });
      }
    } catch (reason) {
      dispatch({ type: "loadFailed", error: toErrorDto(reason) });
    }
  }, [client]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (state.loaded) remember(SELECTED_AGENT_KEY, state.selectedId);
  }, [state.loaded, state.selectedId]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const handle = (event: CortexEventDto) => {
      const agentId = event.payload.agent_id;
      if (typeof agentId !== "string") return;
      if (event.event_type === "agent.removed") {
        dispatch({ type: "agentRemoved", agentId });
      } else if (
        event.event_type === "agent.created" ||
        event.event_type === "agent.state_changed" ||
        // The terminal asks the user something first, or no longer does (QA-001).
        event.event_type === "agent.terminal_prompt"
      ) {
        void refreshAgent(agentId);
      } else if (WORK_EVENTS.has(event.event_type)) {
        // The event carries the whole work snapshot, so it is applied as is; only a malformed one reads the Agent.
        const reported = workFromEvent(event);
        if (reported) dispatch({ type: "workChanged", ...reported });
        else void refreshAgent(agentId);
      }
    };
    client.onEvent(handle).then(
      (cancel) => {
        // Under StrictMode the cleanup can run before the subscription resolves.
        if (disposed) cancel();
        else unlisten = cancel;
      },
      (reason) => {
        if (!disposed) reportSyncFailure(reason);
      },
    );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, refreshAgent, reportSyncFailure]);

  /**
   * Runs one command for an Agent; the Core's answer is the only source of state.
   * A command waits for the one in flight, except `stop`, which also runs while a
   * `start` is in flight: it is how a start that hangs is cancelled (ADR 0003).
   */
  const runCommand = useCallback(
    async <T,>(
      agentId: string,
      kind: CommandKind,
      command: () => Promise<T>,
      snapshot: (result: T) => AgentDto | undefined,
    ) => {
      const running = inFlight.current.get(agentId) ?? new Set<CommandKind>();
      if (kind === "stop" ? running.has(kind) : running.size > 0) return false;
      running.add(kind);
      inFlight.current.set(agentId, running);
      dispatch({ type: "commandStarted", agentId, command: kind });
      try {
        const result = await command();
        dispatch({ type: "commandFinished", agentId, command: kind, agent: snapshot(result) });
        return true;
      } catch (reason) {
        dispatch({ type: "commandFinished", agentId, command: kind, error: toErrorDto(reason) });
        // A refused command may still have moved the Agent (e.g. to FAILED).
        await refreshAgent(agentId);
        return false;
      } finally {
        running.delete(kind);
        if (running.size === 0) inFlight.current.delete(agentId);
      }
    },
    [refreshAgent],
  );

  const actions = useMemo<Omit<AgentsApi, "state">>(
    () => ({
      selectAgent: (agentId) => dispatch({ type: "selected", agentId }),
      startAgent: async (agentId) => {
        await runCommand(agentId, "start", () => client.startAgent(agentId), (agent) => agent);
      },
      stopAgent: async (agentId) => {
        await runCommand(agentId, "stop", () => client.stopAgent(agentId), (agent) => agent);
      },
      restartAgent: async (agentId) => {
        await runCommand(agentId, "restart", () => client.restartAgent(agentId), (agent) => agent);
      },
      removeAgent: async (agentId) => {
        // The `agent.removed` event normally drops the card first; this also covers an event that never arrives.
        const removed = await runCommand(agentId, "remove", () => client.removeAgent(agentId), () => undefined);
        if (removed) dispatch({ type: "agentRemoved", agentId });
      },
      listRuntimeModels: async (runtimeId) => {
        try {
          return await client.listRuntimeModels(runtimeId);
        } catch (reason) {
          throw toErrorDto(reason);
        }
      },
      sendInstruction: (agentId, input, typed = false) =>
        runCommand(
          agentId,
          "send",
          () => (typed ? typeInTerminal(client, agentId, input) : client.sendToAgent(agentId, input)),
          () => undefined,
        ),
      createProject: async (request) => {
        try {
          const project = await client.createProject(request);
          dispatch({ type: "projectAdded", project });
          return project;
        } catch (reason) {
          throw toErrorDto(reason);
        }
      },
      createAgent: async (request) => {
        try {
          const agent = await client.createAgent(request);
          dispatch({ type: "agentUpserted", agent });
          dispatch({ type: "selected", agentId: agent.agent_id });
          return agent;
        } catch (reason) {
          throw toErrorDto(reason);
        }
      },
      updateAgent: async (agentId, request) => {
        try {
          const agent = await client.updateAgentConfig(agentId, request);
          dispatch({ type: "agentUpserted", agent });
          return agent;
        } catch (reason) {
          throw toErrorDto(reason);
        }
      },
      dismissCommandError: (agentId) => dispatch({ type: "commandErrorDismissed", agentId }),
      dismissSyncError: () => dispatch({ type: "syncErrorDismissed" }),
      readOutput: async (agentId) => {
        // Reads of one Agent never overlap: a request made meanwhile coalesces into one more read.
        const running = reads.current.get(agentId);
        if (running) {
          running.again = true;
          return;
        }
        const read = { again: false };
        reads.current.set(agentId, read);
        try {
          do {
            read.again = false;
            const cursor = stateRef.current.output[agentId]?.cursor ?? null;
            dispatch({ type: "outputRead", agentId, slice: await client.agentOutput(agentId, cursor) });
          } while (read.again);
        } catch (reason) {
          reportSyncFailure(reason);
        } finally {
          reads.current.delete(agentId);
        }
      },
      terminal: client,
      reload: () => void load(),
    }),
    [client, runCommand, load, reportSyncFailure],
  );
  // `actions` keeps its identity across state changes so effects can depend on it.
  const api = useMemo<AgentsApi>(() => ({ state, ...actions }), [state, actions]);

  return <AgentsContext.Provider value={api}>{children}</AgentsContext.Provider>;
}
