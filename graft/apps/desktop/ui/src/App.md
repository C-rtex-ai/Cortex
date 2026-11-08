# apps/desktop/ui/src/App.tsx

- CoreGate · type · L29-L32 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L38-L73 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L45-L60 — check = async ()
- Activation · type · L75-L75 — type Activation = "checking" | "required" | "active";
- useActivation · function · L81-L100 — function useActivation(client: CortexClient, ready: boolean): [Activation, () => void]
- useParticipantName · function · L106-L123 — function useParticipantName(client: CortexClient, active: boolean): string | null
- App · function · L126-L182 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
