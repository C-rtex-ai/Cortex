import { Fragment } from "react";

import type { AgentDto, HookActionDto, HookDto, HookRunDto, InvalidEntryDto, PolicyScopeDto, ProjectDto } from "../api/types";
import { plainHookOutcome } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useHooks } from "../state/HooksProvider";
import { shortId } from "./AgentCard";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./PolicyView.module.css";

/** Local date and time of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatTime(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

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

function agentName(id: string, agents: AgentDto[]): string {
  return agents.find((agent) => agent.agent_id === id)?.display_name ?? shortId(id);
}

/** What the hook does, in one line. */
function actionLabel(action: HookActionDto, agents: AgentDto[]): string {
  switch (action.kind) {
    case "notify":
      return `Notify: ${action.text}`;
    case "send_message":
      return `Message to ${agentName(action.agent_id ?? "", agents)}: ${action.text}`;
    case "create_task": {
      const on = action.agent_id ? ` on ${agentName(action.agent_id, agents)}` : "";
      return `Task (${action.task_type ?? "implementation"}, ${action.priority ?? "normal"}${on}): ${action.text}`;
    }
  }
}

/** What a run did or why it failed, and the chain of hooks when it was not the first link. */
function runDetail(run: HookRunDto): string {
  const what = run.outcome === "failed" ? (run.message ?? "") : (run.message ?? run.effect ?? "");
  const chain = run.origin.length > 1 ? ` · chain ${run.origin.join(" → ")}` : "";
  return `${what}${chain}`;
}

function HookRow({ hook, projects, agents }: { hook: HookDto; projects: ProjectDto[]; agents: AgentDto[] }) {
  const scope = policyScopeLabel(hook.scope, projects, agents);
  const action = actionLabel(hook.action, agents);
  const filter = hook.filter.map((condition) => `${condition.field} = ${condition.value}`).join(", ");
  return (
    <div role="row" className={`${styles.row} ${styles.hookCols} ${styles.data}`}>
      <span role="cell" className={styles.nameCell}>
        <span className={styles.name}>{hook.name}</span>
        <span className={styles.detail} title={action}>
          {action}
        </span>
      </span>
      <span role="cell" className={`${styles.clip} ${styles.mono}`}>
        {hook.trigger}
      </span>
      <span role="cell" className={styles.clip} title={scope.title}>
        {scope.text}
      </span>
      <span role="cell" className={styles.mono}>
        {hook.order}
      </span>
      <span role="cell" className={styles.clip} title={filter || undefined}>
        {filter || "—"}
      </span>
      <span role="cell" className={styles.mono}>
        {`${hook.timeout_ms} ms`}
      </span>
      <span role="cell" className={styles.state}>
        <span className={`${styles.dot} ${hook.enabled ? styles.healthy : styles.idle}`} aria-hidden="true" />
        <span className={styles.stateText}>{hook.enabled ? "enabled" : "disabled"}</span>
      </span>
    </div>
  );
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

function Runs({ runs }: { runs: HookRunDto[] }) {
  return (
    <section className={styles.section} aria-labelledby="hooks-runs">
      <div className={styles.sectionHead}>
        <h2 id="hooks-runs" className={styles.sectionTitle}>
          Recent runs
        </h2>
        <span className={styles.sectionCount}>{`${runs.length} ${runs.length === 1 ? "run" : "runs"}`}</span>
      </div>
      {runs.length === 0 ? (
        <p className={styles.empty}>No hook has run since Cortex started.</p>
      ) : (
        <div role="table" aria-label="Recent runs" className={styles.table}>
          <div role="row" className={`${styles.row} ${styles.runCols} ${styles.head}`}>
            {["Time", "Hook", "Trigger", "Result", "Duration", "Detail"].map((name) => (
              <span key={name} role="columnheader">
                {name}
              </span>
            ))}
          </div>
          {runs.map((run, position) => {
            const detail = runDetail(run);
            const failed = run.outcome === "failed";
            return (
              <Fragment key={`${run.at}:${position}`}>
                <div role="row" className={`${styles.row} ${styles.runCols} ${styles.data}`}>
                  <span role="cell" className={styles.mono} title={run.at}>
                    {formatTime(run.at)}
                  </span>
                  <span role="cell" className={`${styles.clip} ${styles.name}`}>
                    {run.hook ?? "—"}
                  </span>
                  <span role="cell" className={`${styles.clip} ${styles.mono}`}>
                    {run.trigger}
                  </span>
                  <span role="cell" className={styles.state}>
                    <span className={`${styles.dot} ${failed ? styles.attention : styles.healthy}`} aria-hidden="true" />
                    <span className={styles.stateText}>{failed ? plainHookOutcome(run.code) : "executed"}</span>
                  </span>
                  <span role="cell" className={styles.mono}>
                    {`${run.duration_ms} ms`}
                  </span>
                  <span role="cell" className={styles.clip} title={detail || undefined}>
                    {detail || "—"}
                  </span>
                </div>
                {/* The run says in words what failed; the code is for a report, behind Show details. */}
                {failed && run.code ? (
                  <div role="row" className={styles.detailRow}>
                    <div role="cell">
                      <Details>
                        <Fact label="Code">{run.code}</Fact>
                      </Details>
                    </div>
                  </div>
                ) : null}
              </Fragment>
            );
          })}
        </div>
      )}
    </section>
  );
}

/**
 * The Hooks screen body: the hooks the Core read from hooks.json at boot (in the order they run), the entries that
 * are not valid, and the latest runs. Read only: hooks.json is edited by hand and read when Cortex starts.
 */
export function HooksView({ dataDir }: { dataDir: string | null }) {
  const { hooks, error } = useHooks();
  const { state } = useAgents();

  let empty: string | null = null;
  if (hooks === null) empty = error ? null : "Loading hooks…";
  else if (hooks.hooks.length === 0) {
    empty =
      hooks.invalid.length === 0
        ? `No hooks. Add them to ${policyFile(dataDir, "hooks.json")}; Cortex reads it when it starts.`
        : "No valid hooks. The entries listed below are not valid.";
  }

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}

      <section className={styles.section} aria-label="Hooks found">
        <div role="table" aria-label="Hooks" className={styles.table}>
          <div role="row" className={`${styles.row} ${styles.hookCols} ${styles.head}`}>
            {["Name", "Trigger", "Scope", "Order", "Filter", "Timeout", "State"].map((name) => (
              <span key={name} role="columnheader">
                {name}
              </span>
            ))}
          </div>
          {(hooks?.hooks ?? []).map((hook) => (
            <HookRow key={hook.name} hook={hook} projects={state.projects} agents={state.agents} />
          ))}
        </div>
        {empty ? (
          <p className={styles.empty} data-loading={hooks === null || undefined}>
            {empty}
          </p>
        ) : null}
      </section>

      {hooks ? <InvalidEntries invalid={hooks.invalid} file="hooks.json" label="Hooks that are not valid" /> : null}
      {hooks ? <Runs runs={hooks.runs} /> : null}
    </div>
  );
}
