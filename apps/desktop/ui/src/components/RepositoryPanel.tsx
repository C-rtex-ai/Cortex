import { ArrowDown, ArrowUp, ChevronRight, FileDiff as FileDiffIcon, GitBranch, GitCommitHorizontal, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ChangeKind, ChangedFileDto, CommitDto, ErrorDto, FileDiffDto, RepositoryChangesDto } from "../api/types";
import { accentOf } from "../feed";
import { useGitHub } from "../state/GitHubProvider";
import { formatAge } from "../usageFormat";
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

/** The letter of a change, as Git's short status shows it. */
const KIND_LETTER: Record<ChangeKind, string> = {
  added: "A",
  modified: "M",
  deleted: "D",
  renamed: "R",
  copied: "C",
  type_changed: "T",
  untracked: "U",
  conflicted: "!",
};

function BranchChips({ changes }: { changes: RepositoryChangesDto }) {
  const where = changes.detached ? `detached${changes.head ? ` at ${changes.head}` : ""}` : (changes.branch ?? "no branch yet");
  return (
    <>
      <span className={styles.chip} title="Branch">
        <GitBranch size={13} aria-hidden="true" />
        {where}
      </span>
      {changes.upstream ? (
        <span className={styles.chip} title={`Upstream ${changes.upstream}`}>
          {changes.ahead !== null && changes.behind !== null ? (
            <>
              <ArrowUp size={12} aria-label="ahead" />
              {changes.ahead}
              <ArrowDown size={12} aria-label="behind" />
              {changes.behind}
            </>
          ) : null}
          <span className={styles.muted}>{changes.upstream}</span>
        </span>
      ) : (
        <span className={`${styles.chip} ${styles.muted}`}>no upstream</span>
      )}
    </>
  );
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
  const slash = file.display_path.lastIndexOf("/");
  return (
    <li>
      <button type="button" className={styles.change} aria-expanded={selected} onClick={onSelect}>
        <span className={styles.kind} data-kind={file.kind} title={KIND_TEXT[file.kind]}>
          {KIND_LETTER[file.kind]}
          <span className={styles.srOnly}>{` ${KIND_TEXT[file.kind]}`}</span>
        </span>
        <span className={styles.changePath}>
          {renamed ? (
            `${safe(file.original_path ?? "")} → ${file.display_path}`
          ) : (
            <>
              <span className={styles.muted}>{file.display_path.slice(0, slash + 1)}</span>
              {file.display_path.slice(slash + 1)}
            </>
          )}
        </span>
        <span className={styles.marks}>
          {file.staged ? <span>staged</span> : null}
          {file.unstaged ? <span>unstaged</span> : null}
        </span>
      </button>
    </li>
  );
}

/** Two letters for an author, and a colour of their own that stays the same across lists. */
const AUTHOR_COLORS = ["var(--info)", "var(--violet)", "var(--teal)", "var(--rose)", "var(--warning)", "var(--healthy)"];
function initials(name: string): string {
  const words = safe(name).trim().split(/[\s._-]+/).filter(Boolean);
  return ((words[0]?.[0] ?? "?") + (words[1]?.[0] ?? "")).toUpperCase();
}

