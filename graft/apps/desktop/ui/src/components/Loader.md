# apps/desktop/ui/src/components/Loader.tsx

- LoaderState · type · L12-L15 — type LoaderState = | { kind: "loading"; note?: string } | { kind: "ready" } | { kind: "failed"; error: ErrorDto };
- Loader · function · L17-L56 — function Loader({ state }: { state: LoaderState })
