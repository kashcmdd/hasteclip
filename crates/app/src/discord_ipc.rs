//! Discord's local IPC (named pipe on Windows, Unix socket elsewhere).
//!
//! A small client for Rich Presence only: handshake, SET_ACTIVITY and close.
//! Every reply Discord sends is drained. Discord answers each SET_ACTIVITY;
//! unread replies fill the pipe, after which Discord stops taking commands
//! and the activity stays stuck on whatever was last shown. The client also
//! bounds writes so a wedged Discord can't hold the presence thread forever.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use discord_rich_presence::activity::Activity;
use serde_json::{Value, json};

/// The largest frame accepted from Discord: a sanity bound on the length
/// header, far above any reply.
const MAX_FRAME: usize = 8 << 20;

pub struct Client {
    pipe: Pipe,
    /// Bytes read from the pipe, waiting for a complete frame.
    inbox: Vec<u8>,
}

impl Client {
    /// Connect to Discord's pipe and finish the handshake. `None`/`Err` when
    /// Discord isn't running or doesn't answer.
    pub fn connect(client_id: &str) -> Result<Self, String> {
        let pipe = connect_pipe().map_err(|e| format!("can't open Discord's pipe: {e}"))?;
        let mut client = Self { pipe, inbox: Vec::new() };
        let handshake = json!({ "v": 1, "client_id": client_id }).to_string();
        client.write_frame(0, handshake.as_bytes()).map_err(|e| format!("handshake write failed: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match client.next_frame()? {
                Some((1, payload)) => {
                    let value: Value = serde_json::from_slice(&payload).unwrap_or(Value::Null);
                    if let Some(message) = error_message(&value) {
                        return Err(message);
                    }
                    // READY (or another dispatch): the connection is usable.
                    return Ok(client);
                }
                Some((2, payload)) => return Err(close_message(&payload)),
                // PING: answer PONG, then keep waiting for READY.
                Some((3, payload)) => client.write_frame(4, &payload).map_err(|e| format!("pong write failed: {e}"))?,
                Some(_) => {}
                None => {
                    if Instant::now() >= deadline {
                        return Err("Discord didn't answer the handshake".into());
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    /// Show `activity` on the profile.
    pub fn set_activity(&mut self, activity: Activity<'_>) -> Result<(), String> {
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": uuid::Uuid::new_v4().to_string(),
        });
        self.command(payload)
    }

    /// Take the activity off the profile, keeping the connection.
    pub fn clear_activity(&mut self) -> Result<(), String> {
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": None::<()> },
            "nonce": uuid::Uuid::new_v4().to_string(),
        });
        self.command(payload)
    }

    /// Close the connection (Discord also clears the activity when it goes).
    pub fn close(&mut self) {
        let _ = self.write_frame(2, b"{}");
        self.pipe.shut();
    }

    fn command(&mut self, payload: Value) -> Result<(), String> {
        // Take any replies to earlier commands first (and report errors they
        // carry), then send ours and read what's there now.
        self.drain()?;
        let body = payload.to_string();
        self.write_frame(1, body.as_bytes()).map_err(|e| format!("SET_ACTIVITY write failed: {e}"))?;
        self.drain()
    }

    /// Read and handle every reply currently waiting in the pipe.
    fn drain(&mut self) -> Result<(), String> {
        let read = self.read_available();
        // Handle what was read before reporting a read error: Discord can
        // send a final error/CLOSE frame and then hang up in one go.
        let mut result = Ok(());
        loop {
            match self.take_frame() {
                Ok(Some((opcode, payload))) => match opcode {
                    // FRAME: a reply or event. Errors carry `evt: "ERROR"`; a
                    // successful SET_ACTIVITY reply is ignored.
                    1 => {
                        let value: Value = serde_json::from_slice(&payload).unwrap_or(Value::Null);
                        if let Some(message) = error_message(&value) {
                            result = Err(message);
                            break;
                        }
                    }
                    // CLOSE: Discord is hanging up.
                    2 => {
                        result = Err(close_message(&payload));
                        break;
                    }
                    // PING: answer PONG so Discord's connection stays up.
                    3 => {
                        if let Err(e) = self.write_frame(4, &payload) {
                            result = Err(format!("pong write failed: {e}"));
                            break;
                        }
                    }
                    _ => {}
                },
                Ok(None) => break,
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        result?;
        read.map_err(|e| format!("Discord pipe read failed: {e}"))
    }

    /// Read whatever the pipe has now, without waiting for more.
    fn read_available(&mut self) -> io::Result<()> {
        self.pipe.available_into(&mut self.inbox)
    }

    /// One frame, waiting for Discord if needed (used by the handshake).
    fn next_frame(&mut self) -> Result<Option<(u32, Vec<u8>)>, String> {
        self.read_available().map_err(|e| format!("Discord pipe read failed: {e}"))?;
        self.take_frame()
    }

    fn take_frame(&mut self) -> Result<Option<(u32, Vec<u8>)>, String> {
        take_frame(&mut self.inbox)
    }

    fn write_frame(&mut self, opcode: u32, payload: &[u8]) -> io::Result<()> {
        let mut frame = Vec::with_capacity(8 + payload.len());
        frame.extend_from_slice(&opcode.to_le_bytes());
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(payload);
        self.pipe.send_all(&frame)
    }
}

/// Take one complete frame out of `inbox`, if there is one.
fn take_frame(inbox: &mut Vec<u8>) -> Result<Option<(u32, Vec<u8>)>, String> {
    if inbox.len() < 8 {
        return Ok(None);
    }
    let opcode = u32::from_le_bytes(inbox[..4].try_into().unwrap());
    let len = u32::from_le_bytes(inbox[4..8].try_into().unwrap()) as usize;
    if len > MAX_FRAME {
        return Err(format!("Discord sent an oversized frame ({len} bytes)"));
    }
    if inbox.len() < 8 + len {
        return Ok(None);
    }
    let payload = inbox[8..8 + len].to_vec();
    inbox.drain(..8 + len);
    Ok(Some((opcode, payload)))
}

/// Why Discord refused a frame, if it did.
fn error_message(value: &Value) -> Option<String> {
    if value.get("evt").and_then(Value::as_str) != Some("ERROR") {
        return None;
    }
    let data = value.get("data");
    let message = data
        .and_then(|d| d.get("message"))
        .and_then(Value::as_str)
        .or_else(|| value.get("message").and_then(Value::as_str))
        .unwrap_or("Discord rejected the activity");
    let code = data.and_then(|d| d.get("code")).or_else(|| value.get("code"));
    Some(match code {
        Some(code) if !code.is_null() => format!("Discord rejected the activity ({code}): {message}"),
        _ => format!("Discord rejected the activity: {message}"),
    })
}

/// Why a CLOSE frame arrived.
fn close_message(payload: &[u8]) -> String {
    let value: Value = serde_json::from_slice(payload).unwrap_or(Value::Null);
    let message = value.get("message").and_then(Value::as_str).unwrap_or("connection closed");
    match value.get("code") {
        Some(code) if !code.is_null() => format!("Discord closed the connection ({code}): {message}"),
        _ => format!("Discord closed the connection: {message}"),
    }
}

#[cfg(windows)]
type Pipe = std::fs::File;

#[cfg(windows)]
fn connect_pipe() -> io::Result<Pipe> {
    use std::os::windows::fs::OpenOptionsExt;
    // Discord listens on `discord-ipc-0`..`9` in the named pipe namespace.
    for i in 0..10 {
        let path = format!(r"\\?\pipe\discord-ipc-{i}");
        // 0x3: FILE_READ_DATA | FILE_WRITE_DATA, as Discord's pipe expects.
        if let Ok(pipe) = std::fs::OpenOptions::new().access_mode(0x3).open(&path) {
            return Ok(pipe);
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "no Discord pipe found (is Discord running?)"))
}

#[cfg(windows)]
impl PipeExt for Pipe {
    fn available_into(&mut self, inbox: &mut Vec<u8>) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Pipes::PeekNamedPipe;
        let mut available = 0u32;
        let ok = unsafe { PeekNamedPipe(HANDLE(self.as_raw_handle()), None, 0, None, Some(&mut available), None) };
        if ok.is_err() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "Discord's pipe closed"));
        }
        if available > 0 {
            let mut buf = vec![0u8; available as usize];
            let n = self.read(&mut buf)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "Discord's pipe closed"));
            }
            inbox.extend_from_slice(&buf[..n]);
        }
        Ok(())
    }

    fn send_all(&mut self, data: &[u8]) -> io::Result<()> {
        Write::write_all(self, data)?;
        self.flush()
    }

    fn shut(&mut self) {
        // Dropping the file closes the pipe handle.
    }
}

