//! Keeping the installed app up to date.
//!
//! Signed channel pointers on `nitrocmd.app` (`stable.json` / `beta.json`)
//! name the release and asset hashes for each update channel; the release
//! artifacts themselves live on GitHub. Installed copies use Velopack (per
//! user, no admin prompt). The installed app checks in the
//! background (at launch, then every half hour), downloads a new version quietly and installs it the next time
//! you quit — nothing ever interrupts a game or a recording. Once one is
//! downloaded, an "Update ready" button offers to restart into it now.
//!
//! On Linux there's no installer: the release tarball, unpacked anywhere the
//! user can write to, updates its own folder the same way
//! (`crate::update_linux`). On macOS the app in Applications is replaced by
//! the release's, once it's checked to be signed with HasteClip's
//! certificate, or only what's inside it when the account can't write to
//! Applications (`crate::update_mac`).
//!
//! A copy run from the build folder (`cargo run`) isn't installed, so it has
//! nothing to update: [`Status::Unavailable`].
//!
//! The installer is only started once the app has shut down completely
//! ([`apply_queued`], last thing in `main`): it's meant to wait for the app to
//! exit, but on some PCs Windows won't let it ("Access is denied"), and then
//! it goes ahead at once and kills the app if it's still running — which,
//! mid-way through stopping a capture and finishing its file, looked like a
//! crash.

// The installed app updates itself on all three.
#![cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

#[cfg(windows)]
use std::path::Path;

/// Where releases are published.
pub const REPO: &str = "https://github.com/kashcmdd/hasteclip";

/// First check after launch: right away, but after the window is up.
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(3);
/// Then this often while the app runs, so a release made while it's open is
/// found the same session (GitHub allows 60 unauthenticated API calls an hour
/// per address; this is 2). A guess, like the retry below.
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
/// After a failed check (offline, GitHub busy): try again soon rather than
/// at the next regular check.
const RETRY_AFTER: Duration = Duration::from_secs(2 * 60);
/// How long a newly installed version must run before it is called healthy.
/// Quitting or crashing before it leaves the update marked bad for the next
/// launch.
const HEALTH_AFTER: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Not an installed copy (a development build): nothing to update.
    Unavailable,
    /// Hasn't checked yet.
    Idle,
    Checking,
    /// Downloading a new version, 0–100 %.
    Downloading(u8),
    UpToDate,
    /// This version is downloaded and installs on quit or restart.
    Ready(String),
    Failed(String),
}

pub struct Updater {
    #[cfg(windows)]
    manager: Option<velopack::UpdateManager>,
    shared: Arc<Mutex<Shared>>,
    /// Asks the background thread to check now.
    check_now: Option<mpsc::Sender<()>>,
    ctx: egui::Context,
}

struct Shared {
    status: Status,
    /// Check and download on our own (the setting).
    auto: bool,
    /// Signed release notes for the downloaded update, when it has them.
    notes: Option<String>,
    /// The downloaded update.
    #[cfg(windows)]
    ready: Option<velopack::VelopackAsset>,
    /// The downloaded update, unpacked (Linux), or the new app (macOS).
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    ready: Option<std::path::PathBuf>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    ready_version: Option<String>,
}

/// The channel last used by the updater, for clean-exit health reports.
static ACTIVE_CHANNEL: AtomicU8 = AtomicU8::new(0);

fn set_active_channel(channel: crate::settings::UpdateChannel) {
    ACTIVE_CHANNEL.store(u8::from(channel == crate::settings::UpdateChannel::Beta), Ordering::Relaxed);
}

fn active_channel() -> crate::settings::UpdateChannel {
    if ACTIVE_CHANNEL.load(Ordering::Relaxed) == 1 {
        crate::settings::UpdateChannel::Beta
    } else {
        crate::settings::UpdateChannel::Stable
    }
}

/// Call on a clean app exit: counts the running version healthy even if it
/// quits inside the 20-second startup health window.
pub fn clean_exit() {
    let current = env!("CARGO_PKG_VERSION");
    if crate::update_sign::note_clean_exit(current) {
        crate::update_health::report("healthy", current, active_channel());
    }
}

