#!/usr/bin/env python3
"""Unit tests for the NitroClip smart clip pipeline (stdlib + optional Pillow)."""
from __future__ import annotations

import json
import os
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import smart_clip as sc  # noqa: E402


def mp4(payload: bytes = b"fake-mp4") -> bytes:
    ftyp = b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom"
    moov = b"\x00\x00\x00\x08moov"
    mdat = (len(payload) + 8).to_bytes(4, "big") + b"mdat" + payload
    return ftyp + moov + mdat


class PurePiecesTest(unittest.TestCase):
    def test_parse_clip_metadata(self):
        self.assertEqual(
            sc.parse_clip_metadata(Path("/home/me/Videos/nitroclip/Counter-Strike 2/3 kills on Mirage/Counter-Strike 2 - 3 kills on Mirage - 1m 30s · 16.12.05.mp4")),
            ("Counter-Strike 2", "3 kills on Mirage"),
        )
        self.assertEqual(sc.parse_clip_metadata(Path("/clips/Geometry Dash/Geometry Dash - 0m 45s.mp4")), ("Geometry Dash", None))
        self.assertEqual(sc.parse_clip_metadata(Path("/home/me/Videos/nitroclip/Desktop/clip_2026-12-28_12-00-00.mp4")), (None, "clip_2026-12-28_12-00-00"))
        self.assertEqual(sc.parse_clip_metadata(Path("/tmp/opencode/a-test.mp4")), (None, "a-test"))

    def test_title_from_transcript_and_detail(self):
        transcript = "oh my god no way I just hit that clutch shot across the map. we won the round!"
        title = sc.generate_title("Counter-Strike 2", "3 kills on Mirage", transcript, 90.0)
        self.assertTrue(title.startswith("Counter-Strike 2: "), title)
        self.assertNotIn("oh my god", title.lower())
        self.assertLessEqual(len(title), 90)
        # No usable transcript falls back to game + detail.
        self.assertEqual(sc.generate_title("Geometry Dash", "Stereo Madness", "", 45.0), "Geometry Dash: Stereo Madness")
        self.assertEqual(sc.generate_title("Geometry Dash", None, "", 45.0), "Geometry Dash highlight · 45s")
        self.assertEqual(sc.generate_title(None, None, "", 12.4), "Clip · 12s")
        # Keyword fallback if transcript is too fragmentary for a sentence.
        self.assertIn("victory", sc.generate_title("Game", None, "victory", 3.0).lower())

    def test_captions_and_formats(self):
        segments = [
            sc.Segment(0.0, 3.2, "hello everyone welcome to the clip"),
            sc.Segment(3.2, 4.0, "oh my god that was insane and unbelievable and absolutely incredible"),
            sc.Segment(4.0, 5.0, "bye"),
        ]
        cues = sc.caption_cues(segments, max_chars=24, max_lines=2)
        self.assertGreater(len(cues), len(segments))
        for cue in cues:
            self.assertLess(cue["start"], cue["end"])
            self.assertLessEqual(len(cue["text"]), 50)
        vtt = sc.cues_to_vtt(cues)
        srt = sc.cues_to_srt(cues)
        self.assertTrue(vtt.startswith("WEBVTT\n\n"))
        self.assertIn("00:00:00.000 -->", vtt)
        self.assertIn("1\n00:00:00,000 --> ", srt)

    def test_valid_mp4_box_walker(self):
        with tempfile.TemporaryDirectory() as tmp:
            good = Path(tmp) / "good.mp4"
            good.write_bytes(mp4(b"bytes"))
            self.assertTrue(sc.valid_mp4_file(good))
            truncated = Path(tmp) / "truncated.mp4"
            truncated.write_bytes(mp4(b"bytes")[:-3])
            self.assertFalse(sc.valid_mp4_file(truncated))
            no_mdat = Path(tmp) / "no-mdat.mp4"
            no_mdat.write_bytes(b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom\x00\x00\x00\x08moov")
            self.assertFalse(sc.valid_mp4_file(no_mdat))

    def test_webhook_env_selection_never_exposes_secret(self):
        with tempfile.TemporaryDirectory() as tmp:
            env = Path(tmp) / "discord.env"
            env.write_text('DISCORD_WEBHOOK_REPORTS="https://discord.example/reports"\n# comment\nDISCORD_WEBHOOK_MEDIA=https://discord.example/media\n')
            with mock.patch.dict(os.environ, {}, clear=False):
                os.environ.pop("SMART_CLIP_WEBHOOK_URL", None)
                os.environ.pop("DISCORD_WEBHOOK_REPORTS", None)
                os.environ.pop("DISCORD_WEBHOOK_MEDIA", None)
                self.assertEqual(sc.resolve_webhook("reports", env), "https://discord.example/reports")
                self.assertEqual(sc.resolve_webhook("media", env), "https://discord.example/media")
                self.assertIsNone(sc.resolve_webhook("alerts", env))
                self.assertEqual(sc.resolve_webhook("reports", env, "https://explicit"), "https://explicit")
        self.assertEqual(sc.read_env_value(Path("/definitely/missing"), "X"), None)

    def test_discord_embed(self):
        segs = [sc.Segment(0, 2, "a line of speech")]
        embed = sc.build_discord_embed(
            "Geometry Dash: Stereo Madness", "Geometry Dash", 65.0, "a line of speech", segs,
            "https://clips.nitrocmd.app/abc123", "https://clips.nitrocmd.app/t/abc123", uploaded=True,
        )
        self.assertEqual(embed["title"], "Geometry Dash: Stereo Madness")
        self.assertEqual(embed["url"], "https://clips.nitrocmd.app/abc123")
        self.assertEqual(embed["image"]["url"], "https://clips.nitrocmd.app/t/abc123")
        self.assertEqual(embed["color"], 0x86D8C6)
        self.assertIn("a line of speech", embed["description"])
        self.assertTrue(any(f["name"] == "Captions" and "1 cue" in f["value"] for f in embed["fields"]))
        # No speech and local-only run stays valid.
        embed = sc.build_discord_embed("Clip", None, 3.0, "", [], None, None, uploaded=False)
        self.assertNotIn("url", embed)
        self.assertNotIn("image", embed)
        self.assertIn("No speech", embed["description"])

    def test_clips_url_security(self):
        self.assertEqual(sc.clean_clips_url("https://clips.nitrocmd.app/"), "https://clips.nitrocmd.app")
        self.assertEqual(sc.clean_clips_url("http://127.0.0.1:8102"), "http://127.0.0.1:8102")
        self.assertEqual(sc.clean_clips_url("http://100.105.77.61:8102"), "http://100.105.77.61:8102")
        with self.assertRaises(sc.PipelineError):
            sc.clean_clips_url("http://clips.nitrocmd.app")
        with self.assertRaises(sc.PipelineError):
            sc.clean_clips_url("ftp://clips.nitrocmd.app")

    @unittest.skipUnless(__import__("importlib").util.find_spec("PIL"), "Pillow not installed")
    def test_thumbnail_generation(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "thumb.jpg"
            missing = Path(tmp) / "missing.mp4"  # no frame: gradient title card
            sc.make_thumbnail(missing, "Geometry Dash: Stereo Madness", "Geometry Dash", 65.0, 0.0, out)
            from PIL import Image
            with Image.open(out) as img:
                self.assertEqual(img.size, (1280, 720))
                self.assertEqual(img.format, "JPEG")
            self.assertGreater(out.stat().st_size, 1000)
            self.assertLess(out.stat().st_size, 5 << 20)


class MockClipsHandler(BaseHTTPRequestHandler):
    log_message = lambda self, *a: None

    def _send(self, status, payload, ctype="application/json"):
        body = payload if isinstance(payload, bytes) else json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length) if length else b""
        self.server.seen.append((self.command, self.path, dict(self.headers), body))
        if self.path == "/api/v1/uploaders":
            self._send(201, {"token": "u1.mock.uploader"})
        elif self.path == "/api/v1/uploads":
            data = json.loads(body)
            self.server.upload_meta = data
            self._send(201, {"ok": True, "id": "upload1234567890", "offset": 0, "size": data["size"]})
        elif self.path.endswith("/complete"):
            self._send(201, {
                "ok": True, "id": "abcdefghijklmnopqrstuvwx",
                "url": "https://clips.nitrocmd.app/abcdefghijklmnopqrstuvwx.mp4",
                "page_url": "https://clips.nitrocmd.app/abcdefghijklmnopqrstuvwx",
                "thumb_url": "https://clips.nitrocmd.app/t/abcdefghijklmnopqrstuvwx",
                "has_captions": True, "has_transcript": True,
            })
        elif self.path == "/single/api/v1/clips":
            self._send(201, {"id": "single", "page_url": "https://clips.nitrocmd.app/single"})
        else:
            self._send(404, {"error": "Not found"})

    def do_PUT(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length) if length else b""
        self.server.seen.append((self.command, self.path, dict(self.headers), body))
        if self.path.startswith("/old/"):
            self._send(404, {"error": "Not found"})
        elif self.path.startswith("/api/v1/uploads/"):
            # First chunk claims stored; test expects offsets from header.
            rng = self.headers.get("Content-Range", "")
            part = rng.split()[1].split("/")[0]
            end = int(part.split("-")[1])
            self._send(200, {"ok": True, "id": "upload1234567890", "offset": end + 1, "size": self.server.upload_meta["size"]})
        elif self.path.endswith("/thumb") or self.path.endswith("/captions"):
            self._send(200, {"ok": True})
        else:
            self._send(404, {"error": "Not found"})

    def do_DELETE(self):
        self.server.seen.append((self.command, self.path, dict(self.headers), b""))
        self._send(200, {"ok": True})


class ClipsClientTest(unittest.TestCase):
    def setUp(self):
        self.httpd = ThreadingHTTPServer(("127.0.0.1", 0), MockClipsHandler)
        self.httpd.seen = []
        self.httpd.upload_meta = {}
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self.thread.start()
        self.base = f"http://127.0.0.1:{self.httpd.server_address[1]}"

    def tearDown(self):
        self.httpd.shutdown()
        self.httpd.server_close()

    def test_resumable_upload_thumb_and_captions(self):
        with tempfile.TemporaryDirectory() as tmp:
            clip = Path(tmp) / "video.mp4"
            clip.write_bytes(mp4(b"x" * 1000))
            thumb = Path(tmp) / "thumb.jpg"
            thumb.write_bytes(b"\xff\xd8\xff\xff\xd9")
            client = sc.ClipsClient(self.base, "test-token")
            result = client.upload_video(clip, "Nice clip", "Minecraft", 1234, 720)
            self.assertEqual(result.id, "abcdefghijklmnopqrstuvwx")
            self.assertEqual(result.page_url, "https://clips.nitrocmd.app/abcdefghijklmnopqrstuvwx")
            client.upload_thumb(result.id, thumb)
            self.assertTrue(client.upload_captions(result.id, "hello", "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nhello\n"))
        paths = [(method, path) for method, path, _h, _b in self.httpd.seen]
        self.assertEqual(paths[0], ("POST", "/api/v1/uploads"))
        self.assertTrue(any(m == "PUT" and p.startswith("/api/v1/uploads/") for m, p in paths))
        self.assertIn(("POST", "/api/v1/uploads/upload1234567890/complete"), paths)
        self.assertIn(("PUT", "/api/v1/clips/abcdefghijklmnopqrstuvwx/thumb"), paths)
        self.assertIn(("PUT", "/api/v1/clips/abcdefghijklmnopqrstuvwx/captions"), paths)
        for _m, _p, headers, _b in self.httpd.seen:
            self.assertEqual(headers.get("Authorization"), "Bearer test-token")
        upload_meta = self.httpd.upload_meta
        self.assertEqual(upload_meta["title"], "Nice clip")
        self.assertEqual(upload_meta["game"], "Minecraft")
        self.assertEqual(upload_meta["expiry_hours"], 720)

    def test_falls_back_to_single_post_when_resumable_missing(self):
        # Point at base with /single prefix to reach mock's single endpoint.
        with tempfile.TemporaryDirectory() as tmp:
            clip = Path(tmp) / "video.mp4"
            clip.write_bytes(mp4(b"y" * 12))
            client = sc.ClipsClient(self.base + "/single", "tok")
            # A normal path returns 404 for /single/api/v1/uploads -> fallback.
            result = client.upload_video(clip, "Fallback", None, 100, 720)
            self.assertEqual(result.id, "single")

    def test_registers_anonymous_uploader_token(self):
        with tempfile.TemporaryDirectory() as tmp:
            token_file = Path(tmp) / "state" / "token"
            with mock.patch.dict(os.environ, {"XDG_STATE_HOME": tmp, "HOME": tmp}, clear=False):
                os.environ.pop("CLIPS_UPLOADER_TOKEN", None)
                os.environ.pop("SMART_CLIP_TOKEN_FILE", None)
                self.assertEqual(sc.resolve_uploader_token(None, token_file), "")
                # The token cache lives under the user's own state dir.
                self.assertTrue(str(sc.default_token_file()).startswith(tmp))
                client = sc.ClipsClient(self.base, "")
                token = client.register_uploader()
                self.assertEqual(token, "u1.mock.uploader")
                self.assertEqual(client.token, token)
                sc.save_uploader_token(token_file, token)
                self.assertEqual(sc.resolve_uploader_token(None, token_file), token)
                self.assertEqual(sc.resolve_uploader_token("explicit", token_file), "explicit")
                with self.assertRaises(sc.PipelineError):
                    sc.resolve_uploader_token("bad token", token_file)
                os.environ["CLIPS_UPLOADER_TOKEN"] = "env-token"
                self.assertEqual(sc.resolve_uploader_token(None, token_file), "env-token")

    def test_captions_404_is_old_server_not_fatal(self):
        client = sc.ClipsClient(self.base + "/old", "tok")
        self.assertFalse(client.upload_captions("missing", "hello", ""))


if __name__ == "__main__":
    unittest.main()
