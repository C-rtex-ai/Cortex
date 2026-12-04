## What and why

<!-- What changed, and the reason. Link the issue: Closes #… -->

## How it was checked

- [ ] `cargo test --workspace --locked` passes (after `npm run build` in `apps/desktop/ui`)
- [ ] `npm run typecheck` and `npm test` pass in `apps/desktop/ui`, if the UI changed
- [ ] Files I changed are formatted with `rustfmt`, and I did not reformat unrelated files
- [ ] Tests were added or updated for the behaviour I changed
- [ ] Layering rules still hold (`cargo test -p cortex-bootstrap --test architecture`)

## Other checks

- [ ] No credentials, tokens, personal paths or private hosts in the diff
- [ ] New dependencies are justified and their licences are compatible (see CONTRIBUTING.md)
- [ ] Documentation under `docs/` or `README.md` updated, if behaviour changed

## Notes for the reviewer

<!-- Anything that needs attention, trade-offs, or what you did not test (for example, a real CLI sign-in). -->
