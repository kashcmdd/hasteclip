//! Favorites and tags: a clip's star and its own labels, kept in the
//! library's `.hasteclip/tags.json` by its path inside the library, like
//! collections and moments. Renaming or moving a clip in the app takes them
//! along; deleting and Undo keep them with the clip.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clips::Clip;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub favorite: bool,
    pub tags: Vec<String>,
    /// Size + mtime of the clip this metadata belongs to, so a new clip that
    /// reuses a deleted clip's name doesn't inherit its favorite/tags.
    pub stamp: Option<String>,
}

fn stamp_of(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{}:{modified}", meta.len()))
}

fn stamp_matches(path: &Path, meta: &Meta) -> bool {
    meta.stamp.as_deref().is_none_or(|stamp| stamp_of(path).as_deref() == Some(stamp))
}

impl Meta {
    fn empty(&self) -> bool {
        !self.favorite && self.tags.is_empty()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    clips: HashMap<String, Meta>,
}

#[derive(Default)]
pub struct Tags {
    lib: PathBuf,
    clips: HashMap<String, Meta>,
    /// Set when the tags file existed but couldn't be parsed: saves refuse
    /// to overwrite it (and its `.bak`) instead of silently losing every tag.
    readonly: bool,
    /// Goes up whenever anything changes, so the grid knows to recompute.
    version: u64,
}

fn file_path(lib: &Path) -> PathBuf {
    lib.join(".hasteclip").join("tags.json")
}

fn backup_path(lib: &Path) -> PathBuf {
    lib.join(".hasteclip").join("tags.json.bak")
}

/// Check a tag typed by the user: trim, one leading `#` allowed, runs of
/// whitespace collapsed, at most 32 characters.
pub fn check_tag(raw: &str) -> Result<String, String> {
    let text = raw.trim().trim_start_matches('#').trim();
    let tag = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if tag.is_empty() {
        return Err("Give the tag a name.".into());
    }
    if tag.chars().count() > 32 {
        return Err("That tag is too long (32 characters at most).".into());
    }
    if tag.chars().any(char::is_control) {
        return Err("That tag has characters that can't be used.".into());
    }
    Ok(tag)
}

impl Tags {
    pub fn load(lib: &Path) -> Self {
        let path = file_path(lib);
        let parsed = |p: &Path| -> Option<HashMap<String, Meta>> {
            std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()).map(|f| f.clips)
        };
        match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Self { lib: lib.to_path_buf(), clips: HashMap::new(), readonly: false, version: 0 }
            }
            Err(_) => Self { lib: lib.to_path_buf(), clips: HashMap::new(), readonly: true, version: 0 },
            Ok(raw) => match serde_json::from_slice::<File>(&raw) {
                Ok(f) => Self { lib: lib.to_path_buf(), clips: f.clips, readonly: false, version: 0 },
                Err(_) => {
                    log::warn!("tags.json couldn't be read; keeping it untouched and trying its backup");
                    let clips = parsed(&backup_path(lib)).unwrap_or_default();
                    Self { lib: lib.to_path_buf(), clips, readonly: true, version: 0 }
                }
            },
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn library(&self) -> &Path {
        &self.lib
    }

