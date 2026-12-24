//! The clip library on disk: find finished clips (and screenshots) and hand
//! them off to the OS file manager or default player.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};

const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "mov", "webm", "avi"];
/// Pictures: screenshots, ours or put in the library some other way.
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// Whether the file at `path` is a video the library shows.
pub fn is_video(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| VIDEO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether the file at `path` is a picture (a screenshot), not a video.
pub fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub path: PathBuf,
    pub name: String,
    pub modified: SystemTime,
    /// When the file itself was written. A saved edit keeps the clip's
    /// modified time (its date in the library) but is a new file: caches
    /// tell the two apart by this.
    pub created: Option<SystemTime>,
    pub size_bytes: u64,
    /// Permanent id from the file's metadata, once the clip has been edited.
    pub id: Option<String>,
    /// The untouched recording, when this clip is an edit of it.
    pub original: Option<PathBuf>,
    /// The library's folder it's in (its game's), if it isn't loose in the library.
    pub folder: Option<String>,
    /// What's kept beside it, in bytes: an edited clip's untouched original
    /// and its edit (`.hasteclip/<id>/`). 0 for a clip never edited.
    pub kept_bytes: u64,
    /// Only in the cloud: its id there. Nothing's on this computer: `path`
    /// is where it would be (its place in the library, which its
    /// collections and markers go by), and it plays from the cloud.
    pub cloud: Option<String>,
}

impl Clip {
    /// Only in the cloud (no file here).
    pub fn cloud_only(&self) -> bool {
        self.cloud.is_some()
    }

    /// A screenshot, not a video.
    pub fn is_image(&self) -> bool {
        is_image(&self.path)
    }

    /// When the clip was captured: parsed from our `clip_YYYY-MM-DD_HH-MM-SS` names
    /// (stable even if the file is copied), else the file's modified time.
    pub fn captured_at(&self) -> NaiveDateTime {
        self.own_timestamp()
            .unwrap_or_else(|| DateTime::<Local>::from(self.modified).naive_local())
    }

    /// Timestamp from our own names: `clip_…`/`recording_…`/`screenshot_…` +
    /// `YYYY-MM-DD_HH-MM-SS`, optionally followed by a suffix (e.g. ` (edit)`
    /// on an edited copy).
    fn own_timestamp(&self) -> Option<NaiveDateTime> {
        let stem = self.path.file_stem()?.to_string_lossy().into_owned();
        let ts = stem.strip_prefix("clip_").or_else(|| stem.strip_prefix("recording_")).or_else(|| stem.strip_prefix("screenshot_"))?;
        NaiveDateTime::parse_from_str(ts.get(..19)?, "%Y-%m-%d_%H-%M-%S").ok()
    }


    pub fn day(&self) -> NaiveDate {
        self.captured_at().date()
    }

    /// The name shown and edited when renaming: the title for our own
    /// timestamped names, so the default reads "14.51.01" rather than
    /// "clip_2026-10-01_14-51-01".
    pub fn editable_name(&self) -> String {
        sanitize_name(&self.title())
    }

    /// Card title: the capture time for our own clips, the file name otherwise.
    pub fn title(&self) -> String {
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        title_for_stem(&stem)
    }

    /// Human-readable size, e.g. "1.4 GB".
    pub fn human_size(&self) -> String {
        human_bytes(self.size_bytes)
    }
}

/// A size as a clip's is shown: "1.4 GB", "312 MB", "48 KB".
pub fn human_bytes(bytes: u64) -> String {
    let b = bytes as f64;
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{b} B")
    }
}

/// What one scan found: clips, and any folders/files it couldn't read (so
/// the caller must not prune metadata for clips that may be hidden by them).
pub struct Scanned {
    pub clips: Vec<Clip>,
    pub errors: Vec<String>,
}

/// The library's clips, newest first: the ones in `lib` itself and in its
/// folders (one per game), one level deep. Missing dir → empty list (not an error).
pub fn scan(lib: &Path) -> Vec<Clip> {
    scan_checked(lib).clips
}

