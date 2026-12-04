import { Bot, Coins, Copy, Gauge, LayoutGrid, ListChecks, ReceiptText, RefreshCw, Sigma, Timer } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

import type { CortexClient } from "../api/client";
import type { PonytailViewDto, RuntimeUsageDto, UsageWindowDto } from "../api/types";
import { RUNTIME_LOGOS } from "../runtimeLogos";
import { useOptionalUsage } from "../state/UsageProvider";
import {
  formatAge,
  formatCost,
  formatMinutes,
  formatRemaining,
  formatReset,
  formatTokens,
} from "../usageFormat";
import { Button } from "./Button";
import { Columns, Donut, Legend, Meter, Stat } from "./Charts";
import { CliAccounts } from "./CliAccounts";
import styles from "./UsageView.module.css";

/** How often the work ledger is read again while the page is open. */
export const LEDGER_POLL_MS = 5000;

/** Each CLI keeps one colour on every chart. */
const RUNTIME_COLOR: Record<string, string> = {
  "claude-code": "var(--warning)",
  codex: "var(--info)",
  opencode: "var(--teal)",
  kilo: "var(--rose)",
  cursor: "var(--violet)",
  antigravity: "var(--healthy)",
};
const colorOf = (runtimeId: string) => RUNTIME_COLOR[runtimeId] ?? "var(--text-secondary)";
const WINDOW_COLORS = ["var(--info)", "var(--violet)", "var(--teal)", "var(--rose)"];

function Logo({ runtimeId, size = 16 }: { runtimeId: string; size?: number }) {
  const logo = RUNTIME_LOGOS[runtimeId];
  return logo ? (
    <img src={logo.src} alt="" width={size} height={size} className={`${styles.logo} ${logo.mark ? styles.mark : ""}`} />
  ) : (
    <Bot size={size} aria-hidden="true" />
  );
}

/** The window with the least left: the one that stops the CLI first. */
function tightest(runtime: RuntimeUsageDto): UsageWindowDto | null {
  if (runtime.status !== "available" || runtime.windows.length === 0) return null;
  return runtime.windows.reduce((low, window) => (window.remaining_percent < low.remaining_percent ? window : low));
}

/** The work ledger (what each finished task cost), read every few seconds while the page is open. */
function useLedger(client: CortexClient): PonytailViewDto | null {
  const [view, setView] = useState<PonytailViewDto | null>(null);
  const refresh = useCallback(async () => {
    try {
      setView(await client.ponytailStatus());
    } catch {
      // The ledger is an extra: the page goes on without it.
    }
  }, [client]);
  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), LEDGER_POLL_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);
  return view;
}

/**
 * Usage (WIT-61): one page for what each CLI has left and what the work cost. A selector of the CLIs on top; all of
 * them side by side first, one at a time when picked. Every number has its chart, and every chart its number.
 */
export function UsageView({ client }: { client: CortexClient }) {
  const monitor = useOptionalUsage();
  const ledger = useLedger(client);
  const [selected, setSelected] = useState("all");
  if (!monitor) return null;

  const runtimes = monitor.usage?.runtimes ?? [];
  const runtime = runtimes.find((candidate) => candidate.runtime_id === selected) ?? null;
  // The Core answers a refresh at once and reads in the background: the click is over when the reads are.
  const refreshing = monitor.refreshing || runtimes.some((candidate) => candidate.refreshing);

  return (
    <div className={styles.area}>
      <div className={styles.picker} role="tablist" aria-label="CLIs">
        <button
          type="button"
          role="tab"
          aria-selected={runtime === null}
          className={`${styles.pick} ${runtime === null ? styles.picked : ""}`}
          onClick={() => setSelected("all")}
        >
          <LayoutGrid size={15} strokeWidth={1.8} aria-hidden="true" />
          All CLIs
        </button>
        {runtimes.map((candidate) => (
          <button
            key={candidate.runtime_id}
            type="button"
            role="tab"
            aria-selected={runtime === candidate}
            className={`${styles.pick} ${runtime === candidate ? styles.picked : ""}`}
            onClick={() => setSelected(candidate.runtime_id)}
          >
            <Logo runtimeId={candidate.runtime_id} />
            {candidate.display_name}
          </button>
        ))}
        <Button size="sm" className={styles.refresh} disabled={refreshing} onClick={() => void monitor.refresh()}>
          <RefreshCw size={13} strokeWidth={2} className={refreshing ? styles.spinning : undefined} aria-hidden="true" />
          {refreshing ? "Refreshing…" : "Refresh"}
        </Button>
      </div>

      {monitor.error ? <p className={styles.error}>The usage could not be read: {monitor.error.message}</p> : null}
      {!monitor.usage && !monitor.error ? <p className={styles.message}>Reading the CLIs…</p> : null}
      {monitor.usage && runtimes.length === 0 ? <p className={styles.message}>No CLI is registered.</p> : null}

      {runtimes.length > 0 ? (
        <div key={selected} className={styles.view}>
          {runtime ? <RuntimeDetail runtime={runtime} /> : <Overview runtimes={runtimes} onPick={setSelected} />}
        </div>
      ) : null}

      {ledger?.ledger.found && ledger.ledger.totals.tasks > 0 ? <Ledger view={ledger} /> : null}

      <CliAccounts client={client} />
    </div>
  );
}

