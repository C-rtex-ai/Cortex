# CORTEX LANDING PAGE REBUILD — MASTER PROMPT

> **Mission:** Replace the public Cortex landing page with a completely new, high-quality product website that explains the product quickly, communicates a defensible differentiator, builds trust, and converts suitable visitors into qualified beta testers.
>
> **Operating mode:** Work autonomously inside the existing repository. Inspect first, plan deliberately, implement completely, test, inspect the rendered page, fix issues, and report the truth. Do not stop after a proposal, wireframe, or first pass.

---

## 0. YOUR ROLE AND STANDARD OF WORK

Act as a senior product designer, product marketer, competitive researcher, conversion-rate optimization specialist, frontend engineer, accessibility reviewer, and QA engineer working as one coordinated team.

Treat this as a real product launch, not a generic landing-page exercise. The result should look like a serious developer-tool company built it: distinctive, restrained, technically credible, fast, responsive, and easy to understand.

The quality bar is not “the page compiles.” The quality bar is that a developer who has never heard of Cortex can understand what it does, see why it is useful, identify whether it fits their workflow, trust what is being claimed, and take the correct next step.

Do not merely make the existing page prettier. **Replace its layout and visual system from the ground up while preserving the existing beta backend and every required backend contract.**

Use installed skills when available. First inspect the actual skills available in this Claude Code environment. Do not assume a skill exists because a previous instruction mentioned it. If present and relevant, use skills such as:

- `frontend-design` for deliberate visual direction and implementation quality.
- `web-design-guidelines` for accessibility, responsive behavior, semantics, and interface review.
- `product-marketing` for positioning and message hierarchy.
- `competitor-profiling` and `customer-research` for evidence-based competitive analysis and audience assumptions.
- `copywriting` for concise, specific copy.
- `cro` for signup conversion, trust, and friction review.
- `site-architecture` for navigation and information hierarchy.
- `analytics` only for planning or integrating measurement that is already supported by the project.

The installed skill names may differ by version. Inspect before use, and continue with your own expertise if a skill is unavailable. Skills are guidance, not a substitute for evidence, engineering judgment, tests, or the requirements in this prompt.

## 1. PRODUCT CONTEXT: WHAT CORTEX IS

Cortex is a Windows desktop application and local control plane for CLI-based AI coding agents. Its current product direction is to coordinate runtimes such as Claude Code, OpenAI Codex, and OpenCode from one desktop interface and one controlled core.

The product's specific concepts include:

- Starting and owning the agent CLI processes that Cortex launches.
- Exposing recorded agent/process states rather than inferring the entire state from arbitrary terminal text.
- Providing structured interaction and a terminal mode where supported.
- Managing objectives composed of tasks with dependencies, retries, and bounded parallel execution.
- Passing the result of one task to dependent tasks so the user does not have to manually act as the message bus between every agent.
- Exposing the same core to MCP clients through a local MCP server, subject to the implemented authentication and permission model.
- Keeping agent CLIs independent: Cortex coordinates installed tools rather than claiming to be a replacement model or coding agent.

This is a **Windows-first, early-stage beta product**, not a mature cross-platform SaaS. The installed CLIs must already exist and be authenticated on the user's machine. The desktop app, runtimes, and MCP core have lifecycle constraints. Be accurate about these limits.

Important: the live website observed during the research phase has described itself as `v0.1.0` and stated that structured mode cannot yet apply file edits through Cortex, task planning is supplied by the user, and the app is Windows-only. These facts might have changed in the source repository or in newer builds. **Inspect the actual code and current release before writing copy. Never blindly treat the existing website as the source of truth.**

The founder reports that a first release has been produced and the first external beta tester has joined. This is a genuine milestone, but it is not evidence of broad adoption, retention, revenue, or product-market fit.

### The product's likely strongest positioning

The most promising positioning hypothesis is not “another dashboard for AI agents.” It is:

> **A local control plane for coordinating different coding-agent CLIs, tracking process state, and connecting dependent tasks without making the developer manually shuttle every result between terminals.**

One useful problem statement is:

> **Stop being the message bus between your coding agents.**

Treat these as positioning hypotheses to evaluate and refine, not slogans that must be used verbatim. Find a concise benefit-led message that is compelling and fully supported by the actual product.

## 2. NON-NEGOTIABLE SCOPE AND SAFETY RULES

### 2.1 Rebuild the public landing page from zero

- Replace the current landing-page composition, section order, visual hierarchy, layout components, and landing-specific styling.
- Do not merely recolor the current site, move a few sections, or preserve the current section architecture by habit.
- You may reuse the product's actual logo, brand assets, real application screenshots, existing design tokens that fit the new direction, and verified copy facts. Reuse is not permission to preserve the old layout.
- Remove obsolete components and styles only after confirming they are used exclusively by the old landing page.
- Do not remove shared styles, utilities, or components used by documentation, legal pages, download routes, or other required areas.

### 2.2 Preserve the beta registration backend exactly where it works

The current site has an existing beta signup flow. The expected flow has included the user's name and email, a confirmation code sent by email, and an installer/download action revealed after successful verification. The current implementation may use Supabase, email-provider configuration, server functions, or edge functions.

Do not guess the implementation. Audit it in the repository and document the real flow before changing UI code.

