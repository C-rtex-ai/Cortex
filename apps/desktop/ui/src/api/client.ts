import type {
  AgentDto,
  CoreStatusDto,
  CortexEventDto,
  CreateAgentRequest,
  CreateProjectRequest,
  OutputSliceDto,
  ProcessDto,
  ProjectDto,
  RuntimeDto,
  TerminalInfoDto,
  TerminalSliceDto,
} from "./types";

/** The terminal commands, which the Agent cards use without the rest of the client. */
export type TerminalClient = Pick<
  CortexClient,
  "agentTerminal" | "readTerminal" | "writeTerminal" | "resizeTerminal"
>;

/**
 * What the UI needs from the Core, one method per IPC command. Every method
 * rejects with an `ErrorDto` (see `toErrorDto`).
 */
export interface CortexClient {
  coreStatus(): Promise<CoreStatusDto>;
  listProjects(): Promise<ProjectDto[]>;
  createProject(request: CreateProjectRequest): Promise<ProjectDto>;
  listRuntimes(): Promise<RuntimeDto[]>;
  listAgents(): Promise<AgentDto[]>;
  getAgent(agentId: string): Promise<AgentDto>;
  createAgent(request: CreateAgentRequest): Promise<AgentDto>;
  startAgent(agentId: string): Promise<AgentDto>;
  stopAgent(agentId: string): Promise<AgentDto>;
  restartAgent(agentId: string): Promise<AgentDto>;
  listProcesses(): Promise<ProcessDto[]>;
  sendToAgent(agentId: string, input: string): Promise<void>;
  agentOutput(agentId: string, after: number | null): Promise<OutputSliceDto>;
  /** The Agent's `ACTIVE` terminal session, or `null` (structured Agent, or no live session). */
  agentTerminal(agentId: string): Promise<TerminalInfoDto | null>;
  /** Long poll: resolves once there are bytes after `after`, or after at most ~250 ms with none. */
  readTerminal(agentId: string, sessionId: string, after: number | null): Promise<TerminalSliceDto>;
  /** `data` is 1 to 16 KiB of UTF-8 text, control characters included. */
  writeTerminal(agentId: string, sessionId: string, data: string): Promise<void>;
  resizeTerminal(agentId: string, sessionId: string, cols: number, rows: number): Promise<void>;
  /** Resolves to the function that cancels the subscription. */
  onEvent(handler: (event: CortexEventDto) => void): Promise<() => void>;
}