/// Record startup health once per process for an installed copy, and report
/// the anonymous event when the user opted in.
fn begin_health(current: &str, channel: crate::settings::UpdateChannel) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let current = current.to_owned();
    ONCE.call_once(move || {
        let (rollback, event) = crate::update_sign::startup_health_event(&current);
        if let Some(event) = event {
            crate::update_health::report(event, &current, channel);
        }
        if let Some(previous) = rollback {
            log::warn!("update: version {current} crashed on its first launch; next update will restore {previous}");
        }
        let current = current.clone();
        let _ = std::thread::Builder::new().name("update-health".into()).spawn(move || {
            std::thread::sleep(HEALTH_AFTER);
            if crate::update_sign::mark_healthy_event(&current) {
                crate::update_health::report("healthy", &current, channel);
            }
        });
    });
}

/// Whether the user skipped `version`.
fn skipped(version: &str) -> bool {
    crate::update_sign::skipped_version().as_deref() == Some(version)
}

/// Signed release notes from the last verified Windows feed, for the prompt.
#[cfg(windows)]
static LAST_NOTES: Mutex<Option<String>> = Mutex::new(None);
/// The update to install once the app has shut down, and whether to start
/// the new version after.
#[cfg(windows)]
static QUEUED: Mutex<Option<(velopack::UpdateManager, velopack::VelopackAsset, bool)>> = Mutex::new(None);
/// On Linux: the unpacked update, the folder it replaces, and whether to
/// restart. On macOS: the new app, the one it replaces, and the same.
#[cfg(any(target_os = "linux", target_os = "macos"))]
static QUEUED: Mutex<Option<(std::path::PathBuf, std::path::PathBuf, String, bool)>> = Mutex::new(None);

impl Updater {
    pub fn new(ctx: egui::Context, auto: bool, channel: crate::settings::UpdateChannel, report_health: bool) -> Self {
        crate::update_health::set_enabled(report_health);
        set_active_channel(channel);
        let shared = Arc::new(Mutex::new(Shared {
            status: Status::Unavailable,
            auto,
            notes: None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            ready: None,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            ready_version: None,
        }));
        #[cfg(windows)]
        {
            // Fails when not installed through the installer. The source
            // follows the signed channel pointer rather than GitHub's
            // prerelease flags, so promotions/rollbacks are signed pointers.
            let source = ChannelSource::new(channel);
            let options = velopack::UpdateOptions { AllowVersionDowngrade: true, ..Default::default() };
            let manager = velopack::UpdateManager::new(source, Some(options), None).ok();
            if let Some(m) = &manager {
                begin_health(&m.get_current_version_as_string(), channel);
            }
            let check_now = manager.as_ref().map(|m| {
                {
                    let mut s = shared.lock().unwrap();
                    s.status = Status::Idle;
                    // Downloaded last time, but the app didn't quit normally.
                    if let Some(asset) = m.get_update_pending_restart() {
                        if skipped(&asset.Version) {
                            log::info!("update: ignoring skipped version {}", asset.Version);
                        } else {
                            s.status = Status::Ready(asset.Version.clone());
                            LAST_NOTES.lock().unwrap().clone_into(&mut s.notes);
                            s.ready = Some(asset);
                        }
                    }
                }
                let (tx, rx) = mpsc::channel();
                let (m, shared, thread_ctx) = (m.clone(), shared.clone(), ctx.clone());
                std::thread::Builder::new()
                    .name("updates".into())
                    .spawn(move || run(m, shared, rx, thread_ctx))
                    .expect("spawn update thread");
                tx
            });
            Self { manager, shared, check_now, ctx }
        }
        #[cfg(target_os = "linux")]
        {
            let check_now = crate::update_linux::install_dir().map(|dir| {
                begin_health(env!("CARGO_PKG_VERSION"), channel);
                {
                    let mut s = shared.lock().unwrap();
                    s.status = Status::Idle;
                    if !crate::update_linux::writable(&dir) {
                        s.status = Status::Failed(format!("Can't update here: {} isn't yours to write to", dir.display()));
                    } else if let Some((unpacked, version)) = crate::update_linux::pending(&dir) {
                        // Downloaded last time, but the app didn't quit normally.
                        if skipped(&version) {
                            crate::update_linux::discard_pending(&dir);
                        } else {
                            s.status = Status::Ready(version.clone());
                            s.ready = Some(unpacked);
                            s.ready_version = Some(version);
                        }
                    }
                }
                let (tx, rx) = mpsc::channel();
                let (shared, thread_ctx) = (shared.clone(), ctx.clone());
                std::thread::Builder::new()
                    .name("updates".into())
                    .spawn(move || run_linux(dir, shared, rx, thread_ctx, channel))
                    .expect("spawn update thread");
                tx
            });
            Self { shared, check_now, ctx }
        }
        #[cfg(target_os = "macos")]
        {
            let check_now = crate::update_mac::install_dir().map(|app| {
                begin_health(env!("CARGO_PKG_VERSION"), channel);
                {
                    let mut s = shared.lock().unwrap();
                    s.status = Status::Idle;
                    if let Some(path) = crate::update_mac::blocker(&app) {
                        s.status = Status::Failed(format!("Can't update here: {} isn't yours to write to", path.display()));
                    } else if let Some((ready, version)) = crate::update_mac::pending(&app) {
                        // Downloaded last time, but the app didn't quit normally.
                        if skipped(&version) {
                            crate::update_mac::discard_pending(&app);
                        } else {
                            s.status = Status::Ready(version.clone());
                            s.ready = Some(ready);
                            s.ready_version = Some(version);
                        }
                    }
                }
                let (tx, rx) = mpsc::channel();
                let (shared, thread_ctx) = (shared.clone(), ctx.clone());
                std::thread::Builder::new()
                    .name("updates".into())
                    .spawn(move || run_mac(app, shared, rx, thread_ctx, channel))
                    .expect("spawn update thread");
                tx
            });
            Self { shared, check_now, ctx }
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            let _ = &ctx;
            Self { shared, check_now: None, ctx }
        }
    }

