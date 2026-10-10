import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import type { CortexClient } from "./client";
import { toErrorDto } from "./errors";
import type { CortexEventDto } from "./types";

const EVENT_NAME = "cortex://event";

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (reason) {
    throw toErrorDto(reason);
  }
}

export const tauriClient: CortexClient = {
  coreStatus: () => call("core_status"),
  listProjects: () => call("list_projects"),
  createProject: (request) => call("create_project", { request }),
  listRuntimes: () => call("list_runtimes"),
  listAgents: () => call("list_agents"),
  getAgent: (agentId) => call("get_agent", { agentId }),
  createAgent: (request) => call("create_agent", { request }),
  startAgent: (agentId) => call("start_agent", { agentId }),
  stopAgent: (agentId) => call("stop_agent", { agentId }),
  restartAgent: (agentId) => call("restart_agent", { agentId }),
  listProcesses: () => call("list_processes"),
  sendToAgent: (agentId, input) => call("send_to_agent", { agentId, input }),
  agentOutput: (agentId, after) => call("agent_output", { agentId, after }),
  agentTerminal: (agentId) => call("agent_terminal", { agentId }),
  readTerminal: (agentId, sessionId, after) => call("read_terminal", { agentId, sessionId, after }),
  writeTerminal: (agentId, sessionId, data) => call("write_terminal", { agentId, sessionId, data }),
  resizeTerminal: (agentId, sessionId, cols, rows) =>
    call("resize_terminal", { agentId, sessionId, cols, rows }),
  onEvent: (handler) => listen<CortexEventDto>(EVENT_NAME, (event) => handler(event.payload)),
};
