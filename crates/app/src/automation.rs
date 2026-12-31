//! Native automation entry points, shared by the `nitroclip --action …` CLI,
//! the `nitroclip://` URL scheme and desktop shortcuts:
//!
//! - **macOS Shortcuts**: NitroClip.app registers the `nitroclip` URL scheme
//!   and answers `kAEGetURL` events while it runs. A Shortcut's *Open URLs*
//!   action can call `nitroclip://save-clip` or `nitroclip://mark-moment`.
//! - **Linux desktop actions**: the `.desktop` file declares `SaveClip` and
//!   `MarkMoment` actions (`linux_desktop.rs`); desktops show them in the
//!   launcher's context menu and automation tools can bind the same command.
//! - **Windows**: the `nitroclip` URL protocol is registered under
//!   `HKCU\Software\Classes` and the CLI command works from shortcuts too.
//!
//! All of them use the same local control protocol as Stream Deck
//! (`control.rs`), so the running app saves a clip, marks the moment, or
//! says why it can't.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// URL actions are rate-limited: at least this long between accepted actions...
const URL_ACTION_GAP: Duration = Duration::from_secs(3);
/// ...and at most this many in a rolling minute.
const URL_ACTIONS_PER_MINUTE: usize = 5;

/// Whether a URL-origin action is allowed now: prunes old timestamps, checks
/// the gap and rolling-minute cap, and records `now` when allowed.
pub fn allow_url_action(log: &mut Vec<Instant>, now: Instant) -> bool {
    log.retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(60));
    if log.last().is_some_and(|t| now.saturating_duration_since(*t) < URL_ACTION_GAP) || log.len() >= URL_ACTIONS_PER_MINUTE {
        return false;
    }
    log.push(now);
    true
}

use serde::{Deserialize, Serialize};

/// An automation action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    /// Save a clip while clipping, or mark the moment while recording.
    SaveClip,
    /// Mark the moment in the recording.
    MarkMoment,
}

/// Where an action launch came from: an explicit local CLI command or a
/// `nitroclip://` URL opened by a browser/Shortcuts. URL launches are
/// untrusted and subject to the web-links setting and rate limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Cli,
    Url,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invocation {
    pub action: Action,
    pub source: Source,
}

impl Action {
    pub fn slug(self) -> &'static str {
        match self {
            Action::SaveClip => "save-clip",
            Action::MarkMoment => "mark-moment",
        }
    }

    pub fn url(self) -> String {
        format!("nitroclip://{}", self.slug())
    }

    fn request_line(self, source: Source) -> String {
        match (self, source) {
            (Action::SaveClip, Source::Cli) => r#"{"id":1,"do":"save_clip"}"#.to_owned(),
            (Action::MarkMoment, Source::Cli) => r#"{"id":1,"do":"mark"}"#.to_owned(),
            (action, Source::Url) => format!(r#"{{"id":1,"do":"url_action","action":"{}"}}"#, action.slug()),
        }
    }
}

/// Read an action from a `nitroclip://` URL.
pub fn action_from_url(url: &str) -> Option<Action> {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("nitroclip://")?;
    let path = rest.split(['?', '#']).next().unwrap_or("").trim_matches('/');
    match path {
        "save-clip" | "save_clip" | "save" | "saveclip" => Some(Action::SaveClip),
        "mark" | "mark-moment" | "mark_moment" | "markmoment" => Some(Action::MarkMoment),
        _ => None,
    }
}

/// Read an action and its trust source from command-line arguments (without
/// the program name): `--action save-clip`, `-a mark-moment`,
/// `action save-clip` are explicit CLI invocations (trusted); a bare
/// `nitroclip://…` URL (how browsers and macOS Shortcuts launch the app) is
/// a URL invocation (untrusted, see [`Source::Url`]).
pub fn invocation_from_args(args: impl IntoIterator<Item = String>) -> Option<Invocation> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let lower = arg.to_ascii_lowercase();
        if lower == "--action" || lower == "-a" || lower == "action" {
            let value = args.next()?;
            if let Some(action) = action_from_url(&format!("nitroclip://{}", value.trim_matches('/'))) {
                return Some(Invocation { action, source: Source::Cli });
            }
        } else if let Some(action) = action_from_url(&arg) {
            return Some(Invocation { action, source: Source::Url });
        } else if let Some(action) = lower.strip_prefix("--action=").and_then(|v| action_from_url(&format!("nitroclip://{}", v.trim_matches('/')))) {
            return Some(Invocation { action, source: Source::Cli });
        }
    }
    None
}