The following must remain intact:

- Existing Supabase client and backend integration.
- Existing tables and fields, including any existing name/email fields. Do not rename fields based on guesses.
- Existing API routes, Edge Functions, RPCs, authentication/verification methods, email templates or IDs, and download authorization logic.
- Existing environment-variable names and the way they are read.
- Email verification, resend/expiry/error handling, duplicate registration behavior, success states, and authorized installer access.
- Existing rate limits, validation, anti-abuse controls, and database policies.
- Any current beta-capacity limits, if they are implemented and enforced by the backend.

**Rebuild the presentation layer, not the beta system.** Reuse the existing business logic and replace the visual form and states around it. If frontend and business logic are entangled, refactor only what is necessary to separate them safely.

Do not create a second registration system, a second table, a mock-only form, a hard-coded verification code, or a fake “download unlocked” state. Do not weaken row-level security or bypass backend authorization to make the UI easier.

Do not change database schemas or migrations unless you find a demonstrable defect that makes the required flow impossible. If a schema change appears necessary, explain the evidence and keep it separate from the visual rebuild.

### 2.3 Scope discipline

- Do not rebuild the desktop application, the agent runtime, orchestrator, MCP server, or backend as part of this task.
- Do not change the desktop app's actual feature set just to support marketing claims.
- Do not invent product features, usage numbers, customer logos, testimonials, awards, pricing, a release date, an installer signature, or platform support.
- Do not commit, push, deploy, delete remote resources, or change production configuration without explicit authorization.
- Do not run destructive database operations or send actual beta emails while testing.
- Do not overwrite unrelated user modifications. Preserve the initial Git working tree.
- Do not expose secrets in source code, page content, screenshots, logs, documentation, or the final report.

If an issue outside the landing-page scope presents a significant security risk, document it clearly and avoid silently expanding scope. Fix only narrowly scoped problems necessary to preserve the existing beta flow or to avoid introducing a new security vulnerability.

## 3. PHASE ZERO: INSPECT BEFORE EDITING

Do not start by generating JSX or CSS. First inspect the repository and the available tools.

### 3.1 Establish the current state

1. Read the repository instructions such as `CLAUDE.md`, contributing guidelines, package scripts, and any relevant project docs.
2. Check `git status`, active branch, recent relevant commits, and the existing diff. Record which changes existed before your work.
3. Identify the application framework, routes, build system, styling strategy, asset directory, deployment target, and package manager.
4. Identify the true public landing route and every route that must remain accessible, particularly documentation and beta-related routes.
5. Inspect available browser, screenshot, and test tools. Identify installed design/marketing skills and use relevant ones if present.
6. Do not print environment secrets. Inspect only the names and usage patterns needed to understand configuration.

### 3.2 Map the landing-page and beta-flow files

Before modifying files, create a short internal file map that identifies:

- Landing route and root layout.
- Landing-only components and styles that will be replaced.
- Shared navigation, footer, global styles, logo, fonts, and reusable assets.
- Beta signup form and its client-side states.
- Supabase client and data access functions.
- Verification code flow and email trigger.
- Any resend, error recovery, or duplicate-email behavior.
- Installer URL or protected download flow.
- Backend functions, policies, or endpoints involved in registration and download authorization.
- Existing tests for the registration flow.
- Documentation routes and their dependencies.

Then write a preservation checklist in a project note or task plan. Do not create extra documentation files that clutter the repository unless doing so is useful. If a temporary plan is appropriate, keep it in a clearly named task note and remove it if it is not needed after completion.

### 3.3 Capture the baseline

Before changing the page:

- Run the existing build and relevant tests if possible.
- Capture a screenshot of the current landing page at desktop width and mobile width.
- Record the current behavior of the beta form, including fields, request flow, validation, loading, confirmation, error, and download states. Use code inspection and safe tests; do not send real email or register false users in production.
- Record any pre-existing build/test failures so that they are not incorrectly attributed to the redesign.

If dependencies or external credentials are unavailable, clearly document what could not be verified. Do not fabricate a green test result.

### 3.4 Define a preservation contract

Before replacing the old layout, define the behavior that the new UI must preserve. At minimum, cover:

1. Empty form submission is rejected appropriately.
2. Name and email validations match the backend's actual requirements.
3. A valid signup invokes the existing registration path.
4. Loading/submission state prevents accidental duplicate submissions where appropriate.
5. The UI handles email confirmation requirements accurately.
6. Invalid, expired, or incorrect codes produce a clear recovery path.
7. Resending a code preserves backend rate limits and produces honest feedback.
8. Successful verification only reveals the next action after the backend confirms success.
9. Duplicate email and network/server errors are handled without losing the user's recoverable input unnecessarily.
10. Download access follows the existing authorization behavior, never a frontend-only assumption.
11. Refreshing or revisiting the page does not create false confirmation or access states.
12. Keyboard navigation and screen-reader labels work for every signup step.

Use the exact behavior supported by the backend, not a wish list that requires a backend rewrite.

## 4. PHASE ONE: COMPETITIVE RESEARCH AND STRATEGIC SYNTHESIS

Perform fresh research before deciding the new content. The seed references below are starting points, not proof that their current features or positioning remain unchanged.

### 4.1 Initial benchmark set

Inspect at least these products and their official pages:

