# Quality Control

Score every candidate. **Approve only at >= 85/100 and with no blocker.** Record the table in the production doc.

## Two passes
Audio is made after the user approves the silent cut, so scoring happens twice:
1. **Silent cut.** Run every blocker except the audio ones and the technical checks (the file has no audio stream). Score every area except Audio and report it out of 90, with the weakest areas, for the user's approval. State that it is your own assessment.
2. **Final, after audio.** Full score out of 100, audio blockers included. Approve only at >= 85 and no blocker.

## Blockers (any = fail regardless of score)
- Claim not in the claim table or contradicting README limitations.
- UI shown that does not exist, stale UI region visible, unlabelled mock UI.
- Secrets, personal data, invented URLs/handles/stats/testimonials.
- Existing assets/compositions modified.
- Text outside safe area, unreadable on a phone, spelling errors.
- Audio clipping, VO cut off, VO/caption mismatch.

## Score (100)
| Area | Pts | Check |
|---|---|---|
| Hook | 20 | Tension/action and text on frame 0; understood in 2 s muted |
| Message clarity | 15 | One idea; viewer can restate it |
| Truthfulness | 15 | Every claim sourced; limitations respected |
| Product proof | 10 | Real UI, labelled, relevant to claim |
| Pacing/retention | 10 | Something new every ~1-2 s; no dead holds > 1.5 s except endcard |
| Visual/brand | 10 | Tokens, type, logo rules, distinct signature device |
| Audio | 10 | VO clear, score ducked, levels sane, works muted |
| CTA/ending | 10 | One real action, legible, loop-friendly |

## Technical checks (run, don't assume)
```
cd ../../.. && npm run lint            # eslint + tsc
npx remotion render <CompId> out/<name>.mp4
npx remotion ffprobe out/<name>.mp4    # 1080x1920, 30 fps, h264 + aac, duration as planned
```
- Silent cut: expect a video stream only. After audio: video + aac.
- `pix_fmt` must be `yuv420p`. The project config renders JPEG frames, which gives `yuvj420p`; pass `--image-format=png --pixel-format=yuv420p` to `remotion render` (a CLI flag, no config edit).
- If `npm run lint` fails in files you did not touch, report it, then run `npx eslint <new-dir>` and check that `npx tsc --noEmit` reports nothing in your directory.
- In a container with no downloadable browser, point Remotion at an installed Chromium with `--browser-executable=<path>`.
- Inspect at least one frame at full size: thumbnails hide clipped edges and tight labels.
Extract frames at each beat start and end (bundled ffmpeg `-ss <t> -frames:v 1`) and inspect: text clipping, safe zones, logo integrity, stale UI. Check loudness (ffmpeg `ebur128`) and clipping (`astats`).

## Portability check for this skill
No absolute or user-specific paths, no agent-specific wording, no credentials: `grep -rnE "(/Users/|C:\\\\|sk_|xi-api-key: [A-Za-z0-9])" .` must find nothing.

## Report
Score table, blockers (none), engine per VO beat, output path/specs, open issues.
