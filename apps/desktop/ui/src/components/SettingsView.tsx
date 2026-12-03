import { useEffect, useId, useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { CoreStatusDto, ErrorDto } from "../api/types";
import { CARD_HEIGHT, CARD_WIDTH, DEFAULT_CARD_SIZE, cardSizeOf, readCardSize, type CardSize } from "../cardSize";
import { progress } from "../onboarding/model";
import { useOnboarding } from "../state/OnboardingProvider";
import { THEMES, storedTheme } from "../theme";
import { preferencesUpdate, useSettings } from "../state/SettingsProvider";
import { MY_ACCOUNT_ID } from "./AccountMenu";
import { AccountSection } from "./AccountSection";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./SettingsView.module.css";
import { ThemeDialog } from "./ThemeDialog";

const ROUTER_STATES: Record<string, string> = {
  not_configured: "not configured",
  starting: "starting",
  ready: "ready",
  unavailable: "unavailable",
};

/** How long "Saved." stays after a save. */
const SAVED_NOTE_MS = 2500;

function sameSize(a: CardSize, b: CardSize): boolean {
  return a.width === b.width && a.height === b.height;
}

function Section({
  title,
  anchor,
  shown = true,
  children,
}: {
  title: string;
  anchor?: string;
  /** Whether the section belongs to the page on screen (ADR 0044): each page shows only its own sections. */
  shown?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  if (!shown) return null;
  return (
    // An anchored section can take the focus, for the links that open Settings at it.
    <section id={anchor} tabIndex={anchor ? -1 : undefined} className={styles.section} aria-labelledby={id}>
      <h2 id={id} className={styles.title}>
        {title}
      </h2>
      {children}
    </section>
  );
}

/** Which page of the settings is on screen (ADR 0044): Control › Permissions, or Settings › General, Models, Account. */
export type SettingsPage = "general" | "permissions" | "models" | "account";

/**
 * The pages of the settings (S13.1, ADR 0030, ADR 0044). The Core's settings (Automatic Decisions, the Default Model)
 * and the user's preferences (notices, startup, default workspace) apply as soon as they are saved. My Account signs in
 * to the optional Cortex account (Session 02). Permissions and Models both save through `saveSettings`, each passing
 * the current value of the other half.
 */
export function SettingsView({
  core,
  page,
  onOpenGuide,
  onOpenPermissions,
}: {
  core: CoreStatusDto;
  page: SettingsPage;
  onOpenGuide?: () => void;
  /** Opens Control › Permissions, where the switch of the router is. */
  onOpenPermissions?: () => void;
}) {
  const { settings, preferences, error, saveSettings, savePreferences, openLogsFolder, yolo, setYolo } = useSettings();
  const guide = useOnboarding();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [workspace, setWorkspace] = useState("");
  const [busy, setBusy] = useState(false);
  const [pickingTheme, setPickingTheme] = useState(false);
  const [confirmingYolo, setConfirmingYolo] = useState(false);
  const workspaceId = useId();
  const modelId = useId();
  const cardWidthId = useId();
  const cardHeightId = useId();
  const [cardWidth, setCardWidth] = useState("");
  const [cardHeight, setCardHeight] = useState("");
  /** A save just went through (QUAL-005); cleared after a moment. */
  const [saved, setSaved] = useState(false);
  const savedCard = cardSizeOf(preferences);
  const typedCard = readCardSize(cardWidth, cardHeight);

  useEffect(() => {
    if (!saved) return;
    const timer = setTimeout(() => setSaved(false), SAVED_NOTE_MS);
    return () => clearTimeout(timer);
  }, [saved]);

  useEffect(() => {
    setWorkspace(preferences?.default_workspace ?? "");
  }, [preferences?.default_workspace]);

  useEffect(() => {
    setCardWidth(String(savedCard.width));
    setCardHeight(String(savedCard.height));
  }, [savedCard.width, savedCard.height]);

  /** Runs a change; `announce` says "Saved" once it went through (not for opening a folder). */
  const run = async (action: () => Promise<void>, announce = true) => {
    setBusy(true);
    setFailure(null);
    setSaved(false);
    try {
      await action();
      if (announce) setSaved(true);
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setBusy(false);
    }
  };

  const saveWorkspace = (value: string | null) => {
    if (!preferences) return;
    void run(() => savePreferences(preferencesUpdate(preferences, { default_workspace: value })));
  };

  const saveCardSize = (size: CardSize) => {
    if (!preferences) return;
    void run(() =>
      savePreferences(preferencesUpdate(preferences, { card_width: size.width, card_height: size.height })),
    );
  };

  // Both pages that read the Core's settings say when they could not be read.
  const problem = settings?.problem ? (
    <>
      <p className={styles.warning} role="status">
        The saved settings could not be read, so Cortex is using the defaults.
      </p>
      <Details>
        <Fact label="Problem">{settings.problem}</Fact>
      </Details>
    </>
  ) : null;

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
      <p className={styles.saved} role="status">
        {saved ? "Saved." : ""}
      </p>

      {page === "account" ? (
        <Section title="My Account" anchor={MY_ACCOUNT_ID}>
          <AccountSection />
        </Section>
      ) : null}

      {page === "general" && onOpenGuide ? (
        <Section title="Getting started">
          <p className={styles.text}>
            {guide.onboarding
              ? guide.onboarding.started
                ? progress(guide.onboarding).text
                : "Not started."
              : guide.loaded
                ? "Its progress could not be read."
                : "Loading…"}
          </p>
          <p className={styles.hint}>
            A short interview, the first steps and the notices. Skip any part now and come back to it here.
          </p>
          <div className={styles.actions}>
            <Button onClick={onOpenGuide}>
              {guide.onboarding?.finished ? "Open the guide" : guide.onboarding?.started ? "Resume the guide" : "Start the guide"}
            </Button>
          </div>
        </Section>
      ) : null}

      <Section title="Automatic Decisions" shown={page === "permissions"}>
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
            <p className={styles.hint}>The router and the Default Model are in Settings › Models.</p>
            {problem}
          </>
        ) : (
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="YOLO mode" shown={page === "permissions"}>
        <label className={styles.row}>
          <input
            type="checkbox"
            checked={yolo}
            disabled={busy}
            onChange={(event) => {
              // Turning it on asks first; turning it off is always safe.
              if (event.target.checked) setConfirmingYolo(true);
              else void run(() => setYolo(false));
            }}
          />
          <span>Allow every command without asking</span>
        </label>
        <p className={`${styles.warning} ${styles.danger}`} role="note">
          Dangerous. While it is on, agents run shell commands, change or delete files, reach the web and use any MCP
          tool with no question and no way to stop them first.
        </p>
        <ul className={styles.points}>
          <li>It also allows what already waits in Approvals, and decides high-risk requests like any other.</li>
          <li>It turns itself off when Cortex restarts.</li>
          <li>
            An agent in terminal mode asks in its own terminal: it skips those questions from its next start. An
            orchestrator keeps its restrictions.
          </li>
        </ul>
        {confirmingYolo ? (
          <ConfirmDialog
            title="Turn on YOLO mode?"
            confirmLabel="Turn on YOLO"
            busyLabel="Turning on…"
            destructive
            onConfirm={() => run(() => setYolo(true))}
            onClose={() => setConfirmingYolo(false)}
          >
            <p>
              Every permission request of every agent will be allowed at once: shell commands, edits and deletions
              inside and outside the project, web access and MCP tools. A wrong instruction can destroy files or leak
              data, and nothing will ask you first.
            </p>
            <p>It stays on until you turn it off or restart Cortex.</p>
          </ConfirmDialog>
        ) : null}
      </Section>

      <Section title="Model router" shown={page === "models"}>
        {settings ? (
          <>
            <dl className={styles.facts}>
              <dt>Router</dt>
              <dd>
                <span className={styles.value}>{settings.router.name ?? "none"}</span>
                {" · "}
                <span>{ROUTER_STATES[settings.router.state] ?? settings.router.state}</span>
                {settings.router.detail ? (
                  <Details>
                    <Fact label="Router">{settings.router.detail}</Fact>
                  </Details>
                ) : null}
              </dd>
            </dl>
            <p className={styles.hint}>
              The router picks the model of each Task only while Automatic Decisions is on. It is{" "}
              {settings.automatic_decisions ? "on" : "off"} now; the switch is in Control › Permissions.
            </p>
            {onOpenPermissions ? (
              <div className={styles.actions}>
                <Button size="sm" onClick={onOpenPermissions}>
                  Open Permissions
                </Button>
              </div>
            ) : null}
            {problem}
          </>
        ) : (
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="Default Model" shown={page === "models"}>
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
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="Appearance" shown={page === "general"}>
        <p className={styles.text}>{THEMES.find((theme) => theme.id === storedTheme())?.name}</p>
        <p className={styles.hint}>Applies to the whole window at once and is kept for the next runs.</p>
        <div className={styles.actions}>
          <Button onClick={() => setPickingTheme(true)}>Change theme</Button>
        </div>
        {pickingTheme ? <ThemeDialog onClose={() => setPickingTheme(false)} /> : null}
      </Section>

      <Section title="Agent card size" shown={page === "general"}>
        {preferences ? (
          <>
            <div className={styles.pair}>
              <label className={styles.field} htmlFor={cardWidthId}>
                <span className={styles.label}>Width</span>
                <input
                  id={cardWidthId}
                  type="number"
                  className={`${styles.input} ${styles.mono}`}
                  min={CARD_WIDTH.min}
                  max={CARD_WIDTH.max}
                  value={cardWidth}
                  onChange={(event) => setCardWidth(event.target.value)}
                />
              </label>
              <label className={styles.field} htmlFor={cardHeightId}>
                <span className={styles.label}>Height</span>
                <input
                  id={cardHeightId}
                  type="number"
                  className={`${styles.input} ${styles.mono}`}
                  min={CARD_HEIGHT.min}
                  max={CARD_HEIGHT.max}
                  value={cardHeight}
                  onChange={(event) => setCardHeight(event.target.value)}
                />
              </label>
            </div>
            <div className={styles.actions}>
              <Button
                size="sm"
                variant="primary"
                disabled={busy || typedCard === null || sameSize(typedCard, savedCard)}
                onClick={() => typedCard && saveCardSize(typedCard)}
              >
                Save
              </Button>
              {sameSize(savedCard, DEFAULT_CARD_SIZE) ? null : (
                <Button size="sm" disabled={busy} onClick={() => saveCardSize(DEFAULT_CARD_SIZE)}>
                  Use the default
                </Button>
              )}
            </div>
            {typedCard === null ? (
              <p className={styles.warning} role="alert">
                Use a width from {CARD_WIDTH.min} to {CARD_WIDTH.max} and a height from {CARD_HEIGHT.min} to{" "}
                {CARD_HEIGHT.max} pixels to save.
              </p>
            ) : null}
            <p className={styles.hint}>
              Every Agent card has this size, and dragging the corner of a card changes it too. Widths from{" "}
              {CARD_WIDTH.min} to {CARD_WIDTH.max} pixels, heights from {CARD_HEIGHT.min} to {CARD_HEIGHT.max}.
            </p>
          </>
        ) : (
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="Notifications" shown={page === "general"}>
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
                    void run(() => savePreferences(preferencesUpdate(preferences, { [key]: event.target.checked })))
                  }
                />
                <span>{label}</span>
              </label>
            ))}
            <p className={styles.hint}>Notices show inside the Cortex window only, never as Windows notifications.</p>
          </>
        ) : (
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="Startup" shown={page === "general"}>
        {preferences ? (
          <label className={styles.row}>
            <input
              type="checkbox"
              checked={preferences.launch_at_sign_in}
              disabled={busy}
              onChange={(event) =>
                void run(() =>
                  savePreferences(preferencesUpdate(preferences, { launch_at_sign_in: event.target.checked })),
                )
              }
            />
            <span>Launch Cortex when I sign in to Windows</span>
          </label>
        ) : (
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="Default workspace folder" shown={page === "general"}>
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
            {preferences.default_workspace_missing ? (
              <p className={styles.warning} role="status">
                This folder does not exist yet: Cortex creates it the next time it starts.
              </p>
            ) : null}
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
          <p className={styles.hint} data-loading>Loading…</p>
        )}
      </Section>

      <Section title="Diagnostics" shown={page === "general"}>
        <dl className={styles.facts}>
          <dt>Version</dt>
          <dd className={styles.value}>v{core.version}</dd>
          <dt>Workspace</dt>
          <dd className={styles.value}>{core.data_dir ?? "—"}</dd>
          <dt>Logs</dt>
          <dd className={styles.value}>{preferences?.logs_dir ?? "—"}</dd>
        </dl>
        <div className={styles.actions}>
          <Button size="sm" disabled={busy} onClick={() => void run(openLogsFolder, false)}>
            Open logs folder
          </Button>
        </div>
      </Section>
    </div>
  );
}
