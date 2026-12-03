import { useEffect, useId, useState } from "react";

import type {
  CodeGraphDto,
  InstructionDto,
  InstructionState,
  ProjectAccess,
  ProjectDto,
  ProjectInsightsDto,
  RuntimeContextDto,
  StackFindingDto,
  StackKind,
  WorkingTreeDto,
} from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useProjects } from "../state/ProjectsProvider";
import { Button } from "./Button";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorNotice, type NoticeError } from "./ErrorNotice";
import { RepositoryPanel } from "./RepositoryPanel";
import styles from "./ProjectsView.module.css";

/** Why the folder cannot be looked at, in the words of the notice; the Core's codes for the same condition at connect time. */
const ACCESS_ERROR: Record<Exclude<ProjectAccess, "readable">, NoticeError> = {
  missing: {
    code: "project.invalid_root",
    category: "user",
    message: "The folder of this project is not there.",
    remediation: "Put it back where it was and press Look again, or remove the project.",
  },
  not_a_folder: {
    code: "project.invalid_root",
    category: "user",
    message: "The path of this project is not a folder.",
    remediation: "Remove the project and connect the folder again.",
  },
  denied: {
    code: "project.unreadable_root",
    category: "user",
    message: "Cortex is not allowed to read the folder of this project.",
    remediation: "Fix the folder's permissions and press Look again, or remove the project.",
  },
};

const STATE_TEXT: Record<InstructionState, string> = {
  pending: "Not reviewed",
  included: "Included",
  changed: "Changed since you included it — not given to agents",
  excluded: "Excluded",
  unavailable: "Unavailable",
};

/** A file waiting for a decision gets a ring like a changed one; an included one is the only fill. */
const DOT_CLASS: Record<InstructionState, string> = {
  pending: styles.attention,
  included: styles.healthy,
  changed: styles.attention,
  excluded: styles.idle,
  unavailable: styles.idle,
};

const STACK_GROUPS: { kind: StackKind; title: string }[] = [
  { kind: "language", title: "Languages" },
  { kind: "framework", title: "Frameworks" },
  { kind: "tool", title: "Tools" },
];

const UNTRUSTED =
  "Instruction files are untrusted text from the repository, shown here so you can review them. Cortex hands an agent only the files you include, as guidance that cannot change permissions, approvals or Cortex rules. Excluding a file does not stop an agent CLI from reading CLAUDE.md or AGENTS.md from the project folder on its own; Cortex cannot turn that off.";

/** The same meaning at the file: not handing a file over is not hiding it from an agent CLI that reads the folder itself. */
const CLI_MAY_READ = "An agent CLI may still read it from the folder on its own.";
const HANDED_HINT: Partial<Record<InstructionState, string>> = {
  pending: `Cortex does not hand it to agents until you include it. ${CLI_MAY_READ}`,
  excluded: `Cortex does not hand it to agents. ${CLI_MAY_READ}`,
};

/** A string, not JSX text: the preview shows such characters as the literal `<U+XXXX>`. */
const HIDDEN_WARNING = "Contains hidden or control characters, shown in the preview as <U+XXXX>";

function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KiB` : `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

