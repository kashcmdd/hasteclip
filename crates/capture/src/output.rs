//! File naming for recordings, shared by the capture backends.

use std::path::{Path, PathBuf};

/// The hidden folder next to a file where it's written until it's complete.
pub const WRITING: &str = ".writing";

/// Where a file is written until it's complete: `dir/.writing/name.ext`. The
/// folder is hidden from Finder and from our clip scan; the file keeps its
/// real name, so it never has a leading dot of its own. (In iCloud Drive,
/// macOS sometimes marks a dot-named file hidden a few seconds after it's
/// made, and the mark stays when it's renamed: clips written as `.name.ext`
/// came out hidden in Finder.) Makes the folder.
pub fn in_progress(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new(".")).join(WRITING);
    if std::fs::create_dir_all(&dir).is_ok() {
        mark_hidden(&dir);
    }
    dir.join(file.file_name().unwrap_or_default())
}

/// A leading dot hides a folder on macOS and Linux; Windows needs it marked.
#[cfg_attr(not(windows), allow(unused_variables))]
fn mark_hidden(path: &Path) {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_FLAGS_AND_ATTRIBUTES, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW};
        use windows::core::HSTRING;
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: a valid path string for both calls.
        unsafe {
            let current = GetFileAttributesW(&path);
            if current != INVALID_FILE_ATTRIBUTES && current & FILE_ATTRIBUTE_HIDDEN.0 == 0 {
                let _ = SetFileAttributesW(&path, FILE_FLAGS_AND_ATTRIBUTES(current | FILE_ATTRIBUTE_HIDDEN.0));
            }
        }
    }
}

/// A name for a new replay clip in `dir`: `clip_<timestamp>.<ext>`, with
/// `-2`, `-3`… when clips are saved within the same second (one may still be
/// being written, so its file can't be relied on to exist yet).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", target_os = "linux")), allow(dead_code))]
pub(crate) fn new_clip_path(dir: &Path, ext: &str) -> PathBuf {
    static LAST: std::sync::Mutex<Option<(String, u32)>> = std::sync::Mutex::new(None);
    let ts = timestamp();
    let mut last = LAST.lock().unwrap();
    let mut n = match &*last {
        Some((t, n)) if *t == ts => n + 1,
        _ => 1,
    };
    loop {
        let name = if n == 1 { format!("clip_{ts}.{ext}") } else { format!("clip_{ts}-{n}.{ext}") };
        let path = dir.join(name);
        if !path.exists() && !dir.join(WRITING).join(path.file_name().unwrap_or_default()).exists() {
            *last = Some((ts, n));
            return path;
        }
        n += 1;
    }
}

/// Where a finished recording goes: `file`'s name in `dir`, when one is given
/// and can be made (a game's folder), else where it is. Never over another file.
pub(crate) fn destination(file: &Path, dir: Option<&Path>) -> PathBuf {
    let moved = dir.zip(file.file_name()).map(|(dir, name)| dir.join(name));
    match moved {
        Some(to) if !to.exists() && to.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) => to,
        _ => file.to_path_buf(),
    }
}

/// Give a just-written file its real name. On Windows, an antivirus scan or the
/// search indexer often opens a new file for a moment, and renaming it then
/// fails ("access denied"): keep trying for a couple of seconds.
///
/// Into a folder on another drive (the clips folder changed during a
/// recording), a rename can't go: it's copied there and the original deleted.
pub(crate) fn finish_rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if std::time::Instant::now() < deadline && e.kind() == std::io::ErrorKind::PermissionDenied => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
                std::fs::copy(from, to)?;
                return std::fs::remove_file(from);
            }
            Err(e) => return Err(e),
        }
    }
}

/// Local timestamp for filenames, e.g. "2026-08-13_14-32-05".
pub(crate) fn timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string()
}

