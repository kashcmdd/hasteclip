# NitroClip smart clip pipeline

`smart_clip.py` turns a saved clip into a share-ready post using local tools
only (no paid API calls):

1. transcribes speech locally with **faster-whisper** (CPU, `small.en` by default)
2. writes a short title from the game, clip name and transcript
3. writes **WebVTT/SRT captions** and a plain-text transcript
4. renders a **1280x720 thumbnail** with the title over a representative frame
5. uploads the clip, thumbnail, captions and transcript to the NitroClip Clips
   service (`https://clips.nitrocmd.app`, resumable upload, or `--clips-url`)
6. posts a Discord embed through the existing homelab webhook setup
   (`/etc/homelab-discord.env`, `DISCORD_WEBHOOK_REPORTS` by default)

The Clips share page then shows the thumbnail, a caption track and a
collapsible transcript (`/c/<id>` WebVTT, `/x/<id>` text).

## Setup

Requires Python 3.10+ and the packages in `requirements.txt` (which also pull
in PyAV and NumPy). On the nitro homelab the venv lives at `~/ai/venv`, which
the existing transcription unit expects:

```bash
python3 -m venv ~/ai/venv
~/ai/venv/bin/pip install -r scripts/smart_clip/requirements.txt
```

The first run downloads the Whisper model into the Hugging Face cache. Pass
`--model tiny.en`/`base.en`/`small.en` (or `SMART_CLIP_MODEL`) to trade speed
for accuracy; use `--threads` to limit CPU use.

On Windows:

```powershell
py -3 -m venv .venv-smart
.venv-smart\Scripts\pip install -r scripts\smart_clip\requirements.txt
.venv-smart\Scripts\python scripts\smart_clip\smart_clip.py clip.mp4 --game "Geometry Dash"
```

ffmpeg is only needed when the clip isn't already a browser-playable H.264/AAC
MP4 or is larger than `--max-upload-mb` (default 95 MB); pass `--ffmpeg` or put
it on `PATH`.

## Usage

```bash
# Clips upload: mints/reuses an anonymous uploader token automatically
~/ai/venv/bin/python scripts/smart_clip/smart_clip.py \
  "/path/to/Game - 3 kills on Mirage - 1m 30s · 16.12.05.mp4" \
  --output-dir /tmp/smart-clip
```

Useful options:

- `--title "Custom title"` / `--game "Game"` override inferred metadata
- `--no-upload`, `--no-discord`, `--no-transcribe` for dry runs or partial runs
- `--webhook-channel reports|alerts|media` or `--webhook-url` for Discord
- `--expiry-hours 720` (0 = never, admin token only)
- `--json` for the complete result JSON; `--output-dir` keeps sidecars
  (`*.title.txt`, `*.transcript.txt`, `*.vtt`, `*.srt`, `*.thumbnail.jpg`, `*.smart.json`)
- `--clips-url http://127.0.0.1:8102` for a local server test
- `--clips-token` / `CLIPS_UPLOADER_TOKEN` / `--token-file` for an uploader
  token (the default mints one via `POST /api/v1/uploaders` and caches it in
  the user's app-data folder; it never uses the owner `CLIPS_TOKEN`)

Webhook resolution order: `--webhook-url`, `SMART_CLIP_WEBHOOK_URL`, the
matching `DISCORD_WEBHOOK_*` env variable, then the env file at
`--discord-env` (`/etc/homelab-discord.env` by default). The token/webhook are
never logged.

## Tests

```bash
~/ai/venv/bin/python scripts/smart_clip/test_smart_clip.py -v
```
