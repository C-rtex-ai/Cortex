# Brand

Source of truth for tokens: `apps/commercial/src/theme.ts` and `apps/commercial/src/v3/theme.ts`. Copy values from there; do not re-guess them.

## Identity
- Name: **Cortex** (product), **Cortex AI** (brand lockup). Tagline used in prior films: **NOT ANOTHER AI.** / **INTELLIGENCE, ORCHESTRATED.**
- Positioning (from README): a desktop app that runs AI coding-agent CLIs as managed agents and controls them from one window. Cortex orchestrates agents; it is not itself a model and not a new coding agent.
- Logo: `public/img/logo.png` (1024x1024, white mark). Use unmodified as an image layer: no recolour, no stretch, no effects on the mark.

## Palette (`src/theme.ts`)
| Token | Value |
|---|---|
| bg | `#0D0F0E` |
| surface | `#151816` |
| elevated | `#1C201D` |
| border | `#2A2E2B` |
| text | `#F2F3F2` |
| textSecondary | `#A5AAA6` |
| primary | `#315C46` |
| healthy | `#5E9E7A` |
| failure | `#CF7B73` |

Dark, neutral, green accent used sparingly for "healthy/running" semantics; red-ish only for failure. No gradients-as-decoration, no neon, no purple "AI glow".

## Type
Self-hosted in `public/fonts/`: Inter (400/500/600), JetBrains Mono (400/500), Space Grotesk 700, Archivo Black. Previous films: V1 Inter, V2 Archivo Black caps, V3 Space Grotesk 700 mixed case. Pick one display face per film; mono for labels and UI text.

## Voice
Plain, concrete, engineer-to-engineer. Short declaratives. Show the mechanism instead of adjectives. Avoid: "revolutionary", "game-changing", "supercharge", "10x", "unleash", "AI-powered". Do not name or mock competitors. Do not use provider logos.

## Truth boundaries (verify against README before use)
- Windows desktop only; Windows installer is unsigned.
- Runtimes: Claude Code, Codex, OpenCode. The window creates only Claude Code agents; others via MCP `create_agent`.
- Real screens: Agents, Tasks, Processes, MCP (plus Runtimes, Hooks and Behaviours read-only). Sidebar Context/Resources/Events/Tools are not functional: never show as features.
- Orchestrator: one instruction -> one Objective with one Task, taken by an eligible READY structured agent.
- MCP server on localhost, 31 tools.
- Structured agents cannot do anything needing approval.
- Re-read `README.md` "What it does today" and "Limitations" before every script; the product changes.
