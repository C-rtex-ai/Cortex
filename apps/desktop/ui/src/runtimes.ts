import type { RuntimeDto } from "./api/types";

/** The runtime the New agent dialog preselects when the Core lists it; an id is Core data, not a CLI detail (ADR 0009). */
export const DEFAULT_RUNTIME_ID = "claude-code";

/** Whether the runtime declares an interactive terminal, which the `terminal` interaction mode needs. */
export function runtimeHasTerminal(runtime: RuntimeDto | undefined): boolean {
  return runtime?.capabilities.includes("interactive_terminal") ?? false;
}

/** The runtime's name as the Core lists it; an id the Core does not list is shown as is. */
export function runtimeLabel(runtimeId: string, runtimes: RuntimeDto[]): string {
  return runtimes.find((runtime) => runtime.runtime_id === runtimeId)?.display_name ?? runtimeId;
}

/** What the `model` entry of an Agent's config means for a runtime, as its adapter declares it. */
export function runtimeModelHint(runtimeId: string, runtimes: RuntimeDto[]): string {
  return (
    runtimes.find((runtime) => runtime.runtime_id === runtimeId)?.model_hint ??
    "Model name or alias passed to the runtime"
  );
}

/**
 * The model each Claude Code alias runs on the Anthropic API, as Claude Code documents it (model-config). Other
 * providers map the aliases to older models, so this names the API's models only.
 */
const CLAUDE_ALIAS_MODELS = new Map([
  ["opus", "Opus 5.5"],
  ["sonnet", "Sonnet 5.5"],
  ["haiku", "Haiku 5.5"],
  ["fable", "Fable 5.2"],
]);

/** How a listed model reads in the dialog: a Claude Code alias shows the model it runs now. */
export function modelLabel(runtimeId: string, name: string): string {
  const target = runtimeId === DEFAULT_RUNTIME_ID ? CLAUDE_ALIAS_MODELS.get(name) : undefined;
  return target ? `${name} → ${target}` : name;
}

/** Letters and digits in lower case: `Fable 5.1` and `fable-5-1` compare equal. */
function compact(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9]/g, "");
}

/** Edit distance where swapping two neighbouring letters is one step (`opsu` is one step from `opus`). */
function typoDistance(a: string, b: string): number {
  const d = Array.from({ length: a.length + 1 }, (_, i) =>
    Array.from({ length: b.length + 1 }, (_, j) => (i === 0 ? j : j === 0 ? i : 0)),
  );
  for (let i = 1; i <= a.length; i++) {
    for (let j = 1; j <= b.length; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + cost);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
        d[i][j] = Math.min(d[i][j], d[i - 2][j - 2] + 1);
      }
    }
  }
  return d[a.length][b.length];
}

/** The listed name closest to `text`: exact, or one typo away once `text` is long enough for one to mean something. */
function closestName(text: string, names: string[]): string | undefined {
  let best: string | undefined;
  let bestDistance = Infinity;
  for (const name of names) {
    const distance = typoDistance(text, compact(name));
    if (distance < bestDistance) {
      best = name;
      bestDistance = distance;
    }
  }
  return bestDistance <= (text.length < 4 ? 0 : 1) ? best : undefined;
}

/**
 * The model a typed name stands for, so a near-exact entry is not refused: spaces, dots and case do not count, a typo
 * goes to the closest listed name, and Claude Code's family and version (`fable 5.1`, `fable 51`, `fale 5 1`) become
 * its full name, `claude-fable-5-1`. Anything else is sent as typed.
 */
export function resolveModelName(typed: string, names: string[], runtimeId: string): string {
  const text = typed.trim();
  const key = compact(text);
  if (key === "") return "";
  const listed = names.find((name) => compact(name) === key);
  if (listed) return listed;
  const version = /^([a-z]+)(\d+)$/.exec(key.replace(/^claude/, ""));
  if (runtimeId === DEFAULT_RUNTIME_ID && version) {
    const family = closestName(version[1], names);
    if (family) return `claude-${compact(family)}-${version[2].split("").join("-")}`;
  }
  return closestName(key, names) ?? text;
}
