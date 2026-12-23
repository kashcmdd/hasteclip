#![cfg_attr(not(feature = "upstream-cloud"), allow(dead_code))]
//! The OS credential store (or 0600 file fallback) for secrets: the
//! NitroClip license key and upstream account tokens.


#[cfg(any(target_os = "macos", windows))]
const SERVICE: &str = "NitroClip";

/// Development builds use the file: a new build is a new app to the
/// keychain, which would ask to let it in after every build.
#[cfg(any(target_os = "macos", windows))]
fn usable() -> bool {
    !cfg!(debug_assertions) || std::env::var_os("HASTECLIP_KEYCHAIN").is_some()
}

#[cfg(target_os = "macos")]
pub fn save(name: &str, token: &str) -> bool {
    usable() && security_framework::passwords::set_generic_password(SERVICE, name, token.as_bytes()).is_ok()
}

#[cfg(target_os = "macos")]
pub fn load(name: &str) -> Option<String> {
    if !usable() {
        return None;
    }
    let b = security_framework::passwords::get_generic_password(SERVICE, name).ok()?;
    String::from_utf8(b).ok()
}

#[cfg(target_os = "macos")]
pub fn delete(name: &str) {
    if usable() {
        let _ = security_framework::passwords::delete_generic_password(SERVICE, name);
    }
}

#[cfg(windows)]
fn target(name: &str) -> Vec<u16> {
    format!("{SERVICE}/{name}").encode_utf16().chain(Some(0)).collect()
}

#[cfg(windows)]
pub fn save(name: &str, token: &str) -> bool {
    use windows::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW};
    if !usable() {
        return false;
    }
    let mut target = target(name);
    let mut user: Vec<u16> = "NitroClip".encode_utf16().chain(Some(0)).collect();
    let mut blob = token.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: windows::core::PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: windows::core::PWSTR(user.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: every pointer in `cred` points into a buffer that lives
    // past the call.
    unsafe { CredWriteW(&cred, 0).is_ok() }
}

#[cfg(windows)]
pub fn load(name: &str) -> Option<String> {
    use windows::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW};
    if !usable() {
        return None;
    }
    let target = target(name);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `target` is NUL-terminated; what CredReadW hands back is
    // read, then freed with CredFree.
    unsafe {
        CredReadW(windows::core::PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let c = &*found;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
        CredFree(found as *const std::ffi::c_void);
        String::from_utf8(bytes).ok()
    }
}

#[cfg(windows)]
pub fn delete(name: &str) {
    use windows::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
    if usable() {
        let target = target(name);
        // SAFETY: `target` is NUL-terminated.
        unsafe {
            let _ = CredDeleteW(windows::core::PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None);
        }
    }
}

/// Linux: no keychain every desktop has, so the file (as the share
/// links' token is).
#[cfg(target_os = "linux")]
pub fn save(_name: &str, _token: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn load(_name: &str) -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
pub fn delete(_name: &str) {}

/// Whether `save`/`load` talk to an OS credential store on this build (Linux
/// has none here; debug Windows/macOS builds fall back to files).
pub fn available() -> bool {
    #[cfg(target_os = "linux")]
    {
        false
    }
    #[cfg(any(target_os = "macos", windows))]
    {
        usable()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}
