//! Authenticated release metadata. Releases publish a JSON manifest listing
//! every update asset's SHA-256, signed by the fork's Ed25519 release key.
//! Updates follow signed channel pointers on `nitrocmd.app` that carry the
//! same manifest format and naming the release each channel currently offers;
//! updaters verify the signature with the public keys built into the app
//! before trusting a download version/checksum/feed entry.
//!
//! Two public keys are trusted at once so the release key can be rotated:
//! a manifest is accepted if either the current or the next key signed it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::Digest as _;

/// Current release key. The matching private key stays off the repo.
pub const PUBLIC_KEY_HEX: &str = "f5e0a3f070fc0ffe292cd3cc23ab089a243afe80d57e9a5ef4cbe9634d574e48";
/// Next release key, accepted ahead of a rotation.
pub const NEXT_PUBLIC_KEY_HEX: &str = "f59af384760a056a40b95f87dbf59f7392808cde36f1aa0b68b3c99268af75ce";
/// Keys that may sign a release manifest.
const TRUSTED_KEYS: [&str; 2] = [PUBLIC_KEY_HEX, NEXT_PUBLIC_KEY_HEX];
pub const MANIFEST_ASSET: &str = "NitroClip-release.json";
pub const SIGNATURE_ASSET: &str = "NitroClip-release.json.sig";
/// The release repository whose GitHub releases hold the download assets.
pub const REPO_SLUG: &str = "kashcmdd/hasteclip";
/// Signed channel pointers on the public site (Cloudflare Pages).
pub const POINTERS_BASE: &str = "https://nitrocmd.app/updates";

fn default_channel() -> String {
    "stable".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: String,
    /// Signed UTC timestamp (RFC 3339) of when the manifest was made.
    pub created_at: String,
    /// "stable" or "beta"; older manifests without it are stable.
    #[serde(default = "default_channel")]
    pub channel: String,
    pub assets: BTreeMap<String, String>,
    /// Monotonic channel-pointer sequence number. Pointer files carry >= 1;
    /// legacy release manifests (and GitHub fallback) have 0.
    #[serde(default)]
    pub seq: u64,
    /// When a channel pointer stops being trusted (RFC 3339). Required on
    /// pointer files; absent on legacy release manifests.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// Versions explicitly revoked by the channel owner. A client on one of
    /// these installs the pointer's version even when it is older (rollback).
    #[serde(default)]
    pub revoked: Vec<String>,
    /// Signed byte sizes of the release assets (optional on older manifests).
    #[serde(default)]
    pub sizes: BTreeMap<String, u64>,
    /// Signed release notes shown in the update prompt (optional).
    #[serde(default)]
    pub notes: String,
    /// Percentage (1–100) of installs a channel pointer rolls out to. Signed
    /// pointers may lower it; release manifests and older pointers default to
    /// 100 (everyone).
    #[serde(default = "default_rollout")]
    pub rollout: u8,
}

fn default_rollout() -> u8 {
    100
}

fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.chunks(2) {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    Some(out)
}

/// Why a release manifest wasn't accepted. A bad signature must refuse the
/// update outright; a missing/malformed asset or manifest is an older or
/// broken release that can be skipped.
#[derive(Debug, Clone)]
pub enum SignError {
    InvalidSignature(String),
    Invalid(String),
    /// A signed pointer was validly signed but has expired.
    Expired(String),
    /// A signed pointer's seq went backwards (replay).
    Replayed(String),
    /// The server has no pointer at that path (404).
    NotFound,
    /// Couldn't fetch the manifest/signature (network or server error):
    /// retry/report it instead of treating the release as an old one.
    Transport(String),
}

impl SignError {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_invalid_signature(&self) -> bool {
        matches!(self, SignError::InvalidSignature(_))
    }

    /// A malformed/missing manifest from an old release may be skipped; a
    /// bad signature is refused and a network failure is retried.
    pub fn is_skippable(&self) -> bool {
        matches!(self, SignError::Invalid(_))
    }

    /// A missing pointer or a network failure may fall back to the signed
    /// GitHub release list. Invalid, expired or replayed pointers never do.
    pub fn is_fallback(&self) -> bool {
        matches!(self, SignError::NotFound | SignError::Transport(_))
    }
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignError::InvalidSignature(m) | SignError::Invalid(m) | SignError::Expired(m) | SignError::Replayed(m) | SignError::Transport(m) => f.write_str(m),
            SignError::NotFound => f.write_str("the update pointer wasn't found"),
        }
    }
}

impl std::error::Error for SignError {}

fn invalid(msg: impl Into<String>) -> SignError {
    SignError::Invalid(msg.into())
}

fn bad_signature(msg: impl Into<String>) -> SignError {
    SignError::InvalidSignature(msg.into())
}

fn transport(msg: impl Into<String>) -> SignError {
    SignError::Transport(msg.into())
}

/// Decode a detached signature: raw 64 bytes from `openssl pkeyutl`, or hex.
fn signature_bytes(signature: &[u8]) -> Result<Vec<u8>, SignError> {
    let sig = if signature.len() == 64 {
        signature.to_vec()
    } else {
        let text = std::str::from_utf8(signature).map_err(|_| bad_signature("release signature isn't valid text"))?;
        hex_bytes(text).ok_or_else(|| bad_signature("release signature is malformed"))?
    };
    if sig.len() != 64 {
        return Err(bad_signature("release signature has the wrong length"));
    }
    Ok(sig)
}

fn verify_signature(manifest_bytes: &[u8], signature: &[u8], public_key_hex: &str) -> Result<(), SignError> {
    let sig = signature_bytes(signature)?;
    let key = hex_bytes(public_key_hex).ok_or_else(|| invalid("built-in update key is malformed"))?;
    if key.len() != 32 {
        return Err(invalid("built-in update key has the wrong length"));
    }
    let verifier = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key);
    verifier.verify(manifest_bytes, &sig).map_err(|_| bad_signature("release manifest signature is invalid"))
}

fn parse_manifest(manifest_bytes: &[u8]) -> Result<Manifest, SignError> {
    let manifest: Manifest = serde_json::from_slice(manifest_bytes).map_err(|e| invalid(format!("release manifest is malformed: {e}")))?;
    if manifest.version.trim().is_empty() || manifest.assets.is_empty() {
        return Err(invalid("release manifest is incomplete"));
    }
    if manifest.created_at.trim().is_empty() {
        return Err(invalid("release manifest has no signed timestamp"));
    }
    chrono::DateTime::parse_from_rfc3339(&manifest.created_at).map_err(|_| invalid("release manifest's timestamp is malformed"))?;
    if !matches!(manifest.channel.as_str(), "stable" | "beta") {
        return Err(invalid("release manifest's channel is unknown"));
    }
    if let Some(expires) = manifest.expires_at.as_deref() {
        let exp = chrono::DateTime::parse_from_rfc3339(expires).map_err(|_| invalid("release manifest's expiry is malformed"))?;
        let created = chrono::DateTime::parse_from_rfc3339(&manifest.created_at).map_err(|_| invalid("release manifest's timestamp is malformed"))?;
        if exp <= created {
            return Err(invalid("release manifest's expiry isn't after its creation"));
        }
    }
    for version in &manifest.revoked {
        if !valid_version(version) {
            return Err(invalid("release manifest has an invalid revoked version"));
        }
    }
    if !(1..=100).contains(&manifest.rollout) {
        return Err(invalid("release manifest's rollout percentage is out of range"));
    }
    for (name, size) in &manifest.sizes {
        if !manifest.assets.contains_key(name) {
            return Err(invalid(format!("release manifest lists a size for unknown asset {name}")));
        }
        if *size == 0 {
            return Err(invalid(format!("release manifest lists an empty size for {name}")));
        }
    }
    if manifest.notes.len() > 32 * 1024 {
        return Err(invalid("release manifest's release notes are too long"));
    }
    Ok(manifest)
}

/// Verify a manifest against one public key (hex). For tests and rotation.
#[allow(dead_code)]
pub(crate) fn verify_with_key(manifest_bytes: &[u8], signature: &[u8], public_key_hex: &str) -> Result<Manifest, SignError> {
    verify_signature(manifest_bytes, signature, public_key_hex)?;
    parse_manifest(manifest_bytes)
}

