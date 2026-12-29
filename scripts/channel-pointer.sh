#!/usr/bin/env bash
# Sign and publish NitroClip update channel pointers.
#
# Usage:
#   scripts/channel-pointer.sh <stable|beta> <version> [--deploy] [--revoke V]...
#                              [--expires-days N] [--rollout PERCENT]
#   scripts/channel-pointer.sh refresh <stable|beta> [--deploy] [--expires-days N] [--rollout PERCENT]
#   scripts/channel-pointer.sh guard <stable|beta> [--deploy] [--dry-run]
#                              [--health-file FILE | --health-url URL]
#                              [--max-failure-rate N] [--min-reports N]
#                              [--min-failures N] [--soak-hours N] [--expires-days N]
#
# Pointers are signed manifests (Ed25519, same keys the app trusts) with a
# monotonic `seq`, a required `expires_at`, an optional `revoked` list, an
# optional `rollout` percentage, and every release asset's SHA-256. They live
# on the `updates` branch of this repo and are served by nitrocmd.app/updates/*;
# no Cloudflare token is needed.
#
# Publishing a stable release updates stable pointers (and beta pointers when
# not newer), for every platform asset the release contains. A Windows-only
# release never overwrites the Linux/macOS pointers. Existing GitHub releases
# are never modified: rolling back means signing a new pointer with a higher
# seq (and --revoke for the bad version); `refresh` re-signs existing pointers
# with a new expiry. Revoking without an explicit --rollout starts the
# replacement at a cautious rollout (or halves an existing pointer's rollout).
# `guard` reads opt-in update health counts and either halves rollout when the
# failure rate is too high, or promotes rollout after a soak period.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO="kashcmdd/hasteclip"
SIGN_KEY="${NITRO_SIGNING_KEY:-$HOME/.config/nitroclip/release-signing.pem}"
POINTER_BRANCH="${POINTER_BRANCH:-updates}"
EXPIRES_DAYS=21
ROLLOUT=""
DEPLOY=0
REVOKES=()
REFRESH=0
GUARD=0
DRY_RUN=0
HEALTH_FILE=""
HEALTH_URL="${NITRO_HEALTH_URL:-https://clips.nitrocmd.app/api/v1/update-health/summary}"
MAX_FAILURE_RATE=5
MIN_REPORTS=10
MIN_FAILURES=3
SOAK_HOURS=24
MODE=""
CHANNEL=""
VERSION=""
POSITIONAL=()
while [ $# -gt 0 ]; do
  case "$1" in
    --deploy) DEPLOY=1; shift ;;
    --revoke) REVOKES+=("${2:?--revoke needs a version}"); shift 2 ;;
    --expires-days) EXPIRES_DAYS="${2:?--expires-days needs a number}"; shift 2 ;;
    --rollout) ROLLOUT="${2:?--rollout needs a percentage}"; shift 2 ;;
    --health-file) HEALTH_FILE="${2:?--health-file needs a path}"; shift 2 ;;
    --health-url) HEALTH_URL="${2:?--health-url needs a URL}"; shift 2 ;;
    --max-failure-rate) MAX_FAILURE_RATE="${2:?--max-failure-rate needs a percentage}"; shift 2 ;;
    --min-reports) MIN_REPORTS="${2:?--min-reports needs a number}"; shift 2 ;;
    --min-failures) MIN_FAILURES="${2:?--min-failures needs a number}"; shift 2 ;;
    --soak-hours) SOAK_HOURS="${2:?--soak-hours needs a number}"; shift 2 ;;
    --dry-run) DRY_RUN=1; shift ;;
    refresh) REFRESH=1; shift ;;
    guard) GUARD=1; shift ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    -*) echo "channel-pointer: unknown option $1" >&2; exit 2 ;;
    *) POSITIONAL+=("$1"); shift ;;
  esac
