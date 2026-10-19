import os
import asyncio
import urllib.request
import json

# CORTEX — "ONE DEVELOPER. A WHOLE TEAM." (V5).
# Prefers ElevenLabs when ELEVENLABS_API_KEY / XI_API_KEY is set;
# otherwise uses the project's established neural TTS fallback
# (edge-tts, en-US-ChristopherNeural — same narration identity as V1.5/V4)
# so the series keeps a consistent voice across films.
VOICE_DIR = os.path.join(os.path.dirname(__file__), "..", "public", "audio", "voiceover_v5")
os.makedirs(VOICE_DIR, exist_ok=True)

LINES = [
    {
        "id": "v5_line1",
        "text": "You don't need more hands.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "v5_line2",
        "text": "You need the right team.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "v5_line3",
        "text": "But a team without coordination is just more work.",
        "rate": "+1%",
        "pitch": "-2Hz"
    },
    {
        "id": "v5_line4",
        "text": "Cortex turns independent agents into one coordinated team.",
        "rate": "+1%",
        "pitch": "-2Hz"
    },
    {
        "id": "v5_line5",
        "text": "One developer. A whole team.",
        "rate": "-2%",
        "pitch": "-2Hz"
    }
]

async def generate_edge_tts(item):
    import edge_tts
    out_path = os.path.join(VOICE_DIR, f"{item['id']}.mp3")
    voice = "en-US-ChristopherNeural"
    communicate = edge_tts.Communicate(item["text"], voice=voice, rate=item["rate"], pitch=item["pitch"])
    await communicate.save(out_path)
    print(f"Generated {out_path} ({os.path.getsize(out_path)} bytes)")

def generate_elevenlabs(item, api_key):
    out_path = os.path.join(VOICE_DIR, f"{item['id']}.mp3")
    voice_id = "onwK4e9ZLuTAKqWW03F9"  # Daniel — mature, clear, technical
    url = f"https://api.elevenlabs.io/v1/text-to-speech/{voice_id}"
    req = urllib.request.Request(
        url,
        data=json.dumps({
            "text": item["text"],
            "model_id": "eleven_multilingual_v2",
            "voice_settings": {
                "stability": 0.55,
                "similarity_boost": 0.75,
                "style": 0.25
            }
        }).encode("utf-8"),
        headers={
            "xi-api-key": api_key,
            "Content-Type": "application/json",
            "Accept": "audio/mpeg"
        }
    )
    with urllib.request.urlopen(req) as resp:
        data = resp.read()
        with open(out_path, "wb") as f:
            f.write(data)
    print(f"ElevenLabs generated {out_path} ({os.path.getsize(out_path)} bytes)")

async def main():
    api_key = os.environ.get("ELEVENLABS_API_KEY") or os.environ.get("XI_API_KEY")
    if api_key:
        print("Using ElevenLabs API...")
        for item in LINES:
            try:
                generate_elevenlabs(item, api_key)
            except Exception as e:
                print(f"ElevenLabs error for {item['id']}: {e}. Falling back to edge-tts.")
                await generate_edge_tts(item)
    else:
        print("ELEVENLABS_API_KEY not set — using neural TTS fallback (en-US-ChristopherNeural).")
        for item in LINES:
            await generate_edge_tts(item)

if __name__ == "__main__":
    asyncio.run(main())