/// Verify a manifest against any of `keys` (hex). At least one must match.
pub(crate) fn verify_with_keys(manifest_bytes: &[u8], signature: &[u8], keys: &[&str]) -> Result<Manifest, SignError> {
    let sig = signature_bytes(signature)?;
    let mut matched = false;
    for key_hex in keys {
        if verify_signature(manifest_bytes, &sig, key_hex).is_ok() {
            matched = true;
            break;
        }
    }
    if !matched {
        return Err(bad_signature("release manifest signature is invalid"));
    }
    parse_manifest(manifest_bytes)
}

/// Verify a release manifest with the app's built-in current/next keys.
pub fn verify(manifest_bytes: &[u8], signature: &[u8]) -> Result<Manifest, SignError> {
    verify_with_keys(manifest_bytes, signature, &TRUSTED_KEYS)
}

fn check_version(manifest: &Manifest, tag_version: &str) -> Result<(), SignError> {
    if manifest.version != tag_version {
        return Err(invalid(format!("release manifest is for {} but the release is v{tag_version}", manifest.version)));
    }
    Ok(())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into()
}

enum Fetched {
    Body { bytes: Vec<u8>, etag: Option<String> },
    NotModified { etag: Option<String> },
}

fn get_fetched(url: &str, etag: Option<&str>) -> Result<Fetched, SignError> {
    let mut request = agent().get(url).header("User-Agent", "NitroClip-updater");
    if let Some(etag) = etag {
        request = request.header("If-None-Match", etag);
    }
    let mut res = request.call().map_err(|e| transport(format!("couldn't fetch {url}: {e}")))?;
    let status = res.status().as_u16();
    if status == 304 {
        let etag = res.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned).or_else(|| etag.map(str::to_owned));
        return Ok(Fetched::NotModified { etag });
    }
    if status == 404 {
        return Err(SignError::NotFound);
    }
    if !res.status().is_success() {
        return Err(transport(format!("{url} answered {}", res.status())));
    }
    let etag = res.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let bytes = res
        .body_mut()
        .with_config()
        .limit(4 << 20)
        .read_to_vec()
        .map_err(|e| transport(format!("couldn't read {url}: {e}")))?;
    Ok(Fetched::Body { bytes, etag })
}

pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    match get_fetched(url, None).map_err(|e| e.to_string())? {
        Fetched::Body { bytes, .. } => Ok(bytes),
        Fetched::NotModified { .. } => Err(format!("{url} answered 304 without a cached body")),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PointerCache {
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    manifest: Option<String>,
    #[serde(default)]
    signature: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct UpdateState {
    #[serde(default)]
    pointers: BTreeMap<String, PointerCache>,
    /// Stable random id for rollout bucketing (never sent anywhere). Created
    /// once and persisted; never regenerated on every check.
    #[serde(default)]
    install_id: String,
    /// A version the user asked to skip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skipped_version: Option<String>,
    /// Last version that ran through the health window without crashing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_healthy_version: Option<String>,
    /// A newly installed version waiting to prove it starts cleanly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_health: Option<PendingHealth>,
    /// Versions that crashed on first launch and shouldn't be offered again
    /// until they expire or the user asks to try them again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bad_versions: Vec<String>,
    /// Unix seconds after which each bad version is forgotten.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bad_until: BTreeMap<String, i64>,
    /// Previous version to restore after a bad update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rollback_to: Option<String>,
}

/// How long a version that crashed on launch stays in `bad_versions` unless
/// the user clears it with "Try this version again".
const BAD_VERSION_DAYS: i64 = 7;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingHealth {
    version: String,
    previous: Option<String>,
    /// Whether this version has already been given a launch to become healthy.
    launched: bool,
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

fn state_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn state_path() -> PathBuf {
    if let Some(path) = std::env::var_os("NITROCLIP_UPDATE_STATE") {
        return PathBuf::from(path);
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("nitroclip").join("update-state.json")
}

fn state_backup_path() -> PathBuf {
    let path = state_path();
    path.with_file_name(format!("{}.bak", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// A separate high-water sequence file, kept in the local data directory when
/// the state itself is in the roaming config directory, so a lost or corrupt
/// state file can't discard the anti-replay floor.
fn seq_floor_path() -> PathBuf {
    if let Some(path) = std::env::var_os("NITROCLIP_UPDATE_STATE") {
        return PathBuf::from(path).with_extension("seq.json");
    }
    #[cfg(target_os = "macos")]
    let base = dirs::data_local_dir().or_else(dirs::config_dir);
    #[cfg(not(target_os = "macos"))]
    let base = dirs::data_local_dir().or_else(dirs::config_dir);
    base.unwrap_or_else(|| PathBuf::from(".")).join("nitroclip").join("update-seq.json")
}

fn write_atomic(path: &Path, bytes: &[u8]) {
    use std::io::Write as _;
    let Some(parent) = path.parent() else { return };
    let _ = std::fs::create_dir_all(parent);
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .is_ok();
    if ok && std::fs::rename(&tmp, path).is_ok() {
        return;
    }
    let _ = std::fs::remove_file(&tmp);
}

fn load_seq_floor() -> BTreeMap<String, u64> {
    std::fs::read(seq_floor_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_seq_floor(state: &UpdateState) {
    let mut floor = load_seq_floor();
    let mut changed = false;
    for (name, cache) in &state.pointers {
        let entry = floor.entry(name.clone()).or_default();
        if cache.seq > *entry {
            *entry = cache.seq;
            changed = true;
        }
    }
    if changed
        && let Ok(bytes) = serde_json::to_vec(&floor)
    {
        write_atomic(&seq_floor_path(), &bytes);
    }
}

fn normalize_state(state: &mut UpdateState) {
    let now = now_unix();
    for version in &state.bad_versions {
        state.bad_until.entry(version.clone()).or_insert(now + BAD_VERSION_DAYS * 86_400);
    }
}

fn recover_state(primary: Option<&[u8]>, backup: Option<&[u8]>, floor: BTreeMap<String, u64>) -> UpdateState {
    let mut state: Option<UpdateState> = primary.and_then(|b| match serde_json::from_slice(b) {
        Ok(s) => Some(s),
        Err(e) => {
            log::warn!("update: update-state.json is unreadable ({e}); trying its backup");
            None
        }
    });
    if state.is_none() {
        state = backup.and_then(|b| match serde_json::from_slice(b) {
            Ok(s) => Some(s),
            Err(e) => {
                log::warn!("update: update-state backup is unreadable too ({e}); keeping the sequence floor");
                None
            }
        });
    }
    let mut state = state.unwrap_or_default();
    for (name, seq) in floor {
        let cache = state.pointers.entry(name).or_default();
        cache.seq = cache.seq.max(seq);
    }
    normalize_state(&mut state);
    state
}

fn load_state_unlocked() -> UpdateState {
    let primary = std::fs::read(state_path()).ok();
    let backup = std::fs::read(state_backup_path()).ok();
    let before = primary.as_deref().and_then(|b| serde_json::from_slice::<UpdateState>(b).ok()).map(|s| s.bad_until.len());
    let state = recover_state(primary.as_deref(), backup.as_deref(), load_seq_floor());
    // Persist the expiry assigned to old bad_versions entries once, so they
    // don't restart a fresh 7-day window on every read.
    if before.is_some_and(|n| n < state.bad_until.len()) {
        save_state_unlocked(&state);
    }
    state
}

fn save_state_unlocked(state: &UpdateState) {
    let path = state_path();
    let Some(parent) = path.parent() else { return };
    let _ = std::fs::create_dir_all(parent);
    // Keep the previous valid state as a backup before replacing it.
    if let Ok(old) = std::fs::read(&path)
        && serde_json::from_slice::<UpdateState>(&old).is_ok()
    {
        write_atomic(&state_backup_path(), &old);
    }
    if let Ok(bytes) = serde_json::to_vec(state) {
        write_atomic(&path, &bytes);
        save_seq_floor(state);
    }
}

fn read_state() -> UpdateState {
    let _guard = state_lock().lock().unwrap_or_else(|e| e.into_inner());
    load_state_unlocked()
}

fn with_state<R>(f: impl FnOnce(&mut UpdateState) -> R) -> R {
    let _guard = state_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_state_unlocked();
    let result = f(&mut state);
    save_state_unlocked(&state);
    result
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn state_install_id(state: &mut UpdateState) -> String {
    if state.install_id.is_empty() {
        state.install_id = uuid::Uuid::new_v4().simple().to_string();
    }
    state.install_id.clone()
}

/// Deterministic rollout bucket (0–99) for an install id and pointer name.
pub fn rollout_bucket(install_id: &str, pointer: &str) -> u8 {
    let digest = sha2::Sha256::digest(format!("{install_id}:{pointer}").as_bytes());
    let n = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    (n % 100) as u8
}

/// A version the user chose to skip, if any.
pub fn skipped_version() -> Option<String> {
    read_state().skipped_version
}

/// Skip `version` until the user clears it or another version is offered.
pub fn skip_version(version: &str) {
    with_state(|state| state.skipped_version = Some(version.to_owned()));
}

pub fn unskip_version() {
    with_state(|state| state.skipped_version = None);
}

/// Record that `new_version` is about to replace `previous` at quit, so the
/// next launch can prove it stays healthy.
pub fn pending_update(new_version: &str, previous: &str) {
    with_state(|state| pending_update_in(state, new_version, previous));
}

fn pending_update_in(state: &mut UpdateState, new_version: &str, previous: &str) {
    state.pending_health = Some(PendingHealth {
        version: new_version.to_owned(),
        previous: (new_version != previous).then(|| previous.to_owned()),
        launched: false,
    });
}

fn prune_bad_versions(state: &mut UpdateState, now: i64) {
    let expired: Vec<String> = state
        .bad_until
        .iter()
        .filter(|(_, until)| **until <= now)
        .map(|(version, _)| version.clone())
        .collect();
    for version in &expired {
        state.bad_until.remove(version);
    }
    state.bad_versions.retain(|v| !expired.iter().any(|e| e == v));
}

fn bad_version_active(state: &UpdateState, version: &str) -> bool {
    if !state.bad_versions.iter().any(|v| v == version) {
        return false;
    }
    match state.bad_until.get(version) {
        Some(until) => *until > now_unix(),
        // State from before expiries existed: still active, and normalized to
        // an expiry on load.
        None => true,
    }
}

fn mark_bad_version(state: &mut UpdateState, version: &str) {
    if !state.bad_versions.iter().any(|v| v == version) {
        state.bad_versions.push(version.to_owned());
    }
    state.bad_until.insert(version.to_owned(), now_unix() + BAD_VERSION_DAYS * 86_400);
}

fn startup_health_event_in(state: &mut UpdateState, current: &str) -> (Option<String>, Option<&'static str>) {
    prune_bad_versions(state, now_unix());
    normalize_state(state);
    if let Some(pending) = state.pending_health.clone() {
        if pending.version == current {
            if pending.launched {
                // It launched once and never exited cleanly (no clean-exit
                // marker and no healthy mark): treat it as a real crash.
                mark_bad_version(state, &pending.version);
                state.pending_health = None;
                let target = pending
                    .previous
                    .filter(|p| p != &pending.version && !bad_version_active(state, p));
                state.rollback_to = target.clone();
                return (target, Some("launch_failed"));
            }
            let pending = state.pending_health.as_mut().expect("pending checked");
            pending.launched = true;
            return (None, Some("launch_started"));
        }
        // The version that was pending isn't the one running (the update
        // never applied, or another version took its place): drop the marker.
        state.pending_health = None;
    }
    if state.last_healthy_version.as_deref() != Some(current) && !bad_version_active(state, current) {
        let previous = state
            .last_healthy_version
            .clone()
            .filter(|v| v != current && !bad_version_active(state, v));
        state.pending_health = Some(PendingHealth { version: current.to_owned(), previous, launched: true });
        return (None, Some("launch_started"));
    }
    (None, None)
}

#[cfg(test)]
fn startup_health_in(state: &mut UpdateState, current: &str) -> Option<String> {
    startup_health_event_in(state, current).0
}

/// Call once at startup of `current`: returns the previous version to roll
/// back to when `current` crashed on its first launch, and the health event
/// to report when the user opted in.
pub fn startup_health_event(current: &str) -> (Option<String>, Option<&'static str>) {
    with_state(|state| startup_health_event_in(state, current))
}

fn mark_healthy_in(state: &mut UpdateState, current: &str) -> bool {
    prune_bad_versions(state, now_unix());
    if bad_version_active(state, current) {
        return false;
    }
    let matches_pending = state.pending_health.as_ref().is_some_and(|p| p.version == current);
    if matches_pending || state.last_healthy_version.as_deref() != Some(current) {
        state.pending_health = None;
        state.last_healthy_version = Some(current.to_owned());
        state.rollback_to = None;
        return true;
    }
    false
}

/// Like [`mark_healthy`], returning whether this completed the health window
/// (for an opt-in `healthy` report).
pub fn mark_healthy_event(current: &str) -> bool {
    with_state(|state| mark_healthy_in(state, current))
}

fn note_clean_exit_in(state: &mut UpdateState, current: &str) -> bool {
    prune_bad_versions(state, now_unix());
    if bad_version_active(state, current) {
        return false;
    }
    let matches_pending = state.pending_health.as_ref().is_some_and(|p| p.version == current);
    if matches_pending || state.last_healthy_version.as_deref() != Some(current) {
        state.pending_health = None;
        state.last_healthy_version = Some(current.to_owned());
        state.rollback_to = None;
        return true;
    }
    false
}

/// Called on every clean exit: a clean quit inside the health window counts as
/// healthy, so only real crashes blacklist a version.
pub fn note_clean_exit(current: &str) -> bool {
    with_state(|state| note_clean_exit_in(state, current))
}

/// Previous version to restore after a bad update, if a rollback is pending.
pub fn rollback_target() -> Option<String> {
    read_state().rollback_to
}

/// Versions currently refused because they crashed on first launch.
pub fn bad_versions_active() -> Vec<String> {
    let state = read_state();
    let mut versions: Vec<String> = state
        .bad_versions
        .iter()
        .filter(|v| bad_version_active(&state, v))
        .cloned()
        .collect();
    versions.sort();
    versions.dedup();
    versions
}

/// Let a blocked version be offered again ("Try this version again").
pub fn clear_bad_version(version: &str) {
    with_state(|state| {
        state.bad_versions.retain(|v| v != version);
        state.bad_until.remove(version);
        if state.rollback_to.as_deref() == Some(version) {
            state.rollback_to = None;
        }
    });
}

fn cached_pointer_locked(state: &UpdateState, name: &str) -> Option<(u64, Manifest)> {
    let cache = state.pointers.get(name)?;
    let manifest_bytes = cache.manifest.as_deref()?;
    let signature = cache.signature.as_deref().and_then(hex_bytes)?;
    let manifest = verify_with_keys(manifest_bytes.as_bytes(), &signature, &TRUSTED_KEYS).ok()?;
    Some((cache.seq, manifest))
}

/// Fetch and verify the signed manifest attached to a GitHub release JSON object.
pub fn from_github_release(release: &serde_json::Value) -> Result<Manifest, SignError> {
    let version = release["tag_name"].as_str().unwrap_or("").trim().trim_start_matches('v').to_owned();
    if version.is_empty() {
        return Err(invalid("GitHub release has no tag"));
    }
    let url = |name: &str| {
        release["assets"]
            .as_array()?
            .iter()
            .find(|a| a["name"].as_str() == Some(name))?["browser_download_url"]
            .as_str()
            .map(str::to_owned)
    };
    let manifest_url = url(MANIFEST_ASSET).ok_or_else(|| invalid(format!("release v{version} has no signed manifest")))?;
    let sig_url = url(SIGNATURE_ASSET).ok_or_else(|| invalid(format!("release v{version} has no manifest signature")))?;
    let manifest_bytes = get_bytes(&manifest_url).map_err(transport)?;
    let sig = get_bytes(&sig_url).map_err(transport)?;
    let manifest = verify(&manifest_bytes, &sig)?;
    check_version(&manifest, &version)?;
    Ok(manifest)
}

/// Whether a verified manifest belongs to the selected update channel.
pub fn allowed_channel(manifest: &Manifest, channel: crate::settings::UpdateChannel) -> bool {
    match channel {
        crate::settings::UpdateChannel::Stable => manifest.channel == "stable",
        crate::settings::UpdateChannel::Beta => matches!(manifest.channel.as_str(), "stable" | "beta"),
    }
}

/// The current platform key used in signed channel pointer file names.
#[cfg_attr(windows, allow(dead_code))]
pub fn current_platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    }
}

/// The signed channel pointer's file name (without extension). Windows uses
/// the original `stable`/`beta` files; Linux and macOS have platform pointers
/// so a Windows-only release can't hide their newest build.
pub fn pointer_name(channel: crate::settings::UpdateChannel, platform: &str) -> String {
    pointer_file(channel, platform)
}

fn pointer_file(channel: crate::settings::UpdateChannel, platform: &str) -> String {
    let base = match channel {
        crate::settings::UpdateChannel::Stable => "stable",
        crate::settings::UpdateChannel::Beta => "beta",
    };
    match platform {
        "linux" => format!("{base}-linux"),
        "macos" => format!("{base}-macos"),
        _ => base.to_owned(),
    }
}

/// Base URL for the signed channel pointers. `NITROCLIP_UPDATES_URL` is a
/// development/test override.
fn pointers_base() -> String {
    std::env::var("NITROCLIP_UPDATES_URL").unwrap_or_else(|_| POINTERS_BASE.to_owned()).trim_end_matches('/').to_owned()
}

/// A safe version string for the signed pointer: it becomes part of a URL and
/// a GitHub tag (`v{version}`), so only version characters are allowed.
fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && version.as_bytes().first().is_some_and(|b| b.is_ascii_alphanumeric())
}

/// The download URL for one asset of `version`'s GitHub release.
pub fn release_asset_url(version: &str, asset: &str) -> String {
    format!("https://github.com/{REPO_SLUG}/releases/download/v{version}/{asset}")
}

/// Verify a signed channel pointer against a channel at a given time:
/// either trusted key's signature over the manifest bytes, a valid version,
/// the channel the manifest is allowed for, a sequence number, and a future
/// expiry.
fn verify_pointer_with_keys_at(
    manifest_bytes: &[u8],
    signature: &[u8],
    channel: crate::settings::UpdateChannel,
    keys: &[&str],
    platform: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Manifest, SignError> {
    let manifest = verify_with_keys(manifest_bytes, signature, keys)?;
    if !valid_version(&manifest.version) {
        return Err(invalid("update channel pointer has an invalid version"));
    }
    if !allowed_channel(&manifest, channel) {
        return Err(invalid(format!(
            "the update channel pointer is for {} but this updater follows {}",
            manifest.channel,
            pointer_file(channel, platform)
        )));
    }
    if manifest.seq == 0 {
        return Err(invalid("update channel pointer has no sequence number"));
    }
    let Some(expires_at) = manifest.expires_at.as_deref() else {
        return Err(invalid("update channel pointer has no expiry"));
    };
    let expires = chrono::DateTime::parse_from_rfc3339(expires_at).map_err(|_| invalid("update channel pointer expiry is malformed"))?;
    if expires.with_timezone(&chrono::Utc) <= now {
        return Err(SignError::Expired(format!(
            "can't confirm updates are current: the signed update pointer expired at {expires_at}"
        )));
    }
    Ok(manifest)
}

#[cfg_attr(not(test), allow(dead_code))]
fn verify_pointer_with_keys(
    manifest_bytes: &[u8],
    signature: &[u8],
    channel: crate::settings::UpdateChannel,
    keys: &[&str],
) -> Result<Manifest, SignError> {
    verify_pointer_with_keys_at(manifest_bytes, signature, channel, keys, "windows", chrono::Utc::now())
}

/// Fetch and verify the signed pointer for `channel` and `platform`, using
/// an ETag/304 cache and remembering the highest sequence number so a stale
/// pointer can never be replayed. A valid but expired pointer is `Expired`
/// (the caller shows "can't confirm updates are current").
pub fn pointer_for_platform(channel: crate::settings::UpdateChannel, platform: &str) -> Result<Manifest, SignError> {
    let name = pointer_file(channel, platform);
    let base = pointers_base();
    // Only read the cache under the lock; the network call runs unlocked and
    // the fresh state is reloaded before saving its result, so concurrent
    // health/skip changes are never overwritten.
    let cached = {
        let _guard = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        load_state_unlocked().pointers.get(&name).cloned().unwrap_or_default()
    };
    let fetched = get_fetched(&format!("{base}/{name}.json"), cached.etag.as_deref())?;
    let (manifest_bytes, manifest_etag, signature) = match fetched {
        Fetched::NotModified { etag } => {
            let Some(manifest) = cached.manifest.clone() else {
                return Err(transport("the update server answered 304 but no pointer is cached"));
            };
            let Some(signature) = cached.signature.as_deref().and_then(hex_bytes) else {
                return Err(transport("the update server answered 304 but no signature is cached"));
            };
            (manifest.into_bytes(), etag.or(cached.etag.clone()), signature)
        }
        Fetched::Body { bytes, etag } => {
            let signature = match get_fetched(&format!("{base}/{name}.json.sig"), None)? {
                Fetched::Body { bytes, .. } => bytes,
                Fetched::NotModified { .. } => return Err(transport("unexpected 304 for update pointer signature")),
            };
            (bytes, etag, signature)
        }
    };
    let manifest = verify_pointer_with_keys_at(
        &manifest_bytes,
        &signature,
        channel,
        &TRUSTED_KEYS,
        platform,
        chrono::Utc::now(),
    )?;
    let _guard = state_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_state_unlocked();
    let latest = state.pointers.get(&name).cloned().unwrap_or_default();
    let floor = latest.seq.max(cached.seq);
    if manifest.seq < floor {
        return Err(SignError::Replayed(format!(
            "the update channel pointer went backwards (sequence {} after {})",
            manifest.seq, floor
        )));
    }
    let etag = manifest_etag.or(latest.etag);
    state.pointers.insert(
        name,
        PointerCache {
            seq: manifest.seq.max(floor),
            etag,
            manifest: String::from_utf8(manifest_bytes).ok(),
            signature: Some(hex_encode(&signature)),
        },
    );
    save_state_unlocked(&state);
    Ok(manifest)
}


/// Sort GitHub releases newest first by publication time, as Velopack's
/// GithubSource does. GitHub's list puts the latest stable release before a
/// newer prerelease, which made a Beta check pick the older signed manifest.
pub(crate) fn newest_first(releases: &mut [serde_json::Value]) {
    let time = |r: &serde_json::Value| {
        r["published_at"].as_str().or_else(|| r["created_at"].as_str()).unwrap_or("").to_owned()
    };
    releases.sort_by_key(|r| std::cmp::Reverse(time(r)));
}

/// Constraints carried over from the last verified signed pointer when the
/// pointer endpoint is unavailable and we fall back to GitHub's release list.
#[derive(Debug, Clone, Default)]
struct FallbackPolicy {
    revoked: Vec<String>,
    seq_floor: u64,
    rollout: Option<u8>,
    cached_version: Option<String>,
}

/// Apply the cached pointer's revoked list, rollout, version floor and signed
/// sequence floor to a fallback release manifest. None means this release
/// must not be offered (e.g. it is revoked or older than the cached pointer).
fn apply_fallback_policy(mut manifest: Manifest, policy: &FallbackPolicy) -> Option<Manifest> {
    let mut revoked = policy.revoked.clone();
    revoked.extend(manifest.revoked.iter().cloned());
    revoked.sort();
    revoked.dedup();
    if revoked.iter().any(|v| v == &manifest.version) {
        return None;
    }
    if let Some(min) = policy.cached_version.as_deref()
        && compare_versions(&manifest.version, min) == std::cmp::Ordering::Less
    {
        return None;
    }
    manifest.revoked = revoked;
    manifest.seq = manifest.seq.max(policy.seq_floor);
    if let Some(rollout) = policy.rollout {
        manifest.rollout = manifest.rollout.min(rollout);
    }
    Some(manifest)
}

fn fallback_policy_for(name: &str) -> FallbackPolicy {
    let _guard = state_lock().lock().unwrap_or_else(|e| e.into_inner());
    let state = load_state_unlocked();
    let seq_floor = state.pointers.get(name).map(|c| c.seq).unwrap_or(0);
    match cached_pointer_locked(&state, name) {
        Some((_, manifest)) => FallbackPolicy {
            revoked: manifest.revoked.clone(),
            seq_floor: seq_floor.max(manifest.seq),
            rollout: Some(manifest.rollout),
            cached_version: Some(manifest.version),
        },
        None => FallbackPolicy { seq_floor, ..Default::default() },
    }
}

/// Verify the newest release eligible for `channel` (and optionally carrying
/// `required_asset`) from GitHub's release list. None when no eligible release
/// exists.
fn latest_for_asset_inner(
    repo: &str,
    channel: crate::settings::UpdateChannel,
    required_asset: Option<&str>,
    policy: Option<&FallbackPolicy>,
) -> Result<Option<Manifest>, SignError> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=30");
    let mut releases: Vec<serde_json::Value> = agent()
        .get(&url)
        .header("User-Agent", "NitroClip-updater")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| transport(format!("GitHub didn't answer: {e}")))?
        .body_mut()
        .read_json()
        .map_err(|e| transport(format!("GitHub's answer didn't make sense: {e}")))?;
    newest_first(&mut releases);
    for release in releases {
        if release["draft"].as_bool() == Some(true) {
            continue;
        }
        let prerelease = release["prerelease"].as_bool() == Some(true);
        if channel == crate::settings::UpdateChannel::Stable && prerelease {
            continue;
        }
        if let Some(asset) = required_asset {
            let has_asset = release["assets"]
                .as_array()
                .is_some_and(|assets| assets.iter().any(|a| a["name"].as_str() == Some(asset)));
            if !has_asset {
                continue;
            }
        }
        let manifest = match from_github_release(&release) {
            Ok(manifest) => manifest,
            // Only an old/broken release is skipped. A bad signature is
            // refused, and a network failure is reported so we retry.
            Err(e) if e.is_skippable() => {
                log::debug!("nitro update: skipping release {}: {e}", release["tag_name"].as_str().unwrap_or("?"));
                continue;
            }
            Err(e) => return Err(e),
        };
        if allowed_channel(&manifest, channel) {
            let Some(manifest) = policy.map_or(Some(manifest.clone()), |policy| apply_fallback_policy(manifest, policy)) else {
                continue;
            };
            return Ok(Some(manifest));
        }
    }
    Ok(None)
}

/// Verify the newest release eligible for `channel` from GitHub's list.
/// Stable skips GitHub prereleases and beta manifests; beta accepts the newest
/// signed release whether stable or beta.
#[allow(dead_code)]
pub fn latest_for(repo: &str, channel: crate::settings::UpdateChannel) -> Result<Manifest, SignError> {
    latest_for_asset_inner(repo, channel, None, None)?.ok_or_else(|| invalid("No signed release was found for this update channel."))
}

/// The verified update manifest for `channel` on `platform`: the signed
/// channel pointer normally, or the signed GitHub release list (filtered for
/// `fallback_asset`) when the pointer is missing or unreachable. Invalid,
/// expired or replayed pointers are errors and never fall back.
pub fn channel_manifest_opt(
    channel: crate::settings::UpdateChannel,
    platform: &str,
    fallback_asset: &str,
) -> Result<Option<Manifest>, SignError> {
    match pointer_for_platform(channel, platform) {
        Ok(manifest) => Ok(Some(manifest)),
        Err(e) if e.is_fallback() => {
            log::debug!("nitro update: signed pointer unavailable ({e}); trying GitHub release list");
            let name = pointer_file(channel, platform);
            let policy = fallback_policy_for(&name);
            latest_for_asset_inner(REPO_SLUG, channel, Some(fallback_asset), Some(&policy))
        }
        Err(e) => Err(e),
    }
}

/// Compare version strings with SemVer precedence (`a` newer => Greater):
/// `0.11.0-nitro.80` is a prerelease of `0.11.0`, `rc.1` is after `beta.2`,
/// and numeric prerelease identifiers compare numerically (`nitro.80` after
/// `nitro.9`). Unparseable versions fall back to a segment comparison.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    if let (Ok(va), Ok(vb)) = (semver::Version::parse(a), semver::Version::parse(b)) {
        return va.cmp(&vb);
    }
    fn token(value: &str) -> Vec<Result<u64, String>> {
        value
            .split(['.', '-', '+'])
            .map(|part| part.parse::<u64>().map_err(|_| part.to_ascii_lowercase()))
            .collect()
    }
    token(a).cmp(&token(b))
}

/// Whether `a` is newer than `b`.
pub fn is_newer(a: &str, b: &str) -> bool {
    compare_versions(a, b) == std::cmp::Ordering::Greater
}

/// Whether an update should be installed for the current version, and why.
/// Newer versions update normally; an installed version listed in the signed
/// pointer's `revoked` list installs the pointer's version even if that is a
/// rollback. A pointer that itself names a revoked version, or revokes the
/// installed version without offering a replacement, is rejected.
pub fn update_due<'a>(manifest: &'a Manifest, current: &str) -> Result<Option<&'a str>, SignError> {
    let current_revoked = manifest.revoked.iter().any(|v| v == current);
    if manifest.revoked.iter().any(|v| v == &manifest.version) {
        return Err(invalid(format!("update pointer points to revoked version {}", manifest.version)));
    }
    if manifest.version == current {
        if current_revoked {
            return Err(invalid(format!(
                "installed version {current} was revoked; no replacement update pointer is published yet"
            )));
        }
        return Ok(None);
    }
    if current_revoked || is_newer(&manifest.version, current) {
        Ok(Some(&manifest.version))
    } else {
        Ok(None)
    }
}

/// Like [`update_due`], with local state: a skipped version is ignored, and a
/// version that crashed on launch is never offered again. Signed `rollout`
/// percentages are applied to normal newer updates; a revoked installed
/// version (a real rollback) and a pending crash-recovery ignore rollout.
pub fn update_due_state<'a>(
    manifest: &'a Manifest,
    current: &str,
    pointer: &str,
) -> Result<Option<&'a str>, SignError> {
    let _guard = state_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_state_unlocked();
    let needed_id = state.install_id.is_empty();
    let id = state_install_id(&mut state);
    if needed_id {
        save_state_unlocked(&state);
    }
    update_due_state_in(&state, &id, manifest, current, pointer)
}

