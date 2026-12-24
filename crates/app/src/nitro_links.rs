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

/// A local clock can be wrong (set ahead, or a fresh PC): keep expired links
/// for a week so they can still be revoked/managed before the credentials go.
const EXPIRY_GRACE_SECS: i64 = 7 * 24 * 3600;

/// Drop links whose expiry passed over the grace period ago and return their
/// ids, so the caller can remove their keychain entries too.
fn prune_expired(list: &mut Vec<SavedLink>, now: i64) -> Vec<String> {
    let mut expired = Vec::new();
    list.retain(|e| {
        let gone = e.expires_at.is_some_and(|x| x.saturating_add(EXPIRY_GRACE_SECS) <= now);
        if gone {
            expired.push(e.id.clone());
        }
        !gone
    });
    expired
}

/// Fill per-link secrets from the OS keychain, migrating any still stored in
/// `nitro_links.json` (and scrubbing them from the file once they're in the
/// keychain). Expired links are cleaned up here too (with their keychain
/// entries), so nothing keeps dead credentials around.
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
    let expired = prune_expired(&mut list, now_unix());
    for id in &expired {
        crate::secret::delete(&secret_name(TOKEN_SECRET_PREFIX, id));
        crate::secret::delete(&secret_name(MANAGE_SECRET_PREFIX, id));
    }
    let mut scrub = !expired.is_empty();
    let mut backed: Vec<(bool, bool)> = Vec::with_capacity(list.len());
    for e in &mut list {
        let tn = secret_name(TOKEN_SECRET_PREFIX, &e.id);
        let mut token_in_keychain = false;
        if let Some(token) = load_secret(&tn) {
            if !e.token.is_empty() {
                scrub = true;
            }
            e.token = token;
            token_in_keychain = true;
        } else if !e.token.trim().is_empty() && store_secret(&tn, &e.token) {
            scrub = true;
            token_in_keychain = true;
        }
        let mn = secret_name(MANAGE_SECRET_PREFIX, &e.id);
        let mut manage_in_keychain = false;
        if let Some(url) = load_secret(&mn) {
            if e.manage_url.is_some() {
                scrub = true;
            }
            e.manage_url = Some(url);
            manage_in_keychain = true;
        } else if let Some(url) = e.manage_url.clone()
            && store_secret(&mn, &url)
        {
            scrub = true;
            manage_in_keychain = true;
        }
        backed.push((token_in_keychain, manage_in_keychain));
    }
    if scrub {
        let stripped: Vec<SavedLink> = list
            .iter()
            .zip(&backed)
            .map(|(e, (tok, man))| {
                let mut c = e.clone();
                if *tok {
                    c.token.clear();
                }
                if *man {
                    c.manage_url = None;
                }
                c
            })
            .collect();
        write_file(&stripped);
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

/// Keep per-link secrets in the OS keychain when available, only touching
/// entries in `dirty` (a save no longer rewrites every link's credentials),
/// and never write them into `nitro_links.json` where the keychain holds them.
fn save(list: &[SavedLink], dirty: &[String]) {
    let available = crate::secret::available();
    let on_disk = prepare_save(list, dirty, available, &mut store_secret, &mut crate::secret::delete);
    write_file(&on_disk);
}

/// What a save writes to `nitro_links.json`: only entries in `dirty` touch
/// the credential store (saving a new link doesn't rewrite every other
/// link's token), and secrets held in the store are left out of the file.
fn prepare_save(
    list: &[SavedLink],
    dirty: &[String],
    available: bool,
    store: &mut impl FnMut(&str, &str) -> bool,
    delete: &mut impl FnMut(&str),
) -> Vec<SavedLink> {
    let mut on_disk = Vec::with_capacity(list.len());
    for e in list {
        let mut c = e.clone();
        let changed = dirty.iter().any(|id| id == &e.id);
        let tn = secret_name(TOKEN_SECRET_PREFIX, &e.id);
        if changed {
            if e.token.trim().is_empty() {
                delete(&tn);
                c.token.clear();
            } else if available && store(&tn, &e.token) {
                c.token.clear();
            }
        } else if available {
            c.token.clear();
        }
        let mn = secret_name(MANAGE_SECRET_PREFIX, &e.id);
        if changed {
            match e.manage_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(url) if available => {
                    if store(&mn, url) {
                        c.manage_url = None;
                    }
                }
                Some(_) => {}
                None => {
                    delete(&mn);
                    c.manage_url = None;
                }
            }
        } else if available {
            c.manage_url = None;
        }
        on_disk.push(c);
    }
    on_disk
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
    let id = entry.id.clone();
    let mut list = load();
    if let Some(e) = list.iter_mut().find(|e| e.id == entry.id) { *e = entry; } else { list.insert(0, entry); }
    save(&list, &[id]);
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
        save(&list, &[]);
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
    save(&list, &[]);
}

