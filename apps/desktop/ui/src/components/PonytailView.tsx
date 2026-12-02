import { useCallback, useEffect, useState } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, LedgerTotalsDto, PonytailRuntimeDto, PonytailViewDto } from "../api/types";
import { formatCost, formatTokens } from "../usageFormat";
import { Button } from "./Button";
import styles from "./PonytailView.module.css";

/** How often the page reads Ponytail's files again: the ledger changes after every turn of a task. */
export const PONYTAIL_POLL_MS = 5000;
const SHOWN_PROJECTS = 8;

const STATE_LABELS: Record<PonytailViewDto["state"], string> = {
  working: "Installed and working",
  incomplete: "Incomplete",
  not_installed: "Not installed",
  integration_error: "Integration error",
};

/**
 * Ponytail (WIT-59, ADR 0058): per runtime, whether its ruleset reaches the agents, and the band ledger's cost, turns,
 * agent time and tokens. Everything comes from the files the runtimes and Ponytail write; nothing is estimated.
 */
export function PonytailView({ client }: { client: CortexClient }) {
  const [view, setView] = useState<PonytailViewDto | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [actionError, setActionError] = useState<ErrorDto | null>(null);

  const refresh = useCallback(async () => {
    try {
      setView(await client.ponytailStatus());
      setError(null);
    } catch (caught) {
      setError(toErrorDto(caught));
    }
  }, [client]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), PONYTAIL_POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const install = async (runtimeId: string) => {
    setActionError(null);
    try {
      await client.installPonytail([runtimeId]);
    } catch (caught) {
      setActionError(toErrorDto(caught));
    }
    await refresh();
  };

  if (!view) {
    return (
      <div className={styles.area}>
        {error ? <p className={styles.error}>Ponytail's state could not be read: {error.message}</p> : <p className={styles.note}>Reading…</p>}
      </div>
    );
  }

  const present = view.runtimes.filter((runtime) => runtime.present);
  const working = present.filter(isWorking).length;

  return (
    <div className={styles.area}>
      <section className={styles.summary} aria-label="Ponytail state">
        <span className={styles.state} data-state={view.state}>
          {STATE_LABELS[view.state]}
        </span>
        <span className={styles.meta}>
          {working} of {present.length} {present.length === 1 ? "runtime" : "runtimes"} on this machine · Cortex installs{" "}
          {view.version} · Level {view.active_mode ?? "none active"} (new sessions: {view.default_mode})
        </span>
      </section>
      {error ? <p className={styles.error}>The last read failed: {error.message}</p> : null}
      {actionError ? (
        <p className={styles.error} role="alert">
          {actionError.message}
        </p>
      ) : null}

      <table className={styles.table} aria-label="Ponytail per runtime">
        <thead>
          <tr>
            <th scope="col">Runtime</th>
            <th scope="col">Ponytail</th>
            <th scope="col">Version</th>
            <th scope="col">Hooks</th>
            <th scope="col">
              <span className={styles.hidden}>Action</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {view.runtimes.map((runtime) => (
            <RuntimeRow
              key={runtime.runtime_id}
              runtime={runtime}
              latest={view.version}
              busy={view.installing}
              onInstall={() => void install(runtime.runtime_id)}
            />
          ))}
        </tbody>
      </table>

      <Ledger ledger={view.ledger} />
    </div>
  );
}

function isWorking(runtime: PonytailRuntimeDto): boolean {
  return (
    runtime.installed &&
    runtime.enabled &&
    runtime.problem === null &&
    (runtime.hooks === "none" || runtime.hooks === "active")
  );
}

function statusOf(runtime: PonytailRuntimeDto): string {
  if (runtime.problem) return `Cannot read: ${runtime.problem}`;
  if (!runtime.present) return runtime.installed ? "Installed · CLI not found" : "CLI not found";
  if (!runtime.installed) return "Not installed";
  if (!runtime.enabled) {
    return runtime.scopes.length > 0 ? `Not on for every project: ${runtime.scopes.join(", ")}` : "Installed · disabled";
  }
  return runtime.mechanism === "skills" ? "Installed · skills only" : "Installed";
}

function hooksOf(runtime: PonytailRuntimeDto): string {
  if (!runtime.installed) return "—";
  switch (runtime.hooks) {
    case "active":
      return "Running";
    case "untrusted":
      return "Waiting: trust them in codex /hooks";
    case "node_missing":
      return "Not running: Node.js is not on the PATH";
    case "none":
      return "No hooks";
  }
}

function RuntimeRow({
  runtime,
  latest,
  busy,
  onInstall,
}: {
  runtime: PonytailRuntimeDto;
  latest: string;
  busy: boolean;
  onInstall: () => void;
}) {
  const [copied, setCopied] = useState(false);
  // The Core offers a command only for what is missing now; it decides, not this page.
  const installable = runtime.can_install && runtime.present && runtime.problem === null;
  const manual = !runtime.can_install && runtime.present && !runtime.installed;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(runtime.manual_install);
      setCopied(true);
    } catch {
      // The command stays selectable when the clipboard is unavailable.
    }
  };
  const task = runtime.task;
  return (
    <>
      <tr data-working={isWorking(runtime) && runtime.present ? "true" : undefined}>
        <th scope="row">{runtime.display_name}</th>
        <td>{statusOf(runtime)}</td>
        <td className={styles.mono}>
          {runtime.version ?? "—"}
          {runtime.outdated ? <span className={styles.note}> · {latest} available</span> : null}
        </td>
        <td>{hooksOf(runtime)}</td>
        <td className={styles.action}>
          {installable ? (
            <Button size="sm" disabled={busy} onClick={onInstall} title={busy ? "An install is running" : undefined}>
              {!runtime.installed ? "Install" : runtime.outdated ? "Update" : "Turn on"}
            </Button>
          ) : null}
        </td>
      </tr>
      {manual || task ? (
        <tr className={styles.detail}>
          <td colSpan={5}>
            {task ? (
              <span className={task.state === "failed" ? styles.failure : styles.note}>
                {taskLabel(task.state)}
                {task.message ? `: ${task.message}` : ""}
              </span>
            ) : null}
            {manual ? (
              <span className={styles.command}>
                <span className={styles.note}>Cortex cannot install it here. Run:</span>
                <code>{runtime.manual_install}</code>
                <Button size="sm" onClick={() => void copy()}>
                  {copied ? "Copied" : "Copy"}
                </Button>
              </span>
            ) : null}
          </td>
        </tr>
      ) : null}
    </>
  );
}