fn update_due_state_in<'a>(
    state: &UpdateState,
    install_id: &str,
    manifest: &'a Manifest,
    current: &str,
    pointer: &str,
) -> Result<Option<&'a str>, SignError> {
    if bad_version_active(state, &manifest.version) {
        log::info!("update: refusing version {} because it crashed on first launch", manifest.version);
        return Ok(None);
    }
    if state.skipped_version.as_deref() == Some(manifest.version.as_str())
        && !manifest.revoked.iter().any(|v| v == current)
    {
        log::debug!("update: version {} is skipped by the user", manifest.version);
        return Ok(None);
    }
    let current_revoked = manifest.revoked.iter().any(|v| v == current);
    if !current_revoked && manifest.rollout < 100 && rollout_bucket(install_id, pointer) >= manifest.rollout {
        log::debug!("update: version {} is outside this install's rollout ({}%)", manifest.version, manifest.rollout);
        return Ok(None);
    }
    update_due(manifest, current)
}

/// Fetch the signed manifest for the specific version a bad-update rollback
/// targets. Returns `None` when no rollback is pending or it is already
/// running. Only the pinned release's own signed manifest is accepted.
pub fn recovery_manifest(current: &str) -> Result<Option<Manifest>, SignError> {
    let Some(target) = rollback_target() else { return Ok(None) };
    if target == current {
        return Ok(None);
    }
    if !valid_version(&target) {
        return Err(invalid("the rollback version in update state is malformed"));
    }
    let url = format!("https://api.github.com/repos/{REPO_SLUG}/releases/tags/v{target}");
    let release: serde_json::Value = agent()
        .get(&url)
        .header("User-Agent", "NitroClip-updater")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| transport(format!("GitHub didn't answer for rollback v{target}: {e}")))?
        .body_mut()
        .read_json()
        .map_err(|e| transport(format!("GitHub's rollback answer didn't make sense: {e}")))?;
    let manifest = from_github_release(&release)?;
    if manifest.version != target {
        return Err(invalid(format!(
            "rollback release v{target} carries a manifest for {}",
            manifest.version
        )));
    }
    Ok(Some(manifest))
}

