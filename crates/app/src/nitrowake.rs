//! Windows: the bundled NitroWake wake-phrase helper. The installer ships
//! `NitroWake.exe` beside NitroClip; on the first installed launch we copy it
//! to `%LOCALAPPDATA%\NitroWake\NitroWake.exe`, add the per-user Run entry
//! (`--no-tray`, so it runs hidden with no second tray icon) and start it, so
//! “nitro clip that”, “nitro screenshot that” and friends work with no extra setup. Its on/off switch
//! lives in NitroClip's Settings → Clipping → Voice, backed by a `disabled`
//! file that the hidden listener polls. Uninstalling NitroClip removes the Run
//! entry and stops the listener.
//!
//! On other platforms this does nothing (NitroWake is a Windows SAPI app; the
//! platform status table in docs/nitro-clip.md says so).

#[cfg(windows)]
#[allow(dead_code)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
    use windows::core::HSTRING;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_NAME: &str = "NitroWake";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn command_line(path: &Path) -> String {
        format!("\"{}\" --no-tray", path.display())
    }

    fn run_key_points(path: &Path) -> bool {
        let (key, name) = (HSTRING::from(RUN_KEY), HSTRING::from(RUN_NAME));
        let wanted = command_line(path);
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: plain UTF-16 strings and a buffer we own; RegGetValueW writes
        // the value size in bytes and does not exceed `size`.
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
        if r.is_err() {
            return false;
        }
        let len = (size as usize / 2).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        text.trim_end_matches('\0') == wanted
    }

    fn set_run_key(path: &Path) -> Result<(), String> {
        let (key, name) = (HSTRING::from(RUN_KEY), HSTRING::from(RUN_NAME));
        let command = command_line(path);
        let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: NUL-terminated UTF-16 string with its byte length.
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32) };
        if r.is_ok() { Ok(()) } else { Err(format!("registering NitroWake with Windows failed ({r:?})")) }
    }

    fn kill_running() {
        let _ = std::process::Command::new("taskkill")
            .args(["/IM", "NitroWake.exe", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }

    fn spawn_hidden(path: &Path) -> Result<(), String> {
        let mut cmd = std::process::Command::new(path);
        cmd.arg("--no-tray").creation_flags(CREATE_NO_WINDOW);
        // Never inherit NitroClip's working directory: it lives under the
        // Velopack `current` folder, and a running NitroWake holding that
        // folder open blocks the updater from swapping it on the next update.
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
            cmd.current_dir(dir);
        }
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn wake_dir() -> Option<PathBuf> {
        dirs::data_local_dir().map(|d| d.join("NitroWake"))
    }

    fn disabled_file() -> Option<PathBuf> {
        wake_dir().map(|d| d.join("disabled"))
    }

    /// Whether NitroClip's Settings has turned the wake phrase off.
    pub fn wake_disabled() -> bool {
        disabled_file().is_some_and(|p| p.exists())
    }

    /// Turn the wake phrase off (a `disabled` file the hidden listener polls)
    /// or back on (remove it).
    pub fn set_wake_disabled(disabled: bool) -> Result<(), String> {
        let Some(path) = disabled_file() else { return Err("no local app data folder".into()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        if disabled {
            std::fs::write(&path, b"disabled\n").map_err(|e| e.to_string())
        } else {
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }
    }

    /// Make sure the hidden listener is running (safe to call when it already
    /// is: the second copy exits at its single-instance mutex).
    pub fn ensure_running() {
        if let Some(dir) = wake_dir() {
            let target = dir.join("NitroWake.exe");
            if target.is_file()
                && let Err(e) = spawn_hidden(&target)
            {
                log::warn!("nitrowake: couldn't start wake phrase listener: {e}");
            }
        }
    }

    fn same_bytes(a: &Path, b: &Path) -> bool {
        use std::io::Read;
        let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
        let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
        loop {
            let (na, nb) = match (fa.read(&mut ba), fb.read(&mut bb)) { (Ok(x), Ok(y)) => (x, y), _ => return false };
            if na != nb || ba[..na] != bb[..nb] { return false; }
            if na == 0 { return true; }
        }
    }

    pub fn ensure_installed() {
        let Ok(exe) = std::env::current_exe() else { return };
        let Some(dir) = exe.parent() else { return };
        let src = dir.join("NitroWake.exe");
        if !src.is_file() {
            // A development build or an older install without the bundled app.
            return;
        }
        let Some(base) = wake_dir() else { return };
        let target = base.join("NitroWake.exe");
        let first_install = !target.is_file();
        let needs_copy = match (std::fs::metadata(&src), std::fs::metadata(&target)) {
            (Ok(a), Ok(b)) => {
                // Same byte size happens between builds too (self-contained
                // single-file output is page-padded); an updated bundled copy
                // has a newer mtime, so replace it then as well.
                if a.len() != b.len() {
                    true
                } else if match (a.modified(), b.modified()) {
                    (Ok(s), Ok(t)) => s > t + Duration::from_secs(2),
                    _ => true,
                } {
                    true
                } else {
                    // Same size and similar timestamp (zip extraction): old
                    // and new single-file builds are often page-padded to the
                    // same size, so compare bytes to be certain.
                    !same_bytes(&src, &target)
                }
            }
            _ => true,
        };
        let mut copied = false;
        if needs_copy {
            if let Err(e) = std::fs::create_dir_all(&base) {
                log::warn!("nitrowake: couldn't create {}: {e}", base.display());
                return;
            }
            // Stop an older tray-visible copy so its exe can be replaced (and
            // upgrades from the two-icon version become single-icon hidden).
            kill_running();
            let mut last_err = None;
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(150));
                match std::fs::copy(&src, &target) {
                    Ok(_) => {
                        copied = true;
                        log::info!("nitrowake: installed hidden wake phrase listener to {}", target.display());
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !copied {
                log::warn!("nitrowake: couldn't install wake phrase listener: {}", last_err.map_or_else(|| "unknown error".to_owned(), |e| e.to_string()));
                if !target.is_file() {
                    return;
                }
            }
        }
        if first_install || copied {
            kill_running();
            std::thread::sleep(Duration::from_millis(200));
            match spawn_hidden(&target) {
                Ok(()) => log::info!("nitrowake: started hidden wake phrase listener"),
                Err(e) => log::warn!("nitrowake: couldn't start wake phrase listener: {e}"),
            }
        } else {
            ensure_running();
        }
    }


    #[derive(Debug, Clone, Default)]
    pub struct WakeDiagnostics {
        pub running: bool,
        pub status: String,
        pub mic: Option<String>,
        pub last_heard: Option<String>,
        pub last_result: Option<String>,
        pub signal: Option<String>,
    }

    static DIAG_CACHE: std::sync::Mutex<Option<(std::time::Instant, WakeDiagnostics)>> = std::sync::Mutex::new(None);

    fn proc_running() -> bool {
        // Cheap check on the listener's heartbeat file (written every couple
        // of seconds); avoids spawning tasklist on the UI thread.
        let Some(dir) = wake_dir() else { return false };
        if let Ok(meta) = std::fs::metadata(dir.join("heartbeat"))
            && meta.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 12)
        {
            return true;
        }
        // Just started: log written, heartbeat not yet.
        std::fs::metadata(dir.join("wake.log")).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 3)
    }

    pub fn diagnostics() -> WakeDiagnostics {
        if let Ok(c) = DIAG_CACHE.lock()
            && let Some((at, d)) = c.as_ref()
            && at.elapsed() < Duration::from_secs(1)
        {
            return d.clone();
        }
        let mut d = WakeDiagnostics { running: proc_running(), ..Default::default() };
        if let Some(path) = wake_dir().map(|dir| dir.join("wake.log"))
            && let Ok(text) = std::fs::read_to_string(path)
        {
            for line in text.lines() {
                if let Some(i) = line.find("microphone capture: ") {
                    d.mic = Some(line[i + "microphone capture: ".len()..].trim().to_owned());
                } else if line.contains("custom microphone capture failed") {
                    d.mic = Some("Windows default input (configured mic failed)".into());
                } else if line.contains("listening with recognizer") {
                    d.status = "Listening".into();
                } else if line.contains("listening paused") {
                    d.status = "Paused (turn it on in Settings)".into();
                } else if line.contains("listening stopped") || line.contains("listening disabled") {
                    d.status = "Stopped".into();
                } else if line.contains("listening resumed") {
                    d.status = "Listening".into();
                } else if let Some(i) = line.find("listener failed to start: ") {
                    d.status = "Failed to start".into();
                    d.last_result = Some(line[i + "listener failed to start: ".len()..].trim().to_owned());
                } else if (line.contains("command heard (") || line.contains("wake phrase heard (")) && line.contains("): ") {
                    let what = line.split_once("): ").map(|(_, t)| t.trim()).unwrap_or("");
                    let meta = line.find('(').and_then(|a| line[a + 1..].find(')').map(|b| line[a + 1..a + 1 + b].trim())).unwrap_or("");
                    if !what.is_empty() {
                        d.last_heard = Some(if meta.is_empty() { format!("“{what}”") } else { format!("“{what}”  ({meta})") });
                    }
                } else {
                    let body = line.get(20..).unwrap_or(line).trim();
                    if body.ends_with(" ok") {
                        d.last_result = Some(format!("{} ✓", body.trim_end_matches(" ok")));
                    } else if body.contains(" failed: ") {
                        d.last_result = Some(body.to_owned());
                    } else if let Some(i) = body.find("microphone signal problem: ") {
                        d.signal = Some(body[i + "microphone signal problem: ".len()..].trim().to_owned());
                    }
                }
            }
        }
        if !d.running {
            d.status = "Not running".into();
        } else if d.status.is_empty() {
            d.status = "Running".into();
        }
        if let Ok(mut c) = DIAG_CACHE.lock() {
            *c = Some((std::time::Instant::now(), d.clone()));
        }
        d
    }

    pub fn restart() -> Result<(), String> {
        kill_running();
        std::thread::sleep(Duration::from_millis(250));
        let Some(dir) = wake_dir() else { return Err("no local app data folder".into()) };
        let target = dir.join("NitroWake.exe");
        if !target.is_file() {
            return Err("NitroWake isn't installed yet".into());
        }
        spawn_hidden(&target)?;
        if let Ok(mut c) = DIAG_CACHE.lock() {
            *c = None;
        }
        Ok(())
    }

    pub fn open_log_dir() {
        if let Some(dir) = wake_dir() {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::process::Command::new("explorer").arg(&dir).spawn();
        }
    }


    fn remove_run_key() {
        let (key, name) = (HSTRING::from(RUN_KEY), HSTRING::from(RUN_NAME));
        unsafe { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name); }
    }

    fn write_config(min_confidence: f64, allow_destructive: bool) -> Result<(), String> {
        let Some(dir) = wake_dir() else { return Err("no local app data folder".into()) };
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("config.json");
        let tmp = dir.join("config.json.tmp");
        let body = serde_json::json!({
            "Enabled": true,
            "Notifications": true,
            "MinConfidence": min_confidence,
            "AllowDestructive": allow_destructive
        }).to_string();
        std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn stop() { kill_running(); }

    pub fn sync(enabled: bool, min_confidence: f64, allow_destructive: bool) {
        // Never register NitroWake with Windows startup: it must only listen
        // while NitroClip is open and the user opted in.
        remove_run_key();
        if enabled {
            let _ = set_wake_disabled(false);
            let _ = write_config(min_confidence, allow_destructive);
            ensure_installed();
        } else {
            kill_running();
            let _ = set_wake_disabled(true);
        }
    }

    pub fn status_word(enabled: bool) -> &'static str {
        if !enabled { return "Off"; }
        let d = diagnostics();
        if d.running && d.status.starts_with("Listening") { "Listening" }
        else if d.running && d.status.starts_with("Failed") { "Failed" }
        else if d.running { "Starting" }
        else { "Failed" }
    }

    pub fn uninstall() {
        let (key, name) = (HSTRING::from(RUN_KEY), HSTRING::from(RUN_NAME));
        // SAFETY: plain strings; deleting a missing value is fine.
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name);
        }
        kill_running();
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
mod imp {
    #[allow(dead_code)]
    pub fn wake_disabled() -> bool {
        false
    }
    #[allow(dead_code)]
    pub fn set_wake_disabled(_disabled: bool) -> Result<(), String> {
        Ok(())
    }
    #[allow(dead_code)]
    pub fn ensure_running() {}
    pub fn ensure_installed() {}
    pub fn uninstall() {}

    #[derive(Debug, Clone, Default)]
    pub struct WakeDiagnostics {
        pub running: bool,
        pub status: String,
        pub mic: Option<String>,
        pub last_heard: Option<String>,
        pub last_result: Option<String>,
        pub signal: Option<String>,
    }
    pub fn diagnostics() -> WakeDiagnostics { WakeDiagnostics::default() }
    pub fn restart() -> Result<(), String> { Err("NitroWake is Windows only".into()) }
    pub fn open_log_dir() {}
    pub fn stop() {}
    pub fn sync(_enabled: bool, _min_confidence: f64, _allow_destructive: bool) {}
    pub fn status_word(enabled: bool) -> &'static str { if enabled { "Failed" } else { "Off" } }
}

#[allow(unused_imports)]
pub use imp::{ensure_installed, ensure_running, set_wake_disabled, uninstall, wake_disabled, diagnostics, restart, open_log_dir, sync, stop, status_word};
