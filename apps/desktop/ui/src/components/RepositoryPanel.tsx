import { useCallback, useEffect, useId, useRef, useState } from "react";

import { toErrorDto } from "../api/errors";
import type {
  ChangeKind,
  ChangedFileDto,
  CommitDto,
  ErrorDto,
  FileDiffDto,
  ProjectGitHubDto,
  RemoteRepositoryDto,
  RepositoryChangesDto,
} from "../api/types";
import { useGitHub } from "../state/GitHubProvider";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./RepositoryPanel.module.css";

type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "failed"; error: ErrorDto };

/** Runs `load` whenever it changes (give it a `useCallback`); an answer that arrives after a newer run started is dropped. */
function useLoad<T>(load: () => Promise<T>): Loadable<T> {
  const [state, setState] = useState<Loadable<T>>({ status: "loading" });
  useEffect(() => {
    let stale = false;
    setState({ status: "loading" });
    load().then(
      (value) => {
        if (!stale) setState({ status: "ready", value });
      },
      (reason) => {
        if (!stale) setState({ status: "failed", error: toErrorDto(reason) });
      },
    );
    return () => {
      stale = true;
    };
  }, [load]);
  return state;
}

/** A path or a name from Git, with every control or hidden character shown as `?` (`display_path` does this for `path`). */
const safe = (text: string) => text.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, "?");

const KIND_TEXT: Record<ChangeKind, string> = {
  added: "Added",
  modified: "Modified",
  deleted: "Deleted",
  renamed: "Renamed",
  copied: "Copied",
  type_changed: "Type changed",
  untracked: "Untracked",
  conflicted: "Conflict",
};

/** Why the folder has no repository to show: said plainly, with no retry, since pressing it again changes nothing. */
const NO_REPOSITORY: Record<string, string> = {
  "repository.not_a_repository": "This folder is not a Git repository, so there are no changes to show.",
  "repository.git_missing": "Git was not found on this computer, so Cortex cannot read the repository. Install Git, then press Refresh.",
};

function branchLine(changes: RepositoryChangesDto): string {
  const where = changes.detached
    ? `Detached HEAD${changes.head ? ` at ${changes.head}` : ""}`
    : changes.branch
      ? `Branch ${changes.branch}`
      : "No branch yet";
  if (!changes.upstream) return `${where}, no upstream`;
  const counts =
    changes.ahead !== null && changes.behind !== null ? ` (${changes.ahead} ahead, ${changes.behind} behind)` : "";
  return `${where}, upstream ${changes.upstream}${counts}`;
}

function lineKind(line: string): "hunk" | "add" | "del" | "ctx" {
  if (line.startsWith("@@")) return "hunk";
  if (line.startsWith("+")) return "add";
  if (line.startsWith("-")) return "del";
  return "ctx";
}

function FileDiff({ projectId, file, generation }: { projectId: string; file: ChangedFileDto; generation: number }) {
  const { reads } = useGitHub();
  const [attempt, setAttempt] = useState(0);
  // `generation` and `attempt` only make the same request again: Refresh and Retry.
  const load = useCallback(() => reads.diff(projectId, file.path), [reads, projectId, file.path, generation, attempt]);
  const state = useLoad<FileDiffDto>(load);

  return (
    <div className={styles.diff} aria-label={`Diff of ${file.display_path}`} role="group">
      <p className={styles.diffTitle}>{file.display_path}</p>
      {state.status === "loading" ? <p className={styles.line}>Reading the diff…</p> : null}
      {state.status === "failed" ? (
        <>
          <ErrorNotice error={state.error} />
          <div className={styles.actions}>
            <Button size="sm" onClick={() => setAttempt((count) => count + 1)}>
              Retry
            </Button>
          </div>
        </>
      ) : null}
      {state.status === "ready" ? (
        <>
          {state.value.binary ? (
            <p className={styles.warning} role="status">
              Binary file: no text to show
            </p>
          ) : null}
          {state.value.truncated ? (
            <p className={styles.warning} role="status">
              Diff cut: only the first part is shown
            </p>
          ) : null}
          {state.value.secrets_masked ? (
            <p className={styles.warning} role="status">
              Values that look like secrets were hidden
            </p>
          ) : null}
          {state.value.lines.length > 0 ? (
            <pre className={styles.diffText} tabIndex={0} aria-label="Diff lines">
              {state.value.lines.map((line, index) => (
                <span key={index} className={styles.diffLine} data-line={lineKind(line)}>
                  {line}
                </span>
              ))}
            </pre>
          ) : null}
        </>
      ) : null}
      <p className={styles.note}>Shown here only. Not sent to any agent.</p>
    </div>
  );
}

