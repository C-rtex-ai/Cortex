# Orca runtime analysis

## Initialization (FACT / INFERENCE)
- The `orca-cli` shim is installed by writing into a temp directory and renaming it into place (FACT, E10). Install is therefore atomic per file.
- Skills are pinned by a manifest with digests (FACT, E11). The installer can verify them.
- Activation handler not located (E14). Initialization path is UNRESOLVED.

## Process architecture
- Electron app. Mailbox logic runs in the host process that owns the SQLite DB (INFERENCE from E3 and the Electron bundle layout).
- A WSL relay process bridges agent hooks across the WSL boundary (FACT for file presence, E12).

## Dependencies
- SQLite (FACT, E7). Electron, Chromium (shipped `resources` and `libGLESv2.dll`, FACT from directory listing).
- Bundled `ripgrep` and `agent-browser` binaries (FACT from directory listing).

## Performance
- Delivery is capped at 50 rows per pass (FACT, E3). This is a batch limit, not a measured latency.
- No benchmarks were run. Latency and throughput are **not measured**.

## Not measured
Startup time, message latency, resource use, and simultaneous agent count. These require a live, authorized run, which was not performed.
