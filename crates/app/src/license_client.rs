//! OpelaAuth ONP client for NitroClip licensing (no UI dependencies).
//!
//! Implements the gateway protocol from `opela-auth-oss/cloudflare/src/onp.ts`:
//! X25519 + Ed25519 host pin, HKDF-SHA256 session keys, dynamic opcode
//! translation, ChaCha20-Poly1305 envelopes over WSS, then `Init`,
//! `AuthenticateKey` and `Heartbeat`.

use std::net::ToSocketAddrs as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ring::rand::SecureRandom as _;

const HOST: &str = "opela.nitrocmd.app";
const WS_URL: &str = "wss://opela.nitrocmd.app/ws";
const OWNER_ID: &str = "62bf2925cbc9b255";
const APP_ID: &str = "nitroclip";
const CLIENT_VERSION: &str = "1.0.0";
/// Pinned Ed25519 public key for the `nitro` OpelaAuth deployment.
const HOST_PUBLIC_KEY_HEX: &str = "331e02bf2de995ae46b5b847511cf5a27d3547cb2595754241f32209c4ff9d70";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const IO_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a key that has authenticated once may run without reaching the
/// license server again. After this, a connection is required at launch.
pub(crate) const OFFLINE_GRACE: Duration = Duration::from_secs(7 * 24 * 3600);

const OP_SYS_PING: u16 = 0x0001;
const OP_SYS_PONG: u16 = 0x0002;
const OP_SYS_DISCONNECT: u16 = 0x0003;
const OP_AUTH_TOKEN: u16 = 0x0010;
const OP_AUTH_RESULT: u16 = 0x0011;
const OP_LOBBY_JOIN: u16 = 0x0020;
const OP_LOBBY_STATE: u16 = 0x0021;
const OP_CLOUD_SAVE_PUT: u16 = 0x0030;
const OP_CLOUD_SAVE_GET: u16 = 0x0031;
const OP_RPC_CALL: u16 = 0x0050;
const OP_RPC_REPLY: u16 = 0x0051;
const OP_GET_PRODUCTS: u16 = 0x0070;
const OP_GET_MANIFEST: u16 = 0x0072;
const OP_TUNNEL: u16 = 0x0080;
const OP_GENERIC_JSON: u16 = 0x00ff;

const FLAG_SYN: u8 = 0x01;
const FLAG_ACK: u8 = 0x02;
const FLAG_ENCRYPTED: u8 = 0x08;
const MAGIC: [u8; 2] = [0x4f, 0x4e];
const VERSION: u8 = 1;

pub(crate) struct AuthInfo {
    pub(crate) expires_at: String,
}

#[derive(Debug)]
pub(crate) enum Failure {
    Transport(String),
    Remote(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Transport(m) | Failure::Remote(m) => f.write_str(m),
        }
    }
}

pub(crate) fn connect_and_auth(key: &str) -> Result<(OnpClient, AuthInfo), Failure> {
    let client = OnpClient::connect().map_err(Failure::Transport)?;
    authenticate(client, key)
}

fn authenticate(mut client: OnpClient, key: &str) -> Result<(OnpClient, AuthInfo), Failure> {
    let device_id = device_id();
    let hwid = hwid(&device_id);
    client.hwid = hwid.clone();
    client.device_id = device_id.clone();
    let init = client.rpc("Init", serde_json::json!({ "version": CLIENT_VERSION }))?;
    match init.get("success").and_then(serde_json::Value::as_bool) {
        Some(true) => {}
        Some(false) => {
            let msg = reply_error_message(&init);
            return Err(classify_remote(&msg, value_code(&init).as_deref()));
        }
        None => return Err(Failure::Transport("The license server sent an incomplete initialization reply.".into())),
    }
    let auth = client.rpc(
        "AuthenticateKey",
        serde_json::json!({
            "key": key.trim(),
            "ownerId": OWNER_ID,
            "appId": APP_ID,
            "hwid": hwid,
            "deviceId": device_id,
            "isClean": true,
            "flags": 0,
            "checksum": "",
            "checksumHex": "",
        }),
    )?;
    match auth.get("success").and_then(serde_json::Value::as_bool) {
        Some(true) => {}
        Some(false) => {
            let msg = reply_error_message(&auth);
            return Err(classify_remote(&msg, value_code(&auth).as_deref()));
        }
        None => return Err(Failure::Transport("The license server sent an incomplete authentication reply.".into())),
    }
    let session_token = auth
        .get("sessionToken")
        .or_else(|| auth.get("token"))
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Failure::Transport("License server did not return a session.".into()))?
        .to_owned();
    let expires_at = match auth.get("expiresAt") {
        Some(serde_json::Value::String(s)) if !s.is_empty() => s.clone(),
        _ => "Lifetime".into(),
    };
    client.session_token = session_token;
    client.active_key = key.trim().to_owned();
    Ok((client, AuthInfo { expires_at }))
}

// ---------------------------------------------------------------------------
// Key persistence
// ---------------------------------------------------------------------------

const KEYCHAIN_NAME: &str = "license-key";

fn key_path() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|d| d.join("nitroclip").join("license.json"))
}

pub(crate) fn load_key() -> Option<String> {
    if let Some(key) = crate::secret::load(KEYCHAIN_NAME).filter(|k| !k.trim().is_empty()) {
        return Some(key);
    }
    // Older versions kept it in a 0600 file; read it once so it can migrate
    // to the OS credential store on the next successful authentication.
    let path = key_path()?;
    let bytes = std::fs::read(path).ok()?;
    #[derive(serde::Deserialize)]
    struct Saved {
        key: String,
    }
    serde_json::from_slice::<Saved>(&bytes).ok().map(|s| s.key).filter(|k| !k.trim().is_empty())
}

