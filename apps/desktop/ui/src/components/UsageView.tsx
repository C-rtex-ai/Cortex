import { useState } from "react";

import type { RuntimeUsageDto } from "../api/types";
import antigravityLogo from "../assets/brand/antigravity.svg";
import claudeLogo from "../assets/brand/claude.svg";
import cursorLogo from "../assets/brand/cursor.svg";
import kiloLogo from "../assets/brand/kilo.svg";
import openaiLogo from "../assets/brand/openai.svg";
import opencodeLogo from "../assets/brand/opencode.svg";
import { useOptionalUsage } from "../state/UsageProvider";
import { formatAge, formatAgents, formatCost, formatRemaining, formatReset, formatTokens } from "../usageFormat";
import { Button } from "./Button";
import styles from "./UsageView.module.css";

/**
 * Every CLI's usage on one page (ADR 0042): the CLIs with a reading first, from the most spent window, each window
 * with what is left and when it starts over. A window marked `(est.)` is Cortex's estimate, said so with its basis.
 */
export function UsageView() {
  const monitor = useOptionalUsage();
  if (!monitor) return null;

  const runtimes = [...(monitor.usage?.runtimes ?? [])].sort(
    (a, b) => (highestUse(b) ?? -1) - (highestUse(a) ?? -1),
  );
  let rank = 0;

  return (
    <div className={styles.area}>
      <div className={styles.toolbar}>
        <p className={styles.intro}>As each CLI reports it. A window marked (est.) is Cortex's estimate.</p>
        <Button size="sm" disabled={monitor.refreshing} onClick={() => void monitor.refresh()}>
          {monitor.refreshing ? "Refreshing…" : "Refresh"}
        </Button>
      </div>
      {monitor.error ? <p className={styles.error}>The usage could not be read: {monitor.error.message}</p> : null}
      {!monitor.usage && !monitor.error ? <p className={styles.message}>Reading the CLIs…</p> : null}
      {runtimes.length > 0 ? (
        <ol className={styles.list} aria-label="CLI usage">
          {runtimes.map((runtime) => {
            const measured = highestUse(runtime) !== null;
            if (measured) rank += 1;
            return <RuntimeCard key={runtime.runtime_id} runtime={runtime} rank={measured ? rank : null} />;
          })}
        </ol>
      ) : monitor.usage ? (
        <p className={styles.message}>No CLI is registered.</p>
      ) : null}
    </div>
  );
}

/**
 * Each CLI's logo, its vendor's own icon, by runtime id. OpenCode's is a light mark, so it follows the theme's
 * `--logo-filter` like Cortex's own logo; the others carry their own colors.
 */
const LOGOS: Record<string, { src: string; mark?: boolean }> = {
  "claude-code": { src: claudeLogo },
  codex: { src: openaiLogo },
  opencode: { src: opencodeLogo, mark: true },
  kilo: { src: kiloLogo },
  cursor: { src: cursorLogo },
  antigravity: { src: antigravityLogo },
};

/** The most spent window of a CLI with a reading; `null` without windows. */
function highestUse(runtime: RuntimeUsageDto): number | null {
  if (runtime.status !== "available" || runtime.windows.length === 0) return null;
  return Math.max(...runtime.windows.map((window) => window.used_percent));
}

function RuntimeCard({ runtime, rank }: { runtime: RuntimeUsageDto; rank: number | null }) {
  const [copied, setCopied] = useState(false);
  const now = Date.now();
  const age = formatAge(runtime.observed_at, now);
  const logo = LOGOS[runtime.runtime_id];
  const copy = async () => {
    if (!runtime.command) return;
    try {
      await navigator.clipboard.writeText(runtime.command);
      setCopied(true);
    } catch {
      // The command stays selectable when the clipboard is unavailable.
    }
  };
  const nothingReported =
    runtime.windows.length === 0 && runtime.amounts.length === 0 && runtime.balance_usd === null && !runtime.consumption;

  return (
    <li className={styles.card}>
      <div className={styles.head}>
        <span className={styles.rank} aria-label={rank === null ? "No rank" : `Rank ${rank}`}>
          {rank === null ? "—" : String(rank).padStart(2, "0")}
        </span>
        {logo ? <img src={logo.src} alt="" className={`${styles.logo} ${logo.mark ? styles.mark : ""}`} /> : null}
        <h2 className={styles.name}>{runtime.display_name}</h2>
        {runtime.plan ? <span className={styles.plan}>{runtime.plan}</span> : null}
        {runtime.refreshing ? <span className={styles.plan}>Reading…</span> : null}
      </div>

      {runtime.status === "checking" ? <p className={styles.note}>Checking…</p> : null}
      {runtime.status === "unavailable" ? (
        <>
          <p className={styles.note}>{runtime.reason ?? "This CLI reported no usage."}</p>
          {runtime.hint ? <p className={styles.note}>{runtime.hint}</p> : null}
          {runtime.command ? (
            <div className={styles.command}>
              <code>{runtime.command}</code>
              <Button size="sm" onClick={() => void copy()}>
                {copied ? "Copied" : "Copy"}
              </Button>
            </div>
          ) : null}
        </>
      ) : null}

      {runtime.status === "available" ? (
        <>
          {runtime.windows.length > 0 ? (
            <ul className={styles.windows}>
              {runtime.windows.map((window) => (
                <li className={styles.window} key={window.label}>
                  <div className={styles.windowHead}>
                    <span>{window.label}</span>
                    <strong>{formatRemaining(window.remaining_percent)} left</strong>
                  </div>
                  <div className={styles.track} aria-hidden="true">
                    <span style={{ width: `${window.remaining_percent}%` }} />
                  </div>
                  <span className={styles.reset}>{formatReset(window.resets_at, now)}</span>
                </li>
              ))}
            </ul>
          ) : null}
          {runtime.amounts.map((amount) => (
            <p className={styles.consumption} key={amount.label}>
              Remaining ({amount.label}): {amount.remaining}
              {amount.resets_at ? ` · ${formatReset(amount.resets_at, now)}` : ""}
            </p>
          ))}
          {runtime.balance_usd !== null ? (
            <p className={styles.consumption}>Gateway balance: {formatCost(runtime.balance_usd)}</p>
          ) : null}
          {runtime.policy ? <p className={styles.note}>{runtime.policy}</p> : null}
          {runtime.consumption ? (
            <p className={styles.consumption}>
              Last {runtime.consumption.period_days} days: {formatTokens(runtime.consumption.input_tokens)} in ·{" "}
              {formatTokens(runtime.consumption.output_tokens)} out
              {runtime.consumption.cost_usd !== null ? ` · ${formatCost(runtime.consumption.cost_usd)}` : ""}
            </p>
          ) : null}
          {nothingReported ? <p className={styles.note}>This CLI reports no plan limits.</p> : null}
          {runtime.stale && age ? <p className={styles.note}>Last reported {age}. It may have changed since.</p> : null}
          {runtime.note ? <p className={styles.note}>The latest read failed: {runtime.note}</p> : null}
        </>
      ) : null}

      {runtime.agents ? <p className={styles.consumption}>{formatAgents(runtime.agents, now)}</p> : null}
    </li>
  );
}
