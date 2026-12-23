//! Export and merge favorites, tags and collections as a JSON backup, separate
//! from clips (`.hasteclip` archives carry labels with the clips themselves).
//! Keys are paths inside the library, so the backup can move with a library
//! folder or restore labels after a reinstall.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::collections::{Collection, Collections};
use crate::tags::{Meta, Tags};

pub const EXT: &str = "json";
const FORMAT: &str = "nitroclip-metadata";
const VERSION: u32 = 1;
/// A metadata file is tiny; refuse anything huge before parsing.
const MAX_BYTES: u64 = 8 << 20;
const MAX_TAGS: usize = 200_000;
const MAX_COLLECTIONS: usize = 10_000;
const MAX_CLIPS: usize = 1_000_000;

#[derive(Debug, Serialize, Deserialize)]
struct Backup {
    format: String,
    version: u32,
    #[serde(default)]
    app: String,
    #[serde(default)]
    tags: BTreeMap<String, Meta>,
    #[serde(default)]
    collections: Vec<Collection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Imported {
    pub tags: usize,
    pub collections: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Exported {
    pub tags: usize,
    pub collections: usize,
}

/// Write the library's tags, favorites and collections to `out`.
pub fn export(lib: &Path, out: &Path) -> Result<Exported, String> {
    let tags = Tags::load(lib);
    let collections = Collections::load(lib);
    let backup = Backup {
        format: FORMAT.to_owned(),
        version: VERSION,
        app: format!("NitroClip {}", env!("CARGO_PKG_VERSION")),
        tags: tags.export_entries(),
        collections: collections.list().to_vec(),
    };
    let summary = Exported { tags: backup.tags.len(), collections: backup.collections.len() };
    let mut bytes = serde_json::to_vec_pretty(&backup).map_err(|e| format!("Couldn't encode the backup: {e}"))?;
    bytes.push(b'\n');
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    }
    let mut tmp = out.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, &bytes).map_err(|e| format!("Couldn't write {}: {e}", tmp.display()))?;
    if let Err(e) = std::fs::rename(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Couldn't save {}: {e}", out.display()));
    }
    Ok(summary)
}

