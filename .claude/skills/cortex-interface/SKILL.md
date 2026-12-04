---
name: cortex-interface
description: Design and implement Cortex interfaces as a restrained, dense engineering tool. Use for Cortex UI, frontend, design systems, layouts, components, and visual reviews; preserve the approved neutral palette and reject generic AI-dashboard aesthetics.
---

# Cortex: Interface

Use this skill whenever designing, implementing, or reviewing the Cortex interface. Cortex is a reliable operating system for agents: technical, controlled, dense, and calm. It is not a chatbot skin, marketing page, or generic SaaS dashboard.

## Non-negotiable visual identity

The base is near-black gray and white. Dark forest green is the functional accent. Do not introduce amber, orange, purple, blue, neon green, gradients, glow, or color-washed backgrounds unless the user explicitly changes the design system.

| Token | Value | Use |
|---|---|---|
| Background | `#0D0F0E` | Application shell and deepest surfaces |
| Surface | `#151816` | Sidebar, panels, tool areas |
| Surface elevated | `#1C201D` | Menus, selected rows, focused regions |
| Border | `#2A2E2B` | Quiet separators and field boundaries |
| Text primary | `#F2F3F2` | Headings, labels, important values |
| Text secondary | `#A5AAA6` | Supporting copy and metadata |
| Text disabled | `#686D69` | Disabled controls and inactive hints |
| Primary | `#315C46` | Main actions and selected controls |
| Primary hover | `#3B7055` | Hover and active feedback |
| Primary text | `#F3F6F4` | Text on primary controls |

Use green with restraint. It means action, selection, or healthy operation; it is not decoration. Semantic colors may be added only when their meaning requires it: muted green for healthy/running, muted amber for attention, and muted red for failure. Keep them low-saturation and never neon.

## Design principles

- Prefer hierarchy, alignment, and whitespace over decoration.
- Show the important state immediately: selected item, running process, error, pending action, or empty state.
- Make the core workflow simple: inspect agents, start a task, observe execution, review context, and recover from failure.
- Allow advanced surfaces to be dense in v1.5+, but keep grouping and navigation legible.
- Use plain, specific language. Every label should help the operator decide or act.
- Prefer persistent structure over modal interruption. Use dialogs for destructive confirmation, credentials, or genuinely focused tasks.
- Use one visual language for code, logs, process state, and configuration.

## Layout model

The default desktop composition has three zones:

1. **Sidebar:** stable navigation and system status.
2. **Workspace:** the primary task surface; it gets most of the width.
3. **Inspector:** contextual details, configuration, events, or execution state.

The sidebar should be narrow and quiet. Group navigation into meaningful sections such as Core and System; do not create a menu item for every feature. The workspace should have one clear title and one dominant task. The inspector should appear when context is useful, not as a permanent wall of cards.

Use a 12-column grid for complex workspaces. Use an 8px base spacing unit with these common steps: 4, 8, 12, 16, 24, 32, 48. Keep repeated controls aligned. Avoid arbitrary gaps and avoid filling empty space with decorative panels.

Recommended desktop proportions:

- Sidebar: 224–264px.
- Inspector: 280–360px when open.
- Workspace minimum: 640px.
- Page padding: 24px on desktop, 16px on compact layouts.

Responsive behavior should collapse the inspector before the sidebar, preserve the primary action, and keep tables/logs horizontally usable instead of shrinking text to illegibility.

## Typography

Use a neutral sans-serif UI font already available in the product. Use a readable monospace font only for code, IDs, commands, timestamps, logs, and quantitative telemetry.

- Body: 14px, line height 20px.
- Secondary metadata: 12px, line height 16px.
- Page title: 20–24px, semibold.
- Section title: 13–15px, semibold.
- Data value: 14–16px; use larger values only when the value is the task.
- Avoid oversized hero text, all-caps paragraphs, and decorative typographic treatments.

Use sentence case. Keep headings short. Do not write explanatory walls of text inside the product. Put detail behind an inspector, disclosure, documentation link, or contextual tooltip when appropriate.

## Components

### Buttons

- Primary: `#315C46`, `#F3F6F4` text; use for the single dominant action.
- Hover: `#3B7055`.
- Secondary: transparent or `#1C201D` with a `#2A2E2B` border.
- Destructive: neutral by default; use muted red only for a destructive action or its error state.
- Keep labels verb-first and concise: `Add agent`, `Run task`, `Save`, `Stop`.
- Do not use pill-shaped buttons unless the control is genuinely a compact status/filter token.
- Do not add icons merely to make a button look richer. If an icon is needed, use one familiar, consistent icon and pair it with text for consequential actions.

### Navigation and rows

Use quiet rows with clear hover and selected states. A selected row may use `#1C201D`, a slim green indicator, or a restrained green tint; do not create a glowing selection. Keep row heights consistent, normally 32–40px depending on density.

### Panels and cards

Use panels when they represent a real boundary: a log stream, configuration scope, table, inspector, or independent execution surface. Prefer one composed workspace over a grid of floating cards. Do not put every metric, sentence, or button in its own bordered rectangle.

### Tables, logs, and code

Align columns, expose useful status, and make timestamps and identifiers scannable. Use monospace selectively. Logs should feel like an operational stream, not a decorative terminal mockup. Provide copy, filter, pause, and follow controls only when they support the task.

### States

