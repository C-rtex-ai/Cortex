// Hand-written mirror of the IPC contract in docs/adr/0004-interface-de-agents.md.

export interface ErrorDto {
  code: string;
  category: "user" | "integration" | "internal";
  message: string;
  remediation: string | null;
  causes: string[];
  correlation_id: string;
}

export type CorePhase = "STARTING" | "READY" | "DRAINING" | "STOPPED";

export interface CoreStatusDto {
  version: string;
  phase: CorePhase | null;
  startup_error: ErrorDto | null;
}

export interface ProjectDto {
  project_id: string;
  name: string;
  root_path: string;
  /** RFC 3339 */
  created_at: string;
}

export type AgentState =
  | "CREATED"
  | "STARTING"
  | "READY"
  | "STOPPING"
  | "STOPPED"
  | "FAILED"
  | "CRASHED";

export interface FailureDto {
  code: string;
  message: string;
}

export interface AgentDto {
  agent_id: string;
  display_name: string;
  project_id: string;
  runtime_id: string;
  config: { [key: string]: string };
  state: AgentState;
  /** RFC 3339 */
  created_at: string;
  /** RFC 3339 */
  updated_at: string;
  last_failure: FailureDto | null;
}

export interface OutputLineDto {
  seq: number;
  stream: "stdout" | "stderr";
  text: string;
}

export interface OutputSliceDto {
  lines: OutputLineDto[];
  dropped: number;
}

export interface CortexEventDto {
  event_type: string;
  timestamp: string;
  correlation_id: string;
  payload: { [key: string]: unknown };
}

export interface CreateProjectRequest {
  name: string;
  root_path: string;
}

export interface CreateAgentRequest {
  display_name: string;
  project_id: string;
  runtime_id: string;
  config: { [key: string]: string };
}
