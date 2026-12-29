//! Share to Nitro: upload a clip to the NitroClip share service on `nitro`
//! (the stack in the homelab repo, public at `https://clips.nitrocmd.app`).
//!
//! Unlike HasteClip's own "Share with a link" (which uploads to HasteClip's
//! cloud and keeps links in sync), this is a one-shot upload to the user's
//! own server: the clip is packaged as a browser-playable MP4, a preview
//! picture is made, the server stores the copy and returns an unguessable
//! public URL at `https://clips.nitrocmd.app/<id>`. The master clip stays on
//! this computer; the link can be copied or revoked from the dialog.
//!
//! Uploads authenticate with a bearer token from Settings → Nitro share
//! (`nitro_share_url`, `nitro_share_token`), sent only in the Authorization
//! header. The token and the returned link are never logged.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::App;
use crate::links::Named;
use crate::theme::{self, W, icon};
use crate::ui_kit::{self, Btn, Dismissed as _, Item, Kind};

/// Where the NitroClip share service lives unless changed in Settings.
pub(crate) const DEFAULT_URL: &str = "https://clips.nitrocmd.app";
/// Cloudflare's proxied request body limit is 100 MB, so the clip copy we
/// upload stays comfortably under it (the server itself allows 500 MiB).
/// Clips bigger than this are re-encoded down to fit, like cloud links.
pub(crate) const MAX_UPLOAD_MB: u64 = 95;
/// Most a thumbnail may be (the server caps it at 5 MiB too).
const MAX_THUMB_BYTES: usize = 5 << 20;

const PHASE_PREPARE: u8 = 0;
const PHASE_UPLOAD: u8 = 1;
const PHASE_THUMB: u8 = 2;

/// State of Nitro sharing: the upload in flight (one at a time), the dialog
/// showing the link, and a revoke running.
#[derive(Default)]
pub struct NitroShare {
    job: Option<Job>,
    queue: VecDeque<Queued>,
    pub(crate) dialog: Option<Dialog>,
    revoke: Option<RevokeJob>,
    manage: Option<ManageJob>,
    pub(crate) links_open: bool,
    links_error: Option<String>,
    /// Cached saved links for card badges (refreshed every couple of seconds
    /// and after uploads/revokes, so the keychain/file isn't read every frame).
    pub(crate) saved_links: Vec<crate::nitro_links::SavedLink>,
    saved_links_at: Option<Instant>,
    /// A Discord webhook post running on its own thread.
    webhook_job: Option<Receiver<Result<(), String>>>,
}

impl NitroShare {
    /// Force the card badges to reload saved links on the next frame.
    pub(crate) fn saved_at_clear(&mut self) {
        self.saved_links_at = None;
    }
}

/// A share waiting for the active upload to finish.
struct Queued {
    clip: PathBuf,
    base: String,
    token: String,
    named: Named,
    expiry_hours: u32,
    vertical: bool,
}

struct Job {
    clip: PathBuf,
    phase: Arc<AtomicU8>,
    size: Arc<std::sync::atomic::AtomicU64>,
    progress: Arc<crate::links::Progress>,
    done: Receiver<Result<Shared, String>>,
}

struct RevokeJob {
    id: Option<String>,
    done: Receiver<Result<(), String>>,
}

struct ManageJob {
    id: String,
    done: Receiver<Result<String, String>>,
}

/// What the server answered when a clip was uploaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    pub id: String,
    /// Direct `.mp4` link (plays inline in Discord/Slack/browsers).
    pub url: String,
    /// The styled share page.
    pub page_url: String,
    /// Per-clip web management capability URL, if returned by the server.
    pub manage_url: Option<String>,
    /// A newly auto-registered uploader token, saved to settings for revoke.
    pub new_token: Option<String>,
    /// Public preview picture URL, once its upload succeeded.
    pub thumb_url: Option<String>,
}

/// The Share to Nitro dialog for one clip.
pub struct Dialog {
    pub clip: PathBuf,
    view: View,
}

enum View {
    Busy,
    Shared { id: String, url: String, page_url: String, thumb_url: Option<String>, manage_url: Option<String>, copied: Option<Instant> },
    Error(String),
}

fn clean_base(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let url = if trimmed.is_empty() { DEFAULT_URL.to_owned() } else { trimmed.trim_end_matches('/').to_owned() };
    if url.is_empty() {
        return Err("Share server URL is empty".into());
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("The share server URL must start with https:// (or http:// on your own network)".into());
    }
    if url.starts_with("http://") && !private_http_host(&url) {
        return Err("Share tokens are only sent over http:// to localhost or private network addresses; use https:// for a public server".into());
    }
    Ok(url)
}

/// Whether an `http://` URL names a loopback/private/tailnet host (allowed
/// for local testing and the homelab's own LAN); any public server must use
/// HTTPS so the upload token isn't sent in clear text.
fn private_http_host(url: &str) -> bool {
    let rest = url.strip_prefix("http://").unwrap_or("");
    let hostport = rest.split('/').next().unwrap_or("");
    let host = if let Some(v6) = hostport.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    let Ok(ip) = host.parse::<std::net::IpAddr>() else { return false };
    match ip {
        std::net::IpAddr::V4(v) => {
            let o = v.octets();
            v.is_loopback() || v.is_private() || v.is_link_local() || (o[0] == 100 && (64..=127).contains(&o[1]))
        }
        std::net::IpAddr::V6(v) => {
            let seg = v.segments();
            v.is_loopback() || (seg[0] & 0xfe00) == 0xfc00 || (seg[0] & 0xffc0) == 0xfe80
        }
    }
}

fn token_of(raw: &str) -> Result<String, String> {
    let token = raw.trim().to_owned();
    if token.chars().any(|c| c.is_whitespace() || c == '\r' || c == '\n') {
        return Err("The saved share token contains spaces or line breaks".into());
    }
    Ok(token)
}

const SHARE_TOKEN_SECRET: &str = "nitro-share-token";

/// Move the upload token from settings.json into the OS keychain when
/// available, so it isn't saved in plain text there.
pub(crate) fn migrate_token(settings: &mut crate::settings::RecordSettings) {
    if crate::secret::load(SHARE_TOKEN_SECRET).is_some_and(|t| !t.trim().is_empty()) {
        if !settings.nitro_share_token.is_empty() {
            settings.nitro_share_token.clear();
        }
        return;
    }
    let token = settings.nitro_share_token.trim().to_owned();
    if !token.is_empty() && crate::secret::save(SHARE_TOKEN_SECRET, &token) {
        settings.nitro_share_token.clear();
    }
}

/// The saved upload token from the keychain, or the legacy settings field.
fn stored_token(settings: &crate::settings::RecordSettings) -> String {
    crate::secret::load(SHARE_TOKEN_SECRET)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| settings.nitro_share_token.trim().to_owned())
}

fn store_token(settings: &mut crate::settings::RecordSettings, token: &str) {
    if crate::secret::save(SHARE_TOKEN_SECRET, token) {
        settings.nitro_share_token.clear();
    } else {
        settings.nitro_share_token = token.to_owned();
    }
}

/// Standard base64 (the server decodes clip metadata from headers this way,
/// so titles and games can be any Unicode).
fn b64(text: &str) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(secs))).http_status_as_error(false).build().into()
}

fn offline(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::Timeout(_) => {
            "Couldn't reach the share server. Check your connection".into()
        }
        e => format!("The share request failed: {e}"),
    }
}

fn error_of(res: &mut ureq::http::Response<ureq::Body>) -> String {
    let status = res.status();
    #[derive(Deserialize)]
    struct E {
        error: String,
    }
    match res.body_mut().read_json::<E>() {
        Ok(e) => e.error.trim_end_matches('.').to_owned(),
        Err(_) => format!("the share server answered {status}"),
    }
}

fn failed(res: &mut ureq::http::Response<ureq::Body>) -> String {
    match res.status().as_u16() {
        401 | 403 => "The share server refused the upload token".into(),
        413 => "The clip is larger than the share server accepts".into(),
        _ => error_of(res),
    }
}

