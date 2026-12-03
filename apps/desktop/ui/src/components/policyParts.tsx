import type { AgentDto, InvalidEntryDto, PolicyScopeDto, ProjectDto } from "../api/types";
import { shortId } from "./AgentCard";
import styles from "./PolicyView.module.css";

/** `global`, or the kind and the name of the project or Agent (its short id while it is unknown). */
export function policyScopeLabel(
  scope: PolicyScopeDto,
  projects: ProjectDto[],
  agents: AgentDto[],
): { text: string; title?: string } {
  if (scope.target === null) return { text: scope.kind };
  const target = scope.target;
  const known =
    scope.kind === "project"
      ? projects.find((project) => project.project_id === target)?.name
      : agents.find((agent) => agent.agent_id === target)?.display_name;
  return { text: `${scope.kind} ${known ?? shortId(target)}`, title: target };
}

/** The entries of a policy file that are not valid, with the reason; shared by the Hooks and Behaviours screens. */
export function InvalidEntries({ invalid, file, label }: { invalid: InvalidEntryDto[]; file: string; label: string }) {
  if (invalid.length === 0) return null;
  const id = `invalid-${file.replace(/\W/g, "-")}`;
  return (
    <section className={styles.section} aria-labelledby={id}>
      <div className={styles.sectionHead}>
        <h2 id={id} className={styles.sectionTitle}>
          Not valid
        </h2>
        <span className={styles.sectionCount}>
          {`${invalid.length} ${invalid.length === 1 ? "entry" : "entries"}`}
        </span>
      </div>
      <p className={styles.hint}>{`These entries of ${file} are ignored until they are fixed and Cortex restarts.`}</p>
      <div role="table" aria-label={label} className={styles.table}>
        <div role="row" className={`${styles.row} ${styles.invalidCols} ${styles.head}`}>
          {["Entry", "Name", "Problem"].map((name) => (
            <span key={name} role="columnheader">
              {name}
            </span>
          ))}
        </div>
        {invalid.map((entry, position) => (
          <div
            key={`${entry.index ?? "file"}:${position}`}
            role="row"
            className={`${styles.row} ${styles.invalidCols} ${styles.data} ${styles.wrap}`}
          >
            <span role="cell" className={styles.mono}>
              {entry.index === null ? "file" : `#${entry.index + 1}`}
            </span>
            <span role="cell" className={styles.breakable}>
              {entry.name ?? "—"}
            </span>
            <span role="cell" className={styles.breakable}>
              {entry.problem}
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}

/** Where a policy file is, spelled with the data directory the sidebar shows when the Core reported one. */
export function policyFile(dataDir: string | null, file: string): string {
  return dataDir ? `${dataDir}${dataDir.includes("\\") ? "\\" : "/"}${file}` : `${file} in the Cortex data directory`;
}
