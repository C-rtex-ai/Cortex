# apps/desktop/ui/src/App.tsx

- CoreGate · type · L23-L26 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L32-L67 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L39-L54 — check = async ()
- App · function · L70-L113 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
