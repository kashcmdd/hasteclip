//! User-initiated crash and log export: a zip with the last few sessions'
//! logs, system and version information, and a copy of the settings with
//! every secret removed, ready to attach to a bug report.
//!
//! Nothing is uploaded or sent anywhere: the person picks where to save the
//! file and decides whom to give it to. Logs already keep keys and tokens
//! out (see `capture::logging`), and this adds a second pass replacing any
//! configured secret that managed to appear in a log line, then redacts the
//! settings JSON by field name.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::settings::RecordSettings;

/// How much of each log is kept: the newest part, where a crash's last lines
/// are. Older sessions are capped so a bundle stays small enough to attach.
const MAX_LOG_BYTES: u64 = 4 << 20;
/// How many rotated sessions go in (this one and the four before).
const LOG_SESSIONS: usize = 5;

/// A file name for a new bundle: `nitroclip-diagnostics-YYYYMMDD-HHMMSS.zip`.
pub fn suggested_name() -> String {
    format!("nitroclip-diagnostics-{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S"))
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
    let partial = out.with_extension("zip.part");
    let file = std::fs::File::create(&partial).map_err(|e| format!("Couldn't create {}: {e}", partial.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let secrets = secret_values(settings);
    let result = (|| -> Result<(), String> {
        let write = |zip: &mut zip::ZipWriter<std::io::BufWriter<std::fs::File>>, name: &str, bytes: &[u8]| -> Result<(), String> {
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())
        };
        let version = env!("CARGO_PKG_VERSION");
        let build = crate::feedback::version(version);
        let system = crate::logfile::system();
        let now = chrono::Local::now().to_rfc3339();
        write(&mut zip, "bundle.json", serde_json::to_string_pretty(&serde_json::json!({
            "format": 1,
            "app": "NitroClip",
            "version": version,
            "build": build,
            "created_at": now,
            "platform": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "system": system,
            "logs": LOG_SESSIONS,
        })).map_err(|e| e.to_string())?.as_bytes())?;
        let summary = format!(
            "NitroClip diagnostics bundle\n\nVersion: {version}\nBuild: {build}\nSystem: {system}\nCreated: {now}\n\nFiles:\n- bundle.json: this summary and machine-readable metadata\n- settings-redacted.json: settings with secrets removed\n- logs/nitroclip*.log: the latest sessions (oldest last)\n\nNo clips, license key, account tokens, share tokens, stream keys or webhook URLs are included.\n"
        );
        write(&mut zip, "report.txt", summary.as_bytes())?;
        let redacted = redacted_settings(settings);
        write(&mut zip, "settings-redacted.json", redacted.as_bytes())?;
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
            let text = scrub(&String::from_utf8_lossy(&bytes), &secrets);
            write(&mut zip, &format!("logs/{name}"), text.as_bytes())?;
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

/// The settings JSON with secret fields replaced by `"[redacted]"`.
pub fn redacted_settings(settings: &RecordSettings) -> String {
    let mut value: serde_json::Value = serde_json::from_str(&settings.to_json()).unwrap_or(serde_json::Value::Null);
    redact_value(&mut value);
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
}

fn redact_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                let lower = key.to_ascii_lowercase();
                let secret_field = lower.contains("token") || lower.contains("secret") || lower.contains("password") || lower.contains("webhook_url") || lower == "key" && child.is_string();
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

/// Configured secrets that must never appear in a log copied into the bundle.
fn secret_values(settings: &RecordSettings) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let s = s.trim();
        if !s.is_empty() {
            out.push(s.to_owned());
        }
    };
    push(&settings.nitro_share_token);
    push(&settings.discord_webhook_url);
    for d in &settings.stream.destinations {
        push(&d.key);
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.len()));
    out.dedup();
    out
}

fn scrub(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    for secret in secrets {
        if !secret.is_empty() && out.contains(secret) {
            out = out.replace(secret, "[redacted]");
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
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn suggested_name_is_a_zip_with_date() {
        let name = suggested_name();
        assert!(name.starts_with("nitroclip-diagnostics-"));
        assert!(name.ends_with(".zip"));
    }
}
