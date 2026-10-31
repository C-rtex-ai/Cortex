#!/usr/bin/env python3
"""Generate narration: ElevenLabs API first, Edge TTS only as automatic fallback.

Usage:
  narrate.py --text "Line" --out path/to/file.mp3
  narrate.py --beats beats.json --outdir path/to/dir     # [{"id": "01-hook", "text": "..."}]

Environment: ELEVENLABS_API_KEY (required for the primary engine),
             ELEVENLABS_VOICE_ID (optional; otherwise pass --voice-id).
Fallback needs the `edge-tts` package or CLI. Existing outputs are skipped unless --force.

--no-fallback: exit with an error instead of using Edge TTS. Use it while another
ElevenLabs route (an MCP connector driven by the agent, see references/narration.md)
is still available, so a missing key never silently produces Edge audio. Files that
route wrote to the same <outdir>/<id>.mp3 names are skipped like any existing output.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

ELEVEN_URL = "https://api.elevenlabs.io/v1/text-to-speech/{voice}"


def eleven(text, out, voice_id, model):
    key = os.environ.get("ELEVENLABS_API_KEY")
    if not key:
        raise RuntimeError("ELEVENLABS_API_KEY not set")
    if not voice_id:
        raise RuntimeError("no ElevenLabs voice id (set ELEVENLABS_VOICE_ID or --voice-id)")
    req = urllib.request.Request(
        ELEVEN_URL.format(voice=voice_id) + "?output_format=mp3_44100_128",
        data=json.dumps({"text": text, "model_id": model}).encode(),
        headers={"xi-api-key": key, "Content-Type": "application/json", "Accept": "audio/mpeg"},
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            data = resp.read()
    except (urllib.error.URLError, TimeoutError) as err:
        raise RuntimeError(f"ElevenLabs request failed: {err}") from err
    if not data:
        raise RuntimeError("ElevenLabs returned no audio")
    out.write_bytes(data)


def edge(text, out, voice):
    exe = shutil.which("edge-tts")
    cmd = [exe] if exe else [sys.executable, "-m", "edge_tts"]
    res = subprocess.run(
        cmd + ["--voice", voice, "--text", text, "--write-media", str(out)],
        capture_output=True, text=True,
    )
    if res.returncode != 0:
        raise RuntimeError(f"Edge TTS failed: {res.stderr.strip() or 'edge-tts not installed'}")


def render(text, out, args):
    if out.exists() and not args.force:
        return "skipped (exists)"
    if args.dry_run:
        return "dry-run"
    out.parent.mkdir(parents=True, exist_ok=True)
    try:
        eleven(text, out, args.voice_id or os.environ.get("ELEVENLABS_VOICE_ID"), args.model)
        return "elevenlabs"
    except RuntimeError as err:
        if args.no_fallback:
            raise
        print(f"warning: {err}; falling back to Edge TTS", file=sys.stderr)
    edge(text, out, args.edge_voice)
    return "edge-tts"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--text")
    p.add_argument("--out", type=Path)
    p.add_argument("--beats", type=Path)
    p.add_argument("--outdir", type=Path)
    p.add_argument("--voice-id")
    p.add_argument("--model", default="eleven_multilingual_v2")
    p.add_argument("--edge-voice", default="en-US-GuyNeural")
    p.add_argument("--no-fallback", action="store_true", help="fail instead of falling back to Edge TTS")
    p.add_argument("--force", action="store_true")
    p.add_argument("--dry-run", action="store_true")
    args = p.parse_args()

    if args.beats:
        if not args.outdir:
            p.error("--beats requires --outdir")
        jobs = [(b["text"], args.outdir / f"{b['id']}.mp3") for b in json.loads(args.beats.read_text(encoding="utf-8"))]
    elif args.text and args.out:
        jobs = [(args.text, args.out)]
    else:
        p.error("give --text and --out, or --beats and --outdir")

    for text, out in jobs:
        try:
            print(f"{render(text, out, args):20} {out}")
        except RuntimeError as err:
            sys.exit(f"error: {err}")


if __name__ == "__main__":
    main()
