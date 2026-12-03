import type { CortexClient } from "../api/client";
import { ORCHESTRATOR_ROLE_CAPABILITY } from "../api/types";
import type {
  AccountDto,
  BrowserViewDto,
  PonytailRuntimeDto,
  PonytailViewDto,
  AgentMessageDto,
  AgentPairDto,
  CodeGraphDto,
  AgentBehavioursDto,
  GroupPostDto,
  SpeechStatusDto,
  VoiceClipDto,
  FileMatchDto,
  ReferenceDto,
  ReferenceInput,
  GroupReadDto,
  AgentRole,
  ApprovalDto,
  BranchListDto,
  CommitDto,
  ConnectPromptDto,
  FileDiffDto,
  GitHubDto,
  GitHubLinkDto,
  GitHubPage,
  ProjectGitHubDto,
  RepositoryChangesDto,
  RepositoryListDto,
  PreferencesDto,
  PreferencesUpdate,
  SettingsDto,
  AgentDto,
  AgentSkillsDto,
  AgentWorkDto,
  BehavioursDto,
  CliHooksDto,
  CollaborationDto,
  HooksDto,
  AgentState,
  ConnectedClientDto,
  CoreStatusDto,
  CortexEventDto,
  AttemptDto,
  DecisionDto,
  FlowDto,
  PausePolicy,
  CreateAgentRequest,
  CreateObjectiveRequest,
  ConversationDto,
  CreateProjectRequest,
  EffectiveSkillDto,
  ErrorDto,
  InstructionDto,
  InteractionMode,
  InvalidSkillDto,
  ObjectiveDto,
  ObjectiveStatus,
  OnboardingChange,
  OnboardingDto,
  OutputLineDto,
  OutputSliceDto,
  PendingAuthorizationDto,
  ProcessDto,
  ProjectDto,
  ProjectInsightsDto,
  ProviderId,
  RepositoryDto,
  RuntimeDto,
  RuntimeInstallTaskDto,
  RuntimeSetupDto,
  RuntimeSetupItemDto,
  SkillConflictDto,
  SkillDto,
  SnapshotDto,
  SkillsDto,
  TaskDto,
  VerificationDto,
  TerminalInfoDto,
  TerminalSliceDto,
  UpdateAgentRequest,
  UsageDto,
  CliAccountDto,
  CliAccountSettingsDto,
  CliAccountsDto,
  WorkspaceSwitchDto,
  WorkspacesDto,
} from "../api/types";

let clock = 0;
/** Strictly increasing RFC 3339 instants. */
export function tick(): string {
  clock += 1;
  return new Date(Date.UTC(2026, 9, 4, 12, 0, 0) + clock * 1000).toISOString();
}

