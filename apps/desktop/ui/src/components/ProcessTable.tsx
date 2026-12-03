import { useEffect } from "react";

import type { AgentDto, ProcessDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useProcesses } from "../state/ProcessesProvider";
import { shortId } from "./AgentCard";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./ProcessTable.module.css";

const COLUMNS = ["PID", "PPID", "Command", "Owner", "Kind", "Started", "Memory"];

/** Local time of day of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatStarted(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleTimeString("sv-SE");
}

/** The main process's working set; a dash when the system did not say. */
function formatMemory(bytes: number | null): string {
  return bytes === null ? "—" : `${Math.round(bytes / (1024 * 1024))} MB`;
}

function ownerLabel(process: ProcessDto, agents: AgentDto[]): string {
  const agentId = process.owner.agent_id;
  const agent = agents.find((candidate) => candidate.agent_id === agentId);
  return agent ? `${agent.display_name} (${shortId(agentId)})` : shortId(agentId);
}

/** The Processes screen body: the runtime processes the Core has alive, filtered by `query`. */
export function ProcessTable({ query }: { query: string }) {
  const { processes, error, refresh } = useProcesses();
  const { state } = useAgents();

  // Opening the screen shows what the Core has now, not what it had at the last event.
  useEffect(() => {
    void refresh();
  }, [refresh]);

  const needle = query.trim().toLowerCase();
  const rows = (processes ?? [])
    .map((process) => ({ process, owner: ownerLabel(process, state.agents) }))
    .filter(
      ({ process, owner }) =>
        needle === "" ||
        String(process.pid).includes(needle) ||
        process.command.toLowerCase().includes(needle) ||
        owner.toLowerCase().includes(needle),
    );

  let empty: string | null = null;
  if (processes === null) empty = error ? null : "Loading processes…";
  else if (processes.length === 0) empty = "No processes running.";
  else if (rows.length === 0) empty = "No processes match the filter.";

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
      <div role="table" aria-label="Processes" className={styles.table}>
        <div role="row" className={`${styles.row} ${styles.head}`}>
          {COLUMNS.map((name) => (
            <span key={name} role="columnheader">
              {name}
            </span>
          ))}
        </div>
        {rows.map(({ process, owner }) => (
          <div key={process.process_id} role="row" className={`${styles.row} ${styles.data}`}>
            <span role="cell" className={styles.pid}>
              {process.pid}
            </span>
            <span role="cell" className={styles.ppid}>
              {process.parent_pid}
            </span>
            <span role="cell" className={styles.command} title={process.command}>
              {process.command}
            </span>
            <span role="cell" className={styles.owner} title={process.owner.agent_id}>
              {owner}
            </span>
            <span role="cell">{process.kind}</span>
            <span role="cell" title={process.started_at}>
              {formatStarted(process.started_at)}
            </span>
            <span role="cell">{formatMemory(process.memory_bytes)}</span>
          </div>
        ))}
      </div>
      {empty ? (
          <p className={styles.empty} data-loading={processes === null || undefined}>
            {empty}
          </p>
        ) : null}
      {/* A READY Codex agent with no row here is not lost: its runtime has no process between turns (QUAL-011). */}
      {processes !== null ? <p className={styles.empty}>{PER_TURN_NOTE}</p> : null}
    </div>
  );
}

export const PER_TURN_NOTE =
  "Codex starts a process for each turn only, so a ready Codex agent has none listed between turns.";
