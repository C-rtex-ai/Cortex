// Hand-written mirror of the IPC contract in docs/adr/0004-interface-de-agents.md
// (the process commands: docs/adr/0005-controle-basico.md; the terminal ones: docs/adr/0006-terminal-interativo.md;
// the MCP authorization ones: docs/adr/0009-mcp-acesso-remoto-oauth.md or 0010; the objective and task ones: docs/adr/0011-orquestracao-basica.md).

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
  /** The MCP server (docs/adr/0009-mcp-acesso-remoto-oauth.md); `null` when it is off or the Core did not start. */
  mcp: McpStatusDto | null;
  /** Why the enabled MCP server runs on another port than `mcp.port`, or not at all (QA B-04). */
  mcp_notice?: McpNoticeDto | null;
}

export interface McpNoticeDto {
  /** `mcp.port_fallback`, `mcp.bind_failed`, `mcp.token_unavailable` or `mcp.accept_thread_failed`. */
  code: string;
  message: string;
  remediation: string | null;
}

/** The workspaces a switch can go back to (docs/adr/0017-troca-de-workspace.md). */
export interface WorkspacesDto {
  /** Most recent first, without the current workspace. */
  recent: WorkspaceDto[];
  /** Whether the next start opens the workspace switched to: `false` while `CORTEX_DATA_DIR` pins the workspace. */
  remembered: boolean;
}

export interface WorkspaceDto {
  path: string;
  /** `path` with the user's home written as `~`. */
  path_display: string;
}

/** A switch that changed the Core: every view reloads. */
export interface WorkspaceSwitchDto {
  status: CoreStatusDto;
  /** Why the target does not run: the previous workspace runs again, or no Core does (`status.startup_error`). */
  error: ErrorDto | null;
}

export interface McpStatusDto {
  /** The local endpoint, `http://127.0.0.1:<port>/mcp`. */
  endpoint: string;
  /** The configured HTTPS origin (`mcp.public_url`); `null` when the server is reachable only locally. */
  public_url: string | null;
}

/**
 * A remote client waiting for the user to approve it (ADR 0010). `request_id` is a secret: it is only passed back to decide, never shown.
 * It carries no code to approve with: that code is shown only on the browser page that started the request, and the user types it.
 */
export interface PendingAuthorizationDto {
  request_id: string;
  client_id: string;
  client_name: string;
  /** `host[:port]` where the browser returns after the decision. */
  redirect_host: string;
  /** RFC 3339 */
  requested_at: string;
  /** RFC 3339 */
  expires_at: string;
}

/** Whether local MCP clients may use the user token (SEC-002); the value is read only by `revealLocalToken`. */
export interface LocalTokenDto {
  enabled: boolean;
}

/** A remote client the user approved. */
export interface ConnectedClientDto {
  client_id: string;
  client_name: string;
  /** `host[:port]` of each registered return address. */
  redirect_hosts: string[];
  /** RFC 3339 */
  authorized_at: string;
}

/** A registered runtime (ADR 0009). `health` is `unknown` until the Core checked it. */
export interface RuntimeDto {
  runtime_id: string;
  display_name: string;
  model_hint: string | null;
  capabilities: string[];
  health: "unknown" | "available" | "unavailable";
}

/** Two agents that wrote to each other (WIT-58), the latest first. */
export interface AgentPairDto {
  agent_ids: [string, string];
  messages: number;
  /** RFC 3339 */
  last_at: string;
}

/** One message an agent wrote to another, whole (WIT-58). */
export interface AgentMessageDto {
  message_id: string;
  sequence: number;
  from_agent_id: string;
  to_agent_id: string;
  kind: "status" | "request" | "response";
  topic: string;
  task_id: string | null;
  state: "PENDING" | "ACKED" | "EXPIRED";
  body: string;
  /** RFC 3339 */
  sent_at: string;
}

/** A project's code graph (WIT-58): what the graph tool last built, and whether an update waits or runs. */
export type CodeGraphState = "missing" | "queued" | "running" | "ready" | "failed" | "tool_missing";

