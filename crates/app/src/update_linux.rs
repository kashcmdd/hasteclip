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

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

const TARBALL: &str = "NitroClip-linux-x64.tar.gz";

/// The installed app: the folder the binary is in, if it's one we can update
/// (unpacked from a release, ours to write to).
pub fn install_dir() -> Option<PathBuf> {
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
    tarball: String,
    sha256: String,
}

/// The newest release for `channel` that has a Linux tarball, if an update is
/// due. The signed platform pointer names the release and its asset hashes;
/// the tarball comes from that release on GitHub. A missing tarball for this
/// platform is "nothing for us", not an error.
pub fn check(current: &str, channel: crate::settings::UpdateChannel) -> Result<Option<Release>> {
    let platform = crate::update_sign::current_platform();
    let manifest = match crate::update_sign::channel_manifest_opt(channel, platform, TARBALL).map_err(|e| anyhow::anyhow!(e))? {
        Some(manifest) => manifest,
        None => return Ok(None),
    };
    release_from(&manifest, current)
}

/// Decide from a verified manifest whether this Linux build should install
/// something. A manifest with no tarball is simply not for Linux.
fn release_from(manifest: &crate::update_sign::Manifest, current: &str) -> Result<Option<Release>> {
    if crate::update_sign::update_due(manifest, current).map_err(|e| anyhow::anyhow!(e))?.is_none() {
        return Ok(None);
    }
    let Some(sha256) = manifest.assets.get(TARBALL).cloned() else {
        log::debug!("update: release {} has no Linux tarball; staying on {}", manifest.version, current);
        return Ok(None);
    };
    let tarball = crate::update_sign::release_asset_url(&manifest.version, TARBALL);
    Ok(Some(Release { version: manifest.version.clone(), tarball, sha256 }))
}
/// Download `release` beside the install folder and unpack it there, checked
/// against its checksum. `progress` gets 0–100. Returns the unpacked folder.
pub fn download(release: &Release, dir: &Path, mut progress: impl FnMut(u8)) -> Result<PathBuf> {
    let parent = dir.parent().context("the app's folder has no parent")?;
    let staging = parent.join(".nitroclip-update");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).context("can't write next to the app's folder")?;

    let expected = release.sha256.to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("the signed release manifest's checksum is malformed");
    }

    let mut response = ureq::get(&release.tarball).header("User-Agent", "NitroClip-updater").call()?;
    let total = response.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    let mut body = response.body_mut().with_config().limit(1 << 30).reader();
    let file_path = staging.join(TARBALL);
    let mut file = std::fs::File::create(&file_path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut got = 0u64;
    loop {
        let n = body.read(&mut buf)?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buf[..n])?;
        hasher.update(&buf[..n]);
        got += n as u64;
        if let Some(total) = total.filter(|t| *t > 0) {
            progress((got * 100 / total).min(100) as u8);
        }
    }
    drop(file);
    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected {
        let _ = std::fs::remove_dir_all(&staging);
        bail!("the download was damaged (its checksum doesn't match)");
    }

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

/// At launch, before anything else: an update downloaded last time but never
/// put in place (the app was killed, or the computer shut down) goes in now,
/// and the new version starts in our place — so a launch is never one
/// version behind. Returns true when it did (the caller exits).
pub fn apply_pending_at_launch() -> bool {
    let Some(dir) = install_dir() else { return false };
    let Some((unpacked, version)) = pending(&dir) else { return false };
    log::info!("installing version {version}, downloaded last time");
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
