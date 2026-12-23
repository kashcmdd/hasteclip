//! NitroClip licensing (OpelaAuth): the whole app stays behind a license gate
//! until a key for the `nitroclip` product is verified against
//! `opela.nitrocmd.app`.
//!
//! License keys and session tokens are never logged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::license_client::{
    Failure, clear_verified, connect_and_auth, has_verification_stamp, load_key, offline_grace_remaining, record_lease, store_key,
    verification_info,
};
use crate::theme::{self, W};
use crate::ui_kit::{self, Btn};

const HEARTBEAT_EVERY: Duration = Duration::from_secs(20);

/// What the gate is doing right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Checking,
    Active {
        #[allow(dead_code)]
        expires_at: String,
    },
    Locked { error: Option<String> },
}

/// Snapshot of license state for the Settings pane.
#[derive(Clone, Debug)]
pub(crate) struct Status {
    pub has_key: bool,
    pub phase: Phase,
    pub expires_at: Option<String>,
    pub verified_at: Option<u64>,
    pub grace_remaining: Option<Duration>,
}

/// The app's license gate: persistent key, background verification and
/// heartbeat, and the lock screen shown until the key is accepted.
pub struct License {
    state: Arc<Mutex<Phase>>,
    key: String,
    input: String,
    stop: Option<Arc<AtomicBool>>,
}

/// Whether a license key was saved (so an auto-start can open the window
/// instead of hiding in the tray while the key is checked).
pub fn has_saved_key() -> bool {
    load_key().is_some_and(|k| !k.trim().is_empty())
}

impl License {
    /// Load a saved key (if any) and start verifying it in the background.
    pub fn new(ctx: &egui::Context) -> Self {
        // Dev aid (debug builds only): HASTECLIP_SKIP_LICENSE=1 opens the UI
        // without a key, for layout screenshots and visual checks.
        #[cfg(debug_assertions)]
        if std::env::var_os("HASTECLIP_SKIP_LICENSE").is_some() {
            return Self {
                state: Arc::new(Mutex::new(Phase::Active { expires_at: "Lifetime".into() })),
                key: String::new(),
                input: String::new(),
                stop: None,
            };
        }
        let key = load_key().unwrap_or_default();
        let phase = if key.is_empty() {
            Phase::Locked { error: None }
        } else if offline_grace_remaining(&key).is_some() {
            // Offline at launch: a recently verified key may start at once;
            // the worker still checks in and locks on a terminal refusal.
            Phase::Active { expires_at: String::new() }
        } else {
            Phase::Checking
        };
        let mut lic = Self {
            state: Arc::new(Mutex::new(phase)),
            input: key.clone(),
            key,
            stop: None,
        };
        if !lic.key.is_empty() {
            lic.start(ctx);
        }
        lic
    }

    pub fn active(&self) -> bool {
        matches!(&*self.state.lock().unwrap(), Phase::Active { .. })
    }

    pub fn phase(&self) -> Phase {
        self.state.lock().unwrap().clone()
    }

    /// Try the saved key again now (server check / refresh offline grace).
    pub fn retry_now(&mut self, ctx: &egui::Context) {
        if !self.key.trim().is_empty() {
            self.start(ctx);
        }
    }

    /// The saved key's current status, for Settings → About.
    pub(crate) fn status(&self) -> Status {
        let phase = self.phase();
        let info = (!self.key.trim().is_empty()).then(|| verification_info(&self.key)).flatten();
        let active_expiry = match &phase {
            Phase::Active { expires_at } if !expires_at.trim().is_empty() => Some(expires_at.clone()),
            _ => None,
        };
        Status {
            has_key: !self.key.trim().is_empty(),
            expires_at: active_expiry.or_else(|| info.as_ref().and_then(|i| i.expires_at.clone())),
            verified_at: info.as_ref().map(|i| i.verified_at),
            grace_remaining: info.as_ref().and_then(|i| i.grace_remaining),
            phase,
        }
    }

