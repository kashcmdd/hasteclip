# NitroClip fork notes

NitroClip is an unofficial fork of
[HasteClip](https://github.com/hasteclip/hasteclip) by Kaillr, for the `nitro`
homelab. It remains public under **GPL-3.0-or-later** with its source here.
Modified 2026-12-23 (see [NOTICE.md](../NOTICE.md)); upstream copyright notices
are kept. The HasteClip name and original horse/clapperboard artwork are not
used as this fork's branding.

## Platform status

| Feature | Windows | macOS | Linux |
|---|---|---|---|
| Nitro branding, dark Night Chart UI, custom background, frosted-glass panels | written; built/tested on the gaming PC | written; CI build/tests, not run | written; CI build/tests, not run |
| Share to Nitro (`clips.nitrocmd.app`) | written; built/tested on the gaming PC | written; CI build/tests, not run | written; CI build/tests, not run |
| Auto-updates from fork releases | written; Velopack from fork releases | code points at fork releases; no macOS artifacts published | code points at fork releases; no Linux artifacts published |
| NitroWake voice commands (`wake/`) | written; unit/self-tests and run on the gaming PC (Windows SAPI/System.Speech) | not provided | not provided |
| Visual legibility/accessibility refresh | written; release cross-build, not run | written; compiled, not run | written; built and checked under Xvfb |

## What changed from upstream

- **Branding and theme.** UI chrome, tray tips/menus, About/licence text and
  window title say **NitroClip** (with HasteClip attribution kept). Icons are
  generated from the Nitro mark by `scripts/nitro_icons.py`; release packages
  use `nitroclip.icns` on macOS and
  `io.github.nitroclip.NitroClip.desktop` on Linux. The app is dark-only for
  now (Light and System themes were removed); a custom background in
  Settings → App paints a real, aligned blurred-glass layer behind panels,
  sidebar, title bar and cards.
- **Share to Nitro.** Uploads a browser-playable MP4 copy with progress and
  Cancel to `https://clips.nitrocmd.app`, with zero-setup uploader
  registration. Uploads queue when several clips are shared at once, retry
  transient failures and resume chunked sessions from the server offset
  (falling back to a single POST if the server is older). Saved links are kept
  in `nitro_links.json`; per-link upload tokens and management URLs go to the
  OS keychain where available (file fallback), only changed links rewrite
  their keychain entries, and expired saved links are pruned with their
  keychain entries once they have been expired for a week (so a wrong local
  clock doesn't delete a still-live link before it can be revoked). Unchanged
  clips reuse their link, and links can be
  revealed, copied (page/direct MP4/Markdown variants), opened or revoked.
  Server-issued manage URLs open an HttpOnly-cookie dashboard to extend expiry
  or revoke without the app. The dialog supports expiry (default 30 days;
  24h/7d/30d or Never) and an optional vertical 9:16 copy. Uploads use `curl`
  with the token only in a 0600 temp config file that is removed on every exit
  path; `http://` is accepted only for localhost/private addresses. The
  default shared link is the page `https://clips.nitrocmd.app/<id>` (Discord
  embeds it with title/player and browsers get the styled page); the direct
  `/<id>.mp4` link, Markdown and HTML embed remain copy variants.
- **Smart clip pipeline.** `scripts/smart_clip/smart_clip.py` transcribes a
  saved clip locally with faster-whisper, generates a title, WebVTT/SRT
  captions and a transcript, makes a 1280x720 titled thumbnail, uploads the
  clip/thumbnail/captions/transcript to the NitroClip Clips service and posts a
  Discord embed via the existing homelab reports webhook. The Clips share page
  renders the caption track (`/c/<id>`) and a collapsible transcript (`/x/<id>`).
  See `scripts/smart_clip/README.md`.
- **Library, tray and overlay.** Favorites and tags are stored in
  `.hasteclip/tags.json` (trimmed, case-insensitive), filter the grid from the
  sidebar, and travel with archive export/import. Selection bar supports bulk
  delete/move/export. The tray menu adds Share last clip and Mute mic (all
  sources + capture sync). An optional top-left always-on-top click-through
  indicator card shows "Clip saved" with the clip's name and capture
  start/stop states on Windows/macOS/X11; toggle it in Settings → App or the
  tray menu. Wayland says it is unavailable.
- **Discord activity.** With Settings → App → Discord activity on, the profile
  shows the NitroClip app mark with the current game — “Playing Geometry
  Dash” even when not clipping, “Clipping/Recording/Streaming Geometry Dash”
  while those run, and “Ready to clip” / “Clipping with NitroClip” with no
  game — plus a Get NitroClip button. Games are recognised from Discord's
  list (Geometry Dash also has a built-in fallback), install folders,
  executable descriptions, Unreal shipping executables and window titles;
  game icon URLs avoid query strings and the badge is dropped rather than
  losing the activity if Discord rejects one. Chat/desktop apps like
  RustCord are never treated as games, and an open game stays recognised
  while alt-tabbed. Replies from Discord's pipe are drained and updates are
  coalesced to its 15-second limit, so the activity keeps updating instead
  of freezing after hours or when Discord restarts.
- **Built-in clip names.** Saved clips are automatically named
  `Game - detail - length · time` (`Counter-Strike 2 - 3 kills on Mirage -
  1m 30s · 16.12.05`, `osu! - 412pp ... - 1m 05s · 16.12.05`) or `Game -
  length · time` (`Geometry Dash - 1m 05s · 16.12.05`, `Desktop - 54s ·
  16.12.05`), so same-game/same-length clips don't collide and sort
  chronologically. Older `4.12 PM` names still display as `4:12 PM`. There is
  no setting or page for it; older `clip_YYYY-MM-DD_HH-MM-SS` / `recording_…`
  names, and existing auto-names without a time, are migrated once on launch,
  and custom names stay untouched. Collections, moments, tags, shared links
  and saved Nitro links follow renamed files.
- **Readability and accessibility.** The custom background stays sharp with
  translucent frosted-glass panels; dimming is continuous 0–90% and can follow
  the picture's bright areas (90th-percentile luma) with a contrast warning in
  Settings → App, and secondary text is brighter. Palette contrast has WCAG
  tests, and Settings → App adds interface scale 90–125%, text size,
  high contrast and reduced motion. Selected options get an accent fill and
  outline (red for destructive "Delete for good", with a first-time warning);
  warnings use amber/icon/action styling; page headings stay transparent over
  custom backgrounds;
  library sort/collapse are filled controls and cards show favorite, tag and
  Nitro-share badges with expiry. Stopping clipping with buffered footage asks
  first; voice samples are off by default, show their location and have Delete
  all; legacy `…/Hasteclip` folders get a one-time move offer; game icons fall
  back to the executable. Tags survive mtime-only changes, unreadable
  `tags.json` is never overwritten (with backup restore), and an offline/empty
  clips folder keeps tags and collections behind a Retry banner. Settings →
  Clips exports/imports tags, favorites and collections as JSON. On Windows the
  custom maximize button is reported for Windows 11 snap layouts.
- **Reliable clip saving.** Saved clips move once to their automatic name
  (copy fallback refuses to overwrite an existing clip); clips sync to disk
  in 64 MB chunks while written so only the last small part is flushed
  before “Clip saved”; the toast reports the save time. A save-thread panic
  still reports an error, leftover `.writing` clips are validated as complete
  MP4/MOV files before moving to a visible `Recovered/` folder on next
  launch, and if the configured clips folder really fails the clip is saved
  to the local NitroClip `Recovered` folder with a banner to move recovered
  clips back or open that folder. Folder checks run off-thread with one
  probe at a time and a short cache; a timeout is unknown and tries the
  configured folder, so a slow disk or NAS isn't mistaken for unavailable.
  An unreadable subfolder shows the readable clips behind a non-blocking
  banner and only pauses tag/collection pruning.
  Update checks distinguish a network failure from an old/malformed release,
  so a failed manifest fetch is retried and reported instead of skipped.
  Saved links keep a 7-day grace after expiry; live source mute/volume changes
  from rows, their settings dialog or the tray reach a running capture at
  once. In the clip editor, mute/volume/keyframes are matched to audio streams
  by stream index when an edit loads and lane controls (M, S and their menus)
  update the preview in the same frame; mute changes log the track and stream
  index. Releases default to beta/prerelease so stable-channel testers aren't
  notified for every build.
- **Cloud and account panes hidden for now.** Upstream HasteClip account
  sign-in, plans/billing and Cloud storage are removed from Settings; cloud
  backup is disabled so the fork does not upload to upstream HasteClip cloud.
- **License gate robustness.** Terminal license refusals (invalid/revoked/
  expired key, device limit/mismatch, blacklist, security/update refusal) lock
  the app; rate limits, gateway/5xx, malformed/undecodable replies and unknown
  errors retry as transport failures. A successful check saves a server-signed
  Ed25519 offline lease (pinned host key; key hash, device id/hwid and license
  expiry bound, valid up to 7 days; a persisted `seen_at` high-water mark
  stops clock rollback from stretching it), so offline launches keep working
  while retrying; an invalid lease is logged and ignored without blocking
  online authentication, and a terminal refusal clears it. The old unsigned
  stamp and legacy plaintext license file are removed. See the privacy note in
  [README.md](../README.md#privacy-what-nitroclip-sends).
- **NitroWake.** Bundled Windows-only listener (`wake/`, .NET 9
  System.Speech, offline) bundled in the installer/portable zip and started
  hidden by NitroClip while the app is open (no Run key is registered by the
  app). Recognises “nitro clip that”, “nitro screenshot that”, “nitro mark
  that”, “nitro start/stop clipping”, “nitro start/stop recording”, “nitro
  mute/unmute my mic”, and timed saves for any 1–120 seconds/minutes in digits
  or words. Destructive commands (stop clipping/recording, mute mic) are
  **off by default**, need high confidence when enabled, and play a chime.
  The old trained “HasteClip that” detector is disabled on Windows and remains
  on macOS/Linux for now.
- **Build identity and gated upstream code.** The crate/binary is `nitroclip`
  (`nitroclip.exe`; `NitroClip.app` / `NitroClip-linux-x64` packaging), and
  old startup/desktop entries are migrated. Upstream account/cloud storage
  (`account.rs`, `account_ui.rs`, `cloud.rs`, `cloud_sync.rs`, `cloud_ui.rs`,
  `aes-gcm`) sits behind the optional `upstream-cloud` feature, off by
  default; default builds compile small no-op stubs instead.
- **License tests.** Besides unit tests for error classification and offline
  grace, the OpelaAuth client is tested against a local mock ONP WSS server
  exercising the pinned Ed25519 handshake, X25519/HKDF session keys, dynamic
  opcodes, encrypted JSON-RPC, heartbeat, terminal refusal, rate limits,
  malformed replies and wrong pinned keys.
- **Signed release metadata and channels.** Each release includes an
  immutable Ed25519-signed manifest (`NitroClip-release.json` + `.sig`) with a
  signed `created_at` UTC timestamp, its original `channel` (`stable`/`beta`)
  and asset hashes, verified with the built-in current and next Ed25519 public
  keys (allowing key rotation). Installed updaters follow signed channel
  pointers on `nitrocmd.app/updates` (`stable`/`beta` and `-linux`/`-macos`
  variants plus `.sig`), served from the `updates` branch of this repo by a
  nitrocmd Pages Function with ETag/304 and `no-cache`. Pointers add a signed
  monotonic `seq`, required `expires_at`, `revoked` versions and platform
  assets; clients verify signature/channel/expiry/seq/asset hashes, keep the
  highest seq seen to reject replays, allow revoked installs to apply an older
  signed version as rollback, treat a missing platform asset as no update,
  fall back to the signed GitHub release list when the pointer is
  unavailable, and report “can't confirm updates are current” on expired
  pointers. `scripts/channel-pointer.sh <stable|beta> <version> [--revoke V]`
  publishes platform pointers (and `refresh` renews expiry) without modifying
  existing releases; `scripts/verify-release.sh` checks assets/feed/signature
  locally and remotely, and `--pointer` checks live pointers per platform.
  Windows Authenticode signing remains optional via `VPK_SIGN_PARAMS`; CI
  warns loudly when it's empty, and published releases are never overwritten.
  The CI signing key lives in the protected GitHub `release` environment
  (required reviewer), not a repository-wide secret. Local signing supports
  `NITRO_SIGNING_KEY_PASSPHRASE` for an encrypted PEM. Signed manifests carry
  asset byte sizes and release notes; the update prompt shows What's new and
  Skip this version. Interrupted downloads resume with HTTP Range and verify
  the signed size/checksum. Pointers support signed `rollout` percentages,
  crash-window bad-version recovery to the previous signed release, and the
  release workflow builds Linux and macOS artifacts alongside Windows through
  the same verification and pointer publication. The embedded `CHANGELOG.md`
  powers a post-update **What's new** window (first installs skip it, skipped
  versions are collapsed, rollbacks show a small notice instead); Settings →
  About adds the toggle, **What's new** button and release history. Update
  state is written atomically under a process lock with a `.bak` and sequence
  floor, clean exits count as healthy, blocked versions expire after 7 days
  with **Try this version again**, SemVer orders prereleases, and GitHub
  fallback inherits the cached pointer's revoked list, rollout, version floor
  and sequence floor. See
  [`docs/release-keys.md`](release-keys.md) for offline key custody, rotation
  rehearsal and Windows Authenticode signing.
- **Per-game profiles, game detection and Discord embeds.** Settings → Video →
  Profiles overrides FPS, resolution, bitrate and the microphone/desktop mix
  per detected game. Detection recognises emulators (game taken from the
  window title), Unity/Godot/GameMaker/RPG Maker/Love2D indie folders, itch.io
  apps and `Games` folders. Settings → App accepts a Discord webhook (stored in
  the credential store where available) for rich clip embeds from the Share
  dialog, optionally posted automatically on Share to Nitro.
- **Release and updates.** Fork Windows releases are built by the manual
  **NitroClip Release** workflow or locally with
  `scripts/release-local.sh <version> [beta|stable]` (beta/prerelease is the
  default so stable-channel testers aren't notified for every build), publishing
  `NitroClip-win-Setup.exe`, `NitroClip-win-Portable.zip`, Velopack update
  packages, `releases.win.json`/`assets.win.json`, signed manifest, and source
  zip. Installers are currently unsigned (Authenticode optional via
  `VPK_SIGN_PARAMS`), while release metadata and asset hashes are signed with
  the fork's Ed25519 release key and verified by the updater.
- **Hardening.** Clip-archive import enforces entry/count/size limits, allows
  only media extensions and known edit-asset names, and blocks path traversal.
  Updates workflows are pinned to action commit SHAs, permissions are scoped to
  the publish job, and inputs are validated before use. Upstream
  `release.yml` and `download-stats.yml` were removed so they cannot publish
  differently-versioned releases onto the repo the fork updater reads.

## Nitro share service

The service runs on `nitro` as the `clips` stack in the private homelab repo
(`stacks/clips/`): Python 3.12 stdlib HTTP service on `127.0.0.1:8102`,
public at `https://clips.nitrocmd.app` through the Cloudflare Tunnel.

- Public: `GET /<id>` (HTML player), `/v/<id>` (MP4, byte ranges), `/t/<id>`
  (JPEG), `/c/<id>` (WebVTT captions), `/x/<id>` (transcript), `/d/<id>`
  (attachment), `/healthz`.
- Upload API: `POST /api/v1/uploaders` (anonymous uploader token, rate-limited
  per client), `POST /api/v1/clips` (`video/mp4` only, validated `ftyp` MP4
  header, `Authorization: Bearer <token>`, title/game in base64 headers),
  `PUT /api/v1/clips/<id>/thumb` (JPEG magic checked), `PUT
  /api/v1/clips/<id>/captions` (JSON `{vtt, transcript}`, WebVTT validated),
  owner/admin
  `GET /api/v1/clips`, `DELETE /api/v1/clips/<id>` for revoke/takedown.
- Resumable uploads: `POST /api/v1/uploads` starts a session, `GET
  /api/v1/uploads/<upload>` reports the offset, `PUT /api/v1/uploads/<upload>`
  appends a chunk (`Content-Range`, 16 MiB cap), `POST
  /api/v1/uploads/<upload>/complete` publishes it and `DELETE` aborts (409
  carries the server offset to resume from). Partial uploads live in
  `/srv/appdata/clips/uploads/` and stale sessions are cleaned up.
- Manage links: uploads return a capability URL `/manage/<id>?t=<token>` bound
  to a per-clip `manage_hash`; owners can rotate it with `POST
  /api/v1/clips/<id>/manage-link`. The dashboard uses a SameSite=Strict
  HttpOnly cookie and form POSTs to extend expiry or revoke; tokens are
  redacted from logs.
- Limits: upload size 500 MiB default, total upload storage 20 GiB default
  (`MAX_STORAGE_MB`), 2000 clips default (`MAX_CLIPS`), per-IP and per-token
  upload rate limits, per-IP registration rate limit, default expiry 720 h
  (`DEFAULT_EXPIRY_HOURS`) when the header is missing; `X-Clip-Expires-Hours: 0`
  explicitly means never.

Never commit the token; it lives in `stacks/clips/.env` (`0600`) on `nitro`
and in NitroClip's local settings not encrypted with the OS credential store
yet.

## Coexistence and upstream endpoints

NitroClip uses its own `nitroclip` config/local-data/cache folders (settings,
background and key state migrate once from `hasteclip`; sounds/links/voice
samples copy in the background; caches/thumbs/proxies/old account tokens are
skipped; the old plaintext license file is deleted), control port
`127.0.0.1:52132` and game-state port `127.0.0.1:52129`, so it doesn't collide
with upstream HasteClip's folders/ports.

Upstream account sign-in, plans/billing and Cloud storage panes are hidden
and upstream account loading/cloud backup is disabled for now. Web-page
sources are disabled on Linux for now instead of fetching an engine from
upstream HasteClip releases. Nitro sharing uses only
`https://clips.nitrocmd.app`.
