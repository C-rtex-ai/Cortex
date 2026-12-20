# Cortex documentation site

Static site served under `/docs/` on the landing's origin. This package
holds only the generator and the shell; the content lives elsewhere.

- Content source: the repository `README.md` and the Markdown files
  listed in `scripts/docs.config.mjs` (installation, user guide,
  reference, releases, development, release). Edit those, never the
  output: `scripts/generate.mjs` writes the pages and the search index
  to `generated/` (gitignored), and Vite bundles them into `dist/`.
  Any other Markdown file in `docs/` stays off the site.
- `src/` is the shell (styles, navigation, search), reusing the desktop
  UI's tokens, fonts and logo through the `@cortex-ui` alias in
  `vite.config.js` — imported, never copied.

```bash
npm install   # Node ^20.19.0 or >=22.12.0 (see engines in package.json)
npm run dev   # generate, then Vite dev server
npm run build # generate, then bundle into dist/
npm run check # validate dist/: local links and anchors resolve, no
              # .md links left, nothing loads from outside, search
              # index points at real pages and anchors
```

Run `npm run build && npm run check` after touching this package or any
published Markdown; no workflow runs it on pull requests. Deployment is
not done from here: the landing build (`apps/landing/scripts/build-docs.mjs`)
installs and builds this package and copies `dist/` into the landing's
`dist/docs`, so page and docs share one origin. See ADR 0013 and
`apps/landing/README.md`.
