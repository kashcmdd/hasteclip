//! Saved Nitro share links: `nitro_links.json` beside settings, written
//! atomically. Entries keep the token used for their upload so revoking works
//! even after the app's current token changes. Never log the token.
use std::path::PathBuf;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedLink {
    pub id: String,
    pub url: String,
    pub server: String,
    #[serde(default)]
    pub clip: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub size: u64,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub token: String,
}

fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("hasteclip").join("nitro_links.json"))
}

pub fn load() -> Vec<SavedLink> {
    let Some(p) = path() else { return Vec::new() };
    let Ok(raw) = std::fs::read_to_string(p) else { return Vec::new() };
    let mut list: Vec<SavedLink> = serde_json::from_str(&raw).unwrap_or_default();
    for e in &mut list {
        // Links saved before the direct .mp4 route: use it so Discord plays inline.
        if !e.url.ends_with(".mp4") && e.url.ends_with(&format!("/{}", e.id)) {
            e.url.push_str(".mp4");
        }
    }
    list
}

fn save(list: &[SavedLink]) {
    let Some(p) = path() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(json) = serde_json::to_vec_pretty(list) else { return };
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, &json).is_ok() && std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}


/// Newest non-expired saved link for this local clip, if it was shared before.
pub fn find_for_clip(clip: &std::path::Path) -> Option<SavedLink> {
    let now = now_unix();
    let key = clip.to_string_lossy();
    load().into_iter().find(|e| e.clip == key && !e.expires_at.is_some_and(|x| x <= now))
}

pub fn add(entry: SavedLink) {
    let mut list = load();
    if let Some(e) = list.iter_mut().find(|e| e.id == entry.id) { *e = entry; } else { list.insert(0, entry); }
    save(&list);
}

pub fn remove(id: &str) {
    let mut list = load();
    list.retain(|e| e.id != id);
    save(&list);
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn fmt_date(unix: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(unix, 0).single().map(|d| d.format("%b %-d, %Y · %H:%M").to_string()).unwrap_or_default()
}

pub fn fmt_size(bytes: u64) -> String {
    if bytes >= 1 << 20 { format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64) } else { format!("{} KB", bytes.div_ceil(1024)) }
}
