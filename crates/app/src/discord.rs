//! "NitroClip" on your Discord profile while NitroClip runs (on unless turned
//! off in Settings → App), showing "Clipping Dispatch" / "with NitroClip"
//! while a game is being clipped or recorded, with a Get NitroClip button
//! that others see (Discord doesn't show you your own activity's buttons).
//!
//! Discord Rich Presence: the Discord app on this computer takes an activity
//! from us over its local pipe. The activity belongs to the NitroClip
//! application in Discord's developer portal ([`CLIENT_ID`]). The game's name
//! and picture come from Discord's public list of games it detects, matched
//! by executable, file description or install folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime};

use discord_rich_presence::activity::{Activity, Assets, Button, Timestamps};
use serde::{Deserialize, Serialize};

use crate::discord_ipc::Client;

/// The NitroClip application in Discord's developer portal. Discord takes the
/// activity's title and app icon from this application (the activity's own
/// `name` field is ignored).
const CLIENT_ID: &str = "1585180136515444736";
/// NitroClip's mark as an external Rich Presence image, so it needs no
/// uploaded asset on the Discord application.
const LOGO: &str = "https://raw.githubusercontent.com/kashcmdd/hasteclip/main/crates/app/assets/icon-1024.png";
/// The activity's button: NitroClip's releases, which show what it is first.
const GET: (&str, &str) = ("Get NitroClip", "https://github.com/kashcmdd/hasteclip");
/// While wanted but not connected (Discord not running yet), try again this often.
const RETRY_EVERY: Duration = Duration::from_secs(15);
/// Fetch Discord's games list again after this long (it's ~13 MB).
const GAMES_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What the profile should show.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// Recording, not just the replay buffer.
    pub recording: bool,
    /// Live.
    pub streaming: bool,
    /// Replay buffer running (even on the desktop or an unrecognised game).
    pub clipping: bool,
    /// The game being clipped, when there is one.
    pub game: Option<Game>,
    /// Since when, for Discord's "elapsed" timer: when the game or NitroClip
    /// activity showed up.
    pub since: SystemTime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub name: String,
    /// Its picture, when Discord knows the game.
    pub icon: Option<String>,
}

/// The connection to Discord, run on its own thread so a slow or missing
/// Discord never holds up the UI.
pub struct Presence {
    tx: mpsc::Sender<Option<Status>>,
    last: Option<Option<Status>>,
    connected: Arc<AtomicBool>,
}

impl Presence {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(false));
        let flag = connected.clone();
        std::thread::Builder::new()
            .name("discord".into())
            .spawn(move || run(rx, flag))
            .expect("spawn discord thread");
        Self { tx, last: None, connected }
    }

    /// Show `status`, or nothing. Cheap to call every frame: only changes go out.
    pub fn set(&mut self, status: Option<Status>) {
        if self.last.as_ref() != Some(&status) {
            self.last = Some(status.clone());
            let _ = self.tx.send(status);
        }
    }

    /// Whether Discord took the last status.
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
}