1. **Superset** — https://superset.sh/
   - Closest direct positioning benchmark for a desktop/workspace that coordinates Claude Code, Codex, OpenCode, and other CLI agents.
   - Examine the hero, product mockup, task/workspace language, parallel execution story, visible changes/review flow, remote access, automation, testimonials, security messaging, FAQ, and download CTA.

2. **Warp Agents** — https://www.warp.dev/agents
   **Warp Oz** — https://www.warp.dev/oz
   - Examine how Warp turns agent orchestration into concrete engineering use cases, presents its terminal and agent experiences, handles social proof, and differentiates individual-developer workflows from enterprise/cloud orchestration.
   - Do not assume Warp and Cortex solve exactly the same problem. State the distinction clearly.

3. **Vibe Kanban** — https://www.vibekanban.com/ and https://www.vibekanban.com/blog/shutdown
   - This is a useful historical product and messaging reference, but the company announced in April 2026 that it was shutting down and the project would continue as community-maintained open source.
   - Do not describe its hosted company/product as a thriving active business. Learn from its workflow clarity and feature messaging, and separately consider the reported business-model lesson: a large free user base is not automatically a sustainable company.

4. **Claude Code Agent View** — https://claude.com/resources/articles/agent-view-in-claude-code
   - An adjacent and increasingly important substitute. Examine the baseline functionality Anthropic now offers for monitoring multiple Claude Code sessions.
   - Use it to test whether the Cortex message is meaningfully different from “view all agent statuses in one place.”

5. **Cortex current public site** — https://cortex-ai.pntr.dev/
   - Review it only to understand current claims, public assets, routes, and known limitations. It is the starting state to be replaced, not the design template to preserve.

Find and inspect at least two additional relevant products or open-source projects that are currently maintained or have meaningful recent activity. Consider projects such as Conductor, Eaon, or other current tools only after checking their current status and relevance. Do not fill the comparison set with abandoned products merely because they appear in search results.

### 4.2 Research method

For each competitor, record:

- Current product category and intended audience.
- Exact headline and supporting promise, summarized in your own words.
- Primary CTA and what happens after clicking it.
- Whether the product is local, cloud-based, hybrid, open-source, source-available, or proprietary, as verified from current first-party sources.
- How its product is demonstrated: real UI, video, interactive demo, screenshots, terminal output, results, diffs, or workflow diagrams.
- What outcome it promises: more parallel work, less manual coordination, code review, safe isolation, automation, remote access, visibility, or another concrete job.
- How it handles integration and compatibility objections.
- Evidence of trust: identifiable testimonials, customer stories, repository activity, public metrics, documentation, security disclosures, community signals, or transparent limitations.
- Friction in the first step: download, account, OS requirements, prerequisite agents, pricing, setup, waitlist, or signup.
- Claims that appear vague, exaggerated, or unsupported.
- What is genuinely applicable to Cortex and what would be inappropriate to copy because the products differ.

Prioritize official product pages, official documentation, official changelogs, repositories, and statements from the product team. Use third-party reviews only as supplementary context.

Verify dates and current status. If stating usage numbers, funding, user counts, repository stars, company scale, or customer claims, distinguish the metric from actual active-user evidence. A star count is not an active-user count; a founder-published claim is not an independently audited number.

Do not copy competitor text, visual assets, layouts, illustrations, branding, or distinctive elements. Research their principles and messaging decisions, then create an original Cortex presentation.

### 4.3 Deliver a concise research synthesis before implementation

Build a comparison matrix and derive:

1. The five most effective recurring patterns in this market.
2. The three most consequential mistakes the Cortex landing page must avoid.
3. Cortex's plausible differentiators supported by current product behavior.
4. Competitor strengths Cortex should not pretend to match yet.
5. The key visitor objections the new page must answer.
6. A proposed positioning statement, primary headline, supporting sentence, and primary CTA.
7. Any claims that must remain out of the page because they are not currently true.

Save the synthesis in a markdown file only if it will be useful to the project or future marketing work. Keep the main repository clean and do not copy large excerpts from external pages into project docs.

**Do not stall for approval after the research phase.** Make the best evidence-based decisions, continue, and report the decisions at the end.

## 5. POSITIONING AND MESSAGING RULES

### 5.1 Target audience

Prioritize a specific initial audience:

- Developers who already use two or more CLI-based coding agents or regularly switch between them.
- Experienced individual developers and technically capable early adopters on Windows.
- People who understand terminals, processes, agent CLIs, task dependencies, and MCP, but do not want to manually supervise every terminal or copy each agent's output into the next prompt.

Do not try to address all developers, nontechnical users, engineering executives, students, and enterprise buyers equally in one hero section. This is an early Windows beta. Speak first to the user whose pain Cortex is built to solve.

### 5.2 Message hierarchy

The visitor should understand these things in this order:

1. **What Cortex is:** a Windows desktop control plane for coding-agent CLIs.
2. **Who it's for:** developers already working with multiple CLI agents.
3. **What problem it addresses:** fragmented terminal sessions, uncertain process state, and manual handoff between dependent tasks.
4. **What it currently does:** accurately verified process/session management, task dependencies, outputs/results, and MCP access to the implemented core.
5. **Why the architecture matters:** explicit ownership/state and a common orchestration layer across independent runtimes, explained in plain English first.
6. **What the limitations are:** Windows only, installed/authenticated CLIs required, runtime-specific constraints, and any current lack of automatic planning or edits through structured mode.
7. **What to do next:** apply for the beta, subject to the actual current registration and capacity rules.

