#!/usr/bin/env python3
"""NitroClip smart clip pipeline.

Takes a saved clip and, using only local tools:

  1. transcribes and times speech with faster-whisper (local CPU)
  2. writes a readable title from the game, clip name and transcript
  3. makes caption cues (WebVTT + SRT) and a transcript
  4. builds a 1280x720 thumbnail with the title over a representative frame
  5. uploads the clip, thumbnail, captions and transcript to the NitroClip
     Clips service (clips.nitrocmd.app by default)
  6. posts a Discord embed through the existing homelab webhook setup

Nothing is sent to a paid or hosted AI service.  The heavy dependencies
(faster-whisper, pillow) are optional at import time so the pure title/caption/
API pieces can be tested without them; running the full pipeline needs them
(see requirements.txt).

Example:
  python scripts/smart_clip/smart_clip.py clip.mp4 --game "Geometry Dash"
"""
from __future__ import annotations

import argparse
import base64
import http.client
import json
import os
import re
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request
from dataclasses import asdict, dataclass
from datetime import datetime, timezone
from pathlib import Path

DEFAULT_CLIPS_URL = os.environ.get("CLIPS_URL", "https://clips.nitrocmd.app")
DEFAULT_MODEL = os.environ.get("SMART_CLIP_MODEL", "small.en")
DEFAULT_THREADS = int(os.environ.get("SMART_CLIP_THREADS", str(min(8, os.cpu_count() or 4))))
DEFAULT_MAX_UPLOAD_MB = int(os.environ.get("SMART_CLIP_MAX_UPLOAD_MB", "95"))
DEFAULT_WEBHOOK_CHANNEL = os.environ.get("SMART_CLIP_WEBHOOK_CHANNEL", "reports")
DISCORD_ENV_DEFAULT = Path(os.environ.get("HOMELAB_DISCORD_ENV", "/etc/homelab-discord.env"))
MAX_THUMB_BYTES = 5 << 20
UPLOAD_CHUNK = 8 << 20

GENERIC_DIRS = {
    "clips", "clip", "desktop", "videos", "video", "nitroclip", "hasteclip",
    "recovered", ".writing", "tmp", "temp", "opencode", "shares", "uploads",
    "downloads", "download", "movies",
}
DURATION_RE = re.compile(r"^(?:\d+h\s*)?(?:\d+m\s*)?\d+s$")
ID_RE = re.compile(r"^[A-Za-z0-9_-]{20,64}$")
FILLERS = {
    "um", "umm", "uh", "uhh", "er", "erm", "like", "you", "know", "yeah", "yep",
    "okay", "ok", "so", "well", "right", "hmm", "actually", "basically", "literally",
}
STOPWORDS = FILLERS | {
    "a", "an", "the", "and", "or", "but", "if", "then", "than", "that", "this", "these", "those",
    "i", "i'm", "i've", "i'll", "i'd", "me", "my", "we", "we're", "we've", "us", "our", "you're",
    "you've", "your", "he", "she", "it", "it's", "its", "they", "they're", "them", "their", "there",
    "is", "are", "was", "were", "be", "been", "being", "am", "do", "does", "did", "have", "has", "had",
    "can", "could", "will", "would", "should", "may", "might", "must", "to", "of", "in", "on", "at",
    "for", "with", "from", "by", "about", "as", "into", "over", "after", "before", "up", "out", "off",
    "just", "got", "get", "go", "going", "gonna", "want", "wanna", "one", "two", "now", "here", "what",
    "when", "where", "who", "how", "why", "not", "no", "yes", "all", "some", "any", "very", "really",
    "don't", "doesn't", "didn't", "can't", "won't", "isn't", "aren't", "wasn't", "weren't", "let's",
    "that's", "what's", "there's", "he's", "she's", "we'll", "you'll", "i'll", "it'll", "gotta",
}
KEYWORD_WEIGHTS = {
    "clutch": 4, "ace": 4, "insane": 3, "unbelievable": 3, "crazy": 3, "no way": 3,
    "oh my god": 3, "what": 1, "how": 1, "why": 1, "win": 2, "won": 2, "victory": 3,
    "beat": 2, "boss": 2, "kill": 2, "kills": 2, "goal": 2, "save": 2, "saved": 2,
    "first": 2, "last": 2, "finally": 3, "best": 2, "worst": 2, "fail": 2, "failed": 2,
    "look": 1, "watch": 1, "check": 1, "holy": 3, "perfect": 3, "destroyed": 3,
    "flawless": 3, "record": 2, "double": 1, "triple": 2, "quad": 3, "defuse": 3,
    "bomb": 2, "round": 1, "match": 1, "game": 1, "level": 1, "jump": 1, "shot": 1,
}


class PipelineError(RuntimeError):
    """A failure with a short message safe to show the user."""


@dataclass
class Segment:
    start: float
    end: float
    text: str


@dataclass
class ClipInfo:
    duration: float = 0.0
    width: int = 0
    height: int = 0
    video_codec: str | None = None
    audio_codec: str | None = None
    has_video: bool = False
    has_audio: bool = False


@dataclass
class UploadResult:
    id: str
    url: str
    page_url: str
    thumb_url: str | None = None
    has_captions: bool = False
    has_transcript: bool = False


# ---------------------------------------------------------------------------
# Small helpers
# ---------------------------------------------------------------------------

def clip_text(text: str, limit: int) -> str:
    text = " ".join(str(text or "").split())
    if len(text) <= limit:
        return text
    cut = text[: max(0, limit - 1)]
    if " " in cut:
        cut = cut.rsplit(" ", 1)[0]
    return cut.rstrip(" ,.;:-") + "…"


def human_duration(seconds: float) -> str:
    seconds = max(0, int(round(seconds or 0)))
    m, s = divmod(seconds, 60)
    h, m = divmod(m, 60)
    if h:
        return f"{h}h {m}m {s}s"
    return f"{m}m {s:02d}s" if m else f"{s}s"


