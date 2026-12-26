#!/usr/bin/env bash
# Sign and publish a NitroClip update channel pointer on nitrocmd.app.
#
# Usage: scripts/channel-pointer.sh <stable|beta> <version> [--deploy]
#
# A pointer is a signed release manifest (same Ed25519 keys and format the app
# already verifies) naming one release version and every asset hash. Beta
# pointers may carry a stable manifest (Beta also receives stable releases).
# Publishing a stable release moves both stable and beta pointers; publishing
# a beta release moves only beta. Existing GitHub releases are never modified,
# so a failed release can be rolled back by signing a pointer to the previous
# version, and a tested beta can be promoted without rebuilding it.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO="kashcmdd/hasteclip"
SIGN_KEY="${NITRO_SIGNING_KEY:-$HOME/.config/nitroclip/release-signing.pem}"
NITROCMD_DIR="${NITROCMD_DIR:-$ROOT/../nitrocmd}"
CHANNEL="${1:?usage: channel-pointer.sh <stable|beta> <version> [--deploy]}"
VERSION="${2:?usage: channel-pointer.sh <stable|beta> <version> [--deploy]}"
DEPLOY=0
shift 2
while [ $# -gt 0 ]; do
  case "$1" in
    --deploy) DEPLOY=1; shift ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) echo "channel-pointer: unknown option $1" >&2; exit 2 ;;
  esac
done
case "$CHANNEL" in stable|beta) ;; *) echo "channel-pointer: channel must be stable or beta" >&2; exit 2 ;; esac
python3 - "$VERSION" <<'PY'
import re, sys
if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}", sys.argv[1]):
    print(f"channel-pointer: unsafe version {sys.argv[1]!r}", file=sys.stderr)
    raise SystemExit(2)
PY
TAG="v$VERSION"
[ -f "$SIGN_KEY" ] || { echo "channel-pointer: missing release signing key: $SIGN_KEY" >&2; exit 1; }
[ -d "$NITROCMD_DIR" ] || { echo "channel-pointer: nitrocmd directory not found: $NITROCMD_DIR" >&2; exit 1; }

TMP="$(mktemp -d "${TMPDIR:-/tmp}/nitroclip-pointer.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

# Verify the release itself first: its signed manifest, asset hashes/feed and
# GitHub flags. A promoted beta manifest is still allowed to say "beta" on
# GitHub while this pointer's page says "stable".
"$ROOT/scripts/verify-release.sh" "$VERSION" --remote

gh release download "$TAG" --repo "$REPO" \
  --pattern NitroClip-release.json --pattern NitroClip-release.json.sig \
  -D "$TMP"
python3 "$ROOT/scripts/verify_release.py" \
  --manifest "$TMP/NitroClip-release.json" \
  --signature "$TMP/NitroClip-release.json.sig" \
  --expect-version "$VERSION"

python3 - "$TMP/NitroClip-release.json" "$TMP/pointer.json" "$VERSION" "$CHANNEL" <<'PY'
import datetime, json, sys
source, out, version, channel = sys.argv[1:]
manifest = json.load(open(source))
created_at = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
pointer = {
    "version": version,
    "created_at": created_at,
    "channel": channel,
    "assets": dict(sorted(manifest["assets"].items())),
}
with open(out, "w", encoding="utf-8") as f:
    f.write(json.dumps(pointer, sort_keys=True, separators=(",", ":")))
PY

OPENSSL_ARGS=(-sign -inkey "$SIGN_KEY" -rawin -in "$TMP/pointer.json" -out "$TMP/pointer.json.sig")
if [ -n "${NITRO_SIGNING_KEY_PASSPHRASE:-}" ]; then
  OPENSSL_ARGS+=(-passin env:NITRO_SIGNING_KEY_PASSPHRASE)
fi
openssl pkeyutl "${OPENSSL_ARGS[@]}"
python3 "$ROOT/scripts/verify_release.py" \
  --manifest "$TMP/pointer.json" --signature "$TMP/pointer.json.sig" \
  --expect-version "$VERSION" --expect-channel "$CHANNEL"

UPDATES_DIR="$NITROCMD_DIR/public/updates"
mkdir -p "$UPDATES_DIR"
install -m 644 "$TMP/pointer.json" "$UPDATES_DIR/$CHANNEL.json"
install -m 644 "$TMP/pointer.json.sig" "$UPDATES_DIR/$CHANNEL.json.sig"
if [ "$CHANNEL" = "stable" ]; then
  # Beta users follow every stable release too; keep beta on the same newest
  # build until a newer beta is published.
  install -m 644 "$TMP/pointer.json" "$UPDATES_DIR/beta.json"
  install -m 644 "$TMP/pointer.json.sig" "$UPDATES_DIR/beta.json.sig"
fi

if git -C "$NITROCMD_DIR" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  if ! git -C "$NITROCMD_DIR" diff --quiet -- public/updates \
    || [ -n "$(git -C "$NITROCMD_DIR" ls-files --others --exclude-standard -- public/updates)" ]; then
    git -C "$NITROCMD_DIR" add -- public/updates
    git -C "$NITROCMD_DIR" commit -m "updates: $CHANNEL pointer -> v$VERSION" -- public/updates
  fi
fi
echo "== signed $CHANNEL pointer v$VERSION in $UPDATES_DIR =="

if [ "$DEPLOY" -eq 1 ]; then
  if [ -z "${CLOUDFLARE_API_TOKEN:-}" ]; then
    for token_file in \
      "$HOME/.config/homelab/cloudflare-pages.token" \
      "$HOME/.config/homelab/cloudflare-api.token"; do
      if [ -r "$token_file" ]; then
        export CLOUDFLARE_API_TOKEN="$(cat "$token_file")"
        break
      fi
    done
  fi
  [ -n "${CLOUDFLARE_API_TOKEN:-}" ] || { echo "channel-pointer: no Cloudflare API token to deploy nitrocmd.app" >&2; exit 1; }
  export CLOUDFLARE_ACCOUNT_ID="${CLOUDFLARE_ACCOUNT_ID:-7f11aacfd24aa936e5f672976e2f428f}"
  (cd "$NITROCMD_DIR" && npm run deploy)
  "$ROOT/scripts/verify-release.sh" --pointer "$CHANNEL" --version "$VERSION"
  if [ "$CHANNEL" = "stable" ]; then
    "$ROOT/scripts/verify-release.sh" --pointer beta --version "$VERSION"
  fi
else
  echo "channel-pointer: files written; deploy nitrocmd.app (cd $NITROCMD_DIR && npm run deploy) to publish"
fi
