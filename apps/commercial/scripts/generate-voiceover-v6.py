"""CORTEX -- "MORE AGENTS. ONE DIRECTION." (V6, 30 s vertical commercial).

Narration generator. Prefers ElevenLabs when ELEVENLABS_API_KEY / XI_API_KEY is
set AND the account can actually synthesize; otherwise it uses the project's
established neural TTS fallback (edge-tts, en-US-ChristopherNeural) so V6 keeps
the same narration identity as V1.5/V4/V5.

Production note (2026-10-16): the ElevenLabs connector reachable from this
environment rejected every synthesis with
"Unusual activity has been detected on your account, so Free Tier access has
been disabled." so the fallback path below is the mechanism actually used.

The 15 lines map one-to-one onto the frame slots in src/v6/timeline.ts, which
is why they are generated separately instead of as a single take: each line has
to land on an exact frame without re-timing the picture.
"""

import asyncio
import json
import os
import sys
import urllib.request

# ELEVENLABS_API_KEY is read but its value is never printed or written anywhere.
VOICE_DIR = os.path.join(os.path.dirname(__file__), "..", "public", "audio", "voiceover_v6")
os.makedirs(VOICE_DIR, exist_ok=True)

# id, text, edge-tts rate. Rate is per line so short beats stay punchy while the
# longer lines still fit their slot (see timeline.ts SLOT budget comments).
LINES = [
    {"id": "v6_01_mission", "text": "One mission.", "rate": "+4%"},
    {"id": "v6_02_agents", "text": "Three specialized agents.", "rate": "+6%"},
    {"id": "v6_03_interface", "text": "One builds the interface.", "rate": "+8%"},
    {"id": "v6_04_data", "text": "One handles the data.", "rate": "+8%"},
    {"id": "v6_05_tests", "text": "One tests the result.", "rate": "+8%"},
    {"id": "v6_06_cortex", "text": "Cortex brings your coding agents together.", "rate": "+8%"},
    {"id": "v6_07_parallel", "text": "Work in parallel.", "rate": "+6%"},
    {"id": "v6_08_visibility", "text": "Track progress in one place.", "rate": "+6%"},
    {"id": "v6_09_workflow", "text": "One coordinated workflow.", "rate": "+6%"},
    # Split across two takes: edge-tts leaves a 0.87 s pause at the sentence
    # boundary, which does not fit the 14-15 s slot (see timeline.ts).
    {"id": "v6_10a_separate", "text": "Separate tasks.", "rate": "+8%"},
    {"id": "v6_10b_result", "text": "One result.", "rate": "+6%"},
    {"id": "v6_11_explore", "text": "A product you can explore.", "rate": "+6%"},
    {"id": "v6_12_more", "text": "More agents.", "rate": "+2%"},
    {"id": "v6_13_direction", "text": "One direction.", "rate": "+2%"},
    {"id": "v6_14_build", "text": "Build with Cortex.", "rate": "+4%"},
    {"id": "v6_15_beta", "text": "Join the beta.", "rate": "+4%"},
]

# 6.1 asks for two or three test voices on the same short passage.
TEST_PASSAGE = "One mission. Three specialized agents. One direction."
TEST_VOICES = [
    ("christopher", "en-US-ChristopherNeural", "+4%"),
    ("guy", "en-US-GuyNeural", "+4%"),
    ("eric", "en-US-EricNeural", "+4%"),
]

EDGE_VOICE = "en-US-ChristopherNeural"
ELEVEN_VOICE_ID = "onwK4e9ZLuTAKqWW03F9"  # Daniel -- mature, clear, technical


async def generate_edge(text, voice, rate, out_path):
    import edge_tts

    communicate = edge_tts.Communicate(text, voice=voice, rate=rate, pitch="-2Hz")
    await communicate.save(out_path)


def generate_elevenlabs(text, out_path, api_key):
    url = f"https://api.elevenlabs.io/v1/text-to-speech/{ELEVEN_VOICE_ID}"
    req = urllib.request.Request(
        url,
        data=json.dumps(
            {
                "text": text,
                "model_id": "eleven_multilingual_v2",
                "voice_settings": {
                    "stability": 0.55,
                    "similarity_boost": 0.75,
                    "style": 0.25,
                },
            }
        ).encode("utf-8"),
        headers={
            "xi-api-key": api_key,
            "Content-Type": "application/json",
            "Accept": "audio/mpeg",
        },
    )
    with urllib.request.urlopen(req) as resp:
        data = resp.read()
    if not data.startswith(b"ID3") and data[:2] != b"\xff\xfb":
        raise RuntimeError("ElevenLabs returned a non-audio payload")
    with open(out_path, "wb") as f:
        f.write(data)


async def main():
    api_key = os.environ.get("ELEVENLABS_API_KEY") or os.environ.get("XI_API_KEY")
    using = None

    if api_key:
        probe = os.path.join(VOICE_DIR, "v6_01_mission.mp3")
        try:
            generate_elevenlabs(LINES[0]["text"], probe, api_key)
            using = "elevenlabs"
        except Exception as exc:  # noqa: BLE001 - report the reason, keep going
            print(f"ElevenLabs unavailable ({type(exc).__name__}: {exc}).", file=sys.stderr)
            using = "edge-tts"
    else:
        using = "edge-tts"

    if using == "elevenlabs":
        for item in LINES:
            out_path = os.path.join(VOICE_DIR, f"{item['id']}.mp3")
            generate_elevenlabs(item["text"], out_path, api_key)
            print(f"elevenlabs  {out_path}  {os.path.getsize(out_path)} bytes")
        return

    print(f"edge-tts fallback  voice={EDGE_VOICE}  dir={VOICE_DIR}")
    for item in LINES:
        out_path = os.path.join(VOICE_DIR, f"{item['id']}.mp3")
        await generate_edge(item["text"], EDGE_VOICE, item["rate"], out_path)
        print(f"edge-tts     {out_path}  {os.path.getsize(out_path)} bytes")

    # voice audition takes (same passage, three voices)
    for name, voice, rate in TEST_VOICES:
        out_path = os.path.join(VOICE_DIR, f"voice-test-{name}.mp3")
        await generate_edge(TEST_PASSAGE, voice, rate, out_path)
        print(f"voice test   {out_path}  {os.path.getsize(out_path)} bytes")


if __name__ == "__main__":
    asyncio.run(main())
