//! Updating the macOS app: the next release's `.app`, swapped in for this one.
//!
//! An update is the zipped app (`NitroClip-mac-arm64.zip`): the release is
//! named by the signed channel pointer on `nitrocmd.app`, downloaded from
//! GitHub and checked against the signed manifest's SHA-256, unzipped into
//! NitroClip's cache folder, and accepted only if it's signed with the
//! required certificate. That
//! certificate is what keeps macOS's permissions (Screen Recording, Input
//! Monitoring) with the app from one version to the next, and what says the
//! download is ours: the checksum comes from the same place as the download,
//! the signature can't. When the app quits, the new one and the old one
//! trade places in a single step, so there's always a whole app, old or
//! new, and the new one starts if asked to. A file the app downloads itself
//! isn't quarantined, so macOS doesn't ask about it the way it did the first
//! time.
//!
//! The whole app is swapped when its folder can be written. A standard (not
//! administrator) account can't write to Applications, but it owns an app
//! it copied there while it had administrator rights (as the Privileges app
//! gives them for a while). Then only what's inside the app is swapped: its
//! `Contents` folder, which holds all of it, signature included. Firefox's
//! updater swaps `Contents` the same way.
//!
//! Only an installed app updates: not one run from a build folder, or
//! straight from the disk image.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const ZIP: &str = "NitroClip-mac-arm64.zip";
/// What the new app's signature must say: our identifier, our certificate
/// (`codesign -dr -` on a release). Anything else isn't put in place.
const REQUIREMENT: &str = r#"=identifier "io.github.nitroclip.NitroClip" and certificate root = H"57f24a68cb31a35998890f8b6f9b94b74918c2ea""#;

/// Accepted code-signing requirements: the original HasteClip certificate
/// (existing installs) and, when built with a Developer ID team id, the Apple
/// Developer ID Application requirement for that team.
fn requirements() -> Vec<String> {
    let mut out = vec![REQUIREMENT.to_owned()];
    if let Some(team) = option_env!("NITRO_APPLE_TEAM_ID") {
        let team = team.trim();
        if !team.is_empty() && team.len() <= 32 && team.bytes().all(|b| b.is_ascii_alphanumeric()) {
            out.push(format!(
                r#"=identifier "io.github.nitroclip.NitroClip" and anchor apple generic and certificate leaf[subject.OU] = "{team}""#
            ));
        }
    }
    out
}

/// The installed app bundle, if it's one we can update: signed as a release
/// is, and somewhere that isn't a disk image or a build folder.
pub fn install_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // …/NitroClip.app/Contents/MacOS/nitroclip
    let app = exe.parent()?.parent()?.parent()?.to_path_buf();
    if app.extension().is_none_or(|e| e != "app") {
        return None;
    }
    // Opened straight from the disk image (read-only, and gone on eject).
    if app.starts_with("/Volumes") {
        return None;
    }
    signed_by_us(&app).then_some(app)
}

/// What keeps the app from updating where it is, if anything: the app or
/// folder that isn't ours to write to. The app always has to be, as it's
/// moved or what's in it is. Its folder only has to be when nothing in the
/// app can be (see [`apply`]), or when the update has to wait beside it
/// ([`staging`]).
pub fn blocker(app: &Path) -> Option<PathBuf> {
    let Some(dir) = app.parent() else { return Some(app.to_path_buf()) };
    if !can_write(app) {
        return Some(app.to_path_buf());
    }
    if can_write(dir) {
        return None;
    }
    if !can_write(&app.join("Contents")) {
        return Some(app.to_path_buf());
    }
    staging(app).is_none_or(|s| s.starts_with(dir)).then(|| dir.to_path_buf())
}

/// Whether this account can write to `path`: make, rename and remove what's
/// in it. A folder moved to another folder needs it too.
fn can_write(path: &Path) -> bool {
    // SAFETY: a valid C string, which `access` only reads.
    CString::new(path.as_os_str().as_bytes()).is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } == 0)
}