/** "A", "A and B", "A, B and C". */
function listOf(names: string[]): string {
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

function changesText(changes: WorkingTreeDto): string {
  const counts = (
    [
      [changes.staged, "staged"],
      [changes.modified, "modified"],
      [changes.untracked, "untracked"],
      [changes.conflicted, "conflicted"],
    ] as const
  )
    .filter(([count]) => count > 0)
    .map(([count, label]) => `${count} ${label}`);
  if (counts.length > 0) return counts.join(", ");
  return changes.clean ? "clean" : "changed";
}

function receiversText(runtimes: RuntimeContextDto[]): string {
  const takes = runtimes.filter((runtime) => runtime.takes_instructions).map((runtime) => runtime.name);
  const not = runtimes.filter((runtime) => !runtime.takes_instructions).map((runtime) => runtime.name);
  const first = takes.length > 0 ? `Included files reach agents running on ${listOf(takes)}.` : "No runtime receives included files.";
  return not.length > 0 ? `${first} Agents running on ${listOf(not)} do not receive them.` : first;
}

function Repository({ insights }: { insights: ProjectInsightsDto }) {
  const { repository } = insights;
  const { changes } = repository;
  let facts;
  if (repository.state === "found") {
    facts = (
      <dl className={styles.facts}>
        <dt>Branch</dt>
        <dd>{repository.branch ?? "detached HEAD"}</dd>
        <dt>Head</dt>
        <dd className={styles.mono}>{repository.head ?? "no commits yet"}</dd>
        {changes ? (
          <>
            <dt>Working tree</dt>
            <dd>
              {changesText(changes)}
              {changes.partial ? <span className={styles.muted}> (counts are lower bounds)</span> : null}
            </dd>
          </>
        ) : null}
        {repository.subfolder && repository.top_level ? (
          <>
            <dt>Folder</dt>
            <dd className={styles.breakable}>{`inside a repository at ${repository.top_level}`}</dd>
          </>
        ) : null}
        {repository.linked_worktree ? (
          <>
            <dt>Worktree</dt>
            <dd>linked worktree</dd>
          </>
        ) : null}
      </dl>
    );
  } else if (repository.state === "none") {
    facts = <p className={styles.line}>Not a Git repository</p>;
  } else if (repository.state === "git_missing") {
    facts = <p className={styles.line}>Git was not found</p>;
  } else {
    facts = <p className={styles.line}>{repository.reason ?? "Git could not read this folder."}</p>;
  }
  return (
    <section className={styles.section} aria-labelledby="project-repository">
      <div className={styles.sectionHead}>
        <h2 id="project-repository" className={styles.sectionTitle}>
          Repository
        </h2>
      </div>
      {facts}
      {repository.state === "found" ? <RepositoryPanel key={insights.project.project_id} projectId={insights.project.project_id} /> : null}
      <p className={styles.note}>
        {`Tasks that need their own worktree: ${
          insights.isolation_blocker === null ? "available" : `unavailable — ${insights.isolation_blocker}`
        }`}
      </p>
    </section>
  );
}

/** What the code graph's state says, in plain words (WIT-58). */
function graphLine(graph: CodeGraphDto): string {
  const counts =
    graph.nodes !== null ? ` · ${graph.nodes.toLocaleString("en-US")} nodes, ${(graph.edges ?? 0).toLocaleString("en-US")} edges` : "";
  const updated = graph.updated_at ? `updated ${new Date(graph.updated_at).toLocaleString("sv-SE")}` : null;
  switch (graph.state) {
    case "ready":
      return `Ready · ${updated ?? "updated"}${counts}`;
    case "queued":
      return "Update queued: it starts in a few seconds, one project at a time.";
    case "running":
      return "Updating in the background…";
    case "failed":
      return updated ? `The last update failed; the graph ${updated} still answers.` : "The last update failed.";
    case "tool_missing":
      return "Graphify is not installed. Install it once with: uv tool install graphifyy";
    case "missing":
      return "Not built yet. Cortex builds it when an objective ends or an agent's session closes.";
  }
}

function CodeGraph() {
  const { codeGraph, graphError, refreshGraph } = useProjects();
  const busy = codeGraph?.state === "queued" || codeGraph?.state === "running";
  return (
    <section className={styles.section} aria-labelledby="project-code-graph">
      <div className={styles.sectionHead}>
        <h2 id="project-code-graph" className={styles.sectionTitle}>
          Code graph
        </h2>
        <Button disabled={codeGraph === null || busy} onClick={() => void refreshGraph()}>
          Update now
        </Button>
      </div>
      {codeGraph ? (
        <p className={styles.line} data-graph-state={codeGraph.state}>
          {graphLine(codeGraph)}
        </p>
      ) : graphError ? null : (
        <p className={styles.line}>Reading the graph…</p>
      )}
      {codeGraph?.state === "failed" && codeGraph.error ? (
        <p className={`${styles.note} ${styles.mono}`}>{codeGraph.error}</p>
      ) : null}
      {graphError ? <ErrorNotice error={graphError} /> : null}
      <p className={styles.note}>
        Files, functions and classes and how they depend on each other (Graphify). Agents query it before they change
        code; the planner reads it before it splits the work.
      </p>
    </section>
  );
}

function StackRow({ finding }: { finding: StackFindingDto }) {
  return (
    <li className={styles.stackRow}>
      <span className={styles.name}>{finding.name}</span>
      <span className={styles.badge}>{`${finding.confidence} confidence`}</span>
      {finding.evidence.length > 0 || finding.more_evidence > 0 ? (
        <details className={styles.disclosure}>
          <summary>Evidence</summary>
          <ul>
            {finding.evidence.map((file) => (
              <li key={file} className={styles.mono}>
                {file}
              </li>
            ))}
            {finding.more_evidence > 0 ? <li>{`+${finding.more_evidence} more`}</li> : null}
          </ul>
        </details>
      ) : null}
    </li>
  );
}

function Stack({ stack }: { stack: StackFindingDto[] }) {
  return (
    <section className={styles.section} aria-labelledby="project-stack">
      <div className={styles.sectionHead}>
        <h2 id="project-stack" className={styles.sectionTitle}>
          Stack
        </h2>
      </div>
      {stack.length === 0 ? (
        <p className={styles.line}>No known manifest found, so nothing is inferred.</p>
      ) : (
        STACK_GROUPS.map(({ kind, title }) => {
          const found = stack.filter((finding) => finding.kind === kind);
          if (found.length === 0) return null;
          return (
            <div key={kind} className={styles.group} role="group" aria-label={title}>
              <h3 className={styles.groupTitle}>{title}</h3>
              <ul className={styles.list}>
                {found.map((finding) => (
                  <StackRow key={finding.name} finding={finding} />
                ))}
              </ul>
            </div>
          );
        })
      )}
    </section>
  );
}

interface InstructionRowProps {
  file: InstructionDto;
  changing: boolean;
  onDecide: (include: boolean) => void;
}

function InstructionRow({ file, changing, onDecide }: InstructionRowProps) {
  const unavailable = file.state === "unavailable";
  const includeLabel = file.state === "changed" ? "Include changed version" : "Include";
  return (
    <li className={styles.file} aria-label={file.path}>
      <div className={styles.fileHead}>
        <div className={styles.fileInfo}>
          <span className={styles.filePath} title={file.path}>
            {file.path}
          </span>
          <span className={styles.state}>
            <span className={`${styles.dot} ${DOT_CLASS[file.state]}`} aria-hidden="true" />
            <span>{STATE_TEXT[file.state]}</span>
          </span>
          <span className={styles.fileMeta}>
            {[file.format_label, file.folder === "" ? "Whole project" : `Folder ${file.folder}`, sizeText(file.bytes)].join(" · ")}
          </span>
        </div>
        <span className={styles.actions}>
          {file.state === "included" ? null : (
            <Button
              size="sm"
              aria-label={`${includeLabel} ${file.path}`}
              disabled={changing || unavailable}
              onClick={() => onDecide(true)}
            >
              {includeLabel}
            </Button>
          )}
          {file.state === "excluded" ? null : (
            <Button
              size="sm"
              aria-label={`Exclude ${file.path}`}
              disabled={changing || unavailable}
              onClick={() => onDecide(false)}
            >
              Exclude
            </Button>
          )}
        </span>
      </div>
      {unavailable && file.problem_text ? <p className={styles.problem}>{file.problem_text}</p> : null}
      {HANDED_HINT[file.state] ? <p className={styles.problem}>{HANDED_HINT[file.state]}</p> : null}
      {file.secret_like ? <p className={styles.warning}>Looks like it contains a secret; masked below</p> : null}
      {file.hidden_characters ? <p className={styles.warning}>{HIDDEN_WARNING}</p> : null}
      {file.preview !== null ? (
        <details className={styles.disclosure}>
          <summary>Preview</summary>
          {/* The text is the project's own and untrusted: it is only ever rendered as text. */}
          <pre>{file.preview}</pre>
        </details>
      ) : null}
    </li>
  );
}

function Instructions({
  insights,
  changing,
  onDecide,
}: {
  insights: ProjectInsightsDto;
  changing: string | null;
  onDecide: (file: InstructionDto, include: boolean) => void;
}) {
  const { instructions, runtimes, limits } = insights;
  return (
    <section className={styles.section} aria-labelledby="project-instructions">
      <div className={styles.sectionHead}>
        <h2 id="project-instructions" className={styles.sectionTitle}>
          Instruction files
        </h2>
        <span className={styles.sectionCount}>{`${instructions.length} ${instructions.length === 1 ? "file" : "files"}`}</span>
      </div>
      <p className={styles.note}>{UNTRUSTED}</p>
      {instructions.length === 0 ? (
        <p className={styles.line}>No instruction files found in this project.</p>
      ) : (
        <ul className={styles.files} aria-label="Instruction files">
          {instructions.map((file) => (
            <InstructionRow
              key={file.path}
              file={file}
              changing={changing === file.path}
              onDecide={(include) => onDecide(file, include)}
            />
          ))}
        </ul>
      )}
      <p className={styles.note}>{receiversText(runtimes)}</p>
      <p className={styles.note}>
        {`Limits: up to ${limits.instruction_files} files of ${limits.instruction_kib} KiB each are listed, and at most ${limits.delivered_instructions} are handed to one agent.`}
      </p>
    </section>
  );
}

function Skipped({ insights }: { insights: ProjectInsightsDto }) {
  if (insights.skipped.length === 0) return null;
  return (
    <section className={styles.section} aria-label="Not looked at">
      <details className={styles.disclosure}>
        <summary>{`Not looked at (${insights.skipped.length})`}</summary>
        <ul>
          {insights.skipped.map((item, index) => (
            <li key={`${item.reason}:${item.path}:${index}`}>
              <span className={styles.mono}>{item.path === "" ? "project root" : item.path}</span> {item.text}
            </li>
          ))}
        </ul>
      </details>
    </section>
  );
}

/**
 * The Projects screen body: the project chosen at the top, and what Cortex finds in its folder: the Git repository,
 * the stack its manifests name, and the instruction files, which Cortex hands to an agent only after the person includes them.
 */
export function ProjectsView() {
  const { state, reload } = useAgents();
  const { projectId, insights, error, problem, refresh, select, setInstruction, remove, dismissProblem } = useProjects();
  const [removing, setRemoving] = useState<ProjectDto | null>(null);
  const [changing, setChanging] = useState<string | null>(null);
  const pickerId = useId();
  const reasonId = useId();

  // Opening the screen, or choosing another project, shows the folder as it is now, not as it was at the last look.
  useEffect(() => {
    void refresh();
  }, [refresh, projectId]);

  const decide = async (file: InstructionDto, include: boolean) => {
    setChanging(file.path);
    try {
      await setInstruction(file, include);
    } finally {
      setChanging(null);
    }
  };

  const project = state.projects.find((candidate) => candidate.project_id === projectId);
  const agents = insights?.agents ?? 0;

  let content;
  if (state.loadError) {
    content = (
      <div className={styles.section}>
        <ErrorNotice error={state.loadError} />
        <div className={styles.retry}>
          <Button onClick={reload}>Retry</Button>
        </div>
      </div>
    );
  } else if (!state.loaded) {
    content = (
      <div className={styles.section}>
        <p className={styles.line} data-loading>Loading projects…</p>
      </div>
    );
  } else if (project === undefined) {
    content = (
      <div className={styles.section}>
        <p className={styles.line}>No projects yet. Connect a folder to see its repository, stack and instruction files.</p>
      </div>
    );
  } else if (insights === null) {
    content = error ? null : (
      <div className={styles.section}>
        <p className={styles.line}>Looking at the folder…</p>
      </div>
    );
  } else if (insights.access !== "readable") {
    content = (
      <div className={styles.section}>
        <ErrorNotice error={ACCESS_ERROR[insights.access]} />
        {insights.access_reason ? <p className={`${styles.note} ${styles.mono}`}>{insights.access_reason}</p> : null}
      </div>
    );
  } else {
    content = (
      <>
        <Repository insights={insights} />
        <CodeGraph />
        <Stack stack={insights.stack} />
        <Instructions insights={insights} changing={changing} onDecide={(file, include) => void decide(file, include)} />
        <Skipped insights={insights} />
      </>
    );
  }

  return (
    <div className={styles.area}>
      {project ? (
        <div className={styles.toolbar}>
          <label htmlFor={pickerId} className={styles.label}>
            Project
          </label>
          <select
            id={pickerId}
            className={styles.select}
            value={project.project_id}
            onChange={(event) => select(event.target.value)}
          >
            {state.projects.map((candidate) => (
              <option key={candidate.project_id} value={candidate.project_id}>
                {candidate.name}
              </option>
            ))}
          </select>
          <div className={styles.removal}>
            {agents > 0 ? (
              <span id={reasonId} className={styles.hint}>
                {`Remove its ${agents} ${agents === 1 ? "agent" : "agents"} first`}
              </span>
            ) : null}
            <Button
              disabled={agents > 0}
              aria-describedby={agents > 0 ? reasonId : undefined}
              onClick={() => setRemoving(project)}
            >
              Remove project
            </Button>
          </div>
          <span className={styles.path} title={project.root_path}>
            {project.root_path}
          </span>
        </div>
      ) : null}
      {error || problem ? (
        <div className={styles.notice}>
          {error ? <ErrorNotice error={error} /> : null}
          {problem ? <ErrorNotice error={problem} onDismiss={dismissProblem} /> : null}
        </div>
      ) : null}
      {content}
      {removing ? (
        <ConfirmDialog
          title="Remove project?"
          confirmLabel="Remove"
          busyLabel="Removing…"
          destructive
          onConfirm={remove}
          onClose={() => setRemoving(null)}
        >
          <p>
            <strong>{removing.name}</strong> is removed from Cortex. Its folder and the files in it are not touched.
          </p>
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