export interface CodeGraphDto {
  project_id: string;
  state: CodeGraphState;
  /** Why the latest update was asked for: `objective_finished`, `session_closed`, `requested`, `recovered`. */
  reason: string | null;
  /** RFC 3339: when the latest update that succeeded ended; the graph answers from then on. */
  updated_at: string | null;
  started_at: string | null;
  duration_ms: number | null;
  nodes: number | null;
  edges: number | null;
  /** What reading the whole project would cost an Agent, in tokens, as the latest benchmark measured it. */
  corpus_tokens: number | null;
  /** What one question to the graph costs on average, in tokens. */
  query_tokens: number | null;
  error_code: string | null;
  error: string | null;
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
  /** Hosting an attempt of a Task (ADR 0011): it takes no manual instruction until the Task ends or is cancelled. */
  | "BUSY"
  /**
   * Held by the user (ADR 0035): an idle `READY` Agent whose process and session are kept but which Cortex hands
   * nothing (no Task, no input, no idle release) until it is resumed.
   */
  | "PAUSED"
  | "STOPPING"
  | "STOPPED"
  | "FAILED"
  | "CRASHED";

/** How the Agent is driven: the console of the S4 runtime, or the real CLI in a terminal (ADR 0006). */
export type InteractionMode = "structured" | "terminal";

/**
 * What the Agent is for (ADR 0035). A worker does the work; an orchestrator only coordinates other agents (creates
 * and configures workers, exchanges messages) and the Core gives it no tool to read, change or run anything.
 */
export type AgentRole = "worker" | "orchestrator";

/** The runtime capability that lets a runtime host an orchestrator (ADR 0035). */
export const ORCHESTRATOR_ROLE_CAPABILITY = "orchestrator_role";

export interface FailureDto {
  code: string;
  message: string;
}

/** What the Core classified the Agent's runtime as doing in its latest turn. */
export type WorkPhaseId =
  | "unclassified"
  | "scoping"
  | "planning"
  | "researching"
  | "writing_code"
  | "running_commands"
  | "running_tests"
  | "reviewing"
  | "fixing"
  | "awaiting_approval"
  | "finished"
  | "blocked";

export type WorkTurn = "idle" | "running" | "completed" | "interrupted" | "failed";

/** Steps of the runtime's own plan (its todo list) marked completed, out of all its steps. */
export interface WorkProgressDto {
  completed: number;
  total: number;
}

/**
 * What the Agent's runtime reported in its latest turn. `phase` is `null` when there is none (no turn yet, a
 * failed or interrupted turn, an ended session, terminal mode); `"unclassified"` means a turn runs and nothing
 * reported says which phase. `progress` is `null` when the runtime wrote no plan in this turn: unknown, never
 * zero. `revision` grows by 1 per change and never goes back.
 */
export interface AgentWorkDto {
  revision: number;
  turn: WorkTurn;
  phase: WorkPhaseId | null;
  progress: WorkProgressDto | null;
  session_id: string | null;
  execution_id: string | null;
  task_id: string | null;
  /** RFC 3339; `null` before the first change. */
  updated_at: string | null;
}

export interface AgentDto {
  agent_id: string;
  display_name: string;
  project_id: string;
  runtime_id: string;
  config: { [key: string]: string };
  interaction: InteractionMode;
  role: AgentRole;
  state: AgentState;
  /** The attempt of a Task the Agent hosts; set exactly while it is `BUSY`. */
  current_execution_id: string | null;
  /** RFC 3339 */
  created_at: string;
  /** RFC 3339 */
  updated_at: string;
  last_failure: FailureDto | null;
  /** Always the Core's latest at the time of the snapshot; the UI keeps the greatest `revision` apart from it. */
  work: AgentWorkDto;
  /** The question its terminal asks before the CLI takes input (QA-001); `null` when none. */
  terminal_prompt: "trust_folder" | null;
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

export type TaskStatus = "CREATED" | "READY" | "RUNNING" | "BLOCKED" | "COMPLETED" | "FAILED" | "CANCELLED";

export type ObjectiveStatus = "RUNNING" | "PAUSED" | "BLOCKED" | "COMPLETED" | "FAILED" | "CANCELLED";

export type AttemptOutcome = "COMPLETED" | "FAILED" | "CRASHED" | "CANCELLED";

/** Why something ended or is not running: the stable `code` and the message. */
export interface CauseDto {
  code: string;
  message: string;
}

export type RoutingMode = "manual" | "policy" | "auto";

/** An Agent the Router weighed, with the runtime it hosts. */
export interface RouteChoiceDto {
  agent_id: string;
  runtime_id: string;
}

/** An Agent the Router ruled out, and why. */
export interface RouteExclusionDto {
  agent_id: string;
  runtime_id: string;
  code: string;
  message: string;
  rule: string | null;
  /** What the Task requires that the runtime does not declare (`routing.capability_missing`). */
  missing: string[];
}

/** How the Router chose the Agent of an attempt; `selected` is `null` when it found none. */
export interface RoutingDecisionDto {
  decision_id: string;
  mode: RoutingMode;
  /** RFC 3339 */
  decided_at: string;
  considered: RouteChoiceDto[];
  excluded: RouteExclusionDto[];
  selected: RouteChoiceDto | null;
  /** Why `selected` went first (`routing.*`); `null` with no selection or for an older decision. */
  selected_by: string | null;
  fallbacks: RouteChoiceDto[];
  rule_applied: string | null;
  reasons: string[];
}

/** One attempt of a Task (its Execution); `outcome` is `null` while it runs. */
export interface AttemptDto {
  execution_id: string;
  attempt_number: number;
  agent_id: string;
  runtime_id: string;
  session_id: string;
  process_refs: string[];
  /** RFC 3339 */
  started_at: string;
  /** RFC 3339 */
  finished_at: string | null;
  outcome: AttemptOutcome | null;
  cause: CauseDto | null;
  failure_class: "retryable" | "fatal" | "user_action_required" | null;
  /** `null` for an attempt made before the Router existed. */
  routing: RoutingDecisionDto | null;
  /** The verification of its turn's result (ADR 0020); `null` when its turn did not end well. */
  verification: VerificationDto | null;
  /** The model its turn ran on and who chose it (S13.1); `null` on a runtime that does not switch models. */
  model: ModelDecisionDto | null;
  /** What it handed over to the Tasks that depend on it (S10); `null` until its Task is approved. */
  handoff: HandoffDto | null;
  /** The worktree it ran in (S11); `null` when it ran in the project folder. */
  workspace: AttemptWorkspaceDto | null;
}

/** The worktree of an attempt: where it is, the branch the Core made for it and the commit it forked from. */
export interface AttemptWorkspaceDto {
  path: string;
  branch: string | null;
  base: string | null;
}

/** What an attempt published for the Tasks that depend on it (ADR 0026), as the Core stores it. */
export interface HandoffDto {
  version: number;
  source: { execution_id: string; task_id: string; objective_id: string; project_id: string; attempt_number: number };
  outcome:
    | {
        status: "completed";
        /** The first line of the result. */
        summary: string;
        truncated: boolean;
        /** The declared outputs that were sealed; absent when there are none. */
        artifacts?: { path: string; bytes: number; sha256: string }[];
        /** The declared outputs that were not handed over, and why; absent when there are none. */
        refused?: { path: string; reason: string }[];
        evidence: EvidenceDto;
      }
    | { status: "failed" | "crashed" | "cancelled"; cause: CauseDto | null };
  [field: string]: unknown;
}

/** The end of one output stream of a verification, redacted and bounded. */
export interface OutputTailDto {
  text: string;
  truncated: boolean;
  total_bytes: number;
}

/** The command a verification ran, with its fingerprint, so every result names its check. */
export interface VerificationSpecDto {
  command: string[];
  expected_exit_code: number;
  timeout_secs: number;
  env_allow: string[];
  fingerprint: string;
}

export interface VerificationDto {
  status:
    | "PENDING"
    | "RUNNING"
    | "PASSED"
    | "FAILED"
    | "TIMED_OUT"
    | "NOT_RUN"
    | "CANCELLED"
    | "ABORTED"
    | "INTERRUPTED"
    | "NOT_CONFIGURED";
  /** `null` when the project has no verification. */
  spec: VerificationSpecDto | null;
  /** The turn's final text: the Task's result if the check passes or a person approves. */
  candidate_result: { text: string | null; truncated: boolean } | null;
  /** Measured by the Core; `null` when it never ran. */
  duration_ms: number | null;
  exit_code: number | null;
  stdout: OutputTailDto | null;
  stderr: OutputTailDto | null;
  cause: CauseDto | null;
}

/** Why a Task is `COMPLETED`: its verification passed, or a person approved. */
export type EvidenceDto =
  | { kind: "verification"; execution_id: string; fingerprint: string; exit_code: number }
  | { kind: "human_approval"; approver: { origin: string; caller: string }; decided_at: string };

/** What a `COMPLETED` Task reported; `text` is `null` when its runtime ended the turn without a final message. */
export interface TaskResultDto {
  execution_id: string;
  text: string | null;
  truncated: boolean;
  /** `null` only for a Task completed before verification existed. */
  evidence?: EvidenceDto | null;
}

/** What a person decided about a `BLOCKED` Task. */
export interface DecisionDto {
  decision: "approve" | "retry" | "cancel";
  /** The attempt whose block it resolved; `null` for a decision recorded before it was kept. */
  execution_id: string | null;
  blocked_cause: string;
  approver: { origin: string; caller: string };
  /** RFC 3339 */
  decided_at: string;
  note: string | null;
}

/** Why a `CREATED` or `READY` Task does not run; `code` is `waiting.*`. */
export interface WaitingDto {
  code: string;
  message: string;
  /** The Agents the Router excluded for it, and why; empty when the wait is not the Router's. */
  excluded: RouteExclusionDto[];
}

export interface TaskDto {
  task_id: string;
  objective_id: string;
  title: string;
  description: string;
  type: string;
  status: TaskStatus;
  priority: string;
  dependencies: string[];
  requirements: string[];
  assigned_agent_id: string | null;
  max_retries: number;
  attempts: AttemptDto[];
  result: TaskResultDto | null;
  waiting: WaitingDto | null;
  /** Why the Task is `FAILED` or `CANCELLED`, or why it went back to `READY`. */
  cause: CauseDto | null;
  /** RFC 3339; while `READY` after a failure, no attempt starts before it. */
  not_before: string | null;
  /** RFC 3339 */
  created_at: string;
  started_at: string | null;
  finished_at: string | null;
  decisions: DecisionDto[];
  /** The files it declared it produces and writes (project-relative), and the longest one attempt may run. */
  outputs: string[];
  paths: string[];
  timeout_secs: number | null;
  model: string | null;
  /** Its moves to another Agent, oldest first (S15). */
  reassignments: ReassignmentDto[];
  /** Who brought its worktree into the project folder (S11); `null` until someone does. */
  integration: { execution_id: string; commit: string; files: number; integrated_at: string; note: string | null } | null;
}

/** A person's move of a Task to another Agent; `null` is "any eligible Agent". */
export interface ReassignmentDto {
  from: string | null;
  to: string | null;
  /** The attempt that came before; `null` if the Task never ran. */
  execution_id: string | null;
  reason: string | null;
  decided_by: { origin: string; caller: string };
  /** RFC 3339 */
  decided_at: string;
}

/** `drain`: the attempts that run end by themselves; `interrupt`: their turns are interrupted. */
export type PausePolicy = "drain" | "interrupt";

/** The flow of an Objective (S15): paused or running, and the generation of the last decision. */
export interface FlowDto {
  state: "RUNNING" | "PAUSED";
  /** Counts the pauses, resumes and cancellations; only grows. */
  generation: number;
  /** While paused: what became of the attempts that ran. */
  policy: PausePolicy | null;
  reason: string | null;
  decided_by: { origin: string; caller: string } | null;
  /** RFC 3339 */
  changed_at: string | null;
}

/** A conversation with the orchestrator, one chat of its history; the last one listed is the current chat. */
export interface ConversationDto {
  conversation_id: string;
  /** RFC 3339 */
  created_at: string;
}

/** An Objective with its Tasks (oldest first in a listing); `status` is derived from the Tasks. */
export interface ObjectiveDto {
  objective_id: string;
  project_id: string;
  /** The conversation it was given in; `null` only before the boot gives one. */
  conversation_id: string | null;
  title: string;
  status: ObjectiveStatus;
  flow: FlowDto;
  /** RFC 3339 */
  created_at: string;
  tasks: TaskDto[];
}

export interface OutputLineDto {
  seq: number;
  /** `event`: `text` is one JSON feed entry (`feed.ts`), never text to show as it is. */
  stream: "stdout" | "stderr" | "event";
  text: string;
  /** RFC 3339; `null` for a line restored from the transcript after a restart. */
  at: string | null;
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
  /** Absent means `worker`. An orchestrator needs a runtime that declares `orchestrator_role` and the structured mode. */
  role?: AgentRole;
}

/** What the Edit dialog changes of an existing Agent; the Core refuses it while the Agent has a live session. */
export interface UpdateAgentRequest {
  interaction: InteractionMode;
  /** Only when it changes (QUAL-004): `""` goes back to the runtime's default, a name replaces it. */
  model?: string;
  /** Only when it changes (ADR 0035); absent keeps the role. */
  role?: AgentRole;
}

/** One Task of a `CreateObjectiveRequest`; `key` names it for `depends_on`, absent options take the Core's defaults. */
export interface CreateTaskRequest {
  key: string;
  title: string;
  description: string;
  type?: string;
  priority?: string;
  depends_on?: string[];
  assigned_agent_id?: string | null;
  requirements?: string[];
  max_retries?: number | null;
  /** One of `SettingsDto.models`; left out, the Automatic Decisions or the Default Model choose. */
  model?: string | null;
}

export interface CreateObjectiveRequest {
  project_id: string;
  title: string;
  tasks: CreateTaskRequest[];
}

/** Where a skill applies; `target` names the runtime, project or Agent, and is `null` for `global`. */
export interface SkillScopeDto {
  kind: "global" | "runtime" | "project" | "agent";
  target: string | null;
}

/** Where the skill folder was found; `project_id` is set exactly for `project`. */
export interface SkillOriginDto {
  kind: "global" | "project";
  project_id: string | null;
}

/** `changed` is enabled, but its content changed since: the Core does not deliver it until it is enabled again. */
export type SkillState = "disabled" | "enabled" | "changed";

export interface SkillDto {
  skill_id: string;
  /** What enabling approves: it goes back with `setSkillEnabled`, and the Core refuses it once the folder changed. */
  fingerprint: string;
  name: string;
  version: string;
  description: string;
  scope: SkillScopeDto;
  origin: SkillOriginDto;
  /** The runtimes it is for; empty means every runtime. */
  runtimes: string[];
  content_path: string;
  state: SkillState;
  /** The version the user enabled; set exactly while `state` is `changed`. */
  approved_version: string | null;
}

/** A skill folder that could not be read as a skill. */
export interface InvalidSkillDto {
  skill_id: string;
  origin: SkillOriginDto;
  folder: string;
  problem: string;
}

/** `override`: the most specific skill wins. `ambiguous`: none is delivered until one is disabled. */
export interface SkillConflictDto {
  name: string;
  kind: "override" | "ambiguous";
  skill_ids: string[];
  agent_ids: string[];
}

export type EffectiveSkillStatus =
  | "delivered"
  | "disabled"
  | "changed"
  | "incompatible_runtime"
  | "overridden"
  | "ambiguous"
  | "over_limit"
  | "runtime_unsupported";

export interface EffectiveSkillDto {
  skill_id: string;
  name: string;
  version: string;
  scope: SkillScopeDto;
  status: EffectiveSkillStatus;
  /** The skills that override this one (`overridden`), or that it is ambiguous with (`ambiguous`). */
  related_skill_ids: string[];
}

/** The skills of one Agent. `runtime_takes_skills` is false when its runtime cannot receive any. */
export interface AgentSkillsDto {
  agent_id: string;
  runtime_takes_skills: boolean;
  skills: EffectiveSkillDto[];
}

/** `effective` is set exactly when an Agent was named. */
export interface SkillsDto {
  skills: SkillDto[];
  invalid: InvalidSkillDto[];
  conflicts: SkillConflictDto[];
  effective: AgentSkillsDto | null;
}

/** Whether Cortex may list the project's folder. */
export type ProjectAccess = "readable" | "missing" | "not_a_folder" | "denied";

/** `none`: the folder is in no Git repository. `git_missing`: Git was not found. `unreadable`: Git could not read it. */
export type RepositoryState = "none" | "git_missing" | "unreadable" | "found";

/** What differs from `HEAD`, as Git counts it. `partial`: Git's answer was cut, the counts are lower bounds. */
export interface WorkingTreeDto {
  staged: number;
  modified: number;
  untracked: number;
  conflicted: number;
  partial: boolean;
  clean: boolean;
}

export interface RepositoryDto {
  state: RepositoryState;
  /** One line; set exactly while `state` is `unreadable`. */
  reason: string | null;
  /** Set while `state` is `found` and `HEAD` is on a branch. */
  branch: string | null;
  detached: boolean;
  /** The short id of `HEAD`; `null` before the first commit. */
  head: string | null;
  /** The top of the working tree; set exactly while the folder is inside the repository and not its top. */
  top_level: string | null;
  subfolder: boolean;
  linked_worktree: boolean;
  /** Set exactly while `state` is `found`. */
  changes: WorkingTreeDto | null;
}

export type StackKind = "language" | "framework" | "tool";
export type StackConfidence = "high" | "medium" | "low";

/** A language, framework or tool that a manifest or a configuration file names. Nothing is inferred without one. */
export interface StackFindingDto {
  name: string;
  kind: StackKind;
  confidence: StackConfidence;
  /** The files that say so, relative to the project root. */
  evidence: string[];
  /** Evidence beyond the ones listed. */
  more_evidence: number;
}

/**
 * `pending`: found, not decided, not handed to any Agent by Cortex. `included`: handed to the project's Agents.
 * `changed`: included before, but the file changed since, so it is not handed over until it is included again.
 * `excluded`. `unavailable`: it cannot be reviewed in full or used (see `problem`); neither decision is accepted.
 */
export type InstructionState = "pending" | "included" | "changed" | "excluded" | "unavailable";

/**
 * Why a file is `unavailable`. `looks_secret` and `hidden_characters` keep their `preview` (never `null`): the person
 * may only include what they can see in full, and a masked secret or a character that changes meaning invisibly hides
 * part of it, so the file cannot be included until it is fixed.
 */
export type InstructionProblem =
  | "link"
  | "unsafe_path"
  | "too_large"
  | "over_budget"
  | "not_text"
  | "unreadable"
  | "looks_secret"
  | "hidden_characters";

/** An instruction file of the project. Its text is the project's own: untrusted, shown to be reviewed, never obeyed. */
export interface InstructionDto {
  /** Relative to the project root, with `/`: the file's identity. */
  path: string;
  format: "agents_md" | "agents_override_md" | "claude_md" | "claude_folder_md" | "claude_local_md";
  format_label: string;
  /** The folder the file governs, relative to the root; empty for the whole project. */
  folder: string;
  bytes: number;
  /** What including approves: it goes back with `setProjectInstruction`, and the Core refuses it once the file changed. */
  fingerprint: string;
  /**
   * The text with secret-shaped values masked; hidden, control and direction characters stay in it as literal text such
   * as `<U+202E>`. `null` only when the file could not be read.
   */
  preview: string | null;
  secret_like: boolean;
  hidden_characters: boolean;
  state: InstructionState;
  problem: InstructionProblem | null;
  problem_text: string | null;
}

/** Somewhere the bounded look did not go. */
export interface SkippedDto {
  /** Relative to the project root; empty for the root. */
  path: string;
  reason:
    | "link"
    | "nested_repository"
    | "unreadable_folder"
    | "entry_limit"
    | "folder_limit"
    | "instruction_limit"
    | "manifest_limit";
  text: string;
}

/** A runtime and whether its Agents are given the included instruction files (only runtimes that take skills are). */
export interface RuntimeContextDto {
  runtime_id: string;
  name: string;
  takes_instructions: boolean;
}

/** The limits of the look, so the screen can say them. */
export interface ProjectLimitsDto {
  scan_depth: number;
  scan_folders: number;
  instruction_files: number;
  instruction_kib: number;
  delivered_instructions: number;
}

/** What `inspectProject` answers: one read-only look at the project's folder. */
export interface ProjectInsightsDto {
  project: ProjectDto;
  access: ProjectAccess;
  /** One line; set exactly while `access` is `denied`. */
  access_reason: string | null;
  repository: RepositoryDto;
  stack: StackFindingDto[];
  instructions: InstructionDto[];
  skipped: SkippedDto[];
  /** Why a Task cannot get a worktree of its own here; `null` when it can. */
  isolation_blocker: string | null;
  runtimes: RuntimeContextDto[];
  /** Agents of the project: it cannot be removed while any exists (`project.in_use`). */
  agents: number;
  /** RFC 3339 */
  scanned_at: string;
  limits: ProjectLimitsDto;
}

/**
 * What the check of a CLI found. `ready`: installed, answering and signed in. `sign_in_required`: installed, not signed
 * in. `limited`: OpenCode with no provider signed in, only its free models work. `installed`: installed and answering,
 * sign-in state unknown (never shown as ready). `unavailable`: found but not usable (`message`/`remediation` say why).
 */
export type RuntimeSetupStatus =
  | "checking"
  | "not_installed"
  | "installed"
  | "sign_in_required"
  | "limited"
  | "ready"
  | "unavailable";

/** The official installer Cortex runs for a CLI; `source` is already written for display, e.g. "winget package Anthropic.ClaudeCode". */
export interface RuntimeInstallDto {
  method: "winget" | "npm" | "vendor_installer";
  source: string;
  /** What the user can run to install it themselves. */
  manual_command: string;
  docs_url: string;
}

export type RuntimeInstallTaskState =
  | "queued"
  | "checking"
  | "installing"
  | "verifying"
  | "installed"
  | "already_installed"
  | "failed"
  | "cancelled";

/** The part of an install job for one CLI; `ended_at` is set once it reached its result. */
export interface RuntimeInstallTaskDto {
  state: RuntimeInstallTaskState;
  message: string | null;
  remediation: string | null;
  /** RFC 3339 */
  started_at: string;
  /** RFC 3339 */
  ended_at: string | null;
}

export interface RuntimeSetupItemDto {
  runtime_id: string;
  display_name: string;
  status: RuntimeSetupStatus;
  /** A re-check is running; `status` is the previous one. */
  checking: boolean;
  /** RFC 3339 */
  checked_at: string | null;
  executable: string | null;
  version: string | null;
  /** What the check found, or what is still to do. */
  message: string | null;
  remediation: string | null;
  install: RuntimeInstallDto | null;
  /** Cortex may install it now: not found, not configured elsewhere, and no job running. */
  can_install: boolean;
  /** e.g. "claude auth login" */
  sign_in_command: string | null;
  sign_in_required: boolean;
  task: RuntimeInstallTaskDto | null;
}

/** What `runtime_setup` answers (ADR 0015): the Runtimes screen. A CLI never checked is checked in the background. */
export interface RuntimeSetupDto {
  /** The first-run setup was neither done nor skipped yet. */
  first_run: boolean;
  /** An install job runs. */
  installing: boolean;
  runtimes: RuntimeSetupItemDto[];
}

/** One limit of a plan, as a CLI reports it (ADR 0042). */
export interface UsageWindowDto {
  /** The window's name from its length: `5h`, `Weekly`, `Monthly`, `3d`. */
  label: string;
  duration_minutes: number | null;
  used_percent: number;
  /** Exactly `100 - used_percent`. */
  remaining_percent: number;
  /** RFC 3339; `null` when the CLI gave no usable reset time. */
  resets_at: string | null;
}

/** What a CLI counted it used in the last days; not a limit. */
export interface UsageConsumptionDto {
  period_days: number;
  input_tokens: number;
  output_tokens: number;
  cost_usd: number | null;
}

/** What Cortex's agents on a runtime used since the Core started (ADR 0047), as the adapter reported each turn. */
export interface AgentsUsageDto {
  /** RFC 3339: when the sum started. */
  since: string;
  turns: number;
  input_tokens: number;
  output_tokens: number;
  /** At list price, as the CLI computes it; `null` when a turn came without its cost. */
  cost_usd: number | null;
}

/**
 * One CLI's usage (ADR 0042). `checking`: nothing read yet. `available`: what the CLI reported, `windows` being empty
 * when it reports no limits at all. `unavailable`: no real data, with the reason. Provider quotas are never estimated;
 * the Kilo agent-request estimate is a separate count derived from completed Cortex agent turns.
 */
export interface RuntimeUsageDto {
  runtime_id: string;
  display_name: string;
  /** A read of this CLI runs now. */
  refreshing: boolean;
  status: "checking" | "available" | "unavailable";
  windows: UsageWindowDto[];
  /** Exact remaining amount reported when its percentage denominator is unavailable. */
  amounts: UsageAmountDto[];
  plan: string | null;
  consumption: UsageConsumptionDto | null;
  /** Remaining Kilo Gateway credit balance, in USD. */
  balance_usd: number | null;
  /** Official account policy, distinct from the account's measured usage. */
  policy: string | null;
  /** RFC 3339: when what is shown was true. */
  observed_at: string | null;
  /** Older than the CLI keeps its readings fresh. */
  stale: boolean;
  /** Why the latest read failed, when the numbers are from an earlier one. */
  note: string | null;
  /** `unavailable`: why, what a person can do, and a command to copy. */
  reason: string | null;
  hint: string | null;
  command: string | null;
  /** `null` before the first turn of an agent on this runtime. */
  agents: AgentsUsageDto | null;
}

/** What `usage_snapshot` answers: all registered CLI readers. */
export interface UsageDto {
  runtimes: RuntimeUsageDto[];
}

export interface UsageAmountDto {
  label: string;
  remaining: number;
  resets_at: string | null;
}

/** How Cortex chooses among accounts (ADR 0059): the most quota left, or the weekly window that resets soonest. */
export type AccountStrategy = "best" | "consume-first";

export interface CliAccountSettingsDto {
  auto_switch: boolean;
  /** A window this spent, in %, makes Cortex look for another account. From 50 to 100. */
  threshold_pct: number;
  hysteresis_pct: number;
  cooldown_seconds: number;
  strategy: AccountStrategy;
}

/** One account of a CLI. Never a credential: the CLI keeps those in the account's own folder. */
export interface CliAccountDto {
  account_id: string;
  runtime_id: string;
  label: string;
  /** The login the CLI already had, which Cortex neither signs in nor removes. */
  default_login: boolean;
  enabled: boolean;
  auth_state: "signed_in" | "expired" | "signed_out" | "login_required" | "api_key" | "unknown";
  email: string | null;
  plan: string | null;
  windows: UsageWindowDto[];
  /** RFC 3339: when a spent account is back, else the next reset. */
  resets_at: string | null;
  checked_at: string | null;
  quota_error: string | null;
  /** `null` while the account can take work. */
  unavailable_reason: string | null;
  /** The account new sessions of its runtime start on while it has room. */
  selected: boolean;
  /** The account a session of its runtime would start on now. */
  next: boolean;
  agent_ids: string[];
  pinned_agent_ids: string[];
}

export interface CliAccountsDto {
  settings: CliAccountSettingsDto;
  /** The runtimes accounts can be added to. */
  runtimes: string[];
  accounts: CliAccountDto[];
}

/** Where a hook or a behaviour applies; `target` names the project or Agent, `null` for `global`. */
export interface PolicyScopeDto {
  kind: "global" | "project" | "agent";
  target: string | null;
}

/** One field of `hooks.json`/`behaviors.json` and its value, ready to show (`1000 ms`, `failed, crashed`). */
export interface SettingDto {
  field: string;
  value: string;
}

/** An entry that is not valid; `index` (its position in the file) is `null` for a problem of the whole file. */
export interface InvalidEntryDto {
  index: number | null;
  name: string | null;
  problem: string;
}

/** `text` is the notification, the message or the Task's title; `agent_id` the Agent written to or assigned. */
export interface HookActionDto {
  kind: "notify" | "send_message" | "create_task";
  text: string;
  agent_id: string | null;
  task_type: string | null;
  priority: string | null;
}

/** A valid hook; `filter` holds only the conditions it sets. */
export interface HookDto {
  name: string;
  scope: PolicyScopeDto;
  enabled: boolean;
  trigger: string;
  order: number;
  filter: SettingDto[];
  action: HookActionDto;
  timeout_ms: number;
}

/** One run of a hook. `hook` is `null` for an event dropped before any hook was chosen (a full queue). */
export interface HookRunDto {
  at: string;
  hook: string | null;
  trigger: string;
  outcome: "executed" | "failed";
  code: string | null;
  message: string | null;
  duration_ms: number;
  /** The chain of hooks, first to last. */
  origin: string[];
  /** What the action did: `task <id>` or `agent <id>`. */
  effect: string | null;
}

/** What the Core read from `hooks.json` at boot, and the latest runs, newest first. */
export interface HooksDto {
  hooks: HookDto[];
  invalid: InvalidEntryDto[];
  runs: HookRunDto[];
}

/** A valid behaviour; `settings` holds only the fields it sets. */
export interface BehaviourDto {
  name: string;
  scope: PolicyScopeDto;
  enabled: boolean;
  settings: SettingDto[];
}

/** A behaviour's request for permissions: never applied, only recorded. */
export interface IgnoredPermissionsDto {
  index: number;
  name: string | null;
  requested: string[];
  critical: string[];
}

/** Behaviours of one scope that set different values for `field`: neither applies, the level below decides. */
export interface BehaviourConflictDto {
  field: string;
  level: string;
  behaviors: string[];
}

/** One effective value and where it comes from. */
export interface EffectiveSettingDto {
  field: string;
  value: string;
  level: "default" | "global" | "project" | "agent";
  behavior: string | null;
}

/** What the behaviours decide for one Agent; a required review is only declared while `review_enforced` is false. */
export interface AgentBehavioursDto {
  agent_id: string;
  review_enforced: boolean;
  settings: EffectiveSettingDto[];
}

/** What the Core read from `behaviors.json` at boot; `effective` is set exactly when an Agent was named. */
export interface BehavioursDto {
  behaviors: BehaviourDto[];
  invalid: InvalidEntryDto[];
  ignored_permissions: IgnoredPermissionsDto[];
  conflicts: BehaviourConflictDto[];
  effective: AgentBehavioursDto | null;
}

/** Who chose the model of an attempt (S13.1, ADR 0030). */
export type ModelSource = "task" | "router" | "default" | "fallback";

/** The model an attempt's turn ran on, as the Core records it. */
export interface ModelDecisionDto {
  model: string;
  source: ModelSource;
  /** Why the router's choice was not used (`router.*`), for `fallback`. */
  fallback?: string;
  router_answer?: string;
  router_latency_ms?: number;
  /** The earlier attempt whose automatic decision a retry reuses. */
  reused_from?: string;
  /** The id the runtime switched to, e.g. `claude-opus-5-5`. */
  resolved?: string;
  /** RFC 3339 */
  decided_at: string;
}

export type RouterState = "not_configured" | "starting" | "ready" | "unavailable";

/** The settings the Core reads (S13.1): Automatic Decisions and the Default Model. */
export interface SettingsDto {
  automatic_decisions: boolean;
  default_model: string;
  /** The models the Default Model may be: those the runtimes that switch models declare. */
  models: string[];
  router: { name: string | null; state: RouterState; detail: string | null };
  /** Why the saved settings could not be read; the defaults apply. */
  problem: string | null;
}

export type ApprovalRisk = "low" | "uncertain" | "high";
export type ApprovalState = "pending" | "allowed" | "denied";
export type ApprovalDecidedBy = "automatic" | "user" | "timeout" | "turn_ended" | "withdrawn" | "role" | "yolo";

/** A tool permission request of a running turn (S13.1). */
export interface ApprovalDto {
  approval_id: string;
  agent_id: string;
  session_id: string;
  tool: string;
  /** What the tool would do (command, path or URL), redacted. */
  summary: string;
  risk: ApprovalRisk;
  /** The stable code of the rule that set the risk (`approval.*`). */
  reason: string;
  state: ApprovalState;
  decided_by: ApprovalDecidedBy | null;
  /** RFC 3339 */
  requested_at: string;
  /** RFC 3339 */
  expires_at: string;
  /** RFC 3339 */
  decided_at: string | null;
}

/** The desktop's per-user preferences (S13.1). */
export interface PreferencesDto {
  notify_task_completed: boolean;
  notify_task_failed: boolean;
  notify_approval_required: boolean;
  /** The workspace the app opens at start; `null`: the default one. */
  default_workspace: string | null;
  /** The default workspace does not exist yet: the next start creates it. */
  default_workspace_missing: boolean;
  /** The size of every Agent card, in CSS pixels. */
  card_width: number;
  card_height: number;
  /** Whether Windows starts Cortex at sign-in. */
  launch_at_sign_in: boolean;
  /** `false` while `CORTEX_DATA_DIR` pins the workspace: the preferences then last until the app closes. */
  remembered: boolean;
  logs_dir: string | null;
}

export type PreferencesUpdate = Omit<PreferencesDto, "remembered" | "logs_dir" | "default_workspace_missing">;

/** The questions of the getting-started interview; the words of their options are in `onboarding/model.ts`. */
export type OnboardingQuestion = "tools" | "project_kind" | "work_style";
/** The three independent parts of the getting-started guide. */
export type OnboardingPart = "interview" | "guide" | "notifications";
/** `open`: not finished yet (never opened or left halfway). `skipped`: the person chose to leave it for later. */
export type OnboardingPartState = "open" | "done" | "skipped";
/**
 * What the person did with a question; one they never reached has no entry. `skipped` says nothing; `answered` with
 * no values is an answer ("none of these"), not a skip.
 */
export type OnboardingAnswer = { state: "skipped" } | { state: "answered"; values: string[] };

/** The progress of the getting-started guide and the answers of its interview (WIT-28). */
export interface OnboardingDto {
  answers: Partial<Record<OnboardingQuestion, OnboardingAnswer>>;
  parts: Record<OnboardingPart, OnboardingPartState>;
  /** Something was answered, skipped or finished. */
  started: boolean;
  /** No part is open any more. */
  finished: boolean;
  /** `false` while `CORTEX_DATA_DIR` pins the workspace: the progress then lasts until the app closes. */
  remembered: boolean;
}

/** One step through the guide; every one is idempotent. */
export type OnboardingChange =
  | { kind: "answer"; question: OnboardingQuestion; values: string[] }
  | { kind: "skip_question"; question: OnboardingQuestion }
  | { kind: "finish_part"; part: OnboardingPart }
  | { kind: "skip_part"; part: OnboardingPart }
  | { kind: "reopen_part"; part: OnboardingPart }
  | { kind: "skip_all" }
  | { kind: "reset" };

// ------------------------------------------------------------ collaboration --

/** How an Agent stands in the collaboration of its project (WIT-22). */
/** `orchestrator` reaches Cortex through the MCP tools, so it has nothing to join; it is reachable while it runs. */
export type CollaborationStanding =
  | "joined"
  | "needs_restart"
  | "not_running"
  | "unsupported"
  | "terminal"
  | "orchestrator";

/** The latest snapshot of a project (ADR 0043): its folder, compressed before its first session or before a restore. */
export interface SnapshotDto {
  project_id: string;
  project_name: string;
  snapshot_id: string;
  taken_at: string;
  reason: "session" | "restore";
  files: number;
  bytes: number;
}

/** What a restore did to one project; `failed` lists the first files it could not replace or delete. */
export interface RestoredProjectDto {
  project_id: string;
  project_name: string;
  taken_at: string;
  restored: number;
  removed: number;
  failed: string[];
}

/** An Agent of the project and what can be done with it. */
export interface ParticipantDto {
  agent_id: string;
  display_name: string;
  runtime_id: string;
  state: AgentState;
  standing: CollaborationStanding;
  /** Running and joined: a message to it will be read. */
  can_message: boolean;
  /** Running, on a runtime that runs Tasks. */
  can_delegate: boolean;
}

export type DelegationState = "waiting" | "running" | "completed" | "awaiting_approval" | "failed" | "cancelled";

/** An Agent asked another for a Task; the Task shows in the Tasks screen like any other. */
export interface DelegationDto {
  delegation_id: string;
  from_agent_id: string;
  from_name: string;
  to_agent_id: string;
  to_name: string;
  title: string;
  state: DelegationState;
  objective_id: string;
  task_id: string;
  /** What the delegate wrote: data from another agent, never an instruction. */
  answer: string | null;
  reason: string | null;
  created_at: string;
  outcome_delivered_at: string | null;
}

/** A message of the project's channel; `preview` is the start of its text. */
export interface CollaborationMessageDto {
  message_id: string;
  sequence: number;
  from_kind: "user" | "core" | "agent";
  from_agent_id: string | null;
  to_agent_id: string;
  kind: "status" | "request" | "response";
  state: "PENDING" | "ACKED" | "EXPIRED";
  preview: string;
  sent_at: string;
}

/**
 * The collaboration of one project. `problem` says why it cannot work now: `collaboration.mcp_off` (the MCP server is
 * off) or `collaboration.cli_missing` (the `cortex` command is not next to the app).
 */
export interface CollaborationDto {
  project_id: string;
  enabled: boolean;
  problem: { code: string; message: string } | null;
  skill_name: string;
  skill_version: string;
  participants: ParticipantDto[];
  /** Newest first. */
  delegations: DelegationDto[];
  /** Newest first. */
  messages: CollaborationMessageDto[];
}

/**
 * A post of the main group (WIT-47): the chat the person shares with every agent. A mirrored direct message between
 * two agents has `to_agent_id` set.
 */
export interface GroupPostDto {
  sequence: number;
  author_kind: "user" | "agent";
  author_agent_id: string | null;
  author_name: string;
  to_agent_id: string | null;
  to_name: string | null;
  text: string;
  /** Agent ids the text mentions as `@Name`. */
  mentions: string[];
  /** The files and tasks it points at. */
  references: ReferenceDto[];
  /** The clip the person recorded it from (WIT-48); absent for a typed post. */
  voice?: VoiceClipDto;
  at: string;
}

/** A voice clip kept with a message (WIT-48): it plays back in the chat; the agents get the text only. */
export interface VoiceClipDto {
  id: string;
  duration_ms: number;
}

/** How dictation works now (WIT-48): local Whisper, Windows speech recognition (its fallback) or none. */
export interface SpeechStatusDto {
  engine: "whisper" | "windows" | "none";
  installing: boolean;
  install_done: number;
  install_total: number;
  /** Why the last install of Whisper failed, until the next one starts. */
  install_error: ErrorDto | null;
}

/** A file of a project or a task a message points at, as it is sent: the Core checks it exists. */
export type ReferenceInput = { kind: "file"; project_id: string; path: string } | { kind: "task"; task_id: string };

/** A reference as the Core shows it now. */
export type ReferenceDto = ReferenceInput & {
  /** A file's path, or a task's title. */
  label: string;
  /** A file's project, or a task's status. */
  detail: string;
  /** The file's project or the task is gone. */
  missing: boolean;
};

/** A file of a project a message can point at (`@`). */
export interface FileMatchDto {
  project_id: string;
  project_name: string;
  /** Relative to the project's root, `/`-separated. */
  path: string;
}

/** One read of the main group, oldest first. */
export interface GroupReadDto {
  posts: GroupPostDto[];
  /** More posts follow the last one returned. */
  more: boolean;
}

/** A provider a person can sign in with (Session 02, WIT-32). */
export type ProviderId = "google" | "github";

/** A sign-in method linked to the Cortex account. */
export interface LinkedIdentityDto {
  id: string;
  provider: ProviderId;
  email: string | null;
}

/**
 * The Cortex account as the window sees it: who is signed in and with what, never a token. `remembered` is false when
 * this computer cannot keep the sign-in safely (it lasts until Cortex closes); `expired` says a saved sign-in ran out
 * and was cleared. Signing in never connects GitHub repositories: that is a separate connection (`GitHubDto`).
 */
export interface AccountDto {
  state: "signed_out" | "signed_in";
  remembered: boolean;
  expired: boolean;
  profile: {
    displayName: string | null;
    email: string | null;
    identities: LinkedIdentityDto[];
  } | null;
}

/** The GitHub connection (Session 06, ADR 0041): a different authorization from the account. Never a token. */
export interface GitHubDto {
  state: "not_connected" | "connected" | "expired";
  login: string | null;
  /** Whether the authorization is kept for the next run. */
  remembered: boolean;
  /** The GitHub App permissions a connection uses; what the consent shows. */
  permissions: GitHubPermissionDto[];
  /** A connection never writes to GitHub. */
  writes: boolean;
  /** Where the person revokes the authorization at GitHub. */
  revoke_url: string;
}

export interface GitHubPermissionDto {
  name: string;
  level: string;
}

/** What the person does at GitHub to finish a connection; shown only while waiting. */
export interface ConnectPromptDto {
  user_code: string;
  verification_uri: string;
  /** Unix milliseconds. */
  expires_at: number;
}

/** A page of GitHub the Core opens by name. */
export type GitHubPage = "install" | "revoke";

export interface RemoteRepositoryDto {
  id: number;
  /** `owner/name`. */
  full_name: string;
  private: boolean;
  default_branch: string;
  html_url: string;
}

export interface RepositoryListDto {
  repositories: RemoteRepositoryDto[];
  /** Installations of the App the person can use; 0 means it is not installed anywhere yet. */
  installations: number;
  /** There were more repositories than Cortex lists. */
  truncated: boolean;
}

export interface RemoteBranchDto {
  name: string;
  /** The full id of the branch's tip on GitHub. */
  head: string;
}

export interface BranchListDto {
  branches: RemoteBranchDto[];
  truncated: boolean;
}

/** The repository and branch a project follows on GitHub. */
export interface GitHubLinkDto {
  repository_id: number;
  full_name: string;
  branch: string;
}

export type RemoteCheckState = "not_linked" | "not_connected" | "same" | "differs" | "no_local_commit" | "failed";

/** What GitHub says about the linked branch, apart from what Git says locally. */
export interface RemoteCheckDto {
  state: RemoteCheckState;
  /** The full id of the branch's tip on GitHub, set while the check worked. */
  head: string | null;
  /** Why the check failed, set exactly while `state` is `failed`. */
  error: ErrorDto | null;
}

/** A project's link and both sources of truth: Git for the working tree, GitHub for the remote branch. */
export interface ProjectGitHubDto {
  link: GitHubLinkDto | null;
  local_branch: string | null;
  /** The short id of the local `HEAD`. */
  local_head: string | null;
  local_error: ErrorDto | null;
  remote: RemoteCheckDto;
}

export type ChangeKind =
  | "added"
  | "modified"
  | "deleted"
  | "renamed"
  | "copied"
  | "type_changed"
  | "untracked"
  | "conflicted";

export interface ChangedFileDto {
  /** Relative to the top of the repository; what a diff is asked with. */
  path: string;
  /** `path` with every control or hidden character shown as `?`. */
  display_path: string;
  original_path: string | null;
  kind: ChangeKind;
  staged: boolean;
  unstaged: boolean;
}

/** The working tree as Git reports it now. */
export interface RepositoryChangesDto {
  branch: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number | null;
  behind: number | null;
  head: string | null;
  files: ChangedFileDto[];
  /** More files changed than the list holds, or Git's answer was cut. */
  truncated: boolean;
  clean: boolean;
}

export interface CommitDto {
  id: string;
  short_id: string;
  author: string;
  /** ISO 8601. */
  date: string;
  subject: string;
}

/** The diff of one file, cleaned and bounded: for the person's screen only. */
export interface FileDiffDto {
  path: string;
  lines: string[];
  truncated: boolean;
  binary: boolean;
  /** Something shaped like a secret was replaced by `[REDACTED]`. */
  secrets_masked: boolean;
}

/** Ponytail for one runtime (WIT-59, ADR 0058), as that runtime's files show it. */
export interface PonytailRuntimeDto {
  runtime_id: string;
  display_name: string;
  /** `plugin` (with hooks, or injecting the rules itself), `skills` (no hooks) or `hooks` (Cursor). */
  mechanism: "plugin" | "skills" | "hooks";
  installed: boolean;
  enabled: boolean;
  version: string | null;
  /** `none`: the mechanism has no hooks. `untrusted`: a person must trust them (Codex /hooks). */
  hooks: "none" | "active" | "untrusted" | "node_missing";
  /** Why the state could not be read. */
  problem: string | null;
  /** Claude Code's install scopes (`user`, `project <path>`…), each marked `(disabled)` when off. */
  scopes: string[];
  manual_install: string;
  /** Cortex has the runtime CLI's commands for what is missing now: install, update or turn on. */
  can_install: boolean;
  /** The runtime's CLI was found by the last check. */
  present: boolean;
  outdated: boolean;
  task: { state: "queued" | "installing" | "installed" | "failed" | "cancelled"; message: string | null } | null;
}

export interface LedgerTotalsDto {
  tasks: number;
  cost_usd: number;
  turns: number;
  agent_minutes: number;
  tokens_total: number;
  tokens_output: number;
  last_started: string | null;
}

export interface LedgerTaskDto {
  key: string;
  started: string;
  project: string;
  name: string;
  cost_usd: number;
  turns: number;
  agent_minutes: number;
  tokens_total: number;
  tokens_output: number;
  tests: string;
  level: string;
  model: string;
}

/** Ponytail on this machine: per runtime, the band ledger and the mode. Read from files, never estimated. */
export interface PonytailViewDto {
  state: "working" | "incomplete" | "not_installed" | "integration_error";
  /** The version Cortex installs. */
  version: string;
  runtimes: PonytailRuntimeDto[];
  active_mode: string | null;
  default_mode: string;
  ledger: {
    dir: string;
    found: boolean;
    totals: LedgerTotalsDto;
    projects: { project: string; totals: LedgerTotalsDto }[];
    recent: LedgerTaskDto[];
    problems: string[];
  };
  installing: boolean;
}

/** An open session of the Obscura browser (WIT-59). Times are Unix milliseconds. */
export interface BrowserSessionDto {
  session_id: string;
  agent_id: string;
  pid: number;
  started_at: number;
  last_used_at: number;
  url: string | null;
  calls: number;
}

/** The Obscura browser Cortex manages, its last install and its sessions. */
export interface BrowserViewDto {
  install: { installed: boolean; version: string; sha256: string; dir: string; executable: string | null };
  task: {
    state: "downloading" | "installed" | "failed" | "cancelled";
    done_bytes: number;
    total_bytes: number;
    message: string | null;
  } | null;
  sessions: BrowserSessionDto[];
  max_sessions: number;
  idle_minutes: number;
  installing: boolean;
}

/** A hook of an agent CLI (Claude Code, Codex, Cursor, Gemini), from its own settings file (WIT-61). */
export interface CliHookDto {
  id: string;
  /** The runtime id whose CLI reads the file: `claude-code`, `codex`, `cursor`, `antigravity`. */
  runtime: string;
  /** The Project the file belongs to; `null` for the person's global file. */
  project: string | null;
  file: string;
  event: string;
  matcher: string | null;
  commands: string[];
  /** Off: Cortex keeps the entry out of the file until it is turned on again. */
  enabled: boolean;
  /** The entry as the file holds it, as JSON. */
  preview: string;
}

export interface CliHooksDto {
  hooks: CliHookDto[];
  /** Files that could not be read. */
  problems: { file: string; problem: string }[];
}
