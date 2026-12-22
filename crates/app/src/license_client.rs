//! OpelaAuth ONP client for NitroClip licensing (no UI dependencies).
//!
//! Implements the gateway protocol from `opela-auth-oss/cloudflare/src/onp.ts`:
//! X25519 + Ed25519 host pin, HKDF-SHA256 session keys, dynamic opcode
//! translation, ChaCha20-Poly1305 envelopes over WSS, then `Init`,
//! `AuthenticateKey` and `Heartbeat`.

use std::net::ToSocketAddrs as _;
use std::time::Duration;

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
    let mut client = OnpClient::connect().map_err(Failure::Transport)?;
    let device_id = device_id();
    let hwid = hwid(&device_id);
    client.hwid = hwid.clone();
    client.device_id = device_id.clone();
    let init = client.rpc("Init", serde_json::json!({ "version": CLIENT_VERSION }))?;
    if !init.get("success").and_then(serde_json::Value::as_bool).unwrap_or(false) {
        return Err(Failure::Remote("The license server refused this application.".into()));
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
    if !auth.get("success").and_then(serde_json::Value::as_bool).unwrap_or(true) {
        return Err(Failure::Remote("License authentication failed.".into()));
    }
    let session_token = auth
        .get("sessionToken")
        .or_else(|| auth.get("token"))
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Failure::Remote("License server did not return a session.".into()))?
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
    dirs::config_dir().map(|d| d.join("hasteclip").join("license.json"))
}

pub(crate) fn load_key() -> Option<String> {
    if let Some(key) = crate::account::secret::load(KEYCHAIN_NAME).filter(|k| !k.trim().is_empty()) {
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
    if crate::account::secret::save(KEYCHAIN_NAME, key) {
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
        let _ = rustls::crypto::ring::default_provider().install_default();
        let rng = ring::rand::SystemRandom::new();
        let private = ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::X25519, &rng).map_err(|_| "random setup failed".to_string())?;
        let client_pub = private.compute_public_key().map_err(|_| "key setup failed".to_string())?.as_ref().to_vec();
        let mut client_nonce = [0u8; 16];
        rng.fill(&mut client_nonce).map_err(|_| "random setup failed".to_string())?;

        let addrs = format!("{HOST}:443")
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

        let mut request = tungstenite::client::IntoClientRequest::into_client_request(WS_URL).map_err(|e| format!("websocket: {e}"))?;
        request.headers_mut().insert("X-Opela-Client", tungstenite::http::HeaderValue::from_static("opela-sdk"));
        let (mut ws, _) = tungstenite::client_tls_with_config(request, stream, None, None).map_err(|e| format!("websocket: {e}"))?;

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
        let host_key = hex_to_bytes(HOST_PUBLIC_KEY_HEX)?;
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
                OP_RPC_REPLY => {
                    let reply: serde_json::Value = serde_json::from_slice(&payload).map_err(|e| Failure::Remote(format!("bad license reply: {e}")))?;
                    if reply.get("id").and_then(serde_json::Value::as_str) != Some(id.as_str()) {
                        continue;
                    }
                    if reply.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
                        return Ok(reply.get("data").cloned().unwrap_or(serde_json::Value::Null));
                    }
                    let msg = reply.pointer("/error/message").and_then(serde_json::Value::as_str).unwrap_or("License server error").to_owned();
                    return Err(Failure::Remote(msg));
                }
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
    #[ignore = "live license check; set NITROCLIP_LICENSE_TEST_KEY"]
    fn live_license_auth() {
        let key = std::env::var("NITROCLIP_LICENSE_TEST_KEY").expect("set NITROCLIP_LICENSE_TEST_KEY");
        let (mut client, info) = connect_and_auth(&key).expect("license auth");
        println!("license accepted, expires={}", info.expires_at);
        client.heartbeat().expect("heartbeat");
        println!("heartbeat ok");
    }
}
