import { useEffect, useId, useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { CoreStatusDto, ErrorDto, PreferencesDto, PreferencesUpdate } from "../api/types";
import { useSettings } from "../state/SettingsProvider";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./SettingsView.module.css";

const ROUTER_STATES: Record<string, string> = {
  not_configured: "not configured",
  starting: "starting",
  ready: "ready",
  unavailable: "unavailable",
};

function update(preferences: PreferencesDto, patch: Partial<PreferencesUpdate>): PreferencesUpdate {
  return {
    notify_task_completed: preferences.notify_task_completed,
    notify_task_failed: preferences.notify_task_failed,
    notify_approval_required: preferences.notify_approval_required,
    default_workspace: preferences.default_workspace,
    launch_at_sign_in: preferences.launch_at_sign_in,
    ...patch,
  };
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section className={styles.section} aria-labelledby={id}>
      <h2 id={id} className={styles.title}>
        {title}
      </h2>
      {children}
    </section>
  );
}

/**
 * The Settings screen (S13.1, ADR 0030). The Core's settings (Automatic Decisions, the Default Model) and the user's
 * preferences (notices, startup, default workspace) apply as soon as they are saved. What Cortex does not have yet is
 * said plainly: no accounts, one theme.
 */
export function SettingsView({ core }: { core: CoreStatusDto }) {
  const { settings, preferences, error, saveSettings, savePreferences, openLogsFolder } = useSettings();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [workspace, setWorkspace] = useState("");
  const [busy, setBusy] = useState(false);
  const workspaceId = useId();
  const modelId = useId();

  useEffect(() => {
    setWorkspace(preferences?.default_workspace ?? "");
  }, [preferences?.default_workspace]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setFailure(null);
    try {
      await action();
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setBusy(false);
    }
  };

  const saveWorkspace = (value: string | null) => {
    if (!preferences) return;
    void run(() => savePreferences(update(preferences, { default_workspace: value })));
  };

  return (
    <div className={styles.area}>
      {failure ? (
        <div className={styles.notice}>
          <ErrorNotice error={failure} onDismiss={() => setFailure(null)} />
        </div>
      ) : null}
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}

      <Section title="My Account">
        <p className={styles.text}>Not connected.</p>
        <p className={styles.hint}>Cortex has no accounts yet: nothing here signs you in or syncs anything.</p>
      </Section>

      <Section title="Automatic Decisions">
        {settings ? (
          <>
            <label className={styles.row}>
              <input
                type="checkbox"
                checked={settings.automatic_decisions}
                disabled={busy}
                onChange={(event) =>
                  void run(() => saveSettings(event.target.checked, settings.default_model))
                }
              />
              <span>Let Cortex decide routine things by itself</span>
            </label>
            <ul className={styles.points}>
              <li>
                The local model router picks the model of each Task. When it cannot (not configured, unavailable,
                too slow or an answer that is not a model), the Task runs on the Default Model and says why.
              </li>
              <li>
                Low-risk permission requests are allowed without asking: reading and editing files inside the
                project. Shell commands, web, MCP tools and anything outside the project always wait for you.
              </li>
              <li>High-risk actions always need your approval. No model&apos;s answer approves anything.</li>
              <li>Turning this on or off does not decide requests that already wait.</li>
            </ul>
            <dl className={styles.facts}>
              <dt>Router</dt>
              <dd>
                <span className={styles.value}>{settings.router.name ?? "none"}</span>
                {" · "}
                <span>{ROUTER_STATES[settings.router.state] ?? settings.router.state}</span>
                {settings.router.detail ? <p className={styles.hint}>{settings.router.detail}</p> : null}
              </dd>
            </dl>
            {settings.problem ? (
              <p className={styles.warning} role="status">
                The saved settings could not be read, so the defaults apply: {settings.problem}
              </p>
            ) : null}
          </>
        ) : (
          <p className={styles.hint}>Loading…</p>
        )}
      </Section>

      <Section title="Default Model">
        {settings ? (
          settings.models.length > 0 ? (
            <>
              <label className={styles.field} htmlFor={modelId}>
                <span className={styles.label}>Model</span>
                <select
                  id={modelId}
                  className={styles.input}
                  value={settings.default_model}
                  disabled={busy}
                  onChange={(event) =>
                    void run(() => saveSettings(settings.automatic_decisions, event.target.value))
                  }
                >
                  {settings.models.map((model) => (
                    <option key={model} value={model}>
                      {model}
                    </option>
                  ))}
                </select>
              </label>
              <p className={styles.hint}>
                What Tasks run on when Automatic Decisions is off, and when the router cannot decide. It is not the
                per-Task choice: a Task that names a model always runs on it, and each attempt shows the model it ran
                on and who chose it.
              </p>
            </>
          ) : (
            <p className={styles.hint}>No registered runtime can switch models, so there is nothing to choose.</p>
          )
        ) : (
          <p className={styles.hint}>Loading…</p>
        )}
      </Section>

      <Section title="Appearance">
        <p className={styles.text}>Dark</p>
        <p className={styles.hint}>Cortex has one theme. There is no light theme to switch to.</p>
      </Section>

      <Section title="Notifications">
        {preferences ? (
          <>
            {(
              [
                ["notify_task_completed", "Task completed"],
                ["notify_task_failed", "Task failed"],
                ["notify_approval_required", "Approval required"],
              ] as const
            ).map(([key, label]) => (
              <label key={key} className={styles.row}>
                <input
                  type="checkbox"
                  checked={preferences[key]}
                  disabled={busy}
                  onChange={(event) =>
                    void run(() => savePreferences(update(preferences, { [key]: event.target.checked })))
                  }
                />
                <span>{label}</span>
              </label>
            ))}
            <p className={styles.hint}>Notices show inside the Cortex window only, never as Windows notifications.</p>
          </>
        ) : (
          <p className={styles.hint}>Loading…</p>
        )}
      </Section>

      <Section title="Startup">
        {preferences ? (
          <label className={styles.row}>
            <input
              type="checkbox"
              checked={preferences.launch_at_sign_in}
              disabled={busy}
              onChange={(event) =>
                void run(() => savePreferences(update(preferences, { launch_at_sign_in: event.target.checked })))
              }
            />
            <span>Launch Cortex when I sign in to Windows</span>
          </label>
        ) : (
          <p className={styles.hint}>Loading…</p>
        )}
      </Section>

      <Section title="Default workspace folder">
        {preferences ? (
          <>
            <label className={styles.field} htmlFor={workspaceId}>
              <span className={styles.label}>Folder</span>
              <input
                id={workspaceId}
                className={`${styles.input} ${styles.mono}`}
                value={workspace}
                placeholder="The default data directory"
                onChange={(event) => setWorkspace(event.target.value)}
              />
            </label>
            <div className={styles.actions}>
              <Button
                size="sm"
                variant="primary"
                disabled={busy || workspace.trim() === (preferences.default_workspace ?? "")}
                onClick={() => saveWorkspace(workspace.trim() === "" ? null : workspace.trim())}
              >
                Save
              </Button>
              {preferences.default_workspace ? (
                <Button size="sm" disabled={busy} onClick={() => saveWorkspace(null)}>
                  Use the default
                </Button>
              ) : null}
            </div>
            <p className={styles.hint}>
              Opened the next time Cortex starts. Saving never switches the workspace that runs now; use the
              workspace switch in the sidebar for that.
            </p>
            {preferences.remembered ? null : (
              <p className={styles.warning} role="status">
                CORTEX_DATA_DIR pins the workspace, so these preferences last only until Cortex closes.
              </p>
            )}
          </>
        ) : (
          <p className={styles.hint}>Loading…</p>
        )}
      </Section>

      <Section title="Diagnostics">
        <dl className={styles.facts}>
          <dt>Version</dt>
          <dd className={styles.value}>v{core.version}</dd>
          <dt>Workspace</dt>
          <dd className={styles.value}>{core.data_dir ?? "—"}</dd>
          <dt>Logs</dt>
          <dd className={styles.value}>{preferences?.logs_dir ?? "—"}</dd>
        </dl>
        <div className={styles.actions}>
          <Button size="sm" disabled={busy} onClick={() => void run(openLogsFolder)}>
            Open logs folder
          </Button>
        </div>
      </Section>
    </div>
  );
}
