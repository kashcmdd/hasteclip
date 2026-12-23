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
    #[serde(default)]
    pub expiry_hours: Option<u32>,
    #[serde(default)]
    pub vertical: Option<bool>,
    #[serde(default)]
    pub clip_mtime: Option<i64>,
    #[serde(default)]
    pub clip_size: Option<u64>,
    /// The share page (without `.mp4`); derived from `url` for old entries.
    #[serde(default)]
    pub page_url: Option<String>,
    /// Secret capability URL for the clip's web management page.
    #[serde(default)]
    pub manage_url: Option<String>,
}

/// The page URL for a direct `.mp4` link (or any old link).
pub fn page_url_from_video(url: &str) -> String {
    url.strip_suffix(".mp4").unwrap_or(url).to_owned()
}

/// Copyable forms of a shared clip: page (the default shared link), direct
/// video, Markdown and an HTML video embed. The title is only used in the
/// Markdown snippet.
pub fn copy_variants(title: &str, video_url: &str, page_url: &str) -> [(&'static str, String); 4] {
    let title = if title.trim().is_empty() { "Clip" } else { title.trim() };
    let md_title = title.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
    let html_url = video_url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    [
        ("Share page", page_url.to_owned()),
        ("Direct .mp4", video_url.to_owned()),
        ("Markdown", format!("[{md_title}]({page_url})")),
        ("HTML embed", format!("<video controls preload=\"metadata\" src=\"{html_url}\"></video>")),
    ]
}

impl SavedLink {
    pub fn page_url(&self) -> String {
        self.page_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| page_url_from_video(&self.url))
    }

    pub fn video_url(&self) -> String {
        if self.url.ends_with(".mp4") { self.url.clone() } else { format!("{}.mp4", self.url) }
    }
}

fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("nitroclip").join("nitro_links.json"))
}

const TOKEN_SECRET_PREFIX: &str = "nitro-link-token-";
const MANAGE_SECRET_PREFIX: &str = "nitro-link-manage-";

fn secret_name(prefix: &str, id: &str) -> String {
    format!("{prefix}{id}")
}

fn load_secret(name: &str) -> Option<String> {
    crate::secret::load(name).filter(|s| !s.trim().is_empty())
}

fn store_secret(name: &str, value: &str) -> bool {
    !value.trim().is_empty() && crate::secret::save(name, value.trim())
}

/// Fill per-link secrets from the OS keychain, migrating any still stored in
/// `nitro_links.json` (and scrubbing them from the file once they're in the
/// keychain). Fallback platforms keep them in the 0600-able config file.
pub fn load() -> Vec<SavedLink> {
    let Some(p) = path() else { return Vec::new() };
    let Ok(raw) = std::fs::read_to_string(&p) else { return Vec::new() };
    let mut list: Vec<SavedLink> = serde_json::from_str(&raw).unwrap_or_default();
    for e in &mut list {
        // Links saved before the direct .mp4 route: use it so Discord plays inline.
        if !e.url.ends_with(".mp4") && e.url.ends_with(&format!("/{}", e.id)) {
            e.url.push_str(".mp4");
        }
        // Entries from nitro.15/.16 lacked clip mtime/size. Backfill only when
        // the clip hasn't been modified since sharing, so a trimmed/replaced
        // clip still gets a fresh upload instead of a stale link.
        if e.clip_mtime.is_none() && e.clip_size.is_none() && !e.clip.is_empty()
            && let Ok(meta) = std::fs::metadata(&e.clip)
            && let Ok(modified) = meta.modified()
            && let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH)
        {
            let mtime = dur.as_secs() as i64;
            if e.created_at == 0 || mtime <= e.created_at + 2 {
                e.clip_mtime = Some(mtime);
                e.clip_size = Some(meta.len());
            }
        }
    }
    let mut scrub = false;
    for e in &mut list {
        let tn = secret_name(TOKEN_SECRET_PREFIX, &e.id);
        if let Some(token) = load_secret(&tn) {
            if !e.token.is_empty() {
                scrub = true;
            }
            e.token = token;
        } else if store_secret(&tn, &e.token) {
            scrub = true;
        }
        let mn = secret_name(MANAGE_SECRET_PREFIX, &e.id);
        if let Some(url) = load_secret(&mn) {
            if e.manage_url.is_some() {
                scrub = true;
            }
            e.manage_url = Some(url);
        } else if let Some(url) = e.manage_url.clone()
            && store_secret(&mn, &url)
        {
            scrub = true;
        }
    }
    if scrub {
        let mut scrubbed = list.clone();
        for e in &mut scrubbed {
            if load_secret(&secret_name(TOKEN_SECRET_PREFIX, &e.id)).is_some() {
                e.token.clear();
            }
            if load_secret(&secret_name(MANAGE_SECRET_PREFIX, &e.id)).is_some() {
                e.manage_url = None;
            }
        }
        write_file(&scrubbed);
    }
    list
}