done
[ "$EXPIRES_DAYS" -ge 1 ] 2>/dev/null || { echo "channel-pointer: --expires-days must be a positive integer" >&2; exit 2; }
[ "$REFRESH" -eq 0 ] || [ "$GUARD" -eq 0 ] || { echo "channel-pointer: choose refresh or guard, not both" >&2; exit 2; }
[ "$MIN_REPORTS" -ge 1 ] 2>/dev/null || { echo "channel-pointer: --min-reports must be a positive integer" >&2; exit 2; }
[ "$MIN_FAILURES" -ge 1 ] 2>/dev/null || { echo "channel-pointer: --min-failures must be a positive integer" >&2; exit 2; }
python3 - "$MAX_FAILURE_RATE" "$SOAK_HOURS" <<'PY'
import sys
try:
    rate = float(sys.argv[1]); soak = float(sys.argv[2])
except ValueError:
    raise SystemExit("channel-pointer: --max-failure-rate and --soak-hours must be numbers")
if not (0 <= rate <= 100) or soak <= 0:
    raise SystemExit("channel-pointer: --max-failure-rate must be 0-100 and --soak-hours positive")
PY
if [ -n "$ROLLOUT" ]; then
  case "$ROLLOUT" in
    ''|*[!0-9]*) echo "channel-pointer: --rollout must be a percentage from 1 to 100" >&2; exit 2 ;;
  esac
  [ "$ROLLOUT" -ge 1 ] && [ "$ROLLOUT" -le 100 ] || { echo "channel-pointer: --rollout must be a percentage from 1 to 100" >&2; exit 2; }
fi
case "${#POSITIONAL[@]}" in
  0)
    echo "usage: channel-pointer.sh <stable|beta> <version> [--deploy] [--revoke V]... [--expires-days N]" >&2
    echo "       channel-pointer.sh refresh <stable|beta> [--deploy] [--expires-days N]" >&2
    exit 2 ;;
  1)
    CHANNEL="${POSITIONAL[0]}"
    [ "$REFRESH" -eq 1 ] || [ "$GUARD" -eq 1 ] || { echo "channel-pointer: missing version" >&2; exit 2; } ;;
  2)
    [ "$REFRESH" -eq 0 ] && [ "$GUARD" -eq 0 ] || { echo "channel-pointer: refresh/guard takes only a channel" >&2; exit 2; }
    CHANNEL="${POSITIONAL[0]}"
    VERSION="${POSITIONAL[1]}" ;;
  *) echo "channel-pointer: too many arguments" >&2; exit 2 ;;
esac
case "$CHANNEL" in stable|beta) ;; *) echo "channel-pointer: channel must be stable or beta" >&2; exit 2 ;; esac
if [ "$REFRESH" -eq 0 ] && [ "$GUARD" -eq 0 ]; then
  python3 - "$VERSION" <<'PY'
import re, sys
if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}", sys.argv[1]):
    print(f"channel-pointer: unsafe version {sys.argv[1]!r}", file=sys.stderr)
    raise SystemExit(2)
PY
fi
if [ "$GUARD" -eq 1 ] && [ -n "$ROLLOUT" ]; then
  echo "channel-pointer: guard decides rollout itself; drop --rollout" >&2; exit 2
fi
for revoked in "${REVOKES[@]}"; do
  python3 - "$revoked" <<'PY'
import re, sys
if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}", sys.argv[1]):
    print(f"channel-pointer: unsafe --revoke version {sys.argv[1]!r}", file=sys.stderr)
    raise SystemExit(2)
PY
done
[ -f "$SIGN_KEY" ] || { echo "channel-pointer: missing release signing key: $SIGN_KEY" >&2; exit 1; }
if [ "$REFRESH" -eq 0 ] && [ "$GUARD" -eq 0 ]; then
  command -v gh >/dev/null || { echo "channel-pointer: gh is required" >&2; exit 1; }
fi

