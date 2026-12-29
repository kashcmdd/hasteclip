#!/usr/bin/env bash
# Offline release-key backup / restore drill.
#
# Usage: scripts/offline-backup-drill.sh /path/to/restored-release-key.pem
#
# Copies nothing and prints no key material. It checks that the restored key
# file is readable, has safe permissions, can sign and verify a test payload,
# and that its public key matches one of the built-in trusted release keys.
# Use it after restoring the offline backup to a temporary machine/directory
# (see docs/release-keys.md) and then delete the temporary copy.
set -euo pipefail

KEY="${1:?usage: scripts/offline-backup-drill.sh <restored-key.pem>}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UPDATE_SIGN="$ROOT/crates/app/src/update_sign.rs"
[ -f "$KEY" ] || { echo "drill: key file not found: $KEY" >&2; exit 1; }
command -v openssl >/dev/null || { echo "drill: openssl is required" >&2; exit 1; }
TMP="$(mktemp -d "${TMPDIR:-/tmp}/nitroclip-backup-drill.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

perms="$(stat -c '%a' "$KEY" 2>/dev/null || stat -f '%Lp' "$KEY" 2>/dev/null || true)"
if [ -n "$perms" ] && [ "$perms" != "600" ] && [ "$perms" != "400" ]; then
  echo "drill: warning: restored key has permissions $perms (use chmod 600)" >&2
fi

if ! openssl pkey -in "$KEY" -pubout -outform DER -out "$TMP/pub.der" >/dev/null 2>&1; then
  echo "drill: couldn't read the key (it may need its passphrase via an OpenSSL provider/config)" >&2
  exit 1
fi
key_hex="$(tail -c 32 "$TMP/pub.der" | od -An -tx1 | tr -d ' \n')"
current="$(sed -nE 's/^pub const PUBLIC_KEY_HEX: &str = "([0-9a-f]{64})";/\1/p' "$UPDATE_SIGN")"
next="$(sed -nE 's/^pub const NEXT_PUBLIC_KEY_HEX: &str = "([0-9a-f]{64})";/\1/p' "$UPDATE_SIGN")"
match=""
[ "$key_hex" = "$current" ] && match="current"
[ "$key_hex" = "$next" ] && match="next"
if [ -z "$match" ]; then
  echo "drill: FAILED: restored key does not match the built-in current or next release public key" >&2
  exit 1
fi

printf 'nitroclip offline backup drill\n' > "$TMP/payload"
openssl pkeyutl -sign -inkey "$KEY" -rawin -in "$TMP/payload" -out "$TMP/payload.sig" >/dev/null 2>&1 || {
  echo "drill: FAILED: restored key couldn't sign the test payload" >&2; exit 1;
}
openssl pkeyutl -verify -pubin -inkey "$TMP/pub.der" -rawin -in "$TMP/payload" -sigfile "$TMP/payload.sig" >/dev/null 2>&1 || {
  echo "drill: FAILED: signature from restored key didn't verify" >&2; exit 1;
}
echo "drill: restored key signs/verifies and matches the built-in $match release key"
echo "drill: next steps:"
echo "  1. Compare its SHA-256 fingerprint with the custody log (never store it in chat)."
echo "  2. Confirm the offline copy and the off-site encrypted backup both open and match."
echo "  3. Delete the restored temporary copy and securely empty any temporary media."
echo "  4. Record the drill date and operator in the custody log."