function Overview({ runtimes, onPick }: { runtimes: RuntimeUsageDto[]; onPick: (runtimeId: string) => void }) {
  const now = Date.now();
  const labels = [...new Set(runtimes.flatMap((runtime) => (runtime.status === "available" ? runtime.windows : []).map((w) => w.label)))];
  const measured = runtimes.filter((runtime) => runtime.status === "available" && runtime.windows.length > 0);
  const spent = runtimes.filter((runtime) => runtime.consumption);
  const tokens = spent.reduce((sum, runtime) => sum + (runtime.consumption ? runtime.consumption.input_tokens + runtime.consumption.output_tokens : 0), 0);
  const cost = spent.reduce((sum, runtime) => sum + (runtime.consumption?.cost_usd ?? 0), 0);
  const turns = runtimes.reduce((sum, runtime) => sum + (runtime.agents?.turns ?? 0), 0);

  return (
    <>
      <ul className={styles.cards} aria-label="CLI usage">
        {runtimes.map((runtime) => {
          const low = tightest(runtime);
          return (
            <li key={runtime.runtime_id}>
              <button type="button" className={styles.cliCard} onClick={() => onPick(runtime.runtime_id)}>
                <span className={styles.cliHead}>
                  <Logo runtimeId={runtime.runtime_id} size={18} />
                  <span className={styles.cliName}>{runtime.display_name}</span>
                  {runtime.plan ? <span className={styles.plan}>{runtime.plan}</span> : null}
                </span>
                {low ? (
                  <>
                    <span className={styles.big}>
                      {formatRemaining(low.remaining_percent)}
                      <span className={styles.bigUnit}> left · {low.label}</span>
                    </span>
                    <Meter remaining={low.remaining_percent} label={`${runtime.display_name} ${low.label} left`} />
                    <span className={styles.reset}>{formatReset(low.resets_at, now)}</span>
                  </>
                ) : (
                  <span className={styles.note}>
                    {runtime.status === "checking"
                      ? "Checking…"
                      : runtime.status === "unavailable"
                        ? "No reading yet: open it for what to do."
                        : "Reports no plan limits."}
                  </span>
                )}
              </button>
            </li>
          );
        })}
      </ul>

      <div className={styles.row}>
        <section className={`${styles.panel} ${styles.wide}`} aria-label="Spent per window">
          <h2 className={styles.panelTitle}>
            <Gauge size={15} strokeWidth={1.8} aria-hidden="true" />
            Spent per window
          </h2>
          {measured.length > 0 ? (
            <>
              <Columns
                label="Spent per window"
                max={100}
                columns={measured.map((runtime) => ({
                  label: runtime.display_name,
                  icon: <Logo runtimeId={runtime.runtime_id} size={12} />,
                  bars: labels.flatMap((name, index) => {
                    const window = runtime.windows.find((candidate) => candidate.label === name);
                    return window
                      ? [{ name, value: window.used_percent, color: WINDOW_COLORS[index % WINDOW_COLORS.length], display: `${Math.round(window.used_percent)}% used` }]
                      : [];
                  }),
                }))}
              />
              <Legend row items={labels.map((name, index) => ({ label: name, color: WINDOW_COLORS[index % WINDOW_COLORS.length] }))} />
            </>
          ) : (
            <p className={styles.note}>No CLI reported a limit yet.</p>
          )}
        </section>

        <section className={styles.panel} aria-label="Tokens by CLI">
          <h2 className={styles.panelTitle}>
            <Sigma size={15} strokeWidth={1.8} aria-hidden="true" />
            Tokens by CLI
          </h2>
          <div className={styles.split}>
            <Donut
              label="Tokens by CLI"
              center={formatTokens(tokens)}
              caption={spent[0]?.consumption ? `last ${spent[0].consumption.period_days} days` : "tokens"}
              slices={spent.map((runtime) => ({
                label: runtime.display_name,
                value: (runtime.consumption?.input_tokens ?? 0) + (runtime.consumption?.output_tokens ?? 0),
                color: colorOf(runtime.runtime_id),
                display: formatTokens((runtime.consumption?.input_tokens ?? 0) + (runtime.consumption?.output_tokens ?? 0)),
              }))}
            />
            <div className={styles.stats}>
              <Stat icon={<Coins size={13} aria-hidden="true" />} label="Cost at list price" value={formatCost(cost)} />
              <Stat icon={<Bot size={13} aria-hidden="true" />} label="Cortex agent turns" value={String(turns)} />
            </div>
          </div>
        </section>
      </div>
    </>
  );
}

