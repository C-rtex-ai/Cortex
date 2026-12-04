import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type {
  BranchListDto,
  CommitDto,
  ConnectPromptDto,
  ErrorDto,
  FileDiffDto,
  GitHubDto,
  GitHubLinkDto,
  GitHubPage,
  ProjectGitHubDto,
  RepositoryChangesDto,
  RepositoryListDto,
} from "../api/types";

/**
 * Where a connection stands: `consenting` from the first click until the Core gave the code (the consent dialog is
 * open, then the code is being asked for), `waiting` while the person enters the code at GitHub. The code is kept only
 * while waiting.
 */
export type GitHubAttempt = { step: "idle" } | { step: "consenting" } | { step: "waiting"; prompt: ConnectPromptDto };

const IDLE: GitHubAttempt = { step: "idle" };

/** What the Repository panel reads. Each call is the Core's own answer, rejecting with its `ErrorDto`; nothing is kept here. */
export interface GitHubReads {
  repositories(): Promise<RepositoryListDto>;
  branches(fullName: string): Promise<BranchListDto>;
  projectGithub(projectId: string): Promise<ProjectGitHubDto>;
  setLink(projectId: string, repositoryId: number, fullName: string, branch: string): Promise<GitHubLinkDto>;
  clearLink(projectId: string): Promise<void>;
  changes(projectId: string): Promise<RepositoryChangesDto>;
  history(projectId: string): Promise<CommitDto[]>;
  diff(projectId: string, path: string): Promise<FileDiffDto>;
  openPage(page: GitHubPage): Promise<void>;
}

interface GitHubApi {
  /** The Core's last answer; `null` until the first one arrives, or while it could not be read. */
  github: GitHubDto | null;
  /** The first read has not ended. */
  loading: boolean;
  /** Why the last read or action failed; `github.cancelled` when the person stopped a connection. */
  error: ErrorDto | null;
  attempt: GitHubAttempt;
  /** An action runs or a connection is under way: the buttons of the GitHub block wait for it. */
  busy: boolean;
  /** The person disconnected here and the authorization may still stand at GitHub. Cleared by the next connection. */
  revokePending: boolean;
  /** Opens the consent. Nothing is asked of GitHub until `connect`. */
  askConsent(): void;
  /** The consent was declined; a connection already waiting is not touched. */
  closeConsent(): void;
  /** After the consent: asks GitHub for a code (resolves once it is shown), then waits for the person in the background. Never rejects. */
  connect(): Promise<void>;
  /** Stops the connection waiting for the person. */
  cancel(): Promise<void>;
  disconnect(): Promise<void>;
  /** Reads the connection again, after a read failed. */
  retry(): Promise<void>;
  dismissError(): void;
  /** Opens a page of GitHub in the browser. Never rejects: see `error`. */
  openPage(page: GitHubPage): Promise<void>;
  reads: GitHubReads;
}

const GitHubContext = createContext<GitHubApi | null>(null);

export function useGitHub(): GitHubApi {
  const api = useContext(GitHubContext);
  if (!api) throw new Error("useGitHub must be used inside <GitHubProvider>");
  return api;
}

/**
 * The GitHub connection (Session 06): a different authorization from the account, kept apart from it. It is read once;
 * asking GitHub for anything starts only with the person's consent. An action never rejects: its failure is in `error`.
 * Retrying is always the person's click, never automatic.
 */
export function GitHubProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [github, setGithub] = useState<GitHubDto | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [attempt, setAttempt] = useState<GitHubAttempt>(IDLE);
  const [pending, setPending] = useState(0);
  const [revokePending, setRevokePending] = useState(false);

  useEffect(() => {
    let cancelled = false;
    client
      .githubStatus()
      .then((found) => {
        if (!cancelled) setGithub(found);
      })
      .catch((reason) => {
        if (!cancelled) setError(toErrorDto(reason));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [client]);

  const run = useCallback(async (action: () => Promise<GitHubDto | void>) => {
    setPending((count) => count + 1);
    setError(null);
    try {
      const answer = await action();
      if (answer) setGithub(answer);
    } catch (reason) {
      setError(toErrorDto(reason));
    } finally {
      setPending((count) => count - 1);
    }
  }, []);

  const connect = useCallback(async () => {
    setError(null);
    setRevokePending(false);
    let prompt: ConnectPromptDto;
    try {
      prompt = await client.githubBeginConnect();
    } catch (reason) {
      setAttempt(IDLE);
      setError(toErrorDto(reason));
      return;
    }
    setAttempt({ step: "waiting", prompt });
    // Blocks until the person finishes at GitHub; its end, whatever it is, ends the waiting.
    void client.githubFinishConnect().then(
      (found) => {
        setGithub(found);
        setAttempt(IDLE);
      },
      (reason) => {
        setAttempt(IDLE);
        setError(toErrorDto(reason));
      },
    );
  }, [client]);

  const reads = useMemo<GitHubReads>(
    () => ({
      repositories: () => client.githubRepositories(),
      branches: (fullName) => client.githubBranches(fullName),
      projectGithub: (projectId) => client.projectGithub(projectId),
      setLink: (projectId, repositoryId, fullName, branch) =>
        client.setProjectGithubLink(projectId, repositoryId, fullName, branch),
      clearLink: (projectId) => client.clearProjectGithubLink(projectId),
      changes: (projectId) => client.repositoryChanges(projectId),
      history: (projectId) => client.repositoryHistory(projectId),
      diff: (projectId, path) => client.repositoryDiff(projectId, path),
      openPage: (page) => client.githubOpenPage(page),
    }),
    [client],
  );

  const api = useMemo<GitHubApi>(
    () => ({
      github,
      loading,
      error,
      attempt,
      busy: pending > 0 || attempt.step !== "idle",
      revokePending,
      askConsent: () => setAttempt((current) => (current.step === "idle" ? { step: "consenting" } : current)),
      closeConsent: () => setAttempt((current) => (current.step === "consenting" ? IDLE : current)),
      connect,
      cancel: async () => {
        try {
          const had = await client.githubCancel();
          // A waiting connection ends on its own with `github.cancelled`; one the Core no longer holds is gone now.
          if (!had) setAttempt(IDLE);
        } catch (reason) {
          setError(toErrorDto(reason));
        }
      },
      disconnect: () =>
        run(async () => {
          const answer = await client.githubDisconnect();
          setRevokePending(true);
          return answer;
        }),
      retry: () => run(() => client.githubStatus()),
      dismissError: () => setError(null),
      openPage: (page) => run(() => client.githubOpenPage(page)),
      reads,
    }),
    [github, loading, error, attempt, pending, revokePending, client, connect, run, reads],
  );

  return <GitHubContext.Provider value={api}>{children}</GitHubContext.Provider>;
}