def parse_clip_metadata(path: Path) -> tuple[str | None, str | None]:
    """Best-effort (game, detail) from NitroClip's auto clip name and folder."""
    stem = path.stem
    main = stem.split(" · ")[0].strip()
    parts = [p.strip() for p in main.split(" - ") if p.strip()]
    if parts and DURATION_RE.match(parts[-1].replace(" ", "")):
        parts = parts[:-1]
    game: str | None = None
    detail: str | None = None
    parent = path.parent.name
    if len(parts) >= 2:
        game = parts[0].strip() or None
        detail = " - ".join(parts[1:]).strip() or None
    elif len(parts) == 1 and parts[0] not in ("Clip", "clip", "Desktop", "desktop"):
        if parent and parent.lower() == parts[0].lower():
            game = parts[0].strip() or None
        else:
            detail = parts[0].strip() or None
    if not game and parent and parent.lower() not in GENERIC_DIRS and not ID_RE.fullmatch(parent) and not parent.startswith("."):
        game = parent
    if game and game.lower() in ("desktop",):
        game = None
    return game, detail


def _sentence_case(text: str) -> str:
    text = text.strip()
    return text[:1].upper() + text[1:] if text else text


def generate_title(game: str | None, detail: str | None, transcript: str, duration: float) -> str:
    """Choose a short human title from the transcript, else game/detail/duration."""
    text = " ".join(str(transcript or "").split())
    sentences = [s.strip() for s in re.split(r"(?<=[.!?])\s+|\n+", text) if s.strip()]
    candidates: list[tuple[int, int, str]] = []
    for index, sentence in enumerate(sentences):
        cleaned = re.sub(r"\[[^\]]*\]|\([^)]*\)", " ", sentence)
        cleaned = " ".join(cleaned.split()).strip(" .,-—–:;\"'")
        # Drop spoken interjections at the start so the title starts with the hook.
        while True:
            stripped = re.sub(
                r"^(?:oh\s+my\s+god|no\s+way|what\s+the\s+(?:heck|hell|fuck)|let'?s\s+go|here\s+we\s+go)\b[\s,]*",
                "", cleaned, flags=re.IGNORECASE,
            ).strip()
            if stripped == cleaned:
                break
            cleaned = stripped
        words = re.findall(r"[A-Za-z0-9']+", cleaned)
        while words and words[0].lower().strip("'") in (FILLERS | {"but", "and", "so", "or", "because", "cause", "just", "then", "well"}):
            words.pop(0)
        if len(words) < 3:
            continue
        if len(words) > 12:
            words = words[:12]
        phrase = " ".join(words)
        low = phrase.lower()
        score = 0
        for key, weight in KEYWORD_WEIGHTS.items():
            if re.search(rf"\b{re.escape(key)}\b", low):
                score += weight
        if 4 <= len(words) <= 9:
            score += 3
        elif len(words) <= 11:
            score += 1
        if sentence.rstrip(".") != sentence:
            score += 1
        if index == 0:
            score += 1
        if re.search(r"\b(?:um+|uh+|like|yeah|okay)\b", low):
            score -= 3
        if len(words) >= 3:
            candidates.append((score, index, phrase))
    phrase = ""
    if candidates:
        candidates.sort(key=lambda item: (-item[0], item[1]))
        phrase = _sentence_case(candidates[0][2])
        phrase = re.sub(r"[,;:]+$", "", phrase)
    else:
        meaningful = [
            word for word in re.findall(r"[A-Za-z0-9']+", text)
            if word.lower() not in STOPWORDS and len(word) > 3
        ]
        if meaningful:
            phrase = _sentence_case(" ".join(meaningful[:5]))

    if phrase:
        title = phrase
        if game and game.lower() not in phrase.lower():
            title = f"{game}: {phrase}"
    elif detail:
        title = f"{game}: {detail}" if game and game.lower() not in detail.lower() else detail
    elif game:
        title = f"{game} highlight · {human_duration(duration)}"
    else:
        title = f"Clip · {human_duration(duration)}"
    return clip_text(title, 90)


# ---------------------------------------------------------------------------
# Captions
# ---------------------------------------------------------------------------

def _fmt_time(seconds: float, sep: str) -> str:
    ms = max(0, int(round(float(seconds) * 1000)))
    h, ms = divmod(ms, 3_600_000)
    m, ms = divmod(ms, 60_000)
    s, ms = divmod(ms, 1000)
    return f"{h:02d}:{m:02d}:{s:02d}{sep}{ms:03d}"


def _wrap_lines(text: str, max_chars: int = 42) -> list[str]:
    lines: list[str] = []
    current = ""
    for word in text.split():
        if not current:
            current = word
        elif len(current) + 1 + len(word) <= max_chars:
            current += " " + word
        else:
            lines.append(current)
            current = word
    if current:
        lines.append(current)
    return lines


def caption_cues(segments: list[Segment], max_chars: int = 42, max_lines: int = 2) -> list[dict]:
    cues: list[dict] = []
    for segment in segments:
        text = " ".join(segment.text.split())
        if not text:
            continue
        start = max(0.0, float(segment.start))
        end = max(start + 0.05, float(segment.end))
        lines = _wrap_lines(text, max_chars)
        chunks = [" ".join(lines[i : i + max_lines]) for i in range(0, len(lines), max_lines)]
        total_chars = max(1, sum(len(chunk) for chunk in chunks))
        duration = max(0.05, end - start)
        cursor = start
        for chunk in chunks:
            share = len(chunk) / total_chars
            cue_end = min(end, cursor + duration * share)
            if cue_end <= cursor:
                cue_end = cursor + 0.05
            cues.append({"start": round(cursor, 3), "end": round(cue_end, 3), "text": chunk})
            cursor = cue_end
    # Make sure every cue has positive duration after rounding and no overlap loses time.
    for i, cue in enumerate(cues):
        if cue["end"] <= cue["start"]:
            cue["end"] = round(cue["start"] + 0.05, 3)
        if i + 1 < len(cues) and cues[i + 1]["start"] < cue["end"]:
            cues[i + 1]["start"] = cue["end"]
    return cues


def cues_to_vtt(cues: list[dict]) -> str:
    import html as _html
    lines = ["WEBVTT", ""]
    for cue in cues:
        lines.append(f"{_fmt_time(cue['start'], '.')} --> {_fmt_time(cue['end'], '.')}")
        # Cue text is WebVTT markup: escape angle brackets/ampersands from speech.
        lines.append(_html.escape(cue["text"], quote=False))
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def cues_to_srt(cues: list[dict]) -> str:
    chunks = []
    for index, cue in enumerate(cues, 1):
        chunks.append(str(index))
        chunks.append(f"{_fmt_time(cue['start'], ',')} --> {_fmt_time(cue['end'], ',')}")
        chunks.append(cue["text"])
        chunks.append("")
    return "\n".join(chunks).rstrip() + "\n"


