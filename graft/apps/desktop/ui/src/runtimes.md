# apps/desktop/ui/src/runtimes.ts

- runtimeHasTerminal · function · L7-L9 — function runtimeHasTerminal(runtime: RuntimeDto | undefined): boolean
- runtimeLabel · function · L12-L14 — function runtimeLabel(runtimeId: string, runtimes: RuntimeDto[]): string
- runtimeModelHint · function · L17-L22 — function runtimeModelHint(runtimeId: string, runtimes: RuntimeDto[]): string
- modelLabel · function · L36-L39 — function modelLabel(runtimeId: string, name: string): string
- compact · function · L42-L44 — function compact(text: string): string
- typoDistance · function · L47-L61 — function typoDistance(a: string, b: string): number
- closestName · function · L64-L75 — function closestName(text: string, names: string[]): string | undefined
- resolveModelName · function · L82-L94 — function resolveModelName(typed: string, names: string[], runtimeId: string): string