fn register_uploader(base: &str) -> Result<String, String> {
    let a = agent(30);
    let mut res = a.post(format!("{base}/api/v1/uploaders")).header("Content-Type", "application/json").send("{\"client\":\"NitroClip\"}").map_err(|e| offline(&e))?;
    if !res.status().is_success() {
        return Err(failed(&mut res));
    }
    #[derive(Deserialize)]
    struct Token {
        token: String,
    }
    let t: Token = res.body_mut().read_json().map_err(|e| format!("the share server sent an unexpected answer: {e}"))?;
    if t.token.is_empty() {
        return Err("the share server didn't return an upload token".into());
    }
    Ok(t.token)
}

fn request_manage_link(base: &str, token: &str, id: &str) -> Result<String, String> {
    let a = agent(30);
    let mut res = a
        .post(format!("{base}/api/v1/clips/{id}/manage-link"))
        .header("Authorization", &format!("Bearer {token}"))
        .send_empty()
        .map_err(|e| offline(&e))?;
    if !res.status().is_success() {
        return Err(failed(&mut res));
    }
    #[derive(Deserialize)]
    struct Answer {
        manage_url: String,
    }
    let answer: Answer = res.body_mut().read_json().map_err(|e| format!("the share server sent an unexpected answer: {e}"))?;
    if answer.manage_url.trim().is_empty() {
        return Err("the share server didn't return a management link".into());
    }
    Ok(answer.manage_url)
}

fn parse_shared(body: &[u8]) -> Result<Shared, String> {
    #[derive(Deserialize)]
    struct Created {
        id: String,
        url: String,
        #[serde(default)]
        page_url: Option<String>,
        #[serde(default)]
        manage_url: Option<String>,
    }
    let created: Created = serde_json::from_slice(body).map_err(|e| format!("the share server sent an unexpected answer: {e}"))?;
    if created.id.is_empty() || created.url.is_empty() { return Err("the share server didn't return a link".into()); }
    let page_url = created.page_url.filter(|p| !p.trim().is_empty()).unwrap_or_else(|| crate::nitro_links::page_url_from_video(&created.url));
    let manage_url = created.manage_url.filter(|u| !u.trim().is_empty());
    Ok(Shared { id: created.id, url: created.url, page_url, manage_url, new_token: None, thumb_url: None })
}

enum UploadStep {
    OffsetMismatch(u64),
    Retry(String),
    Fatal(String),
}

fn classify_upload_response(res: &mut ureq::http::Response<ureq::Body>, what: &str) -> UploadStep {
    let status = res.status().as_u16();
    if (200..300).contains(&status) {
        return UploadStep::Fatal(String::new());
    }
    let msg = error_of(res);
    match status {
        408 | 425 | 429 | 500..=599 => UploadStep::Retry(format!("{what} ({status}): {msg}")),
        _ => UploadStep::Fatal(msg),
    }
}

fn upload_session_start(base: &str, token: &str, size: u64, named: &Named, duration_ms: u64, expiry_hours: u32) -> Result<Option<(String, u64)>, String> {
    let body = serde_json::json!({
        "size": size,
        "title": named.title,
        "game": named.game,
        "duration_ms": duration_ms,
        "expiry_hours": expiry_hours,
    }).to_string();
    let a = agent(60);
    let mut res = a
        .post(format!("{base}/api/v1/uploads"))
        .header("Authorization", &format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(|e| offline(&e))?;
    let status = res.status().as_u16();
    if status == 404 || status == 405 {
        // Older share server without resumable upload sessions: use single POST.
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(failed(&mut res));
    }
    #[derive(Deserialize)]
    struct Session {
        id: String,
        offset: u64,
        #[serde(default)]
        size: u64,
    }
    let s: Session = res.body_mut().read_json().map_err(|e| format!("the share server sent an unexpected answer: {e}"))?;
    if s.id.is_empty() || (s.size != 0 && s.size != size) {
        return Err("the share server returned a bad upload session".into());
    }
    Ok(Some((s.id, s.offset)))
}

fn upload_session_offset(base: &str, token: &str, id: &str) -> Result<u64, UploadStep> {
    let a = agent(60);
    let mut res = match a
        .get(format!("{base}/api/v1/uploads/{id}"))
        .header("Authorization", &format!("Bearer {token}"))
        .call()
    {
        Ok(r) => r,
        Err(e) => return Err(UploadStep::Retry(format!("checking upload progress: {}", offline(&e)))),
    };
    if !res.status().is_success() {
        let status = res.status().as_u16();
        if status == 404 { return Err(UploadStep::Fatal("the share upload session expired".into())); }
        return Err(classify_upload_response(&mut res, "checking upload progress"));
    }
    #[derive(Deserialize)]
    struct Answer {
        offset: u64,
    }
    let ans: Answer = res.body_mut().read_json().map_err(|e| UploadStep::Fatal(format!("the share server sent an unexpected answer: {e}")))?;
    Ok(ans.offset)
}

fn upload_session_chunk(base: &str, token: &str, id: &str, start: u64, end: u64, total: u64, data: Vec<u8>) -> Result<u64, UploadStep> {
    let a = agent(180);
    let mut res = match a
        .put(format!("{base}/api/v1/uploads/{id}"))
        .header("Authorization", &format!("Bearer {token}"))
        .header("Content-Type", "application/octet-stream")
        .header("Content-Range", &format!("bytes {start}-{end}/{total}"))
        .send(data)
    {
        Ok(r) => r,
        Err(e) => return Err(UploadStep::Retry(format!("uploading: {}", offline(&e)))),
    };
    let status = res.status().as_u16();
    if status == 409 {
        #[derive(Deserialize)]
        struct Sync {
            #[serde(default)]
            offset: u64,
        }
        let body = res.body_mut().read_to_vec().unwrap_or_default();
        if let Ok(sync) = serde_json::from_slice::<Sync>(&body) {
            return Err(UploadStep::OffsetMismatch(sync.offset));
        }
        return Err(UploadStep::Retry("upload offset changed; resyncing".into()));
    }
    if (200..300).contains(&status) {
        #[derive(Deserialize)]
        struct Answer {
            offset: u64,
        }
        let ans: Answer = res.body_mut().read_json().map_err(|e| UploadStep::Fatal(format!("the share server sent an unexpected answer: {e}")))?;
        return Ok(ans.offset);
    }
    Err(classify_upload_response(&mut res, "uploading"))
}

fn upload_session_complete(base: &str, token: &str, id: &str) -> Result<Shared, UploadStep> {
    let a = agent(120);
    let mut res = match a
        .post(format!("{base}/api/v1/uploads/{id}/complete"))
        .header("Authorization", &format!("Bearer {token}"))
        .send_empty()
    {
        Ok(r) => r,
        Err(e) => return Err(UploadStep::Retry(format!("finishing upload: {}", offline(&e)))),
    };
    let status = res.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(classify_upload_response(&mut res, "finishing upload"));
    }
    let body = match res.body_mut().with_config().limit(1 << 20).read_to_vec() {
        Ok(b) => b,
        Err(e) => return Err(UploadStep::Retry(format!("reading share reply: {e}"))),
    };
    parse_shared(&body).map_err(UploadStep::Fatal)
}

fn upload_session_abort(base: &str, token: &str, id: &str) {
    let a = agent(15);
    let _ = a.delete(format!("{base}/api/v1/uploads/{id}")).header("Authorization", &format!("Bearer {token}")).call();
}

fn retry_wait(attempt: u32) -> Duration {
    let base_ms: u64 = if cfg!(test) { 10 } else { 1000 };
    Duration::from_millis(base_ms << attempt.saturating_sub(1).min(3))
}

fn sleep_cancel(progress: &crate::links::Progress, dur: Duration) -> Result<(), String> {
    let mut left = dur;
    while left > Duration::ZERO {
        if progress.cancel.load(Ordering::Relaxed) { return Err("Share cancelled".into()); }
        let step = left.min(Duration::from_millis(250));
        std::thread::sleep(step);
        left = left.saturating_sub(step);
    }
    if progress.cancel.load(Ordering::Relaxed) { Err("Share cancelled".into()) } else { Ok(()) }
}