/// Stable-channel release check (kept for callers that don't select a channel).
#[allow(dead_code)]
pub fn latest(repo: &str) -> Result<Manifest, SignError> {
    latest_for(repo, crate::settings::UpdateChannel::Stable)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn expected_sha<'a>(manifest: &'a Manifest, asset: &str) -> Result<&'a str, String> {
    manifest.assets.get(asset).map(String::as_str).ok_or_else(|| format!("release manifest doesn't list {asset}"))
}

/// The signed byte size of an asset, when the manifest carries it.
pub fn expected_size(manifest: &Manifest, asset: &str) -> Option<u64> {
    manifest.sizes.get(asset).copied()
}

#[allow(dead_code)]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use ring::signature::{Ed25519KeyPair, KeyPair as _};

    fn keypair() -> (Ed25519KeyPair, String) {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_hex: String = pair.public_key().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        (pair, pub_hex)
    }

    fn manifest(version: &str) -> Vec<u8> {
        serde_json::json!({
            "version": version,
            "created_at": "2026-12-23T12:00:00Z",
            "assets": {"NitroClip-win-Setup.exe": "00"}
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn built_in_keys_are_valid_and_distinct() {
        for key in super::TRUSTED_KEYS {
            assert_eq!(super::hex_bytes(key).unwrap().len(), 32, "{key}");
        }
        assert_ne!(super::PUBLIC_KEY_HEX, super::NEXT_PUBLIC_KEY_HEX);
    }

    #[test]
    fn accepts_valid_signature_raw_and_hex() {
        let (pair, pub_hex) = keypair();
        let bytes = manifest("1.2.3");
        let sig = pair.sign(&bytes);
        let parsed = super::verify_with_key(&bytes, sig.as_ref(), &pub_hex).unwrap();
        assert_eq!(parsed.version, "1.2.3");
        assert_eq!(parsed.created_at, "2026-12-23T12:00:00Z");
        let hex_sig: String = sig.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        assert!(super::verify_with_key(&bytes, hex_sig.as_bytes(), &pub_hex).is_ok());
    }

    #[test]
    fn accepts_signature_from_either_trusted_key() {
        let (current, current_hex) = keypair();
        let (next, next_hex) = keypair();
        let bytes = manifest("1.2.3");
        let keys = [current_hex.as_str(), next_hex.as_str()];
        let sig_current = current.sign(&bytes);
        assert!(super::verify_with_keys(&bytes, sig_current.as_ref(), &keys).is_ok());
        let sig_next = next.sign(&bytes);
        assert!(super::verify_with_keys(&bytes, sig_next.as_ref(), &keys).is_ok());
    }

    #[test]
    fn rejects_wrong_key_and_tampered_manifest() {
        let (pair, _) = keypair();
        let (_, other_hex) = keypair();
        let bytes = manifest("1.2.3");
        let sig = pair.sign(&bytes);
        assert!(super::verify_with_key(&bytes, sig.as_ref(), &other_hex).is_err());
        let mut tampered = bytes.clone();
        tampered.extend_from_slice(b" ");
        assert!(super::verify_with_key(&tampered, sig.as_ref(), &pair.public_key().as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>()).is_err());
    }

    #[test]
    fn rejects_truncated_and_malformed_signatures() {
        let (pair, pub_hex) = keypair();
        let bytes = manifest("1.2.3");
        let sig = pair.sign(&bytes);
        assert!(super::verify_with_key(&bytes, &sig.as_ref()[..32], &pub_hex).is_err());
        assert!(super::verify_with_key(&bytes, b"not hex", &pub_hex).is_err());
        assert!(super::verify_with_key(&bytes, &[0x41; 63], &pub_hex).is_err());
    }

    #[test]
    fn rejects_wrong_release_version() {
        let (pair, pub_hex) = keypair();
        let bytes = manifest("1.2.3");
        let sig = pair.sign(&bytes);
        let parsed = super::verify_with_key(&bytes, sig.as_ref(), &pub_hex).unwrap();
        assert!(super::check_version(&parsed, "1.2.3").is_ok());
        assert!(super::check_version(&parsed, "1.2.4").is_err());
    }

    #[test]
    fn rejects_missing_asset() {
        let (pair, pub_hex) = keypair();
        let bytes = manifest("1.2.3");
        let sig = pair.sign(&bytes);
        let parsed = super::verify_with_key(&bytes, sig.as_ref(), &pub_hex).unwrap();
        assert_eq!(super::expected_sha(&parsed, "NitroClip-win-Setup.exe").unwrap(), "00");
        assert!(super::expected_sha(&parsed, "releases.win.json").is_err());
    }

    #[test]
    fn rejects_missing_or_invalid_timestamp() {
        let (pair, pub_hex) = keypair();
        for (label, body) in [
            ("missing", serde_json::json!({"version":"1.2.3","assets":{"a":"b"}})),
            ("empty", serde_json::json!({"version":"1.2.3","created_at":"","assets":{"a":"b"}})),
            ("bad", serde_json::json!({"version":"1.2.3","created_at":"yesterday","assets":{"a":"b"}})),
        ] {
            let bytes = body.to_string().into_bytes();
            let sig = pair.sign(&bytes);
            assert!(super::verify_with_key(&bytes, sig.as_ref(), &pub_hex).is_err(), "{label}");
        }
    }

    #[test]
    fn channel_defaults_stable_and_must_be_known() {
        let (pair, pub_hex) = keypair();
        let old = serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","assets":{"a":"b"}}).to_string().into_bytes();
        let sig = pair.sign(&old);
        let parsed = super::verify_with_key(&old, sig.as_ref(), &pub_hex).unwrap();
        assert_eq!(parsed.channel, "stable");
        let bad = serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","channel":"nightly","assets":{"a":"b"}}).to_string().into_bytes();
        let sig = pair.sign(&bad);
        assert!(super::verify_with_key(&bad, sig.as_ref(), &pub_hex).is_err());
        let beta = serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","channel":"beta","assets":{"a":"b"}}).to_string().into_bytes();
        let sig = pair.sign(&beta);
        let parsed = super::verify_with_key(&beta, sig.as_ref(), &pub_hex).unwrap();
        assert_eq!(parsed.channel, "beta");
        let stable_manifest = super::parse_manifest(&serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","assets":{"a":"b"}}).to_string().into_bytes()).unwrap();
        assert!(super::allowed_channel(&stable_manifest, crate::settings::UpdateChannel::Stable));
        assert!(super::allowed_channel(&stable_manifest, crate::settings::UpdateChannel::Beta));
        assert!(!super::allowed_channel(&parsed, crate::settings::UpdateChannel::Stable));
        assert!(super::allowed_channel(&parsed, crate::settings::UpdateChannel::Beta));
    }

    #[test]
    fn releases_are_checked_newest_published_first() {
        let mut releases = vec![
            serde_json::json!({"tag_name": "v0.11.0-nitro.63", "published_at": "2026-12-24T02:09:22Z"}),
            serde_json::json!({"tag_name": "v0.11.0-nitro.64", "published_at": "2026-12-24T06:30:55Z"}),
            serde_json::json!({"tag_name": "v0.11.0-nitro.62", "published_at": "2026-12-23T20:38:33Z"}),
        ];
        super::newest_first(&mut releases);
        let tags: Vec<&str> = releases.iter().map(|r| r["tag_name"].as_str().unwrap()).collect();
        assert_eq!(tags, ["v0.11.0-nitro.64", "v0.11.0-nitro.63", "v0.11.0-nitro.62"]);
    }

    #[test]
    fn manifest_fetch_failure_is_transport_not_skippable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let release = serde_json::json!({
            "tag_name": "v1.2.3",
            "assets": [
                {"name": "NitroClip-release.json", "browser_download_url": format!("http://127.0.0.1:{port}/manifest")},
                {"name": "NitroClip-release.json.sig", "browser_download_url": format!("http://127.0.0.1:{port}/sig")}
            ]
        });
        let err = super::from_github_release(&release).unwrap_err();
        assert!(matches!(err, super::SignError::Transport(_)), "{err:?}");
        assert!(!err.is_skippable());
        assert!(!err.is_invalid_signature());
    }

    #[test]
    fn rejects_unsigned_or_wrong_length() {
        assert!(super::verify(b"{\"version\":\"1\",\"created_at\":\"2026-12-23T12:00:00Z\",\"assets\":{\"a\":\"b\"}}", b"bad").is_err());
    }

    #[test]
    fn bad_signatures_are_typed_and_not_skippable() {
        let (pair, pub_hex) = keypair();
        let (_, other_hex) = keypair();
        let bytes = manifest("1.2.3");
        let sig = pair.sign(&bytes);
        let wrong_key = super::verify_with_key(&bytes, sig.as_ref(), &other_hex).unwrap_err();
        assert!(wrong_key.is_invalid_signature(), "{wrong_key:?}");
        assert!(matches!(wrong_key, super::SignError::InvalidSignature(_)));
        let mut tampered = bytes.clone();
        tampered.push(b' ');
        let tampered_err = super::verify_with_key(&tampered, sig.as_ref(), &pub_hex).unwrap_err();
        assert!(tampered_err.is_invalid_signature());
        let short_sig = super::verify_with_key(&bytes, b"bad", &pub_hex).unwrap_err();
        assert!(short_sig.is_invalid_signature(), "{short_sig:?}");
        // A correctly signed but malformed manifest is Invalid (skippable),
        // not an invalid signature (which refuses the update).
        let malformed_bytes = b"{";
        let malformed_sig = pair.sign(malformed_bytes);
        let malformed = super::verify_with_key(malformed_bytes, malformed_sig.as_ref(), &pub_hex).unwrap_err();
        assert!(!malformed.is_invalid_signature(), "{malformed:?}");
        assert!(matches!(malformed, super::SignError::Invalid(_)));
    }

    #[test]
    #[ignore = "network: nitrocmd.app live channel pointers"]
    fn fetches_live_signed_pointers() {
        for channel in [crate::settings::UpdateChannel::Stable, crate::settings::UpdateChannel::Beta] {
            let manifest = super::pointer_for_platform(channel, "windows").unwrap_or_else(|e| panic!("{channel:?} pointer: {e}"));
            assert!(manifest.version.starts_with("0.11.0-nitro."), "{:?}", manifest.version);
            assert!(manifest.seq >= 1, "signed pointer has a sequence number");
            assert!(manifest.expires_at.is_some(), "signed pointer has an expiry");
            assert!(manifest.assets.contains_key("releases.win.json"));
            assert!(manifest.assets.contains_key("NitroClip-win-Setup.exe"));
        }
    }

    #[test]
    fn signed_channel_pointers_check_channel_and_version() {
        let (pair, pub_hex) = keypair();
        let keys = [pub_hex.as_str()];
        let make = |channel: &str, version: &str| {
            let body = serde_json::json!({
                "version": version,
                "created_at": "2026-12-26T00:00:00Z",
                "expires_at": "2099-01-01T00:00:00Z",
                "seq": 1,
                "channel": channel,
                "assets": {"NitroClip-win-Setup.exe": "00"}
            })
            .to_string()
            .into_bytes();
            let sig = pair.sign(&body);
            (body, sig)
        };
        let (stable, sig) = make("stable", "0.11.0-nitro.71");
        assert!(super::verify_pointer_with_keys(&stable, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys).is_ok());
        let (beta, sig) = make("beta", "0.11.0-nitro.72");
        assert!(super::verify_pointer_with_keys(&beta, sig.as_ref(), crate::settings::UpdateChannel::Beta, &keys).is_ok());
        // Stable must never accept a beta-only pointer; Beta accepts stable.
        assert!(super::verify_pointer_with_keys(&beta, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys).is_err());
        assert!(super::verify_pointer_with_keys(&stable, pair.sign(&stable).as_ref(), crate::settings::UpdateChannel::Beta, &keys).is_ok());
        // Version strings that could escape a URL/tag are refused even if signed.
        let (bad, sig) = make("stable", "../evil");
        assert!(super::verify_pointer_with_keys(&bad, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys).is_err());
        // A pointer cannot redirect to another channel's release path.
        let (wrong, sig) = make("beta", "0.11.0-nitro.71");
        assert!(matches!(
            super::verify_pointer_with_keys(&wrong, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys).unwrap_err(),
            super::SignError::Invalid(_)
        ));
    }

    #[test]
    fn signed_pointers_need_seq_and_unexpired_expiry() {
        let (pair, pub_hex) = keypair();
        let keys = [pub_hex.as_str()];
        let make = |version: &str, seq: u64, expires: &str| {
            let body = serde_json::json!({
                "version": version,
                "created_at": "2026-12-26T00:00:00Z",
                "expires_at": expires,
                "seq": seq,
                "channel": "stable",
                "revoked": ["0.11.0-nitro.70"],
                "assets": {"NitroClip-win-Setup.exe": "00"}
            })
            .to_string()
            .into_bytes();
            let _sig = pair.sign(&body);
            body
        };
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-29T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let bytes = make("0.11.0-nitro.72", 5, "2027-01-19T00:00:00Z");
        let sig = pair.sign(&bytes);
        let ok = super::verify_pointer_with_keys_at(&bytes, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys, "windows", now).unwrap();
        assert_eq!(ok.seq, 5);
        assert_eq!(ok.revoked, vec!["0.11.0-nitro.70"]);
        // Missing seq / expiry.
        for (seq, exp) in [(0, "2027-01-19T00:00:00Z"), (5, "2026-12-26T00:00:00Z")] {
            let bytes = make("0.11.0-nitro.72", seq, exp);
            let sig = pair.sign(&bytes);
            let err = super::verify_pointer_with_keys_at(&bytes, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys, "windows", now).unwrap_err();
            assert!(matches!(err, super::SignError::Invalid(_)), "{err:?}");
        }
        // Expired.
        let bytes = make("0.11.0-nitro.72", 5, "2026-12-28T00:00:00Z");
        let sig = pair.sign(&bytes);
        let err = super::verify_pointer_with_keys_at(&bytes, sig.as_ref(), crate::settings::UpdateChannel::Stable, &keys, "windows", now).unwrap_err();
        assert!(matches!(err, super::SignError::Expired(_)), "{err:?}");
    }

    #[test]
    fn platform_pointer_names_are_separate() {
        assert_eq!(super::pointer_file(crate::settings::UpdateChannel::Stable, "windows"), "stable");
        assert_eq!(super::pointer_file(crate::settings::UpdateChannel::Beta, "windows"), "beta");
        assert_eq!(super::pointer_file(crate::settings::UpdateChannel::Stable, "linux"), "stable-linux");
        assert_eq!(super::pointer_file(crate::settings::UpdateChannel::Beta, "macos"), "beta-macos");
    }

    #[test]
    fn update_rules_handle_newer_revoked_and_rollback() {
        let manifest = |version: &str, revoked: &[&str]| {
            serde_json::from_value::<super::Manifest>(serde_json::json!({
                "version": version,
                "created_at": "2026-12-26T00:00:00Z",
                "channel": "stable",
                "assets": {"a": "00"},
                "revoked": revoked,
            }))
            .unwrap()
        };
        assert_eq!(super::update_due(&manifest("0.11.0-nitro.72", &[]), "0.11.0-nitro.71").unwrap(), Some("0.11.0-nitro.72"));
        assert_eq!(super::update_due(&manifest("0.11.0-nitro.72", &[]), "0.11.0-nitro.72").unwrap(), None);
        // Older pointer is ignored unless the installed version was revoked.
        assert_eq!(super::update_due(&manifest("0.11.0-nitro.71", &[]), "0.11.0-nitro.72").unwrap(), None);
        assert_eq!(super::update_due(&manifest("0.11.0-nitro.71", &["0.11.0-nitro.72"]), "0.11.0-nitro.72").unwrap(), Some("0.11.0-nitro.71"));
        assert!(super::update_due(&manifest("0.11.0-nitro.72", &["0.11.0-nitro.72"]), "0.11.0-nitro.72").is_err());
        assert!(super::update_due(&manifest("0.11.0-nitro.72", &["0.11.0-nitro.72"]), "0.11.0-nitro.71").is_err());
    }

    #[test]
    fn signed_sizes_notes_and_rollout_are_validated() {
        let good = serde_json::json!({
            "version": "1.2.3",
            "created_at": "2026-12-23T12:00:00Z",
            "assets": {"a": "00"},
            "sizes": {"a": 42},
            "notes": "Fixed things",
            "rollout": 25
        });
        let parsed = super::parse_manifest(good.to_string().as_bytes()).unwrap();
        assert_eq!(parsed.sizes.get("a"), Some(&42));
        assert_eq!(parsed.notes, "Fixed things");
        assert_eq!(parsed.rollout, 25);
        for bad in [
            serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","assets":{"a":"00"},"sizes":{"b":1}}),
            serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","assets":{"a":"00"},"sizes":{"a":0}}),
            serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","assets":{"a":"00"},"rollout":0}),
            serde_json::json!({"version":"1.2.3","created_at":"2026-12-23T12:00:00Z","assets":{"a":"00"},"rollout":101}),
        ] {
            assert!(super::parse_manifest(bad.to_string().as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn rollout_buckets_are_stable_and_partition_installs() {
        let a = super::rollout_bucket("install-a", "stable-linux");
        assert_eq!(a, super::rollout_bucket("install-a", "stable-linux"));
        assert!(a < 100);
        let inside = (0..400).filter(|i| super::rollout_bucket(&format!("install-{i}"), "stable") < 25).count();
        assert!(inside > 50 && inside < 150, "25% of 400 should be near 100, got {inside}");
        assert_ne!(super::rollout_bucket("install-a", "stable"), super::rollout_bucket("install-a", "beta"));
    }

    #[test]
    fn update_state_applies_skip_rollout_and_bad_versions() {
        let manifest = |version: &str, rollout: u8, revoked: &[&str]| {
            serde_json::from_value::<super::Manifest>(serde_json::json!({
                "version": version,
                "created_at": "2026-12-26T00:00:00Z",
                "channel": "stable",
                "assets": {"a": "00"},
                "rollout": rollout,
                "revoked": revoked
            }))
            .unwrap()
        };
        let state = super::UpdateState {
            install_id: "install-test".into(),
            skipped_version: Some("0.11.0-nitro.73".into()),
            bad_versions: vec!["0.11.0-nitro.72".into()],
            ..Default::default()
        };
        let id = "install-test";
        assert_eq!(super::update_due_state_in(&state, id, &manifest("0.11.0-nitro.73", 100, &[]), "0.11.0-nitro.71", "stable").unwrap(), None);
        assert_eq!(super::update_due_state_in(&state, id, &manifest("0.11.0-nitro.72", 100, &[]), "0.11.0-nitro.71", "stable").unwrap(), None);
        assert_eq!(super::update_due_state_in(&state, id, &manifest("0.11.0-nitro.74", 100, &[]), "0.11.0-nitro.71", "stable").unwrap(), Some("0.11.0-nitro.74"));
        // 1% rollout: find an install id outside it.
        let outside = (0..300).map(|i| format!("id-{i}")).find(|i| super::rollout_bucket(i, "stable") >= 1).unwrap();
        assert_eq!(super::update_due_state_in(&state, &outside, &manifest("0.11.0-nitro.74", 1, &[]), "0.11.0-nitro.71", "stable").unwrap(), None);
        // A revoked installed version always gets the replacement, rollout or not.
        assert_eq!(super::update_due_state_in(&state, &outside, &manifest("0.11.0-nitro.71", 1, &["0.11.0-nitro.70"]), "0.11.0-nitro.70", "stable").unwrap(), Some("0.11.0-nitro.71"));
    }

    #[test]
    fn health_marks_a_crashed_update_bad_and_rolls_back_once() {
        let mut state = super::UpdateState::default();
        // Fresh install: healthy clears the marker.
        assert_eq!(super::startup_health_in(&mut state, "v1"), None);
        super::mark_healthy_in(&mut state, "v1");
        assert_eq!(state.last_healthy_version.as_deref(), Some("v1"));
        assert!(state.pending_health.is_none());
        // Update to v2: first launch is given the health window, then it
        // crashes before mark_healthy.
        super::pending_update_in(&mut state, "v2", "v1");
        assert_eq!(super::startup_health_in(&mut state, "v2"), None);
        // Next launch sees the crash and targets v1.
        assert_eq!(super::startup_health_in(&mut state, "v2"), Some("v1".into()));
        assert!(state.bad_versions.contains(&"v2".into()));
        assert_eq!(state.rollback_to.as_deref(), Some("v1"));
        // Rolling back to v1, then becoming healthy clears rollback but
        // keeps v2 refused.
        super::pending_update_in(&mut state, "v1", "v2");
        assert_eq!(super::startup_health_in(&mut state, "v1"), None);
        super::mark_healthy_in(&mut state, "v1");
        assert_eq!(state.rollback_to, None);
        assert!(state.bad_versions.contains(&"v2".into()));
        // A second bad rollback does not bounce back to the already-bad v2.
        super::pending_update_in(&mut state, "v3", "v1");
        super::startup_health_in(&mut state, "v3");
        assert_eq!(super::startup_health_in(&mut state, "v3"), Some("v1".into()));
        super::pending_update_in(&mut state, "v1", "v3");
        super::startup_health_in(&mut state, "v1");
        assert_eq!(super::startup_health_in(&mut state, "v1"), None);
        assert_eq!(state.rollback_to, None);
    }

    #[test]
    fn semver_orders_prereleases_and_labels_correctly() {
        use std::cmp::Ordering;
        assert_eq!(super::compare_versions("0.11.0", "0.11.0-nitro.80"), Ordering::Greater);
        assert_eq!(super::compare_versions("0.11.0-nitro.80", "0.11.0-nitro.9"), Ordering::Greater);
        assert_eq!(super::compare_versions("0.11.0-beta.2", "0.11.0-beta.1"), Ordering::Greater);
        assert_eq!(super::compare_versions("0.11.0-rc.1", "0.11.0-beta.2"), Ordering::Greater);
        assert_eq!(super::compare_versions("0.11.0-nitro.76", "0.11.0-nitro.75"), Ordering::Greater);
        assert_eq!(super::compare_versions("0.11.0-nitro.75", "0.11.0-nitro.75"), Ordering::Equal);
    }

    #[test]
    fn fallback_applies_cached_revocation_rollout_and_floor() {
        let candidate = |version: &str| -> super::Manifest {
            serde_json::from_value(serde_json::json!({
                "version": version,
                "created_at": "2026-12-29T00:00:00Z",
                "channel": "stable",
                "assets": {"a": "00"},
            }))
            .unwrap()
        };
        let policy = super::FallbackPolicy {
            revoked: vec!["0.11.0-nitro.75".into()],
            seq_floor: 7,
            rollout: Some(25),
            cached_version: Some("0.11.0-nitro.74".into()),
        };
        // A fallback may never offer a version the last signed pointer revoked.
        assert!(super::apply_fallback_policy(candidate("0.11.0-nitro.75"), &policy).is_none());
        // Newer unrevoked release keeps the seq floor, rollout and revoked list.
        let applied = super::apply_fallback_policy(candidate("0.11.0-nitro.76"), &policy).unwrap();
        assert_eq!(applied.seq, 7);
        assert_eq!(applied.rollout, 25);
        assert_eq!(applied.revoked, vec!["0.11.0-nitro.75"]);
        // Nothing older than the cached pointer is offered through fallback.
        assert!(super::apply_fallback_policy(candidate("0.11.0-nitro.73"), &policy).is_none());
    }

    #[test]
    fn clean_exit_counts_as_healthy_and_bad_versions_expire() {
        let mut state = super::UpdateState::default();
        super::pending_update_in(&mut state, "v2", "v1");
        assert_eq!(super::startup_health_event_in(&mut state, "v2").1, Some("launch_started"));
        // Quitting cleanly before the 20-second timer must not blacklist v2.
        assert!(super::note_clean_exit_in(&mut state, "v2"));
        assert!(state.pending_health.is_none());
        assert!(state.bad_versions.is_empty());
        assert_eq!(super::startup_health_in(&mut state, "v2"), None);
        // A real crash marks bad with an expiry; after expiry it is no longer refused.
        super::pending_update_in(&mut state, "v3", "v2");
        super::startup_health_event_in(&mut state, "v3");
        assert_eq!(super::startup_health_event_in(&mut state, "v3").0, Some("v2".into()));
        assert!(state.bad_versions.contains(&"v3".into()));
        let until = *state.bad_until.get("v3").unwrap();
        assert!(until > super::now_unix());
        state.bad_until.insert("v3".into(), 0);
        super::prune_bad_versions(&mut state, super::now_unix());
        assert!(!state.bad_versions.contains(&"v3".into()));
        // Old state files without bad_until get an expiry on load.
        let old = super::UpdateState { bad_versions: vec!["v9".into()], ..Default::default() };
        let old_bytes = serde_json::to_vec(&old).unwrap();
        let loaded = super::recover_state(Some(&old_bytes), None, Default::default());
        assert!(loaded.bad_until.get("v9").is_some_and(|t| *t > super::now_unix()));
    }

    #[test]
    fn state_recovers_from_backup_and_seq_floor_and_keeps_install_id() {
        let mut saved = super::UpdateState {
            install_id: "install-stable".into(),
            skipped_version: Some("0.11.0-nitro.73".into()),
            ..Default::default()
        };
        saved.pointers.insert("stable".into(), super::PointerCache { seq: 9, ..Default::default() });
        let backup = serde_json::to_vec(&saved).unwrap();
        let mut floor = std::collections::BTreeMap::new();
        floor.insert("stable".to_string(), 12);
        let recovered = super::recover_state(Some(b"{not json"), Some(&backup), floor);
        assert_eq!(recovered.install_id, "install-stable");
        assert_eq!(recovered.skipped_version.as_deref(), Some("0.11.0-nitro.73"));
        // The separate floor outranks a state file that lost or rewound its seq.
        assert_eq!(recovered.pointers.get("stable").unwrap().seq, 12);
        let mut state = super::UpdateState::default();
        let first = super::state_install_id(&mut state);
        assert_eq!(first, super::state_install_id(&mut state));
        assert!(!first.is_empty());
    }

}

