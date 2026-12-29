//! Updating the Linux app: the release tarball, unpacked in place.
//!
//! The app runs from the folder its tarball was unpacked into (the binary,
//! ffmpeg, lib/, the desktop entry). An update is the release named by the
//! signed channel pointer on `nitrocmd.app`: its tarball is downloaded from
//! that GitHub release, checked against the signed manifest's SHA-256, and
//! unpacked beside the folder. When the app quits, the folder's contents are
//! swapped for the new ones (the running binary can be replaced: Linux keeps
//! the old file for as long as it runs), and the new version is started if
//! asked to. Nothing else is needed: no installer, no admin rights — as long
//! as the folder is the user's to write to.
//!
//! A development build (run from `target/`) has nothing to update.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const TARBALL: &str = "NitroClip-linux-x64.tar.gz";

/// The installed app: the folder the binary is in, if it's one we can update
/// (unpacked from a release, ours to write to).
pub fn install_dir() -> Option<PathBuf> {
    // AppImages mount read-only and Flatpak apps are updated by Flatpak, not
    // by unpacking a tarball over themselves.
    if std::env::var_os("APPIMAGE").is_some() || std::path::Path::new("/.flatpak-info").exists() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    // A build, not a release: `target/debug`, `target/release`.
    if dir.components().any(|c| c.as_os_str() == "target") {
        return None;
    }
    // A release folder has the desktop entry beside the binary.
    if !dir.join("io.github.nitroclip.NitroClip.desktop").is_file() {
        return None;
    }
    Some(dir)
}

/// Whether the install folder (and the folder it's in, where the new
/// version is unpacked) can be written: not when it's somewhere like /opt.
pub fn writable(dir: &Path) -> bool {
    let probe = |d: &Path| {
        let f = d.join(format!(".nitroclip-write-test-{}", std::process::id()));
        let ok = std::fs::write(&f, b"").is_ok();
        let _ = std::fs::remove_file(&f);
        ok
    };
    probe(dir) && dir.parent().is_some_and(probe)
}

/// A release with a Linux tarball.
pub struct Release {
    pub version: String,
    pub notes: String,
    tarball: String,
    sha256: String,
    size: Option<u64>,
}

/// The newest release for `channel` that has a Linux tarball, if an update is
/// due. The signed platform pointer names the release and its asset hashes;
/// the tarball comes from that release on GitHub. A missing tarball for this
/// platform is "nothing for us", not an error. When the last update crashed
/// on launch, the signed previous release is offered as a rollback.
pub fn check(current: &str, channel: crate::settings::UpdateChannel) -> Result<Option<Release>> {
    if let Some(manifest) = crate::update_sign::recovery_manifest(current).map_err(|e| anyhow::anyhow!(e))?
        && manifest.version != current
    {
        log::info!("update: recovering from a bad update by restoring {}", manifest.version);
        return release_from_forced(&manifest, current);
    }
    let platform = crate::update_sign::current_platform();
    let manifest = match crate::update_sign::channel_manifest_opt(channel, platform, TARBALL).map_err(|e| anyhow::anyhow!(e))? {
        Some(manifest) => manifest,
        None => return Ok(None),
    };
    let pointer = crate::update_sign::pointer_name(channel, platform);
    if crate::update_sign::update_due_state(&manifest, current, &pointer).map_err(|e| anyhow::anyhow!(e))?.is_none() {
        return Ok(None);
    }
    make_release(&manifest, current)
}

fn release_from_forced(manifest: &crate::update_sign::Manifest, current: &str) -> Result<Option<Release>> {
    make_release(manifest, current)
}

fn make_release(manifest: &crate::update_sign::Manifest, current: &str) -> Result<Option<Release>> {
    let Some(sha256) = manifest.assets.get(TARBALL).cloned() else {
        log::debug!("update: release {} has no Linux tarball; staying on {}", manifest.version, current);
        return Ok(None);
    };
    let tarball = crate::update_sign::release_asset_url(&manifest.version, TARBALL);
    Ok(Some(Release {
        version: manifest.version.clone(),
        notes: manifest.notes.clone(),
        tarball,
        sha256,
        size: crate::update_sign::expected_size(manifest, TARBALL),
    }))
}

