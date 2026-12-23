//! Where the Chromium engine for Linux web pages stands.
//!
//! NitroClip disables Linux web pages for now, and does not fetch an engine
//! from upstream HasteClip releases. A locally installed engine folder can
//! still be found, but nothing is downloaded or checksum-trusted at runtime.

use std::path::PathBuf;
use std::sync::Mutex;

use super::web_host::ENGINE_ENV;

/// The CEF this app speaks, as its folder is named.
pub(crate) const CEF_VERSION: &str = "156.0.26";

/// Where the engine stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Engine {
    /// Not here.
    Missing,
    /// Here, in this folder.
    Ready(PathBuf),
    /// It couldn't be used: why.
    Failed(String),
}

static STATE: Mutex<Option<Engine>> = Mutex::new(None);

/// `$XDG_DATA_HOME`, or `~/.local/share`.
pub(crate) fn data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// The folder engines are unpacked in.
fn root() -> Option<PathBuf> {
    Some(data_dir()?.join("nitroclip").join("web-engine"))
}

/// The engine's folder, if it's here.
fn installed() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(ENGINE_ENV).map(PathBuf::from) {
        return dir.join("libcef.so").is_file().then_some(dir);
    }
    let dir = root()?.join(CEF_VERSION);
    dir.join("libcef.so").is_file().then_some(dir)
}

fn with_state<R>(f: impl FnOnce(&mut Engine) -> R) -> R {
    let mut s = STATE.lock().unwrap();
    f(s.get_or_insert_with(|| installed().map_or(Engine::Missing, Engine::Ready)))
}

/// Where it stands now.
pub(crate) fn status() -> Engine {
    with_state(|s| s.clone())
}

/// The engine's folder, if it's here. Never downloads one: Linux web pages
/// are disabled in NitroClip for now.
pub(crate) fn ensure() -> Option<PathBuf> {
    let dir = installed();
    with_state(|s| {
        *s = dir.clone().map_or(Engine::Missing, Engine::Ready);
    });
    dir
}

/// The engine's here but doesn't start: why.
pub(crate) fn broken(why: &str) {
    with_state(|s| *s = Engine::Failed(format!("Chromium doesn't start: {why}")));
}

/// The engine started (after a failure, perhaps): it's ready.
pub(crate) fn started() {
    with_state(|s| {
        if matches!(s, Engine::Failed(_))
            && let Some(dir) = installed()
        {
            *s = Engine::Ready(dir);
        }
    });
}
