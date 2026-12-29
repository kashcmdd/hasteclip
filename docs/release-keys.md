# Release key custody and rotation

NitroClip release manifests and channel pointers are authenticated with the
fork's Ed25519 release key. The app trusts two public keys built into
`crates/app/src/update_sign.rs`: the current key and a next key that is accepted
ahead of a rotation. This lets the update channel move to a new key without
leaving old installations stranded.

## Offline custody

- The private key is **offline** and never committed. Keep the canonical copy
  on an encrypted, offline medium (a password-protected archive or hardware
  token), plus one encrypted backup in a separate physical place.
- On the release machine it lives at `~/.config/nitroclip/release-signing.pem`
  with mode `0600`. Use a passphrase (`NITRO_SIGNING_KEY_PASSPHRASE`) so the
  file alone isn't enough to publish an update.
- The GitHub Actions `release` environment secret `NITRO_SIGNING_KEY` holds the
  PEM. It is written to a `umask 077` temporary file for the signing step and
  removed on exit. The environment should keep its required-reviewer rule.
- Never put the key in a repo, a chat, a shell history line, a log file, or an
  issue. `scripts/channel-pointer.sh` and `scripts/release-local.sh` only log
  the key path, never the key material.
- The matching public keys' hex fingerprints are the two `*_PUBLIC_KEY_HEX`
  constants in `crates/app/src/update_sign.rs` (and read by
  `scripts/verify_release.py`).

## Routine checks

Before a release, run:

```bash
scripts/rehearse-key-rotation.sh
```

It generates throwaway keys in a temporary directory and rehearses: signing
with key A, refusing key B while only A is trusted, accepting both during the
overlap, and refusing the retired key after the rotation. When the real
`~/.config/nitroclip/release-signing.pem` is present it also checks its file
permissions and (if unencrypted) that its public key matches the built-in
current key. It never prints private key material.

## Rotation procedure

1. **Prepare.** On the offline machine, generate a new Ed25519 key pair and
   record the new public key's raw 32-byte hex fingerprint. Do not touch the
   current key yet.
2. **Ship the next key.** Put the new public key in `NEXT_PUBLIC_KEY_HEX` (or
   into the next slot of `TRUSTED_KEYS`), build, and release a version signed
   by the **current** key. Users only trust the next key after that update is
   installed; wait until supported installs have taken it.
3. **Switch signing.** Replace the private key used by the release pipeline
   with the new key and move its public key into `PUBLIC_KEY_HEX`. Generate a
   second, fresh key for the next `NEXT_PUBLIC_KEY_HEX` slot. Sign a release
   (and the channel pointers) with the new current key. Both old and new
   clients accept it during this overlap.
4. **Retire the old key.** After at least one full release has been installed
   from the new key, remove the old public key from `TRUSTED_KEYS`, rotate the
   GitHub `release` environment secret, and destroy the old private key's
   copies that are no longer needed for archived-release verification.
5. **Publish pointers.** Always refresh channel pointers with
   `scripts/channel-pointer.sh refresh <channel> --expires-days 21` before the
   21-day expiry; an expired pointer is refused by updater v2 with “can't
   confirm updates are current”. `scripts/verify-release.sh --pointer <channel>`
   checks live pointers against the same built-in keys.

Keep a written record of key fingerprints, generation dates, custody locations
and who performed each rotation. Do not email or paste a private key to move
between machines; copy it through the offline medium.

## Compromise

If a private key may have leaked, treat every release and pointer signed by it
as suspect:

1. Rotate immediately to an already-distributed next key if possible; otherwise
   ship a release signed by the next key to all channels and tell users to
   update.
2. Revoke the affected versions with
   `scripts/channel-pointer.sh <channel> <safe-version> --revoke <bad-version>`
   and publish refreshed pointers.
3. Remove the compromised public key from `TRUSTED_KEYS` in the next build so
   older clients refuse future updates signed by it.
4. Audit GitHub release assets, the `updates` branch, and the protected
   environment secret.

## Windows code signing

Release builds are unsigned unless a code-signing certificate is supplied.
Velopack's `--signParams` receives `scripts/release.ps1`'s `-SignParams` from
the repository/environment secret `VPK_SIGN_PARAMS`.

- Use an EV or standard Authenticode code-signing certificate (`.pfx`), with
  its password handled through a secret, never checked in.
- Example `VPK_SIGN_PARAMS` (single line, adjusted to where the workflow writes
  the certificate):
  `signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f "%RUNNER_TEMP%\\nitroclip-codesign.pfx" /p "%NITROCLIP_CERT_PASSWORD%"`
- If the certificate is stored base64 in a secret, decode it to a temporary
  `.pfx` in the build job with restricted permissions and remove it in an
  always-run step.
- When `VPK_SIGN_PARAMS` is set, the release workflow checks the installer with
  `scripts/verify-windows-signing.ps1`; the script fails when
  `Get-AuthenticodeSignature` isn't `Valid`. Locally, pass `-SignParams` to
  `scripts/release.ps1` and run `pwsh scripts/verify-windows-signing.ps1
  Releases/NitroClip-win-Setup.exe`.
- Without a certificate the workflow logs an explicit warning and publishes
  unsigned builds; SmartScreen may warn users. macOS has its own optional
  `MAC_SIGNING_P12` / `MAC_SIGNING_PASSWORD` secrets and uses the HasteClip
  certificate identity required by `crates/app/src/update_mac.rs`; without it
  `release-mac.sh` builds ad hoc and the app's updater will refuse that app.