fn run(rx: mpsc::Receiver<Option<Status>>, connected: Arc<AtomicBool>) {
    let mut client: Option<Client> = None;
    let mut wanted: Option<Status> = None;
    // What Discord last took; `Some(None)` is nothing shown. `None` means out
    // of step with `wanted` and due to be sent again.
    let mut shown: Option<Option<Status>> = Some(None);
    // When the last attempt went out, so updates respect Discord's one per
    // 15 seconds limit: changes in between are merged into the latest here
    // instead of being silently dropped by Discord.
    let mut last_send: Option<Instant> = None;

    loop {
        // Off and already cleared: sleep until there's something to show.
        if wanted.is_none() && client.is_none() && shown.as_ref() == Some(&None) {
            match rx.recv() {
                Ok(status) => wanted = status,
                Err(_) => break,
            }
            continue;
        }
        // Turned off: closing the pipe clears the activity at once.
        if wanted.is_none() {
            if let Some(mut c) = client.take() {
                let _ = c.clear_activity();
                c.close();
            }
            connected.store(false, Ordering::Relaxed);
            shown = Some(None);
            last_send = None;
            continue;
        }
        // Wait for the rate-limit window (taking newer statuses meanwhile),
        // then send the latest, or a keepalive so a restarted Discord client
        // is noticed and reconnected.
        let now = Instant::now();
        let due = last_send.map_or(now, |t| t + RETRY_EVERY);
        if now < due {
            match rx.recv_timeout(due - now) {
                Ok(status) => wanted = status,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            continue;
        }
        let status = wanted.as_ref().expect("wanted checked above");
        if client.is_none() {
            match Client::connect(CLIENT_ID) {
                Ok(c) => client = Some(c),
                Err(e) => {
                    log::debug!("discord: connect failed: {e}");
                    last_send = Some(Instant::now());
                    continue;
                }
            }
        }
        let result = match &mut client {
            Some(c) => match c.set_activity(activity(status)) {
                Ok(()) => Ok(()),
                Err(first) => {
                    // A rejected game badge shouldn't cost the whole activity:
                    // try again with just NitroClip's own picture.
                    if status.game.as_ref().is_some_and(|g| g.icon.is_some()) {
                        match c.set_activity(activity_with(status, false)) {
                            Ok(()) => {
                                log::debug!("discord: game icon was rejected ({first}); showing the game without it");
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    } else {
                        Err(first)
                    }
                }
            },
            None => Err("Discord isn't connected".to_owned()),
        };
        last_send = Some(Instant::now());
        match result {
            Ok(()) => {
                shown = Some(wanted.clone());
                connected.store(true, Ordering::Relaxed);
            }
            Err(e) => {
                log::debug!("discord: setting activity failed: {e}");
                // Discord quit (or never ran): start over on the next try.
                client = None;
                shown = None;
                connected.store(false, Ordering::Relaxed);
            }
        }
    }
    if let Some(mut c) = client {
        c.close();
    }
}
fn activity(status: &Status) -> Activity<'_> {
    activity_with(status, true)
}

/// The activity with or without the game's icon badge; the badge is left off
/// if Discord rejects its external URL (the game and its state stay shown).
fn activity_with(status: &Status, game_icon: bool) -> Activity<'_> {
    let (details, state, assets) = match &status.game {
        Some(g) => {
            let doing = if status.streaming {
                "Streaming"
            } else if status.recording {
                "Recording"
            } else if status.clipping {
                "Clipping"
            } else {
                "Playing"
            };
            // Like Medal's card: the app's own mark, "Clipping Dispatch", then
            // "with NitroClip", and the game's icon as the small badge.
            let details = format!("{doing} {}", g.name);
            let icon = if game_icon { g.icon.as_deref() } else { None };
            let assets = match icon {
                Some(icon) => Assets::new().large_image(LOGO).large_text("NitroClip").small_image(icon).small_text(g.name.as_str()),
                None => Assets::new().large_image(LOGO).large_text("NitroClip"),
            };
            (details, Some("with NitroClip"), assets)
        }
        None => {
            let details = if status.streaming {
                "Streaming with NitroClip".to_owned()
            } else if status.recording {
                "Recording with NitroClip".to_owned()
            } else if status.clipping {
                "Clipping with NitroClip".to_owned()
            } else {
                "Ready to clip".to_owned()
            };
            (details, None, Assets::new().large_image(LOGO).large_text("NitroClip"))
        }
    };
    // In seconds: Discord takes milliseconds as seconds (whatever the crate
    // says), and a start that far ahead shows a timer stuck at 0:00.
    let since = status.since.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let mut activity = Activity::new()
        .name("NitroClip")
        .details(details)
        .assets(assets)
        .timestamps(Timestamps::new().start(since))
        .buttons(vec![Button::new(GET.0, GET.1)]);
    if let Some(state) = state {
        activity = activity.state(state);
    }
    activity
}

/// A game Discord knows, by the app's id (`capture::foreground_exe`) and
/// where its program is: an executable on Windows (`osu!.exe`), a bundle id
/// on macOS, looked up by its bundle's name as Discord lists them (`world
/// of warcraft.app`), a program's name on Linux. `None` until the list has
/// loaded (from the cache, or from Discord in the background).
pub fn known_game(exe: &str, path: &Path) -> Option<Game> {
    #[cfg(target_os = "macos")]
    let exe = &capture::app_file_name(exe)?;
    let builtin = builtin_game(exe);
    let Some(games) = games() else { return builtin };
    let lower = exe.to_lowercase();
    let found = games.by_exe.get(&lower);
    // The executable name may be the game's plain name (`Dispatch.exe`) even
    // when Discord lists another binary. Only games are in `by_name`, so a
    // stem match can't mistake an ordinary app for one.
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let found = found.or_else(|| games.by_name.get(stem));
    // Linux: Discord lists hardly any programs for it (8 of 11,000), but a
    // game made for both is mostly named as its Windows program is, less the
    // `.exe` (osu!'s `osu!`).
    #[cfg(target_os = "linux")]
    let found = found.or_else(|| windows_name(exe, path).and_then(|name| games.by_exe.get(&name)));
    let _ = path;
    found.map(KnownGame::game).or(builtin)
}

/// Games the app needs even when Discord's list can't be fetched (Geometry
/// Dash reports progress to NitroClip and is commonly run through Geode).
fn builtin_game(exe: &str) -> Option<Game> {
    const BUILTIN: [(&str, &str, &str); 1] = [(
        "geometrydash",
        "Geometry Dash",
        "https://cdn.discordapp.com/app-icons/356942674672091136/67f35d9429ee338d6f2824163c1b773d.png",
    )];
    let lower = exe.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let stem = stem.replace(' ', "");
    BUILTIN
        .iter()
        .find(|(name, _, _)| *name == stem)
        .map(|&(_, name, icon)| Game { name: name.to_owned(), icon: Some(icon.to_owned()) })
}

/// Discord's game for a name (`Dispatch`, `Counter-Strike 2`): its official
/// spelling and picture when the list knows it.
pub fn game_for_name(name: &str) -> Option<Game> {
    if let Some(games) = games() {
        let by_name = &games.by_name;
        let clean = name.trim();
        let key = crate::clips::folder_name(clean).to_lowercase();
        if let Some(found) = by_name.get(&key).or_else(|| by_name.get(&clean.to_lowercase())) {
            return Some(found.game());
        }
        // Window titles often add a status suffix ("Dispatch - ...",
        // "Counter-Strike 2 | Main menu"): try the part before a separator.
        for sep in [" - ", " | ", " — ", " – "] {
            if let Some((head, _)) = clean.split_once(sep) {
                let head = crate::clips::folder_name(head).to_lowercase();
                if let Some(found) = by_name.get(&head) {
                    return Some(found.game());
                }
            }
        }
    }
    builtin_game(name)
}

/// The name a native Linux program's game would have on Windows (`osu!` is
/// `osu!.exe`, a Unity or Godot game's `Game.x86_64` is `game.exe`), to
/// look it up among Discord's Windows programs. Not for what the system
/// installed, which is an app (KDE's file manager `dolphin` isn't the
/// emulator `dolphin.exe`; games it installs go in `/usr/games`), nor for
/// runtimes many games share (`java` isn't one game).
#[cfg(target_os = "linux")]
fn windows_name(exe: &str, path: &Path) -> Option<String> {
    const SYSTEM: [&str; 8] = ["/usr/", "/bin/", "/sbin/", "/lib/", "/lib64/", "/opt/", "/app/", "/snap/"];
    const GAMES: [&str; 2] = ["/usr/games/", "/usr/local/games/"];
    const RUNTIMES: [&str; 14] = ["java", "javaw", "python", "python3", "pythonw", "node", "mono", "dotnet", "love", "electron", "wine", "wine64", "bash", "sh"];
    let place = path.to_string_lossy();
    if SYSTEM.iter().any(|d| place.starts_with(d)) && !GAMES.iter().any(|d| place.starts_with(d)) {
        return None;
    }
    let mut name = exe.to_lowercase();
    if name.ends_with(".exe") {
        return None;
    }
    while let Some(stem) = [".x86_64", ".x86", ".bin", ".sh", ".appimage"].iter().find_map(|s| name.strip_suffix(s)) {
        name = stem.to_owned();
    }
    (!name.is_empty() && !RUNTIMES.contains(&name.as_str())).then(|| format!("{name}.exe"))
}

/// A game icon's URL Discord knows, by the library folder its clips go in
/// (`clips::folder_name` of its name, any case). `None` until the list has
/// loaded. Borrowed from the cached list so drawing a card allocates nothing.
pub fn icon_for_folder(folder: &str) -> Option<&'static str> {
    static BY_FOLDER: OnceLock<HashMap<String, Option<String>>> = OnceLock::new();
    let by_folder = match BY_FOLDER.get() {
        Some(map) => map,
        None => {
            let games = games()?;
            BY_FOLDER.get_or_init(|| games.by_name.iter().map(|(folder, g)| (folder.clone(), g.game().icon)).collect())
        }
    };
    let key = crate::clips::folder_name(folder).to_lowercase();
    by_folder.get(&key)?.as_deref()
}