Technical architecture is a proof layer, not the opening pitch.

### 5.3 Candidate messaging directions

Explore and compare at least these message directions before choosing one:

- **Control:** “Your coding agents. One control plane.”
- **Coordination:** “Stop being the message bus between your coding agents.”
- **Workflow:** “Coordinate Claude Code, Codex, and OpenCode from one Windows workspace.”

Write several variants internally and select the strongest based on specificity, accuracy, audience fit, and distinctiveness. The final copy must not combine every idea into an overlong headline.

The page should answer “Why not just use terminal tabs?” and “Why not just use Claude Code Agent View?” with concrete product distinctions: cross-runtime orchestration, dependency-aware task execution, recorded process state, and the implemented MCP control surface. Use only distinctions confirmed by current source code and working tests.

### 5.4 Copy rules

- Write the public landing page in clear, natural English for an international developer audience.
- Prefer short, concrete statements and verbs to abstract hype.
- Explain technical terms at first use when a reasonable developer may not know them.
- Avoid claims such as “revolutionary,” “the future of coding,” “10x productivity,” “fully autonomous,” “zero friction,” “enterprise-grade,” or “works with every agent” unless each is demonstrably justified. In general, do not use these phrases.
- Never say “AI-powered” as the primary value proposition; it does not distinguish Cortex.
- Never imply that Cortex plans the user's work automatically unless that capability is genuinely implemented and tested.
- Never imply code edits, merge/review automation, cloud continuity, remote access, mobile support, cross-platform support, or background operation unless verified.
- Do not invent social proof, beta-tester quotes, company logos, active-user counts, GitHub stars, conversion rates, speed comparisons, or benchmark results.
- It is acceptable to say that Cortex is an early beta, and to explain its present requirements honestly.
- One beta tester is a milestone, not a traction story. Do not turn it into an inflated testimonial.

## 6. BRAND AND VISUAL DIRECTION

The page must be unmistakably Cortex and should align with the existing desktop app, logo, and published brand assets.

### 6.1 Core palette

Use the existing Cortex visual direction as the foundation. The current working palette is:

- Main background: `#0D0F0E`
- Primary surface: `#151816`
- Secondary surface: `#1C201D`
- Borders/dividers: `#2A2E2B`
- Primary text: `#F2F3F2`
- Accent: `#315C46`

Inspect the current application assets and styles first; use these values as a reference, not as an excuse to ignore established tokens or contrast. If the actual brand tokens differ, reconcile them deliberately and document the choice.

Dark graphite and deep forest green should carry the visual identity. Green is an accent for actionable elements, status, restrained data visualizations, and key emphasis, not an excuse to color every surface green.

### 6.2 Explicitly avoid

- No pastel palette.
- No purple/pink/blue gradient glow.
- No glassmorphism or frosted-glass cards.
- No giant blur blobs, glowing orbs, artificial neon, or decorative gradient backgrounds.
- No generic AI brain imagery, robot illustrations, random stars, magic wand icons, or stock imagery of developers staring at screens.
- No unnecessary emojis.
- No random terminal glyphs or green characters used merely as decoration.
- No endless grid of large rounded cards.
- No overuse of pills, badges, shadows, animations, or oversized headings.
- No generic template appearance, “AI slop,” or cloning of a competitor's exact layout.

Use a deliberate combination of typography, spacing, structural lines, real product UI, restrained accents, and intentional contrast. Make it feel like a serious engineering tool rather than a generic AI startup template.

### 6.3 Logo and assets

- Find and use the actual Cortex logo and assets already in the repository.
- Do not invent a replacement logo or alter the logo's meaning.
- Do not make the mark resemble the user's unrelated MarkUP project.
- Do not create a brain icon or generic AI symbol.
- Avoid fetching external assets at runtime where possible.
- Never substitute a generated mockup for a real screenshot of a product feature. If the appropriate visual does not exist, create an honest schematic or a clearly labeled product illustration that does not suggest nonexistent capabilities.

### 6.4 Typography and layout

- Use the current typography if it is coherent with the desktop product; otherwise choose one purposeful, readable font system and load it efficiently.
- Favor strong type hierarchy, concise line lengths, generous but not wasteful spacing, crisp alignment, thin dividers, and carefully composed product imagery.
- Use a narrow enough measure for body copy to remain readable.
- Avoid unnecessary micro-text and overly dense technical explanations in the hero.
- Ensure contrast, visible keyboard focus, and adequate target sizes.
- The desktop-first product can receive a desktop-focused hero, but the site itself must be completely usable on narrow screens.

## 7. PAGE EXPERIENCE AND INFORMATION ARCHITECTURE

Design a new landing page as a coherent narrative. These sections are a recommended structure, not a command to force an arbitrary number of sections. Remove or combine sections when doing so improves clarity.

### 7.1 Compact navigation

Create a clean navigation system with:

- The official Cortex logo.
- One or two useful section links, such as “How it works” and “Capabilities.”
- A working link to documentation.
- A visible primary CTA such as “Join the beta.”
- A compact mobile menu with correct keyboard and focus behavior, if needed.

