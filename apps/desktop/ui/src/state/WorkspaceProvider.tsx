import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import type { ErrorDto, WorkspacesDto } from "../api/types";

/** A switch that did not reach its target: the previous workspace runs again (ADR 0017). */
export interface WorkspaceSwitchFailure {
  target: string;
  error: ErrorDto;
}

export interface WorkspaceApi {
  listWorkspaces(): Promise<WorkspacesDto>;
  /**
   * Resolves once the Core changed, and every view then reloads from it; rejects with the `ErrorDto` of a refused
   * target, with nothing changed.
   */
  switchWorkspace(path: string): Promise<void>;
  /** The folder the user picks in the native dialog, `null` when they cancel. */
  pickWorkspaceFolder(): Promise<string | null>;
  /** The last switch that did not reach its target, until dismissed. */
  failure: WorkspaceSwitchFailure | null;
  dismissFailure(): void;
}

const WorkspaceContext = createContext<WorkspaceApi | null>(null);

export function useWorkspace(): WorkspaceApi {
  const api = useContext(WorkspaceContext);
  if (!api) throw new Error("useWorkspace must be used inside <WorkspaceProvider>");
  return api;
}

/**
 * Lives above the views of one Core so it outlives a switch: `onSwitched` makes the app reload them from the new Core,
 * and the failure of a switch is still here for them to show.
 */
export function WorkspaceProvider({
  client,
  onSwitched,
  children,
}: {
  client: CortexClient;
  onSwitched: () => void;
  children: ReactNode;
}) {
  const [failure, setFailure] = useState<WorkspaceSwitchFailure | null>(null);

  const switchWorkspace = useCallback(
    async (path: string) => {
      const result = await client.switchWorkspace(path);
      setFailure(result.error ? { target: path, error: result.error } : null);
      onSwitched();
    },
    [client, onSwitched],
  );
  const dismissFailure = useCallback(() => setFailure(null), []);
  const listWorkspaces = useCallback(() => client.listWorkspaces(), [client]);
  const pickWorkspaceFolder = useCallback(() => client.pickWorkspaceFolder(), [client]);

  const api = useMemo(
    () => ({ listWorkspaces, switchWorkspace, pickWorkspaceFolder, failure, dismissFailure }),
    [listWorkspaces, switchWorkspace, pickWorkspaceFolder, failure, dismissFailure],
  );
  return <WorkspaceContext.Provider value={api}>{children}</WorkspaceContext.Provider>;
}