/// A local folder to keep clips in when the configured clips folder is
/// unavailable (unplugged drive, read-only folder): a recovered clip beats a
/// lost buffer. Uses the OS's local app data, else the temp folder.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows", target_os = "linux")), allow(dead_code))]
pub fn fallback_clip_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(d) = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA")) {
            return PathBuf::from(d).join("nitroclip").join("Recovered");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Application Support").join("nitroclip").join("Recovered");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
            return PathBuf::from(d).join("nitroclip").join("Recovered");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".local").join("share").join("nitroclip").join("Recovered");
        }
    }
    std::env::temp_dir().join("nitroclip").join("Recovered")
}

/// Recordings a previous run didn't get to finish (crash, force quit, power
/// loss) are still playable up to the last second — they're fragmented MP4. Give
/// them their real names so they show up in the library. A finished-looking
/// clip left in `.writing` by an interrupted/failed rename goes to that
/// folder's visible `Recovered/` folder instead of being deleted. Anything
/// else half-written (an edit being rendered, a screenshot) is removed.
/// Returns the recovered files.
pub fn recover_unfinished(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut recovered = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if name == WRITING {
            recovered.extend(finish_writing_dir(dir));
            continue;
        }
        // Clips are saved straight into their game's folder: one cut off there
        // is recovered the same way. (Recordings are written in the library itself.)
        if !name.starts_with('.') && entry.file_type().is_ok_and(|t| t.is_dir()) {
            recovered.extend(finish_writing_dir(&path));
            remove_old_unfinished_clips(&path);
            continue;
        }
        // Before `.writing`, files were written as `.name.ext` next to their
        // place (0.4 and earlier).
        let Some(real) = name.strip_prefix('.') else { continue };
        // Only exact capture names: the editor keeps hidden files next to clips too
        // (`.recording_….mp4.edit.json`, `.….edited.mp4`), and those must stay hidden.
        if is_capture_name(real, "recording_") && entry.metadata().is_ok_and(|m| m.len() > 0) {
            let target = dir.join(real);
            if !target.exists() && std::fs::rename(&path, &target).is_ok() {
                recovered.push(target);
            }
        } else if is_capture_name(real, "clip_") {
            let _ = std::fs::remove_file(&path);
        }
    }
    recovered
}

/// `dir/.writing`: recordings in it go to `dir`; a non-empty `clip_…` file
/// (written, but its final rename didn't happen) goes to `dir/Recovered/`.
/// Everything else is removed, and so is the folder once it's empty.
fn finish_writing_dir(dir: &Path) -> Vec<PathBuf> {
    let writing = dir.join(WRITING);
    let Ok(entries) = std::fs::read_dir(&writing) else { return Vec::new() };
    let mut recovered = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let nonzero = entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0);
        if nonzero && is_capture_name(&name, "recording_") {
            let target = dir.join(&name);
            if !target.exists() && std::fs::rename(&path, &target).is_ok() {
                recovered.push(target);
                continue;
            }
        }
        if nonzero
            && is_capture_name(&name, "clip_")
            && complete_mp4(&path)
            && let Some(target) = keep_recovered(dir, &path, &name)
        {
            recovered.push(target);
            continue;
        }
        let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
    }
    let _ = std::fs::remove_dir(&writing);
    recovered
}

/// Whether a leftover MP4/MOV clip has all of a plain (fast-start) file's
/// top-level boxes and no truncated one: a clip interrupted mid-write has no
/// complete `mdat`/`moov` and isn't worth keeping as a "recovered" clip.
/// MOV uses the same box layout as MP4 for what our writer produces.
fn complete_mp4(path: &Path) -> bool {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return false };
    let (mut ftyp, mut moov, mut mdat) = (false, false, false);
    let mut at = 0u64;
    let mut head = [0u8; 16];
    while at + 8 <= len {
        if f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut head[..8]).is_err() {
            return false;
        }
        let small = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let kind = [head[4], head[5], head[6], head[7]];
        let (size, header) = if small == 1 {
            if at + 16 > len || f.read_exact(&mut head[8..16]).is_err() {
                return false;
            }
            let large = u64::from_be_bytes(head[8..16].try_into().unwrap_or_default());
            (large, 16u64)
        } else if small == 0 {
            (len - at, 8u64)
        } else {
            (u64::from(small), 8u64)
        };
        if size < header || at.saturating_add(size) > len {
            return false;
        }
        match &kind {
            b"ftyp" => ftyp = true,
            b"moov" => moov = true,
            b"mdat" => mdat = true,
            _ => {}
        }
        at = at.saturating_add(size);
        if at == len {
            break;
        }
    }
    ftyp && moov && mdat
}

