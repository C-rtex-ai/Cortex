// Hand-written mirror of the IPC contract in docs/adr/0004-interface-de-agents.md
// (the process commands: docs/adr/0005-controle-basico.md; the terminal ones: docs/adr/0006-terminal-interativo.md).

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
  /** The Core's data directory (the WORKSPACE of the sidebar); `null` when the Core did not start. */
  data_dir: string | null;
  /** `data_dir` with the user's home written as `~`, for display. */
  data_dir_display: string | null;
}

/** A registered runtime (ADR 0009). `health` is `unknown` until the Core checked it. */
export interface RuntimeDto {
  runtime_id: string;
  display_name: string;
  model_hint: string | null;
  capabilities: string[];
  health: "unknown" | "available" | "unavailable";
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

/** How the Agent is driven: the console of the S4 runtime, or the real CLI in a terminal (ADR 0006). */
export type InteractionMode = "structured" | "terminal";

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
  interaction: InteractionMode;
  state: AgentState;
  /** RFC 3339 */
  created_at: string;
  /** RFC 3339 */
  updated_at: string;
  last_failure: FailureDto | null;
}

export interface ProcessOwnerDto {
  agent_id: string;
  session_id: string;
}

/** A live runtime process, as the Core's Process Manager reports it. */
export interface ProcessDto {
  process_id: string;
  pid: number;
  parent_pid: number;
  command: string;
  owner: ProcessOwnerDto;
  /** Every Process belongs to a runtime Session, so this is the only kind for now. */
  kind: "runtime";
  state: string;
  /** RFC 3339 */
  started_at: string;
  /** `null`: the Core does not measure memory yet. */
  memory_bytes: number | null;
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

/** The `ACTIVE` terminal session of an Agent in terminal mode and the size its console has now. */
export interface TerminalInfoDto {
  session_id: string;
  cols: number;
  rows: number;
}

/** Console bytes after a cursor; `ended` means nothing more will ever come from that session. */
export interface TerminalSliceDto {
  /** Base64 of the raw bytes: a VT sequence or a UTF-8 character can be cut at a slice boundary. */
  data: string;
  next: number;
  /** Bytes after the cursor that the Core's buffer had already discarded. */
  dropped: number;
  ended: boolean;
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
  interaction: InteractionMode;
}