/// Ask the running NitroClip to do `action` over its local control port.
/// Returns NitroClip's reason when it couldn't do it.
pub fn run(action: Action, source: Source) -> Result<(), String> {
    run_on(crate::tray::PORT, action, source)
}

fn run_on(port: u16, action: Action, source: Source) -> Result<(), String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_err(|_| "NitroClip isn't running (or isn't responding on its control port)".to_owned())?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let client = match source {
        Source::Cli => "nitroclip-automation",
        Source::Url => "nitroclip-url",
    };
    let hello = format!("ctrl{{\"hello\":2,\"client\":\"{client}\"}}\n");
    stream.write_all(hello.as_bytes()).map_err(|e| format!("Couldn't reach NitroClip: {e}"))?;
    stream.write_all(action.request_line(source).as_bytes()).map_err(|e| format!("Couldn't send the action: {e}"))?;
    stream.write_all(b"\n").map_err(|e| format!("Couldn't send the action: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| format!("NitroClip didn't answer: {e}"))?;
        if n == 0 {
            return Err("NitroClip closed the connection without answering".into());
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if value.get("reply").and_then(|v| v.as_u64()) == Some(1) {
            if value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                return Ok(());
            }
            let why = value.get("why").and_then(|v| v.as_str()).unwrap_or("NitroClip couldn't do that");
            return Err(why.to_owned());
        }
    }
}

