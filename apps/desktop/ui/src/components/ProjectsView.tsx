import { FolderGit2, GitFork, Layers, Network, RefreshCw, Trash2, TriangleAlert } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import {
  siAngular,
  siAstro,
  siBevy,
  siBun,
  siCmake,
  siDart,
  siDeno,
  siDjango,
  siDocker,
  siDotnet,
  siElectron,
  siExpress,
  siFastapi,
  siFastify,
  siFlask,
  siGo,
  siGradle,
  siJavascript,
  siJest,
  siLeptos,
  siMake,
  siNestjs,
  siNextdotjs,
  siNpm,
  siNuxt,
  siOpenjdk,
  siPhp,
  siPnpm,
  siPoetry,
  siPython,
  siReact,
  siRocket,
  siRuby,
  siRust,
  siSolid,
  siSvelte,
  siTailwindcss,
  siTauri,
  siTypescript,
  siUv,
  siVite,
  siVitest,
  siVuedotjs,
  siYarn,
  siYew,
  type SimpleIcon,
} from "simple-icons";

import type { CodeGraphDto, ProjectAccess, ProjectDto, ProjectInsightsDto, StackFindingDto, StackKind } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useProjects } from "../state/ProjectsProvider";
import { formatAge, formatTokens } from "../usageFormat";
import { Button } from "./Button";
import { Stat } from "./Charts";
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

const STACK_GROUPS: { kind: StackKind; title: string }[] = [
  { kind: "language", title: "Languages" },
  { kind: "framework", title: "Frameworks" },
  { kind: "tool", title: "Tools" },
];

/** The logo of each name the Core's stack detection can report; a name missing here gets a plain mark. */
const LOGOS: Record<string, SimpleIcon> = {
  ".NET": siDotnet,
  "Actix Web": siRust,
  Angular: siAngular,
  Astro: siAstro,
  Axum: siRust,
  Bevy: siBevy,
  Bun: siBun,
  CMake: siCmake,
  Dart: siDart,
  Deno: siDeno,
  Django: siDjango,
  Docker: siDocker,
  Electron: siElectron,
  Express: siExpress,
  FastAPI: siFastapi,
  Fastify: siFastify,
  Flask: siFlask,
  Go: siGo,
  Gradle: siGradle,
  Java: siOpenjdk,
  JavaScript: siJavascript,
  Jest: siJest,
  Leptos: siLeptos,
  Make: siMake,
  NestJS: siNestjs,
  "Next.js": siNextdotjs,
  npm: siNpm,
  Nuxt: siNuxt,
  PHP: siPhp,
  Pipenv: siPython,
  pnpm: siPnpm,
  Poetry: siPoetry,
  Python: siPython,
  React: siReact,
  "React Native": siReact,
  Rocket: siRocket,
  Ruby: siRuby,
  Rust: siRust,
  Solid: siSolid,
  Svelte: siSvelte,
  SvelteKit: siSvelte,
  "Tailwind CSS": siTailwindcss,
  Tauri: siTauri,
  TypeScript: siTypescript,
  uv: siUv,
  Vite: siVite,
  Vitest: siVitest,
  Vue: siVuedotjs,
  Yarn: siYarn,
  Yew: siYew,
};

/** A brand colour too dark to read on the dark themes is drawn in the text colour instead. */
function logoColor(hex: string): string {
  const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.28 ? "var(--text)" : `#${hex}`;
}

function Card({ id, icon, title, aside, children }: { id: string; icon: ReactNode; title: string; aside?: ReactNode; children: ReactNode }) {
  return (
    <section className={styles.card} aria-labelledby={id}>
      <div className={styles.cardHead}>
        <span className={styles.cardIcon} aria-hidden="true">
          {icon}
        </span>
        <h2 id={id} className={styles.cardTitle}>
          {title}
        </h2>
        {aside}
      </div>
      {children}
    </section>
  );
}

