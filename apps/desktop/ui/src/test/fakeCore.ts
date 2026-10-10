import type { CortexClient } from "../api/client";
import type {
  AgentDto,
  AgentState,
  CoreStatusDto,
  CortexEventDto,
  CreateAgentRequest,
  CreateProjectRequest,
  ErrorDto,
  OutputLineDto,
  OutputSliceDto,
  ProcessDto,
  ProjectDto,
  RuntimeDto,
  TerminalInfoDto,
  TerminalSliceDto,
} from "../api/types";

let clock = 0;
/** Strictly increasing RFC 3339 instants. */
export function tick(): string {
  clock += 1;
  return new Date(Date.UTC(2026, 9, 4, 12, 0, 0) + clock * 1000).toISOString();
}

export function errorDto(code: string, message: string, extra: Partial<ErrorDto> = {}): ErrorDto {
  return {
    code,
    category: "user",
    message,
    remediation: null,
    causes: [],
    correlation_id: "corr-test-1",
    ...extra,
  };
}

export function makeProject(overrides: Partial<ProjectDto> = {}): ProjectDto {
  return {
    project_id: "project-1",
    name: "cortex",
    root_path: "C:\work\cortex",
    created_at: tick(),
    ...overrides,
  };
}

let agentCounter = 0;
export function makeAgent(overrides: Partial<AgentDto> = {}): AgentDto {
  agentCounter += 1;
  const stamp = tick();
  return {
    agent_id: `0192a000-0000-7000-8000-${String(agentCounter).padStart(12, "0")}`,
    display_name: `agent-${agentCounter}`,
    project_id: "project-1",
    runtime_id: "claude-code",
    config: {},
    interaction: "structured",
    state: "CREATED",
    created_at: stamp,
    updated_at: stamp,
    last_failure: null,
    ...overrides,
  };
}

let processCounter = 0;
/** A live runtime process owned by `agentId`; the pid grows with each one made. */
export function makeProcess(agentId: string, overrides: Partial<ProcessDto> = {}): ProcessDto {
  processCounter += 1;
  return {
    process_id: `process-${processCounter}`,
    pid: 4000 + processCounter,
    parent_pid: 100,
    command: "claude.exe -p --input-format stream-json",
    owner: { agent_id: agentId, session_id: `session-${processCounter}` },
    kind: "runtime",
    state: "RUNNING",
    started_at: tick(),
    memory_bytes: null,
    ...overrides,
  };
}

/** Base64 of text (as UTF-8) or of raw bytes, the way the host sends terminal bytes. */
export function base64(data: string | Uint8Array): string {
  const bytes = typeof data === "string" ? new TextEncoder().encode(data) : data;
  return btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
}

/** The terminal session of one Agent in the fake Core: its console size and every byte it has printed. */
interface FakeTerminalSession {
  session_id: string;
  cols: number;
  rows: number;
  bytes: number[];
  ended: boolean;
}

/**
 * In-memory stand-in for the Core behind `CortexClient`. Tests script it by
 * assigning methods and by calling `transition`/`emit`, which is how the real
 * Core reports state: an event, then a `get_agent` answered with the snapshot.
 */
export class FakeCore implements CortexClient {
  status: CoreStatusDto = {
    version: "0.1.0",
    phase: "READY",
    startup_error: null,
    data_dir: "C:\\Users\\tester\\AppData\\Local\\Cortex",
    data_dir_display: "~\\AppData\\Local\\Cortex",
  };
  projects: ProjectDto[] = [];
  /** What the Core lists; the default runtime with the name and hint its adapter declares. */
  runtimes: RuntimeDto[] = [
    {
      runtime_id: "claude-code",
      display_name: "Claude Code",
      model_hint: "Model name or alias passed to Claude Code, e.g. sonnet",
      capabilities: ["interactive_terminal", "interactive_input", "interrupt", "streaming", "turn_completion"],
      health: "available",
    },
  ];
  agents: AgentDto[] = [];
  processes: ProcessDto[] = [];
  output = new Map<string, OutputLineDto[]>();
  calls: { method: string; args: unknown[] }[] = [];
  /** The latest terminal session of each Agent, by Agent id. */
  terminals = new Map<string, FakeTerminalSession>();
  /** The most `readTerminal` calls that were ever waiting at the same time. */
  maxConcurrentTerminalReads = 0;
  private activeTerminalReads = 0;
  private terminalWaiters = new Set<() => void>();
  private nextTerminal = 1;
  private listeners = new Set<(event: CortexEventDto) => void>();
  private nextProject = 1;

