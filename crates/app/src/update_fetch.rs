//! Resumable downloads of signed release assets.
//!
//! GitHub release assets support HTTP Range requests. A download keeps a
//! `.part` file next to the destination and resumes from its length on the
//! next attempt, then checks the SHA-256 (and signed byte size, when the
//! manifest carries one) before moving it into place. An interrupted update
//! check therefore picks up where it stopped instead of starting over.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};

/// Where an incomplete download is kept.
pub fn partial_path(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "download".into());
    dest.with_file_name(format!("{name}.part"))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10 * 60)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn sha256_of(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Download `url` to `dest`, resuming a `.part` file left by an earlier
/// attempt. `progress` receives `(bytes downloaded, total bytes)`; `total` is
/// the signed size when known, else HTTP's Content-Length, else 0.
/// A completed, verified file is moved into place; a failed or corrupt
/// download keeps its partial file for resuming unless the bytes themselves
/// were wrong (then it is discarded).
pub fn download(
    url: &str,
    dest: &Path,
    sha256: &str,
    expected_size: Option<u64>,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    let expected = sha256.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the signed release manifest's checksum is malformed".into());
    }
    let Some(parent) = dest.parent() else { return Err("the download has no folder".into()) };
    std::fs::create_dir_all(parent).map_err(|e| format!("can't write to {}: {e}", parent.display()))?;
    let part = partial_path(dest);
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if let Some(total) = expected_size {
        if have > total {
            let _ = std::fs::remove_file(&part);
            have = 0;
        } else if have == total {
            // A previous attempt finished writing the bytes but didn't get to
            // verify/rename them: verify now.
            let actual = sha256_of(&part)?;
            if actual.eq_ignore_ascii_case(&expected) {
                if dest.exists() {
                    let _ = std::fs::remove_file(dest);
                }
                std::fs::rename(&part, dest).map_err(|e| format!("couldn't finish the download: {e}"))?;
                progress(total, total);
                return Ok(());
            }
            let _ = std::fs::remove_file(&part);
            have = 0;
        }
    }
    let mut request = agent().get(url).header("User-Agent", "NitroClip-updater");
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = request.call().map_err(|e| format!("couldn't reach the update server: {e}"))?;
    let status = response.status().as_u16();
    if status == 416 && have > 0 {
        let _ = std::fs::remove_file(&part);
        return Err("the update server rejected the resume range; the download will restart".into());
    }
    if status == 404 {
        return Err("the update file isn't on the server".into());
    }
    if status != 200 && status != 206 {
        return Err(format!("the update server answered {status}"));
    }
    // The server ignored Range: start again from zero.
    if status == 200 && have > 0 {
        let _ = std::fs::remove_file(&part);
        have = 0;
    }
    let content_length = response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok());
    let total = expected_size.or_else(|| content_length.map(|n| if status == 206 { n + have } else { n })).unwrap_or(0);
    let mut hasher = Sha256::new();
    let mut file = if have > 0 {
        let mut existing = std::fs::File::open(&part).map_err(|e| format!("couldn't read the partial download: {e}"))?;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = existing.read(&mut buf).map_err(|e| format!("couldn't read the partial download: {e}"))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        drop(existing);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .map_err(|e| format!("couldn't open the partial download: {e}"))?
    } else {
        std::fs::File::create(&part).map_err(|e| format!("couldn't write the update: {e}"))?
    };
    let mut body = response.body_mut().with_config().limit(4 << 30).reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut received = 0u64;
    progress(have, total);
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("the download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        // Don't write past the signed size: a wrong file is refused below.
        file.write_all(&buf[..n]).map_err(|e| format!("couldn't write the update: {e}"))?;
        hasher.update(&buf[..n]);
        received += n as u64;
        progress(have + received, total.max(have + received));
        if expected_size.is_some_and(|t| have + received > t) {
            break;
        }
    }
    file.flush().map_err(|e| format!("couldn't write the update: {e}"))?;
    drop(file);
    let got = have + received;
    if let Some(total) = expected_size
        && got != total
    {
        // Leave a short partial file (it can resume); remove an oversized one.
        if got > total {
            let _ = std::fs::remove_file(&part);
        }
        return Err(format!("the download is incomplete ({got} of {total} bytes)"));
    }
    if let Some(total) = total_expected(expected_size, content_length, status, have)
        && got != total
    {
        return Err(format!("the download is incomplete ({got} of {total} bytes)"));
    }
    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = std::fs::remove_file(&part);
        return Err("the download was damaged (its checksum doesn't match)".into());
    }
    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    std::fs::rename(&part, dest).map_err(|e| format!("couldn't finish the download: {e}"))?;
    progress(got, total.max(got));
    Ok(())
}

