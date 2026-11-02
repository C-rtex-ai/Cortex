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
import type { ErrorDto, OnboardingChange, OnboardingDto } from "../api/types";

interface OnboardingApi {
  /** The Core's last answer; `null` until the first read ends, and when that read failed. */
  onboarding: OnboardingDto | null;
  /** The first read has ended, whichever way: the app does not wait on the guide any longer than that. */
  loaded: boolean;
  /** Why the last read or step failed; cleared by the next one that works. */
  error: ErrorDto | null;
  /** A step is on its way. */
  pending: boolean;
  /**
   * Sends one step. Resolves `true` once the Core kept it. When it fails the previous progress stays as it was, `error`
   * says why, and the same step can be sent again.
   */
  update(change: OnboardingChange): Promise<boolean>;
  /** Reads the progress again, after a read that failed. */
  reload(): Promise<void>;
  dismissError(): void;
}

const OnboardingContext = createContext<OnboardingApi | null>(null);

export function useOnboarding(): OnboardingApi {
  const api = useContext(OnboardingContext);
  if (!api) throw new Error("useOnboarding must be used inside <OnboardingProvider>");
  return api;
}

/**
 * Keeps the progress of the getting-started guide. It only mirrors what the Core kept: every rule (what an answer may
 * be, that a skip never replaces an answer) is the Core's, so the window never shows a step as saved that was not.
 */
export function OnboardingProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [onboarding, setOnboarding] = useState<OnboardingDto | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [pending, setPending] = useState(false);
  const disposed = useRef(false);

  useEffect(() => {
    disposed.current = false;
    return () => {
      disposed.current = true;
    };
  }, []);

  const read = useCallback(async () => {
    try {
      const read = await client.getOnboarding();
      if (disposed.current) return;
      setOnboarding(read);
      setError(null);
    } catch (reason) {
      if (disposed.current) return;
      setOnboarding(null);
      setError(toErrorDto(reason));
    } finally {
      if (!disposed.current) setLoaded(true);
    }
  }, [client]);

  useEffect(() => {
    void read();
  }, [read]);

  const update = useCallback(
    async (change: OnboardingChange) => {
      setPending(true);
      try {
        const saved = await client.updateOnboarding(change);
        if (disposed.current) return false;
        setOnboarding(saved);
        setError(null);
        return true;
      } catch (reason) {
        if (!disposed.current) setError(toErrorDto(reason));
        return false;
      } finally {
        if (!disposed.current) setPending(false);
      }
    },
    [client],
  );

  const dismissError = useCallback(() => setError(null), []);

  const api = useMemo<OnboardingApi>(
    () => ({ onboarding, loaded, error, pending, update, reload: read, dismissError }),
    [onboarding, loaded, error, pending, update, read, dismissError],
  );
  return <OnboardingContext.Provider value={api}>{children}</OnboardingContext.Provider>;
}
