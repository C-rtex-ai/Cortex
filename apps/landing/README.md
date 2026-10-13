# Cortex landing page

Static public page for Cortex (HTML, CSS and a little JS; built with Vite). Decision record: [ADR 0007](../../docs/adr/0007-landing-page.md).

```bash
npm install
npm run dev      # http://localhost:5173
npm run build    # output in dist/
npm run preview  # serves dist/
```

- Tokens, fonts' CSS and the logo are imported from `../desktop/ui/src` through the `@cortex-ui` alias (see `vite.config.js`). Do not copy them.
- Vercel: `vercel.json` at the repo root defines this as service `landing` (Services mode); keep the project Root Directory at the repo root. See ADR 0007.
- Content rule: every claim about the product must be provable in the repository and labelled Available, Known limit or Planned. Update `index.html` and the screenshots when the product state changes.
- The "A real run" section is backed by `evidence/`: `run-2026-10-13.json` (the objective request, attempt times, dispatcher log lines and results) and `example-project/` (the small service the agents analysed). Update both if the run is recorded again.
- Screenshots live in `public/shots/` (not `src/assets/`), so the "open at full size" links keep working after the build. They are captures of the real desktop app running an example project: run `cortex-desktop` with an isolated `CORTEX_DATA_DIR` and `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`, then capture over CDP (`Page.captureScreenshot`, 1280×800, device scale 1 and 2, WebP). Keep user names, account plans and usage warnings out of the frame. The figure markers in `index.html` are percentages of the 1280×800 image; move them if the screenshot changes.
