import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { tauriClient } from "../api/tauriClient";
import type { CortexEventDto } from "../api/types";
import { errorDto } from "./fakeCore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const listenMock = vi.mocked(listen);

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
});

describe("tauriClient", () => {
  it.each([
    ["core_status", undefined, () => tauriClient.coreStatus()],
    ["list_projects", undefined, () => tauriClient.listProjects()],
    ["list_runtimes", undefined, () => tauriClient.listRuntimes()],
    ["list_agents", undefined, () => tauriClient.listAgents()],
    ["get_agent", { agentId: "a1" }, () => tauriClient.getAgent("a1")],
    ["start_agent", { agentId: "a1" }, () => tauriClient.startAgent("a1")],
    ["stop_agent", { agentId: "a1" }, () => tauriClient.stopAgent("a1")],
    ["restart_agent", { agentId: "a1" }, () => tauriClient.restartAgent("a1")],
    ["list_processes", undefined, () => tauriClient.listProcesses()],
    ["send_to_agent", { agentId: "a1", input: "hi" }, () => tauriClient.sendToAgent("a1", "hi")],
    ["agent_output", { agentId: "a1", after: null }, () => tauriClient.agentOutput("a1", null)],
    ["agent_output", { agentId: "a1", after: 0 }, () => tauriClient.agentOutput("a1", 0)],
    [
      "create_project",
      { request: { name: "p", root_path: "C:\\p" } },
      () => tauriClient.createProject({ name: "p", root_path: "C:\\p" }),
    ],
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