/// Like [`scan`], reporting unreadable folders/entries as well: one locked
/// game folder or disconnected network folder must not look like deleted clips.
pub fn scan_checked(lib: &Path) -> Scanned {
    // Only edited clips have ids; skip reading metadata when nothing's been edited.
    let any_edits = lib.join(crate::store::DIR).is_dir();
    let mut ids = Ids::of(lib);
    let mut errors = Vec::new();
    let mut clips = scan_dir(lib, lib, None, any_edits, &mut ids, &mut errors);
    for folder in folders_checked(lib, &mut errors) {
        clips.extend(scan_dir(lib, &lib.join(&folder), Some(&folder), any_edits, &mut ids, &mut errors));
    }
    ids.keep();
    clips.sort_by(|a, b| b.captured_at().cmp(&a.captured_at()));
    Scanned { clips, errors }
}

/// Ids read from the clips' files ([`crate::store::read_id`]), by path, with
/// the file as it was then ([`Stamp`]), so a scan reads the id again only
/// from a file that's new or changed since the last. Reading one opens the
/// file's index (`moov`), or runs ffprobe on a file that isn't MP4; a scan
/// read every clip's, and every clip saved rescans the library one to three
/// times. (What's kept beside an edited clip, its original and its folder's
/// size, is still looked up on every scan: that changes without the clip.)
static IDS: Mutex<BTreeMap<PathBuf, (Stamp, Option<String>)>> = Mutex::new(BTreeMap::new());

/// What tells a file from the one an id was read from: its size, and when
/// it was modified and made, as the thumbnails' cache tells them apart. A
/// saved edit is a new file renamed into the clip's place, which on NTFS
/// keeps the made time (the name's, through tunneling) and is given the
/// modified time back (`keep_date`): its size is what tells it apart, and an
/// edit is encoded afresh, all but never the same size to the byte.
type Stamp = (u64, Option<SystemTime>, Option<SystemTime>);

/// The ids of one library's clips known from the last scan, and those seen
/// in this one.
struct Ids {
    known: BTreeMap<PathBuf, (Stamp, Option<String>)>,
    seen: BTreeMap<PathBuf, (Stamp, Option<String>)>,
}

impl Ids {
    /// What's known of `lib`'s clips, taken out (another library's stay).
    fn of(lib: &Path) -> Self {
        let mut all = IDS.lock().unwrap();
        let (known, rest): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut *all).into_iter().partition(|(path, _)| path.starts_with(lib));
        *all = rest;
        Self { known, seen: BTreeMap::new() }
    }

    /// The id of the clip at `path` (`meta`: its metadata): as read before
    /// when it's the same file, else read now.
    fn get(&mut self, path: &Path, meta: &std::fs::Metadata) -> Option<String> {
        let stamp = (meta.len(), meta.modified().ok(), meta.created().ok());
        let id = match self.known.remove(path) {
            Some((was, id)) if was == stamp => id,
            _ => crate::store::read_id(path),
        };
        self.seen.insert(path.to_path_buf(), (stamp, id.clone()));
        id
    }

    /// Kept for the next scan: the clips seen in this one (not those gone).
    fn keep(self) {
        IDS.lock().unwrap().extend(self.seen);
    }
}

/// The library's folders, by name. Hidden ones (`.hasteclip`, the edits)
/// aren't clips.
pub fn folders(lib: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    folders_checked(lib, &mut errors)
}

fn folders_checked(lib: &Path, errors: &mut Vec<String>) -> Vec<String> {
    let entries = match std::fs::read_dir(lib) {
        Ok(entries) => entries,
        Err(e) => {
            errors.push(format!("{}: {e}", lib.display()));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                errors.push(format!("{}: {e}", lib.display()));
                continue;
            }
        };
        let is_dir = match entry.file_type() {
            Ok(t) => t.is_dir(),
            Err(e) => {
                errors.push(format!("{}: {e}", entry.path().display()));
                continue;
            }
        };
        if !is_dir {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') {
            out.push(name);
        }
    }
    out
}

/// When the library or one of its folders last changed: adding, removing or
/// renaming a clip in any of them changes this.
pub fn stamp(lib: &Path) -> Vec<Option<SystemTime>> {
    let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut names = folders(lib);
    names.sort();
    std::iter::once(mtime(lib)).chain(names.iter().map(|n| mtime(&lib.join(n)))).collect()
}