function Repository({ insights }: { insights: ProjectInsightsDto }) {
  const { repository } = insights;
  const chips = (
    <span className={styles.headChips}>
      {repository.linked_worktree ? (
        <span className={styles.chip}>
          <GitFork size={12} aria-hidden="true" />
          linked worktree
        </span>
      ) : null}
      {repository.subfolder && repository.top_level ? (
        <span className={styles.chip} title={repository.top_level}>
          inside a larger repository
        </span>
      ) : null}
      {insights.isolation_blocker !== null ? (
        <span className={`${styles.chip} ${styles.chipWarn}`} title={insights.isolation_blocker}>
          <TriangleAlert size={12} aria-hidden="true" />
          No worktrees for tasks
        </span>
      ) : null}
    </span>
  );
  let body;
  if (repository.state === "found") body = <RepositoryPanel key={insights.project.project_id} projectId={insights.project.project_id} />;
  else if (repository.state === "none") body = <p className={styles.line}>Not a Git repository</p>;
  else if (repository.state === "git_missing") body = <p className={styles.line}>Git was not found</p>;
  else body = <p className={styles.line}>{repository.reason ?? "Git could not read this folder."}</p>;
  return (
    <Card id="project-repository" icon={<FolderGit2 size={16} />} title="Repository" aside={chips}>
      {body}
    </Card>
  );
}

/** What the code graph's state says, in a few words (WIT-58). */
function graphStatus(graph: CodeGraphDto, now: number): string {
  const age = formatAge(graph.updated_at, now);
  switch (graph.state) {
    case "ready":
      return age ? `Up to date · ${age}` : "Up to date";
    case "queued":
      return "Update queued";
    case "running":
      return "Updating in the background…";
    case "failed":
      return age ? `The last update failed; the graph from ${age} still answers.` : "The last update failed.";
    case "tool_missing":
      return "The code graph tool is not installed. Install it once with: uv tool install graphifyy";
    case "missing":
      return "Not built yet. Cortex builds it when an objective ends or an agent's session closes.";
  }
}

function CodeGraph() {
  const { codeGraph, graphError, refreshGraph } = useProjects();
  const busy = codeGraph?.state === "queued" || codeGraph?.state === "running";
  const saved =
    codeGraph?.corpus_tokens && codeGraph.query_tokens && codeGraph.corpus_tokens > codeGraph.query_tokens
      ? { tokens: codeGraph.corpus_tokens - codeGraph.query_tokens, times: Math.round(codeGraph.corpus_tokens / codeGraph.query_tokens) }
      : null;
  const update = (
    <Button size="sm" className={styles.headButton} disabled={codeGraph === null || busy} onClick={() => void refreshGraph()}>
      <RefreshCw size={13} aria-hidden="true" className={busy ? styles.spin : undefined} />
      Update
    </Button>
  );
  return (
    <Card id="project-code-graph" icon={<Network size={16} />} title="Code graph" aside={update}>
      {codeGraph ? (
        <p className={styles.status} data-graph-state={codeGraph.state}>
          <span className={styles.statusDot} aria-hidden="true" />
          {graphStatus(codeGraph, Date.now())}
        </p>
      ) : graphError ? null : (
        <p className={styles.line}>Reading the graph…</p>
      )}
      {saved ? (
        <div className={styles.saved} data-tokens-saved>
          <strong className={styles.savedValue} title={saved.tokens.toLocaleString("en-US")}>
            {formatTokens(saved.tokens)}
          </strong>
          <span className={styles.savedLabel}>tokens saved per question</span>
          <span className={styles.savedTimes}>{`${saved.times.toLocaleString("en-US")}× fewer than reading the whole project`}</span>
        </div>
      ) : codeGraph?.state === "ready" ? (
        <p className={styles.note}>The tokens it saves are measured at the next update.</p>
      ) : null}
      {codeGraph?.nodes !== null && codeGraph?.nodes !== undefined ? (
        <div className={styles.stats}>
          <Stat value={codeGraph.nodes.toLocaleString("en-US")} label="Nodes" hint="Files, functions and classes" />
          <Stat value={(codeGraph.edges ?? 0).toLocaleString("en-US")} label="Links" hint="How they depend on each other" />
        </div>
      ) : null}
      {codeGraph?.state === "failed" && codeGraph.error ? <p className={`${styles.note} ${styles.mono}`}>{codeGraph.error}</p> : null}
      {graphError ? <ErrorNotice error={graphError} /> : null}
    </Card>
  );
}

function StackChip({ finding }: { finding: StackFindingDto }) {
  const logo = LOGOS[finding.name];
  const evidence = [...finding.evidence, ...(finding.more_evidence > 0 ? [`+${finding.more_evidence} more`] : [])];
  return (
    <li className={styles.stackChip} title={evidence.length > 0 ? `Found in ${evidence.join(", ")}` : undefined} data-confidence={finding.confidence}>
      {logo ? (
        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" style={{ fill: logoColor(logo.hex) }}>
          <path d={logo.path} />
        </svg>
      ) : (
        <span className={styles.plainLogo} aria-hidden="true">
          {finding.name.slice(0, 1)}
        </span>
      )}
      {finding.name}
    </li>
  );
}