/// Clips saved to the fallback recovery folder while the configured clips
/// folder was unavailable, for the app to offer moving into the library.
pub fn recovered_clips() -> Vec<PathBuf> {
    recovered_clips_in(&fallback_clip_dir())
}

/// The recovered clips in `dir`: MP4 and MOV files must have complete
/// top-level boxes; the other containers get just the extension check.
fn recovered_clips_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            if !p.is_file() {
                return false;
            }
            let Some(ext) = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) else {
                return false;
            };
            match ext.as_str() {
                "mp4" | "mov" => complete_mp4(p),
                "mkv" | "avi" | "webm" => true,
                _ => false,
            }
        })
        .collect();
    out.sort();
    out
}

/// Put a leftover finished clip in `dir/Recovered/` with a free name.
fn keep_recovered(dir: &Path, from: &Path, name: &str) -> Option<PathBuf> {
    let rec = dir.join("Recovered");
    std::fs::create_dir_all(&rec).ok()?;
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "clip".into());
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "mp4".into());
    let mut target = rec.join(name);
    let mut n = 2;
    while target.exists() {
        target = rec.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    if std::fs::rename(from, &target).is_ok() {
        return Some(target);
    }
    if std::fs::copy(from, &target).is_ok() {
        let _ = std::fs::remove_file(from);
        return Some(target);
    }
    None
}