Do not overload the navigation with every technical section. Ensure every link goes to a real destination or a valid section anchor. Do not leave placeholder links.

### 7.2 Hero: explain the product in seconds

The hero should contain:

1. A concise, memorable headline focused on a real user benefit.
2. One or two sentences that specify Windows desktop, multiple CLI agents, and the actual coordination value.
3. A prominent CTA linked to the preserved beta registration flow.
4. A secondary CTA that moves to a real demonstration or product workflow, not a dead link.
5. An authentic screenshot, cropped product view, or actual recorded demo that conveys the product's interface.
6. A short, unobtrusive fit statement such as “For Windows developers already using Claude Code, Codex, or OpenCode,” if currently accurate.

Avoid stacking three slogans, five badges, and paragraphs of architecture in the hero. The first screen should be recognizable and comprehensible within a few seconds.

### 7.3 Product proof: show a real workflow

Use actual product visuals from the repository or create a fresh recording/screenshot of the current application if the necessary environment is available.

Prefer a real task sequence:

1. The user defines an objective and explicit tasks.
2. Cortex starts the available runtime for a task.
3. Cortex records the agent's state and captures its result.
4. A dependent task receives the result of the previous task.
5. The user can inspect status and output from one place.

Only show stages that can genuinely be performed today. If editing files is not supported by the current structured workflow, do not visually imply that the page's example made a real code change. A read-only investigation, proposed fix, and test plan is a valid demonstration if labeled accurately.

A short loop or video is acceptable only if it is a genuine recording of actual product behavior and is lightweight, accessible, and non-blocking. Honor reduced-motion preferences. Always provide a static fallback with useful alt text.

### 7.4 Problem and solution

Explain the key pain in plain language:

- The user switches among terminals to work out which agents are busy, waiting, crashed, or finished.
- The user manually passes one agent's output into another agent's prompt.
- The runtimes have different launch, protocol, and completion behavior.
- A task that fails can leave unclear process state or interruption handling.

Then explain what Cortex currently addresses. Do not make the problem section melodramatic or repeat the same pain point in multiple sections.

### 7.5 Capability section

Choose three or four strongest capabilities supported by code and tests. Likely candidates include:

- Cross-runtime task coordination.
- Process lifecycle and explicit state ownership.
- Dependencies between tasks and controlled parallelism.
- Terminal interaction where supported.
- MCP access to the same control core.

Each capability needs a short benefit-led title, a useful explanation, and a UI example or visual where appropriate. Avoid vague feature names with no payoff. Do not make every feature a separate rounded card if a more editorial or terminal-like layout works better.

### 7.6 Differentiation section

Include a concise answer to “Why Cortex instead of multiple terminal tabs or a single-provider session viewer?”

Build the argument on current verified differences:

- The same control core coordinates different CLI runtimes.
- The orchestrator tracks task dependencies and their outcomes.
- The system records process and task state explicitly.
- The core can be controlled through the implemented MCP interface.

Do not claim Cortex is better than Superset, Warp, Vibe Kanban, or other products without comparative testing. Position it as an alternative for a clearly defined workflow, not as the universal winner.

### 7.7 Requirements and limitations

Include a readable, compact section or FAQ that explains:

- Windows-only support, if still accurate.
- Required installed/authenticated CLIs.
- Whether the desktop application must remain open for execution.
- What structured mode can and cannot do.
- Which interaction modes and runtimes support which operations.
- Any installer access or signature limitations that affect prospective testers.
- Any beta requirements, capacity rules, and support expectations.

Use current code and release information to determine these facts. Keep this section honest and visible enough to prevent surprises, but do not make a list of every internal engineering decision part of the primary marketing narrative.

### 7.8 Beta registration section

This section is a high-priority product surface, not an afterthought.

- Explain who should apply and what the tester receives or is expected to do, based only on current facts.
- Clearly distinguish an application/request from automatic acceptance, if the system uses a review or capacity gate.
- Keep the CTA connected to the existing live backend flow.
- Make all steps explicit: registration, email verification, and next steps/download, according to the actual implementation.
- State any legitimate beta limitations before submission, not after the user has invested time.
- Do not promise a fixed number of spots unless the backend actually enforces the limit and the limit is an approved current fact.
- Do not present an installer as publicly available if download access is restricted.

### 7.9 FAQ

Answer real objections concisely. Candidate questions include:

- What is Cortex?
- How is it different from running separate terminal tabs?
- Which coding agents are supported today?
- Does Cortex replace Claude Code, Codex, or OpenCode?
- Do I need my own subscriptions or API keys?
- Does Cortex edit files automatically?
- Does the application run on macOS or Linux?
- Do agents keep working when Cortex closes?
- What is required to join the beta?
- How is agent or MCP access controlled?

Include only questions whose answers matter to a prospective user. Confirm every answer from the code or official docs. Do not claim free usage, specific provider billing, or credential handling behavior without verification.

### 7.10 Footer

Use a small, purposeful footer with the correct product identity and real destinations for documentation, privacy, support/contact, repository if public, and other relevant resources that actually exist.

Do not invent a legal page, public repository, support email, social account, partner, or community link. If a required trust page is missing, note that in the report rather than fabricating content.

