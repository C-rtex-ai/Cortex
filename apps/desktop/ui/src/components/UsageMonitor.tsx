import { useEffect, useId, useRef, useState } from "react";

import type { RuntimeUsageDto } from "../api/types";
import { useOptionalUsage } from "../state/UsageProvider";
import {
  formatAge,
  formatAgents,
  formatCost,
  formatRemaining,
  formatReset,
  formatTokens,
  summarize,
} from "../usageFormat";
import { Button } from "./Button";
import styles from "./UsageMonitor.module.css";

/**
 * What is left of each agent CLI, in the topbar (ADR 0042): one compact indicator per CLI and, on click, the windows,
 * their resets and the reason when a CLI has no data. Everything shown was reported by the CLI; a CLI that reports
 * nothing says `Unavailable`. It depends on no agent or session, and shows nothing outside its provider.
 */
export function UsageMonitor({ stacked = false }: { stacked?: boolean }) {
  const monitor = useOptionalUsage();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const panelId = useId();

  useEffect(() => {
    if (!open) return;
    const onMouseDown = (event: MouseEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const runtimes = monitor?.usage?.runtimes ?? [];
  if (!monitor || runtimes.length === 0) return null;

  return (
    <div className={`${styles.root} ${stacked ? styles.stacked : ""}`} ref={root}>
      <button
        ref={trigger}
        type="button"
        className={styles.trigger}
        aria-label="Agent CLI usage"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={() => setOpen((was) => !was)}
      >
        {runtimes.map((runtime) => (
          <Indicator key={runtime.runtime_id} runtime={runtime} />
        ))}
      </button>
      {open ? (
        <div id={panelId} role="region" aria-label="Agent CLI usage" className={styles.panel}>
          {runtimes.map((runtime) => (
            <RuntimeBlock key={runtime.runtime_id} runtime={runtime} />
          ))}
          <div className={styles.footer}>
            <span className={styles.caption}>As each CLI reports it. A window marked (est.) is Cortex's estimate.</span>
            <Button size="sm" disabled={monitor.refreshing} onClick={() => void monitor.refresh()}>
              {monitor.refreshing ? "Refreshing…" : "Refresh"}
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** One CLI in the topbar: its name, a meter of what is left in its tightest window, and the number. */
function Indicator({ runtime }: { runtime: RuntimeUsageDto }) {
  const summary = summarize(runtime);
  return (
    <span className={`${styles.indicator} ${summary.stale ? styles.stale : ""}`} data-testid={`usage-${runtime.runtime_id}`}>
      <span className={styles.name}>{runtime.display_name}</span>
      {summary.remaining !== null ? (
        <span className={styles.track} aria-hidden="true">
          <span
            className={`${styles.fill} ${summary.low ? styles.low : ""}`}
            style={{ width: `${summary.remaining}%` }}
          />
        </span>
      ) : null}
      <span className={summary.remaining === null ? styles.muted : styles.value}>{summary.text}</span>
    </span>
  );
}

function RuntimeBlock({ runtime }: { runtime: RuntimeUsageDto }) {
  const now = Date.now();
  const headingId = useId();
  const age = formatAge(runtime.observed_at, now);
  const [copied, setCopied] = useState(false);
  const hasWindows = runtime.status === "available" && runtime.windows.length > 0;

  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      // The command stays selectable in the panel.
    }
  };

  return (
    <section className={styles.block} aria-labelledby={headingId}>
      <div className={styles.blockHead}>
        <h2 id={headingId} className={styles.blockName}>
          {runtime.display_name}
        </h2>
        {runtime.plan ? <span className={styles.plan}>{runtime.plan}</span> : null}
        {runtime.refreshing ? <span className={styles.plan}>Reading…</span> : null}
      </div>

      {runtime.status === "checking" ? <p className={styles.muted}>Checking…</p> : null}

      {runtime.status === "unavailable" ? (
        <>
          <p className={styles.unavailable}>Unavailable</p>
          {runtime.reason ? <p className={styles.reason}>{runtime.reason}</p> : null}
          {runtime.hint ? <p className={styles.reason}>{runtime.hint}</p> : null}
          {runtime.command ? (
            <div className={styles.command}>
              <code className={styles.code}>{runtime.command}</code>
              <Button size="sm" onClick={() => void copy(runtime.command ?? "")}>
                {copied ? "Copied" : "Copy"}
              </Button>
            </div>
          ) : null}
        </>
      ) : null}

      {runtime.status === "available" ? (
        <>
          {hasWindows ? (
            <ul className={styles.windows}>
              {runtime.windows.map((window) => (
                <li key={window.label} className={styles.window}>
                  <span className={styles.windowLabel}>{window.label}</span>
                  <span className={styles.windowValue}>{formatRemaining(window.remaining_percent)} left</span>
                  <span className={styles.track} aria-hidden="true">
                    <span className={styles.fill} style={{ width: `${window.remaining_percent}%` }} />
                  </span>
                  <span className={styles.windowReset}>{formatReset(window.resets_at, now)}</span>
                </li>
              ))}
            </ul>
          ) : (
            <p className={styles.unavailable}>Unavailable</p>
          )}
          {!hasWindows ? <p className={styles.reason}>This CLI reports no plan limits.</p> : null}
          {runtime.consumption ? (
            <p className={styles.consumption}>
              Last {runtime.consumption.period_days} days: {formatTokens(runtime.consumption.input_tokens)} in ·{" "}
              {formatTokens(runtime.consumption.output_tokens)} out
              {runtime.consumption.cost_usd !== null ? ` · ${formatCost(runtime.consumption.cost_usd)}` : ""}
            </p>
          ) : null}
          {runtime.stale && age ? <p className={styles.reason}>Last reported {age}. It may have changed since.</p> : null}
          {runtime.note ? <p className={styles.reason}>The latest read failed: {runtime.note}</p> : null}
        </>
      ) : null}

      {runtime.agents ? <p className={styles.consumption}>{formatAgents(runtime.agents, now)}</p> : null}
    </section>
  );
}