fn total_expected(expected_size: Option<u64>, content_length: Option<u64>, status: u16, have: u64) -> Option<u64> {
    expected_size.or_else(|| content_length.map(|n| if status == 206 { n + have } else { n }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Serve `data` once over a tiny HTTP server that honours Range requests.
    fn serve(data: Vec<u8>, ranges: bool, status_override: Option<u16>) -> (String, mpsc::Receiver<Option<String>>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut range = None;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h == "\r\n" || h.is_empty() {
                    break;
                }
                if let Some(rest) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    range = Some(rest.trim().to_owned());
                }
            }
            let _ = tx.send(range.clone());
            let mut stream = stream;
            if let Some(code) = status_override {
                let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
            let start = if ranges {
                range.as_deref().and_then(|r| r.strip_suffix('-')).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0)
            } else {
                0
            };
            let body = &data[start.min(data.len())..];
            let code = if ranges && start > 0 { "206 Partial Content" } else { "200 OK" };
            let _ = write!(
                stream,
                "HTTP/1.1 {code}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body);
        });
        (format!("http://{addr}/asset"), rx, handle)
    }

    fn sha(data: &[u8]) -> String {
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn downloads_and_resumes_from_partial_file() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let (url, ranges, handle) = serve(data.clone(), true, None);
        let dir = std::env::temp_dir().join(format!("nitroclip-fetch-{}-resume", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("file.bin");
        std::fs::write(partial_path(&dest), &data[..321]).unwrap();
        let mut seen = (0u64, 0u64);
        download(&url, &dest, &sha(&data), Some(data.len() as u64), |got, total| seen = (got, total)).unwrap();
        handle.join().unwrap();
        assert_eq!(ranges.recv().unwrap().as_deref(), Some("321-"));
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(seen, (data.len() as u64, data.len() as u64));
        assert!(!partial_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_that_ignores_range_restarts_and_verifies() {
        let data = vec![7u8; 500];
        let (url, ranges, handle) = serve(data.clone(), false, None);
        let dir = std::env::temp_dir().join(format!("nitroclip-fetch-{}-restart", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("file.bin");
        std::fs::write(partial_path(&dest), vec![1u8; 100]).unwrap();
        download(&url, &dest, &sha(&data), Some(data.len() as u64), |_, _| {}).unwrap();
        handle.join().unwrap();
        assert_eq!(ranges.recv().unwrap().as_deref(), Some("100-"));
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wrong_hash_and_short_download_are_refused() {
        let data = vec![3u8; 200];
        let dir = std::env::temp_dir().join(format!("nitroclip-fetch-{}-bad", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("file.bin");
        let (url, _ranges, handle) = serve(data.clone(), false, None);
        assert!(download(&url, &dest, &"00".repeat(32), Some(data.len() as u64), |_, _| {}).is_err());
        handle.join().unwrap();
        assert!(!dest.exists());
        assert!(!partial_path(&dest).exists());
        // Signed size disagrees with the server's body: refused, not renamed.
        let (url, _ranges, handle) = serve(data.clone(), false, None);
        assert!(download(&url, &dest, &sha(&data), Some(data.len() as u64 + 1), |_, _| {}).is_err());
        handle.join().unwrap();
        assert!(!dest.exists());
        let _ = std::fs::remove_file(partial_path(&dest));
        let (url, _ranges, handle) = serve(data.clone(), false, Some(500));
        assert!(download(&url, &dest, &sha(&data), Some(200), |_, _| {}).is_err());
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