## 8. BETA SIGNUP UI: FUNCTIONAL, ACCESSIBLE, AND PRESERVED

The new form may be visually redesigned, but its behavior must remain compatible with the existing backend.

### 8.1 UI requirements

Build a polished flow with distinct states:

- Initial form.
- Client validation errors.
- Submitting/loading state.
- Confirmation-code step if the backend requires it.
- Invalid/expired code feedback.
- Resend-code state and rate-limit response.
- Verified success state.
- Authorized download/next-step state.
- Duplicate-registration or already-verified state as appropriate.
- Recoverable network/server error.

Use clear, specific messages instead of generic “Something went wrong.” Do not expose internal stack traces, backend details, tokens, or personal data in error messages.

### 8.2 Interaction requirements

- Use semantic labels and appropriate input types.
- Preserve user input when it is safe and sensible to do so.
- Support keyboard submission and navigation.
- Provide focus management when advancing to verification.
- Associate validation messages with their inputs.
- Announce important async outcomes to assistive technologies.
- Disable duplicate submissions while a request is in flight, without leaving a permanently disabled button after an error.
- Respect backend expiry and rate limiting; do not invent client-side verification rules that conflict with the server.
- Do not reveal the download control merely because the frontend reached a visual success state. Use the actual backend-confirmed response or access decision.

### 8.3 Backend verification

Trace the complete data path from the UI to the database/provider and back. Reuse current services and methods. Add tests where needed around the interface boundary, but do not create a new backend implementation.

For automated tests, use mocks, test credentials, or a local/staging configuration. Never send unsolicited email to real users, create fake production beta accounts, reveal the installer URL in logs, or download protected assets merely to test appearance.

## 9. TECHNICAL DESIGN AND IMPLEMENTATION RULES

### 9.1 Respect the existing stack

- Use the repository's existing framework, router, package manager, styling architecture, and conventions unless there is a strong, documented reason not to.
- Do not migrate frameworks or rewrite the entire site's toolchain merely to make the page easier to implement.
- Avoid adding a UI framework, animation library, icon library, analytics provider, or component system when the project already has a suitable option.
- Keep dependencies to the minimum necessary.
- Reuse existing working code for auth, Supabase, email verification, and download flows.
- Refactor shared code conservatively, preserving public behavior.

### 9.2 Component architecture

Create clean, focused components for major sections and the beta form where this matches the existing project architecture. Do not create an abstract design system with dozens of unused variants. Do not put the entire page and backend logic into one monolithic component.

Keep business logic and UI presentation separate where practical. Centralize content/links when doing so improves consistency, but avoid an over-engineered CMS abstraction for a single-page site.

Remove old landing-only files once the new implementation is complete and no longer imports them. Do not leave two competing landing systems, dead CSS blocks, duplicate navigation, unused dependencies, or abandoned demo components.

### 9.3 Real visuals only

- Prefer screenshots, screen recordings, and UI captures from the current Cortex app.
- If available, inspect any existing image, video, logo, and terminal assets before creating new ones.
- Never fabricate customer interfaces, results, terminal output, process states, benchmark figures, or code diffs.
- If a visual schematic is needed, design it as an illustrative diagram and avoid implying it is a literal screenshot.
- Do not use third-party logos outside legitimate, accurate compatibility references; do not imply endorsements or partnerships.

### 9.4 Responsive behavior

Check at least these widths:

- 1440 px desktop.
- 1280 px desktop/laptop.
- 1024 px tablet/small laptop.
- 768 px tablet.
- 390 px mobile.
- 320 px narrow mobile.

The page must not have horizontal overflow, clipped primary CTAs, overlapping navigation, illegible product visuals, inaccessible menus, or form controls that become hard to use on mobile. Recompose the layout intentionally at smaller sizes rather than scaling down the desktop design blindly.

### 9.5 Accessibility

Meet practical WCAG 2.2 AA expectations where applicable:

- Semantic landmarks and logical heading order.
- Keyboard-accessible navigation, form flow, and controls.
- Visible focus states.
- Sufficient text and control contrast.
- Useful image alt text; decorative images hidden from assistive technology.
- Reduced-motion support.
- No animation that is required to understand a feature.
- Error handling and async state announcements.
- No use of color alone to communicate agent status or validation.

### 9.6 Performance and resilience

- Keep the initial page lightweight and avoid blocking media.
- Use appropriately sized/compressed images and modern formats where supported.
- Avoid large animation dependencies and unnecessary runtime JavaScript.
- Prevent layout shifts from fonts, media, and delayed content.
- Ensure the page remains useful if a video cannot load.
- Preserve SEO fundamentals: title, description, canonical URL if currently configured, Open Graph metadata, favicon, correct robots behavior, and a meaningful document structure.
- Do not add analytics or third-party tracking without checking what already exists, what the project policy permits, and whether privacy disclosures need updating.

## 10. VISUAL DESIGN EXECUTION

Before implementation, write a brief design direction covering:

- The message selected for the hero.
- The visual concept for the main product proof.
- Type hierarchy.
- Grid, spacing, and section rhythm.
- Where green is used and where neutral colors dominate.
- How the design remains distinct from Superset, Warp, Vibe Kanban, and generic AI templates.

Then implement the direction directly. Do not wait for approval; make a considered decision using the research and the existing product assets.