/// Whether `app` is signed with a trusted release requirement and sealed whole.
fn signed_by_us(app: &Path) -> bool {
    requirements().iter().any(|requirement| {
        Command::new("codesign")
            .args(["--verify", "--deep", "--strict", "-R", requirement])
            .arg(app)
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// A release with a macOS app.
pub struct Release {
    pub version: String,
    pub notes: String,
    zip: String,
    sha256: String,
    size: Option<u64>,
}

/// The newest release for `channel` that has a macOS app, if an update is due.
/// The signed platform pointer names the release and its asset hashes; the zip
/// comes from that release on GitHub and must also pass the code-signature
/// check in [`download`]. A missing zip for this platform is "nothing for us".
/// When the last update crashed on launch, the signed previous release is
/// offered as a rollback.
pub fn check(current: &str, channel: crate::settings::UpdateChannel) -> Result<Option<Release>> {
    if let Some(manifest) = crate::update_sign::recovery_manifest(current).map_err(|e| anyhow::anyhow!(e))?
        && manifest.version != current
    {
        log::info!("update: recovering from a bad update by restoring {}", manifest.version);
        return make_release(&manifest, current);
    }
    let platform = crate::update_sign::current_platform();
    let manifest = match crate::update_sign::channel_manifest_opt(channel, platform, ZIP).map_err(|e| anyhow::anyhow!(e))? {
        Some(manifest) => manifest,
        None => return Ok(None),
    };
    let pointer = crate::update_sign::pointer_name(channel, platform);
    if crate::update_sign::update_due_state(&manifest, current, &pointer).map_err(|e| anyhow::anyhow!(e))?.is_none() {
        return Ok(None);
    }
    make_release(&manifest, current)
}

fn make_release(manifest: &crate::update_sign::Manifest, current: &str) -> Result<Option<Release>> {
    let Some(sha256) = manifest.assets.get(ZIP).cloned() else {
        log::debug!("update: release {} has no macOS app; staying on {}", manifest.version, current);
        return Ok(None);
    };
    let zip = crate::update_sign::release_asset_url(&manifest.version, ZIP);
    Ok(Some(Release {
        version: manifest.version.clone(),
        notes: manifest.notes.clone(),
        zip,
        sha256,
        size: crate::update_sign::expected_size(manifest, ZIP),
    }))
}

/// Decide from a verified manifest whether this macOS build should install
/// something. A manifest with no macOS zip is simply not for macOS.
#[cfg(test)]
fn release_from(manifest: &crate::update_sign::Manifest, current: &str) -> Result<Option<Release>> {
    if crate::update_sign::update_due(manifest, current).map_err(|e| anyhow::anyhow!(e))?.is_none() {
        return Ok(None);
    }
    make_release(manifest, current)
}
/// Where a downloaded update waits: in HasteClip's cache folder when that's
/// on the app's disk, as the update is moved into place and a move can't
/// cross disks. Otherwise beside the app, hidden.
fn staging(app: &Path) -> Option<PathBuf> {
    let disk = |p: &Path| std::fs::metadata(p).ok().map(|m| m.dev());
    if let Some(cache) = dirs::cache_dir()
        && disk(&cache).is_some_and(|d| disk(app) == Some(d))
    {
        return Some(cache.join("nitroclip").join("update"));
    }
    Some(app.parent()?.join(".nitroclip-update"))
}

/// Download `release` for `app`, check it, unzip it and check its
/// signature. An interrupted download leaves a `.part` file and resumes from
/// it next time. `progress` gets 0–100. Returns the new app.
pub fn download(release: &Release, app: &Path, mut progress: impl FnMut(u8)) -> Result<PathBuf> {
    let staging = staging(app).context("the app has no folder")?;
    std::fs::create_dir_all(&staging).with_context(|| format!("can't write to {}", staging.display()))?;
    let zip = staging.join(ZIP);
    let keep = crate::update_fetch::partial_path(&zip);
    if let Ok(entries) = std::fs::read_dir(&staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != keep {
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
        }
    }
    crate::update_fetch::download(&release.zip, &zip, &release.sha256, release.size, |got, total| {
        if let Some(pct) = (total > 0).then(|| (got * 100 / total).min(100) as u8) {
            progress(pct);
        }
    })
    .map_err(|e| anyhow::anyhow!(e))?;

    // `ditto` keeps the app's signature and permissions as it unzips (a
    // plain unzip can lose them). Unzipped aside, then renamed: an update
    // half unzipped is never taken for a ready one ([`pending`]).
    let partial = staging.join("unzipping");
    std::fs::create_dir_all(&partial)?;
    let status = Command::new("ditto").arg("-x").arg("-k").arg(&zip).arg(&partial).status().context("couldn't run ditto")?;
    let _ = std::fs::remove_file(&zip);
    if !status.success() {
        bail!("couldn't unzip the update");
    }
    let unzipped = partial.join("NitroClip.app");
    if !signed_by_us(&unzipped) {
        let _ = std::fs::remove_dir_all(&staging);
        bail!("the update isn't signed by NitroClip, so it wasn't installed");
    }
    let ready = staging.join("NitroClip.app");
    std::fs::rename(&unzipped, &ready)?;
    let _ = std::fs::remove_dir(&partial);
    Ok(ready)
}

/// An update downloaded earlier and still waiting (the app didn't quit
/// normally since), with its version.
pub fn pending(app: &Path) -> Option<(PathBuf, String)> {
    waiting_in(&staging(app)?)
}

/// The update waiting in `staging`, if it's newer than this version and ours.
fn waiting_in(staging: &Path) -> Option<(PathBuf, String)> {
    let ready = staging.join("NitroClip.app");
    let version = bundle_version(&ready)?;
    // A pending rollback to an older version (revoked release) is applied too.
    (version != env!("CARGO_PKG_VERSION") && signed_by_us(&ready)).then_some((ready, version))
}

/// The app's version, from its Info.plist.
fn bundle_version(app: &Path) -> Option<String> {
    let out = Command::new("defaults").arg("read").arg(app.join("Contents/Info")).arg("CFBundleShortVersionString").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|v| !v.is_empty())
}

/// Throw away a downloaded update the user chose to skip.
pub fn discard_pending(app: &Path) {
    if let Some(staging) = staging(app) {
        let _ = std::fs::remove_dir_all(staging);
    }
}

/// At launch, before anything else: an update downloaded last time but
/// never put in place goes in now, and the new version starts in our place.
/// Returns true when it did (the caller exits).
pub fn apply_pending_at_launch() -> bool {
    let Some(app) = install_dir() else { return false };
    let Some((ready, version)) = pending(&app) else { return false };
    log::info!("installing version {version}, downloaded last time");
    crate::update_sign::pending_update(&version, env!("CARGO_PKG_VERSION"));
    match apply(&ready, &app, true) {
        Ok(()) => true,
        Err(e) => {
            log::error!("couldn't install the update: {e:#}");
            false
        }
    }
}

/// Put the new app in place of `app`, and start it if `restart`. Run once
/// the app has shut down. The whole app is swapped when its folder can be
/// written, as Apple advises (nothing inside an app is touched). When it
/// can't, only what's inside: `Contents`, all an app holds.
pub fn apply(ready: &Path, app: &Path, restart: bool) -> Result<()> {
    // Checked again: it waited on disk since it was downloaded.
    if !signed_by_us(ready) {
        bail!("the update isn't signed by NitroClip");
    }
    let staging = ready.parent().context("the update has no folder")?;
    if app.parent().is_some_and(can_write) {
        swap(ready, app).context("couldn't put the new version in place")?;
    } else {
        swap(&ready.join("Contents"), &app.join("Contents")).context("couldn't put the new version in place")?;
        // The app's own folder still carries the quarantine flag from the
        // download it was first installed from, but what's in it now came
        // from us, checked. Without the flag, macOS sees the app as it sees
        // a whole one swapped in: not quarantined, nothing to ask about.
        unquarantine(app);
    }
    let _ = std::fs::remove_dir_all(staging);
    if restart {
        // `open` starts it as an app (its own Dock icon, its permissions),
        // with the arguments we were started with (`--background` from login).
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let mut open = Command::new("open");
        open.arg("-n").arg(app);
        if !args.is_empty() {
            open.arg("--args").args(args);
        }
        open.spawn().context("couldn't start the new version")?;
    }
    Ok(())
}

/// Swap `new` and `installed` in a single step (`renamex_np` with
/// `RENAME_SWAP`): the new one takes the installed one's place and the old
/// one goes where the new one was, with no moment in between. A disk that
/// can't (exFAT says so; FAT ignores it and won't rename over a folder)
/// gets two renames instead, the old one put back if the second fails.
fn swap(new: &Path, installed: &Path) -> std::io::Result<()> {
    let c_path = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (from, to) = (c_path(new)?, c_path(installed)?);
    // SAFETY: two valid C strings, which `renamex_np` only reads.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } == 0 {
        return Ok(());
    }
    let mut aside = new.as_os_str().to_owned();
    aside.push("-old");
    let _ = std::fs::remove_dir_all(&aside);
    std::fs::rename(installed, &aside)?;
    if let Err(e) = std::fs::rename(new, installed) {
        let _ = std::fs::rename(&aside, installed);
        return Err(e);
    }
    Ok(())
}

/// Take the quarantine flag off `path` itself (not what's in it).
fn unquarantine(path: &Path) {
    if let Ok(p) = CString::new(path.as_os_str().as_bytes()) {
        // SAFETY: two valid C strings, which `removexattr` only reads.
        unsafe { libc::removexattr(p.as_ptr(), c"com.apple.quarantine".as_ptr(), libc::XATTR_NOFOLLOW) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(crate::update_sign::is_newer("1.10.0", "1.9.2"));
        assert!(!crate::update_sign::is_newer("1.7.0", "1.7.0"));
        assert!(crate::update_sign::is_newer("1.7.1", "1.7.0-local"));
    }

    /// An app that isn't signed with our certificate is never taken: not
    /// a build from this machine, and not anything else.
    #[test]
    fn only_our_signature_is_taken() {
        let dir = std::env::temp_dir().join(format!("hc-mac-update-{}", std::process::id()));
        let app = dir.join("NitroClip.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::copy("/bin/echo", app.join("Contents/MacOS/nitroclip")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>io.github.nitroclip.NitroClip</string><key>CFBundleExecutable</key><string>nitroclip</string><key>CFBundleShortVersionString</key><string>99.0.0</string></dict></plist>"#).unwrap();
        // Ad hoc, with our identifier: still not ours.
        assert!(Command::new("codesign").args(["--force", "--sign", "-"]).arg(&app).status().unwrap().success());
        assert!(!signed_by_us(&app));
        // Waiting as an update, it isn't taken for one.
        let staged = dir.join("Apps").join(".nitroclip-update").join("NitroClip.app");
        std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
        std::fs::rename(&app, &staged).unwrap();
        assert_eq!(bundle_version(&staged).as_deref(), Some("99.0.0"));
        assert!(waiting_in(staged.parent().unwrap()).is_none());
        let installed = dir.join("Apps").join("NitroClip.app");
        std::fs::create_dir_all(&installed).unwrap();
        assert!(apply(&staged, &installed, false).is_err());
        assert!(installed.exists(), "the installed app stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A standard account can't write to Applications, but owns the app it
    /// copied there with administrator rights: the whole app can't be
    /// swapped, what's inside it can, and nothing is left beside it.
    #[test]
    fn swaps_what_is_inside_when_the_folder_is_read_only() {
        let dir = std::env::temp_dir().join(format!("hc-mac-swap-{}", std::process::id()));
        let apps = dir.join("Apps");
        let app = apps.join("NitroClip.app");
        let ready = dir.join("update").join("NitroClip.app");
        for (bundle, version) in [(&app, "old"), (&ready, "new")] {
            std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
            std::fs::write(bundle.join("Contents/MacOS/nitroclip"), version).unwrap();
        }
        set_mode(&apps, 0o555);
        assert_eq!(blocker(&app), None);
        assert!(swap(&ready, &app).is_err(), "the whole app can't leave a folder that can't be written");
        swap(&ready.join("Contents"), &app.join("Contents")).unwrap();
        let exe = |bundle: &Path| std::fs::read_to_string(bundle.join("Contents/MacOS/nitroclip")).unwrap();
        assert_eq!((exe(&app).as_str(), exe(&ready).as_str()), ("new", "old"));
        let beside: Vec<_> = std::fs::read_dir(&apps).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(beside, ["NitroClip.app"]);
        set_mode(&apps, 0o755);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An app this account can't change doesn't update, and says what's in
    /// the way.
    #[test]
    fn says_what_isnt_ours_to_write() {
        let dir = std::env::temp_dir().join(format!("hc-mac-blocker-{}", std::process::id()));
        let apps = dir.join("Apps");
        let app = apps.join("NitroClip.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        assert_eq!(blocker(&app), None);
        set_mode(&app, 0o555);
        assert_eq!(blocker(&app), Some(app.clone()));
        set_mode(&app, 0o755);
        // Neither the folder nor what's inside the app.
        set_mode(&apps, 0o555);
        set_mode(&app.join("Contents"), 0o555);
        assert_eq!(blocker(&app), Some(app.clone()));
        set_mode(&app.join("Contents"), 0o755);
        set_mode(&apps, 0o755);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_release_without_a_mac_zip_is_not_an_error_and_revoked_versions_roll_back() {
        let manifest = |version: &str, revoked: &[&str], zip: bool| -> crate::update_sign::Manifest {
            let mut assets = serde_json::Map::new();
            assets.insert("releases.win.json".into(), serde_json::json!("00"));
            if zip {
                assets.insert("NitroClip-mac-arm64.zip".into(), serde_json::json!("00"));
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
        let older = release_from(&manifest("0.11.0-nitro.71", &["0.11.0-nitro.72"], true), "0.11.0-nitro.72").unwrap().unwrap();
        assert_eq!(older.version, "0.11.0-nitro.71");
    }

}