/// Make sure the OS knows the `nitroclip://` URL scheme on platforms where
/// it's registered at runtime. Linux's desktop integration and macOS's app
/// bundle already declare it; Windows keeps it under HKCU for the current
/// executable.
pub fn register_url_scheme() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(exe) = std::env::current_exe() else { return };
        let exe = exe.display().to_string();
        let icon = format!("{exe},0");
        let command = format!("\"{exe}\" \"%1\"");
        let entries: [(&str, &[&str]); 4] = [
            (r"HKCU\Software\Classes\nitroclip", &["/ve", "/d", "URL:NitroClip", "/f"]),
            (r"HKCU\Software\Classes\nitroclip", &["/v", "URL Protocol", "/d", "", "/f"]),
            (r"HKCU\Software\Classes\nitroclip\DefaultIcon", &["/ve", "/d", &icon, "/f"]),
            (r"HKCU\Software\Classes\nitroclip\shell\open\command", &["/ve", "/d", &command, "/f"]),
        ];
        for (key, args) in entries {
            let mut cmd = std::process::Command::new("reg");
            cmd.arg("add").arg(key).args(args);
            let _ = cmd.creation_flags(CREATE_NO_WINDOW).output();
        }
    }
    #[cfg(not(windows))]
    {
        // Declared by the app bundle (macOS) or the .desktop file (Linux).
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_actions_are_off_by_default_and_rate_limited() {
        assert!(!crate::settings::RecordSettings::default().allow_web_actions);
        let base = Instant::now();
        let mut log = Vec::new();
        assert!(allow_url_action(&mut log, base));
        assert!(!allow_url_action(&mut log, base + Duration::from_secs(1)), "gap enforced");
        assert!(allow_url_action(&mut log, base + Duration::from_secs(4)));
        assert!(allow_url_action(&mut log, base + Duration::from_secs(8)));
        assert!(allow_url_action(&mut log, base + Duration::from_secs(12)));
        assert!(allow_url_action(&mut log, base + Duration::from_secs(16)));
        assert_eq!(log.len(), 5);
        assert!(!allow_url_action(&mut log, base + Duration::from_secs(20)), "five a minute at most");
        assert!(allow_url_action(&mut log, base + Duration::from_secs(61)), "old entries expire");
    }

    #[test]
    fn parses_urls_and_arguments() {
        assert_eq!(action_from_url("nitroclip://save-clip"), Some(Action::SaveClip));
        assert_eq!(action_from_url("NITROCLIP://save_clip/"), Some(Action::SaveClip));
        assert_eq!(action_from_url("nitroclip://mark-moment"), Some(Action::MarkMoment));
        assert_eq!(action_from_url("nitroclip://mark?source=shortcut"), Some(Action::MarkMoment));
        assert_eq!(action_from_url("nitroclip://nope"), None);
        assert_eq!(action_from_url("https://example.com/save-clip"), None);
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let cli = |action| Some(Invocation { action, source: Source::Cli });
        let url = |action| Some(Invocation { action, source: Source::Url });
        assert_eq!(invocation_from_args(args(&["--action", "save-clip"])), cli(Action::SaveClip));
        assert_eq!(invocation_from_args(args(&["-a", "mark"])), cli(Action::MarkMoment));
        assert_eq!(invocation_from_args(args(&["action", "save-clip"])), cli(Action::SaveClip));
        assert_eq!(invocation_from_args(args(&["--action=mark-moment"])), cli(Action::MarkMoment));
        assert_eq!(invocation_from_args(args(&["nitroclip://save-clip"])), url(Action::SaveClip));
        assert_eq!(invocation_from_args(args(&["--autostart"])), None);
    }

    #[test]
    fn cli_speaks_the_local_control_protocol() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut hello = String::new();
            let mut request = String::new();
            reader.read_line(&mut hello).unwrap();
            reader.read_line(&mut request).unwrap();
            stream.write_all(b"{\"hello\":2,\"app\":\"NitroClip\"}\n{\"state\":{}}\n").unwrap();
            let ok = request.contains("\"do\":\"save_clip\"");
            let reply = if ok { "{\"reply\":1,\"ok\":true}\n" } else { "{\"reply\":1,\"ok\":false,\"why\":\"Not recording\"}\n" };
            stream.write_all(reply.as_bytes()).unwrap();
            (hello, request)
        });
        assert_eq!(run_on(port, Action::SaveClip, Source::Cli), Ok(()));
        let (hello, request) = server.join().unwrap();
        assert!(hello.starts_with("ctrl{\"hello\":2"), "{hello}");
        assert!(request.contains("\"do\":\"save_clip\""), "{request}");

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            reader.read_line(&mut line).unwrap();
            stream.write_all(b"{\"reply\":1,\"ok\":false,\"why\":\"Not recording\"}\n").unwrap();
        });
        assert_eq!(run_on(port, Action::MarkMoment, Source::Cli), Err("Not recording".into()));
        server.join().unwrap();

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            reader.read_line(&mut line).unwrap();
            stream.write_all(b"{\"reply\":1,\"ok\":true}\n").unwrap();
            line
        });
        assert_eq!(run_on(port, Action::SaveClip, Source::Url), Ok(()));
        let request = server.join().unwrap();
        assert!(request.contains("\"do\":\"url_action\""), "{request}");
        assert!(request.contains("\"action\":\"save-clip\""), "{request}");
    }

    #[test]
    fn desktop_actions_and_macos_plist_declare_the_scheme() {
        let desktop = include_str!("../assets/io.github.nitroclip.NitroClip.desktop");
        assert!(desktop.contains("Actions=SaveClip;MarkMoment;"));
        assert!(desktop.contains("[Desktop Action SaveClip]"));
        assert!(desktop.contains("--action save-clip"));
        assert!(desktop.contains("--action mark-moment"));
        assert!(desktop.contains("x-scheme-handler/nitroclip"));
        let mac = include_str!("../../../scripts/release-mac.sh");
        assert!(mac.contains("CFBundleURLSchemes"));
        assert!(mac.contains("<string>nitroclip</string>"));
    }
}
