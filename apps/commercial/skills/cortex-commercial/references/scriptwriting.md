# Scriptwriting

Output is a production doc `../../../PRODUCTION-<name>.md` in the style of `../../../PRODUCTION-V3.md`: deliverable table, audit facts, locked copy deck.

## Steps
1. **Brief** (5 lines): goal, audience, one message, CTA, format/length.
2. **Claim table.** Every factual statement the film makes:

   | Claim on screen / in VO | Source (file:line or doc) | Safe? |
   |---|---|---|
   | "One instruction becomes one task" | README "What it does today" | yes |

   A claim without a source is deleted, not softened.
3. **Beat sheet.** Table: `# | time | frames @30fps | beat | on-screen copy | VO line`. Frames = seconds x 30. Audio comes last, so time caption cues at 2.5 words/s and keep them as data (one file) that can be re-timed to the measured VO.
4. **Copy deck lock.** Every on-screen string listed exactly once. Check spelling and that no string implies an unsupported feature.
5. **Read-aloud test.** Speak the VO at natural pace: about 2.5 words/second. If a beat's VO exceeds its seconds x 2.5 words, cut words, not speed.

## Writing rules
- One idea per film. Every beat answers "what changed?".
- Concrete nouns from the product: agent, instruction, task, console, runtime. No abstractions ("workflow synergy").
- Active voice, present tense, <= 7 words per on-screen line.
- Numbers only from product facts (e.g. 3 runtimes). Never invented stats, benchmarks, speedups or testimonials.
- No competitor names, no superlatives you cannot show.
- CTA must be something that exists (install/download per README). Do not invent URLs or handles; ask the user for the destination.

## Beat template (30 s)
| Beat | Seconds | Purpose |
|---|---|---|
| Hook | 0-3 | tension/action on frame 0 |
| Problem | 3-8 | the pain, one image |
| Mechanism | 8-17 | how Cortex addresses it |
| Proof | 17-26 | real UI |
| Brand + CTA | 26-30 | lockup, one action |
