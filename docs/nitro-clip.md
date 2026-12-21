# NitroClip fork

NitroClip is an unofficial fork of [HasteClip](https://github.com/hasteclip/hasteclip)
by Kaillr, for the `nitro` homelab. It stays public under **GPL-3.0-or-later**
with its source here; the HasteClip name and horse icon are not used as the
fork's branding (see upstream `TRADEMARKS.md`).

## Platform status

| Feature | Windows | macOS | Linux |
|---|---|---|---|
| Nitro branding, Night Chart theme, new app/tray icons | written; built/tested in CI and on the gaming PC | written; compiles/tests in CI, not run | written; compiles/tests in CI, not run |
| Share → Share to Nitro + Settings → Nitro share | written; built/tested in CI and on the gaming PC | written; compiles/tests in CI, not run | written; compiles/tests in CI, not run |
| Auto-updater pointed at fork releases | written; Velopack from fork releases | code points at fork releases; no mac artifacts published | code points at fork releases; no Linux artifacts published |
| NitroWake “jarvis give me a blumbkin” listener (`wake/`) | written; self-test/unit tests on CI and PC; runs offline via Windows SAPI/System.Speech | not provided (Windows-only system speech engine) | not provided |

## What changed from upstream

- **Branding and theme.** UI chrome, tray tooltips/menus, About/license text
  and window title say **NitroClip** (with HasteClip attribution kept). The
  default look is the Nitro **Night Chart** dark palette matching the homelab:
  ink-navy surfaces (`#070a10`/`#0b111b`), meridian accent (`#86d8c6`),
  amber highlight (`#d9a45c`), cool chalk text. **Settings → App →
  Appearance** also includes **LE SSERAFIM**, a midnight-plum Y2K dark theme
  with hot pink (`#ff4fb8`), electric cyan (`#5ce1e6`) and lavender chrome,
  plus a LE SSERAFIM CRAZY-era backdrop (the user-supplied photo cover-fitted
  with a hot-pink/electric-cyan tint, sheen and vignette) painted behind the
  app chrome. Windows uses a built-in title bar with orange/green/red window
  buttons (minimise, maximise/restore, close). Icons are generated from the
  Nitro constellation mark by `scripts/nitro_icons.py` (pure Python, no image
  libraries): app `.ico`/PNG, Linux glyph sizes, tray idle/clipping/recording/
  streaming states and macOS tray masks. HasteClip's own voice trigger
  (“HasteClip that”) is deliberately unchanged.
- **Share with a link.** Library and player share menus have one **Share with a link…** item.
  It packages the clip as a browser-playable MP4 (remux/no metadata loss,
  same H.264/AAC check as upstream links), generates a preview JPEG, and
  uploads it to the NitroClip share service using the server URL and bearer
  token, automatically registered with the default server
  `https://clips.nitrocmd.app` on first share so there is no token setup. The upload is one-shot: the master clip stays
  on the PC. On success the public link `https://clips.nitrocmd.app/<id>` is
  copied to the clipboard and shown in a dialog with Copy and Revoke link
  actions. The token is sent only in the `Authorization` header and is never
  logged or put in a URL. Upstream “Share with a link” is untouched.
- **NitroWake wake phrase.** `wake/` contains a small self-contained .NET 9
  Windows tray app (`NitroWake.exe`, `System.Speech`) bundled into the NitroClip
  Windows installer/portable package and auto-installed, auto-started (per-user
  Run key) and removed on uninstall so there is no manual setup step. It listens offline for
  **“jarvis give me a blumbkin”** (pronounced *blum-kin*) and sending
  `{"do":"save_clip"}` over NitroClip's local control API on
  `127.0.0.1:52131`. It accepts fuzzy variants (`jervis`, `gimme`, `blumkin`,
  `blumpkin`, `blunkin`, `blum kin`, …) and extra prefix/suffix speech, has a
  tray toggle to disable listening, an auto-start toggle, notifications, and
  runs at BelowNormal priority with no GPU/no cloud/no training. See
  `wake/README.md`.
- **Updater and release.** `crates/app/src/update.rs` and the Linux/macOS
  updater endpoints point at `https://github.com/kashcmdd/hasteclip` releases;
  the Windows installer is built by the manual **NitroClip Release** workflow
  (`.github/workflows/nitro-release.yml`) with Velopack pack id `NitroClip`,
  unsigned (SmartScreen warns: More info → Run anyway), publishing
  `NitroClip-win-Setup.exe`, `NitroClip-win-Portable.zip`, update packages,
  `releases.win.json`/`assets.win.json` and `NitroWake-win-x64.zip`.

## Build and release

Local Windows build (needs Rust, .NET SDK and `vpk`):

```powershell
dotnet tool install -g vpk --version 1.2.161
pwsh -NoProfile -File scripts/release.ps1 -Version 0.11.0-nitro.1
```

Manual workflow: GitHub → Actions → **NitroClip Release** → Run workflow with
the version (default `0.11.0-nitro.1`). It runs `dotnet test` for NitroWake,
publishes the self-contained NitroWake zip, builds the Velopack Windows
release, and creates/updates release `v<version>` with all assets.

Regenerate branding icons after changing the mark geometry:

```bash
python3 scripts/nitro_icons.py
```

## Backend for Share to Nitro

The share service runs on `nitro` as the `clips` stack in the private homelab
repo (`stacks/clips/`): Python 3.12 stdlib HTTP service on `127.0.0.1:8102`,
exposed publicly at `https://clips.nitrocmd.app` through the existing
Cloudflare Tunnel `nitro`. API summary:

- Public: `GET /<id>` (HTML player), `/v/<id>` (MP4, byte ranges), `/t/<id>`
  (JPEG), `/d/<id>` (attachment), `/healthz`.
- Authenticated (`Authorization: Bearer <CLIPS_TOKEN>`): `POST /api/v1/clips`
  (raw MP4 body, title/game in base64 headers), `PUT /api/v1/clips/<id>/thumb`
  (JPEG), `GET /api/v1/clips`, `DELETE /api/v1/clips/<id>`.
- IDs are 144-bit URL-safe random tokens; all path segments are strictly
  validated; pages escape metadata and send noindex/CSP/no-store/nosniff/
  no-referrer headers; uploads default-capped at 500 MiB.

Never commit the token; it lives in `stacks/clips/.env` (`0600`) on `nitro`
and locally in NitroClip's settings file.