# ---------------------------------------------------------------------------
# Media probing / transcription / thumbnail / web copy
# ---------------------------------------------------------------------------

def probe_clip(path: Path) -> ClipInfo:
    try:
        import av
    except ImportError as exc:
        raise PipelineError("PyAV is missing; install scripts/smart_clip/requirements.txt") from exc
    info = ClipInfo()
    try:
        with av.open(str(path)) as container:
            if container.duration:
                info.duration = max(0.0, float(container.duration) / float(av.time_base))
            if container.streams.video:
                stream = container.streams.video[0]
                info.has_video = True
                info.width = int(stream.codec_context.width or 0)
                info.height = int(stream.codec_context.height or 0)
                info.video_codec = stream.codec_context.name
            if container.streams.audio:
                stream = container.streams.audio[0]
                info.has_audio = True
                info.audio_codec = stream.codec_context.name
    except Exception as exc:  # noqa: BLE001 - ffmpeg/PyAV errors vary
        raise PipelineError(f"couldn't read {path.name}: {exc}") from exc
    if info.duration <= 0:
        try:
            import av
            with av.open(str(path)) as container:
                for stream in container.streams:
                    if stream.duration and stream.time_base:
                        info.duration = max(info.duration, float(stream.duration * stream.time_base))
        except Exception:  # noqa: BLE001
            pass
    return info


def decode_audio(path: Path, rate: int = 16000):
    import av
    import numpy as np

    chunks = []
    with av.open(str(path)) as container:
        if not container.streams.audio:
            return np.zeros(0, dtype=np.float32)
        stream = container.streams.audio[0]
        resampler = av.AudioResampler(format="s16", layout="mono", rate=rate)
        for frame in container.decode(stream):
            for out in resampler.resample(frame):
                chunks.append(np.asarray(out.to_ndarray()).reshape(-1))
        for out in resampler.resample(None):
            chunks.append(np.asarray(out.to_ndarray()).reshape(-1))
    if not chunks:
        return np.zeros(0, dtype=np.float32)
    samples = np.concatenate(chunks)
    return samples.astype(np.float32) / 32768.0


def transcribe_clip(
    path: Path,
    model_name: str = DEFAULT_MODEL,
    threads: int = DEFAULT_THREADS,
    language: str | None = "en",
    compute_type: str = "int8",
) -> list[Segment]:
    try:
        from faster_whisper import WhisperModel
    except ImportError as exc:
        raise PipelineError("faster-whisper is missing; install scripts/smart_clip/requirements.txt") from exc
    audio = decode_audio(path)
    if audio.size == 0:
        return []
    model = WhisperModel(model_name, device="cpu", compute_type=compute_type, cpu_threads=max(1, int(threads)))
    kwargs = {
        "beam_size": 1,
        "vad_filter": True,
        "condition_on_previous_text": False,
    }
    if language:
        kwargs["language"] = language
    segments, _info = model.transcribe(audio, **kwargs)
    return [Segment(float(s.start), float(s.end), s.text.strip()) for s in segments if s.text.strip()]


def _extract_frame(path: Path, at: float):
    try:
        import av
    except ImportError:
        return None
    try:
        with av.open(str(path)) as container:
            if not container.streams.video:
                return None
            stream = container.streams.video[0]
            target = max(0.0, float(at))
            try:
                offset = int(target / float(stream.time_base))
                container.seek(offset, stream=stream, backward=True)
            except Exception:  # noqa: BLE001
                pass
            previous = None
            for index, frame in enumerate(container.decode(stream)):
                previous = frame
                frame_time = float(frame.time) if frame.time is not None else 0.0
                if frame_time + 0.001 >= target:
                    return frame.to_image()
                if index >= 240:
                    break
            return previous.to_image() if previous is not None else None
    except Exception:  # noqa: BLE001
        return None


def _find_font(size: int, bold: bool = False):
    try:
        from PIL import ImageFont
    except ImportError as exc:
        raise PipelineError("Pillow is missing; install scripts/smart_clip/requirements.txt") from exc
    names = (
        ["segoeuib.ttf", "arialbd.ttf", "DejaVuSans-Bold.ttf"] if bold
        else ["segoeui.ttf", "arial.ttf", "DejaVuSans.ttf"]
    )
    roots = [
        Path("C:/Windows/Fonts"),
        Path("/usr/share/fonts/truetype/dejavu"),
        Path("/usr/share/fonts/truetype/liberation"),
        Path("/System/Library/Fonts/Supplemental"),
        Path("/Library/Fonts"),
    ]
    for root in roots:
        for name in names:
            path = root / name
            if path.is_file():
                try:
                    return ImageFont.truetype(str(path), size=size)
                except OSError:
                    pass
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def make_thumbnail(
    clip: Path,
    title: str,
    game: str | None,
    duration: float,
    at: float,
    out_path: Path,
) -> Path:
    try:
        from PIL import Image, ImageDraw, ImageOps
    except ImportError as exc:
        raise PipelineError("Pillow is missing; install scripts/smart_clip/requirements.txt") from exc
    width, height = 1280, 720
    frame = _extract_frame(clip, at)
    if frame is not None:
        base = ImageOps.fit(frame.convert("RGB"), (width, height), method=Image.Resampling.LANCZOS)
    else:
        base = Image.new("RGB", (width, height), (7, 10, 16))
        draw = ImageDraw.Draw(base)
        for y in range(height):
            ratio = y / max(1, height - 1)
            colour = (
                int(7 + 10 * (1 - ratio)),
                int(10 + 15 * (1 - ratio)),
                int(16 + 22 * (1 - ratio)),
            )
            draw.line([(0, y), (width, y)], fill=colour)

    overlay = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    odraw = ImageDraw.Draw(overlay)
    for y in range(280, height):
        ratio = (y - 280) / max(1, height - 280)
        alpha = int(220 * (ratio ** 1.35))
        odraw.line([(0, y), (width, y)], fill=(3, 6, 11, alpha))
    composed = Image.alpha_composite(base.convert("RGBA"), overlay).convert("RGB")
    draw = ImageDraw.Draw(composed)

    # Night Chart accent mark top-left.
    badge_font = _find_font(22, bold=True)
    badge_text = "NitroClip"
    bbox = draw.textbbox((0, 0), badge_text, font=badge_font)
    badge_w = bbox[2] - bbox[0] + 34
    draw.rounded_rectangle((48, 40, 48 + badge_w, 86), radius=12, fill=(11, 17, 27), outline=(24, 34, 47), width=1)
    draw.rectangle((62, 56, 66, 70), fill=(134, 216, 198))
    draw.text((76, 49), badge_text, font=badge_font, fill=(233, 238, 245))

    # Wrap the title, shrinking until it fits three lines at most.
    max_width = width - 128
    title_font = None
    title_lines: list[str] = []
    for size in range(58, 35, -2):
        font = _find_font(size, bold=True)
        words = title.split()
        lines: list[str] = []
        current = ""
        for word in words:
            trial = f"{current} {word}".strip()
            if draw.textlength(trial, font=font) <= max_width:
                current = trial
            else:
                if current:
                    lines.append(current)
                current = word
        if current:
            lines.append(current)
        if len(lines) <= 3:
            title_font = font
            title_lines = lines
            break
    if title_font is None:
        title_font = _find_font(34, bold=True)
        title_lines = [clip_text(title, 48)]
    line_height = int(getattr(title_font, "size", 44) * 1.18)
    text_height = line_height * len(title_lines)
    title_y = height - 108 - text_height
    # Accent bar above the title.
    draw.rectangle((64, title_y - 18, 128, title_y - 13), fill=(134, 216, 198))
    y = title_y
    for line in title_lines:
        draw.text((65, y + 2), line, font=title_font, fill=(0, 0, 0))
        draw.text((64, y), line, font=title_font, fill=(233, 238, 245))
        y += line_height
    meta_bits = [part for part in (game, human_duration(duration)) if part]
    meta_text = "  ·  ".join(meta_bits) if meta_bits else "NitroClip"
    meta_font = _find_font(26)
    draw.text((64, height - 72), meta_text, font=meta_font, fill=(195, 206, 220))
    out_path.parent.mkdir(parents=True, exist_ok=True)
    composed.save(out_path, "JPEG", quality=88, optimize=True)
    if out_path.stat().st_size > MAX_THUMB_BYTES:
        composed.save(out_path, "JPEG", quality=78, optimize=True)
    return out_path