  constructor(seed: { projects?: ProjectDto[]; agents?: AgentDto[] } = {}) {
    this.projects = seed.projects ?? [makeProject()];
    this.agents = seed.agents ?? [];
  }

  get listenerCount(): number {
    return this.listeners.size;
  }

  callsTo(method: string): unknown[][] {
    return this.calls.filter((call) => call.method === method).map((call) => call.args);
  }

  private record(method: string, ...args: unknown[]) {
    this.calls.push({ method, args });
  }

  snapshot(agentId: string): AgentDto {
    const agent = this.agents.find((candidate) => candidate.agent_id === agentId);
    if (!agent) throw errorDto("agent.not_found", `No agent ${agentId}`);
    return { ...agent };
  }

  emit(eventType: string, payload: CortexEventDto["payload"]) {
    const event: CortexEventDto = { event_type: eventType, timestamp: tick(), correlation_id: "corr-event", payload };
    for (const listener of [...this.listeners]) listener(event);
  }

  /** Moves the Agent in the Core and announces it, like the real state machine. */
  transition(agentId: string, to: AgentState, patch: Partial<AgentDto> = {}) {
    const index = this.agents.findIndex((candidate) => candidate.agent_id === agentId);
    const current = this.agents[index];
    if (!current) throw new Error(`unknown agent ${agentId}`);
    this.agents[index] = { ...current, ...patch, state: to, updated_at: tick() };
    this.emit("agent.state_changed", { agent_id: agentId, from: current.state, to, reason: "test" });
  }

  async coreStatus() {
    this.record("coreStatus");
    return this.status;
  }

  async listProjects() {
    this.record("listProjects");
    return this.projects.map((project) => ({ ...project }));
  }

  async listRuntimes() {
    this.record("listRuntimes");
    return this.runtimes.map((runtime) => ({ ...runtime }));
  }

  async createProject(request: CreateProjectRequest) {
    this.record("createProject", request);
    const project = makeProject({
      project_id: `project-new-${this.nextProject++}`,
      name: request.name,
      root_path: request.root_path,
    });
    this.projects.push(project);
    return { ...project };
  }

  async listAgents() {
    this.record("listAgents");
    return this.agents.map((agent) => ({ ...agent }));
  }

  async getAgent(agentId: string) {
    this.record("getAgent", agentId);
    return this.snapshot(agentId);
  }

  async createAgent(request: CreateAgentRequest) {
    this.record("createAgent", request);
    const agent = makeAgent({
      display_name: request.display_name,
      project_id: request.project_id,
      runtime_id: request.runtime_id,
      config: request.config,
      interaction: request.interaction,
    });
    this.agents.push(agent);
    this.emit("agent.created", { agent_id: agent.agent_id });
    return { ...agent };
  }

  async startAgent(agentId: string) {
    this.record("startAgent", agentId);
    this.transition(agentId, "STARTING");
    this.openTerminalIfTerminalMode(agentId);
    this.transition(agentId, "READY");
    return this.snapshot(agentId);
  }

  async stopAgent(agentId: string) {
    this.record("stopAgent", agentId);
    this.transition(agentId, "STOPPING");
    this.endTerminal(agentId);
    this.transition(agentId, "STOPPED");
    return this.snapshot(agentId);
  }

  /** Like the Core's restart: stops the Agent if it runs, then starts it again. */
  async restartAgent(agentId: string) {
    this.record("restartAgent", agentId);
    const { state } = this.snapshot(agentId);
    if (state === "STARTING" || state === "READY") {
      this.transition(agentId, "STOPPING");
      this.endTerminal(agentId);
      this.transition(agentId, "STOPPED");
    }
    this.transition(agentId, "STARTING");
    this.openTerminalIfTerminalMode(agentId);
    this.transition(agentId, "READY");
    return this.snapshot(agentId);
  }

  async listProcesses() {
    this.record("listProcesses");
    return this.processes.map((process) => ({ ...process, owner: { ...process.owner } }));
  }

