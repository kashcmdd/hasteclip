//! Windows: the bundled NitroWake wake-phrase tray app. The installer ships
//! `NitroWake.exe` beside NitroClip; on the first installed launch we copy it
//! to `%LOCALAPPDATA%\NitroWake\NitroWake.exe`, add the per-user Run entry and
//! start it, so “jarvis give me a blumbkin” works with no extra setup. Its
//! tray icon can still turn listening off, toggle notifications or quit.
//! Uninstalling NitroClip removes the Run entry and stops the listener.
//!
//! On other platforms this does nothing (NitroWake is a Windows SAPI app; the
//! platform status table in docs/nitro-clip.md says so).

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::Path;

    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
    use windows::core::HSTRING;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_NAME: &str = "NitroWake";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn run_key_points(path: &Path) -> bool {
        let (key, name) = (HSTRING::from(RUN_KEY), HSTRING::from(RUN_NAME));
        let wanted = format!("\"{}\"", path.display());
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
        let command = format!("\"{}\"", path.display());
        let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: NUL-terminated UTF-16 string with its byte length.
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32) };
        if r.is_ok() { Ok(()) } else { Err(format!("registering NitroWake with Windows failed ({r:?})")) }
    }

    pub fn ensure_installed() {
        let Ok(exe) = std::env::current_exe() else { return };
        let Some(dir) = exe.parent() else { return };
        let src = dir.join("NitroWake.exe");
        if !src.is_file() {
            // A development build or an older install without the bundled app.
            return;
        }
        let Some(base) = dirs::data_local_dir().map(|d| d.join("NitroWake")) else { return };
        let target = base.join("NitroWake.exe");
        let first_install = !target.is_file();
        let needs_copy = match (std::fs::metadata(&src), std::fs::metadata(&target)) {
            (Ok(a), Ok(b)) => a.len() != b.len(),
            _ => true,
        };
        if needs_copy {
            if let Err(e) = std::fs::create_dir_all(&base) {
                log::warn!("nitrowake: couldn't create {}: {e}", base.display());
                return;
            }
            match std::fs::copy(&src, &target) {
                Ok(_) => log::info!("nitrowake: installed wake phrase listener to {}", target.display()),
                Err(e) => {
                    log::warn!("nitrowake: couldn't install wake phrase listener: {e}");
                    return;
                }
            }
        }
        if !run_key_points(&target)
            && let Err(e) = set_run_key(&target)
        {
            log::warn!("nitrowake: {e}");
        }
        if first_install {
            // Start it now; later launches wait in the Run key, and the tray
            // icon owns turning it off or quitting it.
            match std::process::Command::new(&target).creation_flags(CREATE_NO_WINDOW).spawn() {
                Ok(_) => log::info!("nitrowake: started wake phrase listener"),
                Err(e) => log::warn!("nitrowake: couldn't start wake phrase listener: {e}"),
            }
        }
    }

    pub fn uninstall() {
        let (key, name) = (HSTRING::from(RUN_KEY), HSTRING::from(RUN_NAME));
        // SAFETY: plain strings; deleting a missing value is fine.
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name);
        }
        let _ = std::process::Command::new("taskkill")
            .args(["/IM", "NitroWake.exe", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn ensure_installed() {}
    pub fn uninstall() {}
}

pub use imp::{ensure_installed, uninstall};
