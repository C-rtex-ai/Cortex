# Contributing to Cortex

Thank you for considering a contribution. Cortex is a Windows desktop app built on a Rust core and a React UI. Agents run only on Windows; the rest of the workspace compiles elsewhere, but no agent can start there.

For a large change, open an issue first so the scope can be agreed before you write code.

## Read first

- [docs/development.md](docs/development.md): components, layering rules, lifecycle and tests.
- [docs/installation.md](docs/installation.md): prerequisites and the exact build commands.
- [docs/adr/](docs/adr/): design decisions. The ADRs are written in Portuguese.

Layering rules, enforced by `cargo test -p cortex-bootstrap --test architecture`:

```text
cortex-desktop ──► cortex-application, cortex-bootstrap
cortex-mcp ──────► cortex-application
cortex-bootstrap ► domain, application, infrastructure, mcp and the runtime adapters
cortex-application, cortex-infrastructure, cortex-runtime-* ──► cortex-domain only
cortex-domain ───► nothing in Cortex
```

Only the `cortex-runtime-*` crates may contain CLI-specific executables, flags or protocol strings. The architecture test fails otherwise.

## Requirements

- Windows 11 x64 (see [docs/installation.md](docs/installation.md) for the supported systems).
- Rust 1.89 or newer with the MSVC toolchain, and the Visual Studio Build Tools (C++ workload).
- Node.js `^20.19.0` or `>=22.12.0` to build the UI. `npm test` needs `^22.22.2`, `^24.15.0` or `>=26.0.0`.
- Microsoft Edge WebView2 runtime.

## Setup and checks

Build the UI first. The Tauri host embeds `apps/desktop/ui/dist`, and the desktop crate's tests need it.

```powershell
cd apps\desktop\ui
npm ci
npm run typecheck
npm test
npm run build
cd ..\..\..
cargo test --workspace --locked
```

To run the app from source, use `Start.bat` or `cargo run -p cortex-desktop` after `npm run build`.

Some tests are `#[ignore]`d because they need a signed-in agent CLI on the machine. Their commands are in [docs/development.md](docs/development.md).

Continuous integration (`.github/workflows/`):

- `checks.yml`: UI typecheck, tests and build, then `cargo test --workspace --locked`, on pull requests and on pushes to `main`.
- `dependency-audit.yml`: `cargo audit` and `npm audit --audit-level=high`.
- `windows-installer.yml`: builds the installer on a `v*.*.*` tag or manually.

CI does **not** yet enforce `cargo fmt --check` or `cargo clippy`. The current tree does not pass `cargo fmt --check`, so do not reformat files you did not change. Format the files your pull request touches with `rustfmt`.

## Dependencies

- Justify every new dependency in the pull request. Prefer the standard library and existing workspace dependencies.
- Check its licence. The current dependency set is permissive (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode), plus MPL-2.0 for five Cargo crates and some npm packages. Tell us if you add a licence outside that set.
- Keep lockfiles (`Cargo.lock`, `package-lock.json`) in sync. CI uses `--locked`.

## Commits and pull requests

- Use short, conventional-style subjects. The history uses forms such as `feat(ui): ...`, `fix(landing): ...` and `chore: ...`.
- One concern per pull request. Describe what changed and why, and link the issue.
- Add or update tests for behaviour changes. Keep the layering rules intact.
- Use the pull request template and tick what you ran.

## Licence

The repository does not yet contain a `LICENSE` file, and the project licence has not been published. Do not assume a licence until one is added to the repository. The software licence does not grant rights to the Cortex name or logo; see [TRADEMARK.md](TRADEMARK.md).

## Conduct, security and support

- Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- Security vulnerabilities: do not open a public issue. Follow [SECURITY.md](SECURITY.md).
- Questions and help: [SUPPORT.md](SUPPORT.md).