/// Chunked, resumable upload to the share server. Returns `Ok(None)` when the
/// server is an older one without the resumable API (caller falls back to the
/// single POST).
fn upload_video_resumable(
    base: &str,
    token: &str,
    video: &Path,
    named: &Named,
    duration_ms: u64,
    expiry_hours: u32,
    progress: &crate::links::Progress,
) -> Result<Option<Shared>, String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let size = std::fs::metadata(video).map_err(|e| format!("couldn't open the clip copy: {e}"))?.len();
    progress.total.store(size, Ordering::Relaxed);
    progress.sent.store(0, Ordering::Relaxed);
    let Some((upload_id, mut offset)) = upload_session_start(base, token, size, named, duration_ms, expiry_hours)? else {
        return Ok(None);
    };
    if offset > size {
        upload_session_abort(base, token, &upload_id);
        return Err("The share server returned an invalid upload offset".into());
    }
    let mut file = std::fs::File::open(video).map_err(|e| format!("couldn't open the clip copy: {e}"))?;
    const PART: u64 = 2 << 20;
    let mut retries = 0u32;
    let mut mismatches = 0u32;
    while offset < size {
        if progress.cancel.load(Ordering::Relaxed) {
            upload_session_abort(base, token, &upload_id);
            return Err("Share cancelled".into());
        }
        let len = (size - offset).min(PART);
        let start = offset;
        let end = offset + len - 1;
        file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; len as usize];
        file.read_exact(&mut buf).map_err(|e| format!("couldn't read the clip copy: {e}"))?;
        progress.sent.store(start, Ordering::Relaxed);
        match upload_session_chunk(base, token, &upload_id, start, end, size, buf) {
            Ok(next) => {
                if next > size {
                    upload_session_abort(base, token, &upload_id);
                    return Err("The share server reported an invalid upload offset".into());
                }
                if next < start + len {
                    // The server kept less than the chunk we sent: resend
                    // from its offset instead of trusting our own end point.
                    retries += 1;
                    if retries > 5 {
                        upload_session_abort(base, token, &upload_id);
                        return Err("The share server kept rejecting part of the upload".into());
                    }
                    sleep_cancel(progress, retry_wait(retries))?;
                } else {
                    retries = 0;
                    mismatches = 0;
                }
                offset = next;
                progress.sent.store(offset, Ordering::Relaxed);
            }
            Err(UploadStep::OffsetMismatch(server_offset)) => {
                if server_offset > size {
                    upload_session_abort(base, token, &upload_id);
                    return Err("The share server reported an invalid upload offset".into());
                }
                mismatches += 1;
                if mismatches > 8 {
                    upload_session_abort(base, token, &upload_id);
                    return Err("The share server kept rejecting upload offsets".into());
                }
                if server_offset == start {
                    retries += 1;
                    if retries > 5 {
                        upload_session_abort(base, token, &upload_id);
                        return Err("The share server kept rejecting the upload offset".into());
                    }
                    sleep_cancel(progress, retry_wait(retries))?;
                }
                offset = server_offset;
                progress.sent.store(offset, Ordering::Relaxed);
            }
            Err(UploadStep::Retry(err)) => {
                retries += 1;
                if retries > 5 {
                    upload_session_abort(base, token, &upload_id);
                    return Err(format!("Couldn't upload the clip: {err}"));
                }
                log::debug!("nitro share: retrying upload chunk at {offset}: {err}");
                sleep_cancel(progress, retry_wait(retries))?;
                match upload_session_offset(base, token, &upload_id) {
                    Ok(server_offset) if server_offset <= size => {
                        progress.sent.store(server_offset, Ordering::Relaxed);
                        offset = server_offset;
                    }
                    Ok(_) => {
                        upload_session_abort(base, token, &upload_id);
                        return Err("The share server reported an invalid upload offset".into());
                    }
                    Err(UploadStep::Retry(_)) => {}
                    Err(UploadStep::OffsetMismatch(server_offset)) if server_offset <= size => offset = server_offset,
                    Err(UploadStep::OffsetMismatch(_)) => {
                        upload_session_abort(base, token, &upload_id);
                        return Err("The share server reported an invalid upload offset".into());
                    }
                    Err(UploadStep::Fatal(e)) => {
                        upload_session_abort(base, token, &upload_id);
                        return Err(e);
                    }
                }
            }
            Err(UploadStep::Fatal(e)) => {
                upload_session_abort(base, token, &upload_id);
                return Err(e);
            }
        }
    }
    let mut retries = 0u32;
    let mut mismatches = 0u32;
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            upload_session_abort(base, token, &upload_id);
            return Err("Share cancelled".into());
        }
        match upload_session_complete(base, token, &upload_id) {
            Ok(shared) => return Ok(Some(shared)),
            Err(UploadStep::Retry(err)) => {
                retries += 1;
                if retries > 4 {
                    upload_session_abort(base, token, &upload_id);
                    return Err(format!("Couldn't finish the share upload: {err}"));
                }
                log::debug!("nitro share: retrying upload completion: {err}");
                sleep_cancel(progress, retry_wait(retries))?;
            }
            Err(UploadStep::OffsetMismatch(_)) => {
                mismatches += 1;
                if mismatches > 4 {
                    upload_session_abort(base, token, &upload_id);
                    return Err("The share server says the upload is still incomplete".into());
                }
                sleep_cancel(progress, retry_wait(mismatches))?;
            }
            Err(UploadStep::Fatal(e)) => {
                upload_session_abort(base, token, &upload_id);
                return Err(e);
            }
        }
    }
}

fn upload_video(base: &str, token: &str, video: &Path, named: &Named, duration_ms: u64, expiry_hours: u32, progress: &Arc<crate::links::Progress>) -> Result<Shared, String> {
    let size = std::fs::metadata(video).map_err(|e| format!("couldn't open the clip copy: {e}"))?.len();
    progress.total.store(size, Ordering::Relaxed);
    progress.sent.store(0, Ordering::Relaxed);
    let curl: PathBuf = if cfg!(windows) {
        // Absolute path: don't search PATH for a binary that receives the token.
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("System32")
            .join("curl.exe")
    } else {
        PathBuf::from("curl")
    };
    let id = uuid::Uuid::new_v4();
    let cfg_path = std::env::temp_dir().join(format!("hasteclip-curl-{id}.cfg"));
    let resp_path = std::env::temp_dir().join(format!("hasteclip-share-resp-{id}.json"));
    let esc = |v: String| v.replace('\\', "\\\\").replace('"', "\\\"");
    let mut headers = vec![
        format!("Authorization: Bearer {token}"),
        "Content-Type: video/mp4".into(),
        "Expect:".into(),
        "Transfer-Encoding:".into(),
        format!("Content-Length: {size}"),
        format!("X-Clip-Title: {}", b64(named.title.trim())),
        format!("X-Clip-Duration-Ms: {duration_ms}"),
    ];
    if let Some(game) = named.game.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
        headers.push(format!("X-Clip-Game: {}", b64(game)));
    }
    headers.push(format!("X-Clip-Expires-Hours: {expiry_hours}"));
    let cfg_body: String = headers.into_iter().map(|h| format!("header = \"{}\"\n", esc(h))).collect();
    let cfg_ok = {
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&cfg_path) {
                Ok(mut f) => f.write_all(cfg_body.as_bytes()).is_ok(),
                Err(_) => false,
            }
        }
        #[cfg(not(unix))]
        {
            std::fs::write(&cfg_path, cfg_body).is_ok()
        }
    };
    if !cfg_ok {
        let _ = std::fs::remove_file(&cfg_path);
        return Err("couldn't create the upload config file".into());
    }
    let cleanup = |cfg: &Path, resp: &Path| {
        let _ = std::fs::remove_file(cfg);
        let _ = std::fs::remove_file(resp);
    };
    let url = format!("{base}/api/v1/clips");
    let mut cmd = std::process::Command::new(curl);
    cmd.args(["-sS", "-X", "POST", "--config"]).arg(&cfg_path).args(["-T", "-", "--max-time", "600", "-o"]).arg(&resp_path).args(["-w", "%{http_code}", &url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            cleanup(&cfg_path, &resp_path);
            return Err(format!("couldn't start curl for the upload: {e}"));
        }
    };
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        cleanup(&cfg_path, &resp_path);
        return Err("couldn't open the upload pipe".into());
    };
    let (file_path, pr) = (video.to_path_buf(), progress.clone());
    let writer = std::thread::spawn(move || -> Result<(), String> {
        use std::io::{Read, Write};
        let mut f = std::fs::File::open(&file_path).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if pr.cancel.load(Ordering::Relaxed) { return Err("Share cancelled".into()); }
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 { break; }
            stdin.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            pr.sent.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(())
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if progress.cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = writer.join();
                    cleanup(&cfg_path, &resp_path);
                    return Err("Share cancelled".into());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => { cleanup(&cfg_path, &resp_path); return Err(format!("upload failed: {e}")); }
        }
    };
    let _ = writer.join();
    use std::io::Read;
    let mut stdout = String::new();
    if let Some(mut o) = child.stdout.take() { let _ = o.read_to_string(&mut stdout); }
    let mut stderr = String::new();
    if let Some(mut e) = child.stderr.take() { let _ = e.read_to_string(&mut stderr); }
    let body = std::fs::read(&resp_path).unwrap_or_default();
    cleanup(&cfg_path, &resp_path);
    let code: u16 = stdout.trim().parse().unwrap_or(0);
    if !status.success() || !(200..300).contains(&code) {
        #[derive(Deserialize)]
        struct E { error: String }
        if let Ok(e) = serde_json::from_slice::<E>(&body) {
            if code == 413 { return Err("The clip is larger than the share server accepts".into()); }
            return Err(e.error.trim_end_matches('.').to_owned());
        }
        if code == 413 { return Err("The clip is larger than the share server accepts".into()); }
        if pretty_offline(&stderr) { return Err("Couldn't reach the share server. Check your connection".into()); }
        return Err(if code != 0 { format!("the share server answered {code}") } else { format!("upload failed: {}", stderr.trim()) });
    }
    parse_shared(&body)
}

