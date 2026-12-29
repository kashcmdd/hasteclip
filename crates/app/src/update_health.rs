//! Opt-in anonymous update health reports.
//!
//! When the user turns on "Share update health", the app posts tiny counters
//! to the homelab's clips service: version, channel, platform and what
//! happened (a new version started, passed its 20-second health window, or
//! crashed on first launch). Nothing else is sent — no clip data, account,
//! install id or IP is stored by the endpoint; the aggregate counts let the
//! rollout guard pause a bad release automatically.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::json;

const DEFAULT_URL: &str = "https://clips.nitrocmd.app/api/v1/update-health";
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn channel_name(channel: crate::settings::UpdateChannel) -> &'static str {
    match channel {
        crate::settings::UpdateChannel::Stable => "stable",
        crate::settings::UpdateChannel::Beta => "beta",
    }
}

fn report_url() -> String {
    std::env::var("NITROCLIP_HEALTH_URL").unwrap_or_else(|_| DEFAULT_URL.to_owned())
}

/// The exact payload allowed to leave the machine. Keep this minimal.
pub(crate) fn payload(event: &str, version: &str, channel: crate::settings::UpdateChannel) -> serde_json::Value {
    json!({
        "event": event,
        "version": version,
        "channel": channel_name(channel),
        "platform": crate::update_sign::current_platform(),
    })
}

fn send(url: &str, body: &serde_json::Value) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut res = agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("User-Agent", "NitroClip-update-health")
        .send(body.to_string())
        .map_err(|e| format!("update health report failed: {e}"))?;
    let status = res.status().as_u16();
    let _ = res.body_mut().read_to_vec();
    if (200..300).contains(&status) { Ok(()) } else { Err(format!("update health endpoint answered {status}")) }
}

/// Report one update health event, off the UI thread and without retries.
/// Does nothing unless the user opted in.
pub fn report(event: &str, version: &str, channel: crate::settings::UpdateChannel) {
    if !enabled() {
        return;
    }
    let event = event.to_owned();
    let version = version.to_owned();
    let _ = std::thread::Builder::new().name("update-health-report".into()).spawn(move || {
        let body = payload(&event, &version, channel);
        if let Err(e) = send(&report_url(), &body) {
            log::debug!("{e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc;

    #[test]
    fn payload_contains_only_event_version_channel_platform() {
        let p = payload("launch_failed", "0.11.0-nitro.74", crate::settings::UpdateChannel::Beta);
        let obj = p.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["channel", "event", "platform", "version"]);
        assert_eq!(p["event"], "launch_failed");
        assert_eq!(p["version"], "0.11.0-nitro.74");
        assert_eq!(p["channel"], "beta");
        assert!(matches!(p["platform"].as_str(), Some("windows" | "linux" | "macos")));
    }

    #[test]
    fn sends_the_anonymous_report() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h == "\r\n" || h.is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; len];
            std::io::Read::read_exact(&mut reader, &mut body).unwrap();
            let _ = tx.send((line, String::from_utf8(body).unwrap()));
            use std::io::Write as _;
            let mut stream = reader.into_inner();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}");
        });
        let body = payload("healthy", "0.11.0-nitro.74", crate::settings::UpdateChannel::Stable);
        send(&format!("http://{addr}/api/v1/update-health"), &body).unwrap();
        handle.join().unwrap();
        let (request, body) = rx.recv().unwrap();
        assert!(request.starts_with("POST /api/v1/update-health"));
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["event"], "healthy");
        assert_eq!(parsed["version"], "0.11.0-nitro.74");
        assert_eq!(parsed["channel"], "stable");
        assert!(parsed.get("install_id").is_none());
    }
}
