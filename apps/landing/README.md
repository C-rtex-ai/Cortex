# Cortex landing page

Static public page for Cortex, built with Vite. `index.html` is a design export: its runtime (`public/support.js`) loads React and Babel from unpkg in the browser. Decision record: [ADR 0007](../../docs/adr/0007-landing-page.md).

```bash
npm install            # Node ^22.22.2, ^24.15.0 or >=26 (see engines)
npm run dev            # http://localhost:5173
npm test               # vitest: beta form logic (src/beta.test.js)
npm run test:functions # node --test: beta Edge Function handler
npm run test:scripts   # node --test: installer-metadata script
npm run build          # vite build + docs site into dist/ (dist/docs)
npm run preview        # serves dist/
```

Run the three test commands and `npm run build` after touching this
package; no workflow runs them on pull requests.

- `index.html` and the files it loads (`public/support.js`, `public/beta/`, `public/assets/`, `public/shots/`) come from the design export; replace them as one set.
- `public/mobile.html` is the phone page: static HTML and CSS, no JavaScript, no scroll motion, no beta form. A script in `index.html`'s head sends viewports up to 767 px wide there; `/?desktop` opts out. Its copy comes from `index.html`, so the content rule below applies to both.
- Cloudflare Pages (the live host): root directory `apps/landing`, build command `npm run build`, output directory `dist`. `scripts/build-docs.mjs` installs and builds the documentation site (`apps/docs`, generated from the repo's `README.md` and `docs/`) into `dist/docs`, so the page and the docs share one origin under `/docs/`. The docs install their own dependencies during that build, so the host installs only the landing's. `public/_redirects` sends `/docs` to `/docs/` and serves the landing at `/home`. See ADR 0013.
- Content rule: every claim about the product must be provable in the repository and labelled Available, Known limit or Planned. Update `index.html` and the screenshots when the product state changes.
- The run replayed in the first scene ("Replay a run recorded in Cortex on 13 Oct 2026") is backed by `evidence/`: `run-2026-10-13.json` (the objective request, attempt times, dispatcher log lines and results) and `example-project/` (the small service the agents analysed). Update both if the run is recorded again.
- Screenshots live in `public/shots/` (not `src/assets/`), so the "open at full size" links keep working after the build. They are captures of the real desktop app running an example project: run `cortex-desktop` with an isolated `CORTEX_DATA_DIR` and `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`, then capture over CDP (`Page.captureScreenshot`, 1280×800, device scale 1 and 2, WebP). Keep user names, account plans and usage warnings out of the frame. The figure notes (`notes` in the `index.html` script) are x/y positions in the 1280×800 image; move them if the screenshot changes.

## Beta registration and download

- The `#beta` section runs `public/beta/beta.js`, which `src/beta.test.js` tests. The beta talks only to the Supabase Edge Function `beta` (`supabase/functions/beta`, `npm run test:functions`), which calls the `public.beta_*` SQL functions (`supabase/migrations`, SQL tests in `supabase/tests`, run as one statement on the project). Only a verified tester holds an access token; `POST /download` answers a 120 s signed URL of the private bucket `beta-installers`. The page never sees the bucket, the object path or any key.
- `POST /access` also answers the published installer's version, file name, size and SHA-256, which the download panel shows. Decisions: [ADR 0015](../../docs/adr/0015-instalador-beta-e-configuracao-de-agentes.md).

### Publishing a beta installer

1. Build it: `npm run installer` in `apps/desktop/ui` (or take the artifact of the "Windows installer" workflow) and check it as `docs/release.md` says.
2. `npm run installer:metadata -- ../../target/release/bundle/nsis/Cortex_<version>_x64-setup.exe` prints the file's size, SHA-256, the `object` path and the `sql` to run (tests: `npm run test:scripts`).
3. In the Supabase dashboard (project CortexBETA), Storage → `beta-installers`: upload the file at that `object` path (`windows/x64/<version>/Cortex_<version>_x64-setup.exe`). A file uploaded to the bucket root also works, under its own name; then pass just `Cortex_<version>_x64-setup.exe` as the object in the next step (0.2.0 was published that way).
4. Run the printed `select public.beta_publish_installer(...)` in the SQL editor. It refuses an object that is not in the bucket and takes the size from storage; the page then offers that file to verified testers, with no page deploy. `select public.beta_unpublish_installer('cortex-beta')` withdraws it (the file stays in the bucket).
5. Add the release's size and SHA-256 to `docs/releases.md`.