  async sendToAgent(agentId: string, input: string) {
    this.record("sendToAgent", agentId, input);
  }

  async agentOutput(agentId: string, after: number | null): Promise<OutputSliceDto> {
    this.record("agentOutput", agentId, after);
    const lines = (this.output.get(agentId) ?? []).filter((line) => after === null || line.seq > after);
    return { lines, dropped: 0 };
  }

  /** Opens a new terminal session for the Agent, replacing the previous one, as a start does in the Core. */
  openTerminal(agentId: string, size: { cols: number; rows: number } = { cols: 80, rows: 24 }): string {
    const session_id = `session-t${this.nextTerminal++}`;
    this.terminals.set(agentId, { session_id, ...size, bytes: [], ended: false });
    this.wakeTerminalReaders();
    return session_id;
  }

  /** What the CLI prints: appended to the session's bytes and handed to the reader that waits. */
  terminalOutput(agentId: string, data: string | Uint8Array) {
    const terminal = this.terminals.get(agentId);
    if (!terminal) throw new Error(`no terminal session for ${agentId}`);
    terminal.bytes.push(...(typeof data === "string" ? new TextEncoder().encode(data) : data));
    this.wakeTerminalReaders();
  }

  /** The session is over: its readers get the rest of the bytes, then `ended`. */
  endTerminal(agentId: string) {
    const terminal = this.terminals.get(agentId);
    if (terminal) terminal.ended = true;
    this.wakeTerminalReaders();
  }

  private openTerminalIfTerminalMode(agentId: string) {
    if (this.snapshot(agentId).interaction === "terminal") this.openTerminal(agentId);
  }

  private wakeTerminalReaders() {
    const waiters = [...this.terminalWaiters];
    this.terminalWaiters.clear();
    for (const wake of waiters) wake();
  }

  private ownedTerminal(agentId: string, sessionId: string): FakeTerminalSession {
    const terminal = this.terminals.get(agentId);
    if (!terminal || terminal.ended || terminal.session_id !== sessionId) {
      throw errorDto("terminal.session_mismatch", `Session ${sessionId} is not the active terminal session of ${agentId}`);
    }
    return terminal;
  }

  async agentTerminal(agentId: string): Promise<TerminalInfoDto | null> {
    this.record("agentTerminal", agentId);
    const terminal = this.terminals.get(agentId);
    return terminal && !terminal.ended ? { session_id: terminal.session_id, cols: terminal.cols, rows: terminal.rows } : null;
  }

  /** A long poll like the Core's: waits until there are bytes after the cursor or the session ends. */
  async readTerminal(agentId: string, sessionId: string, after: number | null): Promise<TerminalSliceDto> {
    this.record("readTerminal", agentId, sessionId, after);
    this.activeTerminalReads += 1;
    this.maxConcurrentTerminalReads = Math.max(this.maxConcurrentTerminalReads, this.activeTerminalReads);
    try {
      for (;;) {
        const terminal = this.terminals.get(agentId);
        // A reader of a session that was replaced is quietly over, as in the Core.
        if (!terminal || terminal.session_id !== sessionId) return { data: "", next: after ?? 0, dropped: 0, ended: true };
        const from = after ?? 0;
        if (terminal.bytes.length > from || terminal.ended) {
          return {
            data: base64(Uint8Array.from(terminal.bytes.slice(from))),
            next: terminal.bytes.length,
            dropped: 0,
            ended: terminal.ended,
          };
        }
        await new Promise<void>((wake) => this.terminalWaiters.add(wake));
      }
    } finally {
      this.activeTerminalReads -= 1;
    }
  }

  async writeTerminal(agentId: string, sessionId: string, data: string) {
    this.record("writeTerminal", agentId, sessionId, data);
    this.ownedTerminal(agentId, sessionId);
  }

  async resizeTerminal(agentId: string, sessionId: string, cols: number, rows: number) {
    this.record("resizeTerminal", agentId, sessionId, cols, rows);
    Object.assign(this.ownedTerminal(agentId, sessionId), { cols, rows });
  }

  async onEvent(handler: (event: CortexEventDto) => void) {
    this.listeners.add(handler);
    return () => {
      this.listeners.delete(handler);
    };
  }
}

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}
