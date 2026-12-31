//! User-initiated crash and log export: a zip with the last few sessions'
//! logs, system and version information, and a copy of the settings with
//! every secret removed, ready to attach to a bug report.
//!
//! Nothing is uploaded or sent anywhere: the person previews the bundle's
//! contents, picks where to save it and decides whom to give it to. Logs
//! already keep keys and tokens out (see `capture::logging`), and this adds a
//! second pass replacing configured secrets from settings, the license key
//! and credential stores, link tokens/manage URLs, plus token/URL/header
//! shapes and user paths that could still appear in a crash line. Settings
//! JSON is redacted by field name and through the same text scrubber.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::settings::RecordSettings;

/// How much of each log is kept: the newest part, where a crash's last lines
/// are. Older sessions are capped so a bundle stays small enough to attach.
const MAX_LOG_BYTES: u64 = 4 << 20;
/// How many rotated sessions go in (this one and the four before).
const LOG_SESSIONS: usize = 5;
/// How many characters of each entry the preview shows.
const PREVIEW_CHARS: usize = 1200;

/// A file name for a new bundle: `nitroclip-diagnostics-YYYYMMDD-HHMMSS.zip`.
pub fn suggested_name() -> String {
    format!("nitroclip-diagnostics-{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S"))
}

/// One entry shown in the pre-save preview.
#[derive(Debug, Clone)]
pub struct PreviewEntry {
    pub name: String,
    pub size: usize,
    pub text: String,
}

/// What the zip will hold, previewed before choosing a save location.
#[derive(Debug, Clone)]
pub struct Preview {
    pub entries: Vec<PreviewEntry>,
}

/// Build the preview from the app's log folder.
pub fn preview(settings: &RecordSettings) -> Result<Preview, String> {
    let logs = crate::logfile::dir().unwrap_or_default();
    preview_from(&logs, settings)
}

/// Like [`preview`], with the log folder given.
pub fn preview_from(log_dir: &Path, settings: &RecordSettings) -> Result<Preview, String> {
    let entries = bundle_entries(log_dir, settings)?;
    Ok(Preview {
        entries: entries
            .iter()
            .map(|(name, bytes)| {
                let mut text: String = String::from_utf8_lossy(bytes).chars().take(PREVIEW_CHARS).collect();
                if text.len() < bytes.len() {
                    text.push_str(&format!("\n… ({} bytes total)", bytes.len()));
                }
                PreviewEntry { name: name.clone(), size: bytes.len(), text }
            })
            .collect(),
    })
}

/// Write the diagnostics bundle for `settings` to `out`. Reads logs from the
/// app's log folder (`logfile::dir`, or a test instance's folder).
pub fn export(out: &Path, settings: &RecordSettings) -> Result<PathBuf, String> {
    let logs = crate::logfile::dir().unwrap_or_default();
    export_from(&logs, out, settings)
}

