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
  listAgents: () => call("list_agents"),
  getAgent: (agentId) => call("get_agent", { agentId }),
  createAgent: (request) => call("create_agent", { request }),
  startAgent: (agentId) => call("start_agent", { agentId }),
  stopAgent: (agentId) => call("stop_agent", { agentId }),
  sendToAgent: (agentId, input) => call("send_to_agent", { agentId, input }),
  agentOutput: (agentId, after) => call("agent_output", { agentId, after }),
  onEvent: (handler) => listen<CortexEventDto>(EVENT_NAME, (event) => handler(event.payload)),
};