/// An executable name Discord's list has for the game whose library folder
/// is `folder` (for pulling its icon from the program itself). Indexed once:
/// this is called for every visible card each frame, so scanning the whole
/// games map here made window moves stutter.
pub fn exe_for_folder(folder: &str) -> Option<&'static str> {
    static BY_FOLDER_EXE: OnceLock<HashMap<String, String>> = OnceLock::new();
    let map = match BY_FOLDER_EXE.get() {
        Some(map) => map,
        None => {
            let games = games()?;
            BY_FOLDER_EXE.get_or_init(|| {
                let mut map: HashMap<String, String> = HashMap::new();
                for (exe, g) in &games.by_exe {
                    map.entry(crate::clips::folder_name(&g.name).to_lowercase()).or_insert_with(|| exe.clone());
                }
                map
            })
        }
    };
    let key = crate::clips::folder_name(folder).to_lowercase();
    map.get(&key).map(String::as_str)
}

/// Discord's games by executable, once loaded: the first ask starts loading
/// them in the background (and retries every minute if that failed).
fn games() -> Option<&'static Games> {
    static GAMES: OnceLock<Option<Games>> = OnceLock::new();
    static LOADING: AtomicBool = AtomicBool::new(false);
    static LAST_TRY: OnceLock<std::sync::Mutex<Option<Instant>>> = OnceLock::new();
    if GAMES.get().is_none() && !LOADING.swap(true, Ordering::Relaxed) {
        let due = {
            let mut last = LAST_TRY.get_or_init(|| std::sync::Mutex::new(None)).lock().unwrap();
            let due = last.is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
            if due {
                *last = Some(Instant::now());
            }
            due
        };
        if due {
            std::thread::spawn(|| {
                if let Some(games) = load_games() {
                    log::info!("discord: loaded {} games for detection", games.by_exe.len());
                    let _ = GAMES.set(Some(games));
                } else {
                    log::warn!("discord: couldn't load Discord's games list; will retry");
                }
                LOADING.store(false, Ordering::Relaxed);
            });
        } else {
            LOADING.store(false, Ordering::Relaxed);
        }
    }
    GAMES.get()?.as_ref()
}