function RuntimeDetail({ runtime }: { runtime: RuntimeUsageDto }) {
  const [copied, setCopied] = useState(false);
  const now = Date.now();
  const low = tightest(runtime);
  const age = formatAge(runtime.observed_at, now);
  const usage = runtime.consumption;
  const copy = async () => {
    if (!runtime.command) return;
    try {
      await navigator.clipboard.writeText(runtime.command);
      setCopied(true);
    } catch {
      // The command stays readable when the clipboard is unavailable.
    }
  };

  if (runtime.status !== "available") {
    return (
      <section className={styles.panel} aria-label={runtime.display_name}>
        <h2 className={styles.panelTitle}>
          <Logo runtimeId={runtime.runtime_id} />
          {runtime.display_name}
        </h2>
        <p className={styles.text}>{runtime.status === "checking" ? "Checking…" : (runtime.reason ?? "This CLI reported no usage.")}</p>
        {runtime.hint ? <p className={styles.note}>{runtime.hint}</p> : null}
        {runtime.command ? (
          <div className={styles.command}>
            <code>{runtime.command}</code>
            <Button size="sm" onClick={() => void copy()}>
              <Copy size={13} aria-hidden="true" />
              {copied ? "Copied" : "Copy"}
            </Button>
          </div>
        ) : null}
      </section>
    );
  }

  return (
    <>
      <div className={styles.row}>
        <section className={`${styles.panel} ${styles.wide}`} aria-label={`${runtime.display_name} limits`}>
          <h2 className={styles.panelTitle}>
            <Logo runtimeId={runtime.runtime_id} />
            {runtime.display_name}
            {runtime.plan ? <span className={styles.plan}>{runtime.plan}</span> : null}
          </h2>
          {low ? (
            <div className={styles.split}>
              <Donut
                label={`${low.label} window`}
                size={168}
                thickness={18}
                center={formatRemaining(low.remaining_percent)}
                caption={`left · ${low.label}`}
                slices={[
                  { label: "Left", value: low.remaining_percent, color: "var(--healthy)", display: formatRemaining(low.remaining_percent) },
                  { label: "Used", value: low.used_percent, color: "var(--border)", display: `${Math.round(low.used_percent)}%` },
                ]}
              />
              <ul className={styles.windows}>
                {runtime.windows.map((window) => (
                  <li key={window.label} className={styles.window}>
                    <span className={styles.windowHead}>
                      <span>{window.label}</span>
                      <strong>{formatRemaining(window.remaining_percent)} left</strong>
                    </span>
                    <Meter remaining={window.remaining_percent} label={`${window.label} left`} />
                    <span className={styles.reset}>{formatReset(window.resets_at, now)}</span>
                  </li>
                ))}
              </ul>
            </div>
          ) : (
            <p className={styles.note}>This CLI reports no plan limits.</p>
          )}
          {runtime.amounts.map((amount) => (
            <p className={styles.text} key={amount.label}>
              Remaining ({amount.label}): <strong>{amount.remaining}</strong>
              {amount.resets_at ? ` · ${formatReset(amount.resets_at, now)}` : ""}
            </p>
          ))}
          {runtime.balance_usd !== null ? (
            <p className={styles.text}>
              Gateway balance: <strong>{formatCost(runtime.balance_usd)}</strong>
            </p>
          ) : null}
          {runtime.policy ? <p className={styles.note}>{runtime.policy}</p> : null}
          {runtime.stale && age ? <p className={styles.note}>Last reported {age}. It may have changed since.</p> : null}
          {runtime.note ? <p className={styles.note}>The latest read failed: {runtime.note}</p> : null}
        </section>

        <section className={styles.panel} aria-label="Tokens">
          <h2 className={styles.panelTitle}>
            <Sigma size={15} strokeWidth={1.8} aria-hidden="true" />
            {usage ? `Last ${usage.period_days} days` : "Tokens"}
          </h2>
          {usage ? (
            <div className={styles.split}>
              <Donut
                label="Tokens in and out"
                center={formatTokens(usage.input_tokens + usage.output_tokens)}
                caption="tokens"
                slices={[
                  { label: "Input", value: usage.input_tokens, color: "var(--info)", display: formatTokens(usage.input_tokens) },
                  { label: "Output", value: usage.output_tokens, color: "var(--violet)", display: formatTokens(usage.output_tokens) },
                ]}
              />
              <div className={styles.stats}>
                <Legend
                  items={[
                    { label: "Input", color: "var(--info)", value: formatTokens(usage.input_tokens) },
                    { label: "Output", color: "var(--violet)", value: formatTokens(usage.output_tokens) },
                  ]}
                />
                {usage.cost_usd !== null ? (
                  <Stat icon={<Coins size={13} aria-hidden="true" />} label="Cost at list price" value={formatCost(usage.cost_usd)} />
                ) : null}
              </div>
            </div>
          ) : (
            <p className={styles.note}>This CLI does not count its tokens.</p>
          )}
        </section>
      </div>

      {runtime.agents ? (
        <section className={styles.panel} aria-label="Cortex agents">
          <h2 className={styles.panelTitle}>
            <Bot size={15} strokeWidth={1.8} aria-hidden="true" />
            Cortex agents on {runtime.display_name}
          </h2>
          <div className={styles.statRow}>
            <Stat label="Turns" value={String(runtime.agents.turns)} />
            <Stat label="Input" value={formatTokens(runtime.agents.input_tokens)} />
            <Stat label="Output" value={formatTokens(runtime.agents.output_tokens)} />
            <Stat label="Cost" value={runtime.agents.cost_usd === null ? "—" : formatCost(runtime.agents.cost_usd)} />
          </div>
        </section>
      ) : null}
    </>
  );
}

