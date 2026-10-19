# Cortex landing page

Static public page for Cortex (HTML, CSS and a little JS; built with Vite). Decision record: [ADR 0007](../../docs/adr/0007-landing-page.md).

```bash
npm install
npm run dev      # http://localhost:5173
npm run build    # output in dist/
npm run preview  # serves dist/
```

- Tokens, fonts' CSS and the logo are imported from `../desktop/ui/src` through the `@cortex-ui` alias (see `vite.config.js`). Do not copy them.
- Hosting is not configured in this repository. Production (`https://cortex-ai.pntr.dev`) must serve the docs build (`apps/docs`) under `/docs/`: the page, the FAQ and the beta download panel link there.
- Content rule: every claim about the product must be provable in the repository (code, tests, `docs/reference.md`, ADRs), and the "Before you install" section (`#status`) is dated. Do not hard-code the installer version or the number of beta places outside that dated section: the form reads both from the beta API (`src/page.test.js` checks this). Update `index.html` and the screenshots when the product state changes. Positioning, audience and the competitor snapshot behind the copy are in `../../.agents/product-marketing.md`.
- The recorded run (`#run`, the hand-off board and its two disclosures) is backed by `evidence/`: `run-2026-10-13.json` (the objective request, attempt times, dispatcher log lines and results) and `example-project/` (the small service the agents analysed). The bar positions are percentages of a 22 s axis (`timeline_derivation` in the JSON). Update both if the run is recorded again.
- Screenshots live in `public/shots/` (not `src/assets/`), so the "open the full-size image" link keeps working after the build. They are captures of the real desktop app running an example project: run `cortex-desktop` with an isolated `CORTEX_DATA_DIR` and `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`, then capture over CDP (`Page.captureScreenshot`, 1280×800, device scale 1 and 2, WebP). Keep user names, account plans and usage warnings out of the frame. `public/og.png` is a 1200×630 composition of the headline and the Orchestrator screenshot, rendered with Edge headless from a temporary HTML file.
- `npm test` runs the beta tests and `src/page.test.js` (the elements `beta.js` needs, in-page anchors, links to `/docs/` pages and `public/` files, image dimensions and alt text).

## Beta registration and download

- The `#beta` section (`src/beta.js`, tests in `src/beta.test.js`) talks only to the Supabase Edge Function `beta` (`supabase/functions/beta`, `npm run test:functions`), which calls the `public.beta_*` SQL functions (`supabase/migrations`, SQL tests in `supabase/tests`, run as one statement on the project). Only a verified tester holds an access token; `POST /download` answers a 120 s signed URL of the private bucket `beta-installers`. The page never sees the bucket, the object path or any key.
- `POST /access` also answers the published installer's version, file name, size and SHA-256, which the download panel shows. Decisions: [ADR 0015](../../docs/adr/0015-instalador-beta-e-configuracao-de-agentes.md).

### Publishing a beta installer

1. Build it: `npm run installer` in `apps/desktop/ui` (or take the artifact of the "Windows installer" workflow) and check it as `docs/release.md` says.
2. `npm run installer:metadata -- ../../target/release/bundle/nsis/Cortex_<version>_x64-setup.exe` prints the file's size, SHA-256, the `object` path and the `sql` to run (tests: `npm run test:scripts`).
3. In the Supabase dashboard (project CortexBETA), Storage → `beta-installers`: upload the file at that `object` path (`windows/x64/<version>/Cortex_<version>_x64-setup.exe`). A file uploaded to the bucket root also works, under its own name; then pass just `Cortex_<version>_x64-setup.exe` as the object in the next step (0.2.0 was published that way).
4. Run the printed `select public.beta_publish_installer(...)` in the SQL editor. It refuses an object that is not in the bucket and takes the size from storage; the page then offers that file to verified testers, with no page deploy. `select public.beta_unpublish_installer('cortex-beta')` withdraws it (the file stays in the bucket).
5. Add the release's size and SHA-256 to `docs/releases.md`.