/// Remember the web management URL returned by the server (or generate later).
pub fn set_manage_url(id: &str, url: &str) {
    let mut list = load();
    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
        e.manage_url = Some(url.to_owned());
        save(&list, &[id.to_owned()]);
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

    fn link(id: &str, expires_at: Option<i64>) -> SavedLink {
        SavedLink {
            id: id.into(),
            url: format!("https://clips.test/{id}.mp4"),
            server: "https://clips.test".into(),
            clip: format!("/clips/{id}.mp4"),
            title: id.into(),
            size: 10,
            created_at: 1_700_000_000,
            expires_at,
            token: format!("tok-{id}"),
            expiry_hours: Some(24),
            vertical: None,
            clip_mtime: None,
            clip_size: None,
            page_url: None,
            manage_url: Some(format!("https://clips.test/m/{id}")),
        }
    }

    #[test]
    fn prune_expired_keeps_recently_expired_for_the_grace_period() {
        let now = 1_000_000i64;
        let mut list = vec![
            link("recent", Some(now - 60)),
            link("old", Some(now - EXPIRY_GRACE_SECS)),
            link("kept", Some(now + 1)),
            link("never", None),
        ];
        let gone = prune_expired(&mut list, now);
        assert_eq!(gone, ["old"]);
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["recent", "kept", "never"]);
    }

    #[test]
    fn saving_only_writes_dirty_secrets_and_strips_stored_ones() {
        let list = vec![link("a", None), link("b", None)];
        let mut stored: Vec<(String, String)> = Vec::new();
        let mut deleted: Vec<String> = Vec::new();
        let mut store = |name: &str, value: &str| {
            stored.push((name.to_owned(), value.to_owned()));
            true
        };
        let mut delete = |name: &str| deleted.push(name.to_owned());
        let disk = prepare_save(&list, &["b".to_owned()], true, &mut store, &mut delete);
        // Only b's secrets were written; a's were already in the store.
        assert_eq!(stored, [
            ("nitro-link-token-b".to_owned(), "tok-b".to_owned()),
            ("nitro-link-manage-b".to_owned(), "https://clips.test/m/b".to_owned()),
        ]);
        assert!(deleted.is_empty());
        for e in &disk {
            assert!(e.token.is_empty(), "{} token leaked to disk", e.id);
            assert!(e.manage_url.is_none(), "{} manage url leaked to disk", e.id);
        }
        // Writing a link with no manage URL or token clears those secrets.
        let mut empty = link("c", None);
        empty.token.clear();
        empty.manage_url = None;
        stored.clear();
        let mut store = |name: &str, value: &str| {
            stored.push((name.to_owned(), value.to_owned()));
            true
        };
        let mut delete = |name: &str| deleted.push(name.to_owned());
        let disk = prepare_save(&[empty], &["c".to_owned()], true, &mut store, &mut delete);
        assert!(stored.is_empty());
        assert_eq!(deleted, ["nitro-link-token-c", "nitro-link-manage-c"]);
        assert!(disk[0].token.is_empty() && disk[0].manage_url.is_none());
    }

    #[test]
    fn file_fallback_keeps_secrets_in_the_file() {
        let list = vec![link("a", None)];
        let mut store = |_: &str, _: &str| panic!("no store on file fallback");
        let mut delete = |_: &str| panic!("no delete on file fallback");
        let disk = prepare_save(&list, &["a".to_owned()], false, &mut store, &mut delete);
        assert_eq!(disk[0].token, "tok-a");
        assert_eq!(disk[0].manage_url.as_deref(), Some("https://clips.test/m/a"));
        // An unchanged entry also keeps its file-fallback secrets.
        let disk = prepare_save(&list, &[], false, &mut store, &mut delete);
        assert_eq!(disk[0].token, "tok-a");
    }
}
