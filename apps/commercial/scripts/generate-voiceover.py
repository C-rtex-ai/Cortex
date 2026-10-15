import os
import sys
import asyncio
import urllib.request
import json

VOICE_DIR = os.path.join(os.path.dirname(__file__), "..", "public", "audio", "voiceover")
os.makedirs(VOICE_DIR, exist_ok=True)

LINES = [
    {
        "id": "scene1_task",
        "text": "It started with one task.",
        "rate": "+0%",
        "pitch": "-2Hz"
    },
    {
        "id": "scene2_agents",
        "text": "Then one agent. Then another.",
        "rate": "+2%",
        "pitch": "-2Hz"
    },
    {
        "id": "scene3_army",
        "text": "Now you're managing a small army of very talented tabs.",
        "rate": "+1%",
        "pitch": "-1Hz"
    },
    {
        "id": "scene3_software",
        "text": "And somehow, you're not building software.",
        "rate": "-3%",
        "pitch": "-3Hz"
    },
    {
        "id": "scene4_orchestrate",
        "text": "Don't feed the chaos. Orchestrate it.",
        "rate": "-1%",
        "pitch": "-2Hz"
    },
    {
        "id": "scene5_cortex",
        "text": "Cortex. Not another A.I.",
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
    voice_id = "onwK4e9ZLuTAKqWW03F9" # Daniel - deep, authoritative, tech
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