/// Decide from a verified manifest whether this Linux build should install
/// something. A manifest with no tarball is simply not for Linux.
#[cfg(test)]
fn release_from(manifest: &crate::update_sign::Manifest, current: &str) -> Result<Option<Release>> {
    if crate::update_sign::update_due(manifest, current).map_err(|e| anyhow::anyhow!(e))?.is_none() {
        return Ok(None);
    }
    make_release(manifest, current)
}
/// Download `release` beside the install folder and unpack it there, checked
/// against its checksum. An interrupted download leaves a `.part` file and
/// resumes from it next time. `progress` gets 0–100. Returns the unpacked
/// folder.
pub fn download(release: &Release, dir: &Path, mut progress: impl FnMut(u8)) -> Result<PathBuf> {
    let parent = dir.parent().context("the app's folder has no parent")?;
    let staging = parent.join(".nitroclip-update");
    std::fs::create_dir_all(&staging).context("can't write next to the app's folder")?;
    let file_path = staging.join(TARBALL);
    let keep = crate::update_fetch::partial_path(&file_path);
    // Keep the partial download for resuming; remove stale unpacked folders.
    if let Ok(entries) = std::fs::read_dir(&staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != keep {
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
        }
    }
    crate::update_fetch::download(&release.tarball, &file_path, &release.sha256, release.size, |got, total| {
        if let Some(pct) = (total > 0).then(|| (got * 100 / total).min(100) as u8) {
            progress(pct);
        }
    })
    .map_err(|e| anyhow::anyhow!(e))?;

    // `tar` is part of every Linux system, like `ls`. Unpacked aside, then
    // renamed into place: an update half unpacked (the app quit meanwhile) is
    // never taken for a ready one ([`pending`]).
    let partial = staging.join("unpacking");
    std::fs::create_dir_all(&partial)?;
    let status = Command::new("tar").arg("-xzf").arg(&file_path).arg("-C").arg(&partial).status().context("couldn't run tar")?;
    if !status.success() {
        bail!("couldn't unpack the update");
    }
    let _ = std::fs::remove_file(&file_path);
    if !partial.join("NitroClip-linux-x64").join("nitroclip").is_file() {
        bail!("the update doesn't contain the app");
    }
    let unpacked = staging.join("NitroClip-linux-x64");
    std::fs::rename(partial.join("NitroClip-linux-x64"), &unpacked)?;
    let _ = std::fs::remove_dir(&partial);
    Ok(unpacked)
}

/// An update downloaded earlier and left unpacked (the app didn't quit
/// normally since), with its version from the folder's README.
pub fn pending(dir: &Path) -> Option<(PathBuf, String)> {
    let unpacked = dir.parent()?.join(".nitroclip-update").join("NitroClip-linux-x64");
    if !unpacked.join("nitroclip").is_file() {
        return None;
    }
    let readme = std::fs::read_to_string(unpacked.join("README.txt")).ok()?;
    let version = readme.lines().next()?.split_whitespace().nth(1)?.to_owned();
    // An update may be a rollback to an older version (revoked release), so
    // apply anything in the staging folder that isn't the version running.
    (version != env!("CARGO_PKG_VERSION")).then_some((unpacked, version))
}

/// Throw away a downloaded update the user chose to skip.
pub fn discard_pending(dir: &Path) {
    if let Some(parent) = dir.parent() {
        let _ = std::fs::remove_dir_all(parent.join(".nitroclip-update"));
    }
}

/// At launch, before anything else: an update downloaded last time but never
/// put in place (the app was killed, or the computer shut down) goes in now,
/// and the new version starts in our place — so a launch is never one
/// version behind. Returns true when it did (the caller exits).
pub fn apply_pending_at_launch() -> bool {
    let Some(dir) = install_dir() else { return false };
    let Some((unpacked, version)) = pending(&dir) else { return false };
    log::info!("installing version {version}, downloaded last time");
    crate::update_sign::pending_update(&version, env!("CARGO_PKG_VERSION"));
    match apply(&unpacked, &dir, true) {
        Ok(()) => true,
        Err(e) => {
            log::error!("couldn't install the update: {e:#}");
            false
        }
    }
}

