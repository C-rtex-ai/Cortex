import { useCallback, useEffect, useState } from "react";

import type { CortexClient, DesktopWindow } from "./api/client";
import { toErrorDto } from "./api/errors";
import { inDesktopApp } from "./api/tauriClient";
import type { CoreStatusDto, ErrorDto } from "./api/types";
import { BetaActivation } from "./beta/BetaActivation";
import { participantName } from "./feedback/betaFeedback";
import { Loader, type LoaderState } from "./components/Loader";
import { Shell } from "./components/Shell";
import { ROUTE_KEY } from "./navigation";
import { remember } from "./windowMemory";
import { AccountProvider } from "./state/AccountProvider";
import { GitHubProvider } from "./state/GitHubProvider";
import { AgentsProvider } from "./state/AgentsProvider";
import { BehavioursProvider } from "./state/BehavioursProvider";
import { CollaborationProvider } from "./state/CollaborationProvider";
import { DesktopWindowProvider } from "./state/DesktopWindowProvider";
import { EventsProvider } from "./state/EventsProvider";
import { ConversationsProvider } from "./state/ConversationsProvider";
import { GroupProvider } from "./state/GroupProvider";
import { VoiceProvider } from "./state/VoiceProvider";
import { FeedbackSessionProvider } from "./feedback/FeedbackSession";
import { FeedbackProvider } from "./state/FeedbackProvider";
import { HooksProvider } from "./state/HooksProvider";
import { McpProvider } from "./state/McpProvider";
import { OnboardingProvider } from "./state/OnboardingProvider";
import { ProcessesProvider } from "./state/ProcessesProvider";
import { ProjectsProvider } from "./state/ProjectsProvider";
import { RuntimeSetupProvider } from "./state/RuntimeSetupProvider";
import { UsageProvider } from "./state/UsageProvider";
import { SettingsProvider } from "./state/SettingsProvider";
import { SkillsProvider } from "./state/SkillsProvider";
import { SnapshotsProvider } from "./state/SnapshotsProvider";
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

type Activation = "checking" | "required" | "active";

/**
 * Whether this install has its activation code. The first start asks for it, and a code that was kept is not asked for
 * again. It is read once the Core is ready; a workspace switch does not read it again.
 */
function useActivation(client: CortexClient, ready: boolean): [Activation, () => void] {
  const [activation, setActivation] = useState<Activation>("checking");
  useEffect(() => {
    if (!ready) return;
    let cancelled = false;
    client
      .betaAccessToken()
      .then((token) => {
        if (!cancelled) setActivation(token === null ? "required" : "active");
      })
      .catch(() => {
        if (!cancelled) setActivation("required");
      });
    return () => {
      cancelled = true;
    };
  }, [client, ready]);
  const activated = useCallback(() => setActivation("active"), []);
  return [activation, activated];
}

/**
 * The name of the beta participant behind this install's code, as the beta service has it. Read once the code is
 * active; null while it is not known, or when the service cannot say. Only the desktop app asks (the tests do not).
 */
function useParticipantName(client: CortexClient, active: boolean): string | null {
  const [name, setName] = useState<string | null>(null);
  useEffect(() => {
    if (!active || !inDesktopApp()) return;
    let cancelled = false;
    client
      .betaAccessToken()
      .then((token) => (token === null ? null : participantName(token)))
      .then((found) => {
        if (!cancelled) setName(found);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [client, active]);
  return name;
}

/** `desktopWindow` is the host window; without one (tests) the UI draws no window controls. */
export function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow }) {
  const [gate, reload] = useCoreGate(client);
  const [activation, activated] = useActivation(client, gate.kind === "ready");
  const accountName = useParticipantName(client, activation === "active");
  const resetConfiguration = useCallback(async () => {
    await client.resetConfiguration();
    reload();
  }, [client, reload]);
  // Another workspace has other projects and agents: the page the window remembered was about the old one.
  const switched = useCallback(() => {
    remember(ROUTE_KEY, null);
    reload();
  }, [reload]);
  const loader: LoaderState =
    gate.kind === "loading"
      ? { kind: "loading", note: gate.phase ? `Core is ${gate.phase.toLowerCase()}` : undefined }
      : gate.kind === "ready"
        ? activation === "checking"
          ? { kind: "loading", note: undefined }
          : { kind: "ready" }
        : { kind: "failed", error: gate.error };

  return (
    <DesktopWindowProvider host={desktopWindow}>
      <WorkspaceProvider client={client} onSwitched={switched}>
        {gate.kind === "ready" && activation === "active" ? (
          <AgentsProvider client={client}>
            <ProcessesProvider client={client}>
              <TasksProvider client={client}>
                <McpProvider client={client}>
                  <SkillsProvider client={client}>
                    <HooksProvider client={client}>
                      <BehavioursProvider client={client}>
                        <RuntimeSetupProvider client={client}>
                          <SettingsProvider client={client}>
                            <FeedbackProvider>
                              <FeedbackSessionProvider client={client}>
                                <OnboardingProvider client={client}>
                                  <CollaborationProvider client={client}>
                                    <AccountProvider client={client}>
                                      <GitHubProvider client={client}>
                                        <ProjectsProvider client={client}>
                                          <UsageProvider client={client}>
                                            <SnapshotsProvider client={client}>
                                              <EventsProvider client={client}>
                                                <GroupProvider client={client}>
                                                  <ConversationsProvider client={client}>
                                                    <VoiceProvider client={client}>
                                                      <Shell core={gate.status} accountName={accountName} />
                                                    </VoiceProvider>
                                                  </ConversationsProvider>
                                                </GroupProvider>
                                              </EventsProvider>
                                            </SnapshotsProvider>
                                          </UsageProvider>
                                        </ProjectsProvider>
                                      </GitHubProvider>
                                    </AccountProvider>
                                  </CollaborationProvider>
                                </OnboardingProvider>
                              </FeedbackSessionProvider>
                            </FeedbackProvider>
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
        {gate.kind === "ready" && activation === "required" ? (
          <BetaActivation client={client} onActivated={activated} />
        ) : null}
      </WorkspaceProvider>
      <Loader state={loader} onReset={resetConfiguration} />
    </DesktopWindowProvider>
  );
}
