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
import type { ErrorDto, RuntimeSetupDto } from "../api/types";
import { useAgents } from "./AgentsProvider";

/** How often the setup is read while a job or a check runs. */
export const SETUP_POLL_MS = 1000;

export type SetupCommand = "check" | "install" | "cancel" | "finish";

interface RuntimeSetupApi {
  /** The Core's last answer; `null` until the first one arrives. */
  setup: RuntimeSetupDto | null;
  /** Why the last read failed; `setup` is then the previous answer, if any. */
  error: ErrorDto | null;
  /** Whether a read has ended (answered or failed): the first one is made when the Core became ready. */
  started: boolean;
  /** An install job runs: the Core says so, or this window started one that no read has shown over yet. */
  installing: boolean;
  /** A check runs: a CLI never checked, or a re-check. */
  checking: boolean;
  /** A job this window started or saw running has ended since the last one started. */
  jobEnded: boolean;
  /** The command in flight, if any. */
  pending: SetupCommand | null;
  /** Why the last command failed, until dismissed or the next command. */
  commandError: ErrorDto | null;
  dismissCommandError(): void;
  /** Reads the setup now; resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
  /** Each resolves `true` once the Core accepted the command; a refusal goes to `commandError`. */
  check(): Promise<boolean>;
  install(runtimeIds: string[]): Promise<boolean>;
  cancel(): Promise<boolean>;
  finish(): Promise<boolean>;
}

const RuntimeSetupContext = createContext<RuntimeSetupApi | null>(null);

export function useRuntimeSetup(): RuntimeSetupApi {
  const api = useContext(RuntimeSetupContext);
  if (!api) throw new Error("useRuntimeSetup must be used inside <RuntimeSetupProvider>");
  return api;
}

function anyChecking(setup: RuntimeSetupDto | null): boolean {
  return setup !== null && setup.runtimes.some((item) => item.checking || item.status === "checking");
}

/**
 * Holds what the Core says about the agent CLIs (ADR 0015). It reads once when mounted (the Core checks a CLI never
 * checked in the background) and then every second while a job or a check runs, wherever the user is; it stops
 * otherwise and when unmounted. Reads never overlap; one requested meanwhile coalesces into a single further read.
 * When a job ends, the Agents are loaded again so a CLI just installed shows up in the New agent dialog.
 */
export function RuntimeSetupProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const { reload } = useAgents();
  const [snapshot, setSnapshot] = useState<{ setup: RuntimeSetupDto | null; error: ErrorDto | null }>({
    setup: null,
    error: null,
  });
  const [started, setStarted] = useState(false);
  const [jobActive, setJobActive] = useState(false);
  const [jobEnded, setJobEnded] = useState(false);
  const [pending, setPending] = useState<SetupCommand | null>(null);
  const [commandError, setCommandError] = useState<ErrorDto | null>(null);
  const reading = useRef<{ again: boolean } | null>(null);
  /** Reads started so far: only a read started after a job began can show it over. */
  const reads = useRef(0);
  /** The job this window follows, with the number of reads started before it began. */
  const job = useRef<{ since: number } | null>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const follow = useCallback(() => {
    job.current = { since: reads.current };
    setJobActive(true);
    setJobEnded(false);
  }, []);

  const readOnce = useCallback(async () => {
    reads.current += 1;
    const seq = reads.current;
    try {
      const setup = await client.runtimeSetup();
      if (!mounted.current) return;
      setSnapshot({ setup, error: null });
      setStarted(true);
      const followed = job.current;
      if (setup.installing) {
        if (!followed) {
          // A job this window did not start (an earlier window, or a reload): followed until it ends too.
          job.current = { since: seq - 1 };
          setJobActive(true);
        }
      } else if (followed && seq > followed.since) {
        job.current = null;
        setJobActive(false);
        setJobEnded(true);
        reload();
      }
    } catch (reason) {
      if (!mounted.current) return;
      setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
      setStarted(true);
    }
  }, [client, reload]);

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
        await readOnce();
      } while (read.again);
    } finally {
      reading.current = null;
    }
  }, [readOnce]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const installing = jobActive || snapshot.setup?.installing === true;
  const checking = anyChecking(snapshot.setup);
  const polling = installing || checking;

  useEffect(() => {
    if (!polling) return;
    const timer = setInterval(() => void refresh(), SETUP_POLL_MS);
    // A hidden or covered window slows its timers to a crawl; coming back reads at once (QUAL-012).
    const onVisible = () => {
      if (document.visibilityState === "visible") void refresh();
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("focus", onVisible);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("focus", onVisible);
    };
  }, [polling, refresh]);

  const run = useCallback(
    async (kind: SetupCommand, command: () => Promise<void>, after?: () => void) => {
      setPending(kind);
      setCommandError(null);
      try {
        await command();
        after?.();
        return true;
      } catch (reason) {
        if (mounted.current) setCommandError(toErrorDto(reason));
        return false;
      } finally {
        if (mounted.current) setPending(null);
        // What the Core says now, also after a refusal (`setup.busy`: a job runs).
        void refresh();
      }
    },
    [refresh],
  );

  const check = useCallback(() => run("check", () => client.checkRuntimeSetup()), [client, run]);
  const install = useCallback(
    (runtimeIds: string[]) => run("install", () => client.installRuntimes(runtimeIds), follow),
    [client, run, follow],
  );
  const cancel = useCallback(() => run("cancel", () => client.cancelRuntimeInstall()), [client, run]);
  const finish = useCallback(() => run("finish", () => client.finishRuntimeSetup()), [client, run]);
  const dismissCommandError = useCallback(() => setCommandError(null), []);

  const api = useMemo<RuntimeSetupApi>(
    () => ({
      ...snapshot,
      started,
      installing,
      checking,
      jobEnded,
      pending,
      commandError,
      dismissCommandError,
      refresh,
      check,
      install,
      cancel,
      finish,
    }),
    [snapshot, started, installing, checking, jobEnded, pending, commandError, dismissCommandError, refresh, check, install, cancel, finish],
  );

  return <RuntimeSetupContext.Provider value={api}>{children}</RuntimeSetupContext.Provider>;
}