def valid_mp4_file(path: Path) -> bool:
    try:
        size = path.stat().st_size
        if size < 16:
            return False
        with path.open("rb") as fh:
            offset = 0
            saw_ftyp = saw_moov = saw_mdat = False
            while offset < size:
                if offset + 8 > size:
                    return False
                fh.seek(offset)
                header = fh.read(8)
                if len(header) < 8:
                    return False
                box_size = int.from_bytes(header[:4], "big")
                kind = header[4:8]
                header_len = 8
                if box_size == 1:
                    if offset + 16 > size:
                        return False
                    ext = fh.read(8)
                    if len(ext) < 8:
                        return False
                    box_size = int.from_bytes(ext, "big")
                    header_len = 16
                elif box_size == 0:
                    box_size = size - offset
                if box_size < header_len or offset + box_size > size:
                    return False
                if offset == 0:
                    if kind != b"ftyp":
                        return False
                    saw_ftyp = True
                elif kind in (b"moov", b"moof"):
                    saw_moov = True
                elif kind == b"mdat":
                    saw_mdat = True
                offset += box_size
            return offset == size and saw_ftyp and saw_moov and saw_mdat
    except OSError:
        return False


def _web_playable(path: Path) -> bool:
    try:
        import av
        with av.open(str(path)) as container:
            if not container.streams.video:
                return False
            video = container.streams.video[0]
            if video.codec_context.name != "h264":
                return False
            if container.streams.audio and container.streams.audio[0].codec_context.name != "aac":
                return False
            return True
    except Exception:  # noqa: BLE001
        return False


def _find_ffmpeg(explicit: str | None) -> str | None:
    for candidate in (explicit, os.environ.get("SMART_CLIP_FFMPEG")):
        if candidate and Path(candidate).is_file():
            return candidate
    found = shutil.which("ffmpeg")
    if found:
        return found
    # Common locations beside a Windows NitroClip install or on nitro's tools.
    local = os.environ.get("LOCALAPPDATA")
    if local:
        for name in ("NitroClip", "nitroclip"):
            for candidate in Path(local, name).glob("ffmpeg*.exe"):
                return str(candidate)
    return None


def prepare_web_clip(clip: Path, work: Path, max_bytes: int, duration: float, ffmpeg: str | None) -> Path:
    size = clip.stat().st_size
    if clip.suffix.lower() == ".mp4" and size <= max_bytes and valid_mp4_file(clip) and _web_playable(clip):
        return clip
    tool = _find_ffmpeg(ffmpeg)
    if not tool:
        raise PipelineError(
            "the clip needs a browser-playable MP4 copy, but ffmpeg wasn't found "
            "(install ffmpeg or pass --ffmpeg)"
        )
    out = work / "web.mp4"
    base_cmd = [
        tool, "-hide_banner", "-loglevel", "error", "-y", "-i", str(clip),
        "-map", "0:v:0", "-map", "0:a:0?",
        "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart",
    ]
    result = subprocess.run(base_cmd + ["-crf", "23", str(out)], capture_output=True, text=True)
    if result.returncode != 0 or not out.is_file():
        raise PipelineError(f"ffmpeg couldn't make the web copy: {result.stderr.strip()[:300]}")
    if out.stat().st_size > max_bytes and duration > 0:
        # Fit under the limit: give video the remaining bitrate after audio.
        delta = work / "web-small.mp4"
        kbps = max(500, int((max_bytes * 8 * 0.9) / 1000 / duration) - 128)
        cmd = [
            tool, "-hide_banner", "-loglevel", "error", "-y", "-i", str(clip),
            "-map", "0:v:0", "-map", "0:a:0?",
            "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p",
            "-b:v", f"{kbps}k", "-maxrate", f"{kbps}k", "-bufsize", f"{kbps * 2}k",
            "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart", str(delta),
        ]
        result = subprocess.run(cmd, capture_output=True, text=True)
        if result.returncode == 0 and delta.is_file():
            out = delta
    if not out.is_file() or out.stat().st_size > max_bytes:
        raise PipelineError(f"couldn't make the clip fit under {max_bytes // (1 << 20)} MB; trim it first")
    return out


# ---------------------------------------------------------------------------
# Environment / webhook / Clips service
# ---------------------------------------------------------------------------

def read_env_value(path: Path, key: str) -> str | None:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return None
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        name, value = line.split("=", 1)
        if name.strip() == key:
            return value.strip().strip('"').strip("'")
    return None


