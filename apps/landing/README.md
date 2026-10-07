# Cortex landing page

Static public page for Cortex (HTML, CSS and a little JS; built with Vite). Decision record: [ADR 0007](../../docs/adr/0007-landing-page.md).

```bash
npm install
npm run dev      # http://localhost:5173
npm run build    # output in dist/
npm run preview  # serves dist/
```

- Tokens, fonts' CSS and the logo are imported from `../desktop/ui/src` through the `@cortex-ui` alias (see `vite.config.js`). Do not copy them.
- Vercel: Root Directory `apps/landing`, with "Include source files outside of the Root Directory" enabled.
- Content rule: every claim about the product must be provable in the repository and labelled Available, In progress or Planned. Update `index.html` and the screenshots in `src/assets` when the product state changes.