fn write_file(list: &[SavedLink]) {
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

/// Keep per-link secrets in the OS keychain when available, and never write
/// them into `nitro_links.json` on platforms where the keychain accepted them.
fn save(list: &mut [SavedLink]) {
    let mut on_disk = Vec::with_capacity(list.len());
    for e in list.iter_mut() {
        let tn = secret_name(TOKEN_SECRET_PREFIX, &e.id);
        if store_secret(&tn, &e.token) {
            e.token.clear();
        }
        let mn = secret_name(MANAGE_SECRET_PREFIX, &e.id);
        if let Some(url) = e.manage_url.clone() {
            if url.trim().is_empty() {
                e.manage_url = None;
            } else if store_secret(&mn, &url) {
                e.manage_url = None;
            }
        }
        on_disk.push(e.clone());
    }
    write_file(&on_disk);
}


/// Newest non-expired saved link for this exact unchanged clip and share
/// settings (expiry/vertical). A trimmed/replaced clip or changed settings
/// gets a fresh upload instead of reusing a stale link.
pub fn find_for_clip(clip: &std::path::Path, expiry_hours: u32, vertical: bool) -> Option<SavedLink> {
    let now = now_unix();
    let key = clip.to_string_lossy();
    let meta = std::fs::metadata(clip).ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    load().into_iter().find(|e| {
        e.clip == key
            && !e.expires_at.is_some_and(|x| x <= now)
            // New links remember the settings they were uploaded with; a
            // legacy link (field missing) is reused while the clip is unchanged
            // and its orientation matches.
            && e.expiry_hours.is_none_or(|h| h == expiry_hours)
            && e.vertical.unwrap_or(false) == vertical
            && e.clip_mtime.is_none_or(|t| t == mtime)
            && e.clip_size.is_none_or(|z| z == size)
    })
}

pub fn add(entry: SavedLink) {
    let mut list = load();
    if let Some(e) = list.iter_mut().find(|e| e.id == entry.id) { *e = entry; } else { list.insert(0, entry); }
    save(&mut list);
}

/// A clip was renamed or moved: its saved Nitro link follows it.
pub fn follow(from: &std::path::Path, to: &std::path::Path) {
    let mut list = load();
    let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
    let mut changed = false;
    for e in &mut list {
        if e.clip == from {
            e.clip = to.to_string();
            changed = true;
        }
    }
    if changed {
        save(&mut list);
    }
}

pub fn remove(id: &str) {
    let mut list = load();
    let mut removed = false;
    list.retain(|e| {
        if e.id == id {
            removed = true;
            false
        } else {
            true
        }
    });
    if removed {
        crate::secret::delete(&secret_name(TOKEN_SECRET_PREFIX, id));
        crate::secret::delete(&secret_name(MANAGE_SECRET_PREFIX, id));
    }
    save(&mut list);
}

/// Remember the web management URL returned by the server (or generate later).
pub fn set_manage_url(id: &str, url: &str) {
    let mut list = load();
    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
        e.manage_url = Some(url.to_owned());
        save(&mut list);
    }
}

/// How a saved Nitro link's expiry reads on a card: "30d left", "5h left",
/// "expired" or "no expiry".
pub fn expiry_label(expires_at: Option<i64>, now: i64) -> String {
    let Some(end) = expires_at else { return "no expiry".to_owned() };
    let left = end - now;
    if left <= 0 {
        return "expired".to_owned();
    }
    let secs = left as u64;
    if secs >= 86_400 {
        format!("{}d left", secs.div_ceil(86_400))
    } else if secs >= 3_600 {
        format!("{}h left", secs.div_ceil(3_600))
    } else {
        format!("{}m left", secs.div_ceil(60))
    }
}

/// Compact expiry for narrow cards: "30d", "5h", "12m", "expired", "never".
pub fn expiry_short(expires_at: Option<i64>, now: i64) -> String {
    let Some(end) = expires_at else { return "never".to_owned() };
    let left = end - now;
    if left <= 0 {
        return "expired".to_owned();
    }
    let secs = left as u64;
    if secs >= 86_400 {
        format!("{}d", secs.div_ceil(86_400))
    } else if secs >= 3_600 {
        format!("{}h", secs.div_ceil(3_600))
    } else {
        format!("{}m", secs.div_ceil(60))
    }
}

/// The tooltip for a saved Nitro link: its public URL and when it expires.
pub fn saved_tip(e: &SavedLink) -> String {
    let state = if e.expires_at.is_some_and(|x| x <= now_unix()) {
        format!("Expired {}", fmt_date(e.expires_at.unwrap_or(0)))
    } else if let Some(x) = e.expires_at {
        format!("Expires {}", fmt_date(x))
    } else {
        "No expiry".to_owned()
    };
    format!("{}\nShared to Nitro · {state}\nClick to manage shared clips", e.page_url())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_variants_include_all_forms() {
        let v = copy_variants("Ace [clutch]", "https://clips.test/abc.mp4", "https://clips.test/abc");
        assert_eq!(v[0], ("Share page", "https://clips.test/abc".into()));
        assert_eq!(v[1], ("Direct .mp4", "https://clips.test/abc.mp4".into()));
        assert!(v[2].1.contains("[Ace \\[clutch\\]]") || v[2].1.contains("Ace \\[clutch\\]"), "{}", v[2].1);
        assert!(v[3].1.contains("src=\"https://clips.test/abc.mp4\""));
        let escaped = copy_variants("a\\b [x]", "https://x/y.mp4?a=1&b=\"2\"", "https://x/y");
        assert!(escaped[2].1.contains("a\\\\b \\[x\\]"), "{}", escaped[2].1);
        assert!(escaped[3].1.contains("src=\"https://x/y.mp4?a=1&amp;b=&quot;2&quot;\""), "{}", escaped[3].1);
        let blank = copy_variants("  ", "https://x/y.mp4", "https://x/y");
        assert_eq!(blank[2].1, "[Clip](https://x/y)");
    }

    #[test]
    fn old_saved_links_derive_page_url() {
        let old = SavedLink {
            id: "abc".into(),
            url: "https://clips.test/abc.mp4".into(),
            server: "https://clips.test".into(),
            clip: String::new(),
            title: String::new(),
            size: 0,
            created_at: 0,
            expires_at: None,
            token: String::new(),
            expiry_hours: None,
            vertical: None,
            clip_mtime: None,
            clip_size: None,
            page_url: None,
            manage_url: None,
        };
        assert_eq!(old.page_url(), "https://clips.test/abc");
        assert_eq!(old.video_url(), "https://clips.test/abc.mp4");
    }
}
