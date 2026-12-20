# Contributing to Cortex

Thanks for your interest in Cortex. This is a small, solo-maintained
project, so please read this before opening a pull request. By
participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Cortex is open source under the
[GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only). You may
clone, study, use, modify and redistribute it, including commercially,
provided derivatives remain open source under the same license and the
copyright and license notices are preserved.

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
the Tauri 2 Windows prerequisites, and Node.js with npm for the UI
(the UI and landing tests need Node `^22.22.2`, `^24.15.0` or
`>=26.0.0`; each `package.json` declares its range in `engines`).

The repository also carries the maintainer's graft setup
(`.mcp.json`, the hooks in `.claude/settings.json`, the skill in
`.claude/skills/graft/` and the index in `graft/`). Graft is
optional: it is not a prerequisite to build, test or contribute,
and nothing in the validation below needs it. If you do not have
the `graft` command installed, decline the project MCP server
when your agent asks and search the code the usual way.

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

If your change touches `apps/landing`, also run there:

```sh
npm test
npm run test:functions
npm run test:scripts
npm run build
```

If it touches `apps/docs` or the Markdown it renders (`README.md`,
`docs/*.md`), also run in `apps/docs`:

```sh
npm run build
npm run check
```

## Pull requests

- Keep changes small and focused; one topic per pull request.
- Explain what changed and why, and how you tested it.
- Do not commit secrets, tokens, or personal data. If you find any in
  the repository, report it privately — see [SECURITY.md](SECURITY.md).
