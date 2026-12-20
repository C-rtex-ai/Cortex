# Cortex desktop UI

React 19 + TypeScript + Vite front end of the Tauri 2 desktop app. The
host is in `../src-tauri`; it embeds this package's `dist/` at compile
time (`frontendDist: ../ui/dist`), so build the UI before compiling
`cortex-desktop`, or Cargo refuses.

```bash
npm ci            # Node ^22.22.2, ^24.15.0 or >=26 (see engines)
npm run typecheck # tsc --noEmit
npm test          # vitest run (jsdom, against src/test/fakeCore.ts)
npm run build     # typecheck, then vite build into dist/
```

`npm run dev` starts only Vite and is not a way to use the app: the UI
reaches the Core solely through Tauri IPC and there is no browser
fallback. To run Cortex, use `Start.bat` at the repository root (it
builds the UI and the host), or `cargo run -p cortex-desktop` once
`dist/` exists. UI work is checked with Vitest and by running the host.

Boundaries, enforced by `src/test/architecture.test.ts`: only
`src/api/tauriClient.ts` may import `@tauri-apps/api`, and no file may
import from outside this package. Note the reverse dependency:
`apps/docs` imports `src/styles/tokens.css` and `src/assets/logo.png`
through its `@cortex-ui` alias, so changing them also changes the
published documentation site.

`npm run installer` builds the NSIS installer (`tauri build` from
`apps/desktop`); versioning, signing and validation are in
[docs/release.md](../../../docs/release.md). Prerequisites and the full
build/run/test table are in
[docs/development.md](../../../docs/development.md).