/// The clips directly in `dir`, which is `lib` or its `folder`.
fn scan_dir(lib: &Path, dir: &Path, folder: Option<&str>, any_edits: bool, ids: &mut Ids, errors: &mut Vec<String>) -> Vec<Clip> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            errors.push(format!("{}: {e}", dir.display()));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                errors.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let path = entry.path();
        // Recordings are written to a hidden `.clip_….mp4` and only renamed when
        // finished, so skipping dotfiles hides anything still being written.
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| VIDEO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false);
        let image = is_image(&path);
        if !ext_ok && !image {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(e) => {
                errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        if !meta.is_file() {
            continue;
        }
        // Only videos are edited.
        let id = if any_edits && !image { ids.get(&path, &meta) } else { None };
        let original = id.as_deref().and_then(|id| crate::store::find_original(lib, id));
        let kept_bytes = id.as_deref().map_or(0, |id| dir_bytes(&crate::store::assets_dir(lib, id)));
        out.push(Clip {
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            created: meta.created().ok(),
            size_bytes: meta.len(),
            id,
            original,
            folder: folder.map(str::to_owned),
            kept_bytes,
            cloud: None,
            path,
        });
    }
    out
}

/// The bytes in the files directly in `dir` (0 if there's no such folder).
fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

/// The folder for clips with no game.
pub const DESKTOP: &str = "Desktop";

/// A folder name for a game, as Windows (the strictest) allows: "Counter-Strike:
/// Global Offensive" → "Counter-Strike Global Offensive". Names Windows keeps
/// for devices (`CON`, `COM1`…) get a `_`.
pub fn folder_name(game: &str) -> String {
    let kept: String = game.chars().filter(|&c| !c.is_control() && !FORBIDDEN.contains(&c)).collect();
    let mut name = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    // No leading dot (hidden, and how we tell our own files apart), no
    // trailing dot or space (Windows drops them).
    name = name.trim_start_matches('.').trim_end_matches(['.', ' ']).to_owned();
    if name.chars().count() > 80 {
        name = name.chars().take(80).collect::<String>().trim_end_matches(['.', ' ']).to_owned();
    }
    if name.is_empty() {
        return DESKTOP.to_owned();
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    if device {
        name.push('_');
    }
    name
}

/// Characters no file or folder name can have (on Windows).
const FORBIDDEN: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// A path in `dir` for a file named `name` that isn't taken: "clip.mp4", else
/// "clip (2).mp4", "clip (3).mp4"…
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        return path;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).expect("a free name")
}

/// Reveal a file in the OS file manager, selecting it.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg("-R").arg(path).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        // `explorer /select,"<path>"` highlights the file in its folder. Passed
        // raw: Explorer doesn't understand the switch quoted as a whole, which is
        // what normal argument quoting does to a path with spaces.
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", std::path::absolute(path)?.display()))
            .spawn()?;
    }
    #[cfg(target_os = "linux")]
    {
        // The file manager's D-Bus interface opens the folder with the file
        // selected (Files, Dolphin, Nemo, …); without one, just the folder.
        if show_items(path).is_err() {
            let dir = path.parent().unwrap_or(path);
            std::process::Command::new("xdg-open").arg(dir).spawn()?;
        }
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    {
        let dir = path.parent().unwrap_or(path);
        std::process::Command::new("xdg-open").arg(dir).spawn()?;
    }
    Ok(())
}

/// `org.freedesktop.FileManager1.ShowItems`: show `path` selected.
#[cfg(target_os = "linux")]
fn show_items(path: &Path) -> Result<(), ashpd::zbus::Error> {
    let uri = file_uri(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
    pollster::block_on(async {
        let bus = ashpd::zbus::Connection::session().await?;
        bus.call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowItems",
            &(vec![uri], ""),
        )
        .await
        .map(|_| ())
    })
}

/// A `file://` URI for an absolute path, with anything but plain characters
/// percent-encoded.
#[cfg(target_os = "linux")]
pub fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// "Today" / "Yesterday" / "Tuesday 29 September" (year added when not this year).
pub fn day_label(day: NaiveDate) -> String {
    let today = Local::now().date_naive();
    if day == today {
        "Today".to_owned()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".to_owned()
    } else if day.format("%Y").to_string() == today.format("%Y").to_string() {
        day.format("%A %-d %B").to_string()
    } else {
        day.format("%A %-d %B %Y").to_string()
    }
}

