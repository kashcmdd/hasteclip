# NitroClip changelog

One section per released version, newest first. Sections use **Added**,
**Improved** and **Fixed** bullets. `scripts/changelog_section.py` extracts a
version's section for the signed release manifest and release notes, and the
app embeds this file for the post-update What's new window.

## 0.11.0-nitro.76 — 2026-12-29

### Added
- A **What's new** window appears after an update with the running version's
  notes, skips straight to first installs, and collapses skipped versions'
  entries. Settings → About adds a **Show what's new after updates** toggle,
  a **What's new** button and a **Release history** list.
- Opt-in **Share update health** reports tiny anonymous launch counters
  (version, channel, platform and event only) to clips.nitrocmd.app; the
  **rollout guard** (`channel-pointer.sh guard`) halves rollout on a high
  launch-failure rate or promotes it after a soak period.
- Public release dashboard at https://nitrocmd.app/releases/ shows signed
  pointer state, opt-in update health and updates-branch pointer history.
- Linux releases now include an AppImage and Flatpak bundle alongside the
  tarball. Windows Authenticode signing is verified when credentials are
  supplied, and macOS builds support Developer ID signing, notarization and
  stapling.
- Scheduled pointer-expiry reminder workflow, offline release-key backup drill
  script and six-hourly rollout-guard workflow.

### Improved
- Update state is written under a process-wide lock with atomic unique temp
  files, a `.bak` copy and a separate anti-replay sequence floor file.
- A clean exit during the startup health window counts as healthy instead of
  blocking the version; blocked versions expire after 7 days and Settings → About
  has **Try this version again**.
- Version ordering uses SemVer semantics, so `0.11.0` sorts after
  `0.11.0-nitro.80`, labels like `beta.2`/`rc.1` order correctly, and numeric
  prerelease parts compare numerically.
- GitHub-release fallback respects the cached pointer's revoked list, rollout,
  version floor and signed sequence floor.
- The update health endpoint rate-limits and de-duplicates repeated reports per
  client/version/event/day; the rollout guard requires both a minimum sample
  and minimum failure count before pausing a rollout.

### Fixed
- Fixed update state snapshots overwriting concurrent skip/health changes and
  corrupted state files discarding the anti-replay floor.
- Fixed the startup health timer blacklisting versions that quit cleanly inside
  the first 20 seconds.
- Fixed prerelease version comparisons treating labels and numeric parts as
  equal zeroes.

## 0.11.0-nitro.75 — 2026-12-29

### Added
- Signed update pointers can carry a rollout percentage with cautious starter
  rollouts after revocations and a guard that promotes after soaking.
- Linux AppImage and Flatpak packaging in the verified release pipeline, plus
  Windows Authenticode verification and macOS Developer ID/notarization hooks.

### Improved
- Opt-in update health reporting and the release dashboard at
  `nitrocmd.app/releases/`.
- Weekly pointer expiry reminders and an offline backup drill script.

### Fixed
- Release pointer verification polls long enough for raw branch propagation.

## 0.11.0-nitro.74 — 2026-12-29

### Added
- Per-game recording profiles for FPS, resolution, bitrate and audio mix in
  Settings → Video → Profiles.
- Better game detection for emulators, Unity/Godot/GameMaker/RPG Maker/Love2D
  games, itch.io apps and `Games` folders.
- Rich Discord embeds from the Share dialog via a saved Discord webhook.
- Signed asset sizes, resumable HTTP Range downloads, signed release notes,
  **Skip this version** and signed rollout percentages.
- Crash-health startup window that marks a bad update and restores the previous
  signed release.

### Improved
- Release manifests include asset sizes and notes; the release workflow builds
  Linux and macOS alongside Windows and publishes signed platform pointers.

### Fixed
- Revoked updates roll back on Linux/macOS and Windows; missing platform assets
  are treated as no update rather than errors.
