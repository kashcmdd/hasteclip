//! Which game is being clipped, for the folder a clip goes in.
//!
//! The app in focus is a game when Discord's list of games knows its
//! executable (it has the best names and icons), when it's installed where game
//! stores put games (`…/steamapps/common/<game>/`, Epic, GOG, Xbox — works
//! offline, and for games Discord doesn't list), or when it's on the games
//! and apps list. Anything else in focus (Explorer, a browser, Discord) is the
//! desktop.
//!
//! While capture runs, a thread notes once a second what's in focus — on its
//! own, as the app may draw no frames while a game covers it. A clip is of
//! what was in focus longest in it: a replay clip's window, a recording's
//! whole length. So clipping a browser with a game open in the background
//! files the clip under Desktop, not the game.
//!
//! With "Record whole sessions" on, it also looks every couple of seconds
//! whether a game on the list is open (see `sessions.rs`), and keeps the
//! moments marked during a recording (Save clip, while recording).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::discord::Game;

/// What's being captured, as the focus history needs it: clipping and
/// recording can run at once (streaming needs nothing of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capturing {
    /// Clipping: clips are of the last this many seconds.
    pub buffer: Option<u32>,
    pub record: bool,
}

#[derive(Default)]
struct State {
    capturing: Capturing,
    /// The games and apps list: (id, name).
    apps: Vec<(String, String)>,
    /// The replay buffer: what was in focus each second, newest last (`None`:
    /// the desktop, or any app that isn't a game).
    recent: VecDeque<Option<String>>,
    /// A recording: seconds in focus, per game (`None`: the desktop).
    totals: HashMap<Option<String>, u32>,
    /// Games by where their app is installed, so the stores' files are read
    /// once per app.
    by_path: HashMap<PathBuf, Option<String>>,
    /// When the recording started.
    started: Option<std::time::Instant>,
    /// A recording: the moments marked in it.
    marks: Vec<std::time::Instant>,
    /// Whether to look if a game on the list is open.
    watching: bool,
    /// A game on the list was open at the last look.
    listed_open: bool,
}

/// Notes what's in focus while capture runs.
#[derive(Clone)]
pub struct Tracker {
    state: Arc<Mutex<State>>,
}

impl Tracker {
    pub fn new() -> Self {
        let state: Arc<Mutex<State>> = Default::default();
        let tracker = Self { state };
        let t = tracker.clone();
        std::thread::Builder::new()
            .name("games".into())
            .spawn(move || {
                for tick in 0u64.. {
                    std::thread::sleep(Duration::from_secs(1));
                    sample(&t);
                    if tick % 2 == 0 {
                        look(&t);
                    }
                }
            })
            .expect("spawn games thread");
        tracker
    }

    /// Keep up with the capture and the games and apps list (cheap when
    /// nothing changed). Clipping or a recording that starts starts a new
    /// history of its own.
    pub fn set(&self, capturing: Capturing, apps: &[(String, String)]) {
        let mut s = self.state.lock().unwrap();
        if s.capturing != capturing {
            if capturing.buffer.is_none() || s.capturing.buffer.is_none() {
                s.recent.clear();
            }
            if capturing.record != s.capturing.record {
                s.totals.clear();
                s.marks.clear();
                s.started = capturing.record.then(std::time::Instant::now);
            }
            s.capturing = capturing;
        }
        if s.apps != apps {
            s.apps = apps.to_vec();
        }
    }

    /// The game a replay clip saved now is of: the one in focus longest in the
    /// buffer's window. `None`: the desktop.
    pub fn clip_game(&self) -> Option<String> {
        let s = self.state.lock().unwrap();
        if s.recent.is_empty() {
            // Saved right as the buffer started: what's in focus now.
            drop(s);
            return self.focused().map(|(_, g)| g.name);
        }
        let mut counts: HashMap<&Option<String>, u32> = HashMap::new();
        for g in &s.recent {
            *counts.entry(g).or_default() += 1;
        }
        longest(counts.into_iter().map(|(g, n)| (g.clone(), n)))
    }

    /// The moments marked in the recording that's being stopped: how long
    /// before its end each was.
    pub fn recording_marks(&self) -> Vec<Duration> {
        let s = self.state.lock().unwrap();
        if s.started.is_none() {
            return Vec::new();
        }
        let now = std::time::Instant::now();
        s.marks.iter().map(|at| now.saturating_duration_since(*at)).collect()
    }

