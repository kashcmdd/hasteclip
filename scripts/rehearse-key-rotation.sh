#!/usr/bin/env bash
# Offline key-custody and rotation rehearsal. Generates throwaway Ed25519 keys
# in a temporary directory, signs a sample manifest, and checks that:
#   - signing with key A verifies with A and is refused with B;
#   - during the overlap, either current/next key is accepted;
#   - after rotation to B/C, the retired key A is refused;
#   - the real local release key (if present) has safe permissions and its
#     public key matches the built-in current key.
# Never prints private key material. Takes a few seconds and needs only openssl.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UPDATE_SIGN="$ROOT/crates/app/src/update_sign.rs"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/nitroclip-key-rehearsal.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

command -v openssl >/dev/null || { echo "rehearsal: openssl is required" >&2; exit 1; }

gen() {
  openssl genpkey -algorithm ED25519 -out "$TMP/$1.pem" >/dev/null 2>&1
  openssl pkey -in "$TMP/$1.pem" -pubout -outform DER -out "$TMP/$1.der" >/dev/null 2>&1
}
sign() { # key file payload
  openssl pkeyutl -sign -inkey "$TMP/$1.pem" -rawin -in "$2" -out "$2.$1.sig" >/dev/null 2>&1
}
verify() { # pubder payload sig
  openssl pkeyutl -verify -pubin -inkey "$1" -rawin -in "$2" -sigfile "$3" >/dev/null 2>&1
}
gen a
gen b
gen c

cat > "$TMP/manifest.json" <<'JSON'
{"version":"0.11.0-nitro.999","created_at":"2026-12-29T00:00:00Z","channel":"stable","assets":{"NitroClip-win-Setup.exe":"00"}}
JSON
sign a "$TMP/manifest.json"
verify "$TMP/a.der" "$TMP/manifest.json" "$TMP/manifest.json.a.sig" || { echo "rehearsal: key A failed to verify its own signature" >&2; exit 1; }
if verify "$TMP/b.der" "$TMP/manifest.json" "$TMP/manifest.json.a.sig"; then
  echo "rehearsal: key B accepted key A's signature before the overlap" >&2; exit 1
fi
sign b "$TMP/manifest.json"
if verify "$TMP/a.der" "$TMP/manifest.json" "$TMP/manifest.json.b.sig"; then
  echo "rehearsal: key A accepted a signature made by key B" >&2; exit 1
fi
verify "$TMP/b.der" "$TMP/manifest.json" "$TMP/manifest.json.b.sig" || { echo "rehearsal: key B failed to verify its own signature" >&2; exit 1; }

# Overlap: current A and next B. Either signature is accepted (checked above
# for B and for A's own signature); an unknown key C is still refused.
sign c "$TMP/manifest.json"
if verify "$TMP/a.der" "$TMP/manifest.json" "$TMP/manifest.json.c.sig" || verify "$TMP/b.der" "$TMP/manifest.json" "$TMP/manifest.json.c.sig"; then
  echo "rehearsal: overlap pair A/B accepted an unknown key" >&2; exit 1
fi
# Rotated: B/C accept C and refuse the retired key A.
verify "$TMP/c.der" "$TMP/manifest.json" "$TMP/manifest.json.c.sig" || { echo "rehearsal: new key C wasn't accepted" >&2; exit 1; }
if verify "$TMP/b.der" "$TMP/manifest.json" "$TMP/manifest.json.a.sig" || verify "$TMP/c.der" "$TMP/manifest.json" "$TMP/manifest.json.a.sig"; then
  echo "rehearsal: retired key A was still accepted after rotation" >&2; exit 1
fi
echo "rehearsal: throwaway A/B/C rotation passed"

# Real key checks (never print key material).
REAL_KEY="${NITRO_SIGNING_KEY:-$HOME/.config/nitroclip/release-signing.pem}"
if [ -f "$REAL_KEY" ]; then
  perms="$(stat -c '%a' "$REAL_KEY" 2>/dev/null || stat -f '%Lp' "$REAL_KEY" 2>/dev/null || true)"
  if [ -n "$perms" ] && [ "$perms" != "600" ] && [ "$perms" != "400" ]; then
    echo "rehearsal: warning: $REAL_KEY has permissions $perms (expected 600)" >&2
  fi
  if openssl pkey -in "$REAL_KEY" -pubout -outform DER -out "$TMP/real.der" >/dev/null 2>&1; then
    real_hex="$(tail -c 32 "$TMP/real.der" | od -An -tx1 | tr -d ' \n')"
    built_in="$(sed -nE 's/^pub const PUBLIC_KEY_HEX: &str = "([0-9a-f]{64})";/\1/p' "$UPDATE_SIGN")"
    if [ -n "$built_in" ] && [ "$real_hex" = "$built_in" ]; then
      echo "rehearsal: local key fingerprint matches the built-in current public key"
    else
      echo "rehearsal: warning: local key does not match the built-in current public key (or encrypted without NITRO_SIGNING_KEY_PASSPHRASE)" >&2
    fi
  else
    echo "rehearsal: local key is encrypted/passphrase-protected (skipped fingerprint check)"
  fi
else
  echo "rehearsal: no local release key at $REAL_KEY (expected on the release machine)"
fi
echo "rehearsal: key custody and rotation checks complete"