#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;

#[cfg(unix)]
fn connect_pipe() -> io::Result<Pipe> {
    use std::os::unix::net::UnixStream;
    const ENV_KEYS: [&str; 4] = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"];
    const SUBPATHS: [&str; 7] = [
        "",
        "app/com.discordapp.Discord/",
        "app/dev.vencord.Vesktop/",
        ".flatpak/com.discordapp.Discord/xdg-run/",
        ".flatpak/dev.vencord.Vesktop/xdg-run/",
        "snap.discord-canary/",
        "snap.discord/",
    ];
    let snap = std::env::var_os("SNAP").is_some();
    for key in ENV_KEYS {
        let Some(base) = std::env::var_os(key) else { continue };
        let mut base = std::path::PathBuf::from(base);
        if snap && key == "XDG_RUNTIME_DIR"
            && let Some(parent) = base.parent()
        {
            base = parent.to_path_buf();
        }
        for i in 0..10 {
            let name = format!("discord-ipc-{i}");
            for sub in SUBPATHS {
                let path = base.join(sub).join(&name);
                if let Ok(stream) = UnixStream::connect(&path) {
                    // Short read timeouts let draining check the pipe without
                    // waiting on idle Discord; a write timeout keeps a wedged
                    // Discord from parking the presence thread.
                    stream.set_read_timeout(Some(Duration::from_millis(2)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                    return Ok(stream);
                }
            }
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "no Discord socket found (is Discord running?)"))
}

#[cfg(unix)]
impl PipeExt for Pipe {
    fn available_into(&mut self, inbox: &mut Vec<u8>) -> io::Result<()> {
        let mut buf = [0u8; 4096];
        loop {
            match self.read(&mut buf) {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "Discord closed the socket")),
                Ok(n) => inbox.extend_from_slice(&buf[..n]),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn send_all(&mut self, data: &[u8]) -> io::Result<()> {
        Write::write_all(self, data)
    }

    fn shut(&mut self) {
        let _ = self.shutdown(std::net::Shutdown::Both);
    }
}

trait PipeExt: Read {
    fn available_into(&mut self, inbox: &mut Vec<u8>) -> io::Result<()>;
    fn send_all(&mut self, data: &[u8]) -> io::Result<()>;
    fn shut(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_out_whole_and_in_order() {
        let mut inbox = Vec::new();
        inbox.extend_from_slice(&1u32.to_le_bytes());
        inbox.extend_from_slice(&5u32.to_le_bytes());
        inbox.extend_from_slice(b"hello");
        inbox.extend_from_slice(&3u32.to_le_bytes());
        inbox.extend_from_slice(&0u32.to_le_bytes());
        // Truncated at first: no frame yet.
        let mut partial = inbox[..10].to_vec();
        assert_eq!(take_frame(&mut partial).unwrap(), None);
        assert_eq!(partial.len(), 10);
        assert_eq!(take_frame(&mut inbox).unwrap(), Some((1, b"hello".to_vec())));
        assert_eq!(take_frame(&mut inbox).unwrap(), Some((3, Vec::new())));
        assert_eq!(take_frame(&mut inbox).unwrap(), None);
    }

    #[test]
    fn an_oversized_frame_is_refused() {
        let mut inbox = Vec::new();
        inbox.extend_from_slice(&1u32.to_le_bytes());
        inbox.extend_from_slice(&(MAX_FRAME as u32 + 1).to_le_bytes());
        assert!(take_frame(&mut inbox).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn replies_are_drained_pings_answered_and_errors_reported() {
        use std::os::unix::net::UnixStream;
        fn read_frame(stream: &mut UnixStream) -> (u32, Vec<u8>) {
            let mut header = [0u8; 8];
            stream.read_exact(&mut header).unwrap();
            let opcode = u32::from_le_bytes(header[..4].try_into().unwrap());
            let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
            let mut payload = vec![0u8; len];
            stream.read_exact(&mut payload).unwrap();
            (opcode, payload)
        }
        fn write_frame(stream: &mut UnixStream, opcode: u32, payload: &[u8]) {
            stream.write_all(&opcode.to_le_bytes()).unwrap();
            stream.write_all(&(payload.len() as u32).to_le_bytes()).unwrap();
            stream.write_all(payload).unwrap();
            stream.flush().unwrap();
        }
        let (client_end, mut server_end) = UnixStream::pair().unwrap();
        client_end.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        client_end.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
        let server = std::thread::spawn(move || {
            // First command: reply with a PING (which must be answered) and a
            // successful SET_ACTIVITY response.
            let (opcode, payload) = read_frame(&mut server_end);
            assert_eq!(opcode, 1);
            let value: Value = serde_json::from_slice(&payload).unwrap();
            assert_eq!(value["cmd"], "SET_ACTIVITY");
            write_frame(&mut server_end, 3, b"{}");
            write_frame(&mut server_end, 1, br#"{"cmd":"SET_ACTIVITY","evt":null,"data":null,"nonce":"1"}"#);
            let (opcode, payload) = read_frame(&mut server_end);
            assert_eq!((opcode, payload.as_slice()), (4, b"{}".as_slice()), "PING wasn't answered with PONG");
            // Second command: an error reply names the failure.
            let (opcode, _) = read_frame(&mut server_end);
            assert_eq!(opcode, 1);
            write_frame(
                &mut server_end,
                1,
                br#"{"cmd":"SET_ACTIVITY","evt":"ERROR","data":{"code":4000,"message":"bad activity"},"nonce":"2"}"#,
            );
        });
        let mut client = Client { pipe: client_end, inbox: Vec::new() };
        let activity = || Activity::new().details("test");
        client.set_activity(activity()).expect("successful reply accepted");
        // The error is read even though it replies to the second send.
        let error = client.set_activity(activity()).unwrap_err();
        assert!(error.contains("bad activity"), "{error}");
        server.join().unwrap();
    }

    #[test]
    fn rpc_errors_and_closes_are_named() {
        let error = json!({
            "cmd": "SET_ACTIVITY",
            "evt": "ERROR",
            "data": { "code": 4000, "message": "Invalid activity" },
            "nonce": "1"
        });
        let message = error_message(&error).unwrap();
        assert!(message.contains("4000") && message.contains("Invalid activity"), "{message}");
        assert_eq!(error_message(&json!({ "evt": "READY" })), None);
        let close = close_message(br#"{"code":4000,"message":"bad frame"}"#);
        assert!(close.contains("4000") && close.contains("bad frame"), "{close}");
    }
}