    fn key(&self, clip: &Path) -> Option<String> {
        let rel = clip.strip_prefix(&self.lib).ok()?;
        Some(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
    }

    fn save(&mut self) {
        if self.readonly {
            log::warn!("tags.json is unreadable; refusing to overwrite it (fix or remove the file to resume saving tags)");
            return;
        }
        self.version += 1;
        let path = file_path(&self.lib);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let file = File { clips: self.clips.clone() };
        if let Ok(json) = serde_json::to_vec_pretty(&file) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, &json).is_ok() {
                // Keep the last good file next to the new one.
                if path.is_file() {
                    let _ = std::fs::copy(&path, backup_path(&self.lib));
                }
                if std::fs::rename(&tmp, &path).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
    }

    fn cleanup(&mut self) {
        self.clips.retain(|_, m| !m.empty());
    }

    pub fn meta(&self, clip: &Path) -> Option<&Meta> {
        let key = self.key(clip)?;
        self.clips.get(&key).filter(|m| stamp_matches(clip, m))
    }

    pub fn meta_clone(&self, clip: &Path) -> Option<Meta> {
        self.meta(clip).cloned()
    }

    pub fn is_favorite(&self, clip: &Path) -> bool {
        self.meta(clip).is_some_and(|m| m.favorite)
    }

    pub fn tags_of(&self, clip: &Path) -> &[String] {
        self.meta(clip).map_or(&[], |m| m.tags.as_slice())
    }

    pub fn has_tag(&self, clip: &Path, tag: &str) -> bool {
        self.tags_of(clip).iter().any(|t| t.eq_ignore_ascii_case(tag.trim().trim_start_matches('#')))
    }

    pub fn set_favorite(&mut self, clip: &Path, on: bool) {
        let Some(key) = self.key(clip) else { return };
        if self.clips.get(&key).is_some_and(|m| !stamp_matches(clip, m)) {
            self.clips.remove(&key);
        }
        let stamp = stamp_of(clip);
        let changed = match self.clips.get_mut(&key) {
            Some(m) if m.favorite == on => false,
            Some(m) => {
                m.favorite = on;
                if m.stamp.is_none() {
                    m.stamp = stamp;
                }
                true
            }
            None if on => {
                self.clips.insert(key.clone(), Meta { favorite: true, tags: Vec::new(), stamp });
                true
            }
            None => false,
        };
        if changed {
            self.cleanup();
            self.save();
        }
    }

    pub fn add_tag(&mut self, paths: &[PathBuf], tag: &str) -> usize {
        let tag = tag.trim().trim_start_matches('#').trim();
        if tag.is_empty() {
            return 0;
        }
        let mut added = 0;
        for path in paths {
            let Some(key) = self.key(path) else { continue };
            if self.clips.get(&key).is_some_and(|m| !stamp_matches(path, m)) {
                self.clips.remove(&key);
            }
            let stamp = stamp_of(path);
            let meta = self.clips.entry(key).or_default();
            if meta.stamp.is_none() {
                meta.stamp = stamp;
            }
            if !meta.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                meta.tags.push(tag.to_owned());
                meta.tags.sort_by_key(|t| t.to_lowercase());
                added += 1;
            }
        }
        if added > 0 {
            self.save();
        }
        added
    }

    pub fn remove_tag(&mut self, paths: &[PathBuf], tag: &str) -> usize {
        let tag = tag.trim().trim_start_matches('#').trim();
        let mut removed = 0;
        for path in paths {
            let Some(key) = self.key(path) else { continue };
            if self.clips.get(&key).is_some_and(|m| !stamp_matches(path, m)) {
                self.clips.remove(&key);
                continue;
            }
            if let Some(meta) = self.clips.get_mut(&key) {
                let before = meta.tags.len();
                meta.tags.retain(|t| !t.eq_ignore_ascii_case(tag));
                removed += before - meta.tags.len();
            }
        }
        if removed > 0 {
            self.cleanup();
            self.save();
        }
        removed
    }

    /// Put a clip's favorite/tag state back (Undo, import).
    pub fn put(&mut self, clip: &Path, meta: Option<Meta>) {
        let Some(key) = self.key(clip) else { return };
        let changed = match meta {
            Some(mut m) if !m.empty() => {
                if m.stamp.is_none() {
                    m.stamp = stamp_of(clip);
                }
                self.clips.insert(key, m);
                true
            }
            _ => self.clips.remove(&key).is_some(),
        };
        if changed {
            self.cleanup();
            self.save();
        }
    }