    /// Mark this moment in the recording, if one runs. Whether it did.
    pub fn mark(&self) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.capturing.record {
            return false;
        }
        s.marks.push(std::time::Instant::now());
        true
    }

    /// Look whether a game on the list is open, or stop looking.
    pub fn watch(&self, on: bool) {
        let mut s = self.state.lock().unwrap();
        s.watching = on;
        if !on {
            s.listed_open = false;
        }
    }

    /// A game on the list was open at the last look (while watching).
    pub fn listed_open(&self) -> bool {
        self.state.lock().unwrap().listed_open
    }

    /// The app in focus now and the game it is, if it's one.
    pub fn focused(&self) -> Option<(String, Game)> {
        let (id, path) = capture::foreground_app_path()?;
        let apps = self.state.lock().unwrap().apps.clone();
        let game = identify(&id, &path, self.installed(&path), &apps)?;
        Some((id, game))
    }

    /// [`installed_game`], read once per app.
    fn installed(&self, path: &Path) -> Option<String> {
        if let Some(known) = self.state.lock().unwrap().by_path.get(path) {
            return known.clone();
        }
        // Outside the lock: reading the stores' files can take a moment.
        let found = installed_game(path);
        self.state.lock().unwrap().by_path.insert(path.to_path_buf(), found.clone());
        found
    }

    /// The game a recording stopped now is of: the one in focus longest.
    pub fn recording_game(&self) -> Option<String> {
        let s = self.state.lock().unwrap();
        if s.totals.is_empty() {
            drop(s);
            return self.focused().map(|(_, g)| g.name);
        }
        longest(s.totals.iter().map(|(g, n)| (g.clone(), *n)))
    }
}

/// The game with the most seconds (a game over the desktop on a tie, then
/// by name, so the pick doesn't wobble).
fn longest(counts: impl Iterator<Item = (Option<String>, u32)>) -> Option<String> {
    counts.max_by(|(a, n), (b, m)| n.cmp(m).then(a.is_some().cmp(&b.is_some())).then(b.cmp(a))).and_then(|(g, _)| g)
}

/// Note what's in focus now.
fn sample(tracker: &Tracker) {
    let state = &tracker.state;
    let capturing = state.lock().unwrap().capturing;
    if capturing.buffer.is_none() && !capturing.record {
        return;
    }
    let game = tracker.focused().map(|(_, g)| g.name);
    let mut s = state.lock().unwrap();
    if let Some(secs) = s.capturing.buffer {
        s.recent.push_back(game.clone());
        while s.recent.len() > secs.max(1) as usize {
            s.recent.pop_front();
        }
    }
    if s.capturing.record {
        *s.totals.entry(game).or_default() += 1;
    }
}

/// Look whether a game on the list is open (has a window), while watching.
fn look(tracker: &Tracker) {
    let apps = {
        let s = tracker.state.lock().unwrap();
        if !s.watching {
            return;
        }
        s.apps.clone()
    };
    let open = !apps.is_empty() && {
        let windowed = capture::list_windowed_apps();
        apps.iter().any(|(id, _)| windowed.iter().any(|w| w.id.eq_ignore_ascii_case(id)))
    };
    let mut s = tracker.state.lock().unwrap();
    // Turned off while looking: stays off.
    s.listed_open = open && s.watching;
}

/// The game an app is, if it's one: Discord's name for it, else its store
/// folder's (`by_place`), else its name on the games and apps list.
fn identify(id: &str, path: &Path, by_place: Option<String>, apps: &[(String, String)]) -> Option<Game> {
    crate::discord::known_game(id, path)
        .or_else(|| by_place.map(|name| Game { name, icon: None }))
        .or_else(|| apps.iter().find(|(a, _)| a.eq_ignore_ascii_case(id)).map(|(_, name)| Game { name: name.clone(), icon: None }))
}

/// Where a clip goes: the folder of its game (`None`: Desktop) in the
/// library, or a folder it's been renamed to (`renamed`), or the library
/// itself without folders per game.
pub fn folder_for(lib: &Path, per_game: bool, renamed: &std::collections::BTreeMap<String, String>, game: Option<&str>) -> PathBuf {
    if !per_game {
        return lib.to_path_buf();
    }
    let folder = crate::clips::folder_name(game.unwrap_or(crate::clips::DESKTOP));
    lib.join(renamed.get(&folder).cloned().unwrap_or(folder))
}

/// A game, by where it's installed: in a Steam library (named as Steam does),
/// an Epic game (as the Epic launcher does), or in GOG's or the Xbox app's
/// games folder (by its folder).
pub fn installed_game(exe: &Path) -> Option<String> {
    let parts: Vec<String> = exe.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let after = |a: &str, b: Option<&str>| -> Option<usize> {
        (0..parts.len()).find(|&i| parts[i].eq_ignore_ascii_case(a) && b.is_none_or(|b| parts.get(i + 1).is_some_and(|p| p.eq_ignore_ascii_case(b))))
            .map(|i| i + if b.is_some() { 2 } else { 1 })
    };
    // The game's folder must hold the app, not be it.
    let folder = |i: usize| (i + 1 < parts.len()).then(|| parts[i].clone());
    if let Some((_, dir)) = capture::stores::steam_dir(exe) {
        return Some(capture::stores::steam_game(exe).map(|g| g.name).unwrap_or(dir));
    }
    if let Some(game) = capture::stores::epic_game(exe) {
        return Some(game.name);
    }
    if let Some(i) = after("GOG Galaxy", Some("Games")).or_else(|| after("GOG Games", None)) {
        return folder(i);
    }
    if let Some(i) = after("XboxGames", None) {
        return folder(i);
    }
    None
}

