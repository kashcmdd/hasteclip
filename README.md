# NitroClip

**NitroClip** is an unofficial, modified fork of
[HasteClip](https://github.com/hasteclip/hasteclip) by Kaillr, branded for the
`nitro` homelab and maintained at
[github.com/kashcmdd/hasteclip](https://github.com/kashcmdd/hasteclip).

> **Modified version notice (GPL-3.0-or-later §5a):** modified 2026-12-23 by
> the Nitro homelab fork. The original HasteClip copyright notices and licence
> remain; see [NOTICE.md](NOTICE.md). NitroClip is not affiliated with or
> endorsed by HasteClip. The HasteClip name and original horse/clapperboard
> artwork are not used as this fork's branding.

The app stays **GPL-3.0-or-later**. Source is available here; upstream is at
[hasteclip/hasteclip](https://github.com/hasteclip/hasteclip).

## Platform status

| Feature | Windows | macOS | Linux |
|---|---|---|---|
| Nitro branding, Night Chart dark UI, glass panels, custom background | written; built and tested on the gaming PC | written; CI build/tests, not run | written; CI build/tests, not run |
| Auto-updates from this fork's releases | written; Velopack from fork releases | code points at fork releases; no macOS artifacts published | code points at fork releases; no Linux artifacts published |
| Share to Nitro (`clips.nitrocmd.app`) | written; built and tested on the gaming PC | written; CI build/tests, not run | written; CI build/tests, not run |
| License gate (OpelaAuth `opela.nitrocmd.app`) | written; built and tested on the gaming PC | compiled but not run | compiled but not run |
| NitroWake voice commands (`nitro …`) | written; built and tested on the gaming PC (Windows SAPI/System.Speech) | not provided (Windows-only speech engine) | not provided |
| Visual legibility/accessibility (adaptive background, UI/text scale, high contrast, reduced motion, warnings, badges, stop confirm, clips-folder offer) | written; release cross-build, not run | written; compiled, not run | written; built and checked under Xvfb |

## What this fork changes

- **Branding and appearance.** NitroClip naming, Nitro mark app/tray icons,
  and the dark **Nitro Night Chart** palette. Light and System themes are
  removed for now; the app is dark-only. A custom background picture can be
  chosen in Settings → App; panels, sidebar, title bar and cards become frosted
  glass aligned with that picture.
- **License gate.** The whole app is behind a NitroClip license key checked
  against `https://opela.nitrocmd.app` (product `nitroclip`, OpelaAuth ONP
  protocol over WSS). The key is bound to this PC, stored in the OS credential
  store where available (Windows Credential Manager / macOS Keychain, else
  `%APPDATA%\nitroclip\license.json` mode 0600), and kept alive with a
  20-second heartbeat. Only terminal server refusals (invalid/revoked/expired
  key, device limit/mismatch, blacklist) lock the app; rate limits, gateway/5xx
  and malformed replies retry. A successfully checked key gets a signed
  **7-day offline lease** from the license server (Ed25519-signed with the
  pinned host key, bound to the key hash, this PC's device id/hwid and any
  license expiry; never contains the raw key), so an offline launch still
  works while the client keeps trying. The old unsigned stamp is not trusted
  and is removed. A native Rust ONP
  client is in `crates/app/src/license_client.rs`; the gate screen is
  `license.rs`. The key is not logged. Manage keys in the panel at
  `https://opela.nitrocmd.app`.
- **Cloud storage and upstream account hidden for now.** The Settings Account
  and Cloud storage panes are removed; automatic cloud backup is disabled and
  no upstream account is loaded. Official-build license gating is separate
  from the fork's Nitro sharing.
- **Share to Nitro.** Uploads a browser-playable MP4 copy to the private share
  service at `https://clips.nitrocmd.app` with zero setup. The copied/shown
  link is the share page `https://clips.nitrocmd.app/<id>` (Discord embeds it
  with title and player; browsers get the styled page); the direct `/<id>.mp4`
  link, Markdown and HTML embed remain copy variants. The upload dialog has
  progress and Cancel, a queue with retry and resumable chunked uploads
  (falling back to single POST on older servers), and a server-side manage
  link/dashboard to extend or revoke a share. Saved links can be copied or
  revoked, and share links default to a 30-day expiry with optional 24h/7d/30d
  and vertical 9:16 copy. The master clip stays on the PC. Set `MAX_STORAGE_MB`,
  `MAX_CLIPS`, `DEFAULT_EXPIRY_HOURS` and rate limits on the server side; see
  `docs/nitro-clip.md`.
- **Smart clip pipeline.** `scripts/smart_clip/smart_clip.py` runs a local
  pipeline over a saved clip: faster-whisper transcription, an auto-generated
  title, WebVTT/SRT captions and transcript, a 1280x720 title-card thumbnail
  over a chosen frame, upload to the NitroClip Clips service (clip, thumbnail,
  captions and transcript), and a Discord embed through the existing homelab
  reports webhook. No paid external services; setup and options are in
  `scripts/smart_clip/README.md`.
- **Built-in clip names.** Every clip is automatically named
  **`Game - detail - length · time`** when a supported game reports an event
  (`Counter-Strike 2 - 3 kills on Mirage - 1m 30s · 16.12.05`, `osu! - 412pp
  ... - 1m 05s · 16.12.05`) or **`Game - length · time`** otherwise (`Geometry
  Dash - 1m 05s · 16.12.05`, `Desktop - 54s · 16.12.05`). This is always on
  with no setting; the 24-hour time with seconds keeps same-game/same-length
  names from colliding and sorts chronologically (`4.12 PM` names from older
  builds still display as `4:12 PM`). Older timestamp-named clips, and existing
  auto-names without a time, are migrated once on launch with their
  tags/favorites/collections/links following; custom names stay untouched.
- **Readability and accessibility.** Custom backgrounds keep their sharp
  picture with translucent frosted-glass panels, and dimming is a continuous
  0–90% value that can follow the picture's bright areas (90th-percentile
  brightness) with a contrast warning/action in Settings → App; helper text
  uses the second-level text colour, and palette contrast is covered by WCAG
  tests. Settings → App adds interface scale (90–125%),
  text size, high contrast and reduced motion. Selected options use an accent
  fill and outline (red for "Delete for good", which warns first), warnings
  are amber with an icon and action where one helps, page headings stay
  transparent over custom backgrounds, library sort/collapse are real controls, and card
  badges show favorite, tags, Nitro share + expiry. Long buffer stop-clipping
  asks before discarding unsaved footage; "Keep voice samples" is off by
  default with its location and Delete all; a one-time offer moves clips out
  of a legacy `…/Hasteclip` folder; game icons fall back to the executable.
  Windows reports the custom maximize button for Windows 11 snap layouts.
- **Reliable clip saving.** The Saving state comes from ordered capture
  events so a fast shortcut/voice/control save can't leave it stuck; saved
  clips move once straight to their automatic name without replacing existing
  clips, clips sync to disk in 64 MB chunks while written so only the last
  small part is flushed before "Clip saved", and the toast shows how long the
  save took. A failed finish is kept in a visible `Recovered/` folder on next
  launch only when it is a complete MP4/MOV, a panic in the save thread is
  reported rather than leaving Saving up, and if the configured clips folder
  really fails the clip is saved to the local NitroClip Recovered folder with
  a banner to move recovered clips back into the library or open that folder.
  Folder checks run off-thread with one probe at a time; a slow probe is
  unknown and tries the configured folder rather than mistaking a slow disk
  for a broken one. One unreadable subfolder still shows the readable clips
  and pauses only pruning.
- **Library, tray and notifications.** Favorites and custom tags (kept in
  `.hasteclip/tags.json`, included in archive export/import) with sidebar
  filters; tags survive harmless timestamp changes (compared by size and kept
  as unverified if the size changes), an unreadable tags file is never
  overwritten and offers its last good backup, and an offline/empty clips
  folder keeps tags and collections guarded behind a Retry banner; Settings →
  Clips exports/imports tags, favorites and collections as JSON. Bulk delete,
  move and export; tray menu entries for Share last clip, Mute mic and
  On-screen notifications; an optional top-left always-on-top indicator card
  for clip saved and capture start/stop events (toggle in Settings → App or the
  tray menu; unavailable on Wayland).
- **Discord activity.** When Settings → App → Discord activity is on, your
  Discord profile shows the NitroClip app mark with the current game — even
  just playing it (“Playing Geometry Dash”); “Clipping/Recording/Streaming
  Geometry Dash” while those run; “Ready to clip” or “Clipping with
  NitroClip” with no game — the game icon as a small badge and a Get
  NitroClip button for others. Game detection uses Discord's list (with a
  built-in Geometry Dash fallback), executable, file description, store
  folder and window title; game icon URLs avoid query strings and the badge
  is dropped rather than losing the activity if Discord rejects one;
  chat/desktop apps like RustCord are ignored, and an open game stays
  recognised while alt-tabbed. Replies from Discord's pipe are drained and
  updates are coalesced to its 15-second limit, so the activity keeps
  updating instead of freezing after hours or when Discord restarts.
- **NitroWake voice commands.** On Windows the bundled `NitroWake.exe` listens
  offline for `nitro clip that`, `nitro screenshot that`, `nitro mark that`,
  `nitro start/stop clipping`, `nitro start/stop recording`,
  `nitro mute/unmute my mic`, and timed saves for any 1–120 seconds/minutes
  (`nitro clip 30 seconds`, `nitro save the last 45 seconds`). **Stop
  clipping/recording and mute mic are opt-in** (off by default), require high
  recognizer confidence, and play a confirmation chime. Wake sensitivity is
  adjustable in Settings → Clipping → Voice.
- **License gate (official builds).** Official NitroClip builds check a
  license key against `opela.nitrocmd.app` using a hashed machine binding
  (salted device hash; no raw MachineGuid is sent) and keep the key in the OS
  credential store where available. The gate applies only to official builds;
  the GPL source can be built and run independently. The client does not
  enforce tamper-resistant/anti-debug checks.
- **Signed release manifest & update channels.** Each release publishes
  immutable artifacts plus `NitroClip-release.json` with SHA-256 hashes, a
  signed timestamp, its original channel and a detached Ed25519 signature
  (`NitroClip-release.json.sig`). Updates follow signed pointers on
  `nitrocmd.app/updates` (`stable`/`beta` plus `-linux`/`-macos` variants, each
  with `.sig`) served from the `updates` branch of this repo. Pointers carry a
  signed monotonic `seq`, required `expires_at`, `revoked` version list and
  asset hashes; updaters verify the built-in current/next public keys, reject
  expired/replayed pointers, remember the highest seq, cache ETag/304
  responses, allow a revoked install to roll back to an older signed release,
  treat a release without the platform's asset as “nothing for us”, and fall
  back to the signed GitHub release list when the pointer is unreachable.
  Windows verifies the Velopack feed and every asset hash against the signed
  manifest. Settings → App → Updates lets you pick **Stable** or **Beta**. Local
  releases default to **beta**; publishing verifies the release locally and
  remotely (`scripts/verify-release.sh`), signs/pushes channel pointers
  (and verifies them live); `scripts/channel-pointer.sh <stable|beta> <version>
  [--revoke V]` promotes, rolls back or refreshes pointers (`refresh`) without
  changing existing releases. The manual GitHub release workflow performs the
  same verification and pointer publication in the protected `release`
  environment. Linux releases include the tarball, AppImage and Flatpak bundle;
  Windows Authenticode signing is optional (`WINDOWS_CERT_PFX_BASE64` /
  `WINDOWS_CERT_PASSWORD` or `VPK_SIGN_PARAMS`) and verified when set; macOS
  supports Developer ID signing and notarization/stapling. See
  [`docs/release-keys.md`](docs/release-keys.md) for offline key custody,
  rotation rehearsal (`scripts/rehearse-key-rotation.sh`), the quarterly
  backup drill (`scripts/offline-backup-drill.sh`), pointer expiry reminders
  and code-signing setup. The live signed pointers, opt-in update health and
  pointer history are shown at
  [`nitrocmd.app/releases/`](https://nitrocmd.app/releases/), and
  `scripts/channel-pointer.sh guard <channel>` uses opt-in anonymous launch
  health counts to lower rollout or promote after a soak period.
- **Per-game recording profiles & broader game detection.** Settings → Video →
  Profiles gives a game its own frame rate, resolution, bitrate and
  microphone/desktop audio mix, applied when capture starts with the game
  detected. Detection covers emulators (taking the game from their window
  title), indie engines (Unity, Godot, GameMaker, RPG Maker, Love2D), itch.io
  apps and `Games` folders alongside Discord's list and the big stores.
- **Rich Discord embeds.** Set a Discord webhook URL in Settings → App (stored
  in the OS credential store where available and never logged) to post a rich
  embed with title, preview picture, game, length and share link from the
  Share dialog, optionally automatically after Share to Nitro.
- **Update safety and recovery.** Signed release manifests include asset sizes
  and release notes; downloads resume with HTTP Range and verify the signed
  size and SHA-256; the prompt shows what's new and can skip a version. A
  built-in changelog (`CHANGELOG.md`) powers a post-update **What's new**
  window (with skipped-version entries, a rollback notice, a Settings toggle
  and Release history in About), and the update state is written atomically
  with backup and anti-replay floor files. Signed
  pointers support rollout percentages, skip/expiry refresh, revocation and
  rollback, and an update that crashes during its first-launch health window is
  marked bad and restored to the previous signed release.
- **Setup, diagnostics and automation.** Fresh installs get a three-step
  guided setup (clips folder, sound sources and Save clip shortcut, updates);
  Settings → About and the Feedback menu export a diagnostics zip of recent
  logs, system info and settings with tokens, stream keys, webhook URLs,
  credential-store secrets and user paths removed, previewed before saving.
  Shortcuts and desktop tools have **Save clip** and **Mark moment**
  actions: `nitroclip --action save-clip|mark-moment` everywhere (trusted CLI),
  macOS Shortcuts Run Shell Script or opt-in `nitroclip://` URLs (`Allow web
  links to trigger actions`, off by default and rate-limited), Linux
  `.desktop` actions (plus `x-scheme-handler/nitroclip`) and a Windows URL
  protocol. See [`docs/automation.md`](docs/automation.md).
  Accessibility adds AccessKit roles/labels and visible keyboard focus for
  custom controls, and the Language setting (System / English / Español)
  uses a translation catalog for the new setup, diagnostics and automation
  surfaces; English remains the complete interface. Golden/UI screenshot
  tests run headlessly on all three platforms with checked-in baselines
  (`docs/visual-tests.md`).
- **Build identity.** The app crate and executable are **`nitroclip`**
  (`nitroclip.exe` on Windows, `NitroClip.app` on macOS,
  `NitroClip-linux-x64.tar.gz` on Linux). Startup entries and shortcuts are
  refreshed after the rename so existing installs keep working. Upstream
  HasteClip account/cloud code is behind the off-by-default
  `upstream-cloud` Cargo feature and is not compiled into default builds.
- **Fork releases.** Windows installers and update packages are built locally
  by `scripts/release-local.sh` or the manual GitHub Actions **NitroClip
  Release** workflow and published on
  [this repo's releases](https://github.com/kashcmdd/hasteclip/releases).
  Packages are unsigned (Windows SmartScreen may warn); updates only come from
  this fork's releases.

## Install (Windows)

Download `NitroClip-win-Setup.exe` from the
[latest release](https://github.com/kashcmdd/hasteclip/releases/latest).
It installs per-user with no admin prompt and auto-updates from this fork's
releases. `NitroClip-win-Portable.zip` is also available.

## Coexistence and upstream endpoints

- NitroClip uses its own `%APPDATA%\nitroclip` / `%LOCALAPPDATA%\nitroclip`
  (or platform equivalents), control port `127.0.0.1:52132` and
  `Videos/nitroclip` default clips folder. On first launch it migrates only
  `settings.json` (rewriting old config paths), the background picture and
  license key state; sounds, saved links and voice samples copy in the
  background. Caches, thumbnails, proxies, updates and old account/share token
  files are skipped, and the old plaintext `hasteclip/license.json` is removed.
  This lets it avoid colliding with upstream HasteClip's settings and
  single-instance port.
- Upstream HasteClip account sign-in, plans/billing and Cloud storage are
  hidden/disabled for now. Web-page sources are disabled on Linux for now
  instead of fetching the engine from upstream HasteClip releases.
  NitroClip's **Share to Nitro** feature uploads only to
  `https://clips.nitrocmd.app`.
- Never send upload tokens over plain HTTP to public hosts; the client allows
  `http://` only for localhost/private networks. Tokens are stored locally
  (not encrypted with the OS credential store yet).

## Privacy: what NitroClip sends

No telemetry or analytics. Network requests happen only for these features:

- **License check** (`wss://opela.nitrocmd.app`, official builds): sends the
  license key, a `deviceId` that is a salted SHA-256 hash of the Windows
  MachineGuid/`/etc/machine-id` (never the raw ID), an `hwid` that is a
  SHA-256 hash of `deviceId|computer name|username|OS|arch`, and the app
  version/owner/product IDs. A heartbeat goes every 20 seconds while running;
  after one successful check the client may run offline for up to 7 days under
  a server-signed lease bound to the key hash, device id/hwid and license
  expiry (the raw key isn't in the lease), retrying in the background. The original computer name/username are hashed
  before leaving the PC and never sent in clear.
- **Update checks** (`api.github.com` / `github.com`, repo
  `kashcmdd/hasteclip`): fetches the latest release JSON, the signed
  `NitroClip-release.json` + signature, and update assets from this fork's
  releases only.
- **Share to Nitro** (`https://clips.nitrocmd.app`, only when you share a
  clip): uploads the browser copy, thumbnail, title/game metadata and an
  anonymous or saved uploader token; the upload token and saved links' tokens
  and manage URLs stay in the OS keychain where available (file fallback).
- **Legacy Share with a link** (upstream `https://api.hasteclip.com`, only if
  you choose that menu item): uploads a shared copy to upstream HasteClip's
  link service and stores its token/link locally; NitroClip share does not use
  it.
- **NitroWake** runs locally and offline (Windows speech recognition); it
  sends no audio anywhere.

## Build and test

```bash
# Rust workspace (Linux/macOS/Windows CI)
cargo clippy --workspace --all-targets
cargo test --workspace

# NitroWake (.NET 9)
dotnet test wake/NitroWake.Tests/NitroWake.Tests.csproj -c Release

# Local Windows release (Nitro homelab)
./scripts/release-local.sh 0.11.0-nitro.28
```

See [docs/nitro-clip.md](docs/nitro-clip.md) for fork details, the share
service, and platform notes; [docs/control.md](docs/control.md) documents the
local control API; [wake/README.md](wake/README.md) covers NitroWake.

## Licence and trademarks

GPL-3.0-or-later — see [LICENSE](LICENSE). Upstream copyright notices are kept.
The HasteClip name/artwork are covered separately by
[TRADEMARKS.md](TRADEMARKS.md). NitroClip is not affiliated with or endorsed by
HasteClip or its author.