/// What's known of Discord's games.
#[derive(Serialize, Deserialize)]
struct Games {
    /// By executable, for this OS (to tell what's running); on Linux,
    /// Windows' too (a Wine or Proton game is its `.exe`, and see
    /// `windows_name`).
    by_exe: HashMap<String, KnownGame>,
    /// By library folder name (lowercase), whatever OS the game is for: a
    /// folder keeps its icon on a Mac for a game that only runs on Windows.
    by_name: HashMap<String, KnownGame>,
}

#[derive(Clone, Serialize, Deserialize)]
struct KnownGame {
    name: String,
    id: String,
    icon: String,
}

impl KnownGame {
    fn game(&self) -> Game {
        // No query string: some RPC clients reject external asset URLs with one.
        Game { name: self.name.clone(), icon: Some(format!("https://cdn.discordapp.com/app-icons/{}/{}.png", self.id, self.icon)) }
    }
}

fn games_cache() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("nitroclip").join("discord-games-5.json"))
}

/// Discord's games, from our cache while it's fresh, else downloaded (and cached).
fn load_games() -> Option<Games> {
    let cache = games_cache()?;
    let fresh = std::fs::metadata(&cache).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < GAMES_MAX_AGE));
    let cached = || serde_json::from_slice(&std::fs::read(&cache).ok()?).ok();
    if fresh && let Some(games) = cached() {
        return Some(games);
    }
    match download_games() {
        Some(games) => {
            if let Some(dir) = cache.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&cache, serde_json::to_vec(&games).unwrap_or_default());
            Some(games)
        }
        // Offline: an old list beats none.
        None => cached(),
    }
}

