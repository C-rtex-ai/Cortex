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
import type { CreateObjectiveRequest, ErrorDto, ObjectiveDto } from "../api/types";

/**
 * What can change the Objectives: a Task that moves, and an Agent that appears or
 * changes state (why a Task waits, and which Agent hosts it, follow the Agents).
 */
const REFRESH_EVENTS = new Set([
  "task.created",
  "task.ready",
  "task.started",
  "task.completed",
  "task.failed",
  "task.cancelled",
  "task.blocked",
  "verification.finished",
  "agent.created",
  "agent.state_changed",
  "agent.removed",
]);

interface TasksApi {
  /** The Core's last answer, oldest first; `null` until the first one arrives. */
  objectives: ObjectiveDto[] | null;
  /** Why the last read failed; the list above is then the previous answer, if any. */
  error: ErrorDto | null;
  /** Ids of the Tasks and Objectives with a cancellation in flight. */
  cancelling: ReadonlySet<string>;
  /** Reads the list now; resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
  /** Reject with an `ErrorDto`. */
  createObjective(request: CreateObjectiveRequest): Promise<ObjectiveDto>;
  cancelTask(taskId: string): Promise<void>;
  cancelObjective(objectiveId: string): Promise<void>;
  /** `executionId` is the attempt the person looked at (see `CortexClient.approveTask`). */
  approveTask(taskId: string, executionId?: string): Promise<void>;
  retryTask(taskId: string, executionId?: string): Promise<void>;
}

const TasksContext = createContext<TasksApi | null>(null);

export function useTasks(): TasksApi {
  const api = useContext(TasksContext);
  if (!api) throw new Error("useTasks must be used inside <TasksProvider>");
  return api;
}

/**
 * Keeps the Core's Objectives and Tasks current without polling: they are read
 * once when mounted and again after every event that can change them. Reads
 * never overlap; one requested meanwhile coalesces into a single further read.
 */
export function TasksProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<{ objectives: ObjectiveDto[] | null; error: ErrorDto | null }>({
    objectives: null,
    error: null,
  });
  const [cancelling, setCancelling] = useState<ReadonlySet<string>>(() => new Set());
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
        try {
          setSnapshot({ objectives: await client.listObjectives(), error: null });
        } catch (reason) {
          setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        }
      } while (read.again);
    } finally {
      reading.current = null;
    }
  }, [client]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void refresh();
    client
      .onEvent((event) => {
        if (REFRESH_EVENTS.has(event.event_type)) void refresh();
      })
      .then(
        (cancel) => {
          // Under StrictMode the cleanup can run before the subscription resolves.
          if (disposed) cancel();
          else unlisten = cancel;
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

  // When a retry backoff ends nothing is published, yet why the Task waits changes: read again at that moment.
  const objectives = snapshot.objectives;
  useEffect(() => {
    const now = Date.now();
    const ends = (objectives ?? [])
      .flatMap((objective) => objective.tasks)
      .filter((task) => task.status === "READY" && task.not_before !== null)
      .map((task) => Date.parse(task.not_before as string))
      .filter((at) => Number.isFinite(at) && at > now);
    if (ends.length === 0) return;
    const timer = setTimeout(() => void refresh(), Math.min(...ends) - now + 50);
    return () => clearTimeout(timer);
  }, [objectives, refresh]);

  const actions = useMemo<Omit<TasksApi, "objectives" | "error" | "cancelling" | "refresh">>(() => {
    /** Runs one cancellation, marking `id` while it is in flight; the events carry the result, a refresh settles it. */
    const cancel = async (id: string, command: () => Promise<unknown>) => {
      setCancelling((held) => new Set(held).add(id));
      try {
        await command();
      } catch (reason) {
        throw toErrorDto(reason);
      } finally {
        setCancelling((held) => {
          const next = new Set(held);
          next.delete(id);
          return next;
        });
        void refresh();
      }
    };
    return {
      createObjective: async (request) => {
        try {
          const objective = await client.createObjective(request);
          void refresh();
          return objective;
        } catch (reason) {
          throw toErrorDto(reason);
        }
      },
      cancelTask: (taskId) => cancel(taskId, () => client.cancelTask(taskId)),
      cancelObjective: (objectiveId) => cancel(objectiveId, () => client.cancelObjective(objectiveId)),
      approveTask: (taskId, executionId) => cancel(taskId, () => client.approveTask(taskId, executionId)),
      retryTask: (taskId, executionId) => cancel(taskId, () => client.retryTask(taskId, executionId)),
    };
  }, [client, refresh]);

  const api = useMemo<TasksApi>(
    () => ({ ...snapshot, cancelling, refresh, ...actions }),
    [snapshot, cancelling, refresh, actions],
  );

  return <TasksContext.Provider value={api}>{children}</TasksContext.Provider>;
}
