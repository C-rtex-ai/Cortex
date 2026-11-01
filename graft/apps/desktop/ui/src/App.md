# apps/desktop/ui/src/App.tsx

- CoreGate · type · L28-L31 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L37-L72 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L44-L59 — check = async ()
- Activation · type · L74-L74 — type Activation = "checking" | "required" | "active";
- useActivation · function · L80-L99 — function useActivation(client: CortexClient, ready: boolean): [Activation, () => void]
- useParticipantName · function · L105-L122 — function useParticipantName(client: CortexClient, active: boolean): string | null
- App · function · L125-L179 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
