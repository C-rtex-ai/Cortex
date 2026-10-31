---
name: cortex-commercial
description: Create short, viral, brand-accurate commercial videos for Cortex AI (vertical social ads, product demos, feature announcements). Covers brief, script, ElevenLabs narration with Edge TTS fallback, motion design, rendering and marketing QA. Use when asked to plan, script, narrate, build or review a Cortex commercial.
---

# Cortex Commercial

Produce a Cortex AI commercial from brief to approved render. This skill is plain Markdown plus one stdlib script; any agent that can read files and run shell commands can follow it. Path convention: `references/`, `templates/` and `scripts/` are relative to this skill directory (`.claude/skills/cortex-commercial/`); every path starting with `apps/`, `docs/` or `README.md` is relative to the repository root. The video project is `apps/commercial/`. Run commands from the repository root unless a command starts with `cd`.

## Non-negotiable rules

1. **Never invent Cortex features, capabilities, numbers, quotes, customers or integrations.** Every claim must trace to `README.md`, `docs/`, or the product UI source. Cite the source in the script's claim table (see `references/scriptwriting.md`).
2. **Never show UI that does not exist.** Inert sidebar items, stale screenshots and mock controls are off limits unless labelled as graphic devices. See `references/asset-library.md`.
3. **Narration: ElevenLabs first, Edge TTS only as automatic fallback.** See `references/narration.md`.
4. **Preserve existing assets and compositions.** Never edit or delete files in `public/`, `src/Commercial.tsx`, `src/v2/`, `src/v3/` etc. New work gets a new directory and a new composition id.
5. **No secrets in files.** API keys come from environment variables only.
6. **Approval gate: marketing QA score >= 85/100** (`references/quality-control.md`).

## Workflow

| Step | Do | Read | Output |
|---|---|---|---|
| 1. Brief | Fix goal, format, length, audience, single message, CTA. Ask the user only if the message or CTA is ambiguous. | `references/viral-strategy.md`, `templates/` | `brief` block |
| 2. Facts | List the product facts you may use; mark limitations you must not contradict. | `references/brand.md`, `references/asset-library.md` | claim table |
| 3. Script | Hook in the first 2 s, one idea, locked copy deck. | `references/scriptwriting.md` | `PRODUCTION-<name>.md` |
| 4. Narration | Generate per-beat audio, check timing. | `references/narration.md` | audio in `public/audio/` |
| 5. Build | Pick the engine, build scenes with brand tokens. | `references/motion-design.md`, `references/hyperframes-workflow.md` | new composition |
| 6. QA | Score, fix, re-score. Extract frames, check audio. | `references/quality-control.md` | QA report, score >= 85 |
| 7. Deliver | Render, report path, specs, score, open issues. | - | mp4 in `out/` |

Start from the closest template in `templates/` and copy it into the production doc rather than writing from blank.

## Layout

```
SKILL.md
references/   brand, viral-strategy, scriptwriting, narration, motion-design,
              hyperframes-workflow, asset-library, quality-control
templates/    vertical-commercial, product-demo, feature-announcement,
              cloud-agent-prompt (copy-paste prompt for a cloud session)
scripts/      narrate.py   (ElevenLabs -> Edge TTS fallback, stdlib only)
```