/// Like [`export`], with the log folder given (tests and crash tools).
pub fn export_from(log_dir: &Path, out: &Path, settings: &RecordSettings) -> Result<PathBuf, String> {
    let out = if out.extension().is_none() { out.with_extension("zip") } else { out.to_path_buf() };
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't create {}: {e}", parent.display()))?;
    }
    let entries = bundle_entries(log_dir, settings)?;
    let partial = out.with_extension("zip.part");
    let file = std::fs::File::create(&partial).map_err(|e| format!("Couldn't create {}: {e}", partial.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let result = (|| -> Result<(), String> {
        for (name, bytes) in &entries {
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    std::fs::rename(&partial, &out).map_err(|e| format!("Couldn't finish {}: {e}", out.display()))?;
    log::info!("diagnostics bundle saved to {}", out.display());
    Ok(out)
}

fn bundle_entries(log_dir: &Path, settings: &RecordSettings) -> Result<Vec<(String, Vec<u8>)>, String> {
    let secrets = secret_values(settings);
    let mut entries = Vec::new();
    let version = env!("CARGO_PKG_VERSION");
    let build = crate::feedback::version(version);
    let system = scrub_text(&crate::logfile::system(), &secrets);
    let now = chrono::Local::now().to_rfc3339();
    let bundle = serde_json::to_string_pretty(&serde_json::json!({
        "format": 1,
        "app": "NitroClip",
        "version": version,
        "build": build,
        "created_at": now,
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "system": system,
        "logs": LOG_SESSIONS,
    }))
    .map_err(|e| e.to_string())?;
    entries.push(("bundle.json".to_owned(), bundle.into_bytes()));
    let summary = format!(
        "NitroClip diagnostics bundle\n\nVersion: {version}\nBuild: {build}\nSystem: {system}\nCreated: {now}\n\nFiles:\n- bundle.json: this summary and machine-readable metadata\n- settings-redacted.json: settings with secrets and user paths removed\n- logs/nitroclip*.log: the latest sessions (oldest last), scrubbed\n\nNo clips, license key, account tokens, share tokens, stream keys, webhook URLs or manage links are included. Review the preview before sharing.\n"
    );
    entries.push(("report.txt".to_owned(), summary.into_bytes()));
    let redacted = redacted_settings(settings);
    entries.push(("settings-redacted.json".to_owned(), redacted.into_bytes()));
    for back in 0..LOG_SESSIONS {
        let name = crate::logfile::file_name(back);
        let path = log_dir.join(&name);
        let Ok(mut file) = std::fs::File::open(&path) else { continue };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut bytes = Vec::new();
        if len > MAX_LOG_BYTES {
            use std::io::Seek;
            let _ = file.seek(std::io::SeekFrom::Start(len - MAX_LOG_BYTES));
            let _ = file.read_to_end(&mut bytes);
            // Drop half a line at the start of a truncated tail.
            if let Some(at) = bytes.iter().position(|b| *b == b'\n') {
                bytes.drain(..=at);
            }
            let mut trimmed = format!("[earlier {} bytes omitted]\n", len - MAX_LOG_BYTES + 1).into_bytes();
            trimmed.extend_from_slice(&bytes);
            bytes = trimmed;
        } else {
            let _ = file.read_to_end(&mut bytes);
        }
        let text = scrub_text(&String::from_utf8_lossy(&bytes), &secrets);
        entries.push((format!("logs/{name}"), text.into_bytes()));
    }
    Ok(entries)
}

/// The settings JSON with secret fields replaced by `"[redacted]"`, token
/// shapes removed, and user paths shortened to `<user>`.
pub fn redacted_settings(settings: &RecordSettings) -> String {
    let mut value: serde_json::Value = serde_json::from_str(&settings.to_json()).unwrap_or(serde_json::Value::Null);
    redact_value(&mut value);
    let json = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
    scrub_text(&json, &secret_values(settings))
}

fn redact_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                let lower = key.to_ascii_lowercase();
                let secret_field = lower.contains("token") || lower.contains("secret") || lower.contains("password") || lower.contains("webhook_url") || lower.contains("manage_url") || lower == "key" && child.is_string();
                if secret_field && child.is_string() {
                    let keep_empty = child.as_str().is_some_and(str::is_empty);
                    if !keep_empty {
                        *child = serde_json::Value::String("[redacted]".into());
                    }
                } else {
                    redact_value(child);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(redact_value),
        _ => {}
    }
}

/// Secrets configured in settings, the OS credential store, and saved share
/// links, which must never appear in a bundle.
fn secret_values(settings: &RecordSettings) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && !out.iter().any(|x: &String| x == s) {
            out.push(s.to_owned());
        }
    };
    push(&settings.nitro_share_token);
    push(&settings.discord_webhook_url);
    for d in &settings.stream.destinations {
        push(&d.key);
    }
    if let Some(key) = crate::license_client::load_key() {
        push(&key);
    }
    if let Some(token) = crate::secret::load("nitro-share-token") {
        push(&token);
    }
    for name in ["session", "session-dev"] {
        if let Some(token) = crate::secret::load(name) {
            push(&token);
        }
    }
    // Saved Nitro share links: tokens and manage URLs, whether on disk or in
    // the credential store (read without migrating or rewriting the file).
    if let Some(path) = dirs::config_dir().map(|d| d.join("nitroclip").join("nitro_links.json"))
        && let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&raw)
    {
        for e in list {
            if let Some(token) = e.get("token").and_then(|v| v.as_str()) {
                push(token);
            }
            if let Some(manage) = e.get("manage_url").and_then(|v| v.as_str()) {
                push(manage);
            }
            if let Some(id) = e.get("id").and_then(|v| v.as_str()) {
                for prefix in ["nitro-link-token-", "nitro-link-manage-"] {
                    if let Some(v) = crate::secret::load(&format!("{prefix}{id}")) {
                        push(&v);
                    }
                }
            }
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.len()));
    out
}