/// Friendly title for a file stem: "clip_2026-10-01_14-51-01" → "14:51:01",
/// "recording_…" → "Recording 14:51:01", "screenshot_…" → "Screenshot
/// 14:51:01", and with what happened in the game ("clip_… - 3 kills on
/// Mirage") → "3 kills on Mirage · 14:51:01"; anything else (a renamed clip)
/// as is.
pub fn title_for_stem(stem: &str) -> String {
    let (kind, rest) = if let Some(r) = stem.strip_prefix("clip_") {
        ("", r)
    } else if let Some(r) = stem.strip_prefix("recording_") {
        ("Recording ", r)
    } else if let Some(r) = stem.strip_prefix("screenshot_") {
        ("Screenshot ", r)
    } else {
        return pretty_auto_time(stem);
    };
    match rest.get(..19).and_then(|ts| NaiveDateTime::parse_from_str(ts, "%Y-%m-%d_%H-%M-%S").ok()) {
        Some(ts) => {
            let suffix = rest.get(19..).unwrap_or("").trim();
            let time = ts.format("%H:%M:%S");
            if let Some(details) = suffix.strip_prefix("- ") {
                return format!("{details} · {kind}{time}");
            }
            if suffix.is_empty() { format!("{kind}{time}") } else { format!("{kind}{time} {suffix}") }
        }
        None => stem.to_owned(),
    }
}

/// The automatic name's trailing time is filename-safe "16.12.05" (24-hour,
/// zero-padded, with seconds) on disk; show it as "16:12:05" on cards. Older
/// names used "4.12 PM" (12-hour); show those as "4:12 PM".
fn pretty_auto_time(stem: &str) -> String {
    let Some((head, time)) = stem.rsplit_once(" · ") else { return stem.to_owned() };
    let parts: Vec<&str> = time.split_whitespace().collect();
    if parts.len() == 2 && (parts[1].eq_ignore_ascii_case("AM") || parts[1].eq_ignore_ascii_case("PM")) {
        if let Some((h, m)) = parts[0].split_once('.')
            && !h.is_empty()
            && h.len() <= 2
            && h.chars().all(|c| c.is_ascii_digit())
            && m.len() == 2
            && m.chars().all(|c| c.is_ascii_digit())
        {
            return format!("{head} · {h}:{m} {}", parts[1]);
        }
        return stem.to_owned();
    }
    let bits: Vec<&str> = time.split('.').collect();
    if bits.len() == 3
        && bits.iter().all(|b| b.len() == 2 && b.chars().all(|c| c.is_ascii_digit()))
    {
        return format!("{head} · {}:{}:{}", bits[0], bits[1], bits[2]);
    }
    stem.to_owned()
}

/// A safe file name for a clip, e.g. a card title "14:51:01" → "14.51.01".
pub fn sanitize_name(name: &str) -> String {
    name.chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '.' } else { c })
        .collect::<String>()
        .trim()
        .trim_start_matches('.')
        .to_owned()
}

/// The automatic file name for a clip: "Game - what happened - duration ·
/// time" when there's a game event summary ("Counter-Strike 2 - 3 kills on
/// Mirage - 30s · 16.12.05"), otherwise "Game - duration · time" ("Geometry
/// Dash - 1m 05s · 16.12.05"). 24-hour seconds keep names from colliding
/// when the same game and length happen twice, and sort chronologically.
pub fn auto_stem(game: Option<&str>, details: Option<&str>, seconds: Option<f64>) -> Option<String> {
    auto_stem_at(game, details, seconds, Local::now().naive_local())
}

/// [`auto_stem`] with an explicit capture/save time (used when migrating old
/// timestamped clips).
pub fn auto_stem_at(game: Option<&str>, details: Option<&str>, seconds: Option<f64>, at: NaiveDateTime) -> Option<String> {
    let clean = |s: &str| {
        let s = sanitize_name(s);
        s.trim().trim_end_matches('.').trim().to_owned()
    };
    let game = game.map(clean).filter(|g| !g.is_empty()).unwrap_or_else(|| "Desktop".to_owned());
    let details = details.map(clean).filter(|d| !d.is_empty());
    let length = seconds.filter(|s| s.is_finite() && *s > 0.0).map(duration_name);
    let base = match (details, length) {
        (Some(details), Some(length)) => format!("{game} - {details} - {length}"),
        (Some(details), None) => format!("{game} - {details}"),
        (None, Some(length)) => format!("{game} - {length}"),
        (None, None) => return None,
    };
    let time = at.format("%H.%M.%S").to_string();
    Some(clean(&format!("{base} · {time}")))
}

/// Imported MedalTV/ShadowPlay style suffixes aren't game events; ignore them
/// when deciding a clip's automatic name.
fn noisy_detail(details: &str) -> bool {
    let d = details.trim().to_ascii_lowercase();
    d.starts_with("medaltv") || d.starts_with("medal") || d.starts_with("nvidia") || d.starts_with("shadowplay")
}

