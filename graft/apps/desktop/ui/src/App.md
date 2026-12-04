# apps/desktop/ui/src/App.tsx

- CoreGate · type · L39-L42 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L48-L83 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L55-L70 — check = async ()
- Activation · type · L85-L85 — type Activation = "checking" | "required" | "active";
- useActivation · function · L91-L110 — function useActivation(client: CortexClient, ready: boolean): [Activation, () => void]
- useParticipantName · function · L116-L133 — function useParticipantName(client: CortexClient, active: boolean): string | null
- App · function · L136-L213 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
