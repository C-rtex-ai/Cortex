# Narration

**ElevenLabs is the primary engine, reached by one of two routes: the API (an API key) or an ElevenLabs MCP connector (no key needed). Edge TTS is the last resort, used only when neither ElevenLabs route works.** Never start with Edge.

**Run narration only after the user approves the silent cut** (`SKILL.md`, rule 7). Generation spends credits and fixes the timing, so it comes last.

## Choose the route

| Situation | Route |
|---|---|
| `ELEVENLABS_API_KEY` is set and the API is reachable | **A. API**: `scripts/narrate.py --no-fallback` |
| No key, or route A failed (no key, quota, network policy) **and** an ElevenLabs MCP connector is configured | **B. Connector**: driven by the agent, no key |
| Neither ElevenLabs route works | **C. Edge TTS**: `scripts/narrate.py` without `--no-fallback` (automatic fallback) |
| Edge TTS is unreachable too | Stop at script + captions and say so. Never fake audio |

The connector is configured when the agent has the `creative_list_voices`, `creative_generate_speech` and `creative_get_flow_run_status` tools (a host may prefix the names with the server name). `creative_list_voices` is read-only and free, so it is the safe way to confirm the connector works.

Pass `--no-fallback` to `narrate.py` whenever route B is still possible. Without it a missing key silently produces Edge audio before the connector is tried.

## Route A: API

- `ELEVENLABS_API_KEY` env var (never write it to a file or commit it).
- Optional `ELEVENLABS_VOICE_ID`. If unset, list voices (`GET /v1/voices`) and pick a clear, neutral voice fitting the brand voice; record the choice in the production doc. Voice ids come from the API or the user, never from memory.
- Route C needs `edge-tts` (`pip install edge-tts`) on PATH or as a Python module. Default fallback voice `en-US-GuyNeural`; override with `--edge-voice`.

```
python scripts/narrate.py --no-fallback --text "One instruction." --out ../../public/audio/voiceover/<name>/01-hook.mp3
python scripts/narrate.py --no-fallback --beats beats.json --outdir ../../public/audio/voiceover/<name>
```

`beats.json`: `[{"id":"01-hook","text":"..."}, ...]`. Output is mp3 per beat; stdout reports which engine produced each file (`elevenlabs` or `edge-tts`). `--dry-run` shows the plan without network calls. Existing outputs are skipped unless `--force`, so audio written by route B under the same `<id>.mp3` names is kept.

## Route B: ElevenLabs connector

Tool contracts below come from the connector's own tool descriptions; read them again if a call is rejected, and do not guess parameters.

1. **Voice.** Call `creative_list_voices` in the film's language, filtered for a clear, neutral read (for example `descriptives` such as neutral or professional, `use_cases` advertisement or social_media). Pick one that fits `brand.md`. Record its `voice_id` and name in the production doc. The id comes only from this tool or the user, never from memory, and you do not ask the user to choose first. Use the same voice for every beat. The results carry signed preview and thumbnail URLs: they expire, never copy them into files.
2. **Flow.** Call `creative_create_flow` once, named after the production, and pass its `flow_id` to every call that follows.
3. **Cost (optional).** `creative_generate_speech` with `estimate_only: true` returns the credit cost and generates nothing.
4. **Generate, one call per beat.** `creative_generate_speech` with:
   - `prompt`: the beat's VO text from the locked copy deck, exactly. No audio-direction tags (for example `[whispering]`), no SSML, no added or dropped words, because captions must equal the VO.
   - `model_id`: `eleven_v4` unless a pronunciation test fails or the user asks for another.
   - `voice_id` from step 1, `flow_id` from step 2, and a `context` line stating the goal.
   - Leave `generations_count` at its default (two takes) unless the user asked for a number; credits scale with it.
   - **Never call it again for the same beat to retry**: it charges a second generation. Wait and poll instead.
5. **Poll.** `creative_get_flow_run_status` with the `flow_id` and all returned `session_ids`; wait `poll_after_seconds` between calls until `all_completed` or `has_failures`. On a failure, report it and let the user decide before spending more credits.
6. **Save the audio.** Choose one take per beat: the first that is complete and fits the beat window (step 3 of the workflow below). Download its audio link from the status result to `<outdir>/<beat-id>.mp3`, using the same ids as `beats.json`. If the link is not mp3, convert it with ffmpeg. The status payload is not described here: read it and use the audio link it gives.
7. **If the download is denied** (network policy), the error names the host. Stop, tell the user which host must be allowed, and mention that the generation's `url` opens the flow so they can export the audio by hand. Do not fake audio and do not mix in Edge audio.

## Workflow
1. Final VO text comes from the locked copy deck.
2. Generate per beat (not one long file) so timing can shift per scene.
3. Measure each file's duration (`ffprobe`, or `npx remotion ffprobe`/bundled ffmpeg in `../../`). It must fit the beat with ~0.2 s tail room. Too long: shorten the line. Then re-time the caption cues (they are data in the composition) to the measured speech and re-render; the approved silent cut used estimated timing.
4. Mix: VO at the top of the mix, score ducked ~12-18 dB under VO. No clipping; target around -14 LUFS integrated for social.
5. Always burn in captions that match VO exactly; the video must work muted.

## Rules
- Pronunciation: spell product names as users say them ("Cortex", "Codex", "OpenCode"); test one take of the hook before generating all beats.
- Keep the hook beat first-frame-aligned; VO starts within 0.3 s.
- One voice per film. If a route fails midway, finish the missing beats with the same voice.
- Never regenerate a beat just to retry: it spends credits. Reuse existing files.
- Record the engine used per beat in the production doc: `elevenlabs (API)`, `elevenlabs (connector)` with voice name, model and flow id, or `edge-tts`. If any beat fell back to Edge, mention it in the delivery report.