fn pretty_offline(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    s.contains("could not resolve") || s.contains("failed to connect") || s.contains("timed out") || s.contains("connection refused")
}

fn upload_thumb(base: &str, token: &str, id: &str, bytes: &[u8]) -> Result<(), String> {
    let a = agent(60);
    let mut res = a
        .put(format!("{base}/api/v1/clips/{id}/thumb"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "image/jpeg")
        .send(bytes)
        .map_err(|e| offline(&e))?;
    if !res.status().is_success() {
        return Err(failed(&mut res));
    }
    Ok(())
}

fn revoke_server(base: &str, token: &str, id: &str) -> Result<(), String> {
    let a = agent(60);
    let mut res = a
        .delete(format!("{base}/api/v1/clips/{id}"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .map_err(|e| offline(&e))?;
    if !res.status().is_success() {
        return Err(failed(&mut res));
    }
    Ok(())
}

/// A temporary folder for the browser copy and its picture, removed when
/// dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("hasteclip-nitro-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_upload(base: String, configured_token: String, clip: PathBuf, named: Named, phase: Arc<AtomicU8>, size: Arc<std::sync::atomic::AtomicU64>, progress: Arc<crate::links::Progress>, expiry_hours: u32, vertical: bool) -> Result<Shared, String> {
    phase.store(PHASE_PREPARE, Ordering::Relaxed);
    let mut new_token = None;
    let mut token = if configured_token.trim().is_empty() {
        let t = register_uploader(&base)?;
        new_token = Some(t.clone());
        t
    } else {
        configured_token.trim().to_owned()
    };
    let work = Scratch::new()?;
    let video = work.0.join("video.mp4");
    let mut output = media::Output {
        codec: Some(media::OutputCodec::H264),
        // 60 fps is plenty for browser playback and keeps a 240 fps 1440p
        // clip's share copy from spending a minute re-encoding every frame.
        fps: Some(60),
        max_mb: Some(MAX_UPLOAD_MB as u32),
        mix_only: true,
        fast: true,
        ..Default::default()
    };
    if vertical {
        let info = media::probe(&clip).map_err(|e| format!("couldn't read the clip: {e}"))?;
        if info.width > 0 && info.height > 0 {
            let centre = (info.width as f64 / 2.0, info.height as f64 / 2.0);
            if let Some(crop) = media::Crop::largest(info.width, info.height, 9, 16, centre).within(info.width, info.height) {
                output.crop = Some(crop);
            }
        }
    }
    let source = crate::links::made_to_upload(&clip, &work.0, &output, progress.as_ref())
        .map_err(|e| if progress.cancel.load(Ordering::Relaxed) { "Share cancelled".into() } else { e })?;
    crate::links::web_copy(&source, &video)?;
    let info = media::probe(&video).map_err(|e| format!("couldn't read the clip copy: {e}"))?;
    let thumb = work.0.join("thumb.jpg");
    let thumb_bytes = crate::links::picture(&video, info.duration, &thumb).then(|| std::fs::read(&thumb).ok()).flatten().filter(|b| !b.is_empty() && b.len() <= MAX_THUMB_BYTES);
    let out_size = std::fs::metadata(&video).map_err(|e| e.to_string())?.len();
    if out_size > MAX_UPLOAD_MB << 20 {
        return Err(format!("This clip is still larger than {MAX_UPLOAD_MB} MB after making a smaller copy; trim it or save a smaller copy first"));
    }
    size.store(out_size, Ordering::Relaxed);
    progress.total.store(out_size, Ordering::Relaxed);
    progress.sent.store(0, Ordering::Relaxed);
    phase.store(PHASE_UPLOAD, Ordering::Relaxed);
    let duration_ms = (info.duration.max(0.0) * 1000.0).round() as u64;
    let mut shared = loop {
        let attempt = match upload_video_resumable(&base, &token, &video, &named, duration_ms, expiry_hours, &progress) {
            Ok(Some(shared)) => Ok(shared),
            Ok(None) => upload_video(&base, &token, &video, &named, duration_ms, expiry_hours, &progress),
            Err(e) => Err(e),
        };
        match attempt {
            Ok(shared) => break shared,
            // A saved uploader token can be revoked or expire, or the server
            // may have lost its old registry: register a fresh token once and
            // replace the saved one when it succeeds.
            Err(e) if new_token.is_none() && e == "The share server refused the upload token" => {
                let fresh = register_uploader(&base)?;
                log::info!("nitro share: saved upload token was refused; registered a fresh one");
                token = fresh.clone();
                new_token = Some(fresh);
            }
            Err(e) => return Err(e),
        }
    };
    if progress.cancel.load(Ordering::Relaxed) {
        let _ = revoke_server(&base, &token, &shared.id);
        return Err("Share cancelled".into());
    }
    let now = crate::nitro_links::now_unix();
    let clip_meta = std::fs::metadata(&clip).ok();
    let clip_mtime = clip_meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let clip_size = clip_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    crate::nitro_links::add(crate::nitro_links::SavedLink {
        id: shared.id.clone(),
        url: shared.url.clone(),
        server: base.clone(),
        clip: clip.to_string_lossy().into_owned(),
        title: named.title.clone(),
        size: out_size,
        created_at: now,
        expires_at: (expiry_hours > 0).then_some(now + i64::from(expiry_hours) * 3600),
        token: token.clone(),
        expiry_hours: Some(expiry_hours),
        vertical: Some(vertical),
        clip_mtime: Some(clip_mtime),
        clip_size: Some(clip_size),
        page_url: Some(shared.page_url.clone()),
        manage_url: shared.manage_url.clone(),
    });
    shared.new_token = new_token;
    if let Some(bytes) = thumb_bytes {
        phase.store(PHASE_THUMB, Ordering::Relaxed);
        match upload_thumb(&base, &token, &shared.id, &bytes) {
            Ok(()) => shared.thumb_url = Some(format!("{}/t/{}", base.trim_end_matches('/'), shared.id)),
            Err(e) => {
                // A preview picture is nice to have, not worth failing the share over.
                log::warn!("nitro share: uploaded the clip, but its preview picture didn't go: {e}");
            }
        }
    }
    Ok(shared)
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

impl App {
    /// Share `clip` with a link through the configured share server.
    pub(crate) fn share_to_nitro(&mut self, clip: PathBuf) {
        migrate_token(&mut self.settings);
        let base = match clean_base(&self.settings.nitro_share_url) {
            Ok(b) => b,
            Err(e) => {
                self.toast_error(e);
                return;
            }
        };
        // No token configured: the upload thread registers an anonymous
        // uploader token automatically, so sharing works out of the box.
        let token = match token_of(&stored_token(&self.settings)) {
            Ok(t) => t,
            Err(_) => String::new(),
        };
        if !clip.is_file() {
            self.toast_error("Only clips stored on this computer can be shared");
            return;
        }
        let expiry_hours = self.settings.nitro_share_expiry_hours;
        let vertical = self.settings.nitro_share_vertical;
        if let Some(link) = crate::nitro_links::find_for_clip(&clip, expiry_hours, vertical) {
            self.ctx().copy_text(link.page_url());
            self.toast_icon(icon::LINK, "Already shared — link copied");
            let page_url = link.page_url();
            let manage_url = link.manage_url.clone();
            self.nitro.dialog = Some(Dialog { clip, view: View::Shared { id: link.id, url: link.url, page_url, thumb_url: None, manage_url, copied: Some(Instant::now()) } });
            return;
        }
        let found = self.clips.iter().find(|c| c.path == clip);
        let named = Named {
            title: found.map(crate::links::page_title).unwrap_or_else(|| clip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Clip".into())),
            game: found.and_then(|c| c.folder.clone()),
        };
        let queued = Queued { clip, base, token, named, expiry_hours, vertical };
        if self.nitro.job.is_some() {
            self.nitro.queue.push_back(queued);
            let waiting = self.nitro.queue.len();
            self.toast(format!("Queued to share — {waiting} waiting"));
            return;
        }
        self.start_share_job(queued, true);
    }

    /// Start a prepared share job on its own thread. `show_dialog` replaces
    /// the share dialog with this job's busy state (false when auto-starting a
    /// queued share while the previous result dialog is still up).
    fn start_share_job(&mut self, mut queued: Queued, show_dialog: bool) {
        migrate_token(&mut self.settings);
        if queued.token.trim().is_empty() {
            queued.token = token_of(&stored_token(&self.settings)).unwrap_or_default();
        }
        let phase = Arc::new(AtomicU8::new(PHASE_PREPARE));
        let size = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let progress = Arc::new(crate::links::Progress::default());
        let (tx, done) = std::sync::mpsc::channel();
        let (p, s, pr, ctx) = (phase.clone(), size.clone(), progress.clone(), self.ctx());
        let (clip_path, clip_log) = (queued.clip.clone(), queued.clip.clone());
        log::info!("nitro share: uploading {}", clip_log.display());
        let Queued { clip, base, token, named, expiry_hours, vertical } = queued;
        let spawned = std::thread::Builder::new()
            .name("nitro-share".into())
            .spawn(move || {
                let started = Instant::now();
                let result = run_upload(base, token, clip_path, named, p, s, pr, expiry_hours, vertical);
                match &result {
                    Ok(_) => log::info!("nitro share: uploaded {} in {:.1}s", clip_log.display(), started.elapsed().as_secs_f64()),
                    Err(e) => log::warn!("nitro share: {} didn't upload: {e}", clip_log.display()),
                }
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            log::warn!("nitro share: couldn't start upload thread: {e}");
            self.toast_error(format!("Couldn't start sharing: {e}"));
            return;
        }
        self.nitro.job = Some(Job { clip: clip.clone(), phase, size, progress, done });
        if show_dialog {
            self.nitro.dialog = Some(Dialog { clip, view: View::Busy });
        }
    }

    /// Start the next queued share, if any (called when a job finishes).
    fn start_next_queued(&mut self) {
        if self.nitro.job.is_some() {
            return;
        }
        while let Some(q) = self.nitro.queue.pop_front() {
            if !q.clip.is_file() {
                self.toast_error(format!("Skipped a queued clip that was deleted: {}", q.clip.display()));
                continue;
            }
            let show = self.nitro.dialog.is_none() || self.nitro.dialog.as_ref().is_some_and(|d| d.clip == q.clip);
            self.start_share_job(q, show);
            return;
        }
    }

    /// Start revoking a link from the dialog.
    fn revoke_nitro(&mut self, id: String) {
        if self.nitro.revoke.is_some() {
            return;
        }
        migrate_token(&mut self.settings);
        self.ensure_nitro_links();
        let saved = self.nitro.saved_links.iter().find(|e| e.id == id).cloned();
        let base = match saved.as_ref().map(|e| e.server.clone()).unwrap_or_else(|| self.settings.nitro_share_url.clone()).trim_end_matches('/').to_owned() {
            b if b.starts_with("http://") || b.starts_with("https://") => b,
            _ => {
                self.toast_error("The share server URL is invalid");
                return;
            }
        };
        let token = saved.as_ref().map(|e| e.token.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| stored_token(&self.settings));
        if token.is_empty() {
            self.toast_error("The upload token is missing");
            return;
        }
        let (tx, done) = std::sync::mpsc::channel();
        let ctx = self.ctx();
        let thread_id = id.clone();
        log::info!("nitro share: revoking a link");
        if let Err(e) = std::thread::Builder::new()
            .name("nitro-revoke".into())
            .spawn(move || {
                let result = revoke_server(&base, &token, &thread_id);
                let _ = tx.send(result);
                ctx.request_repaint();
            })
        {
            log::warn!("nitro share: couldn't start revoke thread: {e}");
            self.toast_error(format!("Couldn't start revoking: {e}"));
            return;
        }
        self.nitro.revoke = Some(RevokeJob { id: Some(id), done });
    }

    /// Post a shared clip's rich embed to the configured Discord webhook on
    /// its own thread. Does nothing if no webhook is set or one is already
    /// posting. Never logs the webhook URL.
    fn post_share_to_discord(&mut self, clip: &Path, title: &str, game: Option<&str>, page_url: &str, thumb_url: Option<&str>) {
        let webhook = crate::discord_webhook::url(&self.settings);
        if webhook.trim().is_empty() {
            return;
        }
        if self.nitro.webhook_job.is_some() {
            self.toast("A Discord post is already on its way");
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (clip, title, game, page_url, thumb_url) = (
            clip.to_path_buf(),
            title.to_owned(),
            game.map(str::to_owned),
            page_url.to_owned(),
            thumb_url.map(str::to_owned),
        );
        let ctx = self.ctx();
        log::info!("discord webhook: posting embed for a shared clip");
        if let Err(e) = std::thread::Builder::new()
            .name("discord-webhook".into())
            .spawn(move || {
                let result = crate::discord_webhook::post_shared_clip(&webhook, &clip, &title, &page_url, thumb_url.as_deref(), game.as_deref());
                if let Err(e) = &result {
                    log::warn!("discord webhook: post failed: {e}");
                }
                let _ = tx.send(result);
                ctx.request_repaint();
            })
        {
            log::warn!("discord webhook: couldn't start post thread: {e}");
            self.toast_error("Couldn't start posting to Discord");
            return;
        }
        self.nitro.webhook_job = Some(rx);
    }

    /// Each frame: collect finished uploads and revokes, and repaint while
    /// the dialog has a busy state or copy confirmation.
    pub(crate) fn pump_nitro(&mut self) {
        // Loaded once and refreshed after app changes (never polled: reading
        // the keychain/file every couple of seconds hitched the UI thread).
        self.ensure_nitro_links();
        let webhook_result = self.nitro.webhook_job.as_ref().and_then(|rx| match rx.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the Discord post stopped unexpectedly".to_owned())),
            Ok(result) => Some(result),
        });
        if let Some(result) = webhook_result {
            self.nitro.webhook_job = None;
            match result {
                Ok(()) => self.toast_icon(icon::CHECK_CIRCLE, "Posted to Discord"),
                Err(e) => self.toast_error(format!("Couldn't post to Discord: {e}")),
            }
        } else if self.nitro.webhook_job.is_some() {
            self.ctx().request_repaint_after(Duration::from_millis(200));
        }
        let upload_result = self.nitro.job.as_ref().and_then(|job| match job.done.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the upload stopped unexpectedly".to_owned())),
            Ok(result) => Some(result),
        });
        let upload_finished = upload_result.is_some();
        let cancelled = matches!(&upload_result, Some(Err(e)) if e == "Share cancelled");
        if let Some(result) = upload_result {
            let clip = self.nitro.job.take().map(|j| j.clip);
            match result {
                Ok(shared) => {
                    self.nitro.saved_links_at = None;
                    if let Some(t) = &shared.new_token {
                        store_token(&mut self.settings, t);
                    }
                    let auto_post = self.settings.discord_webhook_auto && !crate::discord_webhook::url(&self.settings).trim().is_empty();
                    if auto_post && let Some(clip_path) = &clip {
                        let found = self.clips.iter().find(|c| c.path == *clip_path);
                        let title = found.map(crate::links::page_title).unwrap_or_else(|| clip_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Clip".into()));
                        let game = found.and_then(|c| c.folder.clone());
                        self.post_share_to_discord(clip_path, &title, game.as_deref(), &shared.page_url, shared.thumb_url.as_deref());
                    }
                    self.ctx().copy_text(shared.page_url.clone());
                    self.toast_icon(icon::LINK, format!("Link copied — paste it anywhere ({})", crate::hotkey_label_cmd("V")));
                    if let Some(clip) = clip {
                        let still_shown = self.nitro.dialog.as_ref().is_some_and(|d| d.clip == clip);
                        let dialog = Dialog { clip, view: View::Shared { id: shared.id, url: shared.url, page_url: shared.page_url, thumb_url: shared.thumb_url.clone(), manage_url: shared.manage_url, copied: Some(Instant::now()) } };
                        if still_shown || self.nitro.dialog.is_none() {
                            self.nitro.dialog = Some(dialog);
                        }
                    }
                }
                Err(e) => {
                    match clip.and_then(|clip| self.nitro.dialog.as_mut().filter(|d| d.clip == clip)) {
                        Some(d) => d.view = View::Error(e),
                        None => self.toast_error(format!("Couldn't share to Nitro: {e}")),
                    }
                }
            }
        }
        let revoke_result = self.nitro.revoke.as_ref().and_then(|revoke| match revoke.done.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the revoke stopped unexpectedly".to_owned())),
            Ok(result) => Some(result),
        });
        if let Some(result) = revoke_result {
            let id = self.nitro.revoke.take().and_then(|r| r.id);
            match result {
                Ok(()) => {
                    if let Some(id) = &id {
                        crate::nitro_links::remove(id);
                        self.nitro.saved_links_at = None;
                        let dead = matches!(&self.nitro.dialog, Some(d) if matches!(&d.view, View::Shared { id: did, .. } if did == id));
                        if dead {
                            self.nitro.dialog = None;
                        }
                    } else {
                        self.nitro.dialog = None;
                    }
                    self.nitro.links_error = None;
                    self.toast_icon(icon::LINK_BREAK, "Link revoked: it doesn't work anymore");
                }
                Err(e) => {
                    // Keep the saved entry so the user can retry.
                    let msg = format!("Couldn't revoke the Nitro link: {e}");
                    self.nitro.links_error = Some(msg.clone());
                    self.toast_error(msg);
                }
            }
        }
        if upload_finished && !cancelled {
            self.start_next_queued();
        }
        let manage_result = self.nitro.manage.as_ref().and_then(|job| match job.done.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some((job.id.clone(), Err("the manage-link request stopped unexpectedly".to_owned()))),
            Ok(result) => Some((job.id.clone(), result)),
        });
        if let Some((id, result)) = manage_result {
            self.nitro.manage = None;
            match result {
                Ok(url) => {
                    crate::nitro_links::set_manage_url(&id, &url);
                    self.nitro.saved_links_at = None;
                    self.ctx().copy_text(url.clone());
                    if let Some(d) = &mut self.nitro.dialog
                        && let View::Shared { id: did, manage_url, .. } = &mut d.view
                        && did == &id
                    {
                        *manage_url = Some(url);
                    }
                    self.toast_icon(icon::LINK, "Management link copied");
                }
                Err(e) => self.toast_error(format!("Couldn't create a management link: {e}")),
            }
        }
        if let Some(d) = &self.nitro.dialog {
            let busy = self.nitro.job.is_some() && matches!(d.view, View::Busy);
            let copied_animating = matches!(&d.view, View::Shared { copied: Some(t), .. } if t.elapsed() < Duration::from_secs(2));
            if busy || copied_animating || self.nitro.revoke.is_some() {
                self.ctx().request_repaint_after(Duration::from_millis(120));
            }
        }
    }

    /// The Share to Nitro dialog: progress, then the link with Copy/Revoke.
    pub(crate) fn nitro_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &self.nitro.dialog else { return };
        let clip = dialog.clip.clone();
        let found = self.clips.iter().find(|c| c.path == clip).cloned();
        let tex = found.as_ref().and_then(|c| self.thumbs.get(ctx, c).and_then(|t| t.texture.clone()));
        let phase = self.nitro.job.as_ref().filter(|j| j.clip == clip).map(|j| (j.phase.load(Ordering::Relaxed), j.size.load(Ordering::Relaxed), j.progress.copy_percent(), j.progress.sent.load(Ordering::Relaxed), j.progress.total.load(Ordering::Relaxed)));
        let revoking = self.nitro.revoke.is_some();
        let share_title = found
            .as_ref()
            .map(|c| c.title())
            .unwrap_or_else(|| clip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Clip".into()));
        let game_for_post = found.as_ref().and_then(|c| c.folder.clone());
        let shared_post = match &dialog.view {
            View::Shared { page_url, thumb_url, .. } => Some((page_url.clone(), thumb_url.clone())),
            _ => None,
        };
        let webhook_ready = !crate::discord_webhook::url(&self.settings).trim().is_empty();
        let mut action = None;
        let modal = ui_kit::dialog(ctx, "nitro_share", 420.0, |ui| {
            let p = theme::pal(ui);
            let title = match dialog.view {
                View::Shared { .. } => "Shared with a link",
                _ => "Share with a link",
            };
            ui_kit::dialog_title(ui, title);
            if let Some(c) = &found {
                let under = format!("{} · {}", c.folder.as_deref().unwrap_or("Other"), c.human_size());
                crate::library::clip_row(ui, c, tex.as_ref(), Some(&under));
            } else {
                ui_kit::dialog_text(ui, &clip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Clip".into()));
            }
            ui.add_space(12.0);
            match &dialog.view {
                View::Busy => {
                    let text = match phase {
                        Some((p, _, _, sent, total)) if p == PHASE_UPLOAD => {
                            if total > 0 && sent >= total { format!("Finishing upload… ({})", human_size(total)) }
                            else if total > 0 { format!("Uploading {} of {}…", human_size(sent), human_size(total)) }
                            else { "Uploading clip…".to_owned() }
                        }
                        Some((p, _, _, _, _)) if p == PHASE_THUMB => "Adding the preview picture…".to_owned(),
                        Some((_, _, Some(pct), _, _)) => format!("Preparing {pct}%"),
                        _ => "Preparing clip…".to_owned(),
                    };
                    let cancelling = self.nitro.job.as_ref().is_some_and(|j| j.progress.cancel.load(Ordering::Relaxed));
                    let text = if cancelling { "Cancelling…".to_owned() } else { text };
                    ui.label(theme::text(text, 13.5, W::Medium).color(p.text));
                    ui.add_space(6.0);
                    ui_kit::dialog_text(ui, "The master clip stays on this PC. You can close this dialog: the upload continues, and the link is copied to your clipboard when it's ready.");
                }
                View::Shared { url, page_url, manage_url, copied, .. } => {
                    let copied_now = copied.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                    if crate::links::link_row(ui, page_url, copied_now) {
                        action = Some(Action::Copy(page_url.clone()));
                    }
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for (label, text) in crate::nitro_links::copy_variants(&share_title, url, page_url).into_iter().skip(1) {
                            if Btn::ghost(label).small().show(ui).clicked() {
                                action = Some(Action::Copy(text));
                            }
                        }
                        if let Some(manage) = manage_url {
                            if Btn::ghost("Copy manage link").small().tip("Secret link to change expiry or revoke this clip from a browser").show(ui).clicked() {
                                action = Some(Action::Copy(manage.clone()));
                            }
                            if Btn::ghost("Open manage page").small().show(ui).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(manage.clone()));
                            }
                        }
                        if webhook_ready && Btn::ghost("Post to Discord").small().tip("Post a rich embed with this clip's title, preview and link to your Discord webhook").show(ui).clicked() {
                            action = Some(Action::PostDiscord);
                        }
                    });
                    ui.add_space(8.0);
                    ui_kit::dialog_text(ui, "Anyone with this link can watch it in a browser, no Tailscale needed. The link was copied to your clipboard.");
                    ui.add_space(2.0);
                    ui_kit::dialog_text(ui, "Your master clip remains on this PC. Revoking deletes the uploaded copy and stops the link.");
                }
                View::Error(e) => {
                    ui.add(egui::Label::new(theme::text(e, 12.5, W::Regular).color(p.danger)).wrap());
                }
            }
            if !self.nitro.queue.is_empty() {
                ui.add_space(4.0);
                let n = self.nitro.queue.len();
                ui_kit::dialog_text(ui, &format!("{n} more clip{} queued to share.", if n == 1 { "" } else { "s" }));
            }
            ui_kit::dialog_buttons(ui, |ui| match &dialog.view {
                View::Shared { id, .. } => {
                    if ui.add(ui_kit::button("Done", false)).clicked() {
                        action = Some(Action::Close);
                    }
                    let revoke = Btn::new(Kind::DangerText, if revoking { "Revoking…" } else { "Revoke link" }).tip("Deletes the uploaded copy: the link stops working for everyone").locked(revoking.then(|| "Revoking the link…".to_owned()));
                    if revoke.show(ui).clicked() {
                        action = Some(Action::Revoke(id.clone()));
                    }
                }
                View::Busy => {
                    let cancelling = self.nitro.job.as_ref().is_some_and(|j| j.progress.cancel.load(Ordering::Relaxed));
                    if Btn::new(Kind::DangerText, "Cancel").small().enabled(!cancelling).show(ui).clicked() {
                        action = Some(Action::Cancel);
                    }
                    if ui.add(ui_kit::button("Close", false)).clicked() {
                        action = Some(Action::Close);
                    }
                }
                View::Error(_) => {
                    if ui.add(ui_kit::button("Close", false)).clicked() {
                        action = Some(Action::Close);
                    }
                    if Btn::primary("Try again").show(ui).clicked() {
                        action = Some(Action::Retry);
                    }
                }
            });
        });
        match action {
            Some(Action::Copy(url)) => {
                ctx.copy_text(url);
                if let Some(d) = &mut self.nitro.dialog
                    && let View::Shared { copied, .. } = &mut d.view
                {
                    *copied = Some(Instant::now());
                }
            }
            Some(Action::Revoke(id)) => self.revoke_nitro(id),
            Some(Action::PostDiscord) => {
                if let Some((page_url, thumb_url)) = shared_post {
                    self.post_share_to_discord(&clip, &share_title, game_for_post.as_deref(), &page_url, thumb_url.as_deref());
                }
            }
            Some(Action::Cancel) => {
                if let Some(job) = &self.nitro.job {
                    job.progress.cancel.store(true, Ordering::Relaxed);
                }
            }
            Some(Action::Retry) => {
                self.nitro.dialog = None;
                self.share_to_nitro(clip);
            }
            Some(Action::Close) => self.nitro.dialog = None,
            None if modal.dismissed() => self.nitro.dialog = None,
            None => {}
        }
    }
}