pub(crate) fn store_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if crate::secret::save(KEYCHAIN_NAME, key) {
        // Don't leave the old plaintext copy behind once it's in the keychain.
        if let Some(path) = key_path() {
            let _ = std::fs::remove_file(path);
        }
        return Ok(());
    }
    let path = key_path().ok_or_else(|| "no config directory".to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let body = serde_json::json!({ "key": key }).to_string();
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| e.to_string())?;
        f.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Move an older plaintext `hasteclip/license.json` key into NitroClip's
/// keychain/file, and remove the legacy file. Does nothing when it's absent.
pub(crate) fn migrate_legacy_key(old_path: &Path) {
    if !old_path.is_file() {
        return;
    }
    // If the key is already in the credential store, only remove the old file.
    if crate::secret::load(KEYCHAIN_NAME).is_some_and(|k| !k.trim().is_empty()) {
        let _ = std::fs::remove_file(old_path);
        return;
    }
    #[derive(serde::Deserialize)]
    struct Saved {
        key: String,
    }
    let Ok(bytes) = std::fs::read(old_path) else { return };
    let Ok(saved) = serde_json::from_slice::<Saved>(&bytes) else { return };
    let key = saved.key.trim();
    if key.is_empty() {
        let _ = std::fs::remove_file(old_path);
        return;
    }
    if store_key(key).is_ok() {
        let _ = std::fs::remove_file(old_path);
    }
}

// ---------------------------------------------------------------------------
// Offline grace stamp
// ---------------------------------------------------------------------------
//
// After a successful authentication, keep a small stamp tied to the key's
// hash (never the key itself). If the network is down at launch, a key with
// a stamp younger than OFFLINE_GRACE can still start the app while the
// worker keeps retrying. Terminal server refusals delete the stamp.

#[derive(serde::Serialize, serde::Deserialize)]
struct VerificationStamp {
    key_hash: String,
    verified_at: u64,
    #[serde(default)]
    expires_at: Option<String>,
}

/// What the local verification stamp says about a saved key (for Settings).
#[derive(Debug, Clone)]
pub(crate) struct VerificationInfo {
    pub verified_at: u64,
    pub expires_at: Option<String>,
    pub grace_remaining: Option<Duration>,
}

fn grace_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("nitroclip").join("license-verified.json"))
}

fn key_hash(key: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let mut h = Sha256::new();
    h.update(key.trim().to_ascii_uppercase().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn read_stamp(path: &Path) -> Option<VerificationStamp> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(body)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&tmp, body)?;
    }
    if std::fs::rename(&tmp, path).is_err() {
        // Windows won't rename over an existing file.
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path)?;
    }
    Ok(())
}

pub(crate) fn record_verified(key: &str, expires_at: &str) -> Result<(), String> {
    let path = grace_path().ok_or_else(|| "no config directory".to_string())?;
    let expires_at = (!expires_at.trim().is_empty()).then(|| expires_at.trim().to_owned());
    let bytes = serde_json::to_vec(&VerificationStamp { key_hash: key_hash(key), verified_at: unix_now(), expires_at }).map_err(|e| e.to_string())?;
    write_private(&path, &bytes).map_err(|e| e.to_string())
}

pub(crate) fn clear_verified() {
    if let Some(path) = grace_path() {
        let _ = std::fs::remove_file(path);
    }
}

fn has_stamp_for(key: &str) -> bool {
    grace_path().and_then(|p| read_stamp(&p)).is_some_and(|s| s.key_hash == key_hash(key))
}

fn grace_remaining_at(path: &Path, key: &str, now: u64) -> Option<Duration> {
    let stamp = read_stamp(path)?;
    if stamp.key_hash != key_hash(key) {
        return None;
    }
    // A clock rolled back well before the last check doesn't get extra time.
    if now.saturating_add(300) < stamp.verified_at {
        return None;
    }
    let elapsed = now.saturating_sub(stamp.verified_at);
    let grace = OFFLINE_GRACE.as_secs();
    (elapsed < grace).then(|| Duration::from_secs(grace - elapsed))
}

/// How much offline grace this key still has, if any.
pub(crate) fn offline_grace_remaining(key: &str) -> Option<Duration> {
    grace_path().and_then(|p| grace_remaining_at(&p, key, unix_now()))
}

/// Whether a stamp for this key exists (even if expired).
pub(crate) fn has_verification_stamp(key: &str) -> bool {
    has_stamp_for(key)
}

/// Read the local verification stamp for `key`: when it was last verified,
/// what the server said about expiry, and how much offline grace is left.
pub(crate) fn verification_info(key: &str) -> Option<VerificationInfo> {
    let path = grace_path()?;
    let stamp = read_stamp(&path)?;
    if stamp.key_hash != key_hash(key) {
        return None;
    }
    let remaining = grace_remaining_at(&path, key, unix_now());
    Some(VerificationInfo { verified_at: stamp.verified_at, expires_at: stamp.expires_at, grace_remaining: remaining })
}

// ---------------------------------------------------------------------------
// Terminal vs transient server failures
// ---------------------------------------------------------------------------