/// Steam's library folders: Steam's own, and those in its `libraryfolders.vdf`.
pub(crate) fn steam_libraries() -> Vec<PathBuf> {
    let Some(steam) = steam_dir() else { return Vec::new() };
    let mut libs = vec![steam.clone()];
    if let Ok(text) = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
        libs.extend(vdf_paths(&text));
    }
    let mut seen = Vec::new();
    libs.retain(|l| {
        let key = l.to_string_lossy().replace('\\', "/").to_lowercase();
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    libs
}

/// The `"path"` values of a `libraryfolders.vdf` (backslashes are escaped).
fn vdf_paths(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
            match quoted[..] {
                [key, value] if key.eq_ignore_ascii_case("path") => Some(PathBuf::from(value.replace("\\\\", "\\"))),
                _ => None,
            }
        })
        .collect()
}

pub(crate) fn steam_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
        use windows::core::{HSTRING, PCWSTR};
        let mut buf = [0u16; 520];
        let mut size = (buf.len() * 2) as u32;
        let (key, name) = (HSTRING::from(r"Software\Valve\Steam"), HSTRING::from("SteamPath"));
        // SAFETY: the buffer and its size in bytes match.
        let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.is_ok();
        let dir = found.then(|| {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            PathBuf::from(String::from_utf16_lossy(&buf[..len]))
        });
        dir.or_else(|| Some(PathBuf::from(r"C:\Program Files (x86)\Steam"))).filter(|d| d.is_dir())
    }
    #[cfg(target_os = "macos")]
    {
        dirs::data_dir().map(|d| d.join("Steam")).filter(|d| d.is_dir())
    }
    #[cfg(target_os = "linux")]
    {
        // Steam's own install, then Flathub's and the Snap Store's (each
        // keeps Steam in a home of its own).
        let home = dirs::home_dir()?;
        [
            home.join(".steam").join("steam"),
            home.join(".local").join("share").join("Steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            home.join("snap/steam/common/.local/share/Steam"),
        ]
        .into_iter()
        .find(|d| d.is_dir())
    }
}

/// Remove the game-state config files older NitroClip versions put in CS2 and
/// Dota 2 for auto-naming clips.
pub fn remove_game_configs() {
    for lib in steam_libraries() {
        let common = lib.join("steamapps").join("common");
        let dirs = [
            common.join("Counter-Strike Global Offensive").join("game").join("csgo").join("cfg"),
            common.join("dota 2 beta").join("game").join("dota").join("cfg").join("gamestate_integration"),
        ];
        for dir in dirs {
            for name in ["gamestate_integration_nitroclip.cfg", "gamestate_integration_hasteclip.cfg"] {
                let path = dir.join(name);
                match std::fs::remove_file(&path) {
                    Ok(()) => log::info!("removed old game integration config: {}", path.display()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => log::warn!("couldn't remove old game integration config {}: {e}", path.display()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_by_folder() {
        let steam = std::env::temp_dir().join(format!("hc-steam-{}", std::process::id())).join("steamapps");
        std::fs::create_dir_all(steam.join("common")).unwrap();
        std::fs::write(
            steam.join("appmanifest_730.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Counter-Strike 2\"\n\t\"installdir\"\t\t\"Counter-Strike Global Offensive\"\n\t\"UserConfig\"\n\t{\n\t\t\"name\"\t\t\"other\"\n\t}\n}\n",
        )
        .unwrap();
        let cs = steam.join("common").join("Counter-Strike Global Offensive").join("game").join("bin").join("win64").join("cs2.exe");
        assert_eq!(installed_game(&cs).as_deref(), Some("Counter-Strike 2"));
        // No manifest for it: the folder's name.
        let other = steam.join("common").join("Some Game").join("game.exe");
        assert_eq!(installed_game(&other).as_deref(), Some("Some Game"));
        // The common folder itself isn't a game.
        assert_eq!(installed_game(&steam.join("common").join("stray.exe")), None);
        std::fs::remove_dir_all(steam.parent().unwrap()).unwrap();

    }

    /// Windows paths: they only parse as such on Windows.
    #[cfg(windows)]
    #[test]
    fn games_by_store_folder() {
        assert_eq!(installed_game(Path::new(r"C:\Program Files (x86)\GOG Galaxy\Games\Cyberpunk 2077\bin\x64\Cyberpunk2077.exe")).as_deref(), Some("Cyberpunk 2077"));
        assert_eq!(installed_game(Path::new(r"D:\XboxGames\Halo Infinite\Content\HaloInfinite.exe")).as_deref(), Some("Halo Infinite"));
        assert_eq!(installed_game(Path::new(r"C:\Windows\explorer.exe")), None);
        assert_eq!(installed_game(Path::new(r"C:\Program Files\Google\Chrome\Application\chrome.exe")), None);
    }

    #[test]
    fn longest_in_focus() {
        let g = |s: &str| Some(s.to_owned());
        assert_eq!(longest([(g("CS"), 20), (None, 40)].into_iter()), None);
        assert_eq!(longest([(g("CS"), 40), (None, 20)].into_iter()), g("CS"));
        // A tie goes to the game.
        assert_eq!(longest([(g("CS"), 30), (None, 30)].into_iter()), g("CS"));
        assert_eq!(longest(std::iter::empty()), None);
    }
}
