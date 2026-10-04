export const DEFAULT_RUNTIME_ID = "claude-code";

const RUNTIME_LABELS = new Map([[DEFAULT_RUNTIME_ID, "Claude Code"]]);

/** What the `model` entry of an Agent's config means for a runtime (ADR 0003: Claude Code accepts only `model`). */
const MODEL_HINTS = new Map([[DEFAULT_RUNTIME_ID, "Model name or alias passed to Claude Code, e.g. sonnet"]]);

/** The Core does not list runtimes yet; an unknown id is shown as is. */
export function runtimeLabel(runtimeId: string): string {
  return RUNTIME_LABELS.get(runtimeId) ?? runtimeId;
}

export function runtimeModelHint(runtimeId: string): string {
  return MODEL_HINTS.get(runtimeId) ?? "Model name or alias passed to the runtime";
}