    /// A clip was renamed or moved in the library: its labels follow it.
    pub fn follow(&mut self, from: &Path, to: &Path) {
        let (Some(from), Some(to)) = (self.key(from), self.key(to)) else { return };
        if from == to {
            return;
        }
        if let Some(meta) = self.clips.remove(&from) {
            self.clips.insert(to, meta);
            self.save();
        }
    }

    pub fn forget(&mut self, clips: &[PathBuf]) {
        let keys: Vec<String> = clips.iter().filter_map(|p| self.key(p)).collect();
        let before = self.clips.len();
        for key in keys {
            self.clips.remove(&key);
        }
        if self.clips.len() != before {
            self.save();
        }
    }

    /// Clips moved in Explorer to another folder of the library: find them
    /// again by their file name when only one clip has it.
    pub fn reconnect(&mut self, library: &[Clip]) {
        let present: HashSet<String> = library.iter().filter_map(|c| self.key(&c.path)).collect();
        let keys: Vec<String> = self.clips.keys().cloned().collect();
        let mut changed = false;
        for key in keys {
            if present.contains(&key) {
                continue;
            }
            let name = key.rsplit('/').next().unwrap_or(&key).to_owned();
            let mut same = library.iter().filter(|clip| clip.name == name);
            if let (Some(found), None) = (same.next(), same.next())
                && let Some(new_key) = self.key(&found.path)
                && !self.clips.contains_key(&new_key)
                && let Some(meta) = self.clips.remove(&key)
            {
                self.clips.insert(new_key, meta);
                changed = true;
            }
        }
        let before = self.clips.len();
        self.clips.retain(|key, _| present.contains(key));
        if self.clips.len() != before {
            changed = true;
        }
        if changed {
            self.save();
        }
    }
}

