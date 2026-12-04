import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { AccountDto, ErrorDto, ProviderId } from "../api/types";

/** A sign-in or a linking that waits for the person to finish in the browser. */
export interface AccountAttempt {
  kind: "sign_in" | "link";
  provider: ProviderId;
}

interface AccountApi {
  /** The Core's last answer; `null` until the first one arrives, or while it could not be read. */
  account: AccountDto | null;
  /** The signed-in account's photo as a `data:` URI; null when signed out, without one, or while it loads. */
  avatar: string | null;
  /** The first read ended, answered or failed: `account` stays `null` after a failed one. */
  loaded: boolean;
  /** Why the last read or action failed; `auth.cancelled` when the person stopped an attempt. */
  error: ErrorDto | null;
  /** The attempt waiting for the browser, if any. */
  attempt: AccountAttempt | null;
  /** An action runs or an attempt waits for the browser: the account buttons wait for it. */
  busy: boolean;
  signIn(provider: ProviderId): Promise<void>;
  link(provider: ProviderId): Promise<void>;
  /** Stops the attempt waiting for the browser. */
  cancel(): Promise<void>;
  unlink(identityId: string): Promise<void>;
  signOut(): Promise<void>;
  /** Reads the account again, after a read failed. */
  retry(): Promise<void>;
  dismissError(): void;
}

interface InFlight {
  attempt: AccountAttempt;
  done: Promise<AccountDto>;
}

/** The attempt waiting for the browser, by client: it outlives the provider, which remounts on a workspace switch. */
const inFlight = new WeakMap<CortexClient, InFlight>();

const AccountContext = createContext<AccountApi | null>(null);

export function useAccount(): AccountApi {
  const api = useContext(AccountContext);
  if (!api) throw new Error("useAccount must be used inside <AccountProvider>");
  return api;
}

/** The account, for the parts of the window that also render without it (the sidebar in its own tests). */
export function useOptionalAccount(): AccountApi | null {
  return useContext(AccountContext);
}

/**
 * The Cortex account (Session 02): read once, then kept current by the actions. An action never rejects: its failure
 * is in `error`. An action that finds the sign-in ran out (`auth.session_expired`) reads the account again, which the
 * Core cleared.
 */
export function AccountProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [account, setAccount] = useState<AccountDto | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [attempt, setAttempt] = useState<AccountAttempt | null>(null);
  const [pending, setPending] = useState(0);
  // The photo follows the signed-in profile: read again when it changes, gone once signed out. It is kept with the
  // profile it was read for, so a switched-to account never shows the previous account's photo while its own loads.
  const profileKey = account?.state === "signed_in" ? JSON.stringify(account.profile) : null;
  const [photo, setPhoto] = useState<{ key: string; uri: string | null } | null>(null);
  const avatar = photo !== null && photo.key === profileKey ? photo.uri : null;

  useEffect(() => {
    if (profileKey === null) {
      setPhoto(null);
      return;
    }
    let stale = false;
    client.accountAvatar().then(
      (found) => {
        if (!stale) setPhoto({ key: profileKey, uri: found });
      },
      () => {
        if (!stale) setPhoto(null);
      },
    );
    return () => {
      stale = true;
    };
  }, [client, profileKey]);

  const fail = useCallback(
    async (failure: ErrorDto) => {
      setError(failure);
      if (failure.code === "auth.session_expired") {
        await client.accountStatus().then(setAccount, () => {});
      }
    },
    [client],
  );

  /** Shows the waiting state until the attempt ends, whoever started it. */
  const follow = useCallback(
    async (entry: InFlight) => {
      setAttempt(entry.attempt);
      try {
        setAccount(await entry.done);
        setAttempt(null);
      } catch (reason) {
        const failure = toErrorDto(reason);
        // An attempt this window lost track of holds the browser: keep waiting, with the Cancel that ends it.
        if (failure.code === "auth.in_progress") return;
        setAttempt(null);
        await fail(failure);
      }
    },
    [fail],
  );

  useEffect(() => {
    let cancelled = false;
    client
      .accountStatus()
      .then((found) => {
        if (!cancelled) setAccount(found);
      })
      .catch((reason) => {
        if (!cancelled) setError(toErrorDto(reason));
      })
      .finally(() => {
        if (!cancelled) setLoaded(true);
      });
    const waiting = inFlight.get(client);
    if (waiting) void follow(waiting);
    return () => {
      cancelled = true;
    };
  }, [client, follow]);

  const begin = useCallback(
    (waiting: AccountAttempt, action: () => Promise<AccountDto>) => {
      setError(null);
      const entry: InFlight = { attempt: waiting, done: action() };
      const forget = () => {
        if (inFlight.get(client) === entry) inFlight.delete(client);
      };
      inFlight.set(client, entry);
      entry.done.then(forget, forget);
      return follow(entry);
    },
    [client, follow],
  );

  const run = useCallback(
    async (action: () => Promise<AccountDto>) => {
      setPending((count) => count + 1);
      setError(null);
      try {
        setAccount(await action());
      } catch (reason) {
        await fail(toErrorDto(reason));
      } finally {
        setPending((count) => count - 1);
      }
    },
    [fail],
  );

  const api = useMemo<AccountApi>(
    () => ({
      account,
      avatar,
      loaded,
      error,
      attempt,
      busy: pending > 0 || attempt !== null,
      signIn: (provider) => begin({ kind: "sign_in", provider }, () => client.signIn(provider)),
      link: (provider) => begin({ kind: "link", provider }, () => client.linkIdentity(provider)),
      cancel: async () => {
        const tracked = inFlight.has(client);
        try {
          await client.cancelSignIn();
        } catch (reason) {
          setError(toErrorDto(reason));
          return;
        }
        // A tracked attempt ends on its own with `auth.cancelled`; a lost one is gone now: read what it left.
        if (!tracked) {
          setAttempt(null);
          await run(() => client.accountStatus());
        }
      },
      unlink: (identityId) => run(() => client.unlinkIdentity(identityId)),
      signOut: () => run(() => client.signOut()),
      retry: () => run(() => client.accountStatus()),
      dismissError: () => setError(null),
    }),
    [account, avatar, loaded, error, attempt, pending, client, begin, run],
  );

  return <AccountContext.Provider value={api}>{children}</AccountContext.Provider>;
}
