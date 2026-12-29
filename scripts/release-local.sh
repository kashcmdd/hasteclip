#!/usr/bin/env bash
# Local Windows release builder on nitro: builds NitroWake + the app with a
# persistent cargo-xwin cache, stages ffmpeg/OBS, packs with Velopack, and
# publishes the GitHub release (including a source zip).
# Usage: scripts/release-local.sh 0.11.0-nitro.11 [beta|stable]
# Beta is the default: releases are prereleases with a beta manifest, so
# stable-channel testers aren't notified for every build.
set -euo pipefail
VERSION="${1:?usage: scripts/release-local.sh <version> [beta|stable]}"
CHANNEL="${2:-beta}"
case "$CHANNEL" in
  stable|beta) ;;
  *) echo "Unknown release channel '$CHANNEL' (use stable or beta)" >&2; exit 2 ;;
esac
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
REPO="kashcmdd/hasteclip"
TAG="v$VERSION"
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  echo "Release $TAG already exists; refusing to overwrite a published release. Bump the version." >&2
  exit 1
fi
if [ -z "${VPK_SIGN_PARAMS:-}" ]; then
  echo "WARNING: VPK_SIGN_PARAMS is empty; the Windows installer/exes will be UNSIGNED (SmartScreen will warn)." >&2
fi
export DOTNET_ROOT="${DOTNET_ROOT:-$HOME/.dotnet}"
export PATH="$HOME/.local/bin:$DOTNET_ROOT:$PATH"
export CARGO_TARGET_DIR="$ROOT/target-win"
export CARGO_PROFILE_RELEASE_LTO=off
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16

WORK="$ROOT/target-win/release-local"
OUT="$WORK/out"
STAGE="$WORK/stage"
CACHE="$ROOT/target-win/release-assets"
rm -rf "$STAGE" "$OUT"
mkdir -p "$STAGE/game-hook" "$OUT" "$CACHE"

echo "== NitroWake =="
dotnet publish wake/NitroWake/NitroWake.csproj -c Release -r win-x64 \
  --self-contained true -p:PublishSingleFile=true \
  -p:IncludeNativeLibrariesForSelfExtract=true -p:DebugType=None -p:DebugSymbols=false \
  -p:EnableWindowsTargeting=true -o "$WORK/wake-dist" >/dev/null
cp "$WORK/wake-dist/NitroWake.exe" "$STAGE/NitroWake.exe"

echo "== nitroclip app =="
cp Cargo.toml "$WORK/Cargo.toml.bak"
cp Cargo.lock "$WORK/Cargo.lock.bak"
restore_cargo() { cp "$WORK/Cargo.toml.bak" Cargo.toml; cp "$WORK/Cargo.lock.bak" Cargo.lock; }
trap restore_cargo EXIT
python3 - "$VERSION" <<'PY'
import re, sys
from pathlib import Path
p=Path("Cargo.toml"); s=p.read_text()
p.write_text(re.sub(r'(?m)^version = "[^"]*"', f'version = "{sys.argv[1]}"', s, count=1))
PY
cargo xwin build --release -p nitroclip --target x86_64-pc-windows-msvc
restore_cargo
trap - EXIT
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release/nitroclip.exe" "$STAGE/nitroclip.exe"

echo "== stage ffmpeg / OBS hook =="
FFMPEG_ZIP="$CACHE/ffmpeg-9.0.2.zip"
OBS_ZIP="$CACHE/OBS-Studio-32.2.2-Windows-x64.zip"
[ -f "$FFMPEG_ZIP" ] || curl -fL --retry 3 -sS -o "$FFMPEG_ZIP" 'https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-essentials_build.zip'
[ -f "$OBS_ZIP" ] || curl -fL --retry 3 -sS -o "$OBS_ZIP" 'https://github.com/obsproject/obs-studio/releases/download/32.2.2/OBS-Studio-32.2.2-Windows-x64.zip'
python3 - "$FFMPEG_ZIP" "$OBS_ZIP" "$STAGE" <<'PY'
import sys, zipfile
from pathlib import Path
ff, obs, stage = sys.argv[1], sys.argv[2], Path(sys.argv[3])
with zipfile.ZipFile(ff) as z:
    for n in z.namelist():
        if n.endswith('/bin/ffmpeg.exe') or n.endswith('/bin/ffprobe.exe') or n.endswith('/LICENSE'):
            (stage / ('ffmpeg-LICENSE.txt' if n.endswith('LICENSE') else Path(n).name)).write_bytes(z.read(n))