/// Read a metadata backup and merge it into the library's tags and
/// collections. Existing labels for the same clip are replaced by the
/// backup's; other clips and collections stay.
pub fn import(lib: &Path, file: &Path) -> Result<Imported, String> {
    let meta = std::fs::metadata(file).map_err(|e| format!("Couldn't read {}: {e}", file.display()))?;
    if meta.len() > MAX_BYTES {
        return Err("That metadata backup is too large (8 MB at most).".into());
    }
    let bytes = std::fs::read(file).map_err(|e| format!("Couldn't read {}: {e}", file.display()))?;
    let backup: Backup = serde_json::from_slice(&bytes).map_err(|e| format!("That file isn't a NitroClip tags & collections backup: {e}"))?;
    if backup.format != FORMAT {
        return Err("That JSON file isn't a NitroClip tags & collections backup.".into());
    }
    if backup.version == 0 || backup.version > VERSION {
        return Err(format!("That tags & collections backup is from a newer NitroClip (format {}). Update NitroClip to import it.", backup.version));
    }
    if backup.tags.len() > MAX_TAGS || backup.collections.len() > MAX_COLLECTIONS {
        return Err("That metadata backup has too many entries to import safely.".into());
    }
    let total_clips: usize = backup.collections.iter().map(|c| c.clips.len()).sum();
    if total_clips > MAX_CLIPS {
        return Err("That metadata backup lists too many clips to import safely.".into());
    }
    let mut tags = Tags::load(lib);
    let tag_count = tags.merge_entries(&backup.tags);
    let mut cols = Collections::load(lib);
    let col_count = cols.merge_imported(&backup.collections);
    Ok(Imported { tags: tag_count, collections: col_count })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nitroclip-meta-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn clip_file(lib: &Path, rel: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = lib.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn export_then_import_restores_tags_and_collections_in_another_library() {
        let a = lib("a");
        let clip = clip_file(&a, "Game/one.mp4", b"one");
        let mut tags = Tags::load(&a);
        tags.set_favorite(&clip, true);
        tags.add_tag(std::slice::from_ref(&clip), "ace");
        let mut cols = Collections::load(&a);
        let id = cols.create("Best");
        cols.add(&id, std::slice::from_ref(&clip));
        let out = a.join("backup.json");
        let summary = export(&a, &out).unwrap();
        assert_eq!(summary, Exported { tags: 1, collections: 1 });
        assert!(out.is_file());

        let b = lib("b");
        let clip_b = clip_file(&b, "Game/one.mp4", b"one");
        let done = import(&b, &out).unwrap();
        assert_eq!(done, Imported { tags: 1, collections: 1 });
        let tags_b = Tags::load(&b);
        assert!(tags_b.is_favorite(&clip_b));
        assert_eq!(tags_b.tags_of(&clip_b), ["ace"]);
        let cols_b = Collections::load(&b);
        assert_eq!(cols_b.list().len(), 1);
        assert_eq!(cols_b.list()[0].name, "Best");
        assert!(cols_b.contains(&cols_b.list()[0].id, &clip_b));
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn import_merges_and_unions_existing_collections() {
        let dir = lib("merge");
        let clip = clip_file(&dir, "Game/one.mp4", b"one");
        let col2 = clip_file(&dir, "Game/two.mp4", b"two");
        let mut cols = Collections::load(&dir);
        let id = cols.create("Best");
        cols.add(&id, std::slice::from_ref(&clip));
        let mut tags = Tags::load(&dir);
        tags.add_tag(std::slice::from_ref(&clip), "old");
        let backup = Backup {
            format: FORMAT.into(),
            version: VERSION,
            app: String::new(),
            tags: BTreeMap::from([(
                "Game/one.mp4".to_owned(),
                Meta { favorite: true, tags: vec!["new".into()], stamp: None, unverified: false },
            )]),
            collections: vec![Collection { id: "another-id".into(), name: "best".into(), clips: vec!["Game/two.mp4".into(), "../escape".into()] }],
        };
        let path = dir.join("merge.json");
        std::fs::write(&path, serde_json::to_vec(&backup).unwrap()).unwrap();
        let done = import(&dir, &path).unwrap();
        assert_eq!(done, Imported { tags: 1, collections: 1 });
        let tags = Tags::load(&dir);
        assert!(tags.is_favorite(&clip));
        assert_eq!(tags.tags_of(&clip), ["new"]);
        let cols = Collections::load(&dir);
        assert_eq!(cols.list().len(), 1, "case-insensitive name merge");
        assert!(cols.contains(&id, &clip) && cols.contains(&id, &col2));
        assert!(cols.list()[0].clips.iter().all(|k| !k.contains("..")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_rejects_other_formats_and_future_versions() {
        let dir = lib("reject");
        let path = dir.join("bad.json");
        for body in [
            serde_json::json!({"format": "other", "version": 1}),
            serde_json::json!({"format": FORMAT, "version": 2}),
            serde_json::json!({"format": FORMAT, "version": 1, "tags": "nope"}),
        ] {
            std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
            assert!(import(&dir, &path).is_err(), "{body}");
        }
        std::fs::write(&path, b"not json").unwrap();
        assert!(import(&dir, &path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_ignores_escaping_or_invalid_keys() {
        let dir = lib("keys");
        let clip = clip_file(&dir, "Game/one.mp4", b"one");
        let mut tags = Tags::load(&dir);
        let entries = BTreeMap::from([
            ("../outside.mp4".to_owned(), Meta { favorite: true, tags: vec!["bad".into()], stamp: None, unverified: false }),
            ("/absolute.mp4".to_owned(), Meta { favorite: true, tags: vec![], stamp: None, unverified: false }),
            ("Game/one.mp4".to_owned(), Meta { favorite: true, tags: vec![" good ".into(), "#GOOD".into()], stamp: None, unverified: false }),
        ]);
        assert_eq!(tags.merge_entries(&entries), 1);
        assert!(tags.is_favorite(&clip));
        assert_eq!(tags.tags_of(&clip), ["good"]);
        // Importing the same labels again changes nothing.
        assert_eq!(tags.merge_entries(&entries), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