    pub fn status(&self) -> Status {
        self.shared.lock().unwrap().status.clone()
    }

    /// The version running, as the installer knows it.
    pub fn version(&self) -> String {
        #[cfg(windows)]
        if let Some(m) = &self.manager {
            return m.get_current_version_as_string();
        }
        env!("CARGO_PKG_VERSION").to_owned()
    }

    pub fn set_auto(&self, auto: bool) {
        self.shared.lock().unwrap().auto = auto;
    }

    /// Turn the opt-in anonymous update health reports on or off.
    pub fn set_health_reports(&self, on: bool) {
        crate::update_health::set_enabled(on);
    }

    /// Check (and download) now, whatever the setting.
    pub fn check(&self) {
        if let Some(tx) = &self.check_now {
            let _ = tx.send(());
        }
    }

    /// Signed release notes of the downloaded update, if it carried any.
    pub fn notes(&self) -> Option<String> {
        self.shared.lock().unwrap().notes.clone()
    }

    /// The version the user skipped, if any.
    pub fn skipped_version(&self) -> Option<String> {
        crate::update_sign::skipped_version()
    }

    /// Stop offering the downloaded update and discard it.
    pub fn skip_ready(&self) -> bool {
        let Status::Ready(version) = self.status() else { return false };
        crate::update_sign::skip_version(&version);
        log::info!("update: skipping version {version}");
        {
            let mut s = self.shared.lock().unwrap();
            s.ready = None;
            s.notes = None;
            s.status = Status::Idle;
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            {
                s.ready_version = None;
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(dir) = crate::update_linux::install_dir() {
            crate::update_linux::discard_pending(&dir);
        }
        #[cfg(target_os = "macos")]
        if let Some(app) = crate::update_mac::install_dir() {
            crate::update_mac::discard_pending(&app);
        }
        self.ctx.request_repaint();
        true
    }

    /// Forget a skipped version and check again.
    pub fn unskip(&self) {
        crate::update_sign::unskip_version();
        self.check();
    }

    /// Install the downloaded update once the app has shut down ([`apply_queued`])
    /// — and start the new version after, if `restart`. The caller closes the
    /// app. Returns false when there's nothing to install.
    pub fn install_on_exit(&self, restart: bool) -> bool {
        #[cfg(windows)]
        {
            let s = self.shared.lock().unwrap();
            if let (Some(m), Some(asset)) = (&self.manager, &s.ready) {
                let mut queued = QUEUED.lock().unwrap();
                // Quitting after "Update ready" was clicked still restarts.
                let restart = restart || queued.as_ref().is_some_and(|(_, _, r)| *r);
                *queued = Some((m.clone(), asset.clone(), restart));
                return true;
            }
        }
        #[cfg(target_os = "linux")]
        {
            let s = self.shared.lock().unwrap();
            if let (Some(unpacked), Some(dir), Some(version)) = (&s.ready, crate::update_linux::install_dir(), &s.ready_version) {
                let mut queued = QUEUED.lock().unwrap();
                let restart = restart || queued.as_ref().is_some_and(|(_, _, _, r)| *r);
                *queued = Some((unpacked.clone(), dir, version.clone(), restart));
                return true;
            }
        }
        #[cfg(target_os = "macos")]
        {
            let s = self.shared.lock().unwrap();
            if let (Some(ready), Some(app), Some(version)) = (&s.ready, crate::update_mac::install_dir(), &s.ready_version) {
                let mut queued = QUEUED.lock().unwrap();
                let restart = restart || queued.as_ref().is_some_and(|(_, _, _, r)| *r);
                *queued = Some((ready.clone(), app, version.clone(), restart));
                return true;
            }
        }
        let _ = restart;
        false
    }
}

/// Start the installer for an update queued by [`Updater::install_on_exit`].
/// Called at the very end, once capture has stopped and every file is
/// finished, so nothing is lost if the installer doesn't wait for us.
pub fn apply_queued() {
    #[cfg(windows)]
    if let Some((m, asset, restart)) = QUEUED.lock().ok().and_then(|mut q| q.take()) {
        crate::update_sign::pending_update(&asset.Version, &m.get_current_version_as_string());
        // Silent when quitting: no window should pop up after the app is gone.
        if let Err(e) = m.wait_exit_then_apply_updates(&asset, !restart, restart, Vec::<String>::new()) {
            log::error!("couldn't install the update: {e}");
        }
    }
    #[cfg(target_os = "linux")]
    if let Some((unpacked, dir, version, restart)) = QUEUED.lock().ok().and_then(|mut q| q.take()) {
        crate::update_sign::pending_update(&version, env!("CARGO_PKG_VERSION"));
        if let Err(e) = crate::update_linux::apply(&unpacked, &dir, restart) {
            log::error!("couldn't install the update: {e:#}");
        }
    }
    #[cfg(target_os = "macos")]
    if let Some((ready, app, version, restart)) = QUEUED.lock().ok().and_then(|mut q| q.take()) {
        crate::update_sign::pending_update(&version, env!("CARGO_PKG_VERSION"));
        if let Err(e) = crate::update_mac::apply(&ready, &app, restart) {
            log::error!("couldn't install the update: {e:#}");
        }
    }
}

/// Windows update source backed by the signed channel pointer on
/// `nitrocmd.app`. It verifies the pointer signature, downloads the release's
/// feed from the tag it names, checks the feed's hash and every asset's hash
/// against that signed manifest, then downloads the selected package from the
/// same GitHub release. No unauthenticated GitHub release-list lookup is
/// needed, and promoting/rolling back a channel is signing a new pointer.
#[cfg(windows)]
#[derive(Clone)]
struct ChannelSource {
    channel: crate::settings::UpdateChannel,
    /// The signed manifest from the last feed fetch, for downloads.
    verified: Arc<Mutex<Option<crate::update_sign::Manifest>>>,
}

#[cfg(windows)]
impl ChannelSource {
    fn new(channel: crate::settings::UpdateChannel) -> Self {
        Self { channel, verified: Arc::new(Mutex::new(None)) }
    }
}

#[cfg(windows)]
impl velopack::sources::UpdateSource for ChannelSource {
    fn get_release_feed(
        &self,
        _channel: &str,
        app: &velopack::bundle::Manifest,
        _staged_user_id: &str,
    ) -> Result<velopack::VelopackAssetFeed, velopack::Error> {
        let current = app.version.to_string();
        let recovery = crate::update_sign::recovery_manifest(&current)
            .map_err(|e| velopack::Error::Other(format!("couldn't verify the rollback release: {e}")))?
            .filter(|manifest| manifest.version != current);
        let manifest = if let Some(manifest) = recovery {
            log::info!("update: recovering from a bad update by restoring {}", manifest.version);
            manifest
        } else {
            let manifest = match crate::update_sign::channel_manifest_opt(self.channel, "windows", "releases.win.json")
                .map_err(|e| velopack::Error::Other(format!("couldn't verify the signed update pointer: {e}")))?
            {
                Some(manifest) => manifest,
                None => return Ok(velopack::VelopackAssetFeed { Assets: Vec::new() }),
            };
            let pointer = crate::update_sign::pointer_name(self.channel, "windows");
            if crate::update_sign::update_due_state(&manifest, &current, &pointer)
                .map_err(|e| velopack::Error::Other(e.to_string()))?
                .is_none()
            {
                return Ok(velopack::VelopackAssetFeed { Assets: Vec::new() });
            }
            manifest
        };
        let feed_name = "releases.win.json";
        let expected_feed = crate::update_sign::expected_sha(&manifest, feed_name).map_err(velopack::Error::Other)?.to_owned();
        let feed_url = crate::update_sign::release_asset_url(&manifest.version, feed_name);
        let feed_bytes = crate::update_sign::get_bytes(&feed_url).map_err(velopack::Error::Other)?;
        if !crate::update_sign::sha256_hex(&feed_bytes).eq_ignore_ascii_case(&expected_feed) {
            return Err(velopack::Error::Other("the update feed doesn't match the signed release".into()));
        }
        let feed: velopack::VelopackAssetFeed = serde_json::from_slice(&feed_bytes)?;
        let mut has_full = false;
        for asset in &feed.Assets {
            if asset.Version != manifest.version {
                return Err(velopack::Error::Other(format!(
                    "the update feed lists {} but the signed release is {}",
                    asset.Version, manifest.version
                )));
            }
            let expected = crate::update_sign::expected_sha(&manifest, &asset.FileName).map_err(velopack::Error::Other)?;
            if !asset.SHA256.eq_ignore_ascii_case(expected) {
                return Err(velopack::Error::Other(format!("feed asset {} doesn't match the signed release", asset.FileName)));
            }
            if asset.Type.eq_ignore_ascii_case("Full") {
                has_full = true;
            }
        }
        if !has_full {
            return Err(velopack::Error::Other("the update feed has no full package for this release".into()));
        }
        *LAST_NOTES.lock().unwrap() = Some(manifest.notes.clone());
        *self.verified.lock().unwrap() = Some(manifest);
        Ok(feed)
    }

    fn download_release_entry(
        &self,
        asset: &velopack::VelopackAsset,
        local_file: &Path,
        progress_sender: Option<mpsc::Sender<i16>>,
    ) -> Result<(), velopack::Error> {
        let manifest = self
            .verified
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| velopack::Error::Other("no verified update release for this download".into()))?;
        if asset.Version != manifest.version {
            return Err(velopack::Error::Other("the update package is for a different release than the signed pointer".into()));
        }
        let expected = crate::update_sign::expected_sha(&manifest, &asset.FileName).map_err(velopack::Error::Other)?.to_owned();
        let size = crate::update_sign::expected_size(&manifest, &asset.FileName);
        let url = crate::update_sign::release_asset_url(&manifest.version, &asset.FileName);
        crate::update_fetch::download(&url, local_file, &expected, size, |got, total| {
            if let Some(tx) = &progress_sender {
                let pct = if total > 0 { got * 100 / total } else { 0 }.min(100) as i16;
                let _ = tx.send(pct);
            }
        })
        .map_err(velopack::Error::Other)
    }
}

/// The background thread: check on a schedule (when automatic) or on request,
/// downloading whatever's new.
#[cfg(windows)]
fn run(m: velopack::UpdateManager, shared: Arc<Mutex<Shared>>, check_now: mpsc::Receiver<()>, ctx: egui::Context) {
    let set = |status: Status| {
        shared.lock().unwrap().status = status;
        ctx.request_repaint();
    };
    let mut wait = FIRST_CHECK_AFTER;
    let mut told = Told::default();
    loop {
        let asked = match check_now.recv_timeout(wait) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        wait = CHECK_EVERY;
        {
            let s = shared.lock().unwrap();
            // One update at a time: the next check is after it's installed.
            if (!asked && !s.auto) || s.ready.is_some() {
                continue;
            }
        }
        set(Status::Checking);
        shared.lock().unwrap().notes = None;
        // ChannelSource verifies the signed channel pointer, the release
        // feed's signed hash and each feed asset before Velopack sees it.
        let update = match m.check_for_updates() {
            Ok(velopack::UpdateCheck::UpdateAvailable(info)) => {
                log::info!("update check: {} is out, downloading it", info.TargetFullRelease.Version);
                info
            }
            Ok(_) => {
                told.now(format!("up to date ({})", m.get_current_version_as_string()), false);
                set(Status::UpToDate);
                continue;
            }
            Err(e) => {
                told.now(format!("failed: {e}"), true);
                set(Status::Failed(format!("Couldn't verify or check for updates: {e}")));
                wait = RETRY_AFTER;
                continue;
            }
        };
        set(Status::Downloading(0));
        let (progress_tx, progress_rx) = mpsc::channel::<i16>();
        let progress = {
            let (shared, ctx) = (shared.clone(), ctx.clone());
            std::thread::spawn(move || {
                for p in progress_rx {
                    shared.lock().unwrap().status = Status::Downloading(p.clamp(0, 100) as u8);
                    ctx.request_repaint();
                }
            })
        };
        let result = m.download_updates(&update, Some(progress_tx));
        let _ = progress.join();
        match result {
            Ok(()) => {
                let asset = update.TargetFullRelease;
                let mut s = shared.lock().unwrap();
                s.status = Status::Ready(asset.Version.clone());
                s.notes = LAST_NOTES.lock().unwrap().take();
                s.ready = Some(asset);
                ctx.request_repaint();
            }
            Err(e) => {
                log::warn!("update download failed: {e}");
                set(Status::Failed(format!("Couldn't download the update: {e}")));
                wait = RETRY_AFTER;
            }
        }
    }
}

/// The background thread on Linux: like [`run`], with the release tarball.
#[cfg(target_os = "linux")]
fn run_linux(dir: std::path::PathBuf, shared: Arc<Mutex<Shared>>, check_now: mpsc::Receiver<()>, ctx: egui::Context, channel: crate::settings::UpdateChannel) {
    let set = |status: Status| {
        shared.lock().unwrap().status = status;
        ctx.request_repaint();
    };
    let mut wait = FIRST_CHECK_AFTER;
    let mut told = Told::default();
    loop {
        let asked = match check_now.recv_timeout(wait) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        wait = CHECK_EVERY;
        {
            let s = shared.lock().unwrap();
            if (!asked && !s.auto) || s.ready.is_some() {
                continue;
            }
        }
        if !crate::update_linux::writable(&dir) {
            set(Status::Failed(format!("Can't update here: {} isn't yours to write to", dir.display())));
            continue;
        }
        set(Status::Checking);
        shared.lock().unwrap().notes = None;
        let current = env!("CARGO_PKG_VERSION");
        let release = match crate::update_linux::check(current, channel) {
            Ok(Some(r)) => {
                log::info!("update check: {} is out, downloading it", r.version);
                r
            }
            Ok(None) => {
                told.now(format!("up to date ({current})"), false);
                set(Status::UpToDate);
                continue;
            }
            Err(e) => {
                told.now(format!("failed: {e:#}"), true);
                set(Status::Failed(format!("Couldn't check for updates: {e:#}")));
                wait = RETRY_AFTER;
                continue;
            }
        };
        set(Status::Downloading(0));
        let result = crate::update_linux::download(&release, &dir, |p| set(Status::Downloading(p)));
        match result {
            Ok(unpacked) => {
                let mut s = shared.lock().unwrap();
                s.status = Status::Ready(release.version.clone());
                s.notes = (!release.notes.is_empty()).then(|| release.notes.clone());
                s.ready = Some(unpacked);
                s.ready_version = Some(release.version.clone());
                ctx.request_repaint();
            }
            Err(e) => {
                log::warn!("update download failed: {e:#}");
                set(Status::Failed(format!("Couldn't download the update: {e:#}")));
                wait = RETRY_AFTER;
            }
        }
    }
}

/// The background thread on macOS: like [`run_linux`], with the release's app.
#[cfg(target_os = "macos")]
fn run_mac(app: std::path::PathBuf, shared: Arc<Mutex<Shared>>, check_now: mpsc::Receiver<()>, ctx: egui::Context, channel: crate::settings::UpdateChannel) {
    let set = |status: Status| {
        shared.lock().unwrap().status = status;
        ctx.request_repaint();
    };
    let mut wait = FIRST_CHECK_AFTER;
    let mut told = Told::default();
    loop {
        let asked = match check_now.recv_timeout(wait) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        wait = CHECK_EVERY;
        {
            let s = shared.lock().unwrap();
            if (!asked && !s.auto) || s.ready.is_some() {
                continue;
            }
        }
        if let Some(path) = crate::update_mac::blocker(&app) {
            set(Status::Failed(format!("Can't update here: {} isn't yours to write to", path.display())));
            continue;
        }
        set(Status::Checking);
        shared.lock().unwrap().notes = None;
        let current = env!("CARGO_PKG_VERSION");
        let release = match crate::update_mac::check(current, channel) {
            Ok(Some(r)) => {
                log::info!("update check: {} is out, downloading it", r.version);
                r
            }
            Ok(None) => {
                told.now(format!("up to date ({current})"), false);
                set(Status::UpToDate);
                continue;
            }
            Err(e) => {
                told.now(format!("failed: {e:#}"), true);
                set(Status::Failed(format!("Couldn't check for updates: {e:#}")));
                wait = RETRY_AFTER;
                continue;
            }
        };
        set(Status::Downloading(0));
        match crate::update_mac::download(&release, &app, |p| set(Status::Downloading(p))) {
            Ok(ready) => {
                let mut s = shared.lock().unwrap();
                s.status = Status::Ready(release.version.clone());
                s.notes = (!release.notes.is_empty()).then(|| release.notes.clone());
                s.ready = Some(ready);
                s.ready_version = Some(release.version.clone());
                ctx.request_repaint();
            }
            Err(e) => {
                log::warn!("update download failed: {e:#}");
                set(Status::Failed(format!("Couldn't download the update: {e:#}")));
                wait = RETRY_AFTER;
            }
        }
    }
}

/// What the update checks found, told in the log when it's unlike what the
/// one before found: a check every so often, a failed one tried again every
/// few minutes, said each time, filled a long session's log (one for every
/// two minutes GitHub answered 403 for an hour, in issue #127's).
#[derive(Default)]
struct Told(capture::logging::Changes<String>);

impl Told {
    #[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]
    fn now(&mut self, found: String, failed: bool) {
        use capture::logging::Change;
        let level = if failed { log::Level::Warn } else { log::Level::Info };
        match self.0.now(found.clone()) {
            Change::Same => {}
            Change::First => log::log!(level, "update check: {found}"),
            Change::From(was, before) => log::log!(level, "update check: {found} (before this: {was}, {before})"),
        }
    }
}