function taskLabel(state: NonNullable<PonytailRuntimeDto["task"]>["state"]): string {
  switch (state) {
    case "queued":
      return "Waiting to install";
    case "installing":
      return "Installing";
    case "installed":
      return "Installed. Start a new session of this runtime to use it";
    case "failed":
      return "Install failed";
    case "cancelled":
      return "Install cancelled";
  }
}

/** `15.7 min`, `2 h 39 min`. */
export function formatMinutes(minutes: number): string {
  if (minutes < 60) return `${minutes.toFixed(1).replace(/\.0$/, "")} min`;
  const hours = Math.floor(minutes / 60);
  return `${hours} h ${Math.round(minutes - hours * 60)} min`;
}

function totalsText(totals: LedgerTotalsDto): string {
  return `${formatCost(totals.cost_usd)} · ${totals.turns} ${totals.turns === 1 ? "turn" : "turns"} · ${formatMinutes(
    totals.agent_minutes,
  )} · ${formatTokens(totals.tokens_total)} tokens`;
}

function Ledger({ ledger }: { ledger: PonytailViewDto["ledger"] }) {
  return (
    <section className={styles.ledger} aria-label="Band ledger">
      <h2 className={styles.section}>Band ledger</h2>
      {!ledger.found ? (
        <p className={styles.note}>
          No ledger yet. Claude Code with Ponytail writes one row per task after every turn to{" "}
          <code className={styles.mono}>{ledger.dir}</code>.
        </p>
      ) : ledger.totals.tasks === 0 ? (
        <p className={styles.note}>The ledger has no task yet.</p>
      ) : (
        <>
          <p className={styles.totals}>
            {ledger.totals.tasks} {ledger.totals.tasks === 1 ? "task" : "tasks"} · {totalsText(ledger.totals)} ·{" "}
            {formatTokens(ledger.totals.tokens_output)} output
          </p>
          <table className={styles.table} aria-label="Ledger per project">
            <thead>
              <tr>
                <th scope="col">Project</th>
                <th scope="col">Tasks</th>
                <th scope="col">Cost</th>
                <th scope="col">Turns</th>
                <th scope="col">Agent time</th>
                <th scope="col">Tokens</th>
                <th scope="col">Last</th>
              </tr>
            </thead>
            <tbody>
              {ledger.projects.slice(0, SHOWN_PROJECTS).map(({ project, totals }) => (
                <tr key={project}>
                  <th scope="row" className={styles.mono} title={project}>
                    {project}
                  </th>
                  <td>{totals.tasks}</td>
                  <td>{formatCost(totals.cost_usd)}</td>
                  <td>{totals.turns}</td>
                  <td>{formatMinutes(totals.agent_minutes)}</td>
                  <td>{formatTokens(totals.tokens_total)}</td>
                  <td className={styles.mono}>{totals.last_started ?? "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {ledger.projects.length > SHOWN_PROJECTS ? (
            <p className={styles.note}>{ledger.projects.length - SHOWN_PROJECTS} older projects are in the totals.</p>
          ) : null}
          <h3 className={styles.section}>Latest tasks</h3>
          <table className={styles.table} aria-label="Latest tasks">
            <thead>
              <tr>
                <th scope="col">Started</th>
                <th scope="col">Task</th>
                <th scope="col">Cost</th>
                <th scope="col">Turns</th>
                <th scope="col">Agent time</th>
                <th scope="col">Tokens</th>
                <th scope="col">Tests</th>
              </tr>
            </thead>
            <tbody>
              {ledger.recent.map((task) => (
                <tr key={task.key}>
                  <td className={styles.mono}>{task.started}</td>
                  <th scope="row" title={task.project}>
                    {task.name || "Unnamed task"}
                  </th>
                  <td>{formatCost(task.cost_usd)}</td>
                  <td>{task.turns}</td>
                  <td>{formatMinutes(task.agent_minutes)}</td>
                  <td>{formatTokens(task.tokens_total)}</td>
                  <td>{task.tests || "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
      {ledger.problems.map((problem) => (
        <p className={styles.error} key={problem}>
          {problem}
        </p>
      ))}
    </section>
  );
}