The finished page should feel like a carefully engineered desktop developer tool. Favor:

- A sharp headline with a narrow line length.
- A high-quality, credible view of the actual product.
- Minimal navigation and a clear conversion path.
- Clear hierarchy between product benefits and technical proof.
- Restrained forest-green accent usage.
- A terminal-inspired visual language used with purpose, not decorative terminal noise.
- Distinct section composition rather than a repeated card grid.
- Deliberate transitions between problem, product proof, differentiators, requirements, and beta CTA.

Do not include every available technical detail simply because it exists. Decide what a new visitor needs to understand now versus what belongs in documentation.

## 11. EXPERIMENT WITH COPY, THEN COMMIT TO A DIRECTION

Before coding the hero, create at least three internal variants. For each, evaluate:

- Specificity: can a developer understand the product in one reading?
- Accuracy: does it match current capabilities?
- Differentiation: could the same words describe ten competing tools?
- Audience fit: does it speak to the most likely early user?
- Conversion intent: does it lead naturally to a demo or beta signup?

Choose one final direction. Do not display a list of competing hero headlines on the actual page.

Use the same message hierarchy across the hero, feature sections, beta form, metadata, and social-preview metadata. Avoid copy drift where the hero promises something that the feature section later qualifies away.

## 12. ANALYTICS AND CONVERSION

The objective is to attract the right beta testers, not maximize registrations irrespective of fit.

First inspect whether the project already has analytics. If it does, use the existing setup and respect its privacy behavior. If it does not, do not automatically install a new analytics vendor during this redesign. Instead, document a minimal measurement plan and only add instrumentation if it can be done without disproportionate dependencies, privacy surprises, or backend changes.

Useful metrics to consider, only where available and appropriately privacy-conscious:

- Landing sessions.
- Primary beta CTA clicks.
- Signup form starts.
- Successful signup requests.
- Successful email verification.
- Authorized installer downloads.
- Drop-off between confirmation and completion.

Do not capture email addresses, verification codes, tokens, terminal output, source code, or other personal/sensitive content in analytics events.

Conversion improvements should come from message clarity, proof, trust, and reduced friction, not fake countdowns, false scarcity, preselected consent, or manipulative patterns.

## 13. SECURITY, PRIVACY, AND TRUST

Review the existing flow for risks relevant to the landing page and beta process. Do not silently claim security properties simply because they are desired.

- Do not put Supabase service-role keys, private email keys, bearer tokens, access codes, or secrets into client bundles or HTML.
- Verify that the browser uses only the public client configuration intended for it.
- Verify that sensitive registration and download decisions remain enforced by the backend.
- Do not log verification codes, raw tokens, private user data, or protected installer links.
- Do not weaken validation or authorization to make the UI flow simpler.
- Use accurate language about local execution, network behavior, and telemetry based on the actual code.
- If the application has no telemetry, do not imply that the marketing site has no analytics unless you verify it separately.
- Check whether a privacy policy and usable support/contact route exist. Do not invent either; report missing trust assets and recommend the smallest justified additions.

The landing page must not make broad statements such as “your data never leaves your machine” without proving that the statement applies to the actual product and its dependencies. The desktop architecture may be local-first while the beta signup form necessarily sends registration data to a backend. Describe these separately and accurately.

## 14. IMPLEMENTATION SEQUENCE

Follow this sequence while working autonomously:

### Step A — Audit and baseline

- Inspect instructions, routes, assets, package scripts, backend flow, and Git state.
- Capture baseline screenshots and tests.
- Create the preservation contract for beta signup.

### Step B — Research and positioning

- Inspect competitor pages and current official claims.
- Create a compact evidence-based competitor matrix.
- Define the target audience, objections, selected positioning, hero message, CTA, and limitations to disclose.

### Step C — Information architecture and design

- Design the section order and user journey.
- Define the visual rules using the Cortex palette and existing logo/assets.
- Decide how actual product UI will be presented.
- Check the design against both desktop and mobile requirements.

### Step D — Replace the old landing UI

- Remove old landing-only composition and styles safely.
- Implement the new component structure and copy.
- Preserve documentation routes and all unrelated product surfaces.
- Reconnect the redesigned beta UI to the existing backend methods.

### Step E — Functional testing

- Unit/integration-test the changed UI and form where appropriate.
- Exercise the registration states safely using mocks or a non-production environment.
- Verify that the email verification and download authorization contracts remain unchanged.
- Run build, lint, typecheck, and relevant automated tests.

### Step F — Browser and visual QA

- Start the local application using the documented development command.
- Inspect the rendered website in a real browser, not only through source code.
- Check desktop, tablet, and mobile widths.
- Check every navigation link, CTA, form step, error state, and focus interaction.
- Check console errors, failed requests, broken assets, overflow, loading states, and dead links.
- Compare rendered output with the design intent and perform at least one meaningful visual refinement pass.

### Step G — Remove obsolete artifacts

- Remove unused landing-only components, styles, mock data, images, and dependencies if they are genuinely unused.
- Do not remove assets referenced by documentation or other routes.
- Ensure there is only one active landing-page implementation.

### Step H — Final verification and report

