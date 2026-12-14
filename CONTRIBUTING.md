# Contributing to Cortex

Thanks for your interest in Cortex. This is a small, solo-maintained
project, so please read this before opening a pull request.

## License

Cortex is source-available under the
[PolyForm Noncommercial License 1.0.0](LICENSE). You may clone, study,
use and modify it for noncommercial purposes. Commercial use requires a
separate license from the author.

By submitting a contribution, you agree that your contribution is
licensed under the same terms, and that the author may also use it
under other licenses (including commercial ones).

## Before you start

- Open an issue first for anything beyond a small fix, so we can agree
  on the approach before you spend time on it.
- Check [Planning/TODO.md](Planning/TODO.md) and the ADRs in
  [docs/adr/](docs/adr/) — many design decisions are already recorded
  there, including things that were deliberately not built.
- Cortex is Windows-only. The workspace compiles elsewhere with stubs,
  but agents cannot start outside Windows.

## Development

Prerequisites and build steps are in
[docs/development.md](docs/development.md). In short: Rust 1.89+ with
the Tauri 2 Windows prerequisites, and Node.js with npm for the UI.

Before opening a pull request, make sure these pass:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --exclude cortex-desktop
```

And in `apps/desktop/ui`:

```sh
npm run typecheck
npm test
```

## Pull requests

- Keep changes small and focused; one topic per pull request.
- Explain what changed and why, and how you tested it.
- Do not commit secrets, tokens, or personal data. If you find any in
  the repository, report it privately — see [SECURITY.md](SECURITY.md).
