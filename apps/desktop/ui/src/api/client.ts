import type {
  AgentDto,
  CoreStatusDto,
  CortexEventDto,
  CreateAgentRequest,
  CreateProjectRequest,
  OutputSliceDto,
  ProjectDto,
} from "./types";

/**
 * What the UI needs from the Core, one method per IPC command. Every method
 * rejects with an `ErrorDto` (see `toErrorDto`).
 */
export interface CortexClient {
  coreStatus(): Promise<CoreStatusDto>;
  listProjects(): Promise<ProjectDto[]>;
  createProject(request: CreateProjectRequest): Promise<ProjectDto>;
  listAgents(): Promise<AgentDto[]>;
  getAgent(agentId: string): Promise<AgentDto>;
  createAgent(request: CreateAgentRequest): Promise<AgentDto>;
  startAgent(agentId: string): Promise<AgentDto>;
  stopAgent(agentId: string): Promise<AgentDto>;
  sendToAgent(agentId: string, input: string): Promise<void>;
  agentOutput(agentId: string, after: number | null): Promise<OutputSliceDto>;
  /** Resolves to the function that cancels the subscription. */
  onEvent(handler: (event: CortexEventDto) => void): Promise<() => void>;
}
