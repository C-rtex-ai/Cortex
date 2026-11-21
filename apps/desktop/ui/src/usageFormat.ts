import type { AgentsUsageDto, RuntimeUsageDto, UsageWindowDto } from "./api/types";

/**
 * What is left of a window, as a person reads it. Rounded down: the monitor never shows more than the CLI said is left,
 * and a sliver reads `<1%`, not `0%`.
 */
export function formatRemaining(remainingPercent: number): string {
  if (remainingPercent >= 1) return `${Math.floor(remainingPercent)}%`;
  return remainingPercent > 0 ? "<1%" : "0%";
}

/** The window with the least left: the one that stops work first. `null` without windows. */
export function tightestWindow(windows: UsageWindowDto[]): UsageWindowDto | null {
  return windows.reduce<UsageWindowDto | null>(
    (tightest, window) => (!tightest || window.remaining_percent < tightest.remaining_percent ? window : tightest),
    null,
  );
}

/** `3d 4h`, `2h 14m`, `14m`, `<1m`. */
export function formatDuration(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return "<1m";
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor((minutes % 1440) / 60);
  const rest = minutes % 60;
  if (days > 0) return hours > 0 ? `${days}d ${hours}h` : `${days}d`;
  if (hours > 0) return rest > 0 ? `${hours}h ${rest}m` : `${hours}h`;
  return `${rest}m`;
}

const CLOCK = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
const DAY_AND_CLOCK = new Intl.DateTimeFormat(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" });

/** When a window starts over: `resets in 2h 14m · 14:00`; a day other than today adds its name. */
export function formatReset(resetsAt: string | null, now: number): string {
  if (!resetsAt) return "Reset time not reported";
  const at = Date.parse(resetsAt);
  if (Number.isNaN(at)) return "Reset time not reported";
  if (at <= now) return "Resetting";
  const sameDay = new Date(at).toDateString() === new Date(now).toDateString();
  return `resets in ${formatDuration(at - now)} · ${(sameDay ? CLOCK : DAY_AND_CLOCK).format(at)}`;
}

/** How old a reading is: `just now`, `14m ago`, `3h ago`, `2d ago`. */
export function formatAge(observedAt: string | null, now: number): string | null {
  if (!observedAt) return null;
  const at = Date.parse(observedAt);
  if (Number.isNaN(at)) return null;
  const ms = Math.max(0, now - at);
  if (ms < 60_000) return "just now";
  return `${formatDuration(ms)} ago`;
}

/** `950`, `1.2k`, `115k`, `1.1M`. */
export function formatTokens(tokens: number): string {
  if (tokens < 1000) return String(tokens);
  if (tokens < 1_000_000) return `${tokens < 100_000 ? (tokens / 1000).toFixed(1).replace(/\.0$/, "") : Math.round(tokens / 1000)}k`;
  return `${(tokens / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
}

export function formatCost(usd: number): string {
  return `$${usd.toFixed(2)}`;
}

/** `Cortex agents since 10:32: 117k in · 8 out · $0.02 at list price`; a cost the CLI did not give is said, not guessed. */
export function formatAgents(agents: AgentsUsageDto, now: number): string {
  const since = Date.parse(agents.since);
  const sameDay = new Date(since).toDateString() === new Date(now).toDateString();
  const cost = agents.cost_usd !== null ? `${formatCost(agents.cost_usd)} at list price` : "cost unavailable";
  return `Cortex agents since ${(sameDay ? CLOCK : DAY_AND_CLOCK).format(since)}: ${formatTokens(agents.input_tokens)} in · ${formatTokens(agents.output_tokens)} out · ${cost}`;
}

export interface UsageSummary {
  /** The compact text of the topbar: `5h 76%`, `Unavailable`, `Checking…`; `stale` adds a word. */
  text: string;
  /** What is left in the tightest window, when there is one: it sizes the meter. */
  remaining: number | null;
  /** Under the level where the meter turns to the failure color; the text says the number as well. */
  low: boolean;
  stale: boolean;
}

/** Remaining percent under which the meter turns to the failure color. */
export const LOW_REMAINING = 15;

/** What the topbar says of a CLI: only what the CLI reported, never a guess. */
export function summarize(runtime: RuntimeUsageDto): UsageSummary {
  if (runtime.status === "checking") return { text: "Checking…", remaining: null, low: false, stale: false };
  const tightest = runtime.status === "available" ? tightestWindow(runtime.windows) : null;
  if (!tightest) return { text: "Unavailable", remaining: null, low: false, stale: false };
  return {
    text: `${tightest.label} ${formatRemaining(tightest.remaining_percent)}${runtime.stale ? " stale" : ""}`,
    remaining: tightest.remaining_percent,
    low: tightest.remaining_percent < LOW_REMAINING,
    stale: runtime.stale,
  };
}
