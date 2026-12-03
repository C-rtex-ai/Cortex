import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { inDesktopApp, tauriClient, tauriDesktopWindow } from "../api/tauriClient";
import type { CortexEventDto } from "../api/types";
import { errorDto } from "./fakeCore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const listenMock = vi.mocked(listen);

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
  // What the desktop app's webview has and a plain browser lacks.
  Object.assign(window, { __TAURI_INTERNALS__: {} });
});

afterEach(() => {
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

// QUAL-009: in a plain browser the page says it needs the desktop app, without calling the bridge.
describe("outside the desktop app", () => {
  it("refuses every call with a plain explanation", async () => {
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;

    expect(inDesktopApp()).toBe(false);
    await expect(tauriClient.coreStatus()).rejects.toMatchObject({
      code: "ipc.no_desktop",
      message: "This page is not running inside the Cortex desktop app",
    });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("tauriClient", () => {
  it.each([
    ["core_status", undefined, () => tauriClient.coreStatus()],
    ["reset_configuration", undefined, () => tauriClient.resetConfiguration()],
    ["list_workspaces", undefined, () => tauriClient.listWorkspaces()],
    ["switch_workspace", { path: "D:\\Cortex\\client-a" }, () => tauriClient.switchWorkspace("D:\\Cortex\\client-a")],
    ["list_projects", undefined, () => tauriClient.listProjects()],
    ["list_runtimes", undefined, () => tauriClient.listRuntimes()],
    ["list_cli_accounts", undefined, () => tauriClient.listCliAccounts()],
    ["add_cli_account", { runtimeId: "codex", label: "Work" }, () => tauriClient.addCliAccount("codex", "Work")],
    ["sign_in_cli_account", { accountId: "a" }, () => tauriClient.signInCliAccount("a")],
    ["remove_cli_account", { accountId: "a" }, () => tauriClient.removeCliAccount("a")],
    ["set_cli_account_enabled", { accountId: "a", enabled: false }, () => tauriClient.setCliAccountEnabled("a", false)],
    ["select_cli_account", { accountId: "a" }, () => tauriClient.selectCliAccount("a")],
    ["pin_cli_account", { agentId: "g", accountId: null }, () => tauriClient.pinCliAccount("g", null)],
    ["refresh_cli_accounts", { accountId: null }, () => tauriClient.refreshCliAccounts(null)],
    ["list_agents", undefined, () => tauriClient.listAgents()],
    ["get_agent", { agentId: "a1" }, () => tauriClient.getAgent("a1")],
    ["start_agent", { agentId: "a1" }, () => tauriClient.startAgent("a1")],
    ["stop_agent", { agentId: "a1" }, () => tauriClient.stopAgent("a1")],
    ["restart_agent", { agentId: "a1" }, () => tauriClient.restartAgent("a1")],
    ["list_processes", undefined, () => tauriClient.listProcesses()],
    ["list_objectives", undefined, () => tauriClient.listObjectives()],
    ["list_conversations", undefined, () => tauriClient.listConversations()],
    ["create_conversation", undefined, () => tauriClient.createConversation()],
    [
      "create_objective",
      {
        request: {
          project_id: "p1",
          title: "Ship it",
          tasks: [{ key: "task", title: "Ship it", description: "Ship it now" }],
        },
      },
      () =>
        tauriClient.createObjective({
          project_id: "p1",
          title: "Ship it",
          tasks: [{ key: "task", title: "Ship it", description: "Ship it now" }],
        }),
    ],
    ["cancel_task", { taskId: "t1" }, () => tauriClient.cancelTask("t1")],
    ["cancel_objective", { objectiveId: "o1" }, () => tauriClient.cancelObjective("o1")],
    [
      "pause_objective",
      { objectiveId: "o1", policy: "interrupt", note: null },
      () => tauriClient.pauseObjective("o1", "interrupt"),
    ],
    [
      "pause_objective",
      { objectiveId: "o1", policy: null, note: "lunch" },
      () => tauriClient.pauseObjective("o1", undefined, "lunch"),
    ],
    ["resume_objective", { objectiveId: "o1", note: null }, () => tauriClient.resumeObjective("o1")],
    [
      "reassign_task",
      { taskId: "t1", toAgentId: "a2", executionId: "e1", note: null },
      () => tauriClient.reassignTask("t1", "a2", "e1"),
    ],
    [
      "reassign_task",
      { taskId: "t1", toAgentId: null, executionId: null, note: "any" },
      () => tauriClient.reassignTask("t1", null, undefined, "any"),
    ],
    ["send_to_agent", { agentId: "a1", input: "hi" }, () => tauriClient.sendToAgent("a1", "hi")],
    ["agent_output", { agentId: "a1", after: null }, () => tauriClient.agentOutput("a1", null)],
    ["agent_output", { agentId: "a1", after: 0 }, () => tauriClient.agentOutput("a1", 0)],
    [
      "create_project",
      { request: { name: "p", root_path: "C:\\p" } },
      () => tauriClient.createProject({ name: "p", root_path: "C:\\p" }),
    ],
    ["inspect_project", { projectId: "p1" }, () => tauriClient.inspectProject("p1")],
    [
      "set_project_instruction",
      { projectId: "p1", path: "AGENTS.md", fingerprint: "fp1" },
      () => tauriClient.setProjectInstruction("p1", "AGENTS.md", true, "fp1"),
    ],
    [
      "set_project_instruction",
      { projectId: "p1", path: "AGENTS.md", fingerprint: null },
      () => tauriClient.setProjectInstruction("p1", "AGENTS.md", false, "fp1"),
    ],
    ["remove_project", { projectId: "p1" }, () => tauriClient.removeProject("p1")],
    [
      "create_agent",
      {
        request: {
          display_name: "n",
          project_id: "p1",
          runtime_id: "claude-code",
          config: {},
          interaction: "terminal",
        },
      },
      () =>
        tauriClient.createAgent({
          display_name: "n",
          project_id: "p1",
          runtime_id: "claude-code",
          config: {},
          interaction: "terminal",
        }),
    ],
    [
      "update_agent_config",
      { agentId: "a1", request: { interaction: "terminal" } },
      () => tauriClient.updateAgentConfig("a1", { interaction: "terminal" }),
    ],
    [
      "update_agent_config",
      { agentId: "a1", request: { interaction: "structured", role: "orchestrator" } },
      () => tauriClient.updateAgentConfig("a1", { interaction: "structured", role: "orchestrator" }),
    ],
    [
      "create_agent",
      {
        request: {
          display_name: "c",
          project_id: "p1",
          runtime_id: "claude-code",
          config: {},
          interaction: "structured",
          role: "orchestrator",
        },
      },
      () =>
        tauriClient.createAgent({
          display_name: "c",
          project_id: "p1",
          runtime_id: "claude-code",
          config: {},
          interaction: "structured",
          role: "orchestrator",
        }),
    ],
    ["pause_agent", { agentId: "a1" }, () => tauriClient.pauseAgent("a1")],
    ["resume_agent", { agentId: "a1" }, () => tauriClient.resumeAgent("a1")],
    ["agent_terminal", { agentId: "a1" }, () => tauriClient.agentTerminal("a1")],
    [
      "read_terminal",
      { agentId: "a1", sessionId: "s1", after: null },
      () => tauriClient.readTerminal("a1", "s1", null),
    ],
    [
      "read_terminal",
      { agentId: "a1", sessionId: "s1", after: 12 },
      () => tauriClient.readTerminal("a1", "s1", 12),
    ],
    [
      "write_terminal",
      { agentId: "a1", sessionId: "s1", data: "ls\r" },
      () => tauriClient.writeTerminal("a1", "s1", "ls\r"),
    ],
    [
      "resize_terminal",
      { agentId: "a1", sessionId: "s1", cols: 100, rows: 30 },
      () => tauriClient.resizeTerminal("a1", "s1", 100, 30),
    ],
    [
      "approve_task",
      { taskId: "t1", executionId: "e1", note: null },
      () => tauriClient.approveTask("t1", "e1"),
    ],
    [
      "retry_task",
      { taskId: "t1", executionId: null, note: "again" },
      () => tauriClient.retryTask("t1", undefined, "again"),
    ],
    ["list_pending_authorizations", undefined, () => tauriClient.listPendingAuthorizations()],
    [
      "decide_authorization",
      { requestId: "r1", approve: true, userCode: "K7MP-4XQ2" },
      () => tauriClient.decideAuthorization("r1", true, "K7MP-4XQ2"),
    ],
    [
      "decide_authorization",
      { requestId: "r1", approve: false, userCode: null },
      () => tauriClient.decideAuthorization("r1", false),
    ],
    ["list_mcp_clients", undefined, () => tauriClient.listMcpClients()],
    ["revoke_mcp_client", { clientId: "c1" }, () => tauriClient.revokeMcpClient("c1")],
    ["local_token_status", undefined, () => tauriClient.localTokenStatus()],
    ["set_local_token_enabled", { enabled: true }, () => tauriClient.setLocalTokenEnabled(true)],
    ["regenerate_local_token", undefined, () => tauriClient.regenerateLocalToken()],
    ["reveal_local_token", undefined, () => tauriClient.revealLocalToken()],
    ["runtime_setup", undefined, () => tauriClient.runtimeSetup()],
    ["check_runtime_setup", undefined, () => tauriClient.checkRuntimeSetup()],
    [
      "install_runtimes",
      { runtimeIds: ["claude-code", "opencode"] },
      () => tauriClient.installRuntimes(["claude-code", "opencode"]),
    ],
    ["cancel_runtime_install", undefined, () => tauriClient.cancelRuntimeInstall()],
    ["finish_runtime_setup", undefined, () => tauriClient.finishRuntimeSetup()],
    ["get_settings", undefined, () => tauriClient.getSettings()],
    [
      "update_settings",
      { automaticDecisions: true, defaultModel: "opus" },
      () => tauriClient.updateSettings(true, "opus"),
    ],
    ["list_approvals", undefined, () => tauriClient.listApprovals()],
    ["decide_approval", { approvalId: "a1", allow: false }, () => tauriClient.decideApproval("a1", false)],
    ["get_preferences", undefined, () => tauriClient.getPreferences()],
    [
      "update_preferences",
      {
        preferences: {
          notify_task_completed: true,
          notify_task_failed: false,
          notify_approval_required: true,
          default_workspace: null,
          card_width: 320,
          card_height: 300,
          launch_at_sign_in: true,
        },
      },
      () =>
        tauriClient.updatePreferences({
          notify_task_completed: true,
          notify_task_failed: false,
          notify_approval_required: true,
          default_workspace: null,
          card_width: 320,
          card_height: 300,
          launch_at_sign_in: true,
        }),
    ],
    ["get_onboarding", undefined, () => tauriClient.getOnboarding()],
    [
      "update_onboarding",
      { change: { kind: "answer", question: "tools", values: ["codex"] } },
      () => tauriClient.updateOnboarding({ kind: "answer", question: "tools", values: ["codex"] }),
    ],
    ["open_logs_folder", undefined, () => tauriClient.openLogsFolder()],
  ])("invokes %s with the arguments of the IPC contract", async (command, args, call) => {
    invokeMock.mockResolvedValue(null);
    await call();
    expect(invokeMock).toHaveBeenCalledWith(command, args);
  });

  it("resolves with what the Core answered", async () => {
    invokeMock.mockResolvedValue([{ project_id: "p1" }]);
    await expect(tauriClient.listProjects()).resolves.toEqual([{ project_id: "p1" }]);
  });

  it("rejects with the ErrorDto the Core sent, intact", async () => {
    const error = errorDto("agent.start_failed", "Claude Code exited", {
      remediation: "Check the install",
      causes: ["exit 1"],
    });
    invokeMock.mockRejectedValue(error);
    await expect(tauriClient.startAgent("a1")).rejects.toEqual(error);
  });

  it("turns a rejection that is not an ErrorDto into an ipc.failed communication error", async () => {
    invokeMock.mockRejectedValue("command start_agent not found");
    await expect(tauriClient.startAgent("a1")).rejects.toMatchObject({
      code: "ipc.failed",
      category: "internal",
      message: "command start_agent not found",
    });
  });

  it("subscribes to cortex://event and hands over the payload", async () => {
    const unlisten = vi.fn();
    listenMock.mockResolvedValue(unlisten);
    const handler = vi.fn();
    const cancel = await tauriClient.onEvent(handler);

    expect(listenMock).toHaveBeenCalledWith("cortex://event", expect.any(Function));
    const payload: CortexEventDto = {
      event_type: "agent.created",
      timestamp: "t",
      correlation_id: "c",
      payload: { agent_id: "a1" },
    };
    listenMock.mock.calls[0][1]({ event: "cortex://event", id: 1, payload });
    expect(handler).toHaveBeenCalledWith(payload);

    cancel();
    expect(unlisten).toHaveBeenCalled();
  });
});

describe("tauriDesktopWindow", () => {
  const host = {
    isDecorated: vi.fn(),
    isMaximized: vi.fn(),
    minimize: vi.fn(),
    toggleMaximize: vi.fn(),
    close: vi.fn(),
    onResized: vi.fn(),
  };

  beforeEach(() => {
    Object.values(host).forEach((method) => method.mockReset());
    vi.mocked(getCurrentWindow).mockReturnValue(host as unknown as ReturnType<typeof getCurrentWindow>);
  });

  it("calls itself frameless when the host window has no decorations", async () => {
    host.isDecorated.mockResolvedValue(false);
    await expect(tauriDesktopWindow.isFrameless()).resolves.toBe(true);
    host.isDecorated.mockResolvedValue(true);
    await expect(tauriDesktopWindow.isFrameless()).resolves.toBe(false);
  });

  it("maps the controls onto the current window", async () => {
    host.isMaximized.mockResolvedValue(true);
    await expect(tauriDesktopWindow.isMaximized()).resolves.toBe(true);
    await tauriDesktopWindow.minimize();
    await tauriDesktopWindow.toggleMaximize();
    await tauriDesktopWindow.close();
    expect(host.minimize).toHaveBeenCalledOnce();
    expect(host.toggleMaximize).toHaveBeenCalledOnce();
    expect(host.close).toHaveBeenCalledOnce();
  });

  it("forwards resizes and hands back the unlisten function", async () => {
    const unlisten = vi.fn();
    host.onResized.mockResolvedValue(unlisten);
    const handler = vi.fn();

    await expect(tauriDesktopWindow.onResized(handler)).resolves.toBe(unlisten);
    host.onResized.mock.calls[0][0]({ event: "tauri://resize", id: 1, payload: { width: 1, height: 1 } });
    expect(handler).toHaveBeenCalledOnce();
  });
});

// WIT-48: voice messages. Audio crosses as raw bytes; the vocabulary rides percent-encoded in a header.
describe("voice", () => {
  const clip = { id: "0123456789abcdef0123456789abcdef", duration_ms: 1200 };

  it("sends the clip a message was dictated from with the message", async () => {
    invokeMock.mockResolvedValue(undefined);
    await tauriClient.sendToAgent("a1", "hi", [], clip);
    expect(invokeMock).toHaveBeenCalledWith("send_to_agent", { agentId: "a1", input: "hi", references: [], voice: clip });
    await tauriClient.postToGroup("hi", undefined, clip);
    expect(invokeMock).toHaveBeenCalledWith("post_to_group", { text: "hi", references: undefined, voice: clip });
  });

  it("sends audio as raw bytes and reads a clip back as bytes", async () => {
    const wav = new Uint8Array([1, 2, 3]);
    invokeMock.mockResolvedValue("heard");
    await expect(tauriClient.transcribeVoice(wav, ["Builder", "João"])).resolves.toBe("heard");
    expect(invokeMock).toHaveBeenCalledWith("transcribe_voice", wav, {
      headers: { "cortex-vocabulary": "%5B%22Builder%22%2C%22Jo%C3%A3o%22%5D" },
    });
    await tauriClient.saveVoiceClip(wav);
    expect(invokeMock).toHaveBeenLastCalledWith("save_voice_clip", wav);
    await tauriClient.readVoiceClip(clip.id);
    expect(invokeMock).toHaveBeenLastCalledWith("read_voice_clip", { id: clip.id });
  });

  it("names the dictation and install commands", async () => {
    invokeMock.mockResolvedValue(undefined);
    for (const [command, run] of [
      ["speech_status", () => tauriClient.speechStatus()],
      ["install_whisper", () => tauriClient.installWhisper()],
      ["start_dictation", () => tauriClient.startDictation()],
      ["stop_dictation", () => tauriClient.stopDictation()],
      ["cancel_dictation", () => tauriClient.cancelDictation()],
    ] as const) {
      await run();
      expect(invokeMock).toHaveBeenLastCalledWith(command, undefined);
    }
  });
});