function Commits({ commits }: { commits: CommitDto[] }) {
  const now = Date.now();
  return (
    <section className={styles.block} aria-label="Recent commits">
      <h3 className={styles.blockTitle}>
        <GitCommitHorizontal size={15} aria-hidden="true" />
        Recent commits
      </h3>
      {commits.length === 0 ? (
        <p className={styles.line}>No commits yet</p>
      ) : (
        <ul className={styles.list}>
          {commits.map((commit) => (
            <li key={commit.id} className={styles.commit}>
              <span
                className={styles.avatar}
                style={{ background: AUTHOR_COLORS[accentOf(commit.author, AUTHOR_COLORS.length)] }}
                title={safe(commit.author)}
                aria-hidden="true"
              >
                {initials(commit.author)}
              </span>
              <span className={styles.commitText}>
                <span className={styles.commitSubject}>{safe(commit.subject)}</span>
                <span className={styles.muted}>{`${safe(commit.author)} · ${formatAge(commit.date, now) ?? commit.date.slice(0, 10)}`}</span>
              </span>
              <code className={styles.sha} title={commit.id}>
                {commit.short_id}
              </code>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/**
 * What Git says about the project's repository: its branch, the local changes (folded until opened), the diff of a
 * file and the recent commits. Read-only: the diff shows here and goes nowhere. Give it a `key` of the project.
 */
export function RepositoryPanel({ projectId }: { projectId: string }) {
  const { reads } = useGitHub();
  const [generation, setGeneration] = useState(0);
  const [selected, setSelected] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const load = useCallback(
    () =>
      Promise.all([reads.changes(projectId), reads.history(projectId)]).then(([changes, commits]) => ({ changes, commits })),
    [reads, projectId, generation],
  );
  const state = useLoad(load);
  const refresh = () => setGeneration((count) => count + 1);

  let body = null;
  if (state.status === "loading") {
    body = <p className={styles.line}>Reading the repository…</p>;
  } else if (state.status === "failed") {
    const plain = NO_REPOSITORY[state.error.code];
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
    const count = changes.files.length;
    const tally = (kinds: ChangeKind[]) => changes.files.filter((candidate) => kinds.includes(candidate.kind)).length;
    const added = tally(["added", "untracked", "copied"]);
    const modified = tally(["modified", "renamed", "type_changed", "conflicted"]);
    const deleted = tally(["deleted"]);
    body = (
      <>
        <section className={styles.block} aria-label="Local changes">
          {count === 0 ? (
            <h3 className={styles.blockTitle}>
              <FileDiffIcon size={15} aria-hidden="true" />
              No local changes
            </h3>
          ) : (
            <button type="button" className={styles.fold} aria-expanded={open} onClick={() => setOpen((value) => !value)}>
              <ChevronRight size={15} className={styles.chevron} data-open={open || undefined} aria-hidden="true" />
              <FileDiffIcon size={15} aria-hidden="true" />
              <span className={styles.blockTitleText}>Local changes</span>
              <span className={styles.count}>{`${count}${changes.truncated ? "+" : ""} ${count === 1 ? "file" : "files"}`}</span>
              <span className={styles.tally}>
                {added > 0 ? <span data-kind="added">{`+${added}`}</span> : null}
                {modified > 0 ? <span data-kind="modified">{`~${modified}`}</span> : null}
                {deleted > 0 ? <span data-kind="deleted">{`−${deleted}`}</span> : null}
              </span>
            </button>
          )}
          {open && count > 0 ? (
            <ul className={`${styles.list} ${styles.changes}`} aria-label="Changed files">
              {changes.files.map((candidate) => (
                <ChangeRow
                  key={candidate.path}
                  file={candidate}
                  selected={candidate.path === selected}
                  onSelect={() => setSelected(candidate.path === selected ? null : candidate.path)}
                />
              ))}
            </ul>
          ) : null}
          {open && changes.truncated ? (
            <p className={styles.warning} role="status">
              List cut: more files changed than shown
            </p>
          ) : null}
          {open && file ? <FileDiff key={file.path} projectId={projectId} file={file} generation={generation} /> : null}
        </section>
        <Commits commits={commits} />
      </>
    );
  }

  return (
    <div className={styles.panel}>
      <div className={styles.chips}>
        {state.status === "ready" ? <BranchChips changes={state.value.changes} /> : null}
        <button
        type="button"
        className={styles.refresh}
        aria-label="Refresh"
        title="Refresh"
        disabled={state.status === "loading"}
        onClick={refresh}
      >
          <RefreshCw size={14} aria-hidden="true" />
        </button>
      </div>
      {body}
    </div>
  );
}
