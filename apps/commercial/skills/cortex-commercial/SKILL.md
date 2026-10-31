---
name: cortex-commercial
description: Create short, viral, brand-accurate commercial videos for Cortex AI (vertical social ads, product demos, feature announcements). Covers brief, script, ElevenLabs narration (API key or MCP connector) with Edge TTS as last-resort fallback, motion design, rendering and marketing QA. Use when asked to plan, script, narrate, build or review a Cortex commercial.
---

# Cortex Commercial

Produce a Cortex AI commercial from brief to approved render. This skill is plain Markdown plus one stdlib script; any agent that can read files and run shell commands can follow it. All paths are relative to this directory (`apps/commercial/skills/cortex-commercial/`); the video project is `../../` (`apps/commercial`).

## Non-negotiable rules

1. **Never invent Cortex features, capabilities, numbers, quotes, customers or integrations.** Every claim must trace to `README.md`, `docs/`, or the product UI source. Cite the source in the script's claim table (see `references/scriptwriting.md`).
2. **Never show UI that does not exist.** Inert sidebar items, stale screenshots and mock controls are off limits unless labelled as graphic devices. See `references/asset-library.md`.
3. **Narration: ElevenLabs first (API key via `scripts/narrate.py`, or an ElevenLabs MCP connector when no key is set), Edge TTS only as the last-resort fallback.** See `references/narration.md`.
4. **Preserve existing assets and compositions.** Never edit or delete files in `public/`, `src/Commercial.tsx`, `src/v2/`, `src/v3/` etc. New work gets a new directory and a new composition id.
5. **No secrets in files.** API keys come from environment variables only.
6. **Approval gate: marketing QA score >= 85/100** (`references/quality-control.md`).
7. **Audio last, after the user approves the silent cut.** Build and render a captioned film without audio first, show it, and wait for approval. Only then generate narration and score (it spends credits and fixes the timing). Do not generate audio earlier unless the user explicitly asks.

## Workflow

| Step | Do | Read | Output |
|---|---|---|---|
| 1. Brief | Fix goal, format, length, audience, single message, CTA. Ask the user only if the message or CTA is ambiguous. | `references/viral-strategy.md`, `templates/` | `brief` block |
| 2. Facts | List the product facts you may use; mark limitations you must not contradict. | `references/brand.md`, `references/asset-library.md` | claim table |
| 3. Script | Hook in the first 2 s, one idea, locked copy deck. | `references/scriptwriting.md` | `PRODUCTION-<name>.md` |
| 4. Build | Pick the engine, build scenes with brand tokens. Caption cues are data, timed at 2.5 words/s until audio exists. Render a **silent captioned cut**. | `references/motion-design.md`, `references/hyperframes-workflow.md` | new composition, silent mp4 in `out/` |
| 5. Review | Pass 1 of QA (no audio areas). Extract frames, show the cut and the weakest areas. **Wait for the user's approval.** | `references/quality-control.md` | approval, or a change list |
| 6. Narration | Only after approval: generate per-beat audio and score, measure, re-time the cues, mix, re-render. | `references/narration.md` | audio in `public/audio/`, final render |
| 7. QA | Pass 2: full score, fix, re-score. Check audio. | `references/quality-control.md` | QA report, score >= 85 |
| 8. Deliver | Report path, specs, score, open issues. | - | mp4 in `out/` |

Start from the closest template in `templates/` and copy it into the production doc rather than writing from blank.

## Layout

```
SKILL.md
references/   brand, viral-strategy, scriptwriting, narration, motion-design,
              hyperframes-workflow, asset-library, quality-control
templates/    vertical-commercial, product-demo, feature-announcement
scripts/      narrate.py   (ElevenLabs API -> Edge TTS fallback, stdlib only;
              the connector route is driven by the agent, see references/narration.md)
```