    fn stop_worker(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        self.stop_worker();
        let key = self.key.trim().to_owned();
        if key.is_empty() {
            return;
        }
        *self.state.lock().unwrap() = Phase::Checking;
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        let state = self.state.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || worker(key, stop, state, ctx));
    }

    pub fn submit(&mut self, ctx: &egui::Context) {
        let key = self.input.trim().to_owned();
        if key.is_empty() {
            return;
        }
        self.key = key;
        self.start(ctx);
    }

    /// Draw the full-window lock screen while the license is not active.
    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let phase = self.phase();
        let p = theme::pal(ui);
        let screen = ui.max_rect();
        ui.painter().rect_filled(screen, 0, p.base);
        // A quiet Nitro Night Chart glow behind the card.
        let glow = egui::Rect::from_center_size(screen.center(), egui::vec2(620.0, 360.0));
        ui.painter().rect_filled(glow, 28.0, p.raise);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(egui::Rect::from_center_size(screen.center(), egui::vec2(500.0, 330.0))),
            |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    ui.label(theme::text("NitroClip", 30.0, W::Semibold).color(p.text));
                    ui.add_space(4.0);
                    ui.label(theme::text("License required", 14.0, W::Medium).color(p.primary));
                    ui.add_space(10.0);
                    ui.add(
                        egui::Label::new(
                            theme::text(
                                "Enter a NitroClip license key to unlock the app. The key is bound to this PC and checked against opela.nitrocmd.app.",
                                13.0,
                                W::Regular,
                            )
                            .color(p.text2),
                        )
                        .wrap(),
                    );
                    ui.add_space(16.0);
                    match &phase {
                        Phase::Checking => {
                            ui.label(theme::text("Checking your license…", 13.5, W::Medium).color(p.text));
                            ui.add_space(8.0);
                            ui.add(egui::Spinner::new().size(22.0));
                            ui.add_space(12.0);
                            if Btn::normal("Cancel").small().show(ui).clicked() {
                                self.stop_worker();
                                *self.state.lock().unwrap() = Phase::Locked { error: None };
                            }
                        }
                        Phase::Active { .. } => {}
                        Phase::Locked { error } => {
                            let w = 360.0;
                            let out = ui.allocate_ui(egui::vec2(w, ui_kit::CONTROL_H), |ui| {
                                ui_kit::text_field(ui, &mut self.input, "XXXX-XXXX-XXXX-XXXX")
                            });
                            let entered = out.inner.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if let Some(err) = error {
                                ui.add_space(8.0);
                                ui.add(egui::Label::new(theme::text(err, 12.5, W::Regular).color(p.danger)).wrap());
                            }
                            ui.add_space(12.0);
                            if Btn::primary("Activate license").min_width(180.0).show(ui).clicked() || entered {
                                self.submit(ctx);
                            }
                            ui.add_space(10.0);
                            ui.label(
                                theme::text("Lost your key or need to reset this device? Open opela.nitrocmd.app.", 11.5, W::Regular).color(p.text3),
                            );
                        }
                    }
                });
            },
        );
    }
}

impl Drop for License {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

// ---------------------------------------------------------------------------
// Background verification + heartbeat
// ---------------------------------------------------------------------------

fn worker(key: String, stop: Arc<AtomicBool>, state: Arc<Mutex<Phase>>, ctx: egui::Context) {
    let set = |phase: Phase, state: &Arc<Mutex<Phase>>, ctx: &egui::Context| {
        if !stop.load(Ordering::Relaxed) {
            *state.lock().unwrap() = phase;
            ctx.request_repaint();
        }
    };
    let grace_start = offline_grace_remaining(&key).is_some();
    let expired_stamp = has_verification_stamp(&key) && !grace_start;
    let grace = grace_start;
    if grace {
        set(Phase::Active { expires_at: String::new() }, &state, &ctx);
    }
    // Offline at launch shouldn't lock the app while a recently verified key
    // still has offline grace, or while a first check is retrying. Only a
    // real terminal refusal (invalid key, device limit, revoked, expired…)
    // locks; unknown/gateway/rate-limit errors stay transient.
    let mut attempt = 0usize;
    let mut conn = loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match connect_and_auth(&key) {
            Ok(v) => {
                save_lease(&v.1);
                break v;
            }
            Err(Failure::Remote(msg)) => {
                clear_verified();
                set(Phase::Locked { error: Some(friendly_error(&msg)) }, &state, &ctx);
                return;
            }
            Err(Failure::Transport(err)) => {
                log::debug!("license: couldn't reach server ({err}); retrying");
                if grace {
                    // Keep running offline and keep trying in the background.
                    if !sleep_interruptible(&stop, Duration::from_secs(30)) {
                        return;
                    }
                } else if expired_stamp {
                    set(
                        Phase::Locked {
                            error: Some("Couldn't reach the license server and the 7-day offline grace has ended. Connect to the internet and press Activate license.".into()),
                        },
                        &state,
                        &ctx,
                    );
                    return;
                } else {
                    let wait = [2u64, 4, 8, 15, 30][attempt.min(4)];
                    attempt += 1;
                    if !sleep_interruptible(&stop, Duration::from_secs(wait)) {
                        return;
                    }
                }
            }
        }
    };
    if stop.load(Ordering::Relaxed) {
        return;
    }
    if let Err(err) = store_key(&key) {
        log::warn!("license: couldn't save the key: {err}");
    }
    let mut expires_at = conn.1.expires_at.clone();
    let mut latest_lease = conn.1.lease.clone();
    let mut last_refresh = Instant::now();
    set(Phase::Active { expires_at: expires_at.clone() }, &state, &ctx);

