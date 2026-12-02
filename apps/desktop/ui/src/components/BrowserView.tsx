import { useCallback, useEffect, useState } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { BrowserViewDto, ErrorDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { Button } from "./Button";
import styles from "./PonytailView.module.css";

/** How often the page reads the sessions again; a session's address and calls change with every action. */
export const BROWSER_POLL_MS = 3000;

function megabytes(bytes: number): string {
  return `${(bytes / 1_048_576).toFixed(1)} MB`;
}

function clock(millis: number): string {
  return new Date(millis).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/**
 * The Obscura browser (WIT-59, ADR 0058): whether Cortex has installed it, and the sessions agents opened with
 * `browser_open`. Each session is a process of its own, ended when idle, when Cortex stops, or here.
 */
export function BrowserView({ client }: { client: CortexClient }) {
  const { state } = useAgents();
  const [view, setView] = useState<BrowserViewDto | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [actionError, setActionError] = useState<ErrorDto | null>(null);

  const refresh = useCallback(async () => {
    try {
      setView(await client.browserView());
      setError(null);
    } catch (caught) {
      setError(toErrorDto(caught));
    }
  }, [client]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), BROWSER_POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const act = async (action: () => Promise<void>) => {
    setActionError(null);
    try {
      await action();
    } catch (caught) {
      setActionError(toErrorDto(caught));
    }
    await refresh();
  };

  if (!view) {
    return (
      <div className={styles.area}>
        {error ? <p className={styles.error}>The browser's state could not be read: {error.message}</p> : <p className={styles.note}>Reading…</p>}
      </div>
    );
  }

  const { install, task } = view;
  const downloading = task?.state === "downloading" && view.installing;
  const agentName = (agentId: string) =>
    state.agents.find((agent) => agent.agent_id === agentId)?.display_name ?? agentId;

  return (
    <div className={styles.area}>
      <section className={styles.summary} aria-label="Obscura">
        <span className={styles.state} data-state={install.installed ? "working" : undefined}>
          {install.installed ? `Obscura ${install.version} installed` : `Obscura ${install.version} is not installed`}
        </span>
        <span className={styles.meta}>
          SHA-256 <code className={styles.mono}>{install.sha256.slice(0, 16)}…</code> · {install.dir}
        </span>
        {!install.installed ? (
          <Button
            variant="primary"
            size="sm"
            disabled={view.installing}
            title={view.installing ? "An install is running" : undefined}
            onClick={() => void act(() => client.installBrowser())}
          >
            Install Obscura
          </Button>
        ) : null}
      </section>
      {!install.installed && !task ? (
        <p className={styles.note}>
          Downloads obscura-x86_64-windows.zip from GitHub, keeps it only if its SHA-256 matches, and installs it in
          Cortex's folder. Without it the browser tools say so; Cortex never falls back to another browser.
        </p>
      ) : null}
      {downloading ? (
        <p className={styles.note} role="status">
          Downloading {megabytes(task.done_bytes)}
          {task.total_bytes > 0 ? ` of ${megabytes(task.total_bytes)}` : ""}…
        </p>
      ) : null}
      {task?.state === "failed" ? <p className={styles.error}>Install failed: {task.message}</p> : null}
      {task?.state === "cancelled" ? <p className={styles.note}>The install was cancelled.</p> : null}
      {error ? <p className={styles.error}>The last read failed: {error.message}</p> : null}
      {actionError ? (
        <p className={styles.error} role="alert">
          {actionError.message}
        </p>
      ) : null}

      <h2 className={styles.section}>Sessions</h2>
      <p className={styles.note}>
        At most {view.max_sessions} open; an idle one closes after {view.idle_minutes} minutes. Private networks
        (localhost, the LAN) are blocked.
      </p>
      {view.sessions.length === 0 ? (
        <p className={styles.note}>No session is open. The orchestrator opens one with browser_open.</p>
      ) : (
        <table className={styles.table} aria-label="Browser sessions">
          <thead>
            <tr>
              <th scope="col">Agent</th>
              <th scope="col">Address</th>
              <th scope="col">Calls</th>
              <th scope="col">Started</th>
              <th scope="col">Last used</th>
              <th scope="col">PID</th>
              <th scope="col">
                <span className={styles.hidden}>Action</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {view.sessions.map((session) => (
              <tr key={session.session_id}>
                <th scope="row" title={session.session_id}>
                  {agentName(session.agent_id)}
                </th>
                <td className={styles.mono} title={session.url ?? undefined}>
                  {session.url ?? "—"}
                </td>
                <td>{session.calls}</td>
                <td className={styles.mono}>{clock(session.started_at)}</td>
                <td className={styles.mono}>{clock(session.last_used_at)}</td>
                <td className={styles.mono}>{session.pid || "—"}</td>
                <td className={styles.action}>
                  <Button
                    size="sm"
                    aria-label={`Close the session of ${agentName(session.agent_id)}`}
                    onClick={() => void act(() => client.closeBrowserSession(session.session_id))}
                  >
                    Close
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
