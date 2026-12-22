//! Authenticated release metadata. Releases publish a JSON manifest listing
//! every update asset's SHA-256, signed by the fork's Ed25519 release key.
//! Updaters verify that signature with the public key built into the app
//! before trusting a download version/checksum/feed entry.

use std::collections::BTreeMap;
use std::time::Duration;

pub const PUBLIC_KEY_HEX: &str = "f5e0a3f070fc0ffe292cd3cc23ab089a243afe80d57e9a5ef4cbe9634d574e48";
pub const MANIFEST_ASSET: &str = "NitroClip-release.json";
pub const SIGNATURE_ASSET: &str = "NitroClip-release.json.sig";

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Manifest {
    pub version: String,
    pub assets: BTreeMap<String, String>,
}

fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.chunks(2) {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    Some(out)
}

pub fn verify(manifest_bytes: &[u8], signature: &[u8]) -> Result<Manifest, String> {
    // The release script writes raw 64-byte signatures; accept hex too.
    let sig = if signature.len() == 64 {
        signature.to_vec()
    } else {
        let text = std::str::from_utf8(signature).map_err(|_| "release signature isn't valid text".to_string())?;
        hex_bytes(text).ok_or_else(|| "release signature is malformed".to_string())?
    };
    if sig.len() != 64 {
        return Err("release signature has the wrong length".into());
    }
    let key = hex_bytes(PUBLIC_KEY_HEX).ok_or_else(|| "built-in update key is malformed".to_string())?;
    let verifier = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key);
    verifier.verify(manifest_bytes, &sig).map_err(|_| "release manifest signature is invalid".to_string())?;
    let manifest: Manifest = serde_json::from_slice(manifest_bytes).map_err(|e| format!("release manifest is malformed: {e}"))?;
    if manifest.version.trim().is_empty() || manifest.assets.is_empty() {
        return Err("release manifest is incomplete".into());
    }
    Ok(manifest)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into()
}

pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut res = agent().get(url).header("User-Agent", "NitroClip-updater").call().map_err(|e| format!("couldn't fetch {url}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("{url} answered {}", res.status()));
    }
    res.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|e| format!("couldn't read {url}: {e}"))
}

/// Fetch and verify the signed manifest attached to a GitHub release JSON object.
pub fn from_github_release(release: &serde_json::Value) -> Result<Manifest, String> {
    let version = release["tag_name"].as_str().unwrap_or("").trim().trim_start_matches('v').to_owned();
    if version.is_empty() {
        return Err("GitHub release has no tag".into());
    }
    let url = |name: &str| {
        release["assets"]
            .as_array()?
            .iter()
            .find(|a| a["name"].as_str() == Some(name))?["browser_download_url"]
            .as_str()
            .map(str::to_owned)
    };
    let manifest_url = url(MANIFEST_ASSET).ok_or_else(|| format!("release v{version} has no signed manifest"))?;
    let sig_url = url(SIGNATURE_ASSET).ok_or_else(|| format!("release v{version} has no manifest signature"))?;
    let manifest_bytes = get_bytes(&manifest_url)?;
    let sig = get_bytes(&sig_url)?;
    let manifest = verify(&manifest_bytes, &sig)?;
    if manifest.version != version {
        return Err(format!("release manifest is for {} but the release is v{version}", manifest.version));
    }
    Ok(manifest)
}

/// Verify that the newest GitHub release is signed and return its manifest.
pub fn latest(repo: &str) -> Result<Manifest, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let release: serde_json::Value = agent()
        .get(&url)
        .header("User-Agent", "NitroClip-updater")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub didn't answer: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("GitHub's answer didn't make sense: {e}"))?;
    from_github_release(&release)
}

pub fn expected_sha<'a>(manifest: &'a Manifest, asset: &str) -> Result<&'a str, String> {
    manifest.assets.get(asset).map(String::as_str).ok_or_else(|| format!("release manifest doesn't list {asset}"))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unsigned_or_wrong_length() {
        assert!(super::verify(b"{\"version\":\"1\",\"assets\":{\"a\":\"b\"}}", b"bad").is_err());
    }
}