/// Put the unpacked update in place of the install folder's contents, and
/// start it if `restart`. Run once the app has shut down. Each file is moved
/// over its old self (an atomic rename per file); what the new version no
/// longer has is left alone.
pub fn apply(unpacked: &Path, dir: &Path, restart: bool) -> Result<()> {
    move_into(unpacked, dir)?;
    if let Some(staging) = unpacked.parent() {
        let _ = std::fs::remove_dir_all(staging);
    }
    if restart {
        // With the arguments we were started with (`--background` from autostart).
        Command::new(dir.join("nitroclip")).args(std::env::args_os().skip(1)).spawn().context("couldn't start the new version")?;
    }
    Ok(())
}

/// Move everything in `from` into `to`, replacing files of the same name.
fn move_into(from: &Path, to: &Path) -> Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            move_into(&entry.path(), &target)?;
        } else {
            std::fs::rename(entry.path(), &target).with_context(|| format!("couldn't replace {}", target.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(crate::update_sign::is_newer("1.10.0", "1.9.2"));
        assert!(crate::update_sign::is_newer("2.0.0", "1.99.99"));
        assert!(!crate::update_sign::is_newer("1.7.0", "1.7.0"));
        assert!(!crate::update_sign::is_newer("1.6.0", "1.7.0"));
        assert!(crate::update_sign::is_newer("1.7.1", "1.7.0-local"));
    }

    #[test]
    fn update_replaces_files_in_place() {
        let root = std::env::temp_dir().join(format!("hc-update-test-{}", std::process::id()));
        let (old, new) = (root.join("app"), root.join(".nitroclip-update").join("NitroClip-linux-x64"));
        std::fs::create_dir_all(old.join("lib")).unwrap();
        std::fs::create_dir_all(new.join("lib")).unwrap();
        std::fs::write(old.join("nitroclip"), "old").unwrap();
        std::fs::write(old.join("lib/a.so"), "old").unwrap();
        std::fs::write(old.join("mine.txt"), "kept").unwrap();
        std::fs::write(new.join("nitroclip"), "new").unwrap();
        std::fs::write(new.join("lib/a.so"), "new").unwrap();
        std::fs::write(new.join("lib/b.so"), "new").unwrap();
        apply(&new, &old, false).unwrap();
        assert_eq!(std::fs::read_to_string(old.join("nitroclip")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(old.join("lib/a.so")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(old.join("lib/b.so")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(old.join("mine.txt")).unwrap(), "kept");
        assert!(!root.join(".nitroclip-update").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_release_without_a_tarball_is_not_an_error_and_revoked_versions_roll_back() {
        let manifest = |version: &str, revoked: &[&str], tarball: bool| -> crate::update_sign::Manifest {
            let mut assets = serde_json::Map::new();
            assets.insert("releases.win.json".into(), serde_json::json!("00"));
            if tarball {
                assets.insert("NitroClip-linux-x64.tar.gz".into(), serde_json::json!("00"));
            }
            serde_json::from_value(serde_json::json!({
                "version": version,
                "created_at": "2026-12-29T00:00:00Z",
                "channel": "stable",
                "assets": assets,
                "revoked": revoked,
            }))
            .unwrap()
        };
        assert!(release_from(&manifest("0.11.0-nitro.73", &[], false), "0.11.0-nitro.72").unwrap().is_none());
        assert!(release_from(&manifest("0.11.0-nitro.73", &[], true), "0.11.0-nitro.72").unwrap().is_some());
        // Revoked current version installs the pointer's older release (rollback).
        let older = release_from(&manifest("0.11.0-nitro.71", &["0.11.0-nitro.72"], true), "0.11.0-nitro.72").unwrap().unwrap();
        assert_eq!(older.version, "0.11.0-nitro.71");
    }
}
