# apps/desktop/ui/src/App.tsx

- CoreGate · type · L31-L34 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L40-L75 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L47-L62 — check = async ()
- Activation · type · L77-L77 — type Activation = "checking" | "required" | "active";
- useActivation · function · L83-L102 — function useActivation(client: CortexClient, ready: boolean): [Activation, () => void]
- useParticipantName · function · L108-L125 — function useParticipantName(client: CortexClient, active: boolean): string | null
- App · function · L128-L188 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