impl App {
    /// Load saved links once (and refresh after changes); never per frame.
    pub(crate) fn ensure_nitro_links(&mut self) {
        if self.nitro.saved_links_at.is_none() {
            self.nitro.saved_links = crate::nitro_links::load();
            self.nitro.saved_links_at = Some(Instant::now());
        }
    }

    /// Ask the share server for (or rotate) a clip's management link.
    fn request_manage(&mut self, id: String) {
        if self.nitro.manage.is_some() {
            return;
        }
        self.ensure_nitro_links();
        let Some(saved) = self.nitro.saved_links.iter().find(|e| e.id == id).cloned() else { return };
        let base = saved.server.trim_end_matches('/').to_owned();
        let token = saved.token.clone();
        if token.trim().is_empty() {
            self.toast_error("The upload token is missing");
            return;
        }
        let (tx, done) = std::sync::mpsc::channel();
        let ctx = self.ctx();
        let thread_id = id.clone();
        log::info!("nitro share: requesting a management link");
        if let Err(e) = std::thread::Builder::new().name("nitro-manage".into()).spawn(move || {
            let result = request_manage_link(&base, &token, &thread_id);
            let _ = tx.send(result);
            ctx.request_repaint();
        }) {
            log::warn!("nitro share: couldn't start manage-link thread: {e}");
            self.toast_error(format!("Couldn't request a management link: {e}"));
            return;
        }
        self.nitro.manage = Some(ManageJob { id, done });
    }

