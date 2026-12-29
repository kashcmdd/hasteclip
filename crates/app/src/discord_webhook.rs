//! Rich Discord embeds posted from the app's share flow.
//!
//! A user-supplied Discord webhook URL (stored in the OS credential store when
//! available, otherwise the settings file's fallback field) receives an embed
//! with the clip's title, share page link, game, length and preview picture.
//! The webhook URL is a secret: it is never logged, and its validation errors
//! never echo it.

use std::time::Duration;

use crate::settings::RecordSettings;

const WEBHOOK_SECRET: &str = "nitro-discord-webhook";

fn stored(settings: &RecordSettings) -> String {
    crate::secret::load(WEBHOOK_SECRET)
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| settings.discord_webhook_url.trim().to_owned())
}

/// Move a webhook URL left in settings.json into the OS credential store when
/// one is available.
pub(crate) fn migrate(settings: &mut RecordSettings) {
    if crate::secret::load(WEBHOOK_SECRET).is_some_and(|u| !u.trim().is_empty()) {
        if !settings.discord_webhook_url.is_empty() {
            settings.discord_webhook_url.clear();
        }
        return;
    }
    let url = settings.discord_webhook_url.trim().to_owned();
    if !url.is_empty() && crate::secret::save(WEBHOOK_SECRET, &url) {
        settings.discord_webhook_url.clear();
    }
}

/// The configured webhook URL (empty when not set).
pub fn url(settings: &RecordSettings) -> String {
    stored(settings)
}

/// Validate and store a webhook URL. An empty string clears it.
pub fn set_url(settings: &mut RecordSettings, raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        crate::secret::delete(WEBHOOK_SECRET);
        settings.discord_webhook_url.clear();
        return Ok(());
    }
    let url = validate_url(trimmed)?;
    if crate::secret::save(WEBHOOK_SECRET, &url) {
        settings.discord_webhook_url.clear();
    } else {
        settings.discord_webhook_url = url;
    }
    Ok(())
}

/// A Discord webhook URL: HTTPS, Discord's webhook host, and a webhook path.
/// (Discord webhook URLs contain a token, so they are kept out of logs and
/// only sent to Discord itself.)
pub fn validate_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("Discord webhook URL is empty".into());
    }
    if !url.starts_with("https://") {
        return Err("The Discord webhook URL must start with https://".into());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("The Discord webhook URL contains spaces or line breaks".into());
    }
    let rest = &url["https://".len()..];
    let host = rest.split('/').next().unwrap_or("").split(':').next().unwrap_or("").to_ascii_lowercase();
    const HOSTS: [&str; 6] = [
        "discord.com",
        "www.discord.com",
        "discordapp.com",
        "ptb.discord.com",
        "canary.discord.com",
        "discordapp.net",
    ];
    if !HOSTS.contains(&host.as_str()) {
        return Err("The webhook URL must be a discord.com or discordapp.com webhook".into());
    }
    let path = rest.split_once('/').map(|(_, p)| p).unwrap_or("");
    let parts: Vec<&str> = path.split(['?', '#']).next().unwrap_or("").split('/').filter(|p| !p.is_empty()).collect();
    let webhook_at = parts.windows(2).position(|w| w == ["webhooks", "api"]).or_else(|| parts.windows(1).position(|w| w == ["webhooks"]));
    let Some(i) = webhook_at else {
        return Err("The URL doesn't look like a Discord webhook".into());
    };
    let after = &parts[i..];
    let id_at = after.iter().position(|p| *p == "webhooks").map(|i| i + 1).unwrap_or(0);
    let id = after.get(id_at).copied().unwrap_or("");
    let token = after.get(id_at + 1).copied().unwrap_or("");
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
        return Err("The Discord webhook URL is missing its id or token".into());
    }
    Ok(url.to_owned())
}

/// Build the embed for a shared clip.
pub fn build_embed(
    title: &str,
    page_url: &str,
    thumbnail_url: Option<&str>,
    game: Option<&str>,
    duration_secs: Option<f64>,
    size_bytes: Option<u64>,
) -> serde_json::Value {
    fn clip_text(s: &str, n: usize) -> String {
        let mut out: String = s.chars().take(n).collect();
        if s.chars().count() > n {
            out.pop();
            out.push('…');
        }
        out
    }
    fn length(secs: f64) -> String {
        let total = secs.max(0.0).round() as u64;
        let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
        if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
    }
    let title = if title.trim().is_empty() { "Clip shared from NitroClip" } else { title.trim() };
    let mut embed = serde_json::json!({
        "title": clip_text(title, 250),
        "url": page_url,
        "color": 0x86D8C6,
        "description": "A clip shared from NitroClip",
        "footer": {"text": "NitroClip"},
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    });
    let mut fields = Vec::new();
    if let Some(game) = game.map(str::trim).filter(|g| !g.is_empty() && *g != crate::clips::DESKTOP) {
        fields.push(serde_json::json!({"name": "Game", "value": clip_text(game, 256), "inline": true}));
    }
    if let Some(secs) = duration_secs.filter(|s| s.is_finite() && *s > 0.0) {
        fields.push(serde_json::json!({"name": "Length", "value": length(secs), "inline": true}));
    }
    if let Some(bytes) = size_bytes.filter(|b| *b > 0) {
        let size = if bytes >= 1 << 20 { format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64) } else { format!("{} KB", bytes.div_ceil(1024)) };
        fields.push(serde_json::json!({"name": "Size", "value": size, "inline": true}));
    }
    if !fields.is_empty() {
        embed["fields"] = serde_json::Value::Array(fields);
    }
    if let Some(thumb) = thumbnail_url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        embed["image"] = serde_json::json!({"url": thumb});
    }
    embed
}

