# apps/desktop/ui/src/App.tsx

- CoreGate · type · L25-L28 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L34-L69 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L41-L56 — check = async ()
- Activation · type · L71-L71 — type Activation = "checking" | "required" | "active";
- useActivation · function · L77-L96 — function useActivation(client: CortexClient, ready: boolean): [Activation, () => void]
- App · function · L99-L150 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
