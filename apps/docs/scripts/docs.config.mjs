// Which Markdown files become site pages, in navigation order.
//   source: path from the repository root
//   out:    file name at the output root (all pages are flat)
//   group:  navigation group; groups appear in order of first use
//   label:  navigation label; omitted means the page's H1
// A source that does not exist is left out with a warning. Only these pages are published: any other Markdown file in docs/ stays off the site.
// Public origin, used for canonical and Open Graph URLs; the docs are served under /docs/ (apps/landing/scripts/build-docs.mjs).
export const site = "https://cortex-ai.pntr.dev";
export const pages = [
  { source: "README.md", out: "index.html", group: "Get started", label: "Overview" },
  { source: "docs/installation.md", out: "installation.html", group: "Get started" },
  { source: "docs/user-guide.md", out: "user-guide.html", group: "Get started" },
  { source: "docs/reference.md", out: "reference.html", group: "Reference" },
  { source: "docs/releases.md", out: "releases.html", group: "Reference" },
  { source: "docs/development.md", out: "development.html", group: "Develop" },
  { source: "docs/release.md", out: "release.html", group: "Develop" },
];