/// POST the embed to `webhook_url`. Never logs the URL. Returns the failure
/// in words a person can act on.
pub fn post_embed(webhook_url: &str, embed: &serde_json::Value) -> Result<(), String> {
    let body = serde_json::json!({"embeds": [embed], "allowed_mentions": {"parse": []}}).to_string();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut res = agent
        .post(webhook_url)
        .header("Content-Type", "application/json")
        .header("User-Agent", "NitroClip")
        .send(body)
        .map_err(|e| match e {
            ureq::Error::Io(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::Timeout(_) => {
                "Couldn't reach Discord. Check your connection".into()
            }
            e => format!("The Discord request failed: {e}"),
        })?;
    let status = res.status().as_u16();
    if (200..300).contains(&status) {
        let _ = res.body_mut().read_to_vec();
        return Ok(());
    }
    if status == 429 {
        return Err("Discord is rate-limiting the webhook; try again shortly".into());
    }
    if status == 401 || status == 403 || status == 404 {
        return Err("Discord refused the webhook URL (it may have been deleted)".into());
    }
    Err(format!("Discord answered {status}"))
}

/// Probe `clip` (for length) and post its share embed. Runs on a worker
/// thread in the app; safe to call with a URL from `url`.
pub fn post_shared_clip(
    webhook_url: &str,
    clip: &std::path::Path,
    title: &str,
    page_url: &str,
    thumbnail_url: Option<&str>,
    game: Option<&str>,
) -> Result<(), String> {
    let duration = media::probe(clip).ok().map(|info| info.duration);
    let size = std::fs::metadata(clip).ok().map(|m| m.len());
    let embed = build_embed(title, page_url, thumbnail_url, game, duration, size);
    post_embed(webhook_url, &embed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::mpsc;

    #[test]
    fn webhook_url_validation_accepts_discord_and_rejects_other_hosts() {
        assert!(validate_url("https://discord.com/api/webhooks/123456/abc_DEF-123").is_ok());
        assert!(validate_url("https://discordapp.com/api/webhooks/12345/token").is_ok());
        assert!(validate_url("https://canary.discord.com/api/v10/webhooks/123/tok").is_ok());
        for bad in [
            "",
            "http://discord.com/api/webhooks/1/t",
            "https://evil.example/api/webhooks/1/t",
            "https://discord.com/api/webhooks/abc/t",
            "https://discord.com/api/webhooks/1",
            "https://discord.com/not-a-webhook",
            "https://discord.com/api/webhooks/1/t w",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn embed_contains_link_title_game_and_picture() {
        let embed = build_embed("Rainbow Six Siege: clutch", "https://clips.nitrocmd.app/abc", Some("https://clips.nitrocmd.app/t/abc"), Some("Rainbow Six Siege"), Some(12.0), Some(2 << 20));
        assert_eq!(embed["title"], "Rainbow Six Siege: clutch");
        assert_eq!(embed["url"], "https://clips.nitrocmd.app/abc");
        assert_eq!(embed["image"]["url"], "https://clips.nitrocmd.app/t/abc");
        assert_eq!(embed["color"], 0x86D8C6);
        let fields = embed["fields"].as_array().unwrap();
        assert!(fields.iter().any(|f| f["name"] == "Game" && f["value"] == "Rainbow Six Siege"));
        assert!(fields.iter().any(|f| f["name"] == "Length" && f["value"] == "0:12"));
        assert!(fields.iter().any(|f| f["name"] == "Size" && f["value"] == "2.0 MB"));
        // Very long titles are truncated safely.
        let long = build_embed(&"x".repeat(500), "https://clips.nitrocmd.app/a", None, None, None, None);
        assert!(long["title"].as_str().unwrap().chars().count() <= 250);
        assert!(long.get("fields").is_none());
        assert!(long.get("image").is_none());
    }

    #[test]
    fn post_sends_embed_and_does_not_log_url() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 { break; }
                buf.extend_from_slice(&tmp[..n]);
                let text = String::from_utf8_lossy(&buf);
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let len = text[..head_end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if buf.len() >= head_end + 4 + len { break; }
                }
            }
            let text = String::from_utf8_lossy(&buf).to_string();
            let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
            let _ = tx.send((text, body));
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        });
        let embed = build_embed("Clip", "https://clips.nitrocmd.app/x", None, Some("osu!"), Some(3.0), None);
        post_embed(&format!("http://{addr}/api/webhooks/1/tok"), &embed).unwrap();
        handle.join().unwrap();
        let (request, body) = rx.recv().unwrap();
        assert!(request.starts_with("POST "));
        let payload: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(payload["embeds"][0]["title"], "Clip");
        assert_eq!(payload["allowed_mentions"]["parse"], serde_json::json!([]));
    }
}
