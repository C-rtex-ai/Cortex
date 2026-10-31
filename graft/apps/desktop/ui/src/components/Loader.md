# apps/desktop/ui/src/components/Loader.tsx

- LoaderState · type · L14-L17 — type LoaderState = | { kind: "loading"; note?: string } | { kind: "ready" } | { kind: "failed"; error: ErrorDto };
- Loader · function · L23-L84 — function Loader({ state, onReset }: { state: LoaderState; onReset?: () => Promise<void> })
- reset · function · L43-L54 — reset = async ()
