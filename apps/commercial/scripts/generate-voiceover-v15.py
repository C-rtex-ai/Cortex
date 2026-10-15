import os
import sys
import asyncio
import urllib.request
import json

VOICE_DIR = os.path.join(os.path.dirname(__file__), "..", "public", "audio", "voiceover_v15")
os.makedirs(VOICE_DIR, exist_ok=True)

LINES = [
    {
        "id": "v15_scene1",
        "text": "V1 gave you control over your agents. But running processes isn't coordinating work.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "v15_scene2",
        "text": "Meet Cortex 1.5. The orchestration layer for developer tools and coding agents.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "v15_scene3_runtimes",
        "text": "One unified control plane for Claude Code, Codex, and OpenCode.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "v15_scene3_mechanics",
        "text": "With real task graphs, native MCP integration, and global skills.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "v15_scene4_ui",
        "text": "Real process observability, live terminal output, and deterministic execution.",
        "rate": "+1%",
        "pitch": "-2Hz"
    },
    {
        "id": "v15_scene5_positioning",
        "text": "The next step isn't managing more agents. It's coordinating how they work.",
        "rate": "-1%",
        "pitch": "-2Hz"
    },
    {
        "id": "v15_scene6_brand",
        "text": "Cortex 1.5. Intelligence, orchestrated.",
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
    voice_id = "onwK4e9ZLuTAKqWW03F9"
    url = f"https://api.elevenlabs.io/v1/text-to-speech/{voice_id}"
    req = urllib.request.Request(
        url,
        data=json.dumps({
            "text": item["text"],
            "model_id": "eleven_multilingual_v2",
            "voice_settings": {
                "stability": 0.5,
                "similarity_boost": 0.75,
                "style": 0.3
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
        print("Using high-fidelity Neural TTS (en-US-ChristopherNeural)...")
        for item in LINES:
            await generate_edge_tts(item)

if __name__ == "__main__":
    asyncio.run(main())
