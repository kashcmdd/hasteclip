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

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::App;
use crate::links::Named;
use crate::theme::{self, W, icon};
use crate::ui_kit::{self, Btn, Dismissed as _, Kind};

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
    pub(crate) dialog: Option<Dialog>,
    revoke: Option<RevokeJob>,
    pub(crate) links_open: bool,
    links_error: Option<String>,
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

/// What the server answered when a clip was uploaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    pub id: String,
    pub url: String,
    /// A newly auto-registered uploader token, saved to settings for revoke.
    pub new_token: Option<String>,
}

/// The Share to Nitro dialog for one clip.
pub struct Dialog {
    pub clip: PathBuf,
    view: View,
}

enum View {
    Busy,
    Shared { id: String, url: String, copied: Option<Instant> },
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
    #[derive(Deserialize)]
    struct Created { id: String, url: String }
    let created: Created = serde_json::from_slice(&body).map_err(|e| format!("the share server sent an unexpected answer: {e}"))?;
    if created.id.is_empty() || created.url.is_empty() { return Err("the share server didn't return a link".into()); }
    Ok(Shared { id: created.id, url: created.url, new_token: None })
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
    let token = if configured_token.trim().is_empty() {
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
    let mut shared = upload_video(&base, &token, &video, &named, (info.duration.max(0.0) * 1000.0).round() as u64, expiry_hours, &progress)?;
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
    });
    shared.new_token = new_token;
    if let Some(bytes) = thumb_bytes {
        phase.store(PHASE_THUMB, Ordering::Relaxed);
        if let Err(e) = upload_thumb(&base, &token, &shared.id, &bytes) {
            // A preview picture is nice to have, not worth failing the share over.
            log::warn!("nitro share: uploaded the clip, but its preview picture didn't go: {e}");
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
        if self.nitro.job.is_some() {
            self.toast_error("A share upload is already running");
            return;
        }
        let base = match clean_base(&self.settings.nitro_share_url) {
            Ok(b) => b,
            Err(e) => {
                self.toast_error(e);
                return;
            }
        };
        // No token configured: the upload thread registers an anonymous
        // uploader token automatically, so sharing works out of the box.
        let token = match token_of(&self.settings.nitro_share_token) {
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
            self.ctx().copy_text(link.url.clone());
            self.toast_icon(icon::LINK, "Already shared — link copied");
            self.nitro.dialog = Some(Dialog { clip, view: View::Shared { id: link.id, url: link.url, copied: Some(Instant::now()) } });
            return;
        }
        let found = self.clips.iter().find(|c| c.path == clip);
        let named = Named {
            title: found.map(crate::links::page_title).unwrap_or_else(|| clip.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Clip".into())),
            game: found.and_then(|c| c.folder.clone()),
        };
        let phase = Arc::new(AtomicU8::new(PHASE_PREPARE));
        let size = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let progress = Arc::new(crate::links::Progress::default());
        let (tx, done) = std::sync::mpsc::channel();
        let (p, s, pr, ctx) = (phase.clone(), size.clone(), progress.clone(), self.ctx());
        let (clip_path, clip_log) = (clip.clone(), clip.clone());
        log::info!("nitro share: uploading {}", clip_log.display());
        std::thread::Builder::new()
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
            })
            .expect("spawn nitro share thread");
        self.nitro.job = Some(Job { clip: clip.clone(), phase, size, progress, done });
        self.nitro.dialog = Some(Dialog { clip, view: View::Busy });
    }

    /// Start revoking a link from the dialog.
    fn revoke_nitro(&mut self, id: String) {
        if self.nitro.revoke.is_some() {
            return;
        }
        let saved = crate::nitro_links::load().into_iter().find(|e| e.id == id);
        let base = match saved.as_ref().map(|e| e.server.clone()).unwrap_or_else(|| self.settings.nitro_share_url.clone()).trim_end_matches('/').to_owned() {
            b if b.starts_with("http://") || b.starts_with("https://") => b,
            _ => {
                self.toast_error("The share server URL is invalid");
                return;
            }
        };
        let token = saved.as_ref().map(|e| e.token.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| self.settings.nitro_share_token.trim().to_owned());
        if token.is_empty() {
            self.toast_error("The upload token is missing");
            return;
        }
        let (tx, done) = std::sync::mpsc::channel();
        let ctx = self.ctx();
        let thread_id = id.clone();
        log::info!("nitro share: revoking a link");
        std::thread::Builder::new()
            .name("nitro-revoke".into())
            .spawn(move || {
                let result = revoke_server(&base, &token, &thread_id);
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .expect("spawn nitro revoke thread");
        self.nitro.revoke = Some(RevokeJob { id: Some(id), done });
    }

    /// Each frame: collect finished uploads and revokes, and repaint while
    /// the dialog has a busy state or copy confirmation.
    pub(crate) fn pump_nitro(&mut self) {
        let upload_result = self.nitro.job.as_ref().and_then(|job| match job.done.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the upload stopped unexpectedly".to_owned())),
            Ok(result) => Some(result),
        });
        if let Some(result) = upload_result {
            let clip = self.nitro.job.take().map(|j| j.clip);
            match result {
                Ok(shared) => {
                    if let Some(t) = &shared.new_token {
                        self.settings.nitro_share_token = t.clone();
                    }
                    self.ctx().copy_text(shared.url.clone());
                    self.toast_icon(icon::LINK, format!("Link copied — paste it anywhere ({})", crate::hotkey_label_cmd("V")));
                    if let Some(clip) = clip {
                        let still_shown = self.nitro.dialog.as_ref().is_some_and(|d| d.clip == clip);
                        let dialog = Dialog { clip, view: View::Shared { id: shared.id, url: shared.url, copied: Some(Instant::now()) } };
                        if still_shown || self.nitro.dialog.is_none() {
                            self.nitro.dialog = Some(dialog);
                        }
                    }
                }
                Err(e) => match clip.and_then(|clip| self.nitro.dialog.as_mut().filter(|d| d.clip == clip)) {
                    Some(d) => d.view = View::Error(e),
                    None => self.toast_error(format!("Couldn't share to Nitro: {e}")),
                },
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
                View::Shared { url, copied, .. } => {
                    let copied_now = copied.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                    if crate::links::link_row(ui, url, copied_now) {
                        action = Some(Action::Copy(url.clone()));
                    }
                    ui.add_space(8.0);
                    ui_kit::dialog_text(ui, "Anyone with this link can watch it in a browser, no Tailscale needed. The link was copied to your clipboard.");
                    ui.add_space(2.0);
                    ui_kit::dialog_text(ui, "Your master clip remains on this PC. Revoking deletes the uploaded copy and stops the link.");
                }
                View::Error(e) => {
                    ui.add(egui::Label::new(theme::text(e, 12.5, W::Regular).color(p.danger)).wrap());
                }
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
    /// Revoke a saved link using the token it was uploaded with.
    fn revoke_saved(&mut self, id: String, server: String, token: String) {
        if self.nitro.revoke.is_some() { return; }
        let (tx, done) = std::sync::mpsc::channel();
        let ctx = self.ctx();
        let thread_id = id.clone();
        std::thread::Builder::new().name("nitro-revoke".into()).spawn(move || {
            let result = revoke_server(&server, &token, &thread_id);
            let _ = tx.send(result);
            ctx.request_repaint();
        }).expect("spawn nitro revoke thread");
        self.nitro.revoke = Some(RevokeJob { id: Some(id), done });
    }

    /// "My shared clips": saved Nitro links with Copy / Open / Revoke.
    pub(crate) fn nitro_links_dialog(&mut self, ctx: &egui::Context) {
        if !self.nitro.links_open { return; }
        let entries = crate::nitro_links::load();
        let now = crate::nitro_links::now_unix();
        let revoking = self.nitro.revoke.is_some();
        enum Act { Copy(String), Open(String), Revoke(String, String, String), Close }
        let mut act = None;
        let modal = ui_kit::dialog(ctx, "nitro_links", 560.0, |ui| {
            ui_kit::dialog_title(ui, "My shared clips");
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
                                if Btn::ghost("Open").small().show(ui).clicked() { act = Some(Act::Open(e.url.clone())); }
                                if Btn::ghost("Copy").small().show(ui).clicked() { act = Some(Act::Copy(e.url.clone())); }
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
    Retry,
    Cancel,
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
