import { useId, type ReactNode } from "react";

import type { RuntimeSetupDto, RuntimeSetupItemDto } from "../api/types";
import { DEFAULT_RUNTIME_ID } from "../runtimes";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useRunFix } from "../state/ErrorFixes";
import { Button } from "./Button";
import styles from "./FirstRunChecklist.module.css";
import { CopyValue } from "./RuntimesView";

/** Where the agent CLI the first agent needs stands, from what the Core found. */
export type CliStep =
  | { kind: "checking" }
  | { kind: "ready"; names: string[] }
  | { kind: "installing"; names: string[] }
  | { kind: "sign_in"; item: RuntimeSetupItemDto }
  | { kind: "installable"; item: RuntimeSetupItemDto }
  | { kind: "none" };

const NEEDS_SIGN_IN = new Set(["sign_in_required", "limited", "installed"]);

/** The default runtime first, as the New agent dialog does. */
function byDefault(items: RuntimeSetupItemDto[]): RuntimeSetupItemDto[] {
  return [...items].sort(
    (a, b) => Number(b.runtime_id === DEFAULT_RUNTIME_ID) - Number(a.runtime_id === DEFAULT_RUNTIME_ID),
  );
}

/**
 * What the first step says: ready when any CLI is ready and signed in; an install in progress; a CLI that is there
 * and needs its sign-in; a CLI Cortex can install; or nothing Cortex can do from here (the Runtimes screen says why).
 */
export function cliStep(setup: RuntimeSetupDto | null, installing: boolean): CliStep {
  if (setup === null) return { kind: "checking" };
  const items = byDefault(setup.runtimes);
  const ready = items.filter((item) => item.status === "ready");
  if (ready.length > 0) return { kind: "ready", names: ready.map((item) => item.display_name) };
  if (installing) {
    const running = items.filter((item) => item.task !== null && item.task.ended_at === null);
    return { kind: "installing", names: (running.length > 0 ? running : items).map((item) => item.display_name) };
  }
  if (items.some((item) => item.checking || item.status === "checking")) return { kind: "checking" };
  const signIn = items.find((item) => NEEDS_SIGN_IN.has(item.status) && item.sign_in_command !== null);
  if (signIn) return { kind: "sign_in", item: signIn };
  const installable = items.find((item) => item.can_install && item.install !== null);
  if (installable) return { kind: "installable", item: installable };
  return { kind: "none" };
}

function Step({
  title,
  state,
  children,
}: {
  title: string;
  state: string;
  children: ReactNode;
}) {
  const titleId = useId();
  return (
    <li className={styles.step} aria-labelledby={titleId}>
      <div className={styles.head}>
        <span id={titleId} className={styles.title}>
          {title}
        </span>
        <span className={styles.state}>{state}</span>
      </div>
      <div className={styles.body}>{children}</div>
    </li>
  );
}

/**
 * The empty Agents screen: what a first agent needs, in order, with the one click that fixes the first missing thing.
 * It reads what the Core knows about the agent CLIs, so a missing or unsigned CLI is said here and not only when the
 * agent fails to start.
 */
export function FirstRunChecklist({ onAdd }: { onAdd: () => void }) {
  const { setup, installing, pending, commandError, check, install } = useRuntimeSetup();
  const runFix = useRunFix();
  const step = cliStep(setup, installing);
  const busy = installing || pending !== null;
  const ready = step.kind === "ready";

  return (
    <section className={styles.checklist} aria-labelledby="first-agent">
      <h2 id="first-agent" className={styles.heading}>
        No agents yet.
      </h2>
      <p className={styles.lead}>Three steps to your first result.</p>
      <ol className={styles.steps}>
        <Step title="Install and sign in to an agent CLI" state={ready ? "Done" : step.kind === "checking" ? "Checking" : "To do"}>
          {step.kind === "checking" ? <p className={styles.text}>Checking which agent CLIs are installed…</p> : null}
          {step.kind === "ready" ? (
            <p className={styles.text}>{step.names.join(", ")} {step.names.length === 1 ? "is" : "are"} ready.</p>
          ) : null}
          {step.kind === "installing" ? (
            <>
              <p className={styles.text}>Installing {step.names.join(", ")}…</p>
              <div className={styles.actions}>
                <Button size="sm" onClick={() => runFix?.("open-runtimes")} disabled={!runFix}>
                  See progress
                </Button>
              </div>
            </>
          ) : null}
          {step.kind === "sign_in" ? (
            <>
              <p className={styles.text}>
                {step.item.display_name} is installed but not signed in. Run this in a terminal, then check again.
              </p>
              <CopyValue value={step.item.sign_in_command!} what={`sign-in command for ${step.item.display_name}`} />
              <div className={styles.actions}>
                <Button size="sm" disabled={busy} onClick={() => void check()}>
                  Check again
                </Button>
              </div>
            </>
          ) : null}
          {step.kind === "installable" ? (
            <>
              <p className={styles.text}>
                Agents run through a command-line tool such as {step.item.display_name}. Cortex can install it for you.
              </p>
              <div className={styles.actions}>
                <Button size="sm" variant="primary" disabled={busy} onClick={() => void install([step.item.runtime_id])}>
                  {`Install ${step.item.display_name}`}
                </Button>
              </div>
              <p className={styles.hint}>
                Runs the official installer ({step.item.install!.source}) for your Windows user, without administrator
                rights. Installing accepts that tool&apos;s license terms. It gives no account or credits: you sign in
                with the tool&apos;s own login.
              </p>
            </>
          ) : null}
          {step.kind === "none" ? (
            <>
              <p className={styles.text}>No agent CLI is ready yet. Runtimes shows what is missing and how to fix it.</p>
              <div className={styles.actions}>
                <Button size="sm" onClick={() => runFix?.("open-runtimes")} disabled={!runFix}>
                  Set up agent CLIs
                </Button>
              </div>
            </>
          ) : null}
          {commandError ? <p className={styles.problem}>The install could not start. Open Runtimes to see why.</p> : null}
        </Step>
        <Step title="Add your first agent" state="To do">
          <p className={styles.text}>An agent is one running copy of the CLI, working in a project folder you choose.</p>
          <div className={styles.actions}>
            <Button size="sm" variant={ready ? "primary" : "secondary"} onClick={onAdd}>
              New agent
            </Button>
          </div>
        </Step>
        <Step title="Start it and give it a task" state="To do">
          <p className={styles.text}>Press Start on the agent, then describe the task in its chat in Chats.</p>
        </Step>
      </ol>
    </section>
  );
}