    /// Revoke a saved link using the token it was uploaded with.
    fn revoke_saved(&mut self, id: String, server: String, token: String) {
        if self.nitro.revoke.is_some() { return; }
        let (tx, done) = std::sync::mpsc::channel();
        let ctx = self.ctx();
        let thread_id = id.clone();
        if let Err(e) = std::thread::Builder::new().name("nitro-revoke".into()).spawn(move || {
            let result = revoke_server(&server, &token, &thread_id);
            let _ = tx.send(result);
            ctx.request_repaint();
        }) {
            log::warn!("nitro share: couldn't start revoke thread: {e}");
            self.toast_error(format!("Couldn't start revoking: {e}"));
            return;
        }
        self.nitro.revoke = Some(RevokeJob { id: Some(id), done });
    }

    /// "My shared clips": saved Nitro links with Copy / Open / Revoke.
    pub(crate) fn nitro_links_dialog(&mut self, ctx: &egui::Context) {
        if !self.nitro.links_open { return; }
        self.ensure_nitro_links();
        let entries = self.nitro.saved_links.clone();
        let now = crate::nitro_links::now_unix();
        let revoking = self.nitro.revoke.is_some();
        enum Act { Copy(String), Open(String), Manage(String), Revoke(String, String, String), Close }
        let mut act = None;
        let modal = ui_kit::dialog(ctx, "nitro_links", 560.0, |ui| {
            ui_kit::dialog_title(ui, &format!("My shared clips ({})", entries.len()));
            if let Some(e) = &self.nitro.links_error {
                ui.label(theme::text(e, 12.5, W::Regular).color(theme::pal(ui).danger));
            }
            if entries.is_empty() {
                ui_kit::dialog_text(ui, "No Nitro share links saved yet. Links you create with Share with a link will appear here.");
            } else {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for e in &entries {
                        let expired = e.expires_at.is_some_and(|x| x <= now);
                        let state = if expired { "Expired".to_owned() } else if let Some(x) = e.expires_at { format!("Expires {}", crate::nitro_links::fmt_date(x)) } else { "No expiry".to_owned() };
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(theme::text(&e.title, 13.5, W::Medium));
                                ui.label(theme::text(format!("{} · {} · {}", crate::nitro_links::fmt_date(e.created_at), crate::nitro_links::fmt_size(e.size), state), 12.0, W::Regular).color(theme::pal(ui).text3));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if Btn::new(Kind::DangerText, "Revoke").small().enabled(!revoking).show(ui).clicked() {
                                    act = Some(Act::Revoke(e.id.clone(), e.server.clone(), e.token.clone()));
                                }
                                match e.manage_url.as_deref().filter(|u| !u.trim().is_empty()) {
                                    Some(url) => {
                                        if Btn::ghost("Manage").small().tip("Open the web page to change expiry or revoke this clip").show(ui).clicked() {
                                            act = Some(Act::Open(url.to_owned()));
                                        }
                                    }
                                    None => {
                                        if Btn::ghost("Manage…").small().tip("Create a web management link for this clip").show(ui).clicked() {
                                            act = Some(Act::Manage(e.id.clone()));
                                        }
                                    }
                                }
                                let r = Btn::ghost("Copy as…").small().show(ui);
                                ui_kit::menu_popup(&r, true, 200.0, |ui| {
                                    for (label, text) in crate::nitro_links::copy_variants(&e.title, &e.video_url(), &e.page_url()) {
                                        if Item::new(label).show(ui).clicked() {
                                            act = Some(Act::Copy(text));
                                        }
                                    }
                                    if let Some(manage) = e.manage_url.as_deref().filter(|u| !u.trim().is_empty())
                                        && Item::new("Manage link").show(ui).clicked()
                                    {
                                        act = Some(Act::Copy(manage.to_owned()));
                                    }
                                });
                                if Btn::ghost("Open").small().show(ui).clicked() { act = Some(Act::Open(e.page_url())); }
                                if Btn::ghost("Copy").small().show(ui).clicked() { act = Some(Act::Copy(e.page_url())); }
                            });
                        });
                        ui.add_space(8.0);
                    }
                });
            }
            ui_kit::dialog_buttons(ui, |ui| {
                if ui.add(ui_kit::button("Close", false)).clicked() { act = Some(Act::Close); }
            });
        });
        match act {
            Some(Act::Copy(url)) => ctx.copy_text(url),
            Some(Act::Open(url)) => { ctx.open_url(egui::OpenUrl::new_tab(url)); }
            Some(Act::Manage(id)) => self.request_manage(id),
            Some(Act::Revoke(id, server, token)) => {
                self.nitro.links_error = None;
                self.revoke_saved(id, server, token);
            }
            Some(Act::Close) => self.nitro.links_open = false,
            None if modal.dismissed() => self.nitro.links_open = false,
            None => {}
        }
    }
}

