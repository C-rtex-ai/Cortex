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