function ChangeRow({ file, selected, onSelect }: { file: ChangedFileDto; selected: boolean; onSelect: () => void }) {
  const renamed = file.original_path !== null && (file.kind === "renamed" || file.kind === "copied");
  return (
    <li>
      <button type="button" className={styles.change} aria-expanded={selected} onClick={onSelect}>
        <span className={styles.kind}>{KIND_TEXT[file.kind]}</span>
        <span className={styles.changePath}>
          {renamed ? `${safe(file.original_path ?? "")} → ${file.display_path}` : file.display_path}
        </span>
        <span className={styles.marks}>
          {file.staged ? <span>staged</span> : null}
          {file.unstaged ? <span>unstaged</span> : null}
        </span>
      </button>
    </li>
  );
}

function Commits({ commits }: { commits: CommitDto[] }) {
  return (
    <>
      <h3 className={styles.subtitle}>Recent commits</h3>
      {commits.length === 0 ? (
        <p className={styles.line}>No commits yet</p>
      ) : (
        <ul className={styles.list}>
          {commits.map((commit) => (
            <li key={commit.id} className={styles.commit}>
              <span className={styles.mono}>{commit.short_id}</span>
              <span className={styles.commitSubject}>{commit.subject}</span>
              <span className={styles.muted}>{`${commit.author} · ${commit.date.slice(0, 10)}`}</span>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

/** One line of what GitHub says about the linked branch, next to what Git says: the two are never merged. */
function RemoteLine({ status }: { status: ProjectGitHubDto }) {
  const branch = status.link?.branch ?? "";
  switch (status.remote.state) {
    case "same":
      return <p className={styles.line}>{`Local HEAD is at the tip of ${branch} on GitHub`}</p>;
    case "differs":
      return (
        <p className={styles.line}>{`Local HEAD differs from the tip of ${branch} on GitHub (nothing was fetched)`}</p>
      );
    case "no_local_commit":
      return <p className={styles.line}>{`This repository has no commit yet, so it cannot be compared with ${branch} on GitHub.`}</p>;
    default:
      return null;
  }
}

function BranchStep({
  projectId,
  repository,
  onBack,
  onLinked,
  onClose,
}: {
  projectId: string;
  repository: RemoteRepositoryDto;
  onBack: (() => void) | null;
  onLinked: () => void;
  onClose: () => void;
}) {
  const { reads } = useGitHub();
  const [attempt, setAttempt] = useState(0);
  const load = useCallback(() => reads.branches(repository.full_name), [reads, repository.full_name, attempt]);
  const state = useLoad(load);
  const [picked, setPicked] = useState<string | null>(null);
  const [linking, setLinking] = useState(false);
  const [problem, setProblem] = useState<ErrorDto | null>(null);
  const selectId = useId();

  const names = state.status === "ready" ? state.value.branches.map((branch) => branch.name) : [];
  const branch = picked ?? (names.includes(repository.default_branch) ? repository.default_branch : (names[0] ?? ""));

  const link = async () => {
    setLinking(true);
    setProblem(null);
    try {
      await reads.setLink(projectId, repository.id, repository.full_name, branch);
      onLinked();
    } catch (reason) {
      setProblem(toErrorDto(reason));
      setLinking(false);
    }
  };

  return (
    <div className={styles.picker}>
      <p className={styles.line}>
        Branch of <strong>{repository.full_name}</strong>
      </p>
      {state.status === "loading" ? <p className={styles.line}>Reading the branches…</p> : null}
      {state.status === "failed" ? (
        <>
          <ErrorNotice error={state.error} />
          <div className={styles.actions}>
            <Button size="sm" onClick={() => setAttempt((count) => count + 1)}>
              Retry
            </Button>
          </div>
        </>
      ) : null}
      {state.status === "ready" ? (
        <>
          <label htmlFor={selectId} className={styles.label}>
            Branch
          </label>
          <select id={selectId} className={styles.select} value={branch} onChange={(event) => setPicked(event.target.value)}>
            {names.map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>
          {state.value.truncated ? (
            <p className={styles.warning} role="status">
              List cut: more branches exist than shown
            </p>
          ) : null}
        </>
      ) : null}
      {problem ? <ErrorNotice error={problem} /> : null}
      <div className={styles.actions}>
        <Button size="sm" variant="primary" disabled={linking || branch === ""} onClick={() => void link()}>
          {linking ? "Linking…" : "Link"}
        </Button>
        {onBack ? (
          <Button size="sm" disabled={linking} onClick={onBack}>
            Back
          </Button>
        ) : null}
        <Button size="sm" disabled={linking} onClick={onClose}>
          Cancel
        </Button>
      </div>
    </div>
  );
}

function RepositoryStep({ onChoose, onClose }: { onChoose: (repository: RemoteRepositoryDto) => void; onClose: () => void }) {
  const { reads } = useGitHub();
  const [attempt, setAttempt] = useState(0);
  const load = useCallback(() => reads.repositories(), [reads, attempt]);
  const state = useLoad(load);
  const [query, setQuery] = useState("");
  const [problem, setProblem] = useState<ErrorDto | null>(null);
  const searchId = useId();

  const openInstall = () => {
    setProblem(null);
    reads.openPage("install").catch((reason) => setProblem(toErrorDto(reason)));
  };

  let body = null;
  if (state.status === "loading") {
    body = <p className={styles.line}>Reading the repositories…</p>;
  } else if (state.status === "failed") {
    body = (
      <>
        <ErrorNotice error={state.error} />
        <div className={styles.actions}>
          <Button size="sm" onClick={() => setAttempt((count) => count + 1)}>
            Retry
          </Button>
        </div>
      </>
    );
  } else if (state.value.repositories.length === 0) {
    body = (
      <>
        <p className={styles.line}>
          {state.value.installations === 0
            ? "The Cortex GitHub App is not installed on any repository yet"
            : "The Cortex GitHub App can see no repository yet"}
        </p>
        <div className={styles.actions}>
          <Button size="sm" onClick={openInstall}>
            Choose repositories on GitHub
          </Button>
        </div>
      </>
    );
  } else {
    const needle = query.trim().toLowerCase();
    const shown = state.value.repositories.filter((repository) => repository.full_name.toLowerCase().includes(needle));
    body = (
      <>
        <label htmlFor={searchId} className={styles.label}>
          Search repositories
        </label>
        <input id={searchId} className={styles.input} type="search" value={query} onChange={(event) => setQuery(event.target.value)} />
        {state.value.truncated ? (
          <p className={styles.warning} role="status">
            List cut: more repositories exist than shown
          </p>
        ) : null}
        {shown.length === 0 ? (
          <p className={styles.line}>No repository matches your search.</p>
        ) : (
          <ul className={styles.list} aria-label="Repositories">
            {shown.map((repository) => (
              <li key={repository.id}>
                <button type="button" className={styles.change} onClick={() => onChoose(repository)}>
                  <span className={styles.changePath}>{repository.full_name}</span>
                  {repository.private ? <span className={styles.kind}>private</span> : null}
                </button>
              </li>
            ))}
          </ul>
        )}
      </>
    );
  }

  return (
    <div className={styles.picker}>
      {body}
      {problem ? <ErrorNotice error={problem} onDismiss={() => setProblem(null)} /> : null}
      <div className={styles.actions}>
        <Button size="sm" onClick={onClose}>
          Cancel
        </Button>
      </div>
    </div>
  );
}

/** The GitHub side of the project: its link, the remote branch next to the local one, and the picker that makes or changes the link. */
function GitHubLink({ projectId, generation }: { projectId: string; generation: number }) {
  const { github, reads } = useGitHub();
  const [attempt, setAttempt] = useState(0);
  const connection = github?.state ?? "not_connected";
  // The connection moves (connected, disconnected, expired): GitHub is asked again.
  const load = useCallback(() => reads.projectGithub(projectId), [reads, projectId, generation, attempt, connection]);
  const state = useLoad(load);
  const [picking, setPicking] = useState<{ repository: RemoteRepositoryDto | null } | null>(null);
  const [problem, setProblem] = useState<ErrorDto | null>(null);

  const unlink = async () => {
    setProblem(null);
    try {
      await reads.clearLink(projectId);
      setAttempt((count) => count + 1);
    } catch (reason) {
      setProblem(toErrorDto(reason));
    }
  };

  let status = null;
  if (state.status === "failed") {
    status = (
      <>
        <ErrorNotice error={state.error} />
        <div className={styles.actions}>
          <Button size="sm" onClick={() => setAttempt((count) => count + 1)}>
            Retry
          </Button>
        </div>
      </>
    );
  } else if (state.status === "ready") {
    const { link, remote } = state.value;
    const removed = remote.state === "failed" && remote.error?.code === "github.branch_not_found";
    status = (
      <>
        {link ? (
          <>
            <p className={styles.line}>{`Local branch: ${state.value.local_branch ?? "detached HEAD"} (from Git)`}</p>
            <p className={styles.line}>{`Linked GitHub branch: ${link.full_name} ${link.branch} (from GitHub)`}</p>
            <RemoteLine status={state.value} />
          </>
        ) : null}
        {state.value.local_error ? <ErrorNotice error={state.value.local_error} /> : null}
        {remote.state === "failed" && remote.error ? (
          <>
            {removed ? (
              <p className={styles.warning} role="status">
                The branch was removed on GitHub
              </p>
            ) : (
              <ErrorNotice error={remote.error} />
            )}
            <div className={styles.actions}>
              {removed && link ? (
                <Button
                  size="sm"
                  onClick={() =>
                    setPicking({
                      repository: { id: link.repository_id, full_name: link.full_name, private: false, default_branch: "", html_url: "" },
                    })
                  }
                >
                  Choose another branch
                </Button>
              ) : (
                <Button size="sm" onClick={() => setAttempt((count) => count + 1)}>
                  Retry
                </Button>
              )}
            </div>
          </>
        ) : null}
        {connection === "connected" ? null : (
          <p className={styles.line}>
            {connection === "expired"
              ? "GitHub no longer accepts the saved authorization. Reconnect in Settings > My Account to link a repository."
              : "Connect GitHub in Settings > My Account to link a repository."}
          </p>
        )}
        {connection === "connected" && picking === null ? (
          <div className={styles.actions}>
            <Button size="sm" onClick={() => setPicking({ repository: null })}>
              {link ? "Change repository" : "Link a repository"}
            </Button>
            {link ? (
              <Button size="sm" onClick={() => void unlink()}>
                Unlink
              </Button>
            ) : null}
          </div>
        ) : null}
      </>
    );
  }

  const close = () => setPicking(null);
  return (
    <>
      <h3 className={styles.subtitle}>GitHub</h3>
      {state.status === "loading" ? <p className={styles.line}>Reading the link…</p> : null}
      {status}
      {problem ? <ErrorNotice error={problem} onDismiss={() => setProblem(null)} /> : null}
      {picking ? (
        <PickRepository
          key={picking.repository?.full_name ?? ""}
          projectId={projectId}
          initial={picking.repository}
          onLinked={() => {
            close();
            setAttempt((count) => count + 1);
          }}
          onClose={close}
        />
      ) : null}
      <p className={styles.note}>Cortex never clones or changes your folder.</p>
    </>
  );
}

/** Choosing a repository, then one of its branches: the repository step is skipped when the branch of a link is replaced. */
function PickRepository({
  projectId,
  initial,
  onLinked,
  onClose,
}: {
  projectId: string;
  initial: RemoteRepositoryDto | null;
  onLinked: () => void;
  onClose: () => void;
}) {
  const [chosen, setChosen] = useState<RemoteRepositoryDto | null>(initial);
  return chosen ? (
    <BranchStep
      projectId={projectId}
      repository={chosen}
      onBack={initial ? null : () => setChosen(null)}
      onLinked={onLinked}
      onClose={onClose}
    />
  ) : (
    <RepositoryStep onChoose={setChosen} onClose={onClose} />
  );
}

/**
 * What Git says about the project's repository (changes, recent commits, the diff of a file) and what GitHub says
 * about the branch it follows. Read-only: the diff shows here and goes nowhere; nothing is read until the screen is
 * open, and Refresh and Retry are the person's own clicks. Give it a `key` of the project: it keeps nothing across projects.
 */
export function RepositoryPanel({ projectId }: { projectId: string }) {
  const { reads } = useGitHub();
  const [generation, setGeneration] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);
  const load = useCallback(
    () =>
      Promise.all([reads.changes(projectId), reads.history(projectId)]).then(([changes, commits]) => ({ changes, commits })),
    [reads, projectId, generation],
  );
  const state = useLoad(load);
  const refresh = () => setGeneration((count) => count + 1);
  // GitHub is asked only once Git showed a repository; a Refresh afterwards keeps the GitHub part (and its picker) in place.
  const found = useRef(false);
  if (state.status === "ready") found.current = true;

  let body = null;
  let hasRepository = true;
  if (state.status === "loading") {
    body = <p className={styles.line}>Reading the repository…</p>;
  } else if (state.status === "failed") {
    const plain = NO_REPOSITORY[state.error.code];
    hasRepository = plain === undefined;
    body = plain ? (
      <p className={styles.line}>{plain}</p>
    ) : (
      <>
        <ErrorNotice error={state.error} />
        <div className={styles.actions}>
          <Button size="sm" onClick={refresh}>
            Retry
          </Button>
        </div>
      </>
    );
  } else {
    const { changes, commits } = state.value;
    const file = changes.files.find((candidate) => candidate.path === selected);
    body = (
      <>
        <p className={styles.line}>{branchLine(changes)}</p>
        {changes.clean && changes.files.length === 0 ? (
          <p className={styles.line}>No local changes</p>
        ) : (
          <ul className={styles.list} aria-label="Changed files">
            {changes.files.map((candidate) => (
              <ChangeRow
                key={candidate.path}
                file={candidate}
                selected={candidate.path === selected}
                onSelect={() => setSelected(candidate.path === selected ? null : candidate.path)}
              />
            ))}
          </ul>
        )}
        {changes.truncated ? (
          <p className={styles.warning} role="status">
            List cut: more files changed than shown
          </p>
        ) : null}
        {file ? <FileDiff key={file.path} projectId={projectId} file={file} generation={generation} /> : null}
        <Commits commits={commits} />
      </>
    );
  }

  return (
    <div className={styles.panel}>
      <div className={styles.head}>
        <h3 className={styles.subtitle}>Local changes</h3>
        <Button size="sm" disabled={state.status === "loading"} onClick={refresh}>
          Refresh
        </Button>
      </div>
      {body}
      {hasRepository && found.current ? <GitHubLink projectId={projectId} generation={generation} /> : null}
    </div>
  );
}