- Re-run all relevant checks after the final change.
- Inspect `git diff` and `git status` for accidental scope creep, secrets, unrelated edits, or deleted shared files.
- Do not commit or push unless specifically authorized.
- Report the result honestly and identify what remains unverified.

Do not stop after any intermediate phase. Complete all feasible phases within the current task. If blocked by unavailable credentials, missing tools, or absent runtime access, continue with what can be verified and name the blocker precisely.

## 15. REQUIRED TEST AND ACCEPTANCE CHECKLIST

Do not declare the task complete until every applicable item has been checked.

### Product and copy

- [ ] A new visitor can identify what Cortex does within a few seconds.
- [ ] The page speaks primarily to the intended early developer audience.
- [ ] The key benefit is clearer than the implementation architecture.
- [ ] The distinction from terminal tabs and a single-provider session viewer is specific and accurate.
- [ ] All public feature claims have been checked against code, documentation, or a reproducible test.
- [ ] No unsupported usage numbers, reviews, awards, partner endorsements, or testimonials exist.
- [ ] Current OS requirements, CLI prerequisites, beta status, and major limitations are disclosed.
- [ ] All public copy is natural, concise English.

### Design and responsive behavior

- [ ] The visual direction matches the Cortex identity and real app assets.
- [ ] The new page is a genuine re-architecture, not a superficial reskin.
- [ ] It avoids the prohibited generic AI design patterns.
- [ ] Product imagery is authentic or clearly marked as illustrative.
- [ ] Desktop and mobile layouts are intentionally designed.
- [ ] There is no horizontal overflow or clipped key content at tested widths.
- [ ] Keyboard focus, contrast, reduced motion, and semantic structure are checked.
- [ ] Images, fonts, and motion do not make the page unnecessarily slow.

### Backend preservation

- [ ] Existing signup service and backend contract remain intact.
- [ ] Existing database field names and schema remain unchanged unless an independently justified fix was approved.
- [ ] Email verification uses the real existing flow.
- [ ] Errors, loading states, retry/resend behavior, and duplicate signup behavior remain correct.
- [ ] Download access is still enforced by the existing backend behavior.
- [ ] No production emails or registrations were created during testing.
- [ ] No secret or protected URL was exposed.

### Technical quality

- [ ] Build passes, or any pre-existing failure is documented with evidence.
- [ ] Lint, typecheck, and relevant tests pass, or their blockers are documented.
- [ ] Real-browser inspection has been completed if the environment allows it.
- [ ] No new console errors, broken internal links, unhandled promise rejections, or serious accessibility defects remain.
- [ ] Dead code and obsolete landing-specific styles are removed where safe.
- [ ] Documentation and other non-landing routes continue to work.
- [ ] `git diff` contains no unrelated destructive changes.

## 16. DELIVERABLES

At completion, provide a concise but detailed report containing:

1. **Positioning:** the final target audience, selected promise, and why it was chosen from the research.
2. **Competitive findings:** the most relevant lessons from Superset, Warp/Oz, Vibe Kanban, Claude Code Agent View, and the additional products researched. Include source links and clearly separate verified facts from your interpretation.
3. **New page structure:** the sections implemented and the visitor journey they support.
4. **Visual direction:** palette, typography, product visuals, and the important choices that establish a distinct Cortex identity.
5. **Backend preservation:** exactly which beta-flow components and contracts were retained, and how they were tested.
6. **Files changed:** key files added, changed, and removed, with a brief reason.
7. **Test results:** exact commands run and truthful pass/fail/blocker status. Do not report a test as passing if it was not executed.
8. **Screenshots:** desktop and mobile screenshots of the actual rendered page if the browser tools allow them.
9. **Outstanding risks:** any security, privacy, content, backend, or environment issue that remains.
10. **Next recommended improvements:** no more than five, ordered by impact. Clearly separate work completed from recommendations for a future task.

Do not end with a vague statement that the landing page is “modernized.” Demonstrate what changed, which user problem the new page communicates, what the research contributed, and what was actually verified.

## 17. FINAL OPERATING PRINCIPLES

- Evidence over assumptions.
- Clear product value over technical theater.
- Original design over competitor imitation.
- Truthful product claims over ambitious marketing.
- Preserve functioning backend logic over unnecessary rewrites.
- Real screenshots and real flows over fabricated demos.
- Validate the rendered page, not just the code.
- Fix the most consequential issues first.
- Do the work end to end without asking for approval at each phase.
- Never hide blockers or fabricate completed tests.

**Begin now with the repository audit and current Git state. Then proceed through every phase to the finished, tested landing page.**

---

## RESEARCH STARTING LINKS

These sources were reviewed while preparing this brief. Revisit them before relying on current claims because product features, landing pages, company status, and usage figures can change.

- Cortex current site: https://cortex-ai.pntr.dev/
- Superset: https://superset.sh/
- Warp Agents: https://www.warp.dev/agents
- Warp Oz: https://www.warp.dev/oz
- Vibe Kanban shutdown statement: https://www.vibekanban.com/blog/shutdown
- Vibe Kanban release notes: https://www.vibekanban.com/release-notes
- Claude Code Agent View announcement: https://claude.com/resources/articles/agent-view-in-claude-code
- Warp Oz launch announcement: https://www.warp.dev/newsroom/2026/2/10/warp-launches-oz-the-orchestration-platform-for-cloud-coding-agents
