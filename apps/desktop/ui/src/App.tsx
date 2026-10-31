import { useCallback, useEffect, useState } from "react";

import type { CortexClient, DesktopWindow } from "./api/client";
import { toErrorDto } from "./api/errors";
import type { CoreStatusDto, ErrorDto } from "./api/types";
import { Loader, type LoaderState } from "./components/Loader";
import { Shell } from "./components/Shell";
import { AgentsProvider } from "./state/AgentsProvider";
import { BehavioursProvider } from "./state/BehavioursProvider";
import { DesktopWindowProvider } from "./state/DesktopWindowProvider";
import { HooksProvider } from "./state/HooksProvider";
import { McpProvider } from "./state/McpProvider";
import { ProcessesProvider } from "./state/ProcessesProvider";
import { RuntimeSetupProvider } from "./state/RuntimeSetupProvider";
import { SettingsProvider } from "./state/SettingsProvider";
import { CollaborationProvider } from "./state/CollaborationProvider";
import { SkillsProvider } from "./state/SkillsProvider";
import { TasksProvider } from "./state/TasksProvider";
import { WorkspaceProvider } from "./state/WorkspaceProvider";

const STATUS_POLL_MS = 500;

type CoreGate =
  | { kind: "loading"; phase: CoreStatusDto["phase"] }
  | { kind: "ready"; status: CoreStatusDto }
  | { kind: "failed"; error: ErrorDto };

/**
 * Asks the Core for its status until it is ready or reports why it is not. `reload` asks again from the start, after a
 * workspace switch replaced the Core: the views of the old one unmount and the new one's mount fresh.
 */
function useCoreGate(client: CortexClient): [CoreGate, () => void] {
  const [gate, setGate] = useState<CoreGate>({ kind: "loading", phase: null });
  const [generation, setGeneration] = useState(0);

  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const check = async () => {
      try {
        const status = await client.coreStatus();
        if (cancelled) return;
        if (status.startup_error) {
          setGate({ kind: "failed", error: status.startup_error });
        } else if (status.phase === "READY") {
          setGate({ kind: "ready", status });
        } else {
          setGate({ kind: "loading", phase: status.phase });
          timer = setTimeout(() => void check(), STATUS_POLL_MS);
        }
      } catch (reason) {
        if (!cancelled) setGate({ kind: "failed", error: toErrorDto(reason) });
      }
    };
    void check();
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [client, generation]);

  const reload = useCallback(() => {
    setGate({ kind: "loading", phase: null });
    setGeneration((current) => current + 1);
  }, []);
  return [gate, reload];
}

/** `desktopWindow` is the host window; without one (tests) the UI draws no window controls. */
export function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow }) {
  const [gate, reload] = useCoreGate(client);
  const resetConfiguration = useCallback(async () => {
    await client.resetConfiguration();
    reload();
  }, [client, reload]);
  const loader: LoaderState =
    gate.kind === "loading"
      ? { kind: "loading", note: gate.phase ? `Core is ${gate.phase.toLowerCase()}` : undefined }
      : gate.kind === "ready"
        ? { kind: "ready" }
        : { kind: "failed", error: gate.error };

  return (
    <DesktopWindowProvider host={desktopWindow}>
      <WorkspaceProvider client={client} onSwitched={reload}>
        {gate.kind === "ready" ? (
          <AgentsProvider client={client}>
            <ProcessesProvider client={client}>
              <TasksProvider client={client}>
                <McpProvider client={client}>
                  <SkillsProvider client={client}>
                    <HooksProvider client={client}>
                      <BehavioursProvider client={client}>
                        <RuntimeSetupProvider client={client}>
                          <SettingsProvider client={client}>
                            <CollaborationProvider client={client}>
                              <Shell core={gate.status} />
                            </CollaborationProvider>
                          </SettingsProvider>
                        </RuntimeSetupProvider>
                      </BehavioursProvider>
                    </HooksProvider>
                  </SkillsProvider>
                </McpProvider>
              </TasksProvider>
            </ProcessesProvider>
          </AgentsProvider>
        ) : null}
      </WorkspaceProvider>
      <Loader state={loader} onReset={resetConfiguration} />
    </DesktopWindowProvider>
  );
}
