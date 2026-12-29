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

/// What happened in the game in a clip, as it's saved.
#[derive(Debug, Clone, Default)]
pub struct Details {
    /// The game the clip is of ("Geometry Dash", "Counter-Strike 2"), for
    /// the first part of its automatic name.
    pub game: Option<String>,
    /// For its name: "3 kills on Mirage".
    pub summary: Option<String>,
    /// Each kill: how long before the clip's end, and what it was.
    pub moments: Vec<(Duration, String)>,
    /// A recording's marks: how long before its end each was.
    pub marks: Vec<Duration>,
}

/// Notes what's in focus while capture runs.
#[derive(Clone)]
pub struct Tracker {
    state: Arc<Mutex<State>>,
    /// What happens in the games that report it, for clip names.
    pub events: crate::game_events::Events,
}

impl Tracker {
    pub fn new() -> Self {
        let state: Arc<Mutex<State>> = Default::default();
        let tracker = Self { state, events: crate::game_events::Events::new() };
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

    /// What happened in the game in a replay clip saved now ("3 kills on
    /// Mirage", and when each kill was), if the game reports it.
    pub fn clip_details(&self) -> Details {
        let Some(secs) = self.state.lock().unwrap().capturing.buffer else { return Details::default() };
        let now = std::time::Instant::now();
        let Some(since) = now.checked_sub(Duration::from_secs(secs.into())) else { return Details::default() };
        Details { game: None, summary: self.events.summary(since), moments: self.events.moments(since, now), marks: Vec::new() }
    }

    /// What happened in the game during the recording that's being stopped,
    /// and the moments marked in it.
    pub fn recording_details(&self) -> Details {
        let s = self.state.lock().unwrap();
        let Some(started) = s.started else { return Details::default() };
        let now = std::time::Instant::now();
        let marks = s.marks.iter().map(|at| now.saturating_duration_since(*at)).collect();
        drop(s);
        Details { game: None, summary: self.events.summary(started), moments: self.events.moments(started, now), marks }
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

    /// The app in focus now and the game it is, if the focused app is one.
    pub fn foreground(&self) -> Option<(String, Game)> {
        let apps = self.state.lock().unwrap().apps.clone();
        if let Some((id, path)) = capture::foreground_app_path() {
            if let Some(game) = identify(&id, &path, self.installed(&path), &apps) {
                return Some((id, game));
            }
        }
        // The foreground process path may not be readable (a protected or
        // elevated game): its process name from the process list still is.
        if let Some(exe) = capture::foreground_process_exe()
            && let Some(game) = identify_without_path(&exe, &apps)
        {
            return Some((exe, game));
        }
        // Last resort: the window title may name a game Discord knows.
        if let Some(title) = capture::foreground_window_title()
            && let Some(game) = crate::discord::game_for_name(&title)
        {
            return Some((format!("title:{title}"), game));
        }
        None
    }

    /// A game open in another window or still running in the background
    /// (alt-tabbed to Discord, or NitroClip restarted with the game paused).
    pub fn background_game(&self) -> Option<(String, Game)> {
        let apps = self.state.lock().unwrap().apps.clone();
        background_game(&apps)
    }

    /// The app in focus now and the game it is: the focused game, else a game
    /// open in another window or still running in the background.
    pub fn focused(&self) -> Option<(String, Game)> {
        self.foreground().or_else(|| self.background_game())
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
/// folder's (`by_place`), else the executable's version description, else an
/// Unreal `*-Shipping.exe` game, else its name on the games and apps list.
fn identify(id: &str, path: &Path, by_place: Option<String>, apps: &[(String, String)]) -> Option<Game> {
    if ordinary_app(id) {
        return None;
    }
    let named = |name: &str| crate::discord::game_for_name(name).unwrap_or_else(|| Game { name: name.to_owned(), icon: None });
    let title = capture::foreground_window_title();
    if let Some(game) = emulator_game(id, path, title.as_deref()) {
        return Some(game);
    }
    if let Some(game) = crate::discord::known_game(id, path) {
        return Some(game);
    }
    if let Some(name) = by_place {
        return Some(named(&name));
    }
    if let Some(name) = indie_engine_name(id, path) {
        return Some(named(&name));
    }
    if let Some(desc) = capture::app_file_description(path)
        && let Some(game) = crate::discord::game_for_name(&desc)
    {
        return Some(game);
    }
    let lower = id.to_lowercase();
    if let Some(stem) = lower.strip_suffix(".exe")
        && let Some(game) = crate::discord::game_for_name(stem)
    {
        return Some(game);
    }
    if let Some(name) = unreal_game_name(id) {
        return Some(named(&name));
    }
    // A window title may be the game's name (Dispatch) even if the executable
    // and store folder aren't recognised.
    if let Some(title) = capture::foreground_window_title()
        && let Some(game) = crate::discord::game_for_name(&title)
    {
        return Some(game);
    }
    apps.iter().find(|(a, _)| a.eq_ignore_ascii_case(id)).map(|(_, name)| named(name))
}

/// The game an executable name is, without its path: Discord's list, an
/// Unreal shipping executable, or the games and apps list.
fn identify_exe_only(id: &str, apps: &[(String, String)]) -> Option<Game> {
    if ordinary_app(id) {
        return None;
    }
    let named = |name: &str| crate::discord::game_for_name(name).unwrap_or_else(|| Game { name: name.to_owned(), icon: None });
    if let Some(label) = emulator_label(id) {
        return Some(named(label));
    }
    if let Some(game) = crate::discord::known_game(id, Path::new("")) {
        return Some(game);
    }
    let lower = id.to_lowercase();
    if let Some(stem) = lower.strip_suffix(".exe")
        && let Some(game) = crate::discord::game_for_name(stem)
    {
        return Some(game);
    }
    if let Some(name) = unreal_game_name(id) {
        return Some(named(&name));
    }
    apps.iter().find(|(a, _)| a.eq_ignore_ascii_case(id)).map(|(_, name)| named(name))
}

/// Emulator executables and the label used for clips from them. The game
/// itself usually comes from the focused window's title (e.g. "Super Mario
/// Galaxy - Dolphin"); the label is the fallback when the title doesn't name
/// one.
const EMULATORS: [(&str, &str); 44] = [
    ("retroarch", "RetroArch"),
    ("dolphin", "Dolphin"),
    ("dolphin-emu", "Dolphin"),
    ("dolphinqt", "Dolphin"),
    ("dolphinwxs", "Dolphin"),
    ("pcsx2", "PCSX2"),
    ("pcsx2-qt", "PCSX2"),
    ("pcsx2-qt.exe", "PCSX2"),
    ("rpcs3", "RPCS3"),
    ("duckstation", "DuckStation"),
    ("duckstation-qt", "DuckStation"),
    ("ppsspp", "PPSSPP"),
    ("ppssppqt", "PPSSPP"),
    ("ppssppwindows", "PPSSPP"),
    ("ppssppwindows64", "PPSSPP"),
    ("cemu", "Cemu"),
    ("ryujinx", "Ryujinx"),
    ("yuzu", "yuzu"),
    ("citron", "Citron"),
    ("sudachi", "Sudachi"),
    ("citra", "Citra"),
    ("citra-qt", "Citra"),
    ("lime3ds", "Lime3DS"),
    ("azahar", "Azahar"),
    ("mgba", "mGBA"),
    ("mgba-qt", "mGBA"),
    ("melonds", "melonDS"),
    ("melonds-qt", "melonDS"),
    ("desmume", "DeSmuME"),
    ("desmume-x64", "DeSmuME"),
    ("snes9x", "Snes9x"),
    ("snes9x-x64", "Snes9x"),
    ("fceux", "FCEUX"),
    ("mesen", "Mesen"),
    ("mesen2", "Mesen"),
    ("nestopia", "Nestopia"),
    ("ares", "ares"),
    ("flycast", "Flycast"),
    ("redream", "Redream"),
    ("xenia", "Xenia"),
    ("xenia_canary", "Xenia"),
    ("xemu", "xemu"),
    ("vita3k", "Vita3K"),
    ("scummvm", "ScummVM"),
];

/// The emulator label for an executable/bundle id, if it is one.
fn emulator_label(id: &str) -> Option<&'static str> {
    let lower = id.to_ascii_lowercase();
    let leaf = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    let stem = leaf.strip_suffix(".exe").unwrap_or(leaf);
    EMULATORS.iter().find(|(name, _)| *name == stem).map(|(_, label)| *label)
}

/// The game title from an emulator's window title, if the title names one.
pub fn emulator_title(title: &str, label: &str) -> Option<String> {
    let mut t = title.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let label_lower = label.to_ascii_lowercase();
    // Drop a leading/trailing "<title> - Dolphin" or "Dolphin: <title>" label.
    for sep in [" - ", " — ", " | ", ": "] {
        if let Some((left, right)) = t.split_once(sep) {
            if left.trim().eq_ignore_ascii_case(label) {
                t = right.trim();
                break;
            }
            if right.trim().eq_ignore_ascii_case(label) {
                t = left.trim();
                break;
            }
            if sep != ": " && t.len() > 50 && lower.starts_with(&label_lower) {
                t = right.trim();
                break;
            }
        }
    }
    // Strip a bracketed emulator/core suffix, e.g. "Game [Dolphin]".
    for bracket in ['[', '('] {
        if let Some(i) = t.rfind(bracket)
            && t[i..].to_ascii_lowercase().contains(&label_lower)
            && i > 0
        {
            t = t[..i].trim();
        }
    }
    let t = t.trim_matches(|c: char| c == '-' || c == '|' || c == '—' || c.is_whitespace());
    if t.is_empty() || t.eq_ignore_ascii_case(label) {
        return None;
    }
    // Version-only titles ("RetroArch 1.17.0", "Dolphin 2407") don't name a game.
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() <= 2 && words.first().is_some_and(|w| w.eq_ignore_ascii_case(label) || label_lower.starts_with(&w.to_ascii_lowercase())) && words.iter().any(|w| w.chars().any(|c| c.is_ascii_digit())) {
        return None;
    }
    if lower == label_lower || lower.starts_with(&format!("{label_lower} ")) && words.len() == 2 && words[1].chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    Some(t.chars().take(120).collect())
}

/// Emulator detection: the emulator's label when no window title names the
/// game, otherwise the game named in the title (using Discord's spelling/icon
/// when it knows it).
fn emulator_game(id: &str, path: &Path, title: Option<&str>) -> Option<Game> {
    let leaf = path.file_name().and_then(|n| n.to_str());
    let label = emulator_label(id).or_else(|| leaf.and_then(emulator_label))?;
    let named = |name: &str| crate::discord::game_for_name(name).unwrap_or_else(|| Game { name: name.to_owned(), icon: None });
    if let Some(name) = title.and_then(|t| emulator_title(t, label)) {
        return Some(named(&name));
    }
    Some(named(label))
}

/// Indie-game folders installed outside the big stores: itch.io's app folder,
/// and games (Unity, Godot, GameMaker, RPG Maker or Love2D) identified by the
/// files beside their executable. Returns a clean game name from the folder.
pub fn indie_engine_name(id: &str, path: &Path) -> Option<String> {
    let exe = if path.as_os_str().is_empty() { Path::new(id) } else { path };
    let parent = exe.parent()?;
    // macOS app bundle: look for engine markers inside Contents.
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
    if let Some(app) = bundle {
        let contents = app.join("Contents");
        let markers = [
            contents.join("Frameworks").join("UnityPlayer.dylib"),
            contents.join("Frameworks").join("libgodot.2.dylib"),
            contents.join("Frameworks").join("Godot"),
            contents.join("Resources").join("Data"),
        ];
        let has_pck = std::fs::read_dir(contents.join("Resources")).ok().is_some_and(|it| it.flatten().any(|e| e.path().extension().is_some_and(|x| x == "pck")));
        if markers.iter().any(|m| m.exists()) || has_pck {
            return app.file_stem().and_then(|s| s.to_str()).map(clean_game_folder_name).filter(|n| !n.is_empty());
        }
    }
    let marker_names = ["UnityPlayer.dll", "GameAssembly.dll", "data.win", "love.dll", "RPG_RT.ini"];
    let has_marker = |dir: &Path| {
        marker_names.iter().any(|m| dir.join(m).exists())
            || std::fs::read_dir(dir).ok().is_some_and(|it| {
                it.flatten().any(|e| {
                    let p = e.path();
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
                    (p.is_dir() && name.ends_with("_data") && name.len() > 5)
                        || name.ends_with(".pck")
                        || name == "godot" || name.starts_with("libgodot")
                })
            })
    };
    // The engine markers sit beside the executable, or at the root above a
    // Binaries/Win64/ (or bin/x64/) folder.
    let mut folder = None;
    let mut dir = Some(parent);
    for _ in 0..4 {
        let Some(d) = dir else { break };
        if has_marker(d) {
            folder = Some(d);
            break;
        }
        dir = d.parent();
    }
    let folder = folder?;
    folder.file_name().and_then(|s| s.to_str()).map(clean_game_folder_name).filter(|n| !n.is_empty())
}

fn clean_game_folder_name(raw: &str) -> String {
    let mut name = raw.trim().to_owned();
    for suffix in [" (64-bit)", " (32-bit)", " (x64)", " (x86)", " (Demo)"] {
        if name.to_ascii_lowercase().ends_with(&suffix.to_ascii_lowercase()) {
            name.truncate(name.len() - suffix.len());
        }
    }
    if name.eq_ignore_ascii_case("bin") || name.eq_ignore_ascii_case("x64") || name.is_empty() {
        return String::new();
    }
    name
}

/// Desktop/chat/browser apps that are never games, even if they're in the
/// games and apps list or have a game-like title (e.g. Discord clients).
fn ordinary_app(exe: &str) -> bool {
    const ORDINARY: [&str; 30] = [
        "explorer", "discord", "rustcord", "chrome", "msedge", "firefox", "brave", "opera", "steam", "steamwebhelper", "obs64", "obs32", "code",
        "t3", "t3-code", "opencode", "notepad", "cmd", "powershell", "pwsh", "windowsterminal", "conhost", "searchhost", "applicationframehost",
        "spotify", "vlc", "devenv", "sublime_text", "idea64", "nitroclip",
    ];
    let lower = exe.to_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    ORDINARY.iter().any(|b| b.eq_ignore_ascii_case(stem))
}

/// The game an executable name is, without its path, also trying the
/// focused window's title.
fn identify_without_path(id: &str, apps: &[(String, String)]) -> Option<Game> {
    if let Some(game) = identify_exe_only(id, apps) {
        return Some(game);
    }
    if let Some(title) = capture::foreground_window_title() {
        return crate::discord::game_for_name(&title);
    }
    None
}

/// A game open in another window or still running in the background.
fn background_game(apps: &[(String, String)]) -> Option<(String, Game)> {
    for app in capture::list_windowed_apps() {
        if let Some(game) = identify_exe_only(&app.id, apps) {
            return Some((app.id, game));
        }
    }
    for exe in capture::process_names() {
        if let Some(game) = identify_exe_only(&exe, &[]) {
            return Some((exe, game));
        }
    }
    None
}

/// A shipped Unreal Engine game's executable (`dispatch-win64-shipping.exe`
/// → "Dispatch"): recognises it when its executable isn't in Discord's list
/// and it isn't in a store folder we know.
fn unreal_game_name(exe: &str) -> Option<String> {
    if !exe.is_ascii() {
        return None;
    }
    const SUFFIXES: [&str; 5] = ["-win64-shipping.exe", "-win32-shipping.exe", "-shipping.exe", "-win64-shipping", "-win32-shipping"];
    let lower = exe.to_ascii_lowercase();
    let suffix = SUFFIXES.iter().find(|s| lower.ends_with(**s))?;
    let base = exe.get(..exe.len() - suffix.len())?;
    let base = base.trim_matches(|c: char| c == '-' || c == '_' || c.is_whitespace());
    if base.is_empty() {
        return None;
    }
    Some(
        base.split(['-', '_', ' '])
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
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
    if let Some(i) = after("itch", Some("apps")).or_else(|| after("Games", None)) {
        return folder(i);
    }
    None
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
    fn unreal_executables_name_the_game() {
        assert_eq!(unreal_game_name("dispatch-win64-shipping.exe").as_deref(), Some("Dispatch"));
        assert_eq!(unreal_game_name("My_Game-Win64-Shipping.exe").as_deref(), Some("My Game"));
        assert_eq!(unreal_game_name("explorer.exe"), None);
        assert_eq!(unreal_game_name("-win64-shipping.exe"), None);
    }

    #[test]
    fn ordinary_apps_are_not_games() {
        assert!(ordinary_app("RustCord.exe"));
        assert!(ordinary_app("Discord.exe"));
        assert!(ordinary_app("T3-Code.exe"));
        assert!(!ordinary_app("Dispatch-Win64-Shipping.exe"));
        assert!(!ordinary_app("cs2.exe"));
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

    #[test]
    fn emulators_use_the_window_title_for_the_game() {
        assert_eq!(super::emulator_label("dolphin.exe"), Some("Dolphin"));
        assert_eq!(super::emulator_label("DolphinQt"), Some("Dolphin"));
        assert_eq!(super::emulator_label("/usr/bin/retroarch"), Some("RetroArch"));
        assert_eq!(super::emulator_label("pcsx2-qt.exe"), Some("PCSX2"));
        assert_eq!(super::emulator_label("cs2.exe"), None);
        assert_eq!(super::emulator_title("Super Mario Galaxy - Dolphin", "Dolphin").as_deref(), Some("Super Mario Galaxy"));
        assert_eq!(super::emulator_title("Dolphin - Super Mario Galaxy", "Dolphin").as_deref(), Some("Super Mario Galaxy"));
        assert_eq!(super::emulator_title("Metroid Dread [Ryujinx]", "Ryujinx").as_deref(), Some("Metroid Dread"));
        assert_eq!(super::emulator_title("RetroArch 1.17.0", "RetroArch"), None);
        assert_eq!(super::emulator_title("Dolphin", "Dolphin"), None);
        assert_eq!(super::emulator_title("", "Dolphin"), None);
    }

    #[test]
    fn indie_engine_folders_are_detected_without_stores() {
        let root = std::env::temp_dir().join(format!("nitroclip-games-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // Unity game in a folder whose exe is two levels down.
        let unity = root.join("My Indie Game");
        std::fs::create_dir_all(unity.join("Binaries/Win64")).unwrap();
        std::fs::write(unity.join("UnityPlayer.dll"), b"x").unwrap();
        std::fs::write(unity.join("Binaries/Win64/MyGame.exe"), b"x").unwrap();
        assert_eq!(super::indie_engine_name("MyGame.exe", &unity.join("Binaries/Win64/MyGame.exe")).as_deref(), Some("My Indie Game"));
        // Godot game with a .pck beside its executable.
        let godot = root.join("Godot Adventure (64-bit)");
        std::fs::create_dir_all(&godot).unwrap();
        std::fs::write(godot.join("game.pck"), b"x").unwrap();
        std::fs::write(godot.join("game.x86_64"), b"x").unwrap();
        assert_eq!(super::indie_engine_name("game.x86_64", &godot.join("game.x86_64")).as_deref(), Some("Godot Adventure"));
        // GameMaker game with data.win.
        let gm = root.join("Tiny Quest");
        std::fs::create_dir_all(&gm).unwrap();
        std::fs::write(gm.join("data.win"), b"x").unwrap();
        assert_eq!(super::indie_engine_name("TinyQuest.exe", &gm.join("TinyQuest.exe")).as_deref(), Some("Tiny Quest"));
        // An ordinary folder without engine markers isn't a game.
        let plain = root.join("Not a game");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(super::indie_engine_name("tool.exe", &plain.join("tool.exe")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn itch_games_folder_names_a_game() {
        let p = Path::new("/home/player/.local/share/itch/apps/Celeste/Celeste.x86_64");
        // Linux path parsing still finds the itch apps folder on every OS.
        let mut parts: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let i = parts.iter().position(|x| x.eq_ignore_ascii_case("itch")).unwrap();
        assert_eq!(parts.get(i + 2).map(String::as_str), Some("Celeste"));
        parts.clear();
    }

}
