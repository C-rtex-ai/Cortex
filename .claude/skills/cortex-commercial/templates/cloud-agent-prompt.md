# Prompt: produce a Cortex commercial in a cloud session

Copy everything between the lines into a new cloud session on this repository. Fill the three `<...>` fields in BRIEF (or delete them and let the agent propose, then wait for approval).

---

Use the `cortex-commercial` skill (`.claude/skills/cortex-commercial/SKILL.md`) to produce a vertical Cortex AI commercial and render it in this cloud container. Read SKILL.md first and follow its workflow and non-negotiable rules.

BRIEF
- Type: <vertical-commercial | product-demo | feature-announcement>
- Single message: <one sentence>
- CTA: <real action, e.g. download the installer; do not invent URLs or handles>
- Length/format: 20-30 s, 1080x1920, 30 fps, H.264 + AAC, burned-in captions, must work muted.

RULES THAT MATTER
1. Use only facts from `README.md`, `docs/` and the desktop UI source. Build the claim table and delete any claim without a source. Respect README "Limitations" (Windows only, unsigned installer, inert sidebar items).
2. Show only UI that exists, using real captures in `apps/commercial/public/img/`. Never show the stale region of `screen-processes.png`. Label graphics that are not UI.
3. Do not modify or delete anything that already exists in `apps/commercial/` (compositions, `public/`, scripts). New work goes in a new directory (e.g. `apps/commercial/src/<name>/`) with a new composition id.
4. Narration: ElevenLabs first via `.claude/skills/cortex-commercial/scripts/narrate.py`; Edge TTS only as the script's automatic fallback. Never write API keys to files. If `ELEVENLABS_API_KEY` is not set, say so, use the fallback, and record the engine per beat. If there is no network path to either engine, stop at the script + captions and report it instead of faking audio.
5. QA score must be >= 85/100 with no blockers (`references/quality-control.md`). Extract and look at a frame at the start and end of every beat before declaring it done.

CLOUD RENDER NOTES (verified in this environment)
- Node 22, ffmpeg/ffprobe and Chromium are preinstalled. A HyperFrames draft render of 10 s took ~11 s.
- Engine choice: follow `references/hyperframes-workflow.md`. Prefer Remotion (`apps/commercial`, already set up) when extending existing work; HyperFrames (`npm install hyperframes`, `hyperframes init <name> -e blank --resolution portrait --non-interactive --skip-skills`, `hyperframes render -q draft -o <file>`) for new HTML-first compositions. Set `HYPERFRAMES_NO_TELEMETRY=1`.
- CDN scripts are blocked inside the render page. Vendor GSAP locally (`npm pack gsap@3.15.0`, copy `dist/gsap.min.js` into the project, reference it by relative path) and self-host fonts. Iterate with `-q draft`; render the final at higher quality.
- The Tauri desktop app does not build here (no GTK libs) and is not needed.
- Do not run `playwright install`.

DELIVERABLES
1. `PRODUCTION-<name>.md` in `apps/commercial/` (claim table, beats, locked copy deck, QA score table, engine used per narration beat).
2. The final MP4 in `apps/commercial/out/` (if the file is large, keep it out of git and say where it is).
3. Send the MP4 and 3 key frames to me with SendUserFile.
4. Commit the source and production doc to the session branch and push. Do not open a PR unless I ask.
5. Final report: what you made, QA score, open issues, anything you could not verify.

If something in the brief is ambiguous or a needed asset does not exist, ask me one concise question instead of inventing.

---
