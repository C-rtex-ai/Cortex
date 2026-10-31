# Engine Selection: Remotion vs HyperFrames (+ GSAP)

The existing project in `apps/commercial/` is Remotion 4 (`@remotion/cli`, `@remotion/media`) with `gsap` as a dependency. HyperFrames skills (`hyperframes`, `hyperframes-cli`, `hyperframes-registry`, `media-use`, `remotion-to-hyperframes`, `slideshow`, `figma`) are recorded in `apps/commercial/skills-lock.json`. Their own `SKILL.md` files are authoritative for commands and syntax; **read the relevant one before use and do not guess flags.** If a skill is not installed in the current agent, install it per `skills-lock.json` (source `heygen-com/hyperframes`) or fall back to the Remotion path.

## Decision matrix
| Situation | Use |
|---|---|
| Extend or reuse an existing Cortex film, components, fonts, audio scripts | **Remotion** in `apps/commercial/src/<new-dir>/` |
| New HTML-first composition, DOM/CSS-driven scenes, quick iteration | **HyperFrames** (`hyperframes` skill: authoring) |
| Need to create/preview/lint/render/manage a HyperFrames project from the shell | `hyperframes-cli` skill |
| Reusable blocks/components for HyperFrames | `hyperframes-registry` skill |
| Complex timelines, staggers, sequenced UI choreography in the DOM | **GSAP** timelines (already installed: `gsap`) driven by the host engine's clock, never `requestAnimationFrame` wall time |
| Porting an old Remotion film to HyperFrames | `remotion-to-hyperframes` skill |
| Images/video/audio asset handling | `media-use` skill |
| Static slide-style sequence | `slideshow` skill |
| Design sourced from Figma | `figma` skill |

When two fit, choose the one that needs the least new tooling; prefer Remotion if unsure, because the project, fonts, scripts and render pipeline already exist.

## GSAP rules (any engine)
- Build a single paused timeline, seek it by frame/time (`tl.time(frame / fps)`); no autoplay, no real-time tweens, no randomness without a seed - renders must be deterministic.
- Use brand easings (map `ease.arrive` etc. to `cubic-bezier` or custom ease) so motion matches Remotion films.

## Cloud rendering (verified)
HyperFrames renders in a headless Linux container (Node 22, ffmpeg, Chromium). A 10 s 1080x1920 draft rendered in ~11 s. Requirements learned:
- `HYPERFRAMES_NO_TELEMETRY=1`; point the renderer at the system Chromium if it does not find one (`PUPPETEER_EXECUTABLE_PATH=<chromium path>`).
- **No CDN scripts.** Page requests to CDNs (e.g. the GSAP `<script>` in the default template) can be blocked and the render then fails with `sub_timeline_script_failure`. Vendor GSAP locally (`npm pack gsap@<version>`, copy `dist/gsap.min.js` to `vendor/`) and reference it by relative path. Same for fonts and images.
- Use `-q draft` while iterating; switch quality only for the final render.

## Shared rules
- New composition id, new directory; do not modify existing compositions.
- Same brand tokens and assets regardless of engine (`brand.md`, `asset-library.md`).
- Deterministic render: no network fetches at render time, fonts self-hosted.
- Output spec identical: 1080x1920, 30 fps, H.264 + AAC, to `apps/commercial/out/`.
