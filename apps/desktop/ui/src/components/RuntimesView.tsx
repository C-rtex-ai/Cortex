import { useEffect, useId, useRef, useState } from "react";

import type {
  RuntimeInstallTaskDto,
  RuntimeInstallTaskState,
  RuntimeSetupItemDto,
  RuntimeSetupStatus,
} from "../api/types";
import { isPlainText } from "../plainError";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { Button } from "./Button";
import { CollaborationSection } from "./CollaborationSection";
import { ConfirmDialog } from "./ConfirmDialog";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./RuntimesView.module.css";

interface Shown {
  label: string;
  dot: string;
}

/** `installed` answers but its sign-in is unknown: it is never called ready. */
const STATUS: Record<RuntimeSetupStatus, Shown> = {
  ready: { label: "Ready", dot: styles.healthy },
  sign_in_required: { label: "Sign-in required", dot: styles.attention },
  limited: { label: "Free models only", dot: styles.attention },
  installed: { label: "Installed — sign-in not verified", dot: styles.partial },
  not_installed: { label: "Not installed", dot: styles.idle },
  unavailable: { label: "Unavailable", dot: styles.failure },
  checking: { label: "Checking…", dot: styles.transition },
};

const TASK: Record<RuntimeInstallTaskState, Shown> = {
  queued: { label: "Queued", dot: styles.transition },
  checking: { label: "Checking…", dot: styles.transition },
  installing: { label: "Installing…", dot: styles.transition },
  verifying: { label: "Verifying…", dot: styles.transition },
  installed: { label: "Installed", dot: styles.healthy },
  already_installed: { label: "Already installed — kept", dot: styles.partial },
  failed: { label: "Failed", dot: styles.failure },
  cancelled: { label: "Cancelled", dot: styles.idle },
};

const COLUMNS = ["CLI", "Status", "Version", "Executable"];

/** Clipboard API first; the hidden-textarea copy where the webview refuses it. */
async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Not allowed here: the older path below.
  }
  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    const copied = typeof document.execCommand === "function" && document.execCommand("copy");
    area.remove();
    return copied;
  } catch {
    return false;
  }
}

/** A value to copy, in mono; when no copy works, the text is selected so Ctrl+C takes it. */
export function CopyValue({ value, what }: { value: string; what: string }) {
  const [result, setResult] = useState<"copied" | "failed" | null>(null);
  const text = useRef<HTMLElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  const copy = async () => {
    const copied = await copyText(value);
    if (!copied && text.current) window.getSelection()?.selectAllChildren(text.current);
    setResult(copied ? "copied" : "failed");
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setResult(null), 2500);
  };

  return (
    <span className={styles.copy}>
      <code ref={text} className={styles.code} title={value}>
        {value}
      </code>
      <Button size="sm" aria-label={`Copy ${what}`} onClick={() => void copy()}>
        Copy
      </Button>
      <span role="status" className={styles.copyResult}>
        {result === "copied" ? "Copied" : result === "failed" ? "Selected: press Ctrl+C" : ""}
      </span>
    </span>
  );
}

function Dot({ className }: { className: string }) {
  return <span className={`${styles.dot} ${className}`} aria-hidden="true" />;
}

/**
 * Sign-in matters once the CLI is there and not signed in, signed in to no provider (OpenCode), or its state could
 * not be read; a ready CLI needs nothing.
 */
function needsSignIn(item: RuntimeSetupItemDto): boolean {
  return item.status === "sign_in_required" || item.status === "limited" || item.status === "installed";
}

/**
 * How to install it: shown while it is missing and after a failed install. A CLI that is there but unusable gets its
 * remediation instead: installing over it is never the advice.
 */
function showsInstall(item: RuntimeSetupItemDto): boolean {
  return item.can_install || item.status === "not_installed" || item.task?.state === "failed";
}

/** Said when an install failed and the installer left no sentence fit to read. */
const INSTALL_FAILED_NEXT = "The install did not finish. Try again, or run the command below yourself.";

function TaskDetail({ task, name }: { task: RuntimeInstallTaskDto; name: string }) {
  const shown = TASK[task.state];
  // The installer's own last line is for a report: it shows only behind "Show details", never by default.
  const message = isPlainText(task.message) ? task.message : null;
  const remediation = isPlainText(task.remediation) ? task.remediation : null;
  const failed = task.state === "failed";
  const technical = [
    task.message && !message ? ["Installer output", task.message] : null,
    task.remediation && !remediation ? ["Suggested", task.remediation] : null,
  ].filter((entry): entry is string[] => entry !== null);
  return (
    <>
      <dt>{task.ended_at === null ? "Progress" : "Result"}</dt>
      <dd>
        <span role="status" aria-label={`Install of ${name}`} className={styles.task}>
          <span className={styles.state}>
            <Dot className={shown.dot} />
            <span className={styles.stateText}>{shown.label}</span>
          </span>
          {message ? <span className={styles.taskMessage}>{message}</span> : null}
          {remediation ? (
            <span className={styles.taskRemediation}>{remediation}</span>
          ) : failed ? (
            <span className={styles.taskRemediation}>{INSTALL_FAILED_NEXT}</span>
          ) : null}
          {technical.length > 0 ? (
            <Details>
              {technical.map(([label, text]) => (
                <Fact key={label} label={label}>
                  {text}
                </Fact>
              ))}
            </Details>
          ) : null}
        </span>
      </dd>
    </>
  );
}

