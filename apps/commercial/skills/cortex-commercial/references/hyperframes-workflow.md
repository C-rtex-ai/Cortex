# Engine Selection: Remotion vs HyperFrames (+ GSAP)

The existing project in `../../../` is Remotion 4 (`@remotion/cli`, `@remotion/media`) with `gsap` as a dependency. HyperFrames skills (`hyperframes`, `hyperframes-cli`, `hyperframes-registry`, `media-use`, `remotion-to-hyperframes`, `slideshow`, `figma`) are recorded in `../../../skills-lock.json`. Their own `SKILL.md` files are authoritative for commands and syntax; **read the relevant one before use and do not guess flags.** If a skill is not installed in the current agent, install it per `skills-lock.json` (source `heygen-com/hyperframes`) or fall back to the Remotion path.

## Decision matrix
| Situation | Use |
|---|---|
| Extend or reuse an existing Cortex film, components, fonts, audio scripts | **Remotion** in `../../../src/<new-dir>/` |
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

## Shared rules
- New composition id, new directory; do not modify existing compositions.
- Same brand tokens and assets regardless of engine (`brand.md`, `asset-library.md`).
- Deterministic render: no network fetches at render time, fonts self-hosted.
- Output spec identical: 1080x1920, 30 fps, H.264 + AAC, to `../../../out/`.