/// Whether the tail of an automatic name is one of our duration labels
/// (so a "Game - details - 3m 00s" name is generated rather than hand-typed).
fn auto_rest_has_duration(rest: &str) -> bool {
    let tail = rest.rsplit(" - ").next().unwrap_or(rest);
    if !tail.ends_with('s') {
        return false;
    }
    let mut total = 0u64;
    for part in tail.split_whitespace() {
        let (num, unit) = match part.chars().last() {
            Some('h') => (part.trim_end_matches('h'), 3600),
            Some('m') => (part.trim_end_matches('m'), 60),
            Some('s') => (part.trim_end_matches('s'), 1),
            _ => return false,
        };
        let Ok(n) = num.parse::<u64>() else { return false };
        total = total.saturating_add(n.saturating_mul(unit));
    }
    total > 0 && duration_name(total as f64) == tail
}

/// A clip length for a file name: "42s", "1m 05s", "1h 02m 05s".
pub fn duration_name(seconds: f64) -> String {
    let total = seconds.round().max(1.0) as u64;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

/// The old automatic name's details, if `stem` is one:
/// `clip_YYYY-MM-DD_HH-MM-SS`, optional `-N` for same-second saves, and the
/// old optional `" - details"` suffix. Renamed clips don't match.
pub fn old_auto_details(stem: &str) -> Option<Option<String>> {
    let rest = stem.strip_prefix("clip_").or_else(|| stem.strip_prefix("recording_"))?;
    let ts = rest.get(..19)?;
    NaiveDateTime::parse_from_str(ts, "%Y-%m-%d_%H-%M-%S").ok()?;
    let tail = &rest[19..];
    if tail.is_empty() {
        Some(None)
    } else if let Some(d) = tail.strip_prefix(" - ") {
        let d = d.trim();
        Some((!d.is_empty()).then(|| d.to_owned()))
    } else if let Some(n) = tail.strip_prefix('-') {
        n.chars().all(|c| c.is_ascii_digit()).then_some(None)
    } else {
        None
    }
}

/// Rename old automatic-named clips in `lib` to the new "Game - …" scheme
/// (once; already-renamed clips don't match and are left alone). Their
/// collections, moments and links follow. Returns how many moved.
pub fn migrate_auto_names(lib: &Path) -> usize {
    let clips = scan(lib);
    if clips.is_empty() {
        return 0;
    }
    let mut cols = crate::collections::Collections::load(lib);
    let mut tags = crate::tags::Tags::load(lib);
    let mut links = crate::links::Links::load(lib);
    let mut changed = 0;
    for clip in clips {
        if clip.cloud_only() || clip.is_image() {
            continue;
        }
        let Some(stem) = clip.path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        let game = clip.folder.as_deref().filter(|f| !f.is_empty()).unwrap_or("Desktop");
        // A current-scheme automatic name without a time of day (from before
        // times were added): append the capture time once, so same game and
        // length clips don't collide.
        if !stem.contains(" · ")
            && old_auto_details(&stem).is_none()
            && let Some(rest) = stem.strip_prefix(&format!("{game} - "))
            && !noisy_detail(rest)
            && auto_rest_has_duration(rest)
        {
            let time = clip.captured_at().format("%H.%M.%S").to_string();
            let new_stem = format!("{stem} · {time}");
            let ext = clip.path.extension().map(|e| e.to_string_lossy().into_owned());
            let dir = clip.path.parent();
            if let (Some(ext), Some(dir)) = (ext, dir) {
                let to = free_path(dir, &format!("{new_stem}.{ext}"));
                if to != clip.path && std::fs::rename(&clip.path, &to).is_ok() {
                    crate::moments::follow(&clip.path, &to);
                    tags.follow(&clip.path, &to);
                    cols.follow(&clip.path, &to);
                    links.follow(&clip.path, &to);
                    crate::nitro_links::follow(&clip.path, &to);
                    changed += 1;
                    continue;
                }
            }
        }
        // Old `clip_…`/`recording_…` names, and the previous migration's
        // `Game - MedalTV…` imported noise names, are re-done with durations.
        let (details, needs_duration) = if let Some(details) = old_auto_details(&stem) {
            let details = details.filter(|d| !noisy_detail(d));
            (details, true)
        } else if let Some(rest) = stem.strip_prefix(&format!("{game} - ")) {
            if noisy_detail(rest) {
                (None, true)
            } else {
                continue;
            }
        } else {
            continue;
        };
        let duration = if needs_duration { media::probe(&clip.path).ok().map(|i| i.duration) } else { None };
        let Some(new_stem) = auto_stem_at(Some(game), details.as_deref(), duration, clip.captured_at()) else { continue };
        if new_stem == stem {
            continue;
        }
        let Some(ext) = clip.path.extension().map(|e| e.to_string_lossy().into_owned()) else { continue };
        let Some(dir) = clip.path.parent() else { continue };
        let to = free_path(dir, &format!("{new_stem}.{ext}"));
        if to == clip.path {
            continue;
        }
        if std::fs::rename(&clip.path, &to).is_err() {
            continue;
        }
        crate::moments::follow(&clip.path, &to);
        tags.follow(&clip.path, &to);
        cols.follow(&clip.path, &to);
        links.follow(&clip.path, &to);
        crate::nitro_links::follow(&clip.path, &to);
        changed += 1;
    }
    changed
}

/// Check a name the user typed for a clip and turn it into a path next to
/// `existing` (same folder, same extension). `current` is the clip being renamed,
/// which may keep its own name.
pub fn path_for_name(dir: &Path, name: &str, ext: &str, current: Option<&Path>) -> Result<PathBuf, String> {
    let name = check_name(name, "Give the clip a name.")?;
    let path = dir.join(format!("{name}.{ext}"));
    if path.exists() && current != Some(path.as_path()) {
        return Err("A clip with that name already exists.".into());
    }
    Ok(path)
}

/// Check a new name the user typed for one of the library's folders, and
/// turn it into its path.
pub fn path_for_folder(lib: &Path, name: &str, current: &Path) -> Result<PathBuf, String> {
    let name = check_name(name, "Give the folder a name.")?;
    if name.ends_with('.') {
        return Err("Names can't end with a dot.".into());
    }
    let path = lib.join(name);
    // A change of case only is the same folder on Windows and macOS.
    let same = path.to_string_lossy().to_lowercase() == current.to_string_lossy().to_lowercase();
    if path.exists() && !same {
        return Err("A folder with that name already exists.".into());
    }
    Ok(path)
}

/// A name the user typed, trimmed, if a file or folder can have it.
fn check_name<'a>(name: &'a str, empty: &str) -> Result<&'a str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(empty.into());
    }
    if name.starts_with('.') {
        return Err("Names can't start with a dot.".into());
    }
    if let Some(c) = name.chars().find(|c| FORBIDDEN.contains(c)) {
        return Err(format!("Names can't contain “{c}”."));
    }
    Ok(name)
}

