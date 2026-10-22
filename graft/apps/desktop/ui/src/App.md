# apps/desktop/ui/src/App.tsx

- CoreGate · type · L21-L24 — type CoreGate = | { kind: "loading"; phase: CoreStatusDto["phase"] } | { kind: "ready"; status: CoreStatusDto } | { kind: "failed"; error: ErrorDto };
- useCoreGate · function · L30-L65 — function useCoreGate(client: CortexClient): [CoreGate, () => void]
- check · function · L37-L52 — check = async ()
- App · function · L68-L103 — function App({ client, desktopWindow }: { client: CortexClient; desktopWindow?: DesktopWindow })