    loop {
        if !sleep_interruptible(&stop, HEARTBEAT_EVERY) || stop.load(Ordering::Relaxed) {
            return;
        }
        let failed = match conn.0.heartbeat() {
            Ok(()) => None,
            Err(e) => Some(e),
        };
        let Some(failure) = failed else {
            if last_refresh.elapsed() >= Duration::from_secs(3600) {
                if let Some(lease) = &latest_lease {
                    if lease.effective_expiry() > offline_now() {
                        if let Err(err) = record_lease(lease) {
                            log::debug!("license: couldn't refresh offline lease: {err}");
                        }
                    }
                }
                last_refresh = Instant::now();
            }
            continue;
        };
        // A heartbeat can fail because the laptop slept past the 180 s
        // session TTL, the connection dropped, a rate limit hit, or the
        // Wi-Fi blipped. The saved key is still valid, so authenticate it
        // again on a fresh connection instead of locking the user out every
        // time they wake the computer. Revoked/invalid keys still fail
        // authentication and lock with the server's reason.
        log::debug!("license: heartbeat failed ({failure}); renewing session");
        match connect_and_auth(&key) {
            Ok(v) => {
                conn = v;
                expires_at = conn.1.expires_at.clone();
                latest_lease = conn.1.lease.clone();
                save_lease(&conn.1);
                last_refresh = Instant::now();
                set(Phase::Active { expires_at: expires_at.clone() }, &state, &ctx);
                log::info!("license: session renewed");
            }
            Err(Failure::Transport(err)) => {
                if offline_grace_remaining(&key).is_some() {
                    // Offline, rate-limited or still waking from sleep: keep
                    // the last verified state and try again on the next
                    // heartbeat while the offline grace lasts.
                    log::debug!("license: renewal couldn't reach the server yet: {err}");
                    set(Phase::Active { expires_at: expires_at.clone() }, &state, &ctx);
                } else {
                    set(
                        Phase::Locked {
                            error: Some("Couldn't reach the license server and the 7-day offline grace has ended. Connect to the internet and press Activate license.".into()),
                        },
                        &state,
                        &ctx,
                    );
                    return;
                }
            }
            Err(Failure::Remote(msg)) => {
                clear_verified();
                set(Phase::Locked { error: Some(friendly_error(&msg)) }, &state, &ctx);
                return;
            }
        }
    }
}

fn save_lease(info: &crate::license_client::AuthInfo) {
    if let Some(lease) = &info.lease {
        if let Err(err) = record_lease(lease) {
            log::warn!("license: couldn't save the offline lease: {err}");
        }
    } else {
        log::warn!("license: server reply had no signed offline lease; offline grace needs server deployment");
    }
}

fn offline_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sleep_interruptible(stop: &AtomicBool, dur: Duration) -> bool {
    let mut left = dur;
    while left > Duration::ZERO {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let step = left.min(Duration::from_millis(500));
        std::thread::sleep(step);
        left = left.saturating_sub(step);
    }
    !stop.load(Ordering::Relaxed)
}

fn friendly_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("invalid license key") || lower.contains("license key is required") || lower.contains("license key contains invalid") {
        "That license key isn't valid for NitroClip.".into()
    } else if lower.contains("device_limit") {
        "This key is already bound to another PC's device limit. Reset its devices in the Opela panel first.".into()
    } else if lower.contains("device_mismatch") || lower.contains("does not match key binding") {
        "This key is bound to a different PC. Reset its devices in the Opela panel first.".into()
    } else if lower.contains("blacklisted") {
        "This PC or network is blocked from using NitroClip licenses.".into()
    } else if lower.contains("revoked") || lower.contains("suspended") || lower.contains("expired") {
        format!("License unavailable: {err}")
    } else if lower.contains("failed to connect")
        || lower.contains("connection")
        || lower.contains("dns")
        || lower.contains("timed out")
        || lower.contains("tcp")
        || lower.contains("websocket")
    {
        "Couldn't reach the license server. Check your internet connection and try again.".into()
    } else {
        err.to_owned()
    }
}