fn download_games() -> Option<Games> {
    #[derive(Deserialize)]
    struct App {
        id: String,
        name: String,
        icon_hash: Option<String>,
        #[serde(default)]
        executables: Vec<Exe>,
    }
    #[derive(Deserialize)]
    struct Exe {
        name: String,
        os: String,
        #[serde(default)]
        is_launcher: bool,
        arguments: Option<String>,
    }
    let apps: Vec<App> = ureq::get("https://discord.com/api/v9/applications/detectable")
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_json()
        .ok()?;
    // Executable names are paths (`win64/cs2.exe`, `osx64/dota2.app`); match
    // on the file name.
    // Some are only told apart by their arguments (`>javaw.exe`), and a few
    // names are shared by several games (`game.exe`): those can't be matched.
    let mut by_exe: HashMap<String, Option<KnownGame>> = HashMap::new();
    let mut by_name: HashMap<String, KnownGame> = HashMap::new();
    for app in apps {
        let Some(icon) = app.icon_hash else { continue };
        by_name.entry(crate::clips::folder_name(&app.name).to_lowercase()).or_insert_with(|| KnownGame { name: app.name.clone(), id: app.id.clone(), icon: icon.clone() });
        // Discord's names for the OSes.
        let ours = match std::env::consts::OS {
            "windows" => "win32",
            "macos" => "darwin",
            other => other,
        };
        for exe in app.executables {
            let os = exe.os == ours || (ours == "linux" && exe.os == "win32");
            if exe.is_launcher || exe.arguments.is_some() || exe.name.starts_with('>') || !os {
                continue;
            }
            let file = exe.name.rsplit('/').next().unwrap_or(&exe.name).to_lowercase();
            let game = KnownGame { name: app.name.clone(), id: app.id.clone(), icon: icon.clone() };
            by_exe
                .entry(file)
                .and_modify(|g| {
                    if g.as_ref().is_some_and(|g| g.id != app.id) {
                        *g = None;
                    }
                })
                .or_insert(Some(game));
        }
    }
    Some(Games { by_exe: by_exe.into_iter().filter_map(|(exe, g)| Some((exe, g?))).collect(), by_name })
}