/// Apply favorite/tags metadata imported from a `.hasteclip` archive.
pub fn apply_imported(lib: &Path, entries: &[(PathBuf, Meta)]) {
    if entries.is_empty() {
        return;
    }
    let mut tags = Tags::load(lib);
    for (path, meta) in entries {
        if (meta.favorite || !meta.tags.is_empty())
            && let Some(key) = tags.key(path)
        {
            let mut meta = meta.clone();
            meta.stamp = stamp_of(path);
            tags.clips.insert(key, meta);
        }
    }
    tags.save();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_trimmed_deduped_and_removed() {
        let lib = std::env::temp_dir().join(format!("nc-tags-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&lib).unwrap();
        let clip = lib.join("Nice.mp4");
        std::fs::write(&clip, b"x").unwrap();
        let mut tags = Tags::load(&lib);
        assert_eq!(check_tag("  #ace   clutch ").unwrap(), "ace clutch");
        assert!(check_tag(" ").is_err());
        assert!(check_tag(&"x".repeat(40)).is_err());
        assert_eq!(tags.add_tag(std::slice::from_ref(&clip), "ace"), 1);
        assert_eq!(tags.add_tag(std::slice::from_ref(&clip), "#ACE"), 0);
        assert!(tags.has_tag(&clip, "Ace"));
        tags.set_favorite(&clip, true);
        let moved = lib.join("Moved.mp4");
        std::fs::rename(&clip, &moved).unwrap();
        tags.follow(&clip, &moved);
        assert!(tags.is_favorite(&moved));
        assert_eq!(tags.tags_of(&moved), ["ace"]);
        assert_eq!(tags.remove_tag(std::slice::from_ref(&moved), "ACE"), 1);
        assert!(tags.tags_of(&moved).is_empty());
        assert!(tags.is_favorite(&moved));
        tags.set_favorite(&moved, false);
        let moved2 = lib.join("Moved2.mp4");
        std::fs::rename(&moved, &moved2).unwrap();
        tags.follow(&moved, &moved2);
        assert!(tags.meta(&moved2).is_none());
        let _ = std::fs::remove_dir_all(&lib);
    }

    #[test]
    fn corrupt_tags_file_is_never_overwritten() {
        let lib = std::env::temp_dir().join(format!("nc-tags-corrupt-{}", uuid::Uuid::new_v4()));
        let dir = lib.join(".hasteclip");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tags.json");
        let raw = b"{ not valid json";
        std::fs::write(&path, raw).unwrap();
        let mut tags = Tags::load(&lib);
        let clip = lib.join("clip.mp4");
        std::fs::write(&clip, b"x").unwrap();
        assert_eq!(tags.add_tag(std::slice::from_ref(&clip), "ace"), 1);
        assert_eq!(std::fs::read(&path).unwrap(), raw, "the unparseable file must be left untouched");
        // A valid backup still supplies metadata while saving stays blocked.
        std::fs::write(dir.join("tags.json.bak"), br#"{"clips":{"clip.mp4":{"favorite":true,"tags":["ace"]}}}"#).unwrap();
        let loaded = Tags::load(&lib);
        assert!(loaded.is_favorite(&clip));
        assert_eq!(loaded.tags_of(&clip), ["ace"]);
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        let _ = std::fs::remove_dir_all(&lib);
    }

    #[test]
    fn reused_clip_name_does_not_inherit_tags() {
        let lib = std::env::temp_dir().join(format!("nc-tags-reuse-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&lib).unwrap();
        let clip = lib.join("Desktop - 54s.mp4");
        std::fs::write(&clip, b"first clip").unwrap();
        let mut tags = Tags::load(&lib);
        tags.set_favorite(&clip, true);
        tags.add_tag(std::slice::from_ref(&clip), "fun");
        // Replace with a different clip under the same name.
        std::fs::write(&clip, b"a different, longer clip").unwrap();
        assert!(!tags.is_favorite(&clip));
        assert!(tags.tags_of(&clip).is_empty());
        assert_eq!(tags.add_tag(std::slice::from_ref(&clip), "new"), 1);
        assert_eq!(tags.tags_of(&clip), ["new"]);
        let _ = std::fs::remove_dir_all(&lib);
    }

    #[test]
    fn reconnect_prunes_orphans_and_saves_backup() {
        let lib = std::env::temp_dir().join(format!("nc-tags-backup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&lib).unwrap();
        let a = lib.join("a.mp4");
        let gone = lib.join("gone.mp4");
        std::fs::write(&a, b"x").unwrap();
        let mut tags = Tags::load(&lib);
        tags.add_tag(std::slice::from_ref(&a), "one");
        tags.add_tag(std::slice::from_ref(&gone), "old");
        tags.reconnect(&[]);
        assert!(tags.tags_of(&gone).is_empty());
        // A backup of the previous tags file is kept.
        assert!(lib.join(".hasteclip").join("tags.json.bak").is_file());
        let _ = std::fs::remove_dir_all(&lib);
    }

    #[test]
    fn reconnect_finds_a_renamed_folder_clip() {
        let lib = std::env::temp_dir().join(format!("nc-tags-recon-{}", uuid::Uuid::new_v4()));
        let a = lib.join("GameA");
        let b = lib.join("GameB");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let old = a.join("clip.mp4");
        let new = b.join("clip.mp4");
        std::fs::write(&old, b"x").unwrap();
        let mut tags = Tags::load(&lib);
        tags.add_tag(std::slice::from_ref(&old), "fun");
        std::fs::rename(&old, &new).unwrap();
        let library = vec![Clip {
            path: new.clone(),
            name: "clip.mp4".into(),
            modified: std::time::UNIX_EPOCH,
            created: Some(std::time::UNIX_EPOCH),
            size_bytes: 1,
            id: None,
            original: None,
            folder: Some("GameB".into()),
            kept_bytes: 0,
            cloud: None,
        }];
        tags.reconnect(&library);
        assert!(tags.has_tag(&new, "fun"));
        let _ = std::fs::remove_dir_all(&lib);
    }
}