fn value_code(value: &serde_json::Value) -> Option<String> {
    value
        .pointer("/error/code")
        .or_else(|| value.get("code"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn reply_error_message(value: &serde_json::Value) -> String {
    value
        .pointer("/error/message")
        .or_else(|| value.pointer("/error"))
        .or_else(|| value.get("message"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("License server error")
        .to_owned()
}

fn terminal_code(code: &str) -> bool {
    let c = code.trim().to_ascii_lowercase();
    matches!(
        c.as_str(),
        "invalid_license"
            | "invalid_license_key"
            | "invalid_key"
            | "license_not_found"
            | "revoked"
            | "session_revoked"
            | "suspended"
            | "expired"
            | "device_limit_reached"
            | "device_limit"
            | "device_mismatch"
            | "device_blacklisted"
            | "blacklisted"
            | "security_breach"
            | "update_required"
    ) || c.contains("revoked")
        || c.contains("suspended")
        || c.contains("expired")
        || c.contains("device_limit")
        || c.contains("device_mismatch")
        || c.contains("blacklist")
}

/// A server error message/code is terminal when retrying will not change the
/// answer (bad/revoked/expired key, device binding, ban). Rate limits,
/// gateway errors, missing fields and unknown server errors are transient.
fn terminal_message(message: &str) -> bool {
    let m = message.trim().to_ascii_lowercase();
    if m.contains("rate_limit")
        || m.contains("too many")
        || m.contains("slow down")
        || m.contains("temporarily unavailable")
        || m.contains("try again")
        || m.contains("internal server")
        || m.contains("timeout")
        || m.contains("timed out")
        || m.contains("cloudflare")
    {
        return false;
    }
    m.contains("invalid license key")
        || m.contains("license key is required")
        || m.contains("license key contains invalid")
        || m.contains("revoked")
        || m.contains("suspended")
        || m.contains("expired")
        || m.contains("device_limit")
        || m.contains("device_mismatch")
        || m.contains("hwid does not match")
        || m.contains("does not match key binding")
        || m.contains("blacklisted")
        || m.contains("security_breach")
        || m.contains("update_required")
        || m.contains("license key does not belong")
        || m.contains("product associated with this key was not found")
        || m.contains("ownerid does not match")
        || m.contains("unknown application")
}

fn classify_remote(message: &str, code: Option<&str>) -> Failure {
    let terminal = code.is_some_and(terminal_code) || terminal_message(message);
    if terminal {
        Failure::Remote(message.to_owned())
    } else {
        Failure::Transport(format!("license server answered: {message}"))
    }
}

/// Parse one RPC reply payload. `Ok(None)` means it was for another request.
fn parse_rpc_reply(expected_id: &str, payload: &[u8]) -> Result<Option<serde_json::Value>, Failure> {
    let reply: serde_json::Value =
        serde_json::from_slice(payload).map_err(|e| Failure::Transport(format!("bad license reply: {e}")))?;
    if reply.get("id").and_then(serde_json::Value::as_str) != Some(expected_id) {
        return Ok(None);
    }
    match reply.get("ok").and_then(serde_json::Value::as_bool) {
        Some(true) => Ok(Some(reply.get("data").cloned().unwrap_or(serde_json::Value::Null))),
        Some(false) => {
            let msg = reply_error_message(&reply);
            let code = value_code(&reply);
            Err(classify_remote(&msg, code.as_deref()))
        }
        None => Err(Failure::Transport("license reply didn't say ok".into())),
    }
}

// ---------------------------------------------------------------------------
// Device identity (stable per install; mirrors the SDK's MachineGuid idea)
// ---------------------------------------------------------------------------

fn machine_guid() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let reg = std::env::var_os("SystemRoot")
            .map(|r| std::path::PathBuf::from(r).join("System32").join("reg.exe"))
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\System32\reg.exe"));
        if let Ok(out) = std::process::Command::new(reg)
            .args(["query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(rest) = line.split("MachineGuid").nth(1) {
                    let value = rest.split_whitespace().last().unwrap_or("").trim();
                    if !value.is_empty() {
                        return value.to_owned();
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    if let Ok(id) = std::fs::read_to_string("/etc/machine-id") {
        let id = id.trim();
        if !id.is_empty() {
            return id.to_owned();
        }
    }
    format!("{}-{}", std::env::var("COMPUTERNAME").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_else(|_| std::env::var("USER").unwrap_or_default()))
}

fn device_id() -> String {
    static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            // Don't send the raw MachineGuid: send a salted, app-specific hash.
            use sha2::{Digest as _, Sha256};
            let raw = format!("nitroclip-device|{}", machine_guid());
            let digest = Sha256::digest(raw.as_bytes());
            let mut out = String::with_capacity(32);
            for b in &digest[..16] {
                use std::fmt::Write as _;
                let _ = write!(out, "{b:02x}");
            }
            out
        })
        .clone()
}

fn hwid(device_id: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let computer = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let raw = format!("{device_id}|{computer}|{user}|{}|{}", std::env::consts::OS, std::env::consts::ARCH);
    let digest = Sha256::digest(raw.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

// ---------------------------------------------------------------------------
// ONP client (WSS + handshake + envelopes + JSON-RPC)
// ---------------------------------------------------------------------------

type Ws = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

pub(crate) struct OnpClient {
    ws: Ws,
    client_write_key: [u8; 32],
    server_write_key: [u8; 32],
    epoch: u32,
    send_seq: u64,
    replay: Replay,
    opcodes: Opcodes,
    session_token: String,
    active_key: String,
    hwid: String,
    device_id: String,
}

#[derive(Default)]
struct Replay {
    max_seq: u64,
    bitmap: u64,
}

impl Replay {
    fn check(&self, seq: u64) -> bool {
        if seq == 0 {
            return false;
        }
        if seq > self.max_seq {
            return true;
        }
        let diff = self.max_seq - seq;
        diff < 64 && (self.bitmap & (1u64 << diff)) == 0
    }

    fn commit(&mut self, seq: u64) {
        if seq == 0 {
            return;
        }
        if seq > self.max_seq {
            let diff = seq - self.max_seq;
            self.bitmap = if diff < 64 { (self.bitmap << diff) | 1 } else { 1 };
            self.max_seq = seq;
        } else {
            let diff = self.max_seq - seq;
            if diff < 64 {
                self.bitmap |= 1u64 << diff;
            }
        }
    }
}

struct Opcodes {
    seed: [u8; 32],
    forward: std::collections::HashMap<u16, u16>,
    reverse: std::collections::HashMap<u16, u16>,
}

impl Opcodes {
    fn new(seed: [u8; 32]) -> Self {
        let mut s = Self { seed, forward: Default::default(), reverse: Default::default() };
        for op in [
            OP_SYS_PING,
            OP_SYS_PONG,
            OP_SYS_DISCONNECT,
            OP_AUTH_TOKEN,
            OP_AUTH_RESULT,
            OP_LOBBY_JOIN,
            OP_LOBBY_STATE,
            OP_CLOUD_SAVE_PUT,
            OP_CLOUD_SAVE_GET,
            OP_RPC_CALL,
            OP_RPC_REPLY,
            OP_GET_PRODUCTS,
            OP_GET_MANIFEST,
            OP_TUNNEL,
            OP_GENERIC_JSON,
        ] {
            s.register(op);
        }
        s
    }

    fn derive(&self, logical: u16) -> u16 {
        let mut msg = Vec::with_capacity(2 + 21);
        msg.extend_from_slice(&logical.to_le_bytes());
        msg.extend_from_slice(b"ONP-OPCODE-DERIVATION");
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &self.seed);
        let tag = ring::hmac::sign(&key, &msg);
        let h = tag.as_ref();
        let raw = u16::from_le_bytes([h[0], h[1]]);
        if raw == 0 { 1 } else { raw }
    }

    fn register(&mut self, logical: u16) -> u16 {
        if let Some(p) = self.forward.get(&logical) {
            return *p;
        }
        let mut cand = self.derive(logical);
        while self.reverse.contains_key(&cand) {
            cand = cand.wrapping_add(1);
            if cand == 0 {
                cand = 1;
            }
        }
        self.forward.insert(logical, cand);
        self.reverse.insert(cand, logical);
        cand
    }

    fn physical(&mut self, logical: u16) -> u16 {
        if let Some(p) = self.forward.get(&logical) {
            return *p;
        }
        self.register(logical)
    }

    fn to_logical(&self, physical: u16) -> u16 {
        self.reverse.get(&physical).copied().unwrap_or(OP_GENERIC_JSON)
    }
}

fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) {
        return Err("bad hex length".into());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let s = std::str::from_utf8(&bytes[i..i + 2]).map_err(|e| e.to_string())?;
        out.push(u8::from_str_radix(s, 16).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let tag = ring::hmac::sign(&k, data);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let prk = hmac_sha256(salt, ikm);
    let mut okm = Vec::with_capacity(len);
    let mut t: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while okm.len() < len {
        let mut msg = Vec::with_capacity(t.len() + info.len() + 1);
        msg.extend_from_slice(&t);
        msg.extend_from_slice(info);
        msg.push(counter);
        t = hmac_sha256(&prk, &msg).to_vec();
        okm.extend_from_slice(&t);
        counter = counter.wrapping_add(1);
    }
    okm.truncate(len);
    okm
}

fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    let unbound = ring::aead::UnboundKey::new(&ring::aead::CHACHA20_POLY1305, key).map_err(|_| "bad encryption key".to_string())?;
    let k = ring::aead::LessSafeKey::new(unbound);
    let mut out = plain.to_vec();
    k.seal_in_place_append_tag(ring::aead::Nonce::assume_unique_for_key(*nonce), ring::aead::Aad::from(aad), &mut out)
        .map_err(|_| "couldn't encrypt".to_string())?;
    Ok(out)
}

fn open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], cipher: &[u8]) -> Result<Vec<u8>, String> {
    let unbound = ring::aead::UnboundKey::new(&ring::aead::CHACHA20_POLY1305, key).map_err(|_| "bad encryption key".to_string())?;
    let k = ring::aead::LessSafeKey::new(unbound);
    let mut buf = cipher.to_vec();
    let plain = k
        .open_in_place(ring::aead::Nonce::assume_unique_for_key(*nonce), ring::aead::Aad::from(aad), &mut buf)
        .map_err(|_| "couldn't decrypt".to_string())?;
    Ok(plain.to_vec())
}

impl OnpClient {
    fn connect() -> Result<Self, String> {
        Self::connect_to(HOST, 443, WS_URL, HOST_PUBLIC_KEY_HEX)
    }

    fn connect_to(host: &str, port: u16, ws_url: &str, host_public_key_hex: &str) -> Result<Self, String> {
        let use_tls = ws_url.starts_with("wss://");
        if use_tls {
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
        let rng = ring::rand::SystemRandom::new();
        let private = ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::X25519, &rng).map_err(|_| "random setup failed".to_string())?;
        let client_pub = private.compute_public_key().map_err(|_| "key setup failed".to_string())?.as_ref().to_vec();
        let mut client_nonce = [0u8; 16];
        rng.fill(&mut client_nonce).map_err(|_| "random setup failed".to_string())?;

        let addrs = format!("{host}:{port}")
            .to_socket_addrs()
            .map_err(|e| format!("failed to connect: {e}"))?
            .collect::<Vec<_>>();
        let mut stream = None;
        let mut last_err = String::new();
        for addr in addrs {
            match std::net::TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        let stream = stream.ok_or_else(|| format!("failed to connect: {last_err}"))?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(IO_TIMEOUT)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(IO_TIMEOUT)).map_err(|e| e.to_string())?;

        let mut request = tungstenite::client::IntoClientRequest::into_client_request(ws_url).map_err(|e| format!("websocket: {e}"))?;
        request.headers_mut().insert("X-Opela-Client", tungstenite::http::HeaderValue::from_static("opela-sdk"));
        let (mut ws, _) = if use_tls {
            tungstenite::client_tls_with_config(request, stream, None, None)
        } else {
            tungstenite::client::client_with_config(request, tungstenite::stream::MaybeTlsStream::Plain(stream), None)
        }
        .map_err(|e| format!("websocket: {e}"))?;

        let mut syn = Vec::with_capacity(56);
        syn.extend_from_slice(&MAGIC);
        syn.push(VERSION);
        syn.push(FLAG_SYN);
        syn.extend_from_slice(&48u32.to_le_bytes());
        syn.extend_from_slice(&client_pub);
        syn.extend_from_slice(&client_nonce);
        ws.send(tungstenite::Message::Binary(syn.into())).map_err(|e| format!("failed to connect: {e}"))?;

        let ack = loop {
            match ws.read().map_err(|e| format!("failed to connect: {e}"))? {
                tungstenite::Message::Binary(b) => break b.to_vec(),
                tungstenite::Message::Ping(p) => {
                    let _ = ws.send(tungstenite::Message::Pong(p));
                }
                tungstenite::Message::Pong(_) => {}
                tungstenite::Message::Close(_) => return Err("failed to connect: gateway closed the connection".into()),
                _ => {}
            }
        };
        if ack.len() < 120 || ack[0] != MAGIC[0] || ack[1] != MAGIC[1] || (ack[3] & FLAG_ACK) == 0 {
            return Err("gateway handshake was malformed".into());
        }
        let host_pub = &ack[8..40];
        let host_nonce = &ack[40..56];
        let signature = &ack[56..120];
        let mut transcript = Vec::with_capacity(96);
        transcript.extend_from_slice(&client_pub);
        transcript.extend_from_slice(&client_nonce);
        transcript.extend_from_slice(host_pub);
        transcript.extend_from_slice(host_nonce);
        let host_key = hex_to_bytes(host_public_key_hex)?;
        let verifier = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &host_key);
        verifier.verify(&transcript, signature).map_err(|_| "license server verification failed".to_string())?;

        let shared = ring::agreement::agree_ephemeral(private, &ring::agreement::UnparsedPublicKey::new(&ring::agreement::X25519, host_pub), |secret| secret.to_vec())
            .map_err(|_| "key agreement failed".to_string())?;
        let mut salt = [0u8; 32];
        salt[..16].copy_from_slice(&client_nonce);
        salt[16..].copy_from_slice(host_nonce);
        let okm = hkdf_sha256(&shared, &salt, b"ONP-v1-SESSION-KEYS", 96);
        let mut client_write_key = [0u8; 32];
        let mut server_write_key = [0u8; 32];
        let mut seed = [0u8; 32];
        client_write_key.copy_from_slice(&okm[..32]);
        server_write_key.copy_from_slice(&okm[32..64]);
        seed.copy_from_slice(&okm[64..96]);
        let epoch = u32::from_le_bytes([host_nonce[0], host_nonce[1], host_nonce[2], host_nonce[3]]);
        Ok(Self {
            ws,
            client_write_key,
            server_write_key,
            epoch,
            send_seq: 0,
            replay: Replay::default(),
            opcodes: Opcodes::new(seed),
            session_token: String::new(),
            active_key: String::new(),
            hwid: String::new(),
            device_id: String::new(),
        })
    }

    fn encrypt_frame(&mut self, logical_opcode: u16, payload: &[u8]) -> Result<Vec<u8>, String> {
        let physical = self.opcodes.physical(logical_opcode);
        let mut plain = Vec::with_capacity(2 + payload.len());
        plain.extend_from_slice(&physical.to_le_bytes());
        plain.extend_from_slice(payload);
        self.send_seq = self.send_seq.wrapping_add(1);
        let mut nonce = [0u8; 12];
        nonce[..4].copy_from_slice(&self.epoch.to_le_bytes());
        nonce[4..].copy_from_slice(&self.send_seq.to_le_bytes());
        let mut header = [0u8; 8];
        header[..2].copy_from_slice(&MAGIC);
        header[2] = VERSION;
        header[3] = FLAG_ENCRYPTED;
        let enc_len = (12 + plain.len() + 16) as u32;
        header[4..].copy_from_slice(&enc_len.to_le_bytes());
        let cipher = seal(&self.client_write_key, &nonce, &header, &plain)?;
        let mut frame = Vec::with_capacity(8 + 12 + cipher.len());
        frame.extend_from_slice(&header);
        frame.extend_from_slice(&nonce);
        frame.extend_from_slice(&cipher);
        Ok(frame)
    }

    fn decrypt_frame(&mut self, frame: &[u8]) -> Result<(u16, Vec<u8>), String> {
        if frame.len() < 8 + 12 + 16 + 2 || frame[0] != MAGIC[0] || frame[1] != MAGIC[1] || frame[2] != VERSION {
            return Err("malformed encrypted frame".into());
        }
        if (frame[3] & FLAG_ENCRYPTED) == 0 {
            return Err("unexpected unencrypted frame".into());
        }
        let payload_len = u32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]) as usize;
        if frame.len() != 8 + payload_len || payload_len > 16 * 1024 * 1024 {
            return Err("malformed encrypted frame".into());
        }
        let nonce_bytes = &frame[8..20];
        let seq = u64::from_le_bytes(nonce_bytes[4..12].try_into().unwrap_or([0; 8]));
        if !self.replay.check(seq) {
            return Err("replayed license frame".into());
        }
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(nonce_bytes);
        let plain = open(&self.server_write_key, &nonce, &frame[..8], &frame[20..])?;
        if plain.len() < 2 {
            return Err("malformed license message".into());
        }
        self.replay.commit(seq);
        let physical = u16::from_le_bytes([plain[0], plain[1]]);
        let logical = self.opcodes.to_logical(physical);
        Ok((logical, plain[2..].to_vec()))
    }

    fn read_encrypted(&mut self) -> Result<(u16, Vec<u8>), String> {
        loop {
            let msg = self.ws.read().map_err(|e| format!("connection lost: {e}"))?;
            match msg {
                tungstenite::Message::Binary(data) => {
                    if let Ok(out) = self.decrypt_frame(&data) {
                        return Ok(out);
                    }
                }
                tungstenite::Message::Ping(p) => {
                    let _ = self.ws.send(tungstenite::Message::Pong(p));
                }
                tungstenite::Message::Close(_) => return Err("connection closed by server".into()),
                _ => {}
            }
        }
    }

    fn rpc(&mut self, method: &str, mut args: serde_json::Value) -> Result<serde_json::Value, Failure> {
        let id = uuid::Uuid::new_v4().to_string();
        if !self.session_token.is_empty() && args.get("sessionToken").is_none() {
            args["sessionToken"] = serde_json::Value::String(self.session_token.clone());
        }
        if !self.active_key.is_empty() && args.get("key").is_none() && args.get("licenseKey").is_none() {
            args["key"] = serde_json::Value::String(self.active_key.clone());
        }
        if !self.hwid.is_empty() && args.get("hwid").is_none() {
            args["hwid"] = serde_json::Value::String(self.hwid.clone());
        }
        if !self.device_id.is_empty() && args.get("deviceId").is_none() {
            args["deviceId"] = serde_json::Value::String(self.device_id.clone());
        }
        if args.get("ownerId").is_none() {
            args["ownerId"] = serde_json::Value::String(OWNER_ID.into());
        }
        if args.get("appId").is_none() && args.get("productId").is_none() {
            args["appId"] = serde_json::Value::String(APP_ID.into());
        }
        let msg = serde_json::json!({ "id": id, "method": method, "args": args });
        let bytes = serde_json::to_vec(&msg).map_err(|e| Failure::Transport(e.to_string()))?;
        let frame = self.encrypt_frame(OP_RPC_CALL, &bytes).map_err(Failure::Transport)?;
        self.ws.send(tungstenite::Message::Binary(frame.into())).map_err(|e| Failure::Transport(format!("connection lost: {e}")))?;

        loop {
            let (opcode, payload) = match self.read_encrypted() {
                Ok(v) => v,
                Err(e) => return Err(Failure::Transport(e)),
            };
            match opcode {
                OP_RPC_REPLY => match parse_rpc_reply(&id, &payload)? {
                    Some(data) => return Ok(data),
                    None => continue,
                },
                OP_SYS_PONG | OP_SYS_PING => continue,
                OP_SYS_DISCONNECT => return Err(Failure::Transport("connection closed by server".into())),
                _ => continue,
            }
        }
    }

    pub(crate) fn heartbeat(&mut self) -> Result<(), Failure> {
        let _ = self.rpc(
            "Heartbeat",
            serde_json::json!({
                "isClean": true,
                "flags": 0,
                "debugger": false,
                "checksum": "",
                "checksumHex": "",
            }),
        )?;
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_messages_become_remote_and_transient_become_transport() {
        for (message, code) in [
            ("Invalid license key.", None),
            ("Invalid license key format.", None),
            ("License key contains invalid characters.", None),
            ("This license key has been revoked.", None),
            ("This license key is temporarily suspended.", None),
            ("This license key has expired.", None),
            ("DEVICE_LIMIT_REACHED: Key is already bound to maximum allowed devices (1).", None),
            ("DEVICE_MISMATCH: HWID does not match key binding.", None),
            ("DEVICE_BLACKLISTED: Access denied.", None),
            ("License key does not belong to this application.", None),
            ("Any server wording", Some("revoked")),
            ("Any server wording", Some("device_limit_reached")),
        ] {
            assert!(matches!(classify_remote(message, code), Failure::Remote(_)), "{message} / {code:?}");
        }
        for (message, code) in [
            ("RATE_LIMIT_EXCEEDED: RPC request threshold exceeded (30 req/min).", Some("rate_limit_exceeded")),
            ("Too many requests. Slow down.", None),
            ("Internal Server Error", None),
            ("Application is temporarily unavailable, try again", None),
            ("Cloudflare 520 error", None),
            ("Something unexpected happened", None),
            ("Application is paused.", None),
        ] {
            assert!(matches!(classify_remote(message, code), Failure::Transport(_)), "{message} / {code:?}");
        }
    }

    #[test]
    fn rpc_reply_parsing_handles_ok_errors_and_garbage() {
        assert!(matches!(parse_rpc_reply("id1", b"not json"), Err(Failure::Transport(_))));
        assert!(parse_rpc_reply("id2", br#"{"id":"id1","ok":true,"data":{}}"#).unwrap().is_none());
        assert_eq!(parse_rpc_reply("id3", br#"{"id":"id3","ok":true,"data":{"success":true}}"#).unwrap().unwrap()["success"], true);
        assert!(matches!(
            parse_rpc_reply("id4", br#"{"id":"id4","ok":false,"error":{"message":"This license key has been revoked."}}"#),
            Err(Failure::Remote(_))
        ));
        assert!(matches!(
            parse_rpc_reply("id5", br#"{"id":"id5","ok":false,"error":{"message":"RATE_LIMIT_EXCEEDED: slow down"}}"#),
            Err(Failure::Transport(_))
        ));
        assert!(matches!(
            parse_rpc_reply("id6", br#"{"id":"id6","ok":false,"error":{"message":"License key has expired."}}"#),
            Err(Failure::Remote(_))
        ));
        assert!(matches!(parse_rpc_reply("id7", br#"{"id":"id7"}"#), Err(Failure::Transport(_))));
        assert!(matches!(
            parse_rpc_reply("id8", br#"{"id":"id8","ok":false,"error":{"code":"device_limit","message":"limit"}}"#),
            Err(Failure::Remote(_))
        ));
    }

    #[test]
    fn offline_grace_stamp_is_tied_to_key_and_expires() {
        let dir = std::env::temp_dir().join(format!("nitroclip-license-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("license-verified.json");
        let now = 1_800_000_000u64;
        let stamp = VerificationStamp { key_hash: key_hash("abcd-efgh"), verified_at: now, expires_at: Some("Lifetime".into()) };
        write_private(&path, &serde_json::to_vec(&stamp).unwrap()).unwrap();
        assert_eq!(grace_remaining_at(&path, "abcd-efgh", now + 10), Some(OFFLINE_GRACE - Duration::from_secs(10)));
        assert_eq!(grace_remaining_at(&path, "ABCD-EFGH", now + 10), Some(OFFLINE_GRACE - Duration::from_secs(10)));
        assert!(grace_remaining_at(&path, "other-key", now + 10).is_none());
        assert!(grace_remaining_at(&path, "abcd-efgh", now + OFFLINE_GRACE.as_secs()).is_none());
        assert!(grace_remaining_at(&path, "abcd-efgh", now + OFFLINE_GRACE.as_secs() + 1).is_none());
        assert!(grace_remaining_at(&path, "abcd-efgh", now.saturating_sub(301)).is_none());
        // Clock moved back a little is tolerated.
        assert!(grace_remaining_at(&path, "abcd-efgh", now.saturating_sub(60)).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrated_legacy_key_file_is_removed_after_store_attempt() {
        let dir = std::env::temp_dir().join(format!("nitroclip-license-migrate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("license.json");
        std::fs::write(&old, br#"{"key":"AAAA-BBBB-CCCC-DDDD"}"#).unwrap();
        // This only exercises the absent-key path safely; a valid key would
        // touch the real config/keychain, so check the empty-key cleanup.
        std::fs::write(&old, br#"{"key":"   "}"#).unwrap();
        migrate_legacy_key(&old);
        assert!(!old.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[derive(Clone, Copy)]
    enum MockMode {
        Ok,
        Terminal,
        RateLimit,
        MalformedJson,
        MissingAuthData,
    }

    /// A local ONP gateway implementing the handshake, session keys, dynamic
    /// opcodes and encrypted RPC frames; returns the port, its pinned Ed25519
    /// public key (hex), and the requests it received.
    fn spawn_mock(mode: MockMode) -> (u16, String, std::thread::JoinHandle<Vec<serde_json::Value>>) {
        use ring::rand::SecureRandom as _;
        use ring::signature::KeyPair as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let signer = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let host_pub = signer.public_key().as_ref().to_vec();
        let host_pub_hex: String = host_pub.iter().map(|b| format!("{b:02x}")).collect();
        let host_private = ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::X25519, &rng).unwrap();
        let host_x_pub = host_private.compute_public_key().unwrap().as_ref().to_vec();
        let mut host_nonce = [0u8; 16];
        rng.fill(&mut host_nonce).unwrap();
        let thread = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let mut ws = tungstenite::accept(stream).unwrap();
            let syn = loop {
                match ws.read().unwrap() {
                    tungstenite::Message::Binary(b) => break b.to_vec(),
                    tungstenite::Message::Ping(p) => {
                        let _ = ws.send(tungstenite::Message::Pong(p));
                    }
                    _ => {}
                }
            };
            let client_pub = syn[8..40].to_vec();
            let client_nonce = syn[40..56].to_vec();
            let shared = ring::agreement::agree_ephemeral(
                host_private,
                &ring::agreement::UnparsedPublicKey::new(&ring::agreement::X25519, &client_pub[..]),
                |s| s.to_vec(),
            )
            .unwrap();
            let mut salt = [0u8; 32];
            salt[..16].copy_from_slice(&client_nonce);
            salt[16..].copy_from_slice(&host_nonce);
            let okm = hkdf_sha256(&shared, &salt, b"ONP-v1-SESSION-KEYS", 96);
            let mut client_key = [0u8; 32];
            let mut server_key = [0u8; 32];
            let mut seed = [0u8; 32];
            client_key.copy_from_slice(&okm[..32]);
            server_key.copy_from_slice(&okm[32..64]);
            seed.copy_from_slice(&okm[64..96]);
            let mut transcript = Vec::with_capacity(96);
            transcript.extend_from_slice(&client_pub);
            transcript.extend_from_slice(&client_nonce);
            transcript.extend_from_slice(&host_x_pub);
            transcript.extend_from_slice(&host_nonce);
            let sig = signer.sign(&transcript);
            let mut ack = Vec::with_capacity(120);
            ack.extend_from_slice(&MAGIC);
            ack.push(VERSION);
            ack.push(FLAG_ACK);
            ack.extend_from_slice(&112u32.to_le_bytes());
            ack.extend_from_slice(&host_x_pub);
            ack.extend_from_slice(&host_nonce);
            ack.extend_from_slice(sig.as_ref());
            ws.send(tungstenite::Message::Binary(ack.into())).unwrap();
            let mut opcodes = Opcodes::new(seed);
            let epoch = u32::from_le_bytes([host_nonce[0], host_nonce[1], host_nonce[2], host_nonce[3]]);
            let mut send_seq = 0u64;
            let mut requests = Vec::new();
            loop {
                let msg = match ws.read() {
                    Ok(m) => m,
                    Err(_) => break,
                };
                let data = match msg {
                    tungstenite::Message::Binary(b) => b.to_vec(),
                    tungstenite::Message::Ping(p) => {
                        let _ = ws.send(tungstenite::Message::Pong(p));
                        continue;
                    }
                    tungstenite::Message::Close(_) => break,
                    _ => continue,
                };
                if data.len() < 8 + 12 + 16 + 2 || data[0] != MAGIC[0] || data[1] != MAGIC[1] || data[3] & FLAG_ENCRYPTED == 0 {
                    continue;
                }
                let plen = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
                if data.len() != 8 + plen {
                    continue;
                }
                let mut nonce = [0u8; 12];
                nonce.copy_from_slice(&data[8..20]);
                let plain = match open(&client_key, &nonce, &data[..8], &data[20..]) {
                    Ok(p) if p.len() >= 2 => p,
                    _ => continue,
                };
                let physical = u16::from_le_bytes([plain[0], plain[1]]);
                if opcodes.to_logical(physical) != OP_RPC_CALL {
                    continue;
                }
                let req: serde_json::Value = serde_json::from_slice(&plain[2..]).unwrap();
                let id = req["id"].as_str().unwrap().to_owned();
                let method = req["method"].as_str().unwrap().to_owned();
                requests.push(req);
                let reply = match (mode, method.as_str()) {
                    (MockMode::Ok, "AuthenticateKey") => serde_json::json!({
                        "id": id, "ok": true,
                        "data": {"success": true, "sessionToken": "mock-session", "expiresAt": "Lifetime"}
                    }),
                    (MockMode::Ok, "Heartbeat") => serde_json::json!({"id": id, "ok": true, "data": {"success": true, "status": "active"}}),
                    (MockMode::Terminal, "AuthenticateKey") => serde_json::json!({
                        "id": id, "ok": false, "error": {"message": "This license key has been revoked."}
                    }),
                    (MockMode::RateLimit, "AuthenticateKey") => serde_json::json!({
                        "id": id, "ok": false, "error": {"message": "RATE_LIMIT_EXCEEDED: RPC request threshold exceeded (30 req/min)."}
                    }),
                    (MockMode::MissingAuthData, "AuthenticateKey") => serde_json::json!({"id": id, "ok": true, "data": {}}),
                    _ => serde_json::json!({"id": id, "ok": true, "data": {"success": true}}),
                };
                let payload = if matches!(mode, MockMode::MalformedJson) && method == "AuthenticateKey" {
                    b"not json at all".to_vec()
                } else {
                    serde_json::to_vec(&reply).unwrap()
                };
                let physical = opcodes.physical(OP_RPC_REPLY);
                let mut out = Vec::with_capacity(2 + payload.len());
                out.extend_from_slice(&physical.to_le_bytes());
                out.extend_from_slice(&payload);
                send_seq += 1;
                let mut nonce2 = [0u8; 12];
                nonce2[..4].copy_from_slice(&epoch.to_le_bytes());
                nonce2[4..].copy_from_slice(&send_seq.to_le_bytes());
                let mut header = [0u8; 8];
                header[..2].copy_from_slice(&MAGIC);
                header[2] = VERSION;
                header[3] = FLAG_ENCRYPTED;
                let enc_len = (12 + out.len() + 16) as u32;
                header[4..].copy_from_slice(&enc_len.to_le_bytes());
                let cipher = seal(&server_key, &nonce2, &header, &out).unwrap();
                let mut frame = Vec::new();
                frame.extend_from_slice(&header);
                frame.extend_from_slice(&nonce2);
                frame.extend_from_slice(&cipher);
                let _ = ws.send(tungstenite::Message::Binary(frame.into()));
                if method == "Heartbeat" || (method == "AuthenticateKey" && !matches!(mode, MockMode::Ok)) {
                    break;
                }
            }
            requests
        });
        (port, host_pub_hex, thread)
    }

    fn connect_mock(port: u16, host_pub_hex: &str) -> Result<OnpClient, String> {
        OnpClient::connect_to("127.0.0.1", port, &format!("ws://127.0.0.1:{port}/ws"), host_pub_hex)
    }

    #[test]
    fn mock_server_authenticates_and_heartbeats() {
        let (port, pub_hex, server) = spawn_mock(MockMode::Ok);
        let client = connect_mock(port, &pub_hex).unwrap();
        let (mut client, info) = authenticate(client, "TEST-KEY-1234").unwrap();
        assert_eq!(info.expires_at, "Lifetime");
        client.heartbeat().unwrap();
        drop(client);
        let requests = server.join().unwrap();
        let methods: Vec<&str> = requests.iter().map(|r| r["method"].as_str().unwrap()).collect();
        assert_eq!(methods, ["Init", "AuthenticateKey", "Heartbeat"]);
        let auth = &requests[1]["args"];
        assert_eq!(auth["key"], "TEST-KEY-1234");
        assert_eq!(auth["ownerId"], OWNER_ID);
        assert_eq!(auth["appId"], APP_ID);
        assert!(auth["deviceId"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(auth["hwid"].as_str().is_some_and(|s| s.len() == 64));
        let hb = &requests[2]["args"];
        assert_eq!(hb["sessionToken"], "mock-session");
        assert_eq!(hb["key"], "TEST-KEY-1234");
    }

    #[test]
    fn mock_server_terminal_refusal_is_remote() {
        let (port, pub_hex, server) = spawn_mock(MockMode::Terminal);
        let client = connect_mock(port, &pub_hex).unwrap();
        let err = match authenticate(client, "REVOKED-KEY") {
            Err(e) => e,
            Ok(_) => panic!("expected authentication failure"),
        };
        assert!(matches!(err, Failure::Remote(ref m) if m.contains("revoked")), "{err:?}");
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn mock_server_transient_failures_are_transport() {
        for mode in [MockMode::RateLimit, MockMode::MalformedJson, MockMode::MissingAuthData] {
            let (port, pub_hex, server) = spawn_mock(mode);
            let client = connect_mock(port, &pub_hex).unwrap();
            let err = match authenticate(client, "TEST-KEY") {
                Err(e) => e,
                Ok(_) => panic!("expected authentication failure"),
            };
            assert!(matches!(err, Failure::Transport(_)), "{err:?}");
            let requests = server.join().unwrap();
            assert_eq!(requests.len(), 2);
        }
    }

    #[test]
    fn mock_server_wrong_pinned_key_is_rejected() {
        let (port, _pub_hex, server) = spawn_mock(MockMode::Ok);
        let wrong = "00".repeat(32);
        assert!(connect_mock(port, &wrong).is_err());
        let _ = server.join();
    }

    #[test]
    #[ignore = "live license check; set NITROCLIP_LICENSE_TEST_KEY"]
    fn live_license_auth() {
        let key = std::env::var("NITROCLIP_LICENSE_TEST_KEY").expect("set NITROCLIP_LICENSE_TEST_KEY");
        let (mut client, info) = connect_and_auth(&key).expect("license auth");
        println!("license accepted, expires={}", info.expires_at);
        client.heartbeat().expect("heartbeat");
        println!("heartbeat ok");
    }
}
