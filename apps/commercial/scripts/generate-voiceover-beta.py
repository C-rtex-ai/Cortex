# Beta launch ad voiceover — 30s timeline (1080x1920, 30fps, 900 frames).
#
# INTERIM pipeline: edge-tts (en-US-ChristopherNeural), the same generator used
# for the chaos/v1.5 cuts. The final voiceover for this film is produced with
# ElevenLabs (voice "Eric - Smooth, Trustworthy", premade voice_id
# cjVigY5qzO86Huf0OWal) via the ElevenLabs MCP integration; that run was blocked
# by the workspace account (Free Tier access disabled — "unusual activity").
# When the account is available, regenerate the lines below through ElevenLabs,
# save them into public/audio/voiceover/beta/ under the SAME filenames, and the
# composition (src/beta/voiceover.ts) picks them up without any timeline changes.
#
# A reference ElevenLabs take of the hook line is preserved at
# public/audio/voiceover/beta/elevenlabs-eric-hook-take1.mp3.
#
# Window map (seconds -> beats of the film):
#   0-2    hook        "You're still using one agent?"
#   2-7    possibility "What if your agents worked together?"
#   7-12   thesis      "More agents. One direction."
#   12-23  demo        (deliberate near-silence; one short anchor line)
#   23-27  release     "The beta is open."
#   27-30  cta         "Join the beta. Cortex AI."

import os
import asyncio

VOICE_DIR = os.path.join(os.path.dirname(__file__), "..", "public", "audio", "voiceover", "beta")
os.makedirs(VOICE_DIR, exist_ok=True)

LINES = [
    {
        "id": "beta-01-hook",
        "text": "You're still using one agent?",
        "rate": "+0%",
        "pitch": "-2Hz",
    },
    {
        "id": "beta-02-possibility",
        "text": "What if your agents worked together?",
        "rate": "+0%",
        "pitch": "-2Hz",
    },
    {
        "id": "beta-03-thesis",
        "text": "More agents. One direction.",
        "rate": "-2%",
        "pitch": "-2Hz",
    },
    {
        "id": "beta-04-demo",
        "text": "Every agent. One screen.",
        "rate": "+0%",
        "pitch": "-2Hz",
    },
    {
        "id": "beta-05-release",
        "text": "The beta is open.",
        "rate": "-3%",
        "pitch": "-2Hz",
    },
    {
        "id": "beta-06-cta",
        "text": "Join the beta. Cortex AI.",
        "rate": "+2%",
        "pitch": "-2Hz",
    },
]


async def generate(item):
    import edge_tts

    out_path = os.path.join(VOICE_DIR, f"{item['id']}.mp3")
    communicate = edge_tts.Communicate(
        item["text"], voice="en-US-ChristopherNeural", rate=item["rate"], pitch=item["pitch"]
    )
    await communicate.save(out_path)
    print(f"Generated {out_path} ({os.path.getsize(out_path)} bytes)")


async def main():
    for item in LINES:
        await generate(item)


if __name__ == "__main__":
    asyncio.run(main())