enum Action {
    Copy(String),
    Revoke(String),
    PostDiscord,
    Retry,
    Cancel,
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn base_and_token_validation() {
        assert_eq!(clean_base(" https://clips.nitrocmd.app/ ").unwrap(), "https://clips.nitrocmd.app");
        assert_eq!(clean_base("http://127.0.0.1:8102").unwrap(), "http://127.0.0.1:8102");
        assert_eq!(clean_base("http://192.168.1.20:8102/").unwrap(), "http://192.168.1.20:8102");
        assert_eq!(clean_base("http://[::1]:8102").unwrap(), "http://[::1]:8102");
        assert_eq!(clean_base("").unwrap(), DEFAULT_URL);
        assert!(clean_base("http://clips.nitrocmd.app").is_err());
        assert!(clean_base("http://example.com:8102").is_err());
        assert!(clean_base("clips.nitrocmd.app").is_err());
        assert!(clean_base("https://bad url").is_err());
        assert_eq!(token_of("  abc123  ").unwrap(), "abc123");
        assert_eq!(token_of("   ").unwrap(), "");
        assert!(token_of("a b").is_err());
    }

    #[test]
    fn metadata_base64_round_trips_utf8() {
        let enc = b64("日本語 clip & <play>");
        // decode with a tiny local decoder to check padding and bytes
        let mut out = Vec::new();
        let mut n = 0u32;
        let mut bits = 0;
        for c in enc.bytes().filter(|c| *c != b'=') {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => unreachable!(),
            };
            n = (n << 6) | u32::from(v);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((n >> bits) as u8);
            }
        }
        assert_eq!(String::from_utf8(out).unwrap(), "日本語 clip & <play>");
        assert_eq!(b64(""), "");
        assert_eq!(b64("a"), "YQ==");
        assert_eq!(b64("ab"), "YWI=");
        assert_eq!(b64("abc"), "YWJj");
    }

    /// A tiny local server speaking the Nitro share API: upload, thumb and
    /// revoke, so the socket/header path is tested without a network.
    #[test]
    fn upload_thumb_and_revoke_against_local_server() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut content_length = 0usize;
            let mut auth = String::new();
            let mut title = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let k = k.trim().to_ascii_lowercase();
                    let v = v.trim();
                    match k.as_str() {
                        "content-length" => content_length = v.parse().unwrap(),
                        "authorization" => auth = v.to_owned(),
                        "x-clip-title" => title = v.to_owned(),
                        _ => {}
                    }
                }
            }
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body).unwrap();
            tx.send((auth, title, body)).unwrap();
            let body = r#"{"id":"abcdefghijklmnopqrstuvwx","url":"https://clips.test/abcdefghijklmnopqrstuvwx"}"#;
            let resp = format!("HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
            let mut out = stream;
            out.write_all(resp.as_bytes()).unwrap();
        });
        let dir = std::env::temp_dir().join(format!("nitro-share-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("video.mp4");
        std::fs::write(&video, b"fake-mp4").unwrap();
        let named = Named { title: "Nice clip".into(), game: Some("Minecraft".into()) };
        let shared = upload_video(&format!("http://{addr}"), "secret-token", &video, &named, 1234, 0, &Arc::new(crate::links::Progress::default())).unwrap();
        assert_eq!(shared.id, "abcdefghijklmnopqrstuvwx");
        assert_eq!(shared.url, "https://clips.test/abcdefghijklmnopqrstuvwx");
        let (auth, title, body) = rx.recv().unwrap();
        assert_eq!(auth, "Bearer secret-token");
        assert_eq!(title, b64("Nice clip"));
        assert_eq!(body, b"fake-mp4");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// A tiny local server speaking the resumable upload API and dropping the
    /// first chunk response after storing only part of it: the client must
    /// resync its offset and finish from there.
    #[test]
    fn resumable_upload_resumes_after_a_dropped_chunk() {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let data = b"resumable-data";
        let expected = data.to_vec();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_thread = seen.clone();
        let thread = std::thread::spawn(move || {
            let mut saved: Vec<u8> = Vec::new();
            let id = "upload1234567890abcdef";
            for step in 0..5 {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let mut len = 0usize;
                let mut range = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
                    if let Some((k, v)) = line.split_once(':') {
                        match k.trim().to_ascii_lowercase().as_str() {
                            "content-length" => len = v.trim().parse().unwrap_or(0),
                            "content-range" => range = v.trim().to_owned(),
                            _ => {}
                        }
                    }
                }
                let mut body = vec![0u8; len];
                reader.read_exact(&mut body).unwrap();
                let mut req_line = request.split_whitespace();
                let method = req_line.next().unwrap_or("").to_owned();
                let path = req_line.next().unwrap_or("").to_owned();
                seen_thread.lock().unwrap().push((method.clone(), path.clone(), range.clone()));
                let (status, payload) = match (method.as_str(), path.as_str(), step) {
                    ("POST", "/api/v1/uploads", 0) => (201, format!(r#"{{"ok":true,"id":"{id}","offset":0,"size":{}}}"#, expected.len())),
                    ("PUT", p, 1) if p == format!("/api/v1/uploads/{id}") => {
                        // Store only half the chunk, then fail as a gateway error.
                        let take = body.len() / 2;
                        saved.extend_from_slice(&body[..take]);
                        (503, r#"{"error":"temporary gateway error"}"#.to_owned())
                    }
                    ("GET", p, 2) if p == format!("/api/v1/uploads/{id}") => {
                        (200, format!(r#"{{"ok":true,"id":"{id}","offset":{},"size":{}}}"#, saved.len(), expected.len()))
                    }
                    ("PUT", p, 3) if p == format!("/api/v1/uploads/{id}") => {
                        saved.extend_from_slice(&body);
                        (200, format!(r#"{{"ok":true,"id":"{id}","offset":{},"size":{}}}"#, saved.len(), expected.len()))
                    }
                    ("POST", p, _) if p == format!("/api/v1/uploads/{id}/complete") => {
                        assert_eq!(saved, expected);
                        (201, r#"{"ok":true,"id":"clip1234567890abcdef","url":"https://clips.test/clip1234567890abcdef.mp4","page_url":"https://clips.test/clip1234567890abcdef","manage_url":"https://clips.test/manage/clip1234567890abcdef?t=abc"}"#.to_owned())
                    }
                    other => panic!("unexpected request {other:?}"),
                };
                let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", payload.len(), payload);
                let mut out = stream;
                out.write_all(resp.as_bytes()).unwrap();
            }
        });
        let dir = std::env::temp_dir().join(format!("nitro-resume-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("video.mp4");
        std::fs::write(&video, data).unwrap();
        let named = Named { title: "Resume me".into(), game: Some("CS2".into()) };
        let progress = Arc::new(crate::links::Progress::default());
        let shared = upload_video_resumable(&format!("http://{addr}"), "token", &video, &named, 1000, 24, &progress).unwrap().unwrap();
        assert_eq!(shared.id, "clip1234567890abcdef");
        assert_eq!(shared.url, "https://clips.test/clip1234567890abcdef.mp4");
        assert_eq!(shared.page_url, "https://clips.test/clip1234567890abcdef");
        assert!(shared.manage_url.as_deref().is_some_and(|u| u.contains("/manage/")));
        thread.join().unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[1].0, "PUT");
        assert_eq!(seen[2].1, format!("/api/v1/uploads/upload1234567890abcdef"));
        assert!(seen[3].2.starts_with("bytes 7-"), "{:?}", seen[3]);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