wanted = {
 'data/obs-plugins/win-capture/graphics-hook32.dll':'graphics-hook32.dll',
 'data/obs-plugins/win-capture/graphics-hook64.dll':'graphics-hook64.dll',
 'data/obs-plugins/win-capture/inject-helper32.exe':'inject-helper32.exe',
 'data/obs-plugins/win-capture/inject-helper64.exe':'inject-helper64.exe',
 'data/obs-plugins/win-capture/get-graphics-offsets32.exe':'get-graphics-offsets32.exe',
 'data/obs-plugins/win-capture/get-graphics-offsets64.exe':'get-graphics-offsets64.exe',
 'data/obs-studio/license/gplv2.txt':'OBS-LICENSE.txt',
}
with zipfile.ZipFile(obs) as z:
    for src, dst in wanted.items():
        (stage / 'game-hook' / dst).write_bytes(z.read(src))
(stage / 'game-hook' / 'README.txt').write_text(
 "OBS Studio's game capture hook, version 32.2.2, unchanged, from https://github.com/obsproject/obs-studio/releases/tag/32.2.2\n"
 "Licensed under the GNU GPL v2 (OBS-LICENSE.txt).\n")
PY

echo "== download previous release for delta =="
PREV=$(gh release list --repo "$REPO" --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName' 2>/dev/null || true)
if [ -n "$PREV" ] && [ "$PREV" != "v$VERSION" ]; then
  PREV_VER="${PREV#v}"
  # Only the immediately previous full package is needed to make the delta
  # (and is the only previous asset releases.win.json references).
  gh release download "$PREV" --repo "$REPO" --pattern "NitroClip-$PREV_VER-full.nupkg" -D "$OUT" 2>/dev/null || true
fi

echo "== vpk pack =="
PACK_ARGS=(--packId NitroClip --packVersion "$VERSION" --packDir "$STAGE" --mainExe nitroclip.exe --runtime win-x64 --packTitle NitroClip --packAuthors "Nitro homelab (HasteClip by Kaillr)" --icon crates/app/assets/icon.ico --outputDir "$OUT")
if [ -n "${VPK_SIGN_PARAMS:-}" ]; then
  PACK_ARGS+=(--signParams "$VPK_SIGN_PARAMS")
fi
vpk '[win]' pack "${PACK_ARGS[@]}"

# vpk needs the previous full package in OUT to build the delta, but must not
# publish it as an asset of this release or leave it in the new release feed.
python3 - "$OUT" "$VERSION" <<'PYCLEAN'
import json, sys
from pathlib import Path
out, version = Path(sys.argv[1]), sys.argv[2]
prefix = f"NitroClip-{version}-"
for p in out.glob("NitroClip-*-full.nupkg"):
    if p.name not in (f"{prefix}full.nupkg",):
        p.unlink()
feed = out / "releases.win.json"
if feed.exists():
    data = json.loads(feed.read_text())
    data["Assets"] = [a for a in data.get("Assets", []) if a.get("Version") == version and str(a.get("FileName", "")).startswith(prefix)]
    feed.write_text(json.dumps(data, separators=(",", ":")))
legacy = out / "RELEASES"
if legacy.exists():
    lines = [l for l in legacy.read_text(encoding="utf-8-sig").splitlines() if f"NitroClip-{version}-" in l]
    legacy.write_text("\ufeff" + "\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")
PYCLEAN

cat > "$OUT/NITRO_RELEASE_NOTES.txt" <<'NOTES'
NitroClip is an unofficial fork of HasteClip by Kaillr (GPL-3.0-or-later), branded for the nitro homelab. Modified 2026-12-23; see NOTICE.md.
- Installer: NitroClip-win-Setup.exe (per-user, no admin; unsigned, so SmartScreen may warn: More info -> Run anyway).
- Portable: NitroClip-win-Portable.zip (unpack and run nitroclip.exe).
- Dark-only Night Chart UI; custom background gets real frosted-glass panels/sidebar/titlebar/cards.
- Updates: release assets include a signed Ed25519 manifest (`NitroClip-release.json` + `.sig`) with a signed `created_at` timestamp and asset hashes; the updater trusts the built-in current/next keys (rotation) and verifies before trusting a release/feed. Windows Authenticode signing is supported via optional `VPK_SIGN_PARAMS` (no certificate bundled yet; unsigned builds warn). Existing releases are never overwritten.
- Separate NitroClip data: settings/background/key state migrated once from `hasteclip` to `nitroclip` (caches/thumbnails/proxies skipped); control port 52132, GSI port 52129; default clips folder `Videos/nitroclip`; Linux web pages disabled (no upstream CEF fetch).
- App/crate/binary renamed to `nitroclip` (`nitroclip.exe`); startup entries and Velopack shortcuts refresh on update. Upstream HasteClip account/cloud code is feature-gated off by default (`upstream-cloud`), shrinking the default build.
- License gate: only terminal server refusals (invalid/revoked/expired key, device limit/mismatch, blacklist) lock; rate limits, gateway/5xx and malformed replies retry; server-signed 7-day offline lease (Ed25519 pinned host key, bound to key hash/device/license expiry, with a persisted seen_at high-water mark against clock rollback) after a successful check; invalid lease data is logged and ignored without blocking online sign-in; heartbeat failures auto-renew the saved key; capture/buffer is kept when the gate rechecks; key stored in Windows Credential Manager / OS keychain where available; deviceId sent as a salted hash. Settings → About shows License status (expires, last verified, offline grace) with Retry now.
- Smart clip pipeline: `scripts/smart_clip/smart_clip.py` runs a local faster-whisper transcript, auto title, WebVTT/SRT captions, titled 1280x720 thumbnail, Clips upload (clip, thumbnail, captions and transcript) and Discord report embed; the Clips service stores/serves captions and shows a caption track plus transcript on the share page.
- Per-game recording profiles: Settings → Video → Profiles sets a game's own FPS, resolution, bitrate and microphone/desktop audio mix; overrides start with the game (a replay-buffer-only capture restarts with the new profile when the game changes). Game detection now recognises emulators (Dolphin, RetroArch, PCSX2, RPCS3, DuckStation, PPSSPP, Cemu, Ryujinx, yuzu, Citra/Lime3DS, mGBA, melonDS and others, taking the game from the window title when present), indie engine folders (Unity/Godot/GameMaker/RPG Maker/Love2D), itch.io apps and `Games` folders.
- Rich Discord embeds from the app: set a Discord webhook in Settings → App (stored as a secret, never logged) to post title, preview picture, game, length and share link from Share to Nitro, optionally automatically after an upload. Uses Discord's channel webhook API with mentions disabled.
- Update rollout & health: opt-in "Share update health" sends only version/platform/channel/launch-health counters (no identifiers, clips or account; IP not stored) to clips.nitrocmd.app. `scripts/channel-pointer.sh guard <channel>` uses aggregated health to halve rollout above a failure-rate threshold or promote rollout after a soak period; revoking without explicit rollout starts cautiously. Public release dashboard https://nitrocmd.app/releases/ shows live signed pointers (version, seq, expiry, rollout, revoked), opt-in health and pointer history. A weekly workflow opens/updates an issue when pointers approach their 21-day expiry.
- Release packaging & signing: Linux artifacts include the tarball, AppImage and Flatpak bundle (`scripts/package-linux.sh`) through the same verified pipeline. Windows Authenticode signing supports `WINDOWS_CERT_PFX_BASE64`/`WINDOWS_CERT_PASSWORD` (or `VPK_SIGN_PARAMS`) with post-build verification; macOS supports Developer ID signing (`MAC_SIGNING_IDENTITY`) plus notarization/stapling (`APPLE_ID`/`APPLE_TEAM_ID`/`APPLE_APP_SPECIFIC_PASSWORD` or API key) and entitlements. Key docs add `scripts/offline-backup-drill.sh` and scheduled rollout/expiry workflows.
- Post-update What's new window backed by `CHANGELOG.md` (embedded in the binary): shows the running version's notes plus skipped versions, skips first installs, shows a rolled-back notice instead of notes on rollback, and adds a Settings toggle plus About Release history. Release scripts extract the version's changelog section into the signed manifest notes and release body and fail if it is missing.
- Update state hardening: process-wide lock with atomic unique temp files, `.bak` recovery, separate seq-floor file, clean exits count as healthy, blocked versions expire after 7 days with Try this version again, SemVer prerelease ordering, and cached pointer revoked/rollout/version/seq policy on GitHub fallback. Health reports are rate-limited/deduplicated per day and the rollout guard requires minimum sample and failure counts.
- Quality & UX: first-run guided setup wizard (clips folder, audio sources, shortcut, update channel); user-initiated Export diagnostics zip with redacted settings; nitroclip://save-clip and nitroclip://mark-moment URL scheme for macOS Shortcuts (plus Linux desktop actions, Windows URL protocol and `nitroclip --action` CLI on all platforms); accessible roles/labels and visible keyboard focus on custom controls; English/Spanish language baseline; checked-in golden/UI screenshot tests with CI diff artifacts.
- Update reliability: release manifests carry signed asset sizes and signed release notes; the update prompt shows What's new and offers Skip this version (with Offer again in Settings). Downloads resume via HTTP Range and verify the signed size and SHA-256. Signed channel pointers support rollout percentages (`channel-pointer.sh --rollout N`), expiry refresh, revocation and rollback. A version that crashes during its first-launch health window is marked bad and the app offers the previous signed release to restore. Release keys have a custody/rotation guide (`docs/release-keys.md`) and offline rehearsal script (`scripts/rehearse-key-rotation.sh`); Windows Authenticode signing is verified when `VPK_SIGN_PARAMS` is set, and the release workflow builds Linux and macOS artifacts alongside Windows through the same signed-manifest verification and channel pointer publication.
- Signed update channel pointers: `nitrocmd.app/updates` serves signed `stable`/`beta` pointers (with `-linux`/`-macos` platform variants and `.sig`) from the repo's `updates` branch via a nitrocmd Pages Function. Pointers carry a monotonic `seq`, required `expires_at`, `revoked` versions, platform-aware assets and hashes; updaters verify signature/channel/expiry/seq/asset hashes, keep the highest seq seen, cache ETag/304 responses, support rollback for revoked installs, ignore releases without their platform asset, and fall back to the signed GitHub release list when a pointer is unreachable. `scripts/channel-pointer.sh <stable|beta> <version> [--revoke V]` (and `refresh`) publishes them, `scripts/verify-release.sh` verifies local/remote releases and live pointers, and the release workflow now verifies and publishes pointers in the protected release environment.
- Recovery and library banners: fixed the banner row stretching to the full window height (which hid the library and left its buttons floating mid-window); the actions now stay beside the notice, or under it in a narrow window, and the banner stays compact.
- Upgrade migration: copies only settings (with paths rewritten), background, sounds/links/voice samples in the background, and removes the old plaintext `hasteclip/license.json`; caches, thumbnails, proxies, updates and old account/share token files are skipped.
- Discord activity: fixes the profile activity getting stuck on an old game/state after running for a while — replies from Discord's local pipe are now drained (left unread they filled the pipe and froze updates), updates are coalesced to Discord's 15-second limit with a keepalive that notices Discord restarts, and rejected activities/errors are read and retried. Discord pipe reads/writes use overlapped I/O with timeouts and cancellation on Windows (and timeouts on Unix), so a Discord that stops reading can't wedge the presence thread. Also fixes Geometry Dash (and other games) not being named in Rich Presence — the game stays tracked while Discord activity is on even when clipping isn't running ("Playing Geometry Dash", "Clipping/Recording/Streaming Geometry Dash", or "Ready to clip" with no game), Geometry Dash has a built-in fallback when Discord's games list isn't loaded yet/unavailable, game icon URLs have no query string, and a rejected game badge falls back to showing the game without the badge instead of losing the activity update.
- Editor audio tracks: mute/volume/keyframes are matched to the clip's audio streams by stream index when the edit loads (a shuffled, short or stale edit.json can no longer mute the wrong track or leave a muted track audible), and a lane's M/S/menu change reaches the preview during that same frame instead of waiting for the next repaint. Each mute/unmute is logged with the track and audio stream index, and the track decode/mute layout is logged at debug.
- Beta update check fix: release lists are sorted newest-published first like Velopack, so Beta finds the newer beta manifest instead of failing with "The update feed doesn't match the signed release"; release packaging no longer uploads/feeds the previous full nupkg.
- Reliable clip saving: the Saving state is driven by ordered capture-thread events (a fast shortcut/voice/control save can no longer leave the button stuck on "Saving…"), saved clips move once straight to their automatic name without replacing existing clips, clips sync to disk in 64 MB chunks while written so the final flush before "Clip saved" is small (and macOS flushes after AVAssetWriter finishes), and the toast shows the save time; a save-thread panic still reports an error, leftover `.writing` and recovered clips are validated as complete MP4/MOV files before moving to a visible `Recovered/` folder on next launch, and a configured clips folder that really fails falls back to a local `Recovered` folder with a banner to move them back or open the folder. Folder probes run off-thread, allow one probe in flight, cache real answers briefly, and treat a timeout as unknown (trying the configured folder) rather than mistaking a slow disk/NAS for unavailable. Partial scan errors show the readable clips behind a non-blocking banner and only pause metadata pruning; update manifest fetch errors are transport errors (retried/reported, not skipped). Saved links keep a 7-day grace after expiry. Live source mute/volume changes (rows, settings dialog, tray) reach the capture immediately. Releases now default to beta/prerelease so stable testers aren't notified every build.
- Built-in clip names: clips are automatically named "Game - detail - length · time" (e.g. "Counter-Strike 2 - 3 kills on Mirage - 1m 30s · 16.12.05") or "Game - length · time" ("Desktop - 54s · 16.12.05", 24-hour with seconds) with no setting to manage; older 4.12 PM names still show as 4:12 PM; older timestamp clips and existing auto-names gain their capture time once on launch, custom names stay untouched.
- UI readability/accessibility: custom backgrounds stay sharp with translucent frosted-glass panels (dimming is continuous 0-90%, automatically chosen from the picture's bright areas / 90th-percentile luma, with a contrast warning), brighter helper text, WCAG contrast tests per palette; Settings → App adds interface scale, text size, high contrast and reduced-motion; selected options use accent fill/outline (destructive delete in red, with first-time warning), warnings use amber icon/actions (mic signal → raise level/open sound settings; Steam → open Steam settings), page headings stay transparent over custom backgrounds (no header strip/divider), library sort/collapse are real controls, cards show favorite/tag/Nitro-share badges and share expiry, game icons fall back to the executable, stopping clipping with buffered footage asks first, voice samples are off by default with location and Delete all, legacy Hasteclip folders get a one-time move offer, and Windows supports Windows 11 snap layouts on the custom title bar.
- On-screen indicator: top-left click-through card says "Clip saved" plus the clip name, redesigned with an icon tile; toggle in Settings → App or the tray menu (unavailable on Wayland).
- NitroWake: offline "nitro clip that", screenshot/mark, start/stop, mute/unmute, timed saves 1-120 seconds/minutes. Stop/mute voice commands are opt-in (off by default), high-confidence and chime-confirmed.
- Auto-updates come from this fork's GitHub releases (release assets here), never from upstream HasteClip.
- Settings Account and Cloud storage panes removed for now; cloud backup disabled; upstream account not loaded.
- Share to Nitro uploads a browser copy to https://clips.nitrocmd.app with zero setup, progress/Cancel, upload queue with automatic retry and resumable chunked uploads (falls back to single POST against older servers), optional expiry (30 days default), vertical 9:16 copy, saved links and revoke; expired saved links and their keychain entries are pruned after a 7-day grace period and saves only rewrite changed links' secrets. The default copied/shown link is the share page https://clips.nitrocmd.app/<id> (Discord embeds it with title and player); direct .mp4, Markdown and HTML embed are copy variants. A server-side manage link/dashboard lets you extend or revoke a share without the app; share actions no longer pop the overlay indicator. Upload tokens only go over HTTPS or private-network HTTP; the upload token and saved links' tokens/manage URLs are kept in the OS keychain where available (file fallback), a revoked or expired token re-registers once, and temp curl configs are cleaned up on every path.
- Discord activity says "Clipping with NitroClip" while idle and refreshes every 15 s to notice Discord client restarts; with a game it shows "Clipping Dispatch" / "with NitroClip" (or Recording/Streaming) while capturing a game, with a Get NitroClip button and stronger game detection (executable, file description, store folder, process list, Unreal shipping exe, window title) without mistaking chat/desktop apps like RustCord for games, game icon small badge, and keeping the game recognised while alt-tabbed. Turned on once for upgraded settings; toggle in Settings → App.
- Library and desktop: favorites and editable tags with sidebar filters (kept in .hasteclip/tags.json and archive export/import; tags survive mtime-only changes, mismatched clips stay unverified, unreadable tags.json is never overwritten and offers .bak restore, offline/empty library keeps metadata behind Retry/Use empty folder, Settings → Clips exports/imports tags/favorites/collections as JSON), bulk delete/move/export with a selection bar, a tray menu with Share last clip and Mute mic, and an optional on-screen indicator pill for capture/save/share events (disabled on Wayland). Overlay pills show in fullscreen and windowed mode; file pickers remain native.
- Update channels: signed manifests carry stable/beta channel; Settings → Updates picks Stable (tested releases) or Beta (prereleases too). `scripts/release-local.sh <version> [stable|beta]` and the workflow select the channel. Custom wake phrase/command lists are deferred (NitroWake keeps the fixed command set).
- Security: clip-import limits (including actual unpacked bytes) and media/asset allow-list; curl absolute System32 path; release workflows pinned/scoped; share server adds registration/upload rate limits, storage/clip quotas, MP4 validation, default expiry, uploader-token registry with revocation/expiry, IP ban list and admin stats; Opela uses atomic D1 rate limits and signed offline leases; metadata backup import validates format/version/size and library-relative keys.
NOTES
printf -- '- Source code: [NitroClip-source-%s.zip](https://github.com/%s/releases/download/%s/NitroClip-source-%s.zip)\n' "$VERSION" "$REPO" "$TAG" "$VERSION" >> "$OUT/NITRO_RELEASE_NOTES.txt"
git archive --format=zip --prefix="nitroclip-$VERSION/" HEAD -o "$OUT/NitroClip-source-$VERSION.zip"

echo "== extract changelog section =="
CHANGELOG_SECTION="$WORK/changelog-section.md"
python3 "$ROOT/scripts/changelog_section.py" "$VERSION" > "$CHANGELOG_SECTION" || {
  echo "Missing CHANGELOG.md section for $VERSION; refusing to release." >&2
  exit 1
}
cat "$CHANGELOG_SECTION" "$OUT/NITRO_RELEASE_NOTES.txt" > "$WORK/release-body.md"

echo "== sign release manifest =="
python3 - "$OUT" "$VERSION" "$CHANNEL" "$CHANGELOG_SECTION" <<'PYSIGN'
import datetime, hashlib, json, sys
from pathlib import Path
out, version, channel, section = Path(sys.argv[1]), sys.argv[2], sys.argv[3], Path(sys.argv[4])
skip = {"NitroClip-release.json", "NitroClip-release.json.sig"}
assets = {}
sizes = {}
for p in sorted(out.iterdir()):
    if p.is_file() and p.name not in skip:
        data = p.read_bytes()
        assets[p.name] = hashlib.sha256(data).hexdigest()
        sizes[p.name] = len(data)
created_at = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
notes = section.read_text(encoding="utf-8")[:30000]
manifest = {"version": version, "created_at": created_at, "channel": channel, "assets": assets, "sizes": sizes, "notes": notes}
(out / "NitroClip-release.json").write_text(json.dumps(manifest, sort_keys=True, separators=(",", ":")))
PYSIGN
SIGN_KEY="${NITRO_SIGNING_KEY:-$HOME/.config/nitroclip/release-signing.pem}"
if [ ! -f "$SIGN_KEY" ]; then echo "Missing release signing key: $SIGN_KEY" >&2; exit 1; fi
OPENSSL_ARGS=(-sign -inkey "$SIGN_KEY" -rawin -in "$OUT/NitroClip-release.json" -out "$OUT/NitroClip-release.json.sig")
if [ -n "${NITRO_SIGNING_KEY_PASSPHRASE:-}" ]; then
  OPENSSL_ARGS+=(-passin env:NITRO_SIGNING_KEY_PASSPHRASE)
fi
openssl pkeyutl "${OPENSSL_ARGS[@]}"

echo "== verify release =="
"$ROOT/scripts/verify-release.sh" "$VERSION" --channel "$CHANNEL" --local-dir "$OUT"

echo "== publish =="
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  echo "Release $TAG already exists; refusing to overwrite a published release." >&2
  exit 1
fi
if [ "$CHANNEL" = "beta" ]; then
  gh release create "$TAG" --repo "$REPO" --title "NitroClip $VERSION" --notes-file "$WORK/release-body.md" --prerelease "$OUT"/*
else
  gh release create "$TAG" --repo "$REPO" --title "NitroClip $VERSION" --notes-file "$WORK/release-body.md" --latest "$OUT"/*
fi
gh release view "$TAG" --repo "$REPO" --json url,assets --jq '{url,assets:[.assets[].name]}'

echo "== verify published release =="
REMOTE_ARGS=("$VERSION" --remote --channel "$CHANNEL")
if [ "$CHANNEL" = "stable" ]; then REMOTE_ARGS+=(--latest); fi
"$ROOT/scripts/verify-release.sh" "${REMOTE_ARGS[@]}"

echo "== publish channel pointer =="
"$ROOT/scripts/channel-pointer.sh" "$CHANNEL" "$VERSION" --rollout "${NITRO_ROLLOUT:-100}" --deploy
