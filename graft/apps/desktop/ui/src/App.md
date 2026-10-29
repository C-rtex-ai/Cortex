# apps/desktop/ui/src/App.tsx

- CoreGate · type · L22-L25 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L31-L66 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L38-L53 — check = async ()
- App · function · L69-L106 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
