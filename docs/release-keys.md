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

## Scheduled pointer refresh reminder

Signed channel pointers expire 21 days after signing. The
`.github/workflows/pointer-reminder.yml` workflow runs weekly (and on demand)
and calls `scripts/check_pointer_expiry.py --warn-days 7`. When any live
pointer is within the warning window or expired, it opens (or updates) a
GitHub issue titled **NitroClip update pointers due for refresh**; once the
pointers are refreshed and outside the window, it closes that issue.

Refresh locally or from a machine with the signing key:

```bash
scripts/channel-pointer.sh refresh stable --deploy
scripts/channel-pointer.sh refresh beta --deploy
python3 scripts/check_pointer_expiry.py --warn-days 7
```

`refresh` re-signs every existing pointer for the channel with a higher `seq`,
a fresh 21-day `expires_at`, and the existing rollout percentage. The app
reports “can't confirm updates are current” when a pointer is expired, and
falls back to the signed GitHub release list only for missing/unreachable
pointers, never for expired ones.

## Automatic rollout guard

`.github/workflows/rollout-guard.yml` runs every six hours in the protected
`release` environment and calls:

```bash
scripts/channel-pointer.sh guard stable --deploy
scripts/channel-pointer.sh guard beta --deploy
```

You can run it locally too (use `--dry-run` first, or `--health-file` to
inspect a saved summary):

```bash
scripts/channel-pointer.sh guard beta --dry-run
scripts/channel-pointer.sh guard beta --max-failure-rate 5 --min-reports 10 --soak-hours 24
```

The guard reads the aggregated opt-in update health summary from
`https://clips.nitrocmd.app/api/v1/update-health/summary` (override with
`NITRO_HEALTH_URL` or `--health-url`):

- If a version has at least `--min-reports` (default 10) first launches, at
  least `--min-failures` (default 3) failed launches, and its
  `launch_failed / launch_started` rate is above `--max-failure-rate` (default
  5%), its rollout is halved (minimum 1%) and a new signed pointer is pushed
  with `seq + 1`, resetting the soak clock. At 1% the guard warns that revoking
  and rolling back is due.
- If the pointer has soaked for `--soak-hours` (default 24) without exceeding
  the failure threshold, rollout steps up along `1, 5, 10, 25, 50, 100` and
  the soak clock resets.
- `channel-pointer.sh <channel> <version> --revoke BAD` (or `refresh --revoke`)
  starts the replacement/re-signed pointer at a cautious rollout (10%, or half
  the existing pointer's rollout) unless `--rollout` is given explicitly.

The app's opt-in setting **Settings → About → Share update health** (off by
default) sends only `event`, `version`, `channel` and `platform` — no install
id, IP storage, account or clip data — when a new version first starts, passes
its 20-second health window, or crashes on first launch. The endpoint rate
limits per IP and counts at most one report per client bucket/version/event
per UTC day in memory, so one reporter can't inflate the counts; the guard also
requires the minimum report and failure thresholds before acting. Aggregates are also
shown publicly on `https://nitrocmd.app/releases/`.

## Offline custody backup drill (quarterly)

Do this every quarter and before rotating a key:

1. Keep the canonical private key offline (encrypted archive or hardware token)
   and one encrypted backup in a different physical place. Never email, paste
   or commit the key.
2. Restore one copy to a temporary machine/directory that has no network
   access to release channels, set `chmod 600`, and run:
   ```bash
   scripts/offline-backup-drill.sh /path/to/restored-release-key.pem
   ```
   The script prints no key material; it signs/verifies a test payload and
   checks the public fingerprint matches the built-in current or next key.
3. Confirm the restored key's fingerprint against the written custody log
   (fingerprints only, never private material). Confirm the other backup opens
   too.
4. Re-run `scripts/rehearse-key-rotation.sh` and verify a recent release with
   `scripts/verify-release.sh <version> --remote --channel <channel>`.
5. Destroy the temporary restored copy and securely clear temporary media.
   Record the drill date, operator, key fingerprints and any findings in the
   custody log.
6. Check the pointer expiry reminder issue and `scripts/check_pointer_expiry.py`
   before leaving the drill.

## Windows and macOS signing secrets

- **Windows Authenticode:** `WINDOWS_CERT_PFX_BASE64` (base64 PFX) and
  `WINDOWS_CERT_PASSWORD` are decoded into a runner-temporary PFX, used as
  `VPK_SIGN_PARAMS` with `signtool` and a DigiCert timestamp, removed in an
  always-run step, and checked by `scripts/verify-windows-signing.ps1` on the
  installer and portable executables. If those secrets are empty, the
  existing `VPK_SIGN_PARAMS` secret is used; if that is empty too, the release
  warns and publishes unsigned binaries.
- **macOS Developer ID + notarization:** `MAC_SIGNING_P12` (base64 P12) and
  `MAC_SIGNING_PASSWORD` import the Developer ID Application certificate;
  `MAC_SIGNING_IDENTITY` selects it when multiple identities exist.
  `NITRO_APPLE_TEAM_ID` bakes the team id into the updater's accepted
  designated requirement (the original HasteClip certificate remains accepted
  for older installs), and `APPLE_ID` + `APPLE_TEAM_ID` +
  `APPLE_APP_SPECIFIC_PASSWORD` (or `APPLE_API_KEY`, `APPLE_API_KEY_ID`,
  `APPLE_API_ISSUER`) submit the app zip and DMG to `notarytool`, then staple
  them. Without an identity the script falls back to the HasteClip keychain
  certificate or an ad hoc build and warns.