function Stack({ stack }: { stack: StackFindingDto[] }) {
  return (
    <Card id="project-stack" icon={<Layers size={16} />} title="Stack">
      {stack.length === 0 ? (
        <p className={styles.line}>No known manifest found, so nothing is inferred.</p>
      ) : (
        STACK_GROUPS.map(({ kind, title }) => {
          const found = stack.filter((finding) => finding.kind === kind);
          if (found.length === 0) return null;
          return (
            <div key={kind} className={styles.group} role="group" aria-label={title}>
              <h3 className={styles.groupTitle}>{title}</h3>
              <ul className={styles.stackList}>
                {found.map((finding) => (
                  <StackChip key={finding.name} finding={finding} />
                ))}
              </ul>
            </div>
          );
        })
      )}
    </Card>
  );
}

function Skipped({ insights }: { insights: ProjectInsightsDto }) {
  if (insights.skipped.length === 0) return null;
  return (
    <section className={styles.skipped} aria-label="Not looked at">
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
 * The Projects screen: the project chosen at the top, and what Cortex finds in its folder: the Git repository, the
 * code graph and the stack its manifests name. Instruction files live in Extensions > Behaviours.
 */
export function ProjectsView() {
  const { state, reload } = useAgents();
  const { projectId, insights, error, problem, refresh, select, remove, dismissProblem } = useProjects();
  const [removing, setRemoving] = useState<ProjectDto | null>(null);

  // Opening the screen, or choosing another project, shows the folder as it is now, not as it was at the last look.
  useEffect(() => {
    void refresh();
  }, [refresh, projectId]);

  const project = state.projects.find((candidate) => candidate.project_id === projectId);
  const agents = insights?.agents ?? 0;

  let content;
  if (state.loadError) {
    content = (
      <div className={styles.message}>
        <ErrorNotice error={state.loadError} />
        <div className={styles.retry}>
          <Button onClick={reload}>Retry</Button>
        </div>
      </div>
    );
  } else if (!state.loaded) {
    content = (
      <p className={`${styles.message} ${styles.line}`} data-loading>
        Loading projects…
      </p>
    );
  } else if (project === undefined) {
    content = <p className={`${styles.message} ${styles.line}`}>No projects yet. Connect a folder to see its repository, code graph and stack.</p>;
  } else if (insights === null) {
    content = error ? null : <p className={`${styles.message} ${styles.line}`}>Looking at the folder…</p>;
  } else if (insights.access !== "readable") {
    content = (
      <div className={styles.message}>
        <ErrorNotice error={ACCESS_ERROR[insights.access]} />
        {insights.access_reason ? <p className={`${styles.note} ${styles.mono}`}>{insights.access_reason}</p> : null}
      </div>
    );
  } else {
    content = (
      <>
        <div className={styles.grid}>
          <Repository insights={insights} />
          <div className={styles.column}>
            <CodeGraph />
            <Stack stack={insights.stack} />
          </div>
        </div>
        <Skipped insights={insights} />
      </>
    );
  }

  const removeReason = agents > 0 ? `Remove its ${agents} ${agents === 1 ? "agent" : "agents"} first` : "Remove project";
  return (
    <div className={styles.area}>
      {project ? (
        <div className={styles.toolbar}>
          <div className={styles.pills} role="tablist" aria-label="Projects">
            {state.projects.map((candidate) => (
              <button
                key={candidate.project_id}
                type="button"
                role="tab"
                aria-selected={candidate.project_id === project.project_id}
                className={styles.pill}
                onClick={() => select(candidate.project_id)}
              >
                <FolderGit2 size={14} aria-hidden="true" />
                {candidate.name}
              </button>
            ))}
          </div>
          <span className={styles.path} title={project.root_path}>
            {project.root_path}
          </span>
          <button
            type="button"
            className={styles.iconButton}
            aria-label={`Remove project ${project.name}`}
            title={removeReason}
            disabled={agents > 0}
            onClick={() => setRemoving(project)}
          >
            <Trash2 size={15} aria-hidden="true" />
          </button>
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