/// Replace configured secrets, token/header/URL shapes and user paths.
fn scrub_text(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    for secret in secrets {
        if !secret.is_empty() && out.contains(secret) {
            out = out.replace(secret, "[redacted]");
        }
    }
    out = scrub_bearer(&out);
    out = scrub_webhooks(&out);
    out = scrub_uploader_tokens(&out);
    out = scrub_manage_cookies(&out);
    out = scrub_query_secrets(&out);
    out = scrub_quoted_json_secrets(&out);
    out = scrub_user_paths(&out);
    out
}

fn scrub_bearer(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find("bearer ") {
        let at = i + rel;
        out.push_str(&text[i..at]);
        out.push_str("Bearer [redacted]");
        let mut end = at + "bearer ".len();
        while end < text.len() && !text.as_bytes()[end].is_ascii_whitespace() && !b"\"',;)]}".contains(&text.as_bytes()[end]) {
            end += 1;
        }
        i = end;
    }
    out.push_str(&text[i..]);
    out
}

fn scrub_webhooks(text: &str) -> String {
    const NEEDLES: [&str; 4] = ["discord.com/api/webhooks/", "discordapp.com/api/webhooks/", "discord.com/api/v10/webhooks/", "discordapp.com/api/v10/webhooks/"];
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let found = NEEDLES.iter().filter_map(|n| lower[i..].find(n).map(|rel| (i + rel, n.len()))).min_by_key(|(at, _)| *at);
        let Some((at, nlen)) = found else {
            out.push_str(&text[i..]);
            break;
        };
        // Start at the URL scheme before the needle when there is one.
        let start = lower[..at].rfind("https://").or_else(|| lower[..at].rfind("http://")).filter(|s| at - s < 30).unwrap_or(at);
        out.push_str(&text[i..start]);
        out.push_str("[redacted webhook]");
        let mut end = at + nlen;
        while end < text.len() && !text.as_bytes()[end].is_ascii_whitespace() && !b"\"',;)]}>".contains(&text.as_bytes()[end]) {
            end += 1;
        }
        i = end;
    }
    out
}

fn scrub_uploader_tokens(text: &str) -> String {
    // Clips uploader tokens are `u1.<payload>.<signature>` (base64url).
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(rel) = text[i..].find("u1.") {
        let at = i + rel;
        let before_ok = at == 0 || !text.as_bytes()[at - 1].is_ascii_alphanumeric();
        let mut end = at + 3;
        while end < text.len() && (text.as_bytes()[end].is_ascii_alphanumeric() || b"-_.~".contains(&text.as_bytes()[end])) {
            end += 1;
        }
        let token = &text[at..end];
        let dots = token.bytes().filter(|b| *b == b'.').count();
        if before_ok && dots == 2 && token.len() > 8 {
            out.push_str(&text[i..at]);
            out.push_str("[redacted token]");
            i = end;
        } else {
            out.push_str(&text[i..at + 3]);
            i = at + 3;
        }
    }
    out.push_str(&text[i..]);
    out
}

fn scrub_manage_cookies(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(rel) = text[i..].find("nc_manage_") {
        let at = i + rel;
        let mut name_end = at + "nc_manage_".len();
        while name_end < text.len() && (text.as_bytes()[name_end].is_ascii_alphanumeric() || text.as_bytes()[name_end] == b'-') {
            name_end += 1;
        }
        if name_end < text.len() && text.as_bytes()[name_end] == b'=' {
            let mut end = name_end + 1;
            while end < text.len() && !text.as_bytes()[end].is_ascii_whitespace() && !b";\"',)]}".contains(&text.as_bytes()[end]) {
                end += 1;
            }
            out.push_str(&text[i..name_end]);
            out.push_str("=[redacted]");
            i = end;
        } else {
            out.push_str(&text[i..name_end]);
            i = name_end;
        }
    }
    out.push_str(&text[i..]);
    out
}