ORIGIN="${NITRO_UPDATES_REPO_URL:-$(git -C "$ROOT" remote get-url origin 2>/dev/null || true)}"
[ -n "$ORIGIN" ] || ORIGIN="https://github.com/kashcmdd/hasteclip.git"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/nitroclip-pointer.XXXXXX")"
UPDATES="$TMP/updates"
WORKTREE=0
cleanup() {
  if [ "$WORKTREE" -eq 1 ]; then
    git -C "$ROOT" worktree remove --force "$UPDATES" >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT

if git -C "$ROOT" ls-remote --exit-code --heads "$ORIGIN" "$POINTER_BRANCH" >/dev/null 2>&1; then
  # A worktree shares the main repo's git config/credentials (including the
  # auth header GitHub Actions sets), so pushes work in CI too.
  git -C "$ROOT" fetch --quiet --depth 1 "$ORIGIN" "$POINTER_BRANCH"
  git -C "$ROOT" worktree add --quiet --detach "$UPDATES" FETCH_HEAD
  WORKTREE=1
else
  mkdir -p "$UPDATES"
  git -C "$UPDATES" init --quiet
  git -C "$UPDATES" checkout --quiet --orphan "$POINTER_BRANCH"
  git -C "$UPDATES" remote add origin "$ORIGIN"
fi

if [ "$GUARD" -eq 1 ]; then
  if [ -n "$HEALTH_FILE" ]; then
    cp "$HEALTH_FILE" "$TMP/health.json"
  else
    curl -fsS -m 20 "$HEALTH_URL" -o "$TMP/health.json" || { echo "channel-pointer: couldn't fetch update health from $HEALTH_URL" >&2; exit 1; }
  fi
  python3 "$ROOT/scripts/rollout_guard.py" \
    --updates "$UPDATES" --channel "$CHANNEL" --health "$TMP/health.json" \
    --out "$TMP/guard_out" --max-failure-rate "$MAX_FAILURE_RATE" \
    --min-reports "$MIN_REPORTS" --min-failures "$MIN_FAILURES" --soak-hours "$SOAK_HOURS" \
    --expires-days "$EXPIRES_DAYS" > "$TMP/guard.tsv"
  if [ ! -s "$TMP/guard.tsv" ]; then
    echo "channel-pointer: guard left $CHANNEL pointers unchanged"
    exit 0
  fi
  WROTE=()
  while IFS=$'\t' read -r file target platform version old_rollout new_rollout reason; do
    [ -n "$file" ] || continue
    echo "== guard: $file v$version rollout $old_rollout% -> $new_rollout% ($reason) =="
    if [ "$DRY_RUN" -eq 1 ]; then
      continue
    fi
    openssl_args=(-sign -inkey "$SIGN_KEY" -rawin -in "$TMP/guard_out/$file" -out "$TMP/guard_out/$file.sig")
    if [ -n "${NITRO_SIGNING_KEY_PASSPHRASE:-}" ]; then
      openssl_args+=(-passin env:NITRO_SIGNING_KEY_PASSPHRASE)
    fi
    openssl pkeyutl "${openssl_args[@]}"
    python3 "$ROOT/scripts/verify_release.py" \
      --manifest "$TMP/guard_out/$file" --signature "$TMP/guard_out/$file.sig" \
      --pointer-channel "$target" --expect-channel "$target" --expect-version "$version"
    install -m 644 "$TMP/guard_out/$file" "$UPDATES/$file"
    install -m 644 "$TMP/guard_out/$file.sig" "$UPDATES/$file.sig"
    WROTE+=("$target:$platform:${file%.json}:$version")
  done < "$TMP/guard.tsv"
  if [ "$DRY_RUN" -eq 1 ]; then
    echo "channel-pointer: dry run; nothing signed or pushed"
    exit 0
  fi
  git -C "$UPDATES" add -A
  if git -C "$UPDATES" diff --cached --quiet; then
    echo "channel-pointer: guard pointers unchanged"
    exit 0
  fi
  git -C "$UPDATES" -c user.name="NitroClip release" -c user.email="release@nitrocmd.app" \
    commit --quiet -m "updates: rollout guard $CHANNEL"
  git -C "$UPDATES" push --quiet "$ORIGIN" "HEAD:$POINTER_BRANCH"
  echo "== pushed pointer branch $POINTER_BRANCH =="
  if [ "$DEPLOY" -eq 1 ]; then
    for item in "${WROTE[@]}"; do
      IFS=: read -r target platform _file ver <<< "$item"
      "$ROOT/scripts/verify-release.sh" --pointer "$target" --platform "$platform" --version "$ver"
    done
  fi
  exit 0
fi

if [ "$REFRESH" -eq 0 ]; then
  # Verify the release itself first: signed manifest, asset hashes/feed and
  # GitHub flags. A promoted beta release still says beta on GitHub.
  "$ROOT/scripts/verify-release.sh" "$VERSION" --remote
  gh release download "v$VERSION" --repo "$REPO" \
    --pattern NitroClip-release.json --pattern NitroClip-release.json.sig \
    -D "$TMP"
  python3 "$ROOT/scripts/verify_release.py" \
    --manifest "$TMP/NitroClip-release.json" \
    --signature "$TMP/NitroClip-release.json.sig" \
    --expect-version "$VERSION"
fi

# Build the list of pointer files to create/update. Each line is
# target_channel platform existing_filename source_manifest_or_- .
python3 - "$TMP" "$UPDATES" "$CHANNEL" "$VERSION" "$REFRESH" "$EXPIRES_DAYS" "${REVOKES[@]}" <<'PY' > "$TMP/plan.tsv"
import datetime, json, sys
from pathlib import Path
tmp, updates, channel, version, refresh, expires_days, *revokes = sys.argv[1:]
tmp, updates = Path(tmp), Path(updates)
refresh = refresh == "1"
days = int(expires_days)
assets = []
source_channel = channel
source_assets = {}
if not refresh:
    source = json.loads((tmp / "NitroClip-release.json").read_text())
    source_channel = source.get("channel", channel)
    source_assets = source.get("assets", {})
    platforms = []
    if "NitroClip-win-Setup.exe" in source_assets:
        platforms.append(("windows", ""))
    if "NitroClip-linux-x64.tar.gz" in source_assets:
        platforms.append(("linux", "-linux"))
    if "NitroClip-mac-arm64.zip" in source_assets:
        platforms.append(("macos", "-macos"))
    if not platforms:
        raise SystemExit("channel-pointer: release has no recognised platform asset")
    targets = ["beta"] if channel == "beta" else ["stable", "beta"]
    for target in targets:
        for platform, suffix in platforms:
            existing = updates / f"{target}{suffix}.json"
            if target == "beta" and channel == "stable" and existing.is_file():
                try:
                    old = json.loads(existing.read_text())
                    old_v = str(old.get("version") or "")
                    def ver(v):
                        return [int(p) if p.isdigit() else 0 for p in v.replace("-", ".").split(".")]
                    if old_v and ver(version) < ver(old_v):
                        continue
                except Exception:
                    pass
            print(f"{target}\t{platform}\t{existing.name}\t{tmp / 'NitroClip-release.json'}")
else:
    prefix = channel
    for existing in sorted(updates.glob(f"{prefix}*.json")):
        name = existing.name
        if name.endswith(".sig"):
            continue
        if name.startswith("stable") and not name.startswith("stable"):
            continue
        if prefix == "stable" and not (name == "stable.json" or name.startswith("stable-")):
            continue
        if prefix == "beta" and not (name == "beta.json" or name.startswith("beta-")):
            continue
        if not (name == f"{prefix}.json" or name == f"{prefix}-linux.json" or name == f"{prefix}-macos.json"):
            continue
        platform = "windows" if name == f"{prefix}.json" else ("linux" if name == f"{prefix}-linux.json" else "macos")
        print(f"{prefix}\t{platform}\t{name}\t-")
PY

if [ ! -s "$TMP/plan.tsv" ]; then
  echo "channel-pointer: nothing to publish for $CHANNEL $VERSION" >&2
  exit 1
fi

WROTE=()
while IFS=$'\t' read -r target platform existing source_manifest; do
  [ -n "$target" ] || continue
  old_json="$UPDATES/$existing"
  python3 - "$old_json" "$TMP/pointer.json" "$source_manifest" "$VERSION" "$target" "$EXPIRES_DAYS" "$ROLLOUT" "${REVOKES[@]}" <<'PY'
import datetime, json, sys
from pathlib import Path
old_path, out_path, source_path, version, target, expires_days, rollout_arg, *revokes = sys.argv[1:]
old_path = Path(old_path)
old = {}
if old_path.is_file():
    try:
        data = json.loads(old_path.read_text())
        if isinstance(data, dict):
            old = data
    except Exception:
        old = {}
if source_path != "-":
    source = json.loads(Path(source_path).read_text())
    version = source["version"]
    assets = dict(source["assets"])
    sizes = dict(source.get("sizes") or {})
    notes = str(source.get("notes") or "")
else:
    version = str(old.get("version") or version)
    assets = dict(old.get("assets") or {})
    sizes = dict(old.get("sizes") or {})
    notes = str(old.get("notes") or "")
    if not version or not assets:
        raise SystemExit(f"channel-pointer: can't refresh {old_path.name}: missing existing pointer")
seq = int(old.get("seq") or 0) + 1
revoked = sorted(set(str(v) for v in (old.get("revoked") or []) if isinstance(v, str)) | set(revokes))
if rollout_arg:
    rollout = int(rollout_arg)
elif revokes:
    # Revoking a version starts/halves the replacement's rollout cautiously.
    if source_path == "-" and old.get("rollout") is not None:
        rollout = max(1, int(old.get("rollout") or 100) // 2)
    else:
        rollout = 10
elif source_path == "-" and old.get("rollout") is not None:
    # Refreshing keeps the pointer's existing rollout percentage.
    rollout = int(old.get("rollout") or 100)
else:
    rollout = 100
now = datetime.datetime.now(datetime.timezone.utc)
created_at = now.strftime("%Y-%m-%dT%H:%M:%SZ")
expires_at = (now + datetime.timedelta(days=int(expires_days))).strftime("%Y-%m-%dT%H:%M:%SZ")
pointer = {
    "version": version,
    "created_at": created_at,
    "expires_at": expires_at,
    "seq": seq,
    "channel": target,
    "revoked": revoked,
    "rollout": rollout,
    "assets": dict(sorted(assets.items())),
}
if sizes:
    pointer["sizes"] = dict(sorted(sizes.items()))
if notes:
    pointer["notes"] = notes
Path(out_path).write_text(json.dumps(pointer, sort_keys=True, separators=(",", ":")), encoding="utf-8")
PY
  OPENSSL_ARGS=(-sign -inkey "$SIGN_KEY" -rawin -in "$TMP/pointer.json" -out "$TMP/pointer.json.sig")
  if [ -n "${NITRO_SIGNING_KEY_PASSPHRASE:-}" ]; then
    OPENSSL_ARGS+=(-passin env:NITRO_SIGNING_KEY_PASSPHRASE)
  fi
  openssl pkeyutl "${OPENSSL_ARGS[@]}"
  version_for_check="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$TMP/pointer.json")"
  python3 "$ROOT/scripts/verify_release.py" \
    --manifest "$TMP/pointer.json" --signature "$TMP/pointer.json.sig" \
    --pointer-channel "$target" --expect-channel "$target" --expect-version "$version_for_check"
  file_base="${existing%.json}"
  install -m 644 "$TMP/pointer.json" "$UPDATES/$file_base.json"
  install -m 644 "$TMP/pointer.json.sig" "$UPDATES/$file_base.json.sig"
  WROTE+=("$target:$platform:$file_base:$version_for_check")
  echo "== signed $file_base pointer -> v$version_for_check (seq $(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["seq"])' "$TMP/pointer.json")) =="
done < "$TMP/plan.tsv"

git -C "$UPDATES" add -A
if git -C "$UPDATES" diff --cached --quiet; then
  echo "channel-pointer: pointers unchanged"
else
  if [ "$REFRESH" -eq 1 ]; then
    commit_message="updates: refresh $CHANNEL pointers"
  else
    commit_message="updates: $CHANNEL pointers for v$VERSION"
  fi
  git -C "$UPDATES" -c user.name="NitroClip release" -c user.email="release@nitrocmd.app" \
    commit --quiet -m "$commit_message"
  git -C "$UPDATES" push --quiet "$ORIGIN" "HEAD:$POINTER_BRANCH"
  echo "== pushed pointer branch $POINTER_BRANCH =="
fi

if [ "$DEPLOY" -eq 1 ]; then
  for item in "${WROTE[@]}"; do
    IFS=: read -r target platform _file ver <<< "$item"
    "$ROOT/scripts/verify-release.sh" --pointer "$target" --platform "$platform" --version "$ver"
  done
else
  echo "channel-pointer: pointers pushed to $POINTER_BRANCH; verify with scripts/verify-release.sh --pointer <channel>"
fi
