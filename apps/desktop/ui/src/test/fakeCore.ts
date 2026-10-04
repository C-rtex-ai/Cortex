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
  ProjectDto,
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
    state: "CREATED",
    created_at: stamp,
    updated_at: stamp,
    last_failure: null,
    ...overrides,
  };
}

/**
 * In-memory stand-in for the Core behind `CortexClient`. Tests script it by
 * assigning methods and by calling `transition`/`emit`, which is how the real
 * Core reports state: an event, then a `get_agent` answered with the snapshot.
 */
export class FakeCore implements CortexClient {
  status: CoreStatusDto = { version: "0.1.0", phase: "READY", startup_error: null };
  projects: ProjectDto[] = [];
  agents: AgentDto[] = [];
  output = new Map<string, OutputLineDto[]>();
  calls: { method: string; args: unknown[] }[] = [];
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
    });
    this.agents.push(agent);
    this.emit("agent.created", { agent_id: agent.agent_id });
    return { ...agent };
  }

  async startAgent(agentId: string) {
    this.record("startAgent", agentId);
    this.transition(agentId, "STARTING");
    this.transition(agentId, "READY");
    return this.snapshot(agentId);
  }

  async stopAgent(agentId: string) {
    this.record("stopAgent", agentId);
    this.transition(agentId, "STOPPING");
    this.transition(agentId, "STOPPED");
    return this.snapshot(agentId);
  }

  async sendToAgent(agentId: string, input: string) {
    this.record("sendToAgent", agentId, input);
  }

  async agentOutput(agentId: string, after: number | null): Promise<OutputSliceDto> {
    this.record("agentOutput", agentId, after);
    const lines = (this.output.get(agentId) ?? []).filter((line) => after === null || line.seq > after);
    return { lines, dropped: 0 };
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
