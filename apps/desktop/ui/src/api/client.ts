import type {
  AccountDto,
  BrowserViewDto,
  CliAccountSettingsDto,
  CliAccountsDto,
  PonytailViewDto,
  AgentDto,
  AgentMessageDto,
  AgentPairDto,
  CodeGraphDto,
  GroupPostDto,
  SpeechStatusDto,
  VoiceClipDto,
  FileMatchDto,
  ReferenceInput,
  GroupReadDto,
  ApprovalDto,
  BehavioursDto,
  CliHooksDto,
  BranchListDto,
  CollaborationDto,
  CommitDto,
  ConnectPromptDto,
  ConnectedClientDto,
  ConversationDto,
  CoreStatusDto,
  CortexEventDto,
  CreateAgentRequest,
  CreateObjectiveRequest,
  CreateProjectRequest,
  FileDiffDto,
  GitHubDto,
  GitHubLinkDto,
  GitHubPage,
  HooksDto,
  LocalTokenDto,
  ObjectiveDto,
  OnboardingChange,
  OnboardingDto,
  OutputSliceDto,
  PausePolicy,
  PendingAuthorizationDto,
  PreferencesDto,
  PreferencesUpdate,
  ProcessDto,
  ProviderId,
  ProjectDto,
  ProjectGitHubDto,
  ProjectInsightsDto,
  RepositoryChangesDto,
  RepositoryListDto,
  RuntimeDto,
  RuntimeSetupDto,
  SettingsDto,
  SkillsDto,
  TaskDto,
  TerminalInfoDto,
  TerminalSliceDto,
  UpdateAgentRequest,
  UsageDto,
  WorkspaceSwitchDto,
  RestoredProjectDto,
  SnapshotDto,
  WorkspacesDto,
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
  /**
   * When `config.json` kept the Core from starting (`config.invalid`): the Core keeps it as `config.json.invalid` and
   * starts with default values. Rejects with `config.reset_refused` otherwise.
   */
  resetConfiguration(): Promise<CoreStatusDto>;
  /** The workspaces a switch can go back to. */
  listWorkspaces(): Promise<WorkspacesDto>;
  /**
   * Stops the running Agents and moves the Core to the workspace `path` (ADR 0017). Resolves once the Core changed,
   * even when the target did not start (`error`); rejects, with nothing changed, when the target is refused:
   * `workspace.invalid_path`, `workspace.already_open`, `workspace.not_a_workspace`, `instance.already_running`.
   */
  switchWorkspace(path: string): Promise<WorkspaceSwitchDto>;
  /** The native folder dialog of the desktop app: the folder the user chose, `null` when they cancelled. */
  pickWorkspaceFolder(): Promise<string | null>;
  /** The native folder dialog for a project's folder: the folder the user chose, `null` when they cancelled. */
  pickProjectFolder(): Promise<string | null>;
  listProjects(): Promise<ProjectDto[]>;
  createProject(request: CreateProjectRequest): Promise<ProjectDto>;
  /**
   * One read-only look at the project's folder, inside the limits the answer carries (session 04): the repository Git
   * reports, the stack its manifests name, and its instruction files with the user's decisions. Every call reads the
   * folder again. Rejects with `project.not_found`; a folder that cannot be read is an answer (`access`).
   */
  inspectProject(projectId: string): Promise<ProjectInsightsDto>;
  /** Every pair of agents that wrote to each other (WIT-58), the latest first. */
  listAgentConversations(): Promise<AgentPairDto[]>;
  /** What two agents wrote to each other, oldest first, whole (WIT-58). `message.sent` announces each new one. */
  readAgentConversation(agentId: string, otherAgentId: string): Promise<AgentMessageDto[]>;
  /** Every project's code graph (WIT-58); `graph.status_changed` announces each change. */
  listCodeGraphs(): Promise<CodeGraphDto[]>;
  /** Asks for an update of the project's code graph; it runs in the background. */
  refreshCodeGraph(projectId: string): Promise<CodeGraphDto>;
  /**
   * Includes an instruction file, approving the content whose `fingerprint` the listing showed (it also settles a
   * `changed` one), or excludes it; the file itself is never touched. Rejects with `instruction.changed_since_listed`
   * when the file changed after that listing, `instruction.unavailable` or `instruction.not_found`.
   */
  setProjectInstruction(projectId: string, path: string, include: boolean, fingerprint: string): Promise<void>;
  /**
   * Forgets the project and what Cortex kept for it; its folder is never touched. Rejects with `project.in_use`
   * while an Agent belongs to it, `project.not_found` for an unknown project.
   */
  removeProject(projectId: string): Promise<void>;
  listRuntimes(): Promise<RuntimeDto[]>;
  listAgents(): Promise<AgentDto[]>;
  getAgent(agentId: string): Promise<AgentDto>;
  createAgent(request: CreateAgentRequest): Promise<AgentDto>;
  /** `agent.state_conflict` while the Agent may have a live session; `runtime.capability_missing` for `terminal` on a runtime without one. */
  updateAgentConfig(agentId: string, request: UpdateAgentRequest): Promise<AgentDto>;
  startAgent(agentId: string): Promise<AgentDto>;
  stopAgent(agentId: string): Promise<AgentDto>;
  restartAgent(agentId: string): Promise<AgentDto>;
  /**
   * Holds an idle `READY` structured Agent (ADR 0035): `agent.state_conflict` unless it is `READY` with no turn
   * running, `agent.pause_unsupported` for a terminal Agent.
   */
  pauseAgent(agentId: string): Promise<AgentDto>;
  /** Takes a `PAUSED` Agent back to `READY`; `agent.state_conflict` for any other state but `READY`. */
  resumeAgent(agentId: string): Promise<AgentDto>;
  /** `agent.state_conflict` while the Agent may have a live session; `agent.not_found` once it is gone. */
  removeAgent(agentId: string): Promise<void>;
  /** The model names the New agent dialog offers for a runtime: none when the runtime declares no list; `runtime.models_unavailable` when its CLI cannot list them. */
  listRuntimeModels(runtimeId: string): Promise<string[]>;
  listProcesses(): Promise<ProcessDto[]>;
  /** Every Objective with its Tasks, oldest first. */
  listObjectives(): Promise<ObjectiveDto[]>;
  /** Every conversation with the orchestrator, oldest first; the last one is the current chat. */
  listConversations(): Promise<ConversationDto[]>;
  /** Starts a new conversation: the Objectives given from now on go to it; the earlier ones stay listed. */
  createConversation(): Promise<ConversationDto>;
  /** The Tasks come back `CREATED` or `READY`: the Core's dispatcher hands them to Agents afterwards. */
  createObjective(request: CreateObjectiveRequest): Promise<ObjectiveDto>;
  /** Also cancels the Tasks that depend on it. Rejects with `task.state_conflict` for a Task that completed or failed. */
  cancelTask(taskId: string): Promise<TaskDto>;
  /**
   * A person approves a `BLOCKED` Task (ADR 0020): `COMPLETED` with its last result, the decision recorded.
   * `executionId` is the attempt they looked at: the Core refuses a Task that has moved on, and answers a
   * repeat of a recorded decision with the Task as it is.
   */
  approveTask(taskId: string, executionId?: string | null, note?: string): Promise<TaskDto>;
  /** A person asks for a new attempt of a `BLOCKED` Task; `executionId` as for `approveTask`. */
  retryTask(taskId: string, executionId?: string | null, note?: string): Promise<TaskDto>;
  /** Cancels every Task of the Objective that has not ended. */
  cancelObjective(objectiveId: string): Promise<ObjectiveDto>;
  /** Nothing of the Objective starts until it is resumed; `policy` defaults to `drain`. Idempotent. */
  pauseObjective(objectiveId: string, policy?: PausePolicy, note?: string): Promise<ObjectiveDto>;
  /** Idempotent: resuming an Objective that runs changes nothing. */
  resumeObjective(objectiveId: string, note?: string): Promise<ObjectiveDto>;
  /**
   * Moves a Task that waits to another Agent of its project, or to none (`toAgentId` `null`: any eligible
   * Agent). `executionId` is the attempt they looked at, as for `approveTask`.
   */
  reassignTask(taskId: string, toAgentId: string | null, executionId?: string | null, note?: string): Promise<TaskDto>;
  /** With `references`, the Core checks each one and tells the agent where the files are and what the tasks are. */
  sendToAgent(agentId: string, input: string, references?: ReferenceInput[], voice?: VoiceClipDto): Promise<void>;
  agentOutput(agentId: string, after: number | null): Promise<OutputSliceDto>;
  /** The Agent's `ACTIVE` terminal session, or `null` (structured Agent, or no live session). */
  agentTerminal(agentId: string): Promise<TerminalInfoDto | null>;
  /** Long poll: resolves once there are bytes after `after`, or after at most ~250 ms with none. */
  readTerminal(agentId: string, sessionId: string, after: number | null): Promise<TerminalSliceDto>;
  /** `data` is 1 to 16 KiB of UTF-8 text, control characters included. */
  writeTerminal(agentId: string, sessionId: string, data: string): Promise<void>;
  resizeTerminal(agentId: string, sessionId: string, cols: number, rows: number): Promise<void>;
  /** The remote MCP authorization requests waiting for the user, oldest first. */
  listPendingAuthorizations(): Promise<PendingAuthorizationDto[]>;
  /** Rejects with `oauth.request_not_found` when the request expired or was decided already. */
  /** Approving needs `userCode`, the code the browser page that started the request shows (`oauth.code_mismatch` otherwise, and nothing changes). */
  decideAuthorization(requestId: string, approve: boolean, userCode?: string): Promise<void>;
  /** The remote MCP clients the user approved. */
  listMcpClients(): Promise<ConnectedClientDto[]>;
  /** Rejects with `oauth.client_not_found` when there is no such client. */
  revokeMcpClient(clientId: string): Promise<void>;
  /** Whether local MCP clients may use the user token; rejects with `mcp.disabled` while the server is off. */
  localTokenStatus(): Promise<LocalTokenDto>;
  setLocalTokenEnabled(enabled: boolean): Promise<LocalTokenDto>;
  /** A new user token; the old value stops working at once. */
  regenerateLocalToken(): Promise<LocalTokenDto>;
  /** The user token's value, for Copy; the only place the window reads it. */
  revealLocalToken(): Promise<string>;
  /**
   * The skills of the global folder and of every Project (the Core scans the folders on each call), the folders that
   * are not valid skills and the name conflicts. With `agentId` the answer also has that Agent's effective set
   * (`effective`); rejects with `agent.not_found` for an unknown Agent.
   */
  listSkills(agentId: string | null): Promise<SkillsDto>;
  /**
   * Enabling approves the content whose `fingerprint` the listing showed, so it also settles a `changed` one; disabling
   * ignores it. Rejects with `skill.changed_since_listed` when the folder changed after that listing, `skill.not_found`
   * or `skill.invalid_manifest`.
   */
  setSkillEnabled(skillId: string, enabled: boolean, fingerprint: string): Promise<void>;
  /**
   * The collaboration of a project (WIT-22): whether it is on, why it cannot work (`problem`), who takes part and how
   * each stands, and the latest delegations and messages. Rejects with `project.not_found`.
   */
  getCollaboration(projectId: string): Promise<CollaborationDto>;
  /**
   * Turns the collaboration of a project on or off. Rejects with `collaboration.mcp_off` or `collaboration.cli_missing`
   * when it cannot be turned on. Agents already running join after a restart.
   */
  setCollaboration(projectId: string, enabled: boolean): Promise<CollaborationDto>;
  /** The main group's posts after `after`, oldest first; without it, the newest ones (WIT-47). */
  readGroup(after?: number): Promise<GroupReadDto>;
  /**
   * Posts in the main group as the person: every running agent is told, or only those mentioned as `@Name`. Rejects
   * with `group.empty` or `group.payload_too_large`; a file or task in `references` that is not there rejects it with
   * `reference.*`.
   */
  postToGroup(text: string, references?: ReferenceInput[], voice?: VoiceClipDto): Promise<GroupPostDto>;
  /** How dictation works now (WIT-48). */
  speechStatus(): Promise<SpeechStatusDto>;
  /** Starts installing local Whisper in the background; `speechStatus` follows it. */
  installWhisper(): Promise<void>;
  /** The text local Whisper hears in `wav` (16 kHz mono PCM), helped by `vocabulary` (names to spell as Cortex does). */
  transcribeVoice(wav: Uint8Array, vocabulary: string[]): Promise<string>;
  /** Starts Windows speech recognition on the default microphone (the fallback without Whisper). */
  startDictation(): Promise<void>;
  /** Stops the Windows dictation and returns what it heard. */
  stopDictation(): Promise<string>;
  cancelDictation(): Promise<void>;
  /** Keeps a recorded clip (WebM or Ogg audio) in the workspace; resolves to its id. */
  saveVoiceClip(audio: Uint8Array): Promise<string>;
  /** The bytes of a kept clip; rejects with `voice.clip_not_found` once it is no longer kept. */
  readVoiceClip(id: string): Promise<ArrayBuffer>;
  /** The files of the projects whose path holds `query`, best matches first (at most 50). */
  searchProjectFiles(query: string): Promise<FileMatchDto[]>;
  /** The hooks read from `hooks.json` at boot, valid or not, and their latest runs (newest first). */
  listHooks(): Promise<HooksDto>;
  /**
   * The behaviours read from `behaviors.json` at boot, the ignored permission requests and the conflicts. With
   * `agentId` the answer also has what they decide for that Agent; rejects with `agent.not_found` for an unknown Agent.
   */
  listBehaviours(agentId: string | null): Promise<BehavioursDto>;
  /** Turns a behaviour on or off; it applies at once. Rejects with `behavior.not_found`. */
  setBehaviourEnabled(name: string, enabled: boolean): Promise<BehavioursDto>;
  /**
   * Adds `entry`, shaped like an entry of `behaviors.json`, or replaces the behaviour of its name. Rejects with
   * `behavior.invalid` (and writes nothing) when it is not valid.
   */
  saveBehaviour(entry: Record<string, unknown>): Promise<BehavioursDto>;
  removeBehaviour(name: string): Promise<BehavioursDto>;
  /** The hooks of the agent CLIs, global and of each Project (WIT-61). */
  listCliHooks(): Promise<CliHooksDto>;
  /** Off keeps a copy of the entry in Cortex and takes it out of the CLI's file; on puts it back. */
  setCliHookEnabled(id: string, enabled: boolean): Promise<CliHooksDto>;
  removeCliHook(id: string): Promise<CliHooksDto>;
  /** The agent CLIs and the install job (ADR 0015). A CLI never checked is checked in the background: read again to see the result. */
  runtimeSetup(): Promise<RuntimeSetupDto>;
  /** Checks every CLI again in the background. */
  checkRuntimeSetup(): Promise<void>;
  /**
   * What each CLI reports about its plan limits (ADR 0042), from the monitor's cache; never waits for a CLI. A CLI whose
   * cache ran out is read in the background (`checking`/`refreshing` until it ends): read again to see it.
   */
  usageSnapshot(): Promise<UsageDto>;
  /** Like `usageSnapshot`, but every CLI is read again now (the Refresh button). */
  refreshUsage(): Promise<UsageDto>;
  /** The accounts of the CLIs (ADR 0059), with their quotas as Cortex last read them. */
  listCliAccounts(): Promise<CliAccountsDto>;
  /** Adds an account and opens the CLI's own sign-in window for it. `accounts.invalid_label`. */
  addCliAccount(runtimeId: string, label: string): Promise<CliAccountsDto>;
  signInCliAccount(accountId: string): Promise<CliAccountsDto>;
  /** Removes the account and its sign-in. `accounts.in_use` while an agent runs on it. */
  removeCliAccount(accountId: string): Promise<CliAccountsDto>;
  setCliAccountEnabled(accountId: string, enabled: boolean): Promise<CliAccountsDto>;
  /** New sessions of its runtime start on it while it has room. */
  selectCliAccount(accountId: string): Promise<CliAccountsDto>;
  /** Ties an agent to one account; `null` leaves the choice to Cortex. */
  pinCliAccount(agentId: string, accountId: string | null): Promise<CliAccountsDto>;
  /** Asks the providers for the quota now: of one account, or of all with `null`. */
  refreshCliAccounts(accountId: string | null): Promise<CliAccountsDto>;
  setCliAccountSettings(settings: CliAccountSettingsDto): Promise<CliAccountsDto>;
  /**
   * Starts a background job that runs the official installer of each CLI. Rejects with `setup.busy` while a job runs,
   * `setup.unknown_runtime` or `setup.nothing_selected`.
   */
  installRuntimes(runtimeIds: string[]): Promise<void>;
  /** Ends the running installer; harmless without a job. */
  cancelRuntimeInstall(): Promise<void>;
  /** Records that the first-run setup was done or skipped. */
  finishRuntimeSetup(): Promise<void>;
  /** Ponytail on this machine (WIT-59), read from files; the page asks every few seconds. */
  ponytailStatus(): Promise<PonytailViewDto>;
  /** Installs or updates Ponytail with each runtime's CLI, as the install job. Rejects with `setup.busy` or `ponytail.not_installable`. */
  installPonytail(runtimeIds: string[]): Promise<void>;
  /** The Obscura browser and its sessions (WIT-59). */
  browserView(): Promise<BrowserViewDto>;
  /** Downloads the pinned Obscura archive, checks its SHA-256 and installs it, as the install job. */
  installBrowser(): Promise<void>;
  /** Ends a browser session and its process tree. */
  closeBrowserSession(sessionId: string): Promise<void>;
  /** The settings the Core reads (S13.1): Automatic Decisions, the Default Model, the router. */
  getSettings(): Promise<SettingsDto>;
  /** Applied at once; `settings.invalid` for a Default Model the runtimes do not offer. Waiting approvals stay as they are. */
  updateSettings(automaticDecisions: boolean, defaultModel: string): Promise<SettingsDto>;
  /** The tool permission requests waiting for the user (oldest first), then the latest decided ones. */
  listApprovals(): Promise<ApprovalDto[]>;
  /** `approval.not_found` or `approval.already_decided` when it no longer waits. */
  decideApproval(approvalId: string, allow: boolean): Promise<ApprovalDto>;
  /** The latest snapshot of each project that has one (ADR 0043), newest first. */
  listSnapshots(): Promise<SnapshotDto[]>;
  /**
   * Puts every project back as its latest snapshot had it. The state it had is snapshotted first, so another call
   * undoes it. Rejects with `snapshot.none` and `snapshot.agents_running` (stop the agents first).
   */
  restoreSnapshots(): Promise<RestoredProjectDto[]>;
  /** Whether YOLO is on (ADR 0043): never saved, so it is off after every start of Cortex. */
  getYolo(): Promise<boolean>;
  /** Turns YOLO on or off. While on, every permission request of a Worker is allowed at once, and what waits is allowed when it is turned on. Resolves with the new state. */
  setYolo(enabled: boolean): Promise<boolean>;
  /** The desktop's per-user preferences, with the real state of launch at sign-in. */
  getPreferences(): Promise<PreferencesDto>;
  /** `preferences.invalid_workspace` for a default workspace that cannot be one; nothing is opened now. */
  updatePreferences(preferences: PreferencesUpdate): Promise<PreferencesDto>;
  /**
   * The progress of the getting-started guide and the answers of its interview. Rejects with `storage.corrupt_record`
   * for a saved record that cannot be read; `{ kind: "reset" }` replaces it.
   */
  getOnboarding(): Promise<OnboardingDto>;
  /**
   * One step through the guide; resolves to the progress after it. `onboarding.invalid_answer` for a value the question
   * does not offer. When the write fails nothing changed, and the same step can be sent again.
   */
  updateOnboarding(change: OnboardingChange): Promise<OnboardingDto>;
  /** Whether this launch invites feedback. Asked once per launch: any later question answers false. */
  feedbackInvitationDue(): Promise<boolean>;
  /** Records a feedback entry the beta backend confirmed; the invitation never returns after it. */
  recordFeedbackSubmitted(): Promise<void>;
  /** The activation code of this install, or null before the first start asked for it. */
  betaAccessToken(): Promise<string | null>;
  /** Keeps the activation code the beta service accepted; `beta.token_invalid` for a malformed one. */
  storeBetaAccessToken(token: string): Promise<void>;
  /** Opens the logs folder of the workspace in Explorer. */
  openLogsFolder(): Promise<void>;
  /** Opens an app installer link in the browser; the Core refuses any link that is not an app download. */
  openDownloadUrl(url: string): Promise<void>;
  /**
   * The Cortex account (Session 02): signed in or not, with what, never a token. A saved sign-in that ran out is
   * refreshed or cleared (`expired`). Signing in is optional: nothing local depends on it.
   */
  accountStatus(): Promise<AccountDto>;
  /**
   * The signed-in account's photo as a `data:` URI (PNG, JPEG, GIF or WebP), or null when signed out, when the account
   * has none, or when it could not be fetched. Never a remote URL.
   */
  accountAvatar(): Promise<string | null>;
  /**
   * Signs in with `provider` in the browser and resolves once it is done. Rejects with `auth.cancelled` (the person or
   * `cancelSignIn` stopped it), `auth.timed_out`, `auth.in_progress` (another attempt runs), `auth.provider_unavailable`,
   * `auth.unreachable`, `auth.service_failed`, `auth.callback_failed`, `auth.browser_failed`, `auth.unknown_provider`
   * or `auth.vault_unavailable`. A failed attempt keeps the previous sign-in.
   */
  signIn(provider: ProviderId): Promise<AccountDto>;
  /** Stops the sign-in or linking in progress, which then rejects with `auth.cancelled`; harmless without one. */
  cancelSignIn(): Promise<void>;
  /**
   * Links another sign-in method to the account, in the browser. Rejects with `auth.not_signed_in`,
   * `auth.already_linked`, `auth.identity_in_use` (it belongs to another Cortex account), `auth.account_mismatch`,
   * `auth.linking_unavailable`, `auth.email_not_confirmed`, `auth.session_expired`, and the failures of `signIn`.
   */
  linkIdentity(provider: ProviderId): Promise<AccountDto>;
  /**
   * Removes a sign-in method. Rejects with `auth.last_method` for the only one, `auth.identity_not_found`,
   * `auth.not_signed_in`, `auth.session_expired`, `auth.linking_unavailable`, `auth.unreachable` or
   * `auth.service_failed`.
   */
  unlinkIdentity(identityId: string): Promise<AccountDto>;
  /** Signs out on this computer; the local sign-in is always cleared, and projects and agents are not touched. */
  signOut(): Promise<AccountDto>;
  /**
   * Whether Cortex is connected to GitHub repositories (Session 06, ADR 0041), as whom and with which permission. A
   * different authorization from the account: asks GitHub nothing, and a token never reaches the window.
   */
  githubStatus(): Promise<GitHubDto>;
  /**
   * Asks GitHub for a code and opens its page in the browser. Nothing is kept until `githubFinishConnect` ends. Rejects
   * with `github.not_configured` (a build without a GitHub App), `github.in_progress` or `github.unreachable`. Call it
   * only after the person agreed to the consent.
   */
  githubBeginConnect(): Promise<ConnectPromptDto>;
  /**
   * Blocks until the person finishes at GitHub (up to about 15 minutes). Rejects with `github.cancelled`
   * (`githubCancel` stopped it), `github.code_expired`, `github.unreachable` or `github.vault_unavailable`.
   */
  githubFinishConnect(): Promise<GitHubDto>;
  /** Cancels the connection waiting for the person; false when none was. */
  githubCancel(): Promise<boolean>;
  /** Forgets the authorization here; checkouts, projects, links and the account are not touched. */
  githubDisconnect(): Promise<GitHubDto>;
  /** Opens a page of GitHub by name: `install` (which repositories the App sees) or `revoke`. */
  githubOpenPage(page: GitHubPage): Promise<void>;
  /**
   * The repositories the GitHub App can reach, bounded. Rejects with `github.not_connected`,
   * `github.authorization_expired`, `github.permission_missing`, `github.rate_limited` or `github.unreachable`.
   */
  githubRepositories(): Promise<RepositoryListDto>;
  /** The branches of `fullName` (`owner/name`) on GitHub, bounded; the failures of `githubRepositories` and `github.repository_not_accessible`. */
  githubBranches(fullName: string): Promise<BranchListDto>;
  /** The link of a project and both sources of truth, each reporting its own failure inside the answer. */
  projectGithub(projectId: string): Promise<ProjectGitHubDto>;
  /**
   * Makes the project follow `branch` of `fullName`. Rejects with `github.remote_mismatch` (no remote of the folder
   * points to that repository), `github.invalid_link`, `github.branch_not_found` and the failures of `githubBranches`.
   * Nothing is cloned, fetched or changed in the folder.
   */
  setProjectGithubLink(projectId: string, repositoryId: number, fullName: string, branch: string): Promise<GitHubLinkDto>;
  /** Stops following a GitHub repository; the folder and the connection are untouched. */
  clearProjectGithubLink(projectId: string): Promise<void>;
  /**
   * The working tree of the project's Git repository, from Git only. Rejects with `repository.not_a_repository`,
   * `repository.git_missing` or `repository.unreadable`.
   */
  repositoryChanges(projectId: string): Promise<RepositoryChangesDto>;
  /** The latest commits of the project's repository, newest first, bounded; the failures of `repositoryChanges`. */
  repositoryHistory(projectId: string): Promise<CommitDto[]>;
  /**
   * The diff of one changed file against `HEAD`, for the window only: never stored or sent to an agent. Rejects with
   * `repository.path_not_changed` for a path that is not among the changes.
   */
  repositoryDiff(projectId: string, path: string): Promise<FileDiffDto>;
  /** Resolves to the function that cancels the subscription. */
  onEvent(handler: (event: CortexEventDto) => void): Promise<() => void>;
}

/**
 * The host window, for the title bar the UI draws when the window has no
 * native frame (Windows, `tauri.windows.conf.json`). Dragging and
 * double-click to maximize need no method: the host handles the elements
 * marked `data-tauri-drag-region`.
 */
export interface DesktopWindow {
  /** Whether the window opened without the native frame, so the UI draws minimize, maximize and close. */
  isFrameless(): Promise<boolean>;
  isMaximized(): Promise<boolean>;
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  /** The native close button's path: the window closes and the Core shuts down. */
  close(): Promise<void>;
  /** Resolves to the function that cancels the subscription. */
  onResized(handler: () => void): Promise<() => void>;
}