#[cfg(test)]
mod tests {
    /// A native Linux game is looked up by its Windows name; what the system
    /// installed, and shared runtimes, aren't.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_programs_by_their_windows_name() {
        use std::path::Path;
        let name = |exe: &str, path: &str| super::windows_name(exe, Path::new(path));
        assert_eq!(name("osu!", "/tmp/.mount_osu.ApgBOjon/usr/bin/osu!").as_deref(), Some("osu!.exe"), "an AppImage");
        assert_eq!(name("Game.x86_64", "/home/me/Games/game/Game.x86_64").as_deref(), Some("game.exe"));
        assert_eq!(name("terraria.bin.x86", "/home/me/Games/Terraria/terraria.bin.x86").as_deref(), Some("terraria.exe"));
        assert_eq!(name("supertuxkart", "/usr/games/supertuxkart").as_deref(), Some("supertuxkart.exe"));
        assert_eq!(name("dolphin", "/usr/bin/dolphin"), None, "KDE's file manager, not the emulator");
        assert_eq!(name("chrome", "/opt/google/chrome/chrome"), None);
        assert_eq!(name("krita", "/app/bin/krita"), None, "a Flatpak");
        assert_eq!(name("java", "/home/me/.local/share/PrismLauncher/java/bin/java"), None, "a runtime");
        assert_eq!(name("game.exe", "/home/me/Games/wine/game.exe"), None, "already a Windows name");
    }

    #[test]
    fn activity_shows_nitroclip_or_the_clipped_game() {
        use std::time::{Duration, SystemTime};
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let game = super::Status { recording: false, streaming: false, clipping: true, game: Some(super::Game { name: "Dispatch".into(), icon: None }), since: at };
        let json = serde_json::to_value(super::activity(&game)).unwrap();
        assert_eq!(json["name"], "NitroClip");
        assert_eq!(json["details"], "Clipping Dispatch");
        assert_eq!(json["state"], "with NitroClip");
        assert_eq!(json["buttons"][0]["label"], "Get NitroClip");
        assert_eq!(json["assets"]["large_image"], "https://raw.githubusercontent.com/kashcmdd/hasteclip/main/crates/app/assets/icon-1024.png");
        let idle = super::Status { recording: false, streaming: false, clipping: false, game: None, since: at };
        let json = serde_json::to_value(super::activity(&idle)).unwrap();
        assert_eq!(json["name"], "NitroClip");
        assert_eq!(json["details"], "Ready to clip");
        assert!(json.get("state").is_none());
        assert_eq!(json["assets"]["large_image"], "https://raw.githubusercontent.com/kashcmdd/hasteclip/main/crates/app/assets/icon-1024.png");
        let clipping_no_game = super::Status { clipping: true, ..idle.clone() };
        assert_eq!(serde_json::to_value(super::activity(&clipping_no_game)).unwrap()["details"], "Clipping with NitroClip");
        let recording = super::Status { recording: true, ..idle.clone() };
        let json = serde_json::to_value(super::activity(&recording)).unwrap();
        assert_eq!(json["details"], "Recording with NitroClip");
        // Idle with a game open still names it; a rejected game badge can be
        // left off while the game's name and state stay.
        let playing = super::Status { game: Some(super::Game { name: "Geometry Dash".into(), icon: Some("https://cdn.discordapp.com/app-icons/1/2.png".into()) }), ..idle.clone() };
        let json = serde_json::to_value(super::activity(&playing)).unwrap();
        assert_eq!(json["details"], "Playing Geometry Dash");
        assert_eq!(json["state"], "with NitroClip");
        assert_eq!(json["assets"]["small_image"], "https://cdn.discordapp.com/app-icons/1/2.png");
        let plain = serde_json::to_value(super::activity_with(&playing, false)).unwrap();
        assert_eq!(plain["details"], "Playing Geometry Dash");
        assert_eq!(plain["state"], "with NitroClip");
        assert!(plain["assets"].get("small_image").is_none());
        let clipping = super::Status { clipping: true, ..playing.clone() };
        assert_eq!(serde_json::to_value(super::activity(&clipping)).unwrap()["details"], "Clipping Geometry Dash");
    }

    #[test]
    fn geometry_dash_is_known_without_discord_list() {
        let game = super::builtin_game("GeometryDash.exe").expect("built-in Geometry Dash");
        assert_eq!(game.name, "Geometry Dash");
        assert_eq!(game.icon.as_deref(), Some("https://cdn.discordapp.com/app-icons/356942674672091136/67f35d9429ee338d6f2824163c1b773d.png"));
        assert!(super::builtin_game("not-a-game.exe").is_none());
    }

    /// Downloads Discord's real list: `cargo test -p nitroclip discord -- --ignored`.
    #[test]
    #[ignore = "network"]
    fn finds_games_by_executable() {
        let games = super::download_games().expect("download and parse Discord's games");
        assert_eq!(games.by_exe["osu!.exe"].name, "osu!");
        assert_eq!(games.by_exe["cs2.exe"].name, "Counter-Strike 2");
        assert_eq!(games.by_exe["geometrydash.exe"].name, "Geometry Dash");
        assert!(!games.by_exe.contains_key("game.exe"), "names shared by several games are dropped");
        assert_eq!(games.by_name["counter-strike 2"].name, "Counter-Strike 2");
        // osu!lazer on Linux, from its AppImage: known by its Windows name.
        #[cfg(target_os = "linux")]
        {
            let name = super::windows_name("osu!", std::path::Path::new("/tmp/.mount_osu.ApgBOjon/usr/bin/osu!")).unwrap();
            assert_eq!(games.by_exe[&name].name, "osu!");
        }
    }
}
