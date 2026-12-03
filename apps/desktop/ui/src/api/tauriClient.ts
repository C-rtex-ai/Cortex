import { getVersion } from "@tauri-apps/api/app";
import { invoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";

import type { CortexClient, DesktopWindow } from "./client";
import { toErrorDto } from "./errors";
import type { CortexEventDto } from "./types";

const EVENT_NAME = "cortex://event";

/** The version of this Cortex build, as the desktop app reports it. */
export function appVersion(): Promise<string> {
  return getVersion();
}

/** Whether the page runs in the desktop app; in a plain browser (the dev server) no Core is behind it. */
export function inDesktopApp(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function call<T>(command: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  if (!inDesktopApp()) {
    // Said plainly, instead of the JavaScript error of a missing bridge (QUAL-009).
    throw {
      code: "ipc.no_desktop",
      category: "user",
      message: "This page is not running inside the Cortex desktop app",
      remediation: "Open Cortex from its desktop app: a browser has no Cortex Core behind this page.",
      causes: [],
      correlation_id: "",
    };
  }
  try {
    return await (options ? invoke<T>(command, args, options) : invoke<T>(command, args));
  } catch (reason) {
    throw toErrorDto(reason);
  }
}

async function pickWorkspaceFolder(): Promise<string | null> {
  try {
    return await open({ directory: true, multiple: false, title: "Choose the workspace folder" });
  } catch (reason) {
    throw toErrorDto(reason);
  }
}

async function pickProjectFolder(): Promise<string | null> {
  try {
    return await open({ directory: true, multiple: false, title: "Choose the project folder" });
  } catch (reason) {
    throw toErrorDto(reason);
  }
}

export const tauriClient: CortexClient = {
  coreStatus: () => call("core_status"),
  resetConfiguration: () => call("reset_configuration"),
  listWorkspaces: () => call("list_workspaces"),
  switchWorkspace: (path) => call("switch_workspace", { path }),
  pickWorkspaceFolder,
  pickProjectFolder,
  listProjects: () => call("list_projects"),
  createProject: (request) => call("create_project", { request }),
  inspectProject: (projectId) => call("inspect_project", { projectId }),
  listAgentConversations: () => call("list_agent_conversations"),
  readAgentConversation: (agentId, otherAgentId) => call("read_agent_conversation", { agentId, otherAgentId }),
  listCodeGraphs: () => call("list_code_graphs"),
  refreshCodeGraph: (projectId) => call("refresh_code_graph", { projectId }),
  setProjectInstruction: (projectId, path, include, fingerprint) =>
    call("set_project_instruction", { projectId, path, fingerprint: include ? fingerprint : null }),
  removeProject: (projectId) => call("remove_project", { projectId }),
  listRuntimes: () => call("list_runtimes"),
  listAgents: () => call("list_agents"),
  getAgent: (agentId) => call("get_agent", { agentId }),
  createAgent: (request) => call("create_agent", { request }),
  updateAgentConfig: (agentId, request) => call("update_agent_config", { agentId, request }),
  startAgent: (agentId) => call("start_agent", { agentId }),
  stopAgent: (agentId) => call("stop_agent", { agentId }),
  restartAgent: (agentId) => call("restart_agent", { agentId }),
  pauseAgent: (agentId) => call("pause_agent", { agentId }),
  resumeAgent: (agentId) => call("resume_agent", { agentId }),
  removeAgent: (agentId) => call("remove_agent", { agentId }),
  listRuntimeModels: (runtimeId) => call("list_runtime_models", { runtimeId }),
  listProcesses: () => call("list_processes"),
  listObjectives: () => call("list_objectives"),
  listConversations: () => call("list_conversations"),
  createConversation: () => call("create_conversation"),
  createObjective: (request) => call("create_objective", { request }),
  cancelTask: (taskId) => call("cancel_task", { taskId }),
  approveTask: (taskId, executionId, note) =>
    call("approve_task", { taskId, executionId: executionId ?? null, note: note ?? null }),
  retryTask: (taskId, executionId, note) =>
    call("retry_task", { taskId, executionId: executionId ?? null, note: note ?? null }),
  cancelObjective: (objectiveId) => call("cancel_objective", { objectiveId }),
  pauseObjective: (objectiveId, policy, note) =>
    call("pause_objective", { objectiveId, policy: policy ?? null, note: note ?? null }),
  resumeObjective: (objectiveId, note) => call("resume_objective", { objectiveId, note: note ?? null }),
  reassignTask: (taskId, toAgentId, executionId, note) =>
    call("reassign_task", { taskId, toAgentId, executionId: executionId ?? null, note: note ?? null }),
  sendToAgent: (agentId, input, references, voice) => call("send_to_agent", { agentId, input, references, voice }),
  agentOutput: (agentId, after) => call("agent_output", { agentId, after }),
  agentTerminal: (agentId) => call("agent_terminal", { agentId }),
  readTerminal: (agentId, sessionId, after) => call("read_terminal", { agentId, sessionId, after }),
  writeTerminal: (agentId, sessionId, data) => call("write_terminal", { agentId, sessionId, data }),
  resizeTerminal: (agentId, sessionId, cols, rows) =>
    call("resize_terminal", { agentId, sessionId, cols, rows }),
  listPendingAuthorizations: () => call("list_pending_authorizations"),
  decideAuthorization: (requestId, approve, userCode) =>
    call("decide_authorization", { requestId, approve, userCode: userCode ?? null }),
  listMcpClients: () => call("list_mcp_clients"),
  revokeMcpClient: (clientId) => call("revoke_mcp_client", { clientId }),
  localTokenStatus: () => call("local_token_status"),
  setLocalTokenEnabled: (enabled) => call("set_local_token_enabled", { enabled }),
  regenerateLocalToken: () => call("regenerate_local_token"),
  revealLocalToken: () => call("reveal_local_token"),
  listSkills: (agentId) => call("list_skills", { agentId }),
  setSkillEnabled: (skillId, enabled, fingerprint) =>
    call("set_skill_enabled", { skillId, fingerprint: enabled ? fingerprint : null }),
  getCollaboration: (projectId) => call("get_collaboration", { projectId }),
  setCollaboration: (projectId, enabled) => call("set_collaboration", { projectId, enabled }),
  readGroup: (after) => call("read_group", { after: after ?? null }),
  postToGroup: (text, references, voice) => call("post_to_group", { text, references, voice }),
  speechStatus: () => call("speech_status"),
  installWhisper: () => call("install_whisper"),
  // Audio crosses the bridge as raw bytes; the vocabulary rides in a header, which holds ASCII only.
  transcribeVoice: (wav, vocabulary) =>
    call("transcribe_voice", wav, { headers: { "cortex-vocabulary": encodeURIComponent(JSON.stringify(vocabulary)) } }),
  startDictation: () => call("start_dictation"),
  stopDictation: () => call("stop_dictation"),
  cancelDictation: () => call("cancel_dictation"),
  saveVoiceClip: (audio) => call("save_voice_clip", audio),
  readVoiceClip: (id) => call("read_voice_clip", { id }),
  searchProjectFiles: (query) => call("search_project_files", { query }),
  listHooks: () => call("list_hooks"),
  listBehaviours: (agentId) => call("list_behaviors", { agentId }),
  setBehaviourEnabled: (name, enabled) => call("set_behavior_enabled", { name, enabled }),
  saveBehaviour: (entry) => call("save_behavior", { entry }),
  removeBehaviour: (name) => call("remove_behavior", { name }),
  listCliHooks: () => call("list_cli_hooks"),
  setCliHookEnabled: (id, enabled) => call("set_cli_hook_enabled", { id, enabled }),
  removeCliHook: (id) => call("remove_cli_hook", { id }),
  runtimeSetup: () => call("runtime_setup"),
  checkRuntimeSetup: () => call("check_runtime_setup"),
  usageSnapshot: () => call("usage_snapshot"),
  refreshUsage: () => call("refresh_usage"),
  listCliAccounts: () => call("list_cli_accounts"),
  addCliAccount: (runtimeId, label) => call("add_cli_account", { runtimeId, label }),
  signInCliAccount: (accountId) => call("sign_in_cli_account", { accountId }),
  removeCliAccount: (accountId) => call("remove_cli_account", { accountId }),
  setCliAccountEnabled: (accountId, enabled) => call("set_cli_account_enabled", { accountId, enabled }),
  selectCliAccount: (accountId) => call("select_cli_account", { accountId }),
  pinCliAccount: (agentId, accountId) => call("pin_cli_account", { agentId, accountId }),
  refreshCliAccounts: (accountId) => call("refresh_cli_accounts", { accountId }),
  setCliAccountSettings: (settings) => call("set_cli_account_settings", { settings }),
  installRuntimes: (runtimeIds) => call("install_runtimes", { runtimeIds }),
  cancelRuntimeInstall: () => call("cancel_runtime_install"),
  ponytailStatus: () => call("ponytail_status"),
  installPonytail: (runtimeIds) => call("install_ponytail", { runtimeIds }),
  browserView: () => call("browser_view"),
  installBrowser: () => call("install_browser"),
  closeBrowserSession: (sessionId) => call("close_browser_session", { sessionId }),
  finishRuntimeSetup: () => call("finish_runtime_setup"),
  getSettings: () => call("get_settings"),
  updateSettings: (automaticDecisions, defaultModel) => call("update_settings", { automaticDecisions, defaultModel }),
  listApprovals: () => call("list_approvals"),
  decideApproval: (approvalId, allow) => call("decide_approval", { approvalId, allow }),
  listSnapshots: () => call("list_snapshots"),
  restoreSnapshots: () => call("restore_snapshots"),
  getYolo: () => call("get_yolo"),
  setYolo: (enabled) => call("set_yolo", { enabled }),
  getPreferences: () => call("get_preferences"),
  updatePreferences: (preferences) => call("update_preferences", { preferences }),
  getOnboarding: () => call("get_onboarding"),
  updateOnboarding: (change) => call("update_onboarding", { change }),
  feedbackInvitationDue: () => call("feedback_invitation_due"),
  recordFeedbackSubmitted: () => call("record_feedback_submitted"),
  betaAccessToken: () => call("beta_access_token"),
  storeBetaAccessToken: (token) => call("store_beta_access_token", { token }),
  openLogsFolder: () => call("open_logs_folder"),
  openDownloadUrl: (url) => call("open_download_url", { url }),
  accountStatus: () => call("account_status"),
  accountAvatar: () => call("account_avatar"),
  signIn: (provider) => call("sign_in", { provider }),
  cancelSignIn: () => call("cancel_sign_in"),
  linkIdentity: (provider) => call("link_identity", { provider }),
  unlinkIdentity: (identityId) => call("unlink_identity", { identityId }),
  signOut: () => call("sign_out"),
  githubStatus: () => call("github_status"),
  githubBeginConnect: () => call("github_begin_connect"),
  githubFinishConnect: () => call("github_finish_connect"),
  githubCancel: () => call("github_cancel"),
  githubDisconnect: () => call("github_disconnect"),
  githubOpenPage: (page) => call("github_open_page", { page }),
  githubRepositories: () => call("github_repositories"),
  githubBranches: (fullName) => call("github_branches", { fullName }),
  projectGithub: (projectId) => call("project_github", { projectId }),
  setProjectGithubLink: (projectId, repositoryId, fullName, branch) =>
    call("set_project_github_link", { projectId, repositoryId, fullName, branch }),
  clearProjectGithubLink: (projectId) => call("clear_project_github_link", { projectId }),
  repositoryChanges: (projectId) => call("repository_changes", { projectId }),
  repositoryHistory: (projectId) => call("repository_history", { projectId }),
  repositoryDiff: (projectId, path) => call("repository_diff", { projectId, path }),
  onEvent: (handler) => listen<CortexEventDto>(EVENT_NAME, (event) => handler(event.payload)),
};

export const tauriDesktopWindow: DesktopWindow = {
  isFrameless: async () => !(await getCurrentWindow().isDecorated()),
  isMaximized: () => getCurrentWindow().isMaximized(),
  minimize: () => getCurrentWindow().minimize(),
  toggleMaximize: () => getCurrentWindow().toggleMaximize(),
  close: () => getCurrentWindow().close(),
  onResized: (handler) => getCurrentWindow().onResized(() => handler()),
};