interface RowProps {
  item: RuntimeSetupItemDto;
  selected: boolean;
  disabled: boolean;
  onToggle: () => void;
}

function RuntimeRow({ item, selected, disabled, onToggle }: RowProps) {
  const nameId = useId();
  const status = STATUS[item.status];
  const name = item.display_name;
  const signIn = item.sign_in_command !== null && needsSignIn(item);
  const install = item.install !== null && showsInstall(item) ? item.install : null;

  return (
    <li className={styles.row} aria-labelledby={nameId}>
      <span className={styles.pick}>
        {item.can_install ? (
          <input
            type="checkbox"
            className={styles.checkbox}
            checked={selected}
            disabled={disabled}
            onChange={onToggle}
            aria-label={`Install ${name}`}
          />
        ) : null}
      </span>
      <div className={styles.body}>
        <div className={styles.line}>
          <span id={nameId} className={styles.name} title={item.runtime_id}>
            {name}
          </span>
          <span className={styles.state}>
            <Dot className={status.dot} />
            <span className={styles.stateText}>{status.label}</span>
            {item.checking && item.status !== "checking" ? (
              <span className={styles.rechecking}>checking again…</span>
            ) : null}
          </span>
          <span className={`${styles.mono} ${styles.clip}`} title={item.version ?? undefined}>
            <span className={styles.srOnly}>Version </span>
            {item.version ?? "—"}
          </span>
          <span className={`${styles.mono} ${styles.clip}`} title={item.executable ?? undefined}>
            <span className={styles.srOnly}>Executable </span>
            {item.executable ?? "—"}
          </span>
        </div>
        {item.message ? <p className={styles.message}>{item.message}</p> : null}
        {item.remediation ? <p className={styles.remediation}>{item.remediation}</p> : null}
        {signIn || install || item.task ? (
          <dl className={styles.details}>
            {signIn ? (
              <>
                <dt>Sign in</dt>
                <dd>
                  <CopyValue value={item.sign_in_command!} what={`sign-in command for ${name}`} />
                </dd>
              </>
            ) : null}
            {install ? (
              <>
                <dt>Installer</dt>
                <dd>{install.source}</dd>
                <dt>Manually</dt>
                <dd>
                  <CopyValue value={install.manual_command} what={`install command for ${name}`} />
                </dd>
                <dt>Docs</dt>
                <dd>
                  <CopyValue value={install.docs_url} what={`documentation address for ${name}`} />
                </dd>
              </>
            ) : null}
            {item.task ? <TaskDetail task={item.task} name={name} /> : null}
          </dl>
        ) : null}
      </div>
    </li>
  );
}

interface RuntimesViewProps {
  /** The first-run setup: a heading, and Skip for now / Continue. */
  firstRun: boolean;
  /** The first-run setup is over (recorded in the Core): the Shell goes on to the Agents. */
  onFirstRunDone: () => void;
}

/**
 * The Runtimes screen body: each agent CLI with what the check found, how to sign in or install it, and the install
 * job. The CLIs Cortex may install are selected by default.
 */