fn scrub_query_secrets(text: &str) -> String {
    const SENSITIVE: [&str; 10] = ["t", "token", "key", "secret", "sig", "signature", "access_token", "auth", "code", "password"];
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if (bytes[i] == b'?' || bytes[i] == b'&') && i + 1 < bytes.len() {
            let key_start = i + 1;
            let mut key_end = key_start;
            while key_end < bytes.len() && (bytes[key_end].is_ascii_alphanumeric() || bytes[key_end] == b'_' || bytes[key_end] == b'-') {
                key_end += 1;
            }
            if key_end < bytes.len() && bytes[key_end] == b'=' && key_end > key_start {
                let key = &text[key_start..key_end];
                if SENSITIVE.iter().any(|s| s.eq_ignore_ascii_case(key)) {
                    out.push(bytes[i] as char);
                    out.push_str(key);
                    out.push_str("=[redacted]");
                    let mut end = key_end + 1;
                    while end < bytes.len() && !bytes[end].is_ascii_whitespace() && !b"&#\"',;)]}>".contains(&bytes[end]) {
                        end += 1;
                    }
                    i = end;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_quoted_json_secrets(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let key_start = i + 1;
            let mut key_end = key_start;
            while key_end < bytes.len() && bytes[key_end] != b'"' && bytes[key_end] != b'\n' && key_end - key_start < 64 {
                key_end += 1;
            }
            if key_end < bytes.len() && bytes[key_end] == b'"' {
                let key = &text[key_start..key_end];
                let lower = key.to_ascii_lowercase();
                let sensitive = lower.contains("token") || lower.contains("secret") || lower.contains("password") || lower.contains("webhook_url") || lower.contains("manage_url") || lower == "key";
                if sensitive {
                    let mut colon = key_end + 1;
                    while colon < bytes.len() && bytes[colon].is_ascii_whitespace() {
                        colon += 1;
                    }
                    if colon < bytes.len() && bytes[colon] == b':' {
                        let mut value_start = colon + 1;
                        while value_start < bytes.len() && bytes[value_start].is_ascii_whitespace() {
                            value_start += 1;
                        }
                        if value_start < bytes.len() && bytes[value_start] == b'"' {
                            let mut value_end = value_start + 1;
                            while value_end < bytes.len() && bytes[value_end] != b'"' && bytes[value_end] != b'\n' {
                                if bytes[value_end] == b'\\' {
                                    value_end += 1;
                                }
                                value_end += 1;
                            }
                            if value_end < bytes.len() && bytes[value_end] == b'"' {
                                out.push_str(&text[i..=colon]);
                                out.push_str(" \"[redacted]\"");
                                i = value_end + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_user_paths(text: &str) -> String {
    let prefixes = [
        ("/home/", "/home/<user>"),
        ("/Users/", "/Users/<user>"),
        ("C:\\Users\\", "C:\\Users\\<user>"),
        ("C:/Users/", "C:/Users/<user>"),
        ("c:\\Users\\", "C:\\Users\\<user>"),
        ("c:/Users/", "C:/Users/<user>"),
    ];
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some((prefix, replacement)) = prefixes.iter().find(|(p, _)| rest.starts_with(p)) {
            let after = &rest[prefix.len()..];
            let name_len = after.find(|c: char| c == '/' || c == '\\' || c.is_whitespace() || "\"',;)]}>".contains(c)).unwrap_or(after.len());
            if name_len == 0 || after.starts_with("<user>") {
                out.push_str(prefix);
                i += prefix.len();
            } else {
                out.push_str(replacement);
                i += prefix.len() + name_len;
            }
        } else {
            let ch = rest.chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_entries(path: &Path) -> Vec<(String, String)> {
        let file = std::fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        (0..archive.len())
            .map(|i| {
                let mut f = archive.by_index(i).unwrap();
                let mut s = String::new();
                f.read_to_string(&mut s).unwrap();
                (f.name().unwrap().to_string(), s)
            })
            .collect()
    }

    #[test]
    fn bundle_contains_logs_metadata_and_redacts_every_secret() {
        let dir = std::env::temp_dir().join(format!("nitro-diagnostics-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let mut settings = RecordSettings::default();
        settings.nitro_share_token = "share-secret-123".into();
        settings.discord_webhook_url = "https://discord.com/api/webhooks/42/super-secret".into();
        let mut live = crate::settings::StreamDestination::new(crate::settings::StreamService::Twitch);
        live.key = "twitch-secret-key".into();
        settings.stream.destinations.push(live);
        settings.onboarding_done = true;
        std::fs::write(logs.join("nitroclip.log"), "line one\nstarted with twitch-secret-key and share-secret-123\n").unwrap();
        std::fs::write(logs.join("nitroclip.previous.log"), "previous session crashed: ERROR panic\n").unwrap();
        let out = dir.join("bundle.zip");
        let written = export_from(&logs, &out, &settings).unwrap();
        assert_eq!(written, out);
        let entries = zip_entries(&out);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"bundle.json"));
        assert!(names.contains(&"report.txt"));
        assert!(names.contains(&"settings-redacted.json"));
        assert!(names.contains(&"logs/nitroclip.log"));
        assert!(names.contains(&"logs/nitroclip.previous.log"));
        let all: String = entries.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join("\n");
        for secret in ["share-secret-123", "twitch-secret-key", "super-secret"] {
            assert!(!all.contains(secret), "secret leaked: {secret}");
        }
        let settings_entry = entries.iter().find(|(n, _)| n == "settings-redacted.json").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&settings_entry.1).unwrap();
        assert_eq!(parsed["nitro_share_token"], "[redacted]");
        assert_eq!(parsed["stream"]["destinations"][0]["key"], "[redacted]");
        assert_eq!(parsed["discord_webhook_url"], "[redacted]");
        // Numeric layer keys (webcam/scene ids) are not secrets and stay.
        let previous = entries.iter().find(|(n, _)| n == "logs/nitroclip.previous.log").unwrap();
        assert!(previous.1.contains("ERROR panic"));
        let log = entries.iter().find(|(n, _)| n == "logs/nitroclip.log").unwrap();
        assert!(log.1.contains("[redacted]"));
        let preview = preview_from(&logs, &settings).unwrap();
        assert!(preview.entries.iter().any(|e| e.name == "settings-redacted.json" && e.size > 0));
        assert!(preview.entries.iter().any(|e| e.name == "logs/nitroclip.log" && e.text.contains("[redacted]")));
        assert!(preview.entries.iter().all(|e| !e.text.contains("share-secret-123")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patterns_and_user_paths_are_scrubbed_even_without_known_values() {
        let raw = concat!(
            "Authorization: Bearer abc123secret\n",
            "webhook https://discord.com/api/webhooks/123456/verysecret-token\n",
            "manage https://clips.test/manage/abc123?t=querysecret&x=1\n",
            "uploader u1.cGF5bG9hZA.c2lnbmF0dXJl\n",
            "cookie nc_manage_abc123=cookiesecret; Path=/\n",
            "json {\"token\":\"jsonsecret\",\"key\":\"keysecret\",\"n\":1}\n",
            "paths /home/alice/Videos/nitroclip and C:\\Users\\bob\\AppData\\Roaming and /Users/carol/Library\n"
        );
        let out = scrub_text(raw, &[]);
        for secret in ["abc123secret", "verysecret-token", "querysecret", "u1.cGF5bG9hZA.c2lnbmF0dXJl", "cookiesecret", "jsonsecret", "keysecret"] {
            assert!(!out.contains(secret), "leaked {secret} in:\n{out}");
        }
        for name in ["alice", "bob", "carol"] {
            assert!(!out.contains(name), "path leaked {name} in:\n{out}");
        }
        assert!(out.contains("/home/<user>/Videos/nitroclip"), "{out}");
        assert!(out.contains("C:\\Users\\<user>\\AppData"), "{out}");
        assert!(out.contains("/Users/<user>/Library"), "{out}");
        assert!(out.contains("x=1"), "non-secret query params stay: {out}");
    }

    #[test]
    fn suggested_name_is_a_zip_with_date() {
        let name = suggested_name();
        assert!(name.starts_with("nitroclip-diagnostics-"));
        assert!(name.ends_with(".zip"));
    }
}