/// Rename a clip. Its edit follows by id, so only the file moves.
pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Open a file in the OS default application (video player).
pub fn open_in_default_app(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, w};
        let file = HSTRING::from(std::path::absolute(path)?.as_os_str());
        // SAFETY: plain strings in, no window handle; returns a pseudo-HINSTANCE
        // that's > 32 on success.
        let result = unsafe { ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL) };
        if result.0 as isize <= 32 {
            return Err(std::io::Error::other("no app is set up to play this file"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_names() {
        let at = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap().and_hms_opt(16, 12, 0).unwrap();
        assert_eq!(auto_stem_at(Some("PushFPS"), None, Some(180.0), at).as_deref(), Some("PushFPS - 3m 00s · 16.12.00"));
        let morning = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap().and_hms_opt(9, 15, 5).unwrap();
        assert_eq!(auto_stem_at(Some("PushFPS"), None, Some(180.0), morning).as_deref(), Some("PushFPS - 3m 00s · 09.15.05"));
        assert_ne!(
            auto_stem_at(Some("PushFPS"), None, Some(180.0), at),
            auto_stem_at(Some("PushFPS"), None, Some(180.0), at + chrono::Duration::seconds(1))
        );
        assert_eq!(title_for_stem("clip_2026-10-01_14-51-01"), "14:51:01");
        assert_eq!(title_for_stem("recording_2026-10-01_14-51-01"), "Recording 14:51:01");
        assert_eq!(title_for_stem("screenshot_2026-10-01_14-51-01 (2)"), "Screenshot 14:51:01 (2)");
        assert_eq!(title_for_stem("clip_2026-10-01_14-51-01 (edit)"), "14:51:01 (edit)");
        assert_eq!(title_for_stem("Ace clutch"), "Ace clutch");
        assert_eq!(title_for_stem("PushFPS - 3m 00s · 16.12.05"), "PushFPS - 3m 00s · 16:12:05");
        assert_eq!(title_for_stem("PushFPS - 3m 00s · 4.12 PM"), "PushFPS - 3m 00s · 4:12 PM");
        assert_eq!(title_for_stem("clip_2026-10-01_14-51-01 - 3 kills on Mirage"), "3 kills on Mirage · 14:51:01");
        assert_eq!(title_for_stem("recording_2026-10-01_14-51-01 - Ace on Mirage (edit)"), "Ace on Mirage (edit) · Recording 14:51:01");
        assert_eq!(sanitize_name("14:51:01 (edit)"), "14.51.01 (edit)");
    }

    #[test]
    fn old_auto_names_gain_capture_time_once() {
        let lib = std::env::temp_dir().join(format!("hc-auto-time-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        std::fs::create_dir_all(lib.join("PushFPS")).unwrap();
        std::fs::write(lib.join("PushFPS").join("PushFPS - 3m 00s.mp4"), b"x").unwrap();
        assert!(auto_rest_has_duration("3m 00s"));
        assert!(auto_rest_has_duration("3 kills on Mirage - 1m 30s"));
        assert!(!auto_rest_has_duration("my favourite clip"));
        assert_eq!(migrate_auto_names(&lib), 1);
        let names: Vec<String> = std::fs::read_dir(lib.join("PushFPS")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.len() == 1 && names[0].starts_with("PushFPS - 3m 00s · "), "{names:?}");
        // Already timed: a second run leaves it alone.
        assert_eq!(migrate_auto_names(&lib), 0);
        let _ = std::fs::remove_dir_all(&lib);
    }

    #[test]
    fn folder_names() {
        assert_eq!(folder_name("osu!"), "osu!");
        assert_eq!(folder_name("Counter-Strike: Global Offensive"), "Counter-Strike Global Offensive");
        assert_eq!(folder_name("  What?  Now... "), "What Now");
        assert_eq!(folder_name(".hack//G.U."), "hackG.U");
        assert_eq!(folder_name("CON"), "CON_");
        assert_eq!(folder_name("com3"), "com3_");
        assert_eq!(folder_name("Company"), "Company");
        assert_eq!(folder_name("???"), DESKTOP);
    }

    #[test]
    fn scans_game_folders() {
        let lib = std::env::temp_dir().join(format!("hc-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        std::fs::create_dir_all(lib.join("osu!")).unwrap();
        std::fs::create_dir_all(lib.join(".hasteclip").join("abcdef12")).unwrap();
        std::fs::write(lib.join("clip_2026-10-01_14-51-01.mp4"), b"x").unwrap();
        std::fs::write(lib.join("osu!").join("clip_2026-10-02_14-51-01.mp4"), b"x").unwrap();
        std::fs::write(lib.join("osu!").join(".clip_2026-10-02_14-52-01.mp4"), b"x").unwrap();
        std::fs::write(lib.join("osu!").join("screenshot_2026-10-02_14-53-01.png"), b"x").unwrap();
        std::fs::write(lib.join("osu!").join(".screenshot_2026-10-02_14-54-01.png"), b"x").unwrap();
        std::fs::write(lib.join("notes.txt"), b"x").unwrap();
        std::fs::write(lib.join(".hasteclip").join("abcdef12").join("original.mp4"), b"x").unwrap();
        let found: Vec<(String, Option<String>)> = scan(&lib).into_iter().map(|c| (c.name, c.folder)).collect();
        assert_eq!(
            found,
            [
                ("screenshot_2026-10-02_14-53-01.png".to_owned(), Some("osu!".to_owned())),
                ("clip_2026-10-02_14-51-01.mp4".to_owned(), Some("osu!".to_owned())),
                ("clip_2026-10-01_14-51-01.mp4".to_owned(), None)
            ]
        );
        assert_eq!(free_path(&lib, "clip_2026-10-01_14-51-01.mp4"), lib.join("clip_2026-10-01_14-51-01 (2).mp4"));
        assert_eq!(free_path(&lib, "new.mp4"), lib.join("new.mp4"));
        assert!(path_for_folder(&lib, "OSU!", &lib.join("osu!")).is_ok());
        assert!(path_for_folder(&lib, "osu!", &lib.join("Desktop")).is_err());
        std::fs::remove_dir_all(&lib).unwrap();
    }

    /// An MP4 holding just its comment (QuickTime's way): `moov/udta/©cmt`.
    fn mp4_with_comment(text: &str) -> Vec<u8> {
        let boxed = |kind: &[u8; 4], body: &[u8]| [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat();
        let cmt = [&(text.len() as u16).to_be_bytes()[..], &[0, 0], text.as_bytes()].concat();
        boxed(b"moov", &boxed(b"udta", &boxed(b"\xa9cmt", &cmt)))
    }

    /// A clip's id is read from its file once: a scan reads it again only
    /// when the file has changed (its size, or when it was modified or made).
    #[test]
    fn ids_are_read_again_only_from_changed_files() {
        let lib = std::env::temp_dir().join(format!("hc-ids-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&lib);
        std::fs::create_dir_all(lib.join(crate::store::DIR)).unwrap();
        let clip = lib.join("clip_2026-10-01_14-51-01.mp4");
        let id = || scan(&lib).into_iter().find(|c| c.path == clip).and_then(|c| c.id);
        std::fs::write(&clip, mp4_with_comment("hasteclip: id=aaaaaaaa")).unwrap();
        assert_eq!(id().as_deref(), Some("aaaaaaaa"));
        // Written over with as many bytes, and its time put back: the same
        // file as far as can be told, so not read.
        let modified = std::fs::metadata(&clip).unwrap().modified().unwrap();
        std::fs::write(&clip, mp4_with_comment("hasteclip: id=bbbbbbbb")).unwrap();
        std::fs::File::options().write(true).open(&clip).unwrap().set_modified(modified).unwrap();
        assert_eq!(id().as_deref(), Some("aaaaaaaa"), "read again");
        // Another size: read.
        std::fs::write(&clip, mp4_with_comment("hasteclip: id=cccccccccc")).unwrap();
        assert_eq!(id().as_deref(), Some("cccccccccc"));
        std::fs::remove_dir_all(&lib).unwrap();
    }

    #[test]
    fn rename_validation() {
        let dir = std::env::temp_dir().join(format!("hc-rename-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("clip_2026-10-01_14-51-01.mp4");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(dir.join("Taken.mp4"), b"y").unwrap();

        assert!(path_for_name(&dir, "  ", "mp4", Some(&a)).is_err());
        assert!(path_for_name(&dir, ".hidden", "mp4", Some(&a)).is_err());
        assert!(path_for_name(&dir, "a/b", "mp4", Some(&a)).is_err());
        assert!(path_for_name(&dir, "Taken", "mp4", Some(&a)).is_err());
        let to = path_for_name(&dir, "Ace clutch", "mp4", Some(&a)).unwrap();
        rename(&a, &to).unwrap();
        assert!(to.exists() && !a.exists());
        // Renaming to its own name is allowed.
        assert!(path_for_name(&dir, "Ace clutch", "mp4", Some(&to)).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}


#[cfg(test)]
mod scan_tests {
    use super::*;

    #[test]
    fn scan_reports_unreadable_folders() {
        let lib = std::env::temp_dir().join(format!("nitroclip-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(lib.join("Game")).unwrap();
        std::fs::write(lib.join("Game").join("clip_2026-12-24_10-00-00.mp4"), b"x").unwrap();
        let ok = scan_checked(&lib);
        assert_eq!(ok.clips.len(), 1);
        assert!(ok.errors.is_empty(), "{:?}", ok.errors);
        let missing = scan_checked(&lib.join("gone"));
        assert!(missing.clips.is_empty());
        assert!(!missing.errors.is_empty(), "a missing/unreadable root is reported");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let locked = lib.join("Locked");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::write(locked.join("clip_2026-12-24_10-00-00.mp4"), b"x").unwrap();
            let mut perms = std::fs::metadata(&locked).unwrap().permissions();
            perms.set_mode(0o000);
            std::fs::set_permissions(&locked, perms).unwrap();
            if std::fs::read_dir(&locked).is_err() {
                let bad = scan_checked(&lib);
                assert!(!bad.errors.is_empty(), "the unreadable game folder is reported");
                assert!(bad.errors.iter().any(|e| e.contains("Locked")), "{:?}", bad.errors);
            }
            let mut perms = std::fs::metadata(&locked).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&locked, perms).unwrap();
        }
        let _ = std::fs::remove_dir_all(&lib);
    }
}