def default_token_file() -> Path:
    """Where this user's minted anonymous Clips uploader token is cached."""
    override = os.environ.get("SMART_CLIP_TOKEN_FILE")
    if override:
        return Path(override).expanduser()
    if os.name == "nt":
        base = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
        return Path(base) / "nitroclip" / "smart-uploader-token"
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Application Support" / "nitroclip" / "smart-uploader-token"
    base = os.environ.get("XDG_STATE_HOME") or str(Path.home() / ".local" / "state")
    return Path(base) / "nitroclip" / "smart-uploader-token"


def read_uploader_token(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8").strip()
    except OSError:
        return ""


def save_uploader_token(path: Path, token: str) -> None:
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(token.strip() + "\n", encoding="utf-8")
        if os.name != "nt":
            os.chmod(path, 0o600)
    except OSError:
        pass


def resolve_uploader_token(explicit: str | None, token_file: Path) -> str:
    """An uploader token from --clips-token, the environment, or the cache.

    The pipeline never needs the admin/owner CLIPS_TOKEN: it registers or
    reuses an anonymous uploader token (POST /api/v1/uploaders).
    """
    token = (
        explicit
        or os.environ.get("CLIPS_UPLOADER_TOKEN")
        or read_uploader_token(token_file)
        or ""
    ).strip()
    if any(ch.isspace() for ch in token):
        raise PipelineError("the Clips uploader token contains spaces or line breaks")
    return token


def _private_http_host(url: str) -> bool:
    rest = url.split("://", 1)[1] if "://" in url else ""
    hostport = rest.split("/", 1)[0]
    host = hostport
    if hostport.startswith("["):
        host = hostport[1:].split("]", 1)[0]
    elif ":" in hostport:
        host = hostport.rsplit(":", 1)[0]
    if host.lower() == "localhost" or host.lower().endswith((".localhost", ".local")):
        return True
    try:
        import ipaddress
        ip = ipaddress.ip_address(host)
    except ValueError:
        return False
    return bool(
        ip.is_loopback or ip.is_private or ip.is_link_local
        or (ip.version == 4 and ip.packed[0] == 100 and 64 <= ip.packed[1] <= 127)
    )


def clean_clips_url(raw: str) -> str:
    url = (raw or "").strip().rstrip("/")
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme not in ("http", "https") or not parsed.hostname or any(ch.isspace() for ch in url):
        raise PipelineError("the Clips URL must start with https:// (or http:// on a private network)")
    if parsed.scheme == "http" and not _private_http_host(url):
        raise PipelineError("Clips upload tokens are only sent over http:// to localhost or private addresses; use https://")
    return url


class ClipsError(PipelineError):
    def __init__(self, status: int, message: str, payload: dict | None = None):
        super().__init__(message)
        self.status = status
        self.payload = payload or {}


class ClipsClient:
    def __init__(self, base_url: str, token: str, timeout: float = 60.0):
        self.base = clean_clips_url(base_url)
        self.token = token.strip()
        self.timeout = timeout

    def _request(
        self,
        method: str,
        path: str,
        body: bytes | None = None,
        headers: dict[str, str] | None = None,
        timeout: float | None = None,
        expect: tuple[int, ...] = (200, 201),
    ) -> tuple[int, dict[str, str], bytes]:
        parsed = urllib.parse.urlsplit(self.base)
        conn_cls = http.client.HTTPSConnection if parsed.scheme == "https" else http.client.HTTPConnection
        port = parsed.port
        kwargs = {"timeout": timeout or self.timeout}
        if parsed.scheme == "https":
            kwargs["context"] = ssl.create_default_context()
        conn = conn_cls(parsed.hostname, port, **kwargs)
        req_path = parsed.path.rstrip("/") + path
        hdrs = {"User-Agent": "NitroClip-smart-pipeline/1.0"}
        if self.token:
            hdrs["Authorization"] = f"Bearer {self.token}"
        hdrs.update(headers or {})
        if body is not None and not any(k.lower() == "content-length" for k in hdrs):
            hdrs["Content-Length"] = str(len(body))
        try:
            conn.request(method, req_path, body=body, headers=hdrs)
            response = conn.getresponse()
            data = response.read()
            status = response.status
            response_headers = {k.lower(): v for k, v in response.getheaders()}
        except (OSError, http.client.HTTPException) as exc:
            raise ClipsError(0, f"couldn't reach the Clips server: {exc}") from exc
        finally:
            conn.close()
        if status not in expect:
            message = f"Clips server answered {status}"
            payload: dict = {}
            try:
                parsed_body = json.loads(data.decode("utf-8"))
                if isinstance(parsed_body, dict):
                    payload = parsed_body
                    if isinstance(parsed_body.get("error"), str) and parsed_body["error"].strip():
                        message = parsed_body["error"].strip().rstrip(".")
            except (ValueError, UnicodeDecodeError):
                pass
            raise ClipsError(status, message, payload)
        return status, response_headers, data

    def _json(self, method: str, path: str, payload: dict | None = None, expect=(200, 201), timeout=None):
        body = None
        headers = {}
        if payload is not None:
            body = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
            headers["Content-Type"] = "application/json"
        _, _, data = self._request(method, path, body=body, headers=headers, expect=expect, timeout=timeout)
        try:
            return json.loads(data.decode("utf-8")) if data else {}
        except (ValueError, UnicodeDecodeError) as exc:
            raise PipelineError(f"the Clips server sent an unexpected answer: {exc}") from exc

    def register_uploader(self) -> str:
        """Mint a fresh anonymous uploader token for this client."""
        body = json.dumps({"client": "NitroClip smart pipeline"}, separators=(",", ":")).encode("utf-8")
        _, _, data = self._request(
            "POST",
            "/api/v1/uploaders",
            body=body,
            headers={"Content-Type": "application/json"},
            expect=(200, 201),
            timeout=30,
        )
        try:
            token = str(json.loads(data.decode("utf-8")).get("token") or "").strip()
        except (ValueError, UnicodeDecodeError) as exc:
            raise PipelineError(f"the Clips server sent an unexpected uploader answer: {exc}") from exc
        if not token or any(ch.isspace() for ch in token):
            raise PipelineError("the Clips server didn't return an uploader token")
        self.token = token
        return token

    def _upload_single(self, clip: Path, title: str, game: str | None, duration_ms: int, expiry_hours: int) -> dict:
        parsed = urllib.parse.urlsplit(self.base)
        conn_cls = http.client.HTTPSConnection if parsed.scheme == "https" else http.client.HTTPConnection
        kwargs = {"timeout": 600}
        if parsed.scheme == "https":
            kwargs["context"] = ssl.create_default_context()
        conn = conn_cls(parsed.hostname, parsed.port, **kwargs)
        size = clip.stat().st_size
        headers = {
            "Authorization": f"Bearer {self.token}",
            "User-Agent": "NitroClip-smart-pipeline/1.0",
            "Content-Type": "video/mp4",
            "Content-Length": str(size),
            "X-Clip-Title": base64.b64encode(title.encode("utf-8")).decode("ascii"),
            "X-Clip-Duration-Ms": str(duration_ms),
            "X-Clip-Expires-Hours": str(expiry_hours),
        }
        if game:
            headers["X-Clip-Game"] = base64.b64encode(game.encode("utf-8")).decode("ascii")
        req_path = parsed.path.rstrip("/") + "/api/v1/clips"
        try:
            conn.putrequest("POST", req_path)
            for key, value in headers.items():
                conn.putheader(key, value)
            conn.endheaders()
            with clip.open("rb") as fh:
                while True:
                    block = fh.read(1 << 20)
                    if not block:
                        break
                    conn.send(block)
            response = conn.getresponse()
            data = response.read()
            status = response.status
        except (OSError, http.client.HTTPException) as exc:
            raise ClipsError(0, f"upload failed: {exc}") from exc
        finally:
            conn.close()
        if status not in (200, 201):
            message = f"Clips server answered {status}"
            try:
                payload = json.loads(data.decode("utf-8"))
                if isinstance(payload, dict) and isinstance(payload.get("error"), str):
                    message = payload["error"].strip().rstrip(".")
            except Exception:  # noqa: BLE001
                payload = {}
            raise ClipsError(status, message, payload if isinstance(payload, dict) else {})
        return json.loads(data.decode("utf-8"))

    def upload_video(
        self,
        clip: Path,
        title: str,
        game: str | None,
        duration_ms: int,
        expiry_hours: int = 720,
        progress: bool = False,
    ) -> UploadResult:
        size = clip.stat().st_size
        try:
            start = self._json(
                "POST",
                "/api/v1/uploads",
                {"size": size, "title": title, "game": game, "duration_ms": duration_ms, "expiry_hours": expiry_hours},
                expect=(200, 201),
            )
        except ClipsError as exc:
            if exc.status in (404, 405):
                result = self._upload_single(clip, title, game, duration_ms, expiry_hours)
                return self._parse_upload(result)
            raise
        upload_id = str(start.get("id") or "")
        if not upload_id:
            raise PipelineError("the Clips server didn't return an upload session")
        offset = int(start.get("offset") or 0)
        try:
            with clip.open("rb") as fh:
                while offset < size:
                    fh.seek(offset)
                    data = fh.read(min(UPLOAD_CHUNK, size - offset))
                    if not data:
                        raise PipelineError("the clip ended before its upload completed")
                    end = offset + len(data) - 1
                    attempts = 0
                    while True:
                        attempts += 1
                        try:
                            answer = self._put_chunk(upload_id, offset, end, size, data)
                            offset = int(answer.get("offset") or (offset + len(data)))
                            break
                        except ClipsError as exc:
                            if exc.status == 409:
                                offset = int(exc.payload.get("offset") or 0)
                                break
                            if exc.status in (408, 425, 429) or exc.status >= 500 or (exc.status == 0 and attempts < 4):
                                if attempts >= 4:
                                    raise
                                time.sleep(0.5 * attempts)
                                continue
                            raise
                    if progress:
                        print(f"  uploaded {min(offset, size) / max(1, size) * 100:.0f}%", file=sys.stderr)
            result = self._json(
                "POST",
                f"/api/v1/uploads/{upload_id}/complete",
                payload=None,
                expect=(200, 201),
            )
            return self._parse_upload(result)
        except Exception:
            try:
                self._request("DELETE", f"/api/v1/uploads/{upload_id}", expect=(200, 204, 404))
            except Exception:  # noqa: BLE001
                pass
            raise

    def _put_chunk(self, upload_id: str, start: int, end: int, total: int, data: bytes) -> dict:
        headers = {
            "Content-Type": "application/octet-stream",
            "Content-Range": f"bytes {start}-{end}/{total}",
        }
        _, _, body = self._request(
            "PUT",
            f"/api/v1/uploads/{upload_id}",
            body=data,
            headers=headers,
            expect=(200,),
            timeout=180,
        )
        try:
            return json.loads(body.decode("utf-8")) if body else {}
        except (ValueError, UnicodeDecodeError):
            return {"offset": end + 1}

    @staticmethod
    def _parse_upload(result: dict) -> UploadResult:
        clip_id = str(result.get("id") or "")
        if not clip_id:
            raise PipelineError("the Clips server didn't return a clip id")
        page_url = str(result.get("page_url") or result.get("url") or "")
        video_url = str(result.get("url") or result.get("video_url") or "")
        if not page_url and not video_url:
            raise PipelineError("the Clips server didn't return a share link")
        return UploadResult(
            id=clip_id,
            url=video_url or page_url,
            page_url=page_url or video_url,
            thumb_url=result.get("thumb_url") if isinstance(result.get("thumb_url"), str) else None,
            has_captions=bool(result.get("has_captions")),
            has_transcript=bool(result.get("has_transcript")),
        )

    def upload_thumb(self, clip_id: str, thumb: Path) -> dict:
        data = thumb.read_bytes()
        _, _, body = self._request(
            "PUT",
            f"/api/v1/clips/{clip_id}/thumb",
            body=data,
            headers={"Content-Type": "image/jpeg"},
            expect=(200,),
            timeout=60,
        )
        try:
            return json.loads(body.decode("utf-8")) if body else {}
        except (ValueError, UnicodeDecodeError):
            return {}

    def upload_captions(self, clip_id: str, transcript: str, vtt: str) -> bool:
        payload = {"transcript": transcript, "vtt": vtt}
        body = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        try:
            _, _, raw = self._request(
                "PUT",
                f"/api/v1/clips/{clip_id}/captions",
                body=body,
                headers={"Content-Type": "application/json"},
                expect=(200,),
                timeout=60,
            )
        except ClipsError as exc:
            if exc.status in (404, 405):
                return False  # older server: clip and thumbnail still uploaded
            raise
        return True

    def delete_clip(self, clip_id: str) -> None:
        self._request("DELETE", f"/api/v1/clips/{clip_id}", expect=(200,))


def resolve_webhook(channel: str, env_path: Path, explicit: str | None = None) -> str | None:
    if explicit and explicit.strip():
        return explicit.strip()
    env_direct = os.environ.get("SMART_CLIP_WEBHOOK_URL")
    if env_direct and env_direct.strip():
        return env_direct.strip()
    names = {
        "reports": "DISCORD_WEBHOOK_REPORTS",
        "report": "DISCORD_WEBHOOK_REPORTS",
        "alerts": "DISCORD_WEBHOOK_ALERTS",
        "alert": "DISCORD_WEBHOOK_ALERTS",
        "media": "DISCORD_WEBHOOK_MEDIA",
    }
    var = names.get((channel or "reports").lower())
    if not var:
        raise PipelineError(f"unknown webhook channel {channel!r} (use reports, alerts or media)")
    value = os.environ.get(var) or read_env_value(env_path, var)
    return value.strip() if value and value.strip() else None


def build_discord_embed(
    title: str,
    game: str | None,
    duration: float,
    transcript: str,
    segments: list[Segment],
    page_url: str | None,
    thumb_url: str | None,
    *,
    uploaded: bool,
) -> dict:
    fields = []
    if game:
        fields.append({"name": "Game", "value": clip_text(game, 80), "inline": True})
    fields.append({"name": "Duration", "value": human_duration(duration), "inline": True})
    fields.append({
        "name": "Captions",
        "value": (f"{len(segments)} cue" + ("" if len(segments) == 1 else "s")) if segments else "None detected",
        "inline": True,
    })
    if uploaded and page_url:
        fields.append({"name": "Share link", "value": clip_text(page_url, 300), "inline": False})
    transcript_text = transcript.strip()
    description = (
        f"**Transcript**\n{clip_text(transcript_text, 700)}"
        if transcript_text else "No speech detected in this clip."
    )
    embed: dict = {
        "title": clip_text(title, 256),
        "description": description,
        "color": 0x86D8C6,
        "fields": fields,
        "footer": {"text": "nitro · NitroClip smart clip"},
        "timestamp": datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z"),
    }
    if uploaded and page_url and page_url.startswith(("http://", "https://")):
        embed["url"] = page_url
    if uploaded and thumb_url and thumb_url.startswith(("http://", "https://")):
        embed["image"] = {"url": thumb_url}
    return embed


def post_discord(webhook_url: str, embed: dict, timeout: int = 15) -> None:
    payload = {"embeds": [embed], "allowed_mentions": {"parse": []}}
    request = urllib.request.Request(
        webhook_url,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json", "User-Agent": "nitroclip-smart-pipeline/1.0"},
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        if response.status not in (200, 204):
            raise RuntimeError(f"Discord answered {response.status}")


# ---------------------------------------------------------------------------
# Pipeline
# ---------------------------------------------------------------------------

def _choose_frame_time(duration: float, segments: list[Segment]) -> float:
    if duration <= 0:
        return 0.0
    if segments:
        # Prefer the middle of the longest spoken cue, slightly before center.
        longest = max(segments, key=lambda seg: max(0.0, seg.end - seg.start))
        at = (longest.start + longest.end) / 2.0
        if 0 <= at <= duration:
            return at
    return duration * 0.35


def run_pipeline(args: argparse.Namespace) -> dict:
    clip = Path(args.clip).expanduser().resolve()
    if not clip.is_file():
        raise PipelineError(f"clip not found: {clip}")
    out_dir = Path(args.output_dir).expanduser().resolve() if args.output_dir else None
    work_dir = Path(tempfile.mkdtemp(prefix="nitroclip-smart-"))
    try:
        info = probe_clip(clip)
        game = args.game.strip() if args.game else None
        detail = None
        parsed_game, parsed_detail = parse_clip_metadata(clip)
        if not game:
            game = parsed_game
        detail = parsed_detail

        segments: list[Segment] = []
        if not args.no_transcribe and info.has_audio:
            print(f"transcribing with faster-whisper ({args.model})…", file=sys.stderr)
            segments = transcribe_clip(
                clip,
                model_name=args.model,
                threads=args.threads,
                language=args.language or None,
                compute_type=args.compute_type,
            )
        transcript = " ".join(seg.text for seg in segments).strip()
        cues = caption_cues(segments)
        vtt = cues_to_vtt(cues) if cues else ""
        srt = cues_to_srt(cues) if cues else ""
        title = args.title.strip() if args.title else generate_title(game, detail, transcript, info.duration)
        if not title:
            title = clip.stem or "NitroClip clip"

        thumb_path = work_dir / "thumb.jpg"
        frame_at = _choose_frame_time(info.duration, segments)
        make_thumbnail(clip, title, game, info.duration, frame_at, thumb_path)

        upload: UploadResult | None = None
        captions_uploaded = False
        discord_status = "skipped"
        sidecars: dict[str, str] = {}
        if out_dir:
            out_dir.mkdir(parents=True, exist_ok=True)
            stem = clip.stem
            files = {
                "title_path": out_dir / f"{stem}.title.txt",
                "transcript_path": out_dir / f"{stem}.transcript.txt",
                "vtt_path": out_dir / f"{stem}.vtt",
                "srt_path": out_dir / f"{stem}.srt",
                "thumbnail_path": out_dir / f"{stem}.thumbnail.jpg",
            }
            files["title_path"].write_text(title + "\n", encoding="utf-8")
            files["transcript_path"].write_text((transcript + "\n") if transcript else "", encoding="utf-8")
            files["vtt_path"].write_text(vtt, encoding="utf-8")
            files["srt_path"].write_text(srt, encoding="utf-8")
            shutil.copyfile(thumb_path, files["thumbnail_path"])
            sidecars = {key: str(value) for key, value in files.items()}
        else:
            sidecars = {"thumbnail_path": str(thumb_path)}

        if not args.no_upload:
            token_file = Path(args.token_file).expanduser()
            token = resolve_uploader_token(args.clips_token, token_file)
            client = ClipsClient(args.clips_url, token)
            if not token:
                token = client.register_uploader()
                save_uploader_token(token_file, token)
            max_bytes = int(args.max_upload_mb) << 20
            upload_clip = prepare_web_clip(clip, work_dir, max_bytes, info.duration, args.ffmpeg)
            if upload_clip != clip and not (info.duration > 0):
                info2 = probe_clip(upload_clip)
                if info.duration <= 0:
                    info.duration = info2.duration
            duration_ms = int(round(max(0.0, info.duration) * 1000))
            print(f"uploading to {args.clips_url}…", file=sys.stderr)

            def upload_once():
                result = client.upload_video(
                    upload_clip,
                    title,
                    game,
                    duration_ms,
                    expiry_hours=args.expiry_hours,
                    progress=not args.quiet,
                )
                client.upload_thumb(result.id, thumb_path)
                if result.page_url and not result.thumb_url:
                    parsed = urllib.parse.urlsplit(result.page_url)
                    result.thumb_url = f"{parsed.scheme}://{parsed.netloc}/t/{result.id}"
                captioned = False
                if vtt or transcript:
                    captioned = client.upload_captions(result.id, transcript, vtt)
                    result.has_captions = captioned and bool(vtt)
                    result.has_transcript = captioned and bool(transcript)
                return result, captioned

            try:
                upload, captions_uploaded = upload_once()
            except ClipsError as exc:
                # A cached uploader token can be revoked/expired or unknown to
                # a server that lost its registry: mint a fresh one once.
                if exc.status in (401, 403) and not args.clips_token:
                    token = client.register_uploader()
                    save_uploader_token(token_file, token)
                    upload, captions_uploaded = upload_once()
                else:
                    raise
            if not captions_uploaded and (vtt or transcript):
                print("warning: this Clips server has no captions endpoint; captions stayed local", file=sys.stderr)

        if not args.no_discord:
            webhook = resolve_webhook(args.webhook_channel, Path(args.discord_env), args.webhook_url)
            if webhook:
                embed = build_discord_embed(
                    title,
                    game,
                    info.duration,
                    transcript,
                    segments,
                    upload.page_url if upload else None,
                    upload.thumb_url if upload else None,
                    uploaded=upload is not None,
                )
                try:
                    post_discord(webhook, embed)
                    discord_status = "posted"
                except Exception as exc:  # noqa: BLE001
                    discord_status = f"failed: {exc}"
                    print(f"warning: Discord notification failed: {exc}", file=sys.stderr)
            else:
                discord_status = "no webhook configured"
                print("warning: no Discord webhook found; skipped notification", file=sys.stderr)

        result = {
            "clip": str(clip),
            "title": title,
            "game": game,
            "detail": detail,
            "duration": info.duration,
            "duration_ms": int(round(info.duration * 1000)),
            "width": info.width,
            "height": info.height,
            "transcript": transcript,
            "cue_count": len(cues),
            "caption_cues": cues,
            "sidecars": sidecars,
            "upload": asdict(upload) if upload else None,
            "captions_uploaded": captions_uploaded,
            "discord": discord_status,
        }
        if out_dir:
            (out_dir / f"{clip.stem}.smart.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        return result
    finally:
        if not getattr(args, "keep_temp", False):
            shutil.rmtree(work_dir, ignore_errors=True)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="NitroClip smart clip pipeline")
    parser.add_argument("clip", help="saved clip to process (mp4/mov/mkv/webm)")
    parser.add_argument("--title", help="use this title instead of generating one")
    parser.add_argument("--game", help="game name (otherwise inferred from the clip name/folder)")
    parser.add_argument("--model", default=DEFAULT_MODEL, help=f"faster-whisper model (default: {DEFAULT_MODEL})")
    parser.add_argument("--language", default="en", help="spoken language code, or 'auto' to detect (default: en)")
    parser.add_argument("--threads", type=int, default=DEFAULT_THREADS, help=f"CPU threads (default: {DEFAULT_THREADS})")
    parser.add_argument("--compute-type", default="int8", help="ctranslate2 compute type (default: int8)")
    parser.add_argument("--clips-url", default=DEFAULT_CLIPS_URL, help=f"Clips service URL (default: {DEFAULT_CLIPS_URL})")
    parser.add_argument("--clips-token", help="Clips uploader token (default: mint/reuse an anonymous uploader token)")
    parser.add_argument("--token-file", default=str(default_token_file()), help="cache file for the minted uploader token")
    parser.add_argument("--expiry-hours", type=int, default=720, help="link expiry in hours, 0 = never with admin token (default: 720)")
    parser.add_argument("--max-upload-mb", type=int, default=DEFAULT_MAX_UPLOAD_MB, help=f"maximum upload size (default: {DEFAULT_MAX_UPLOAD_MB})")
    parser.add_argument("--ffmpeg", help="ffmpeg binary for making a browser-playable clip when needed")
    parser.add_argument("--output-dir", help="keep title/transcript/VTT/SRT/thumbnail/JSON sidecars in this folder")
    parser.add_argument("--webhook-channel", default=DEFAULT_WEBHOOK_CHANNEL, help="reports, alerts or media (default: reports)")
    parser.add_argument("--webhook-url", help="Discord webhook URL (otherwise read from the existing homelab env)")
    parser.add_argument("--discord-env", default=str(DISCORD_ENV_DEFAULT), help="homelab Discord webhook env file")
    parser.add_argument("--no-transcribe", action="store_true", help="skip speech recognition")
    parser.add_argument("--no-upload", action="store_true", help="don't upload to the Clips service")
    parser.add_argument("--no-discord", action="store_true", help="don't post the Discord embed")
    parser.add_argument("--quiet", action="store_true", help="less progress output")
    parser.add_argument("--json", action="store_true", help="print the result as JSON")
    parser.add_argument("--keep-temp", action="store_true", help="keep the temporary working folder")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    if args.language and args.language.lower() == "auto":
        args.language = None
    try:
        result = run_pipeline(args)
    except PipelineError as exc:
        print(f"smart-clip: {exc}", file=sys.stderr)
        return 1
    if args.json:
        print(json.dumps(result, ensure_ascii=False))
    else:
        print(f"Title: {result['title']}")
        if result.get("game"):
            print(f"Game: {result['game']}")
        print(f"Duration: {human_duration(result['duration'])}")
        if result.get("transcript"):
            print(f"Transcript ({result['cue_count']} cues): {clip_text(result['transcript'], 240)}")
        else:
            print("Transcript: none detected")
        if result.get("sidecars"):
            for key, value in result["sidecars"].items():
                print(f"{key.replace('_path', '').title()}: {value}")
        upload = result.get("upload")
        if upload:
            print(f"Share page: {upload['page_url']}")
            print(f"Captions uploaded: {result.get('captions_uploaded')}")
        print(f"Discord: {result.get('discord')}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