/** What the finished tasks cost, from the work ledger the agents keep. */
function Ledger({ view }: { view: PonytailViewDto }) {
  const { totals, projects, recent } = view.ledger;
  return (
    <section className={styles.panel} aria-label="Work ledger">
      <h2 className={styles.panelTitle}>
        <ReceiptText size={15} strokeWidth={1.8} aria-hidden="true" />
        Work ledger
        <span className={styles.titleNote}>what each finished task cost</span>
      </h2>
      <div className={styles.statRow}>
        <Stat icon={<ListChecks size={13} aria-hidden="true" />} label="Tasks" value={String(totals.tasks)} />
        <Stat icon={<Sigma size={13} aria-hidden="true" />} label="Tokens" value={formatTokens(totals.tokens_total)} />
        <Stat icon={<Coins size={13} aria-hidden="true" />} label="Cost" value={formatCost(totals.cost_usd)} />
        <Stat icon={<Timer size={13} aria-hidden="true" />} label="Agent time" value={formatMinutes(totals.agent_minutes)} />
      </div>
      <div className={styles.row}>
        {projects.length > 0 ? (
          <div className={styles.wide}>
            <Columns
              label="Tokens per project"
              height={140}
              columns={projects.map((project) => ({
                label: project.project,
                bars: [{ name: "Tokens", value: project.totals.tokens_total, color: "var(--healthy)", display: formatTokens(project.totals.tokens_total) }],
              }))}
            />
          </div>
        ) : null}
        {recent.length > 0 ? (
          <ul className={styles.recent} aria-label="Recent tasks">
            {recent.slice(0, 5).map((task) => (
              <li key={task.key}>
                <span className={styles.recentName} title={task.name}>
                  {task.name}
                </span>
                <span className={styles.recentMeta}>
                  {task.project} · {formatTokens(task.tokens_total)} · {formatCost(task.cost_usd)}
                </span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </section>
  );
}
