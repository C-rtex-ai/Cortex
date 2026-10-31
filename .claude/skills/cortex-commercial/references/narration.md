# Narration

**ElevenLabs is the primary engine. Edge TTS is used only automatically when ElevenLabs is unavailable** (no key, quota, HTTP/network error). Never start with Edge.

## Setup
- `ELEVENLABS_API_KEY` env var (never write it to a file or commit it).
- Optional `ELEVENLABS_VOICE_ID`. If unset, list voices (`GET /v1/voices`) and pick a clear, neutral voice fitting the brand voice; record the choice in the production doc. Voice ids come from the API or the user, never from memory.
- Fallback requires `edge-tts` (`pip install edge-tts`) on PATH or as a Python module. Default fallback voice `en-US-GuyNeural`; override with `--edge-voice`.

## Script
```
python .claude/skills/cortex-commercial/scripts/narrate.py --text "One instruction." --out apps/commercial/public/audio/voiceover/<name>/01-hook.mp3
python .claude/skills/cortex-commercial/scripts/narrate.py --beats beats.json --outdir apps/commercial/public/audio/voiceover/<name>
```
`beats.json`: `[{"id":"01-hook","text":"..."}, ...]`. Output is mp3 per beat; stdout reports which engine produced each file (`elevenlabs` or `edge-tts`). Use `--dry-run` to see the plan without network calls.

Never regenerate a beat just to retry: it spends credits. Reuse existing files (the script skips existing outputs unless `--force`).

## Workflow
1. Final VO text comes from the locked copy deck.
2. Generate per beat (not one long file) so timing can shift per scene.
3. Measure each file's duration (`ffprobe`, or `npx remotion ffprobe`/bundled ffmpeg in `apps/commercial/`). It must fit the beat with ~0.2 s tail room. Too long: shorten the line.
4. Mix: VO at the top of the mix, score ducked ~12-18 dB under VO. No clipping; target around -14 LUFS integrated for social.
5. Always burn in captions that match VO exactly; the video must work muted.

## Rules
- Pronunciation: spell product names as users say them ("Cortex", "Codex", "OpenCode"); test one take of the hook before generating all beats.
- Keep the hook beat first-frame-aligned; VO starts within 0.3 s.
- Record engine used per beat in the production doc. If any beat fell back to Edge, mention it in the delivery report.