fn remove_old_unfinished_clips(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.strip_prefix('.').is_some_and(|real| is_capture_name(real, "clip_")) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `{prefix}2026-08-13_14-32-05.{ext}`: a file name the capture backends write,
/// with nothing after the container extension.
fn is_capture_name(name: &str, prefix: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else { return false };
    let Some((stamp, ext)) = rest.split_once('.') else { return false };
    chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d_%H-%M-%S").is_ok() && matches!(ext, "mp4" | "mov" | "mkv")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_only_unfinished_captures() {
        let dir = std::env::temp_dir().join(format!("hasteclip-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hidden = [
            ".recording_2026-10-02_09-45-44.mp4",
            ".recording_2026-10-01_15-23-13.mp4.edit.json",
            ".recording_2026-10-01_15-23-13.mp4.edited.mp4",
            ".recording_2026-10-01_15-23-13.mp4.rendering.mp4",
            ".clip_2026-10-01_14-51-01.mp4.edit.json",
        ];
        for name in hidden {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        // The app's asset folder (edited clips' originals) is never touched.
        let assets = dir.join(".hasteclip").join("3f9c0000aaaa");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("original.mp4"), b"x").unwrap();
        // A game's folder: a clip cut off while saving goes, finished ones stay.
        let game = dir.join("osu!");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join(".clip_2026-10-02_10-00-00.mp4"), b"x").unwrap();
        std::fs::write(game.join("clip_2026-10-02_09-59-00.mp4"), b"x").unwrap();
        std::fs::write(game.join(".clip_2026-10-02_09-59-00.mp4.edit.json"), b"x").unwrap();
        let recovered = recover_unfinished(&dir);
        assert_eq!(recovered, vec![dir.join("recording_2026-10-02_09-45-44.mp4")]);
        assert!(!game.join(".clip_2026-10-02_10-00-00.mp4").exists());
        assert!(game.join("clip_2026-10-02_09-59-00.mp4").exists());
        assert!(game.join(".clip_2026-10-02_09-59-00.mp4.edit.json").exists());
        for name in &hidden[1..] {
            assert!(dir.join(name).exists(), "{name} stays hidden");
        }
        assert!(assets.join("original.mp4").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovers_from_the_writing_folder() {
        let dir = std::env::temp_dir().join(format!("hasteclip-recover-writing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A recording cut off, a complete clip left behind, an incomplete
        // clip interrupted mid-write, an edit and a screenshot half-written.
        let file = in_progress(&dir.join("recording_2026-10-22_14-00-00.mp4"));
        assert!(file.parent().unwrap().ends_with(WRITING));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, b"x").unwrap();
        fake_complete_mp4(&in_progress(&dir.join("clip_2026-10-22_14-01-00.mp4")));
        std::fs::write(in_progress(&dir.join("clip_2026-10-22_14-04-00.mp4")), b"half a clip").unwrap();
        std::fs::write(in_progress(&dir.join("deagle clutch.mp4")), b"x").unwrap();
        // The same in a game's folder.
        let game = dir.join("osu!");
        std::fs::create_dir_all(&game).unwrap();
        fake_complete_mp4(&in_progress(&game.join("clip_2026-10-22_14-02-00.mp4")));
        std::fs::write(in_progress(&game.join("clip_2026-10-22_14-05-00.mp4")), b"truncated").unwrap();
        std::fs::write(in_progress(&game.join("screenshot_2026-10-22_14-03-00.png")), b"x").unwrap();
        std::fs::write(game.join("clip_2026-10-22_13-00-00.mp4"), b"x").unwrap();

        let recovered = recover_unfinished(&dir);
        let rec_clip = dir.join("Recovered").join("clip_2026-10-22_14-01-00.mp4");
        let game_clip = game.join("Recovered").join("clip_2026-10-22_14-02-00.mp4");
        assert_eq!(
            recovered,
            vec![dir.join("recording_2026-10-22_14-00-00.mp4"), rec_clip.clone(), game_clip.clone()]
        );
        assert!(rec_clip.is_file() && game_clip.is_file(), "complete leftover clips are recovered");
        assert!(!dir.join("Recovered").join("clip_2026-10-22_14-04-00.mp4").exists(), "a truncated clip isn't recovered");
        assert!(!game.join("Recovered").join("clip_2026-10-22_14-05-00.mp4").exists(), "a truncated game clip isn't recovered");
        assert!(!dir.join(WRITING).exists() && !game.join(WRITING).exists(), "nothing half-written is left");
        assert!(game.join("clip_2026-10-22_13-00-00.mp4").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovered_clips_check_mp4_and_mov_boxes() {
        let dir = std::env::temp_dir().join(format!("hasteclip-recovered-clips-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let complete_mov = dir.join("a-complete.mov");
        let complete_mp4 = dir.join("b-complete.mp4");
        fake_complete_mp4(&complete_mov);
        fake_complete_mp4(&complete_mp4);
        std::fs::write(dir.join("truncated.mov"), b"half a clip").unwrap();
        std::fs::write(dir.join("truncated.mp4"), b"half a clip").unwrap();
        std::fs::write(dir.join("other.mkv"), b"not checked here").unwrap();
        std::fs::write(dir.join("notes.txt"), b"not a clip").unwrap();
        assert_eq!(super::recovered_clips_in(&dir), vec![complete_mov, complete_mp4, dir.join("other.mkv")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fake_complete_mp4(path: &Path) {
        let boxed = |kind: &[u8; 4], body: &[u8]| {
            let mut b = Vec::new();
            b.extend_from_slice(&((8 + body.len()) as u32).to_be_bytes());
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
            b
        };
        let mut bytes = boxed(b"ftyp", b"isom\0\0\x02\0isom");
        bytes.extend(boxed(b"moov", b""));
        bytes.extend(boxed(b"mdat", b"clip bytes"));
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn saves_overlap() {
        let dir = std::env::temp_dir().join(format!("hasteclip-overlap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The second is asked for before the first is written; its file is
        // only made after the first is done.
        let (a, b) = (dir.join("clip_a.mp4"), dir.join("clip_b.mp4"));
        let (pa, pb) = (in_progress(&a), in_progress(&b));
        std::fs::write(&pa, b"a").unwrap();
        finish_rename(&pa, &a).unwrap();
        std::fs::write(&pb, b"b").unwrap();
        finish_rename(&pb, &b).unwrap();
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