Every meaningful component needs intentional states: default, hover, focus-visible, selected, disabled, loading, empty, success, warning, and error where applicable. State must be communicated by text, position, or control behavior as well as color. Never rely on color alone.

- Healthy/running: muted green and explicit labels such as `Running` or `Ready`.
- Idle: neutral gray and `Idle`.
- Attention: muted amber and a clear next action.
- Failure: muted red and a useful explanation plus recovery action.
- Loading: stable layout with restrained progress indication; do not use a page-wide shimmer wall.
- Empty: one short explanation and one obvious next action; never filler copy.

## Logo and marks

The Cortex mark should be geometric, restrained, and legible at small sizes. Favor a simple abstract core, aperture, or interlocking form that suggests coordination and structure. Use monochrome white by default; use dark green only for active/selected contexts. Avoid brains, glowing neural networks, robot heads, circuit-board clichés, gradients, 3D effects, and intricate symbols that disappear at 16–24px.

The wordmark is `CORTEX` in a clean, compact wordmark treatment. Do not add a slogan to the application shell. The logo must work without an icon, and the icon must work without the wordmark.

## Version density

### v1: core

Keep the main path calm and discoverable. Prioritize Agents, Tasks, Context, execution status, and the system readiness indicator. Use a small number of navigation groups, one primary action per workspace, and only the inspector fields needed for the current task.

### v1.5+

Add power through progressive disclosure: process trees, resources, events, MCP connections, policies, routing, traces, and automation. These surfaces may be denser and more technical, but they must retain consistent tokens, aligned columns, explicit state labels, and a clear way back to the core workflow. Complexity belongs in information architecture and inspectors, not in decoration.

## Explicit anti-AI-slop rules

Reject the design or implementation if it includes any of these without a specific functional reason:

- Gradient backgrounds, gradient text, glow, bloom, or neon accents.
- Purple/blue “AI” color schemes, amber branding, or random accent colors.
- Glassmorphism, frosted panels, translucent blobs, blurred backgrounds, or excessive backdrop blur.
- Large marketing copy, vague claims, motivational text, or paragraphs explaining obvious controls.
- Emoji in navigation, buttons, status, headings, or empty states.
- Decorative symbols, ASCII ornaments, random stars, sparkles, arrows, badges, or icons with no clear meaning.
- A dashboard made from many identical cards, metric tiles, floating rectangles, or nested bordered containers.
- Hero sections, “AI-powered” labels, chat bubbles, fake terminal decoration, or generic SaaS landing-page patterns inside the product.
- Excessive rounded corners (pills, radii above 12px), oversized shadows, or visual noise used to imply polish. Square controls are not the goal either: buttons, inputs, selects and text boxes use `--radius-sm` (6px), panels, cards, dialogs and chat bubbles `--radius-md` (8px), in every theme (the user asked for it on 2026-12-02).
- Unexplained abbreviations, invented jargon, or labels that do not map to a user action or system state.

When a visual element is proposed, ask: does it improve navigation, hierarchy, state recognition, or action feedback? If not, remove it.

## Implementation rules

1. Inspect the existing codebase and reuse its primitives, tokens, typography, and icon system before creating new ones.
2. Centralize the palette as design tokens or CSS variables; do not scatter hex values through components.
3. Build the structural shell first: background, navigation, workspace, inspector, and responsive behavior.
4. Implement real states before polishing: empty, loading, error, selected, disabled, and success.
5. Use semantic HTML, keyboard navigation, visible focus, sufficient contrast, and labels for controls.
6. Keep copy short and operational. Prefer `No agents yet. Add an agent.` over a paragraph of onboarding prose.
7. Validate the result at normal and high density. Check that adding features does not turn the core screen into a card wall.

## Review checklist

Before accepting a Cortex interface, verify:

- The approved colors are used consistently and green is reserved for meaningful action or health.
- The first screen makes the primary task and current system state obvious.
- Sidebar, workspace, and inspector have distinct responsibilities.
- Typography is compact, readable, and sentence case.
- Spacing follows a consistent rhythm and controls align.
- Every interactive control has hover, focus, disabled, and relevant feedback states.
- Empty, loading, warning, and error states include a concise next action.
- No gradients, glow, glassmorphism, emoji, decorative symbols, or unexplained color are present.
- Panels exist for functional grouping rather than decoration.
- v1 remains calm; advanced density is isolated behind progressive disclosure.
- The interface still looks like engineering infrastructure when all decorative styling is removed.

## Examples

Good:

```text
AGENTS                                      CORE READY

  + Add agent                               Agents
                                             3 configured · 1 running
  CORE                                       ┌──────────────────────────┐
    Agents                                   │ Cortex Planner   Running │
    Tasks                                    │ Last task  2 min ago     │
    Context                                  └──────────────────────────┘
  SYSTEM
    Processes                                Inspector
    Events                                   Status     Running
                                             Model      ...
```

Bad:

```text
✨ Unlock the power of AI ✨

┌────────┐ ┌────────┐ ┌────────┐
│ 42     │ │ 98.4%  │ │ AI     │
│ tokens │ │ magic  │ │ active │
└────────┘ └────────┘ └────────┘
```

The first example gives the operator navigation, state, a real object, and contextual detail. The second uses inflated copy, decorative emoji, unexplained metrics, and a generic card dashboard; reject it.