/** A signed-in account of a CLI, with nothing read of its quota yet. */
export function fakeCliAccount(
  accountId: string,
  runtimeId: string,
  label: string,
  overrides: Partial<CliAccountDto> = {},
): CliAccountDto {
  return {
    account_id: accountId,
    runtime_id: runtimeId,
    label,
    default_login: false,
    enabled: true,
    auth_state: "signed_in",
    email: null,
    plan: null,
    windows: [],
    resets_at: null,
    checked_at: null,
    quota_error: null,
    unavailable_reason: null,
    selected: false,
    next: false,
    agent_ids: [],
    pinned_agent_ids: [],
    ...overrides,
  };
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

/** A Git repository on `main` with one commit and nothing to commit; the override changes what differs. */
export function makeRepository(overrides: Partial<RepositoryDto> = {}): RepositoryDto {
  return {
    state: "found",
    reason: null,
    branch: "main",
    detached: false,
    head: "a1b2c3d",
    top_level: null,
    subfolder: false,
    linked_worktree: false,
    changes: { staged: 0, modified: 0, untracked: 0, conflicted: 0, partial: false, clean: true },
    ...overrides,
  };
}

let instructionCounter = 0;
/** An instruction file at the top of the project that nobody has reviewed; the fingerprint grows with each one made. */
export function makeInstruction(overrides: Partial<InstructionDto> = {}): InstructionDto {
  instructionCounter += 1;
  return {
    path: "AGENTS.md",
    format: "agents_md",
    format_label: "AGENTS.md",
    folder: "",
    bytes: 1200,
    fingerprint: `instruction-fp-${instructionCounter}`,
    preview: "Run the tests before you finish.",
    secret_like: false,
    hidden_characters: false,
    state: "pending",
    problem: null,
    problem_text: null,
    ...overrides,
  };
}

/** The look at a readable Git folder that holds nothing else (`FakeCore.inspectProject` counts the agents itself). */
export function makeInsights(project: ProjectDto, overrides: Partial<ProjectInsightsDto> = {}): ProjectInsightsDto {
  return {
    project,
    access: "readable",
    access_reason: null,
    repository: makeRepository(),
    stack: [],
    instructions: [],
    skipped: [],
    isolation_blocker: null,
    runtimes: [{ runtime_id: "claude-code", name: "Claude Code", takes_instructions: true }],
    agents: 0,
    scanned_at: tick(),
    limits: { scan_depth: 4, scan_folders: 200, instruction_files: 12, instruction_kib: 64, delivered_instructions: 4 },
    ...overrides,
  };
}

/** What the Core reports for an Agent that has not worked yet. */
export function makeWork(overrides: Partial<AgentWorkDto> = {}): AgentWorkDto {
  return {
    revision: 0,
    turn: "idle",
    phase: null,
    progress: null,
    session_id: null,
    execution_id: null,
    task_id: null,
    updated_at: null,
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
    role: "worker",
    state: "CREATED",
    created_at: stamp,
    updated_at: stamp,
    last_failure: null,
    current_execution_id: null,
    work: makeWork(),
    terminal_prompt: null,
    ...overrides,
  };
}

let taskCounter = 0;
/** A Task the dispatcher has not handed to any Agent yet. */
export function makeTask(overrides: Partial<TaskDto> = {}): TaskDto {
  taskCounter += 1;
  return {
    task_id: `task-${taskCounter}`,
    objective_id: "objective-1",
    title: `Task ${taskCounter}`,
    description: `Do task ${taskCounter}`,
    type: "implementation",
    status: "READY",
    priority: "normal",
    dependencies: [],
    requirements: [],
    outputs: [],
    paths: [],
    timeout_secs: null,
    model: null,
    assigned_agent_id: null,
    max_retries: 1,
    attempts: [],
    result: null,
    waiting: null,
    cause: null,
    not_before: null,
    created_at: tick(),
    started_at: null,
    finished_at: null,
    decisions: [],
    reassignments: [],
    integration: null,
    ...overrides,
  };
}

/** One attempt of a Task: it runs (`outcome: null`) unless the override says how it ended. */
export function makeAttempt(agentId: string, overrides: Partial<AttemptDto> = {}): AttemptDto {
  return {
    execution_id: `execution-${taskCounter}-${agentId.slice(-4)}`,
    attempt_number: 1,
    agent_id: agentId,
    runtime_id: "claude-code",
    session_id: "session-1",
    process_refs: [],
    started_at: tick(),
    finished_at: null,
    outcome: null,
    cause: null,
    failure_class: null,
    routing: null,
    verification: null,
    model: null,
    handoff: null,
    workspace: null,
    ...overrides,
  };
}

/** The record of a check that ran `npm test` and got exit code 1; the override changes what differs. */
export function makeVerification(overrides: Partial<VerificationDto> = {}): VerificationDto {
  return {
    status: "FAILED",
    spec: { command: ["npm", "test"], expected_exit_code: 0, timeout_secs: 120, env_allow: [], fingerprint: "f1" },
    candidate_result: { text: "I changed slug.js", truncated: false },
    duration_ms: 1900,
    exit_code: 1,
    stdout: null,
    stderr: { text: "AssertionError: 'ação-rápida' == 'acao-rapida'", truncated: false, total_bytes: 44 },
    cause: null,
    ...overrides,
  };
}

/** What a cancellation leaves on a Task. */
const CANCELLED: Partial<TaskDto> = {
  status: "CANCELLED",
  waiting: null,
  cause: { code: "task.cancelled", message: "Cancelled by the user" },
};

/** The flow of an Objective nobody controlled, or the one `overrides` describe. */
export function makeFlow(overrides: Partial<FlowDto> = {}): FlowDto {
  return { state: "RUNNING", generation: 0, policy: null, reason: null, decided_by: null, changed_at: null, ...overrides };
}

/** The Objective's status as the Core derives it from its Tasks and its flow (a pause only shows while a Task is open). */
export function objectiveStatus(tasks: TaskDto[], paused = false): ObjectiveStatus {
  const open = tasks.some((task) => task.status === "CREATED" || task.status === "READY" || task.status === "RUNNING");
  const moving = tasks.some((task) => task.status === "READY" || task.status === "RUNNING");
  if (paused && (open || tasks.some((task) => task.status === "BLOCKED"))) return "PAUSED";
  if (!moving && tasks.some((task) => task.status === "BLOCKED")) return "BLOCKED";
  if (open) {
    return "RUNNING";
  }
  if (tasks.some((task) => task.status === "FAILED")) return "FAILED";
  return tasks.some((task) => task.status === "CANCELLED") ? "CANCELLED" : "COMPLETED";
}

let objectiveCounter = 0;
/** An Objective whose Tasks carry its id; its status follows them. */
export function makeObjective(tasks: Partial<TaskDto>[], overrides: Partial<ObjectiveDto> = {}): ObjectiveDto {
  objectiveCounter += 1;
  const objective_id = overrides.objective_id ?? `objective-${objectiveCounter}`;
  const made = tasks.map((task) => makeTask({ ...task, objective_id }));
  return {
    objective_id,
    project_id: "project-1",
    conversation_id: "conversation-1",
    title: `Objective ${objectiveCounter}`,
    status: objectiveStatus(made),
    flow: makeFlow(),
    created_at: tick(),
    tasks: made,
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

let pendingCounter = 0;
/** The code the browser page shows for any request without one of its own in `FakeCore.browserCodes`. */
export const BROWSER_CODE = "K7MP-4XQ2";

/** An authorization request that has five minutes left; the secret id grows with each one made. It has no code: the window never gets it. */
export function makePending(overrides: Partial<PendingAuthorizationDto> = {}): PendingAuthorizationDto {
  pendingCounter += 1;
  return {
    request_id: `request-secret-${pendingCounter}`,
    client_id: `client-${pendingCounter}`,
    client_name: "ChatGPT",
    redirect_host: "chatgpt.com",
    requested_at: new Date().toISOString(),
    expires_at: new Date(Date.now() + 5 * 60_000).toISOString(),
    ...overrides,
  };
}

let connectedCounter = 0;
export function makeConnectedClient(overrides: Partial<ConnectedClientDto> = {}): ConnectedClientDto {
  connectedCounter += 1;
  return {
    client_id: `connected-${connectedCounter}`,
    client_name: "ChatGPT",
    redirect_hosts: ["chatgpt.com"],
    authorized_at: tick(),
    ...overrides,
  };
}

let skillCounter = 0;
/** A valid global skill the user has not enabled; the id follows the folder name, which grows with each one made. */
export function makeSkill(overrides: Partial<SkillDto> = {}): SkillDto {
  skillCounter += 1;
  return {
    skill_id: `global/skill-${skillCounter}`,
    fingerprint: `fp-${skillCounter}`,
    name: `skill-${skillCounter}`,
    version: "1.0.0",
    description: "Guidance for the agent",
    scope: { kind: "global", target: null },
    origin: { kind: "global", project_id: null },
    runtimes: [],
    content_path: `C:/skills/skill-${skillCounter}/SKILL.md`,
    state: "enabled",
    approved_version: null,
    ...overrides,
  };
}

/** One line of an Agent's effective set. */
export function makeEffectiveSkill(skill: SkillDto, overrides: Partial<EffectiveSkillDto> = {}): EffectiveSkillDto {
  return {
    skill_id: skill.skill_id,
    name: skill.name,
    version: skill.version,
    scope: skill.scope,
    status: "delivered",
    related_skill_ids: [],
    ...overrides,
  };
}

/** The CLIs of the production runtimes with their official installers, as the Core lists them. */
const INSTALLS: Record<string, Pick<RuntimeSetupItemDto, "display_name" | "install" | "sign_in_command">> = {
  "claude-code": {
    display_name: "Claude Code",
    install: {
      method: "winget",
      source: "winget package Anthropic.ClaudeCode",
      manual_command: "winget install --id Anthropic.ClaudeCode -e",
      docs_url: "https://docs.claude.com/en/docs/claude-code/setup",
    },
    sign_in_command: "claude auth login",
  },
  codex: {
    display_name: "Codex",
    install: {
      method: "vendor_installer",
      source: "official installer script of OpenAI",
      manual_command: "irm https://example.test/codex/install.ps1 | iex",
      docs_url: "https://example.test/codex",
    },
    sign_in_command: "codex login",
  },
  opencode: {
    display_name: "OpenCode",
    install: {
      method: "npm",
      source: "npm package opencode-ai",
      manual_command: "npm install -g opencode-ai",
      docs_url: "https://example.test/opencode",
    },
    sign_in_command: "opencode auth login",
  },
};

/** A CLI the check did not find, which Cortex may install; `runtime_id` picks the name and installer of a known one. */
export function makeSetupItem(overrides: Partial<RuntimeSetupItemDto> = {}): RuntimeSetupItemDto {
  const runtime_id = overrides.runtime_id ?? "claude-code";
  const known = INSTALLS[runtime_id] ?? { display_name: runtime_id, install: null, sign_in_command: null };
  return {
    runtime_id,
    ...known,
    status: "not_installed",
    checking: false,
    checked_at: tick(),
    executable: null,
    version: null,
    message: "The command was not found on PATH",
    remediation: null,
    can_install: true,
    sign_in_required: false,
    task: null,
    ...overrides,
  };
}

/** The part of an install job for one CLI; it runs (`ended_at: null`) unless its state is a result. */
export function makeInstallTask(
  state: RuntimeInstallTaskDto["state"],
  overrides: Partial<RuntimeInstallTaskDto> = {},
): RuntimeInstallTaskDto {
  const ended = ["installed", "already_installed", "failed", "cancelled"].includes(state);
  return { state, message: null, remediation: null, started_at: tick(), ended_at: ended ? tick() : null, ...overrides };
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

/** The account as `accountStatus` answers before anyone signs in. */
export function signedOutAccount(overrides: Partial<AccountDto> = {}): AccountDto {
  return { state: "signed_out", remembered: true, expired: false, profile: null, ...overrides };
}

/** An account signed in with one method per provider given, in that order. */
export function signedInAccount(providers: ProviderId[] = ["google"], overrides: Partial<AccountDto> = {}): AccountDto {
  return {
    state: "signed_in",
    remembered: true,
    expired: false,
    profile: {
      displayName: "Ada Tester",
      email: "ada@example.test",
      identities: providers.map((provider) => ({ id: `identity-${provider}`, provider, email: "ada@example.test" })),
    },
    ...overrides,
  };
}

/** The GitHub connection as `githubStatus` answers before anyone connects. */
export function notConnectedGitHub(overrides: Partial<GitHubDto> = {}): GitHubDto {
  return {
    state: "not_connected",
    login: null,
    remembered: true,
    permissions: [{ name: "metadata", level: "read" }],
    writes: false,
    revoke_url: "https://github.com/settings/apps/authorizations",
    ...overrides,
  };
}

export function connectedGitHub(overrides: Partial<GitHubDto> = {}): GitHubDto {
  return notConnectedGitHub({ state: "connected", login: "ada-gh", ...overrides });
}

/** A clean working tree on `main`, as `repositoryChanges` answers by default. */
export function makeChanges(overrides: Partial<RepositoryChangesDto> = {}): RepositoryChangesDto {
  return {
    branch: "main",
    detached: false,
    upstream: null,
    ahead: null,
    behind: null,
    head: "a1b2c3d",
    files: [],
    truncated: false,
    clean: true,
    ...overrides,
  };
}

/** The look at a project with no link: Git's side only. */
export function makeProjectGitHub(overrides: Partial<ProjectGitHubDto> = {}): ProjectGitHubDto {
  return {
    link: null,
    local_branch: "main",
    local_head: "a1b2c3d",
    local_error: null,
    remote: { state: "not_linked", head: null, error: null },
    ...overrides,
  };
}

/**
 * In-memory stand-in for the Core behind `CortexClient`. Tests script it by
 * assigning methods and by calling `transition`/`emit`, which is how the real
 * Core reports state: an event, then a `get_agent` answered with the snapshot.
 */
/** One runtime's Ponytail as a fake page shows it (WIT-59). */
export function ponytailRuntime(runtime_id: string, display_name: string, overrides: Partial<PonytailRuntimeDto> = {}): PonytailRuntimeDto {
  return {
    runtime_id,
    display_name,
    mechanism: "plugin",
    installed: false,
    enabled: false,
    version: null,
    hooks: "none",
    problem: null,
    scopes: [],
    manual_install: `${runtime_id} plugin add ponytail`,
    can_install: true,
    present: true,
    outdated: false,
    task: null,
    ...overrides,
  };
}

/** Claude Code working, Codex waiting for its hooks to be trusted, OpenCode without Ponytail, one ledger task. */
export function samplePonytail(): PonytailViewDto {
  const totals = {
    tasks: 1,
    cost_usd: 1.79,
    turns: 8,
    agent_minutes: 15.7,
    tokens_total: 4886029,
    tokens_output: 48927,
    last_started: "2026-11-27 16:26",
  };
  return {
    state: "incomplete",
    version: "5.3.3",
    runtimes: [
      ponytailRuntime("claude-code", "Claude Code", {
        installed: true,
        enabled: true,
        version: "5.3.3",
        hooks: "active",
        scopes: ["user"],
        can_install: false,
      }),
      ponytailRuntime("codex", "Codex", { installed: true, enabled: true, version: "5.3.3", hooks: "untrusted", can_install: false }),
      ponytailRuntime("opencode", "OpenCode"),
    ],
    active_mode: "full",
    default_mode: "full",
    ledger: {
      dir: "C:\\Users\\me\\.config\\ponytail\\band",
      found: true,
      totals,
      projects: [{ project: "C:\\work\\app", totals }],
      recent: [
        {
          key: "t1",
          started: "2026-11-27 16:26",
          project: "C:\\work\\app",
          name: "Fix the login retry",
          cost_usd: 1.79,
          turns: 8,
          agent_minutes: 15.7,
          tokens_total: 4886029,
          tokens_output: 48927,
          tests: "passed",
          level: "full",
          model: "claude-opus-5-5",
        },
      ],
      problems: [],
    },
    installing: false,
  };
}

/** Obscura not installed, no session. */
export function sampleBrowser(): BrowserViewDto {
  return {
    install: {
      installed: false,
      version: "0.2.8",
      sha256: "467bce9ce8b3c8dbc5759b0da3aa22737b6d2ceba50c819bb602093768a54417",
      dir: "C:\\Users\\me\\AppData\\Local\\Cortex\\tools\\obscura\\0.2.8",
      executable: null,
    },
    task: null,
    sessions: [],
    max_sessions: 4,
    idle_minutes: 10,
    installing: false,
  };
}

export class FakeCore implements CortexClient {
  /** Ponytail and the Obscura browser as the pages read them (WIT-59); tests change them directly. */
  ponytail: PonytailViewDto = samplePonytail();
  obscura: BrowserViewDto = sampleBrowser();
  status: CoreStatusDto = {
    version: "0.1.0",
    phase: "READY",
    startup_error: null,
    data_dir: "C:\\Users\\tester\\AppData\\Local\\Cortex",
    data_dir_display: "~\\AppData\\Local\\Cortex",
    mcp: null,
  };
  projects: ProjectDto[] = [];
  /** What the Core lists; the default runtime with the name and hint its adapter declares. */
  runtimes: RuntimeDto[] = [
    {
      runtime_id: "claude-code",
      display_name: "Claude Code",
      model_hint: "Model name or alias passed to Claude Code, e.g. sonnet",
      capabilities: [
        "interactive_terminal",
        "interactive_input",
        "interrupt",
        "streaming",
        "turn_completion",
        // The real adapter hosts an orchestrator (ADR 0035).
        ORCHESTRATOR_ROLE_CAPABILITY,
      ],
      health: "available",
    },
  ];
  agents: AgentDto[] = [];
  processes: ProcessDto[] = [];
  /** The Objectives with their Tasks, oldest first; `updateTask` moves one the way the dispatcher would. */
  objectives: ObjectiveDto[] = [];
  /** Why each Task waited before its Objective was paused, which the resume gives back (the Core decides it afresh). */
  private waitedBeforePause = new Map<string, TaskDto["waiting"]>();
  /** The conversations, oldest first; the last one is the current chat, where new Objectives go. */
  conversations: ConversationDto[] = [{ conversation_id: "conversation-1", created_at: tick() }];
  /** The remote MCP authorization requests waiting for the user, and the clients already approved. */
  pending: PendingAuthorizationDto[] = [];
  /** The code each pending request shows on its browser page, by `request_id`; `BROWSER_CODE` when absent. */
  browserCodes = new Map<string, string>();
  mcpClients: ConnectedClientDto[] = [];
  /** The user token of the MCP surface (SEC-002): off until the user turns it on. */
  localToken = { enabled: false, value: "a".repeat(64) };
  private regenerations = 0;
  /** What the Core finds in the skill folders; `setSkillEnabled` moves the state of a valid one. */
  skills: SkillDto[] = [];
  invalidSkills: InvalidSkillDto[] = [];
  skillConflicts: SkillConflictDto[] = [];
  /** The effective set of each Agent, by Agent id; an Agent without one gets an empty set from a runtime that takes skills. */
  effectiveSkills = new Map<string, AgentSkillsDto>();
  /** What the Core says about the collaboration of a project, by project id; a project without one is off. */
  collaboration = new Map<string, Partial<CollaborationDto>>();
  /** Why turning the collaboration on is refused, when it is (`collaboration.mcp_off`, `collaboration.cli_missing`). */
  collaborationProblem: { code: string; message: string } | null = null;
  /** What the Core read from `hooks.json` at boot, with its latest runs (newest first). */
  hooks: HooksDto = { hooks: [], invalid: [], runs: [] };
  /** What the Core read from `behaviors.json`; `effectiveBehaviours` holds what it decides for each Agent, by id. */
  behaviours: Omit<BehavioursDto, "effective"> = { behaviors: [], invalid: [], ignored_permissions: [], conflicts: [] };
  effectiveBehaviours = new Map<string, AgentBehavioursDto>();
  /** What `usageSnapshot` and `refreshUsage` answer; no CLI unless a test says so. */
  usage: UsageDto = { runtimes: [] };
  /** The accounts of the CLIs; no runtime supports them unless a test says so. */
  cliAccounts: CliAccountsDto = {
    settings: { auto_switch: true, threshold_pct: 90, hysteresis_pct: 10, cooldown_seconds: 300, strategy: "best" },
    runtimes: [],
    accounts: [],
  };
  /** While set, the usage commands reject with it, like a Core that has none. */
  usageProblem: { code: string; message: string } | null = null;
  /** What `runtimeSetup` answers; no CLI and no first run unless a test says so. Tests move it with `updateSetupItem`/`endInstall`. */
  setup: RuntimeSetupDto = { first_run: false, installing: false, runtimes: [] };
  /** What `listWorkspaces` answers; `switchWorkspace` keeps it current. */
  workspaces: WorkspacesDto = { recent: [], remembered: true };
  /** What `pickWorkspaceFolder` answers: the folder the user picks in the native dialog, `null` when they cancel. */
  pickedFolder: string | null = null;
  /** What `pickProjectFolder` answers: the folder the user picks in the native dialog, `null` when they cancel. */
  pickedProjectFolder: string | null = null;
  /** What the Core finds in the folder of each project, by project id; a project without one has a readable folder holding nothing. */
  insights = new Map<string, ProjectInsightsDto>();
  /** The Projects and Agents of the workspaces switched away from, by path, as each one keeps them. */
  private otherWorkspaces = new Map<string, { projects: ProjectDto[]; agents: AgentDto[] }>();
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
  private nextObjective = 1;
  private nextConversation = 1;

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

  /**
   * Moves the work an Agent reports in the Core and announces it like the real one: the event carries the whole
   * snapshot after the change, and the Agent's own `updated_at` does not move.
   */
  reportWork(
    agentId: string,
    event: "agent.phase_changed" | "agent.progress_changed",
    change: Partial<AgentWorkDto>,
  ) {
    const index = this.agents.findIndex((candidate) => candidate.agent_id === agentId);
    const current = this.agents[index];
    if (!current) throw new Error(`unknown agent ${agentId}`);
    const before = current.work;
    const work: AgentWorkDto = { ...before, ...change, revision: before.revision + 1, updated_at: tick() };
    this.agents[index] = { ...current, work };
    const changed = event === "agent.phase_changed";
    this.emit(event, {
      agent_id: agentId,
      session_id: work.session_id ?? "session-test",
      runtime_id: current.runtime_id,
      reason: "test",
      revision: work.revision,
      turn: work.turn,
      phase: work.phase,
      progress: work.progress,
      execution_id: work.execution_id ?? undefined,
      task_id: work.task_id ?? undefined,
      from: changed ? before.phase : before.progress,
      to: changed ? work.phase : work.progress,
    });
  }

  async coreStatus() {
    this.record("coreStatus");
    return this.status;
  }

  async resetConfiguration() {
    this.record("resetConfiguration");
    if (this.status.startup_error?.code !== "config.invalid") {
      throw errorDto("config.reset_refused", "Only a configuration that kept Cortex from starting can be reset");
    }
    this.status = { ...this.status, phase: "READY", startup_error: null };
    return this.status;
  }

  async pickWorkspaceFolder() {
    this.record("pickWorkspaceFolder");
    return this.pickedFolder;
  }

  async listWorkspaces() {
    this.record("listWorkspaces");
    return { ...this.workspaces, recent: this.workspaces.recent.map((workspace) => ({ ...workspace })) };
  }

  /**
   * Moves to `path` like the Core: the workspace left keeps its Projects and Agents (the running ones stopped) and
   * heads the recent list; the target's come back, none for a new one.
   */
  async switchWorkspace(path: string): Promise<WorkspaceSwitchDto> {
    this.record("switchWorkspace", path);
    const previous = { path: this.status.data_dir ?? "", path_display: this.status.data_dir_display ?? "" };
    const stopped = this.agents.map((agent) =>
      agent.state === "STARTING" || agent.state === "READY" || agent.state === "BUSY" || agent.state === "PAUSED"
        ? { ...agent, state: "STOPPED" as const, current_execution_id: null }
        : agent,
    );
    this.otherWorkspaces.set(previous.path, { projects: this.projects, agents: stopped });
    const target = this.otherWorkspaces.get(path);
    this.otherWorkspaces.delete(path);
    this.projects = target?.projects ?? [];
    this.agents = target?.agents ?? [];
    this.workspaces = {
      ...this.workspaces,
      recent: [previous, ...this.workspaces.recent.filter((workspace) => workspace.path !== path)],
    };
    this.status = { ...this.status, data_dir: path, data_dir_display: path };
    return { status: this.status, error: null };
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

  async pickProjectFolder() {
    this.record("pickProjectFolder");
    return this.pickedProjectFolder;
  }

  private projectOf(projectId: string): ProjectDto {
    const project = this.projects.find((candidate) => candidate.project_id === projectId);
    if (!project) throw errorDto("project.not_found", `No project ${projectId}`);
    return project;
  }

  /** The look the Core holds for a project, made on the first need so that a decision about a file sticks. */
  private insightsOf(projectId: string): ProjectInsightsDto {
    const project = this.projectOf(projectId);
    let held = this.insights.get(projectId);
    if (!held) {
      held = makeInsights(project);
      this.insights.set(projectId, held);
    }
    return held;
  }

  /** The messages agents wrote to each other (WIT-58), in sequence order. */
  agentMessages: AgentMessageDto[] = [];

  async listAgentConversations(): Promise<AgentPairDto[]> {
    this.record("listAgentConversations");
    const pairs = new Map<string, AgentPairDto>();
    for (const message of this.agentMessages) {
      const ids = [message.from_agent_id, message.to_agent_id].sort() as [string, string];
      const key = ids.join("|");
      const held = pairs.get(key) ?? { agent_ids: ids, messages: 0, last_at: message.sent_at };
      held.messages += 1;
      if (message.sent_at > held.last_at) held.last_at = message.sent_at;
      pairs.set(key, held);
    }
    return structuredClone([...pairs.values()].sort((a, b) => b.last_at.localeCompare(a.last_at)));
  }

  async readAgentConversation(agentId: string, otherAgentId: string): Promise<AgentMessageDto[]> {
    this.record("readAgentConversation", agentId, otherAgentId);
    const pair = [agentId, otherAgentId];
    return structuredClone(
      this.agentMessages.filter(
        (message) =>
          pair.includes(message.from_agent_id) && pair.includes(message.to_agent_id) && message.from_agent_id !== message.to_agent_id,
      ),
    );
  }

  /** One agent writes to another, as the bus does: stored, then `message.sent`. */
  sendAgentMessage(message: Partial<AgentMessageDto> & Pick<AgentMessageDto, "from_agent_id" | "to_agent_id" | "body">) {
    const sequence = this.agentMessages.length + 1;
    this.agentMessages = [
      ...this.agentMessages,
      {
        message_id: `message-${sequence}`,
        sequence,
        kind: "status",
        topic: "chat",
        task_id: null,
        state: "PENDING",
        sent_at: tick(),
        ...message,
      },
    ];
    this.emit("message.sent", {
      sender: { kind: "agent", agent_id: message.from_agent_id },
      reader_agent_id: message.to_agent_id,
    });
  }

  /** The code graph of each project (WIT-58); a project absent here has none yet. */
  codeGraphs: CodeGraphDto[] = [];

  async listCodeGraphs(): Promise<CodeGraphDto[]> {
    this.record("listCodeGraphs");
    return structuredClone(
      this.projects.map(
        (project) =>
          this.codeGraphs.find((graph) => graph.project_id === project.project_id) ?? {
            project_id: project.project_id,
            state: "missing" as const,
            reason: null,
            updated_at: null,
            started_at: null,
            duration_ms: null,
            nodes: null,
            edges: null,
            corpus_tokens: null,
            query_tokens: null,
            error_code: null,
            error: null,
          },
      ),
    );
  }

  /** Like the Core: the update waits its turn, announced by `graph.status_changed`. */
  async refreshCodeGraph(projectId: string): Promise<CodeGraphDto> {
    this.record("refreshCodeGraph", projectId);
    const held = (await this.listCodeGraphs()).find((graph) => graph.project_id === projectId);
    if (!held) throw errorDto("project.not_found", `No project ${projectId}`);
    const queued: CodeGraphDto = { ...held, state: "queued", reason: "requested" };
    this.codeGraphs = [...this.codeGraphs.filter((graph) => graph.project_id !== projectId), queued];
    this.emit("graph.status_changed", { project_id: projectId, state: "queued" });
    return structuredClone(queued);
  }

  /** Like the Core: every call reads the folder again, and the Agents are those the project has now. */
  async inspectProject(projectId: string): Promise<ProjectInsightsDto> {
    this.record("inspectProject", projectId);
    return structuredClone({
      ...this.insightsOf(projectId),
      project: this.projectOf(projectId),
      agents: this.agents.filter((agent) => agent.project_id === projectId).length,
      scanned_at: tick(),
    });
  }

  /**
   * Like the Core: a file the folder does not hold or that is `unavailable` is refused, and so is including with a
   * fingerprint other than the one listed now; a decision then moves the state (including settles a `changed` file).
   */
  async setProjectInstruction(projectId: string, path: string, include: boolean, fingerprint: string) {
    this.record("setProjectInstruction", projectId, path, include, fingerprint);
    const file = this.insightsOf(projectId).instructions.find((candidate) => candidate.path === path);
    if (!file) throw errorDto("instruction.not_found", `The project has no instruction file at "${path}"`);
    if (file.state === "unavailable") {
      throw errorDto("instruction.unavailable", `"${path}" cannot be given to an Agent. ${file.problem_text ?? ""}`);
    }
    if (include && fingerprint !== file.fingerprint) {
      throw errorDto("instruction.changed_since_listed", `"${path}" changed since it was shown to you`, {
        remediation: "Look at the project again, read the new content, and include it then.",
      });
    }
    file.state = include ? "included" : "excluded";
  }

  /** Like the Core: refused while an Agent belongs to the project; the folder is never touched. */
  async removeProject(projectId: string) {
    this.record("removeProject", projectId);
    const project = this.projectOf(projectId);
    const agents = this.agents.filter((agent) => agent.project_id === projectId).length;
    if (agents > 0) {
      throw errorDto("project.in_use", `Project "${project.name}" still has ${agents} agent${agents === 1 ? "" : "s"}`, {
        remediation: "Remove the project's agents first, then remove the project.",
      });
    }
    this.projects.splice(this.projects.indexOf(project), 1);
    this.insights.delete(projectId);
  }

  async listAgents() {
    this.record("listAgents");
    return this.agents.map((agent) => ({ ...agent }));
  }

  async getAgent(agentId: string) {
    this.record("getAgent", agentId);
    return this.snapshot(agentId);
  }

  /** Like the Core: an orchestrator needs a runtime that declares the role, and the structured mode (ADR 0035). */
  private checkRole(runtimeId: string, role: AgentRole, interaction: InteractionMode) {
    if (role !== "orchestrator") return;
    const runtime = this.runtimes.find((candidate) => candidate.runtime_id === runtimeId);
    if (!runtime?.capabilities.includes(ORCHESTRATOR_ROLE_CAPABILITY)) {
      throw errorDto("runtime.capability_missing", `Runtime "${runtimeId}" does not support \`orchestrator_role\``, {
        remediation: "Use a runtime that declares `orchestrator_role`.",
      });
    }
    if (interaction !== "structured") {
      throw errorDto("agent.orchestrator_needs_structured", "An orchestrator runs in the structured mode only", {
        remediation: "Use the structured interaction mode.",
      });
    }
  }

  async createAgent(request: CreateAgentRequest) {
    this.record("createAgent", request);
    const role = request.role ?? "worker";
    this.checkRole(request.runtime_id, role, request.interaction);
    const agent = makeAgent({
      display_name: request.display_name,
      project_id: request.project_id,
      runtime_id: request.runtime_id,
      config: request.config,
      interaction: request.interaction,
      role,
    });
    this.agents.push(agent);
    this.emit("agent.created", { agent_id: agent.agent_id });
    return { ...agent };
  }

  /** Like the Core: refused while the Agent may have a live session, and for a terminal on a runtime without one. */
  async updateAgentConfig(agentId: string, request: UpdateAgentRequest) {
    this.record("updateAgentConfig", agentId, request);
    const index = this.agents.findIndex((candidate) => candidate.agent_id === agentId);
    const current = this.agents[index];
    if (!current) throw errorDto("agent.not_found", `No agent ${agentId}`);
    const role = request.role ?? current.role;
    if (role === "orchestrator") this.checkRole(current.runtime_id, role, request.interaction);
    else if (request.interaction === "terminal") {
      const runtime = this.runtimes.find((candidate) => candidate.runtime_id === current.runtime_id);
      if (!runtime?.capabilities.includes("interactive_terminal")) {
        throw errorDto("runtime.capability_missing", `Runtime "${current.runtime_id}" has no interactive terminal`, {
          remediation: "Use the structured interaction mode.",
        });
      }
    }
    if (["STARTING", "READY", "BUSY", "PAUSED", "STOPPING"].includes(current.state)) {
      throw errorDto("agent.state_conflict", `Agent ${agentId} is ${current.state}`, {
        remediation: "Stop the agent first.",
      });
    }
    const config = { ...current.config };
    if (request.model === "") delete config.model;
    else if (request.model !== undefined) config.model = request.model;
    this.agents[index] = { ...current, interaction: request.interaction, role, config, updated_at: tick() };
    return this.snapshot(agentId);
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

  /**
   * Like the Core (ADR 0035): only a `READY` structured Agent with no turn running is held; `PAUSED` is idempotent;
   * a terminal Agent cannot be paused; any other state is `agent.state_conflict`.
   */
  async pauseAgent(agentId: string) {
    this.record("pauseAgent", agentId);
    const current = this.snapshot(agentId);
    if (current.interaction === "terminal") {
      throw errorDto("agent.pause_unsupported", "A terminal agent cannot be paused", {
        remediation: "Its CLI takes the keys typed in its terminal; stop the agent instead.",
      });
    }
    if (current.state === "PAUSED") return current;
    if (current.state !== "READY") {
      throw errorDto("agent.state_conflict", `Agent ${agentId} is ${current.state} and cannot be paused`, {
        remediation: "Only a READY agent can be paused.",
      });
    }
    if (current.work.turn === "running") {
      throw errorDto("agent.state_conflict", `Agent ${agentId} is replying and cannot be paused`, {
        remediation: "Pause it once the reply ends, or interrupt the reply first.",
      });
    }
    this.transition(agentId, "PAUSED");
    return this.snapshot(agentId);
  }

  /** Like the Core: `READY` is idempotent, `PAUSED` becomes `READY`, any other state is `agent.state_conflict`. */
  async resumeAgent(agentId: string) {
    this.record("resumeAgent", agentId);
    const current = this.snapshot(agentId);
    if (current.state === "READY") return current;
    if (current.state !== "PAUSED") {
      throw errorDto("agent.state_conflict", `Agent ${agentId} is ${current.state} and cannot be resumed`, {
        remediation: "Only a PAUSED agent can be resumed.",
      });
    }
    this.transition(agentId, "READY");
    return this.snapshot(agentId);
  }

  /** The model names each runtime's list offers: what the Core returns, keyed by runtime id. */
  modelLists: Record<string, string[]> = { "claude-code": ["sonnet", "opus", "haiku", "fable"] };

  /** Like the Core: none for a runtime with no list, and the names of the list otherwise. */
  async listRuntimeModels(runtimeId: string) {
    this.record("listRuntimeModels", runtimeId);
    if (!this.runtimes.some((candidate) => candidate.runtime_id === runtimeId)) {
      throw errorDto("agent.runtime_not_registered", `Runtime "${runtimeId}" is not registered`);
    }
    return [...(this.modelLists[runtimeId] ?? [])];
  }

  /** Like the Core: refused while the Agent may have a live session; the Agent is gone afterwards and the Core announces it. */
  async removeAgent(agentId: string) {
    this.record("removeAgent", agentId);
    const index = this.agents.findIndex((candidate) => candidate.agent_id === agentId);
    const current = this.agents[index];
    if (!current) throw errorDto("agent.not_found", `No agent ${agentId}`);
    if (["STARTING", "READY", "BUSY", "PAUSED", "STOPPING"].includes(current.state)) {
      throw errorDto("agent.state_conflict", `Agent ${agentId} is ${current.state}`, {
        remediation: "Stop the agent first.",
      });
    }
    this.agents.splice(index, 1);
    this.emit("agent.removed", { agent_id: agentId });
  }

  /** Like the Core's restart: stops the Agent if it runs, then starts it again. */
  async restartAgent(agentId: string) {
    this.record("restartAgent", agentId);
    const { state } = this.snapshot(agentId);
    if (state === "STARTING" || state === "READY" || state === "PAUSED") {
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

  async listObjectives() {
    this.record("listObjectives");
    return structuredClone(this.objectives);
  }

  async listConversations() {
    this.record("listConversations");
    return structuredClone(this.conversations);
  }

  /** Like the Core: the new chat is the current one from now on. */
  async createConversation() {
    this.record("createConversation");
    const conversation: ConversationDto = {
      conversation_id: `conversation-new-${this.nextConversation++}`,
      created_at: tick(),
    };
    this.conversations.push(conversation);
    return structuredClone(conversation);
  }

  /** Like the Core: the Tasks come back `CREATED` and the Core announces each one. */
  async createObjective(request: CreateObjectiveRequest) {
    this.record("createObjective", request);
    // Like the Core: a model no runtime can switch to is refused before anything is stored.
    const offered = request.tasks.find((task) => task.model != null && !this.settings.models.includes(task.model));
    if (offered) {
      throw errorDto("validation.invalid_objective", `task "${offered.key}" model "${offered.model}" is not one a runtime can switch to`);
    }
    const objective_id = `objective-new-${this.nextObjective++}`;
    const tasks = request.tasks.map((task) =>
      makeTask({
        objective_id,
        title: task.title,
        description: task.description,
        status: "CREATED",
        assigned_agent_id: task.assigned_agent_id ?? null,
        model: task.model ?? null,
      }),
    );
    const objective: ObjectiveDto = {
      objective_id,
      project_id: request.project_id,
      conversation_id: this.conversations[this.conversations.length - 1].conversation_id,
      title: request.title,
      status: "RUNNING",
      flow: makeFlow(),
      created_at: tick(),
      tasks,
    };
    this.objectives.push(objective);
    for (const task of tasks) this.emit("task.created", { task_id: task.task_id, objective_id });
    return structuredClone(objective);
  }

  /** Cancels the Task (not one that completed or failed, as in the Core) and announces it. */
  async cancelTask(taskId: string) {
    this.record("cancelTask", taskId);
    const task = this.findTask(taskId);
    if (task.status === "COMPLETED" || task.status === "FAILED") {
      throw errorDto("task.state_conflict", `The task already ${task.status === "FAILED" ? "failed" : "completed"}`, {
        remediation: "Nothing to cancel.",
      });
    }
    if (task.status !== "CANCELLED") this.updateTask(taskId, CANCELLED);
    return structuredClone(this.findTask(taskId));
  }

  /** Approves a `BLOCKED` Task (only one blocked by its verification, as in the Core). */
  async approveTask(taskId: string, executionId?: string | null) {
    this.record("approveTask", taskId, executionId);
    const task = this.findTask(taskId);
    if (this.decided(task, "approve", executionId)) return structuredClone(task);
    if (task.status !== "BLOCKED" || !task.cause?.code.startsWith("verification.")) {
      throw errorDto("task.state_conflict", `The task is ${task.status}`, { remediation: "Refresh the task list." });
    }
    this.checkSeen(task, executionId);
    this.updateTask(taskId, {
      status: "COMPLETED",
      cause: null,
      waiting: null,
      decisions: [...task.decisions, this.decision("approve", task)],
    });
    return structuredClone(this.findTask(taskId));
  }

  /** Asks for a new attempt of a `BLOCKED` Task. */
  async retryTask(taskId: string, executionId?: string | null) {
    this.record("retryTask", taskId, executionId);
    const task = this.findTask(taskId);
    if (this.decided(task, "retry", executionId)) return structuredClone(task);
    if (task.status !== "BLOCKED") {
      throw errorDto("task.state_conflict", `The task is ${task.status}`, { remediation: "Refresh the task list." });
    }
    this.checkSeen(task, executionId);
    this.updateTask(taskId, {
      status: "READY",
      cause: { code: "task.retried_by_user", message: "Retried" },
      decisions: [...task.decisions, this.decision("retry", task)],
    });
    return structuredClone(this.findTask(taskId));
  }

  /** The Core's repeat rule: the decision is already recorded for the attempt the person looked at. */
  private decided(task: TaskDto, kind: "approve" | "retry", executionId?: string | null): boolean {
    return !!executionId && task.decisions.some((d) => d.decision === kind && d.execution_id === executionId);
  }

  /** The Core's stale rule: the person looked at an attempt that is no longer the Task's last. */
  private checkSeen(task: TaskDto, executionId?: string | null) {
    const last = task.attempts.at(-1);
    if (executionId && last?.execution_id !== executionId) {
      throw errorDto("task.state_conflict", "The task has moved on from the attempt you looked at", {
        remediation: "Refresh the task list and decide again.",
      });
    }
  }

  private decision(kind: "approve" | "retry", task: TaskDto): DecisionDto {
    return {
      decision: kind,
      execution_id: task.attempts.at(-1)?.execution_id ?? null,
      blocked_cause: task.cause?.code ?? "",
      approver: { origin: "desktop", caller: "user" },
      decided_at: tick(),
      note: null,
    };
  }

  /** Cancels every Task of the Objective that has not ended. */
  async cancelObjective(objectiveId: string) {
    this.record("cancelObjective", objectiveId);
    const objective = this.objectives.find((candidate) => candidate.objective_id === objectiveId);
    if (!objective) throw errorDto("objective.not_found", `No objective ${objectiveId}`);
    for (const task of objective.tasks) {
      if (task.status === "CREATED" || task.status === "READY" || task.status === "RUNNING") {
        this.updateTask(task.task_id, CANCELLED);
      }
    }
    return structuredClone(objective);
  }

  private findObjective(objectiveId: string): ObjectiveDto {
    const objective = this.objectives.find((candidate) => candidate.objective_id === objectiveId);
    if (!objective) throw errorDto("objective.not_found", `No objective ${objectiveId}`);
    return objective;
  }

  /** The flow after a person's decision: one more generation, who decided and when. */
  private decided_flow(objective: ObjectiveDto, patch: Partial<FlowDto>): FlowDto {
    return makeFlow({
      generation: objective.flow.generation + 1,
      decided_by: { origin: "desktop", caller: "user" },
      changed_at: tick(),
      ...patch,
    });
  }

  /**
   * Pauses the Objective like the Core: nothing starts, each Task keeps its state and says it waits for the resume,
   * and every real decision is one more generation. `interrupt` also ends the attempts that run, without a retry.
   */
  async pauseObjective(objectiveId: string, policy: PausePolicy = "drain", note?: string) {
    this.record("pauseObjective", objectiveId, policy, note);
    const objective = this.findObjective(objectiveId);
    const open = objective.tasks.filter((task) => !["COMPLETED", "FAILED", "CANCELLED"].includes(task.status));
    if (open.length === 0) {
      throw errorDto("objective.state_conflict", "Every task of the objective has ended", {
        remediation: "Nothing to pause.",
      });
    }
    const tightens = objective.flow.state === "PAUSED" && objective.flow.policy === "drain" && policy === "interrupt";
    if (objective.flow.state === "PAUSED" && !tightens) return structuredClone(objective);
    objective.flow = this.decided_flow(objective, { state: "PAUSED", policy, reason: note ?? null });
    objective.status = objectiveStatus(objective.tasks, true);
    for (const task of open) {
      if (task.status === "RUNNING" && policy === "interrupt") {
        const attempts = task.attempts.map((attempt, index) =>
          index === task.attempts.length - 1
            ? {
                ...attempt,
                outcome: "CANCELLED" as const,
                finished_at: tick(),
                cause: { code: "objective.paused", message: "The objective was paused" },
              }
            : attempt,
        );
        this.updateTask(task.task_id, { status: "READY", attempts });
      }
    }
    for (const task of objective.tasks) {
      if (task.status === "CREATED" || task.status === "READY") {
        if (!this.waitedBeforePause.has(task.task_id)) this.waitedBeforePause.set(task.task_id, task.waiting);
        task.waiting = { code: "waiting.objective_paused", message: "The objective is paused", excluded: [] };
      }
    }
    this.emit("objective.paused", {
      objective_id: objectiveId,
      generation: objective.flow.generation,
      policy,
    });
    return structuredClone(objective);
  }

  /** Resumes a paused Objective: its Tasks stop waiting for the resume. A repeat changes nothing. */
  async resumeObjective(objectiveId: string, note?: string) {
    this.record("resumeObjective", objectiveId, note);
    const objective = this.findObjective(objectiveId);
    if (objective.flow.state !== "PAUSED") return structuredClone(objective);
    objective.flow = this.decided_flow(objective, { state: "RUNNING", reason: note ?? null });
    objective.status = objectiveStatus(objective.tasks);
    for (const task of objective.tasks) {
      if (task.waiting?.code === "waiting.objective_paused") {
        task.waiting = this.waitedBeforePause.get(task.task_id) ?? null;
        this.waitedBeforePause.delete(task.task_id);
      }
    }
    this.emit("objective.resumed", { objective_id: objectiveId, generation: objective.flow.generation });
    return structuredClone(objective);
  }

  /** Moves a Task that waits to another Agent, or to none; the same move twice is not an error. */
  async reassignTask(taskId: string, toAgentId: string | null, executionId?: string | null, note?: string) {
    this.record("reassignTask", taskId, toAgentId, executionId, note);
    const task = this.findTask(taskId);
    if (task.assigned_agent_id === toAgentId) return structuredClone(task);
    if (task.status !== "CREATED" && task.status !== "READY" && task.status !== "BLOCKED") {
      throw errorDto("task.state_conflict", `The task is ${task.status}`, { remediation: "Only a task that waits can move." });
    }
    this.checkSeen(task, executionId);
    if (toAgentId !== null && !this.agents.some((agent) => agent.agent_id === toAgentId)) {
      throw errorDto("agent.not_found", `No agent ${toAgentId}`);
    }
    task.reassignments = [
      ...task.reassignments,
      {
        from: task.assigned_agent_id,
        to: toAgentId,
        execution_id: task.attempts.at(-1)?.execution_id ?? null,
        reason: note ?? null,
        decided_by: { origin: "desktop", caller: "user" },
        decided_at: tick(),
      },
    ];
    task.assigned_agent_id = toAgentId;
    this.emit("task.reassigned", { task_id: taskId, objective_id: task.objective_id, from: null, to: toAgentId });
    return structuredClone(task);
  }

  /** Moves a Task in the Core and announces it (`task.started` for RUNNING, else `task.<status>`); the Objective's status follows. */
  updateTask(taskId: string, patch: Partial<TaskDto>) {
    const task = this.findTask(taskId);
    Object.assign(task, patch);
    const objective = this.objectives.find((candidate) => candidate.objective_id === task.objective_id)!;
    objective.status = objectiveStatus(objective.tasks, objective.flow.state === "PAUSED");
    const event = task.status === "RUNNING" ? "task.started" : `task.${task.status.toLowerCase()}`;
    this.emit(event, { task_id: task.task_id, objective_id: task.objective_id });
  }

  private findTask(taskId: string): TaskDto {
    for (const objective of this.objectives) {
      const task = objective.tasks.find((candidate) => candidate.task_id === taskId);
      if (task) return task;
    }
    throw errorDto("task.not_found", `No task ${taskId}`);
  }

  /** A remote client asks to connect: the request is listed and the Core announces it. */
  announceAuthorization(request: PendingAuthorizationDto = makePending()): PendingAuthorizationDto {
    this.pending.push(request);
    this.emit("mcp.authorization_requested", { client_id: request.client_id });
    return request;
  }

  async listPendingAuthorizations() {
    this.record("listPendingAuthorizations");
    return this.pending.map((request) => ({ ...request }));
  }

  /**
   * Like the Core: a decided request leaves the list, and approving it (with the code of its browser page, compared
   * ignoring case, spaces and hyphens) connects its client. A wrong code changes nothing.
   */
  async decideAuthorization(requestId: string, approve: boolean, userCode?: string) {
    this.record("decideAuthorization", requestId, approve, userCode);
    const index = this.pending.findIndex((request) => request.request_id === requestId);
    if (index < 0) {
      throw errorDto("oauth.request_not_found", "The authorization request expired, was decided already or does not exist", {
        remediation: "Ask the client to start the authorization again.",
      });
    }
    if (approve) {
      const normalize = (code: string) => code.replace(/[\s-]/g, "").toUpperCase();
      if (normalize(userCode ?? "") !== normalize(this.browserCodes.get(requestId) ?? BROWSER_CODE)) {
        throw errorDto("oauth.code_mismatch", "The code does not match this request", {
          remediation: "Type the code shown on the browser page where you started the connection.",
        });
      }
    }
    const [request] = this.pending.splice(index, 1);
    if (approve) {
      this.mcpClients.push(
        makeConnectedClient({
          client_id: request.client_id,
          client_name: request.client_name,
          redirect_hosts: [request.redirect_host],
        }),
      );
    }
    this.emit("mcp.authorization_decided", { request_id: requestId, client_id: request.client_id, approved: approve });
  }

  async listMcpClients() {
    this.record("listMcpClients");
    return this.mcpClients.map((client) => ({ ...client, redirect_hosts: [...client.redirect_hosts] }));
  }

  async revokeMcpClient(clientId: string) {
    this.record("revokeMcpClient", clientId);
    const index = this.mcpClients.findIndex((client) => client.client_id === clientId);
    if (index < 0) {
      throw errorDto("oauth.client_not_found", "There is no connected client with that id", {
        remediation: "Refresh the list of clients.",
      });
    }
    this.mcpClients.splice(index, 1);
    this.emit("mcp.client_revoked", { client_id: clientId });
  }

  private mcpOn() {
    if (!this.status.mcp) {
      throw errorDto("mcp.disabled", "The MCP server is off", {
        remediation: "Set mcp.enabled to true in config.json and restart Cortex.",
      });
    }
  }

  async localTokenStatus() {
    this.record("localTokenStatus");
    this.mcpOn();
    return { enabled: this.localToken.enabled };
  }

  async setLocalTokenEnabled(enabled: boolean) {
    this.record("setLocalTokenEnabled", enabled);
    this.mcpOn();
    this.localToken.enabled = enabled;
    return { enabled };
  }

  async regenerateLocalToken() {
    this.record("regenerateLocalToken");
    this.mcpOn();
    this.regenerations += 1;
    this.localToken.value = String(this.regenerations % 10).repeat(64);
    return { enabled: this.localToken.enabled };
  }

  async revealLocalToken() {
    this.record("revealLocalToken");
    this.mcpOn();
    return this.localToken.value;
  }

  async listHooks(): Promise<HooksDto> {
    this.record("listHooks");
    return structuredClone(this.hooks);
  }

  /** Like the Core: an unknown Agent is refused, and `effective` is set exactly when an Agent is named. */
  async listBehaviours(agentId: string | null): Promise<BehavioursDto> {
    this.record("listBehaviours", agentId);
    if (agentId !== null) this.snapshot(agentId);
    return structuredClone({
      ...this.behaviours,
      effective:
        agentId === null
          ? null
          : (this.effectiveBehaviours.get(agentId) ?? { agent_id: agentId, review_enforced: false, settings: [] }),
    });
  }

  /** Like the Core: the file changes and applies at once. */
  async setBehaviourEnabled(name: string, enabled: boolean): Promise<BehavioursDto> {
    this.record("setBehaviourEnabled", name, enabled);
    const held = this.behaviours.behaviors.find((behaviour) => behaviour.name === name);
    if (!held) throw errorDto("behavior.not_found", `There is no behavior named ${name}.`);
    held.enabled = enabled;
    return this.listBehaviours(null);
  }

  /** Like the Core, without its validation: the settings shown are the entry's fields as they came. */
  async saveBehaviour(entry: Record<string, unknown>): Promise<BehavioursDto> {
    this.record("saveBehaviour", entry);
    const name = String(entry.name ?? "");
    if (name === "") throw errorDto("behavior.invalid", "A behavior needs a name.");
    const scope = entry.scope;
    const settings = Object.entries(entry)
      .filter(([key]) => !["name", "scope", "enabled"].includes(key))
      .flatMap(([group, value]) =>
        Object.entries(value as Record<string, unknown>).map(([field, setting]) => ({ field: `${group}.${field}`, value: String(setting) })),
      );
    const behaviour = {
      name,
      scope:
        typeof scope === "object" && scope !== null
          ? { kind: Object.keys(scope)[0] as "project" | "agent", target: String(Object.values(scope)[0]) }
          : { kind: "global" as const, target: null },
      enabled: entry.enabled !== false,
      settings,
    };
    this.behaviours.behaviors = [...this.behaviours.behaviors.filter((held) => held.name !== name), behaviour];
    return this.listBehaviours(null);
  }

  /** The hooks of the agent CLIs (WIT-61): what the files hold and what Cortex keeps turned off. */
  cliHooks: CliHooksDto = { hooks: [], problems: [] };

  async listCliHooks(): Promise<CliHooksDto> {
    this.record("listCliHooks");
    return structuredClone(this.cliHooks);
  }

  async setCliHookEnabled(id: string, enabled: boolean): Promise<CliHooksDto> {
    this.record("setCliHookEnabled", id, enabled);
    const hook = this.cliHooks.hooks.find((candidate) => candidate.id === id);
    if (!hook) throw errorDto("cli_hook.not_found", `No hook ${id}`);
    hook.enabled = enabled;
    return structuredClone(this.cliHooks);
  }

  async removeCliHook(id: string): Promise<CliHooksDto> {
    this.record("removeCliHook", id);
    if (!this.cliHooks.hooks.some((hook) => hook.id === id)) throw errorDto("cli_hook.not_found", `No hook ${id}`);
    this.cliHooks.hooks = this.cliHooks.hooks.filter((hook) => hook.id !== id);
    return structuredClone(this.cliHooks);
  }

  async removeBehaviour(name: string): Promise<BehavioursDto> {
    this.record("removeBehaviour", name);
    if (!this.behaviours.behaviors.some((behaviour) => behaviour.name === name)) {
      throw errorDto("behavior.not_found", `There is no behavior named ${name}.`);
    }
    this.behaviours.behaviors = this.behaviours.behaviors.filter((behaviour) => behaviour.name !== name);
    return this.listBehaviours(null);
  }

  /** Like the Core: an unknown Agent is refused, and `effective` is set exactly when an Agent is named. */
  async listSkills(agentId: string | null): Promise<SkillsDto> {
    this.record("listSkills", agentId);
    if (agentId !== null) this.snapshot(agentId);
    return structuredClone({
      skills: this.skills,
      invalid: this.invalidSkills,
      conflicts: this.skillConflicts,
      effective:
        agentId === null
          ? null
          : (this.effectiveSkills.get(agentId) ?? { agent_id: agentId, runtime_takes_skills: true, skills: [] }),
    });
  }

  /**
   * Like the Core: a skill that is not valid or not there is refused, and so is enabling with a fingerprint other than
   * the one listed; enabling also settles a `changed` one.
   */
  async setSkillEnabled(skillId: string, enabled: boolean, fingerprint: string) {
    this.record("setSkillEnabled", skillId, enabled);
    const skill = this.skills.find((candidate) => candidate.skill_id === skillId);
    if (!skill) {
      if (this.invalidSkills.some((invalid) => invalid.skill_id === skillId)) {
        throw errorDto("skill.invalid_manifest", `The skill ${skillId} is not valid`);
      }
      throw errorDto("skill.not_found", `No skill ${skillId}`);
    }
    if (enabled && fingerprint !== skill.fingerprint) {
      throw errorDto("skill.changed_since_listed", `Skill ${skillId} changed on disk since it was listed`);
    }
    skill.state = enabled ? "enabled" : "disabled";
    skill.approved_version = null;
  }

  /** The collaboration of a project as the Core lists it: the Agents of the project, running ones needing a restart. */
  private collaborationOf(projectId: string): CollaborationDto {
    if (!this.projects.some((project) => project.project_id === projectId)) {
      throw errorDto("project.not_found", `No project ${projectId}`);
    }
    const held = this.collaboration.get(projectId) ?? {};
    const running = (state: AgentState) => state === "READY" || state === "BUSY";
    return {
      project_id: projectId,
      // Always on: a project is on unless its setup failed (the problem says why).
      enabled: this.collaborationProblem === null,
      problem: this.collaborationProblem,
      skill_name: "cortex-collaboration",
      skill_version: "1.0.0",
      participants: this.agents
        .filter((agent) => agent.project_id === projectId)
        .map((agent) => ({
          agent_id: agent.agent_id,
          display_name: agent.display_name,
          runtime_id: agent.runtime_id,
          state: agent.state,
          standing: running(agent.state) ? ("needs_restart" as const) : ("not_running" as const),
          can_message: false,
          can_delegate: running(agent.state),
        })),
      delegations: [],
      messages: [],
      ...held,
    };
  }

  /** The main group's history, oldest first (WIT-47). */
  groupPosts: GroupPostDto[] = [];

  async readGroup(after?: number): Promise<GroupReadDto> {
    this.record("readGroup", after);
    const posts = after === undefined ? this.groupPosts.slice(-50) : this.groupPosts.filter((post) => post.sequence > after);
    return structuredClone({ posts: posts.slice(0, 50), more: posts.length > 50 });
  }

  async postToGroup(text: string, references?: ReferenceInput[], voice?: VoiceClipDto): Promise<GroupPostDto> {
    this.record("postToGroup", text, ...(references?.length || voice ? [references ?? []] : []), ...(voice ? [voice] : []));
    if (text.trim() === "") throw errorDto("group.empty", "The post is blank");
    const shown = (references ?? []).map((reference): ReferenceDto => {
      if (reference.kind === "file") {
        const file = this.projectFiles.find(
          (candidate) => candidate.project_id === reference.project_id && candidate.path === reference.path,
        );
        if (!file) throw errorDto("reference.file_not_found", `\`${reference.path}\` is not a file of the project`);
        return { ...reference, label: file.path, detail: file.project_name, missing: false };
      }
      const task = this.objectives.flatMap((objective) => objective.tasks).find((t) => t.task_id === reference.task_id);
      if (!task) throw errorDto("task.not_found", "No such task");
      return { ...reference, label: task.title, detail: task.status, missing: false };
    });
    return this.addGroupPost({
      author_kind: "user",
      author_agent_id: null,
      author_name: "User",
      text,
      references: shown,
      ...(voice ? { voice } : {}),
    });
  }

  /** How dictation works (WIT-48); tests set it. */
  speech: SpeechStatusDto = { engine: "whisper", installing: false, install_done: 0, install_total: 0, install_error: null };
  /** What a transcription or a Windows dictation returns; an `ErrorDto` rejects. */
  heard: string | ReturnType<typeof errorDto> = "";
  /** What `startDictation` rejects with, if anything. */
  dictationRefusal: ReturnType<typeof errorDto> | null = null;
  /** The kept clips, by id. */
  voiceClips = new Map<string, Uint8Array>();

  async speechStatus(): Promise<SpeechStatusDto> {
    this.record("speechStatus");
    return structuredClone(this.speech);
  }

  async installWhisper() {
    this.record("installWhisper");
    this.speech = { ...this.speech, installing: true, install_error: null };
  }

  private hear(): string {
    if (typeof this.heard !== "string") throw this.heard;
    return this.heard;
  }

  async transcribeVoice(wav: Uint8Array, vocabulary: string[]): Promise<string> {
    this.record("transcribeVoice", wav.byteLength, vocabulary);
    return this.hear();
  }

  async startDictation() {
    this.record("startDictation");
    if (this.dictationRefusal) throw this.dictationRefusal;
  }

  async stopDictation(): Promise<string> {
    this.record("stopDictation");
    return this.hear();
  }

  async cancelDictation() {
    this.record("cancelDictation");
  }

  async saveVoiceClip(audio: Uint8Array): Promise<string> {
    this.record("saveVoiceClip", audio.byteLength);
    const id = (this.voiceClips.size + 1).toString(16).padStart(32, "0");
    this.voiceClips.set(id, audio);
    return id;
  }

  async readVoiceClip(id: string): Promise<ArrayBuffer> {
    this.record("readVoiceClip", id);
    const clip = this.voiceClips.get(id);
    if (!clip) throw errorDto("voice.clip_not_found", "This voice clip is no longer kept");
    return clip.slice().buffer;
  }

  /** The files `searchProjectFiles` looks through. */
  projectFiles: FileMatchDto[] = [];

  async searchProjectFiles(query: string): Promise<FileMatchDto[]> {
    this.record("searchProjectFiles", query);
    const wanted = query.toLowerCase();
    return structuredClone(this.projectFiles.filter((file) => file.path.toLowerCase().includes(wanted)).slice(0, 50));
  }

  /** A post as the Core stores it, mentions found like the Core does; tests use it to make an agent speak. */
  addGroupPost(post: Pick<GroupPostDto, "author_kind" | "author_agent_id" | "author_name" | "text"> & Partial<GroupPostDto>) {
    const lower = post.text.toLowerCase();
    const stored: GroupPostDto = {
      sequence: (this.groupPosts.at(-1)?.sequence ?? 0) + 1,
      to_agent_id: null,
      to_name: null,
      mentions: this.agents
        .filter((agent) =>
          new RegExp(`@${agent.display_name.toLowerCase().replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\w-])`).test(lower),
        )
        .map((agent) => agent.agent_id),
      references: [],
      at: new Date(0).toISOString(),
      ...post,
    };
    this.groupPosts.push(stored);
    this.emit("group.posted", { sequence: stored.sequence });
    return structuredClone(stored);
  }

  async getCollaboration(projectId: string): Promise<CollaborationDto> {
    this.record("getCollaboration", projectId);
    return structuredClone(this.collaborationOf(projectId));
  }

  /** Like the Core: collaboration is always on, so turning it off is refused; setting it up says why it cannot. */
  async setCollaboration(projectId: string, enabled: boolean): Promise<CollaborationDto> {
    this.record("setCollaboration", projectId, enabled);
    if (!enabled) {
      throw errorDto("collaboration.always_on", "Collaboration is always on for every project, so it cannot be turned off");
    }
    if (this.collaborationProblem) {
      throw errorDto(this.collaborationProblem.code, this.collaborationProblem.message);
    }
    return structuredClone(this.collaborationOf(projectId));
  }

  async runtimeSetup(): Promise<RuntimeSetupDto> {
    this.record("runtimeSetup");
    return structuredClone(this.setup);
  }

  async listCliAccounts() {
    this.record("listCliAccounts");
    return structuredClone(this.cliAccounts);
  }

  /** Like the Core: a name of its own, and the first one lists the default login beside it. */
  async addCliAccount(runtimeId: string, label: string) {
    this.record("addCliAccount", runtimeId, label);
    const of = this.cliAccounts.accounts.filter((account) => account.runtime_id === runtimeId);
    if (of.some((account) => account.label.toLowerCase() === label.toLowerCase())) {
      throw errorDto("accounts.invalid_label", "An account needs a name of its own");
    }
    if (of.length === 0) {
      this.cliAccounts.accounts.push(
        fakeCliAccount(`default-${runtimeId}`, runtimeId, "Default login", { default_login: true }),
      );
    }
    this.cliAccounts.accounts.push(
      fakeCliAccount(`account-${label}`, runtimeId, label, { auth_state: "signed_out" }),
    );
    return structuredClone(this.cliAccounts);
  }

  async signInCliAccount(accountId: string) {
    this.record("signInCliAccount", accountId);
    return structuredClone(this.cliAccounts);
  }

  async removeCliAccount(accountId: string) {
    this.record("removeCliAccount", accountId);
    this.cliAccounts.accounts = this.cliAccounts.accounts.filter((account) => account.account_id !== accountId);
    return structuredClone(this.cliAccounts);
  }

  async setCliAccountEnabled(accountId: string, enabled: boolean) {
    this.record("setCliAccountEnabled", accountId, enabled);
    for (const account of this.cliAccounts.accounts) if (account.account_id === accountId) account.enabled = enabled;
    return structuredClone(this.cliAccounts);
  }

  async selectCliAccount(accountId: string) {
    this.record("selectCliAccount", accountId);
    const runtimeId = this.cliAccounts.accounts.find((account) => account.account_id === accountId)?.runtime_id;
    for (const account of this.cliAccounts.accounts) {
      if (account.runtime_id === runtimeId) account.selected = account.account_id === accountId;
    }
    return structuredClone(this.cliAccounts);
  }

  async pinCliAccount(agentId: string, accountId: string | null) {
    this.record("pinCliAccount", agentId, accountId);
    for (const account of this.cliAccounts.accounts) {
      account.pinned_agent_ids = account.pinned_agent_ids.filter((id) => id !== agentId);
      if (account.account_id === accountId) account.pinned_agent_ids.push(agentId);
    }
    return structuredClone(this.cliAccounts);
  }

  async refreshCliAccounts(accountId: string | null) {
    this.record("refreshCliAccounts", accountId);
    return structuredClone(this.cliAccounts);
  }

  async setCliAccountSettings(settings: CliAccountSettingsDto) {
    this.record("setCliAccountSettings", settings);
    this.cliAccounts.settings = { ...settings };
    return structuredClone(this.cliAccounts);
  }

  async usageSnapshot(): Promise<UsageDto> {
    this.record("usageSnapshot");
    if (this.usageProblem) throw errorDto(this.usageProblem.code, this.usageProblem.message);
    return structuredClone(this.usage);
  }

  async refreshUsage(): Promise<UsageDto> {
    this.record("refreshUsage");
    if (this.usageProblem) throw errorDto(this.usageProblem.code, this.usageProblem.message);
    return structuredClone(this.usage);
  }

  /** Like the Core: refused while a job runs; otherwise every CLI is checked again (`checking` until a test ends it). */
  async checkRuntimeSetup() {
    this.record("checkRuntimeSetup");
    if (this.setup.installing) throw errorDto("setup.busy", "An install is running", { remediation: "Wait for it to end." });
    for (const item of this.setup.runtimes) item.checking = true;
  }

  /**
   * Like the Core: refused while a job runs, for nothing or for an id it does not list; otherwise the job starts with
   * every CLI queued and nothing installable until it ends.
   */
  async installRuntimes(runtimeIds: string[]) {
    this.record("installRuntimes", runtimeIds);
    if (this.setup.installing) {
      throw errorDto("setup.busy", "Another install is running", { remediation: "Wait for it to end or cancel it." });
    }
    if (runtimeIds.length === 0) throw errorDto("setup.nothing_selected", "No CLI was selected");
    const unknown = runtimeIds.find((id) => !this.setup.runtimes.some((item) => item.runtime_id === id));
    if (unknown) throw errorDto("setup.unknown_runtime", `No runtime ${unknown}`);
    this.setup.installing = true;
    for (const item of this.setup.runtimes) {
      item.can_install = false;
      if (runtimeIds.includes(item.runtime_id)) item.task = makeInstallTask("queued");
    }
  }

  async cancelRuntimeInstall() {
    this.record("cancelRuntimeInstall");
  }

  async finishRuntimeSetup() {
    this.record("finishRuntimeSetup");
    this.setup.first_run = false;
  }

  async ponytailStatus(): Promise<PonytailViewDto> {
    this.record("ponytailStatus");
    return structuredClone(this.ponytail);
  }

  async installPonytail(runtimeIds: string[]) {
    this.record("installPonytail", runtimeIds);
    for (const runtime of this.ponytail.runtimes) {
      if (!runtimeIds.includes(runtime.runtime_id)) continue;
      runtime.installed = true;
      runtime.enabled = true;
      runtime.version = this.ponytail.version;
      runtime.outdated = false;
      runtime.can_install = false;
      runtime.task = { state: "installed", message: null };
    }
  }

  async browserView(): Promise<BrowserViewDto> {
    this.record("browserView");
    return structuredClone(this.obscura);
  }

  async installBrowser() {
    this.record("installBrowser");
    this.obscura.install.installed = true;
    this.obscura.install.executable = `${this.obscura.install.dir}\\obscura.exe`;
    this.obscura.task = { state: "installed", done_bytes: 72738380, total_bytes: 72738380, message: null };
  }

  async closeBrowserSession(sessionId: string) {
    this.record("closeBrowserSession", sessionId);
    this.obscura.sessions = this.obscura.sessions.filter((session) => session.session_id !== sessionId);
  }

  /** Changes what the Core says about one CLI, as a check or the job would. */
  updateSetupItem(runtimeId: string, patch: Partial<RuntimeSetupItemDto>) {
    const item = this.setup.runtimes.find((candidate) => candidate.runtime_id === runtimeId);
    if (!item) throw new Error(`unknown runtime ${runtimeId}`);
    Object.assign(item, patch);
  }

  /** The job is over: each CLI gets its patch (its result), and the ones not installed can be installed again. */
  endInstall(results: Record<string, Partial<RuntimeSetupItemDto>>) {
    this.setup.installing = false;
    for (const item of this.setup.runtimes) {
      Object.assign(item, results[item.runtime_id] ?? {});
      item.can_install = item.status === "not_installed";
    }
  }

  async sendToAgent(agentId: string, input: string, references?: ReferenceInput[], voice?: VoiceClipDto) {
    this.record(
      "sendToAgent",
      agentId,
      input,
      ...(references?.length || voice ? [references ?? []] : []),
      ...(voice ? [voice] : []),
    );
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

  /** What `getSettings` answers; `updateSettings` validates the Default Model like the Core. */
  settings: SettingsDto = {
    automatic_decisions: false,
    default_model: "sonnet",
    models: ["sonnet", "opus", "haiku", "fable"],
    router: { name: null, state: "not_configured", detail: "No model router is configured in config.json." },
    problem: null,
  };
  /** The permission requests, oldest pending first; `askApproval` adds one and announces it. */
  approvals: ApprovalDto[] = [];
  yolo = false;
  snapshots: SnapshotDto[] = [];
  /** What the next launch question answers; the Core answers it once per launch. */
  feedbackDue = false;
  /** Set when a feedback entry was confirmed, which the Core keeps for good. */
  feedbackSubmitted = false;
  /** The activation code of this install; a valid-looking one by default, so an install is not gated in tests. */
  betaToken: string | null = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde";

  async betaAccessToken() {
    this.record("betaAccessToken");
    return this.betaToken;
  }

  async storeBetaAccessToken(token: string) {
    this.record("storeBetaAccessToken", token);
    if (this.storeFails) throw errorDto("beta.not_saved", "The activation code cannot be kept on this computer.");
    this.betaToken = token;
  }

  /** Makes the next storeBetaAccessToken refuse, for tests of that failure. */
  storeFails = false;
  preferences: PreferencesDto = {
    notify_task_completed: true,
    notify_task_failed: true,
    notify_approval_required: true,
    default_workspace: null,
    default_workspace_missing: false,
    card_width: 320,
    card_height: 300,
    launch_at_sign_in: false,
    remembered: true,
    logs_dir: "C:\\Users\\tester\\AppData\\Local\\Cortex\\logs",
  };
  /** Folders a default workspace may name that exist; any other is missing (QUAL-006). */
  existingFolders = new Set<string>();

  async getSettings() {
    this.record("getSettings");
    return structuredClone(this.settings);
  }

  async updateSettings(automaticDecisions: boolean, defaultModel: string) {
    this.record("updateSettings", automaticDecisions, defaultModel);
    if (this.settings.models.length > 0 && !this.settings.models.includes(defaultModel)) {
      throw errorDto("settings.invalid", `The default model "" is not one the runtimes offer`);
    }
    this.settings = { ...this.settings, automatic_decisions: automaticDecisions, default_model: defaultModel };
    this.emit("settings.changed", { automatic_decisions: automaticDecisions, default_model: defaultModel });
    return structuredClone(this.settings);
  }

  /** A tool of a running turn asks for permission and the Core announces it. */
  askApproval(overrides: Partial<ApprovalDto> = {}): ApprovalDto {
    const approval = makeApproval(overrides);
    this.approvals.push(approval);
    this.emit("approval.requested", { approval_id: approval.approval_id, tool: approval.tool, risk: approval.risk });
    return approval;
  }

  async listApprovals() {
    this.record("listApprovals");
    return this.approvals.map((approval) => ({ ...approval }));
  }

  async listSnapshots() {
    this.record("listSnapshots");
    return structuredClone(this.snapshots);
  }

  /** Like the Core: nothing to restore is refused, and what was restored leaves a snapshot of the state it replaced. */
  async restoreSnapshots() {
    this.record("restoreSnapshots");
    if (this.snapshots.length === 0) throw errorDto("snapshot.none", "There is no snapshot to restore yet");
    const restored = this.snapshots.map((snapshot) => ({
      project_id: snapshot.project_id,
      project_name: snapshot.project_name,
      taken_at: snapshot.taken_at,
      restored: snapshot.files,
      removed: 1,
      failed: [],
    }));
    this.snapshots = this.snapshots.map((snapshot) => ({ ...snapshot, reason: "restore" as const, taken_at: tick() }));
    return restored;
  }

  async getYolo() {
    this.record("getYolo");
    return this.yolo;
  }

  /** Like the Core: turning it on allows what waits. */
  async setYolo(enabled: boolean) {
    this.record("setYolo", enabled);
    this.yolo = enabled;
    if (enabled) {
      for (const approval of this.approvals.filter((candidate) => candidate.state === "pending")) {
        Object.assign(approval, { state: "allowed", decided_by: "yolo", decided_at: tick() });
        this.emit("approval.decided", { approval_id: approval.approval_id, state: "allowed" });
      }
    }
    this.emit("yolo.changed", { enabled });
    return enabled;
  }

  async decideApproval(approvalId: string, allow: boolean) {
    this.record("decideApproval", approvalId, allow);
    const approval = this.approvals.find((candidate) => candidate.approval_id === approvalId);
    if (!approval) throw errorDto("approval.not_found", `Approval  does not exist`);
    if (approval.state !== "pending") throw errorDto("approval.already_decided", `Approval  was already decided`);
    Object.assign(approval, { state: allow ? "allowed" : "denied", decided_by: "user", decided_at: tick() });
    this.emit("approval.decided", { approval_id: approvalId, state: approval.state });
    return { ...approval };
  }

  async feedbackInvitationDue() {
    this.record("feedbackInvitationDue");
    const due = this.feedbackDue && !this.feedbackSubmitted;
    // Asked once per launch, as the Core answers it.
    this.feedbackDue = false;
    return due;
  }

  async recordFeedbackSubmitted() {
    this.record("recordFeedbackSubmitted");
    this.feedbackDue = false;
    this.feedbackSubmitted = true;
  }

  async getPreferences() {
    this.record("getPreferences");
    return { ...this.preferences };
  }

  async updatePreferences(update: PreferencesUpdate) {
    this.record("updatePreferences", update);
    if (update.default_workspace !== null && !/^[A-Za-z]:\\/.test(update.default_workspace)) {
      throw errorDto("preferences.invalid_workspace", "The default workspace must be an absolute path");
    }
    this.preferences = {
      ...this.preferences,
      ...update,
      default_workspace_missing:
        update.default_workspace !== null && !this.existingFolders.has(update.default_workspace),
    };
    return { ...this.preferences };
  }

  /**
   * The getting-started progress as the Core keeps it. It starts not remembered, so the app does not open on the guide
   * unless a test says this is an install that keeps its progress (`remembered = true`).
   */
  onboarding: OnboardingDto = {
    answers: {},
    parts: { interview: "open", guide: "open", notifications: "open" },
    started: false,
    finished: false,
    remembered: false,
  };
  /** Makes the reads (`read`) or the writes (`write`) of the progress refuse, for tests of those failures. */
  onboardingFails: { read?: ErrorDto; write?: ErrorDto } = {};

  async getOnboarding() {
    this.record("getOnboarding");
    if (this.onboardingFails.read) throw this.onboardingFails.read;
    return structuredClone(this.onboarding);
  }

  /** The same rules as the Core's store: a skip never replaces an answer; a reset replaces even an unreadable record. */
  async updateOnboarding(change: OnboardingChange) {
    this.record("updateOnboarding", change);
    if (change.kind === "reset") this.onboardingFails.read = undefined;
    else if (this.onboardingFails.read) throw this.onboardingFails.read;
    if (this.onboardingFails.write) throw this.onboardingFails.write;
    const next = structuredClone(this.onboarding);
    switch (change.kind) {
      case "answer":
        if (change.question !== "tools" && change.values.length !== 1) {
          throw errorDto("onboarding.invalid_answer", "The question takes exactly one option");
        }
        next.answers[change.question] = { state: "answered", values: [...change.values] };
        break;
      case "skip_question":
        if (next.answers[change.question]?.state !== "answered") next.answers[change.question] = { state: "skipped" };
        break;
      case "finish_part":
        next.parts[change.part] = "done";
        break;
      case "skip_part":
        next.parts[change.part] = "skipped";
        break;
      case "reopen_part":
        next.parts[change.part] = "open";
        break;
      case "skip_all":
        for (const part of Object.keys(next.parts) as (keyof OnboardingDto["parts"])[]) {
          if (next.parts[part] === "open") next.parts[part] = "skipped";
        }
        break;
      case "reset":
        next.answers = {};
        next.parts = { interview: "open", guide: "open", notifications: "open" };
        break;
    }
    next.started = Object.keys(next.answers).length > 0 || Object.values(next.parts).some((state) => state !== "open");
    next.finished = Object.values(next.parts).every((state) => state !== "open");
    this.onboarding = next;
    return structuredClone(next);
  }

  /** What `accountStatus` answers; signed out by default. Signing in, linking, unlinking and signing out move it. */
  account: AccountDto = signedOutAccount();
  /** The error an account call gives instead of succeeding, by method name (`signIn`, `unlinkIdentity`...). */
  accountFailures = new Map<string, ErrorDto>();
  /** While true, `signIn` and `linkIdentity` wait like an open browser, until `finishBrowser` or `cancelSignIn`. */
  holdBrowser = false;
  private browser: { resolve: () => void; reject: (reason: ErrorDto) => void } | null = null;

  async accountStatus() {
    this.record("accountStatus");
    const failure = this.accountFailures.get("accountStatus");
    if (failure) throw failure;
    return structuredClone(this.account);
  }

  /** What `accountAvatar` answers while someone is signed in: a `data:` URI or null (no photo, or it failed). */
  avatar: string | null = null;

  async accountAvatar() {
    this.record("accountAvatar");
    return this.account.state === "signed_in" ? this.avatar : null;
  }

  /** The browser part of signing in or linking: it waits while `holdBrowser`, then fails as scripted or applies `done`. */
  private async throughBrowser(method: string, done: () => void): Promise<AccountDto> {
    if (this.holdBrowser) {
      await new Promise<void>((resolve, reject) => {
        this.browser = { resolve, reject };
      });
    }
    const failure = this.accountFailures.get(method);
    if (failure) throw failure;
    done();
    return structuredClone(this.account);
  }

  /** Whether a sign-in or a linking waits for the browser. */
  get browserOpen(): boolean {
    return this.browser !== null;
  }

  /** Ends the waiting browser as if the person finished in it. */
  finishBrowser() {
    const browser = this.browser;
    this.browser = null;
    browser?.resolve();
  }

  async signIn(provider: ProviderId) {
    this.record("signIn", provider);
    return this.throughBrowser("signIn", () => {
      this.account = signedInAccount([provider]);
    });
  }

  async cancelSignIn() {
    this.record("cancelSignIn");
    const browser = this.browser;
    this.browser = null;
    browser?.reject(errorDto("auth.cancelled", "The sign-in was cancelled."));
  }

  async linkIdentity(provider: ProviderId) {
    this.record("linkIdentity", provider);
    if (!this.account.profile) throw errorDto("auth.not_signed_in", "Not signed in.");
    return this.throughBrowser("linkIdentity", () => {
      this.account.profile?.identities.push({ id: `identity-${provider}`, provider, email: "ada@example.test" });
    });
  }

  async unlinkIdentity(identityId: string) {
    this.record("unlinkIdentity", identityId);
    const failure = this.accountFailures.get("unlinkIdentity");
    if (failure) throw failure;
    const profile = this.account.profile;
    if (!profile) throw errorDto("auth.not_signed_in", "Not signed in.");
    if (!profile.identities.some((identity) => identity.id === identityId)) {
      throw errorDto("auth.identity_not_found", "No such sign-in method.");
    }
    if (profile.identities.length === 1) throw errorDto("auth.last_method", "The only sign-in method stays.");
    profile.identities = profile.identities.filter((identity) => identity.id !== identityId);
    return structuredClone(this.account);
  }

  /** Clears the account like the Core: the local sign-in goes even when the scripted failure is returned. */
  async signOut() {
    this.record("signOut");
    this.account = signedOutAccount({ remembered: this.account.remembered });
    const failure = this.accountFailures.get("signOut");
    if (failure) throw failure;
    return structuredClone(this.account);
  }

  /** What `githubStatus` answers; not connected by default. Connecting and disconnecting move it. */
  github: GitHubDto = notConnectedGitHub();
  /** The error a GitHub or repository call gives instead of succeeding, by method name (`githubRepositories`, `repositoryDiff`...). */
  githubFailures = new Map<string, ErrorDto>();
  /** While true, `githubFinishConnect` waits like the person at GitHub, until `finishGithub` or `githubCancel`. */
  holdGithub = false;
  private githubWait: { resolve: () => void; reject: (reason: ErrorDto) => void } | null = null;
  /** What `githubRepositories` lists. */
  githubRepos: RepositoryListDto = { repositories: [], installations: 1, truncated: false };
  /** What `githubBranches` lists, by `owner/name`; a repository without one has its default branch and `develop`. */
  githubBranchLists = new Map<string, BranchListDto>();
  /** What `projectGithub` answers, by project id; `setProjectGithubLink` and `clearProjectGithubLink` move it. */
  projectGithubs = new Map<string, ProjectGitHubDto>();
  /** What `repositoryChanges` answers, by project id; a project without one has a clean tree on `main`. */
  changes = new Map<string, RepositoryChangesDto>();
  /** What `repositoryHistory` answers, by project id. */
  history = new Map<string, CommitDto[]>();
  /** What `repositoryDiff` answers, by `projectId:path`; a path without one has one line changed. */
  diffs = new Map<string, FileDiffDto>();

  private githubFails(method: string) {
    const failure = this.githubFailures.get(method);
    if (failure) throw failure;
  }

  async githubStatus() {
    this.record("githubStatus");
    this.githubFails("githubStatus");
    return structuredClone(this.github);
  }

  async githubBeginConnect(): Promise<ConnectPromptDto> {
    this.record("githubBeginConnect");
    this.githubFails("githubBeginConnect");
    return { user_code: "WDJB-MJHT", verification_uri: "https://github.com/login/device", expires_at: Date.UTC(2026, 9, 4, 12, 15) };
  }

  async githubFinishConnect() {
    this.record("githubFinishConnect");
    if (this.holdGithub) {
      await new Promise<void>((resolve, reject) => {
        this.githubWait = { resolve, reject };
      });
    }
    this.githubFails("githubFinishConnect");
    this.github = connectedGitHub();
    return structuredClone(this.github);
  }

  /** Whether a connection waits for the person at GitHub. */
  get githubOpen(): boolean {
    return this.githubWait !== null;
  }

  /** Ends the waiting connection as if the person finished at GitHub. */
  finishGithub() {
    const wait = this.githubWait;
    this.githubWait = null;
    wait?.resolve();
  }

  async githubCancel() {
    this.record("githubCancel");
    const wait = this.githubWait;
    this.githubWait = null;
    wait?.reject(errorDto("github.cancelled", "The GitHub connection was cancelled"));
    return wait !== null;
  }

  async githubDisconnect() {
    this.record("githubDisconnect");
    this.githubFails("githubDisconnect");
    this.github = notConnectedGitHub({ remembered: this.github.remembered });
    return structuredClone(this.github);
  }

  async githubOpenPage(page: GitHubPage) {
    this.record("githubOpenPage", page);
    this.githubFails("githubOpenPage");
  }

  async githubRepositories() {
    this.record("githubRepositories");
    this.githubFails("githubRepositories");
    return structuredClone(this.githubRepos);
  }

  async githubBranches(fullName: string) {
    this.record("githubBranches", fullName);
    this.githubFails("githubBranches");
    const listed = this.githubBranchLists.get(fullName);
    if (listed) return structuredClone(listed);
    const fallback = this.githubRepos.repositories.find((repository) => repository.full_name === fullName)?.default_branch ?? "main";
    return { branches: [fallback, "develop"].map((name) => ({ name, head: `${name}-tip-0123456789abcdef` })), truncated: false };
  }

  async projectGithub(projectId: string) {
    this.record("projectGithub", projectId);
    this.githubFails("projectGithub");
    const set = this.projectGithubs.get(projectId);
    if (set) return structuredClone(set);
    return makeProjectGitHub({
      remote: { state: this.github.state === "connected" ? "not_linked" : "not_connected", head: null, error: null },
    });
  }

  async setProjectGithubLink(projectId: string, repositoryId: number, fullName: string, branch: string): Promise<GitHubLinkDto> {
    this.record("setProjectGithubLink", projectId, repositoryId, fullName, branch);
    this.githubFails("setProjectGithubLink");
    const link = { repository_id: repositoryId, full_name: fullName, branch };
    this.projectGithubs.set(
      projectId,
      makeProjectGitHub({ link, remote: { state: "same", head: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678", error: null } }),
    );
    return link;
  }

  async clearProjectGithubLink(projectId: string) {
    this.record("clearProjectGithubLink", projectId);
    this.githubFails("clearProjectGithubLink");
    this.projectGithubs.delete(projectId);
  }

  async repositoryChanges(projectId: string) {
    this.record("repositoryChanges", projectId);
    this.githubFails("repositoryChanges");
    return structuredClone(this.changes.get(projectId) ?? makeChanges());
  }

  async repositoryHistory(projectId: string) {
    this.record("repositoryHistory", projectId);
    this.githubFails("repositoryHistory");
    return structuredClone(this.history.get(projectId) ?? []);
  }

  async repositoryDiff(projectId: string, path: string): Promise<FileDiffDto> {
    this.record("repositoryDiff", projectId, path);
    this.githubFails("repositoryDiff");
    return structuredClone(
      this.diffs.get(`${projectId}:${path}`) ?? {
        path,
        lines: ["@@ -1 +1 @@", "-old line", "+new line"],
        truncated: false,
        binary: false,
        secrets_masked: false,
      },
    );
  }

  async openLogsFolder() {
    this.record("openLogsFolder");
  }

  async openDownloadUrl(url: string) {
    this.record("openDownloadUrl", url);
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

let approvalCounter = 0;

/** A pending request of a Bash command; the override changes what differs. */
export function makeApproval(overrides: Partial<ApprovalDto> = {}): ApprovalDto {
  approvalCounter += 1;
  return {
    approval_id: `approval-${approvalCounter}`,
    agent_id: "agent-1",
    session_id: "session-1",
    tool: "Bash",
    summary: "cargo test",
    risk: "uncertain",
    reason: "approval.shell_command",
    state: "pending",
    decided_by: null,
    requested_at: tick(),
    expires_at: tick(),
    decided_at: null,
    ...overrides,
  };
}
