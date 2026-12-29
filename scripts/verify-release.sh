#!/usr/bin/env bash
# Verify a NitroClip release (and optionally its live signed channel pointer)
# with the same trusted Ed25519 keys built into the app.
#
# Usage:
#   scripts/verify-release.sh <version> [--channel stable|beta] --local-dir DIR [--require-platforms windows,linux,macos]
#   scripts/verify-release.sh <version> [--channel stable|beta] --remote [--latest]
#   scripts/verify-release.sh --pointer stable|beta [--platform windows|linux|macos] [--version VERSION]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO="kashcmdd/hasteclip"
PY="$ROOT/scripts/verify_release.py"
deploy_url() {
  local base="${NITROCLIP_UPDATES_URL:-https://nitrocmd.app/updates}"
  printf '%s/%s' "${base%/}" "$1"
}

pointer=""
platform="windows"
version=""
channel=""
local_dir=""
require_platforms="windows"
remote=0
latest=0
while [ $# -gt 0 ]; do
  case "$1" in
    --pointer) pointer="${2:?--pointer needs stable or beta}"; shift 2 ;;
    --platform) platform="${2:?--platform needs windows, linux or macos}"; shift 2 ;;
    --version) version="${2:?--version needs a version}"; shift 2 ;;
    --channel) channel="${2:?--channel needs stable or beta}"; shift 2 ;;
    --local-dir) local_dir="${2:?--local-dir needs a directory}"; shift 2 ;;
    --require-platforms) require_platforms="${2:?--require-platforms needs windows,linux,macos}"; shift 2 ;;
    --remote) remote=1; shift ;;
    --latest) latest=1; shift ;;
    -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
    -*) echo "verify-release: unknown option $1" >&2; exit 2 ;;
    *) version="$1"; shift ;;
  esac
done
case "$channel" in ""|stable|beta) ;; *) echo "verify-release: unknown channel $channel" >&2; exit 2 ;; esac
case "$pointer" in ""|stable|beta) ;; *) echo "verify-release: unknown pointer channel $pointer" >&2; exit 2 ;; esac
case "$platform" in windows|linux|macos) ;; *) echo "verify-release: unknown platform $platform" >&2; exit 2 ;; esac

TMP="$(mktemp -d "${TMPDIR:-/tmp}/nitroclip-verify.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

if [ -n "$pointer" ]; then
  [ -z "$local_dir" ] && [ "$remote" -eq 0 ] || { echo "verify-release: --pointer is its own mode" >&2; exit 2; }
  base_file="$pointer"
  if [ "$platform" = "linux" ]; then base_file="$pointer-linux"; fi
  if [ "$platform" = "macos" ]; then base_file="$pointer-macos"; fi
  json_url="$(deploy_url "$base_file.json")"
  sig_url="$(deploy_url "$base_file.json.sig")"
  ok=0
  last_error=""
  # Channel pointer updates can take a little while to appear through
  # GitHub's raw branch cache; poll for up to a minute.
  for try in $(seq 1 30); do
    stamp="$(date +%s%N)"
    if curl -fsS -m 20 "${json_url}?v=${stamp}" -o "$TMP/pointer.json" \
      && curl -fsS -m 20 "${sig_url}?v=${stamp}" -o "$TMP/pointer.json.sig"; then
      args=(--manifest "$TMP/pointer.json" --signature "$TMP/pointer.json.sig" --pointer-channel "$pointer")
      [ -n "$version" ] && args+=(--expect-version "$version")
      if python3 "$PY" "${args[@]}"; then
        ok=1
        break
      fi
      last_error="pointer at $json_url failed verification"
    else
      last_error="couldn't fetch $json_url"
    fi
    sleep 2
  done
  if [ "$ok" -ne 1 ]; then
    echo "verify-release: $last_error" >&2
    exit 1
  fi
  exit 0
fi

[ -n "$version" ] || { echo "usage: verify-release.sh <version> (--local-dir DIR | --remote) [--channel stable|beta]" >&2; exit 2; }
python3 - "$version" <<'PY'
import re, sys
if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}", sys.argv[1]):
    print(f"verify-release: unsafe version {sys.argv[1]!r}", file=sys.stderr)
    raise SystemExit(2)
PY
TAG="v$version"

if [ -n "$local_dir" ]; then
  [ "$remote" -eq 0 ] || { echo "verify-release: choose --local-dir or --remote" >&2; exit 2; }
  args=(--manifest "$local_dir/NitroClip-release.json" --signature "$local_dir/NitroClip-release.json.sig" --expect-version "$version" --assets-dir "$local_dir" --require-platforms "$require_platforms")
  [ -n "$channel" ] && args+=(--expect-channel "$channel")
  python3 "$PY" "${args[@]}"
  exit 0
fi

[ "$remote" -eq 1 ] || { echo "verify-release: choose --local-dir or --remote" >&2; exit 2; }
command -v gh >/dev/null || { echo "verify-release: gh is required for --remote" >&2; exit 1; }
gh release view "$TAG" --repo "$REPO" --json assets,isPrerelease \
  > "$TMP/release.json"
gh release download "$TAG" --repo "$REPO" \
  --pattern NitroClip-release.json --pattern NitroClip-release.json.sig --pattern releases.win.json \
  -D "$TMP"
args=(--manifest "$TMP/NitroClip-release.json" --signature "$TMP/NitroClip-release.json.sig" --expect-version "$version" --feed "$TMP/releases.win.json")
[ -n "$channel" ] && args+=(--expect-channel "$channel")
python3 "$PY" "${args[@]}"

python3 - "$TMP/release.json" "$TMP/NitroClip-release.json" <<'PY'
import json, sys
release = json.load(open(sys.argv[1]))
manifest = json.load(open(sys.argv[2]))
names = {a.get("name") for a in release.get("assets", []) if isinstance(a, dict)}
missing = [name for name in manifest["assets"] if name not in names]
if missing:
    raise SystemExit(f"verify-release: release {release.get('tagName', '?')} is missing assets: {', '.join(missing)}")
channel = manifest["channel"]
want_prerelease = channel == "beta"
if bool(release.get("isPrerelease")) != want_prerelease:
    raise SystemExit(f"verify-release: manifest channel {channel} but GitHub prerelease={release.get('isPrerelease')}")
print(f"verified remote release v{manifest['version']}: {len(manifest['assets'])} assets listed, manifest, feed and signature match")
PY
if [ "$latest" -eq 1 ]; then
  latest_tag="$(gh api "repos/$REPO/releases/latest" --jq .tag_name)"
  [ "$latest_tag" = "$TAG" ] || { echo "verify-release: GitHub latest is $latest_tag, expected $TAG" >&2; exit 1; }
  echo "verified GitHub latest is $TAG"
fi