export function RuntimesView({ firstRun, onFirstRunDone }: RuntimesViewProps) {
  const {
    setup,
    error,
    installing,
    jobEnded,
    pending,
    commandError,
    dismissCommandError,
    refresh,
    install,
    cancel,
    finish,
  } = useRuntimeSetup();
  const [deselected, setDeselected] = useState<ReadonlySet<string>>(() => new Set());
  // Nothing is installed until the person has seen what will run and said yes.
  const [confirming, setConfirming] = useState(false);
  const finished = useRef(false);

  // Opening the screen shows what the Core knows now.
  useEffect(() => {
    void refresh();
  }, [refresh]);

  const items = setup?.runtimes ?? [];
  const selectedIds = items
    .filter((item) => item.can_install && !deselected.has(item.runtime_id))
    .map((item) => item.runtime_id);
  const busy = installing || pending !== null;

  const toggle = (runtimeId: string) =>
    setDeselected((held) => {
      const next = new Set(held);
      if (next.has(runtimeId)) next.delete(runtimeId);
      else next.add(runtimeId);
      return next;
    });

  const startInstall = async () => {
    const accepted = await install(selectedIds);
    // Closing the window halfway must not bring the first run back.
    if (accepted && firstRun && !finished.current) {
      finished.current = true;
      await finish();
    }
  };

  const leaveFirstRun = async () => {
    if (await finish()) onFirstRunDone();
  };

  const tasks = items.filter((item) => item.task !== null);
  const done = tasks.filter((item) => item.task?.ended_at !== null).length;
  let summary: string;
  if (installing) summary = `Installing · ${done} of ${tasks.length} done`;
  else if (selectedIds.length > 0) summary = `${selectedIds.length} selected`;
  else summary = items.some((item) => item.can_install) ? "Nothing selected" : "Nothing to install";

  let empty: string | null = null;
  if (setup === null) empty = error ? null : "Checking the agent CLIs…";
  else if (items.length === 0) empty = "No agent CLIs to set up.";

  return (
    <div className={styles.area}>
      {firstRun ? (
        <section className={styles.firstRun} aria-labelledby="runtimes-first-run">
          <div className={styles.firstRunText}>
            <h2 id="runtimes-first-run" className={styles.firstRunTitle}>
              Set up agent CLIs
            </h2>
            <p className={styles.firstRunNote}>
              Claude Code, Codex and OpenCode are optional: install the ones you want to run as agents, now or later
              from Runtimes.
            </p>
          </div>
          <div className={styles.firstRunActions}>
            {jobEnded ? (
              <Button variant="primary" disabled={pending === "finish"} onClick={() => void leaveFirstRun()}>
                Continue
              </Button>
            ) : (
              <Button disabled={pending === "finish"} onClick={() => void leaveFirstRun()}>
                Skip for now
              </Button>
            )}
          </div>
        </section>
      ) : null}

      {error || commandError ? (
        <div className={styles.notice}>
          {error ? <ErrorNotice error={error} /> : null}
          {commandError ? <ErrorNotice error={commandError} onDismiss={dismissCommandError} /> : null}
        </div>
      ) : null}

      <section className={styles.section}>
        <div className={styles.table}>
          <div className={`${styles.line} ${styles.head}`} aria-hidden="true">
            {COLUMNS.map((column) => (
              <span key={column}>{column}</span>
            ))}
          </div>
          <ul className={styles.list} aria-label="Agent CLIs">
            {items.map((item) => (
              <RuntimeRow
                key={item.runtime_id}
                item={item}
                selected={!deselected.has(item.runtime_id)}
                disabled={busy}
                onToggle={() => toggle(item.runtime_id)}
              />
            ))}
          </ul>
        </div>
        {empty ? <p className={styles.empty}>{empty}</p> : null}
      </section>

      <section className={styles.actions} aria-label="Install job">
        <div className={styles.buttons}>
          <Button
            variant={firstRun && jobEnded ? "secondary" : "primary"}
            disabled={busy || setup === null || selectedIds.length === 0}
            onClick={() => setConfirming(true)}
          >
            Install selected
          </Button>
          {installing ? (
            <Button disabled={pending === "cancel"} onClick={() => void cancel()}>
              Cancel
            </Button>
          ) : null}
          <span className={styles.summary} aria-live="polite">
            {summary}
          </span>
        </div>
        <p className={styles.note}>
          Cortex runs each tool&apos;s official installer (winget, npm, or the vendor&apos;s installer script) for your
          Windows user, without administrator rights. Installing accepts that tool&apos;s license terms. Installing a CLI
          gives no account, subscription or credits: each CLI signs in with its own login.
        </p>
      </section>

      {firstRun ? (
        <CollaborationSection
          whenNoProject={
            <p className={styles.firstRunNote}>
              The collaboration skill lets the agents of a project message each other and hand work over. It is on
              for every project: once you have one, it is set up, and you can see it here or in Settings › Skills.
            </p>
          }
        />
      ) : null}

      {confirming ? (
        <ConfirmDialog
          title={selectedIds.length === 1 ? "Install 1 agent CLI?" : `Install ${selectedIds.length} agent CLIs?`}
          confirmLabel="Install"
          busyLabel="Starting…"
          onConfirm={startInstall}
          onClose={() => setConfirming(false)}
        >
          <p>Cortex will run these official installers on this computer:</p>
          <ul aria-label="What will run">
            {items
              .filter((item) => selectedIds.includes(item.runtime_id))
              .map((item) => (
                <li key={item.runtime_id}>
                  {item.display_name}
                  {item.install ? (
                    <>
                      {" "}
                      — {item.install.source}: <code>{item.install.manual_command}</code>
                    </>
                  ) : null}
                </li>
              ))}
          </ul>
          <p>
            They run for your Windows user, without administrator rights, and accept each tool&apos;s license terms.
            A CLI already installed is kept as it is.
          </p>
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
