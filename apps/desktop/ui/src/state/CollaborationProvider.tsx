import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { CollaborationDto, ErrorDto, ProjectDto } from "../api/types";
import { useAgents } from "./AgentsProvider";

/**
 * What can change what the Collaboration section shows: the switch, a message that arrives, is acknowledged or
 * expires, a delegation that starts or ends (its Task moves), an Agent that appears or changes state (who can be
 * reached follows the Agents), and the wakes of idle Agents.
 */
const REFRESH_EVENTS = new Set([
  "collaboration.changed",
  "collaboration.woke",
  "collaboration.wake_held",
  "delegation.created",
  "delegation.finished",
  "message.sent",
  "message.acked",
  "message.expired",
  "task.started",
  "task.completed",
  "task.failed",
  "task.cancelled",
  "task.blocked",
  "agent.created",
  "agent.state_changed",
  "agent.removed",
]);

interface CollaborationApi {
  projects: ProjectDto[];
  /**
   * The project the section shows: the one chosen, else the project of the selected Agent, else the first; `null`
   * while the Core lists none.
   */
  projectId: string | null;
  choose(projectId: string): void;
  /** The Core's last answer for `projectId`; `null` until it arrives, or while another project is read. */
  collaboration: CollaborationDto | null;
  /** Why the last read failed; the answer above is then the previous one, if any. */
  error: ErrorDto | null;
  /** The switch is changing. */
  changing: boolean;
  /** Turns it on or off for `projectId`. Rejects with an `ErrorDto` (`collaboration.mcp_off`, `collaboration.cli_missing`...). */
  setEnabled(enabled: boolean): Promise<void>;
}

const CollaborationContext = createContext<CollaborationApi | null>(null);

export function useCollaboration(): CollaborationApi {
  const api = useContext(CollaborationContext);
  if (!api) throw new Error("useCollaboration must be used inside <CollaborationProvider>");
  return api;
}

interface Snapshot {
  projectId: string | null;
  collaboration: CollaborationDto | null;
  error: ErrorDto | null;
}

/**
 * Keeps the collaboration of the shown project current without polling: read when the project changes and after every
 * event that can change it. Reads never overlap; one requested meanwhile coalesces into a single further read, which
 * uses the project chosen by then. What is shown is always the whole of one read, never a sum of events.
 */
export function CollaborationProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const { state } = useAgents();
  const [chosen, setChosen] = useState<string | null>(null);
  const projects = state.projects;
  const selected = state.agents.find((agent) => agent.agent_id === state.selectedId);
  const projectId =
    (chosen !== null && projects.some((project) => project.project_id === chosen) ? chosen : null) ??
    selected?.project_id ??
    projects[0]?.project_id ??
    null;

  const [snapshot, setSnapshot] = useState<Snapshot>({ projectId: null, collaboration: null, error: null });
  const [changing, setChanging] = useState(false);
  const current = useRef<string | null>(projectId);
  current.current = projectId;
  const reading = useRef<{ again: boolean } | null>(null);

  const refresh = useCallback(async () => {
    if (reading.current) {
      reading.current.again = true;
      return;
    }
    const read = { again: false };
    reading.current = read;
    try {
      do {
        read.again = false;
        const asked = current.current;
        if (asked === null) {
          setSnapshot({ projectId: null, collaboration: null, error: null });
          continue;
        }
        try {
          setSnapshot({ projectId: asked, collaboration: await client.getCollaboration(asked), error: null });
        } catch (reason) {
          setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        }
      } while (read.again);
    } finally {
      reading.current = null;
    }
  }, [client]);

  useEffect(() => {
    void refresh();
  }, [projectId, refresh]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    client
      .onEvent((event) => {
        if (REFRESH_EVENTS.has(event.event_type)) void refresh();
      })
      .then(
        (cancel) => {
          // Under StrictMode the cleanup can run before the subscription resolves.
          if (disposed) cancel();
          else {
            unlisten = cancel;
            void refresh();
          }
        },
        (reason) => {
          if (!disposed) setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        },
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, refresh]);

  const setEnabled = useCallback(
    async (enabled: boolean) => {
      const asked = current.current;
      if (asked === null) return;
      setChanging(true);
      try {
        const collaboration = await client.setCollaboration(asked, enabled);
        setSnapshot({ projectId: asked, collaboration, error: null });
      } catch (reason) {
        throw toErrorDto(reason);
      } finally {
        setChanging(false);
        void refresh();
      }
    },
    [client, refresh],
  );

  const api = useMemo<CollaborationApi>(
    () => ({
      projects,
      projectId,
      choose: setChosen,
      collaboration: snapshot.projectId === projectId ? snapshot.collaboration : null,
      error: snapshot.error,
      changing,
      setEnabled,
    }),
    [projects, projectId, snapshot, changing, setEnabled],
  );

  return <CollaborationContext.Provider value={api}>{children}</CollaborationContext.Provider>;
}
