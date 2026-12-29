#!/usr/bin/env python3
"""Verify NitroClip release manifests and signed update channel pointers.

Checks use the same two Ed25519 keys that are baked into the app (read from
`crates/app/src/update_sign.rs`), so a manifest or pointer that the app would
refuse is refused here too.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UPDATE_SIGN = ROOT / "crates" / "app" / "src" / "update_sign.rs"
VERSION_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")
HASH_RE = re.compile(r"^[0-9a-fA-F]{64}$")
# SPKI prefix for a raw 32-byte Ed25519 public key.
ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")


def die(message: str) -> "NoReturn":
    print(f"verify-release: {message}", file=sys.stderr)
    raise SystemExit(1)


def trusted_keys() -> list[str]:
    text = UPDATE_SIGN.read_text()
    keys = re.findall(r'(?:PUBLIC_KEY_HEX|NEXT_PUBLIC_KEY_HEX):\s*&str\s*=\s*"([0-9a-f]{64})"', text)
    if len(keys) != 2:
        die(f"couldn't read the two trusted public keys from {UPDATE_SIGN}")
    return keys


def verify_signature(manifest_bytes: bytes, signature: bytes) -> None:
    keys = trusted_keys()
    with tempfile.TemporaryDirectory(prefix="nitroclip-verify-") as tmp:
        tmp_path = Path(tmp)
        manifest_file = tmp_path / "manifest.json"
        sig_file = tmp_path / "manifest.sig"
        manifest_file.write_bytes(manifest_bytes)
        sig_file.write_bytes(signature)
        for index, key in enumerate(keys):
            pub = tmp_path / f"pub{index}.der"
            pub.write_bytes(ED25519_SPKI_PREFIX + bytes.fromhex(key))
            result = subprocess.run(
                [
                    "openssl", "pkeyutl", "-verify", "-pubin", "-inkey", str(pub),
                    "-rawin", "-in", str(manifest_file), "-sigfile", str(sig_file),
                ],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            if result.returncode == 0:
                return
    die("manifest signature doesn't match either trusted NitroClip release key")


def load_manifest(path: Path, signature_path: Path) -> dict:
    try:
        raw = path.read_bytes()
        sig = signature_path.read_bytes()
    except OSError as exc:
        die(f"couldn't read manifest or signature: {exc}")
    verify_signature(raw, sig)
    try:
        manifest = json.loads(raw)
    except json.JSONDecodeError as exc:
        die(f"manifest isn't valid JSON: {exc}")
    if not isinstance(manifest, dict):
        die("manifest isn't a JSON object")
    version = manifest.get("version")
    if not isinstance(version, str) or not VERSION_RE.fullmatch(version):
        die(f"manifest has an unsafe or missing version: {version!r}")
    channel = manifest.get("channel")
    if channel not in ("stable", "beta"):
        die(f"manifest has an unknown channel: {channel!r}")
    created = manifest.get("created_at")
    try:
        created_dt = datetime.fromisoformat(str(created).replace("Z", "+00:00"))
    except ValueError:
        die(f"manifest has an invalid created_at: {created!r}")
    if "expires_at" in manifest and manifest["expires_at"] is not None:
        try:
            expires_dt = datetime.fromisoformat(str(manifest["expires_at"]).replace("Z", "+00:00"))
        except ValueError:
            die(f"manifest has an invalid expires_at: {manifest['expires_at']!r}")
        if expires_dt <= created_dt:
            die("manifest expires_at isn't after created_at")
    if "seq" in manifest and (not isinstance(manifest["seq"], int) or isinstance(manifest["seq"], bool) or manifest["seq"] < 0):
        die(f"manifest has an invalid seq: {manifest['seq']!r}")
    if "revoked" in manifest:
        if not isinstance(manifest["revoked"], list) or any(not isinstance(v, str) or not VERSION_RE.fullmatch(v) for v in manifest["revoked"]):
            die("manifest has an invalid revoked list")
    if "rollout" in manifest:
        rollout = manifest["rollout"]
        if not isinstance(rollout, int) or isinstance(rollout, bool) or not 1 <= rollout <= 100:
            die(f"manifest has an invalid rollout: {rollout!r}")
    if "notes" in manifest:
        if not isinstance(manifest["notes"], str) or len(manifest["notes"]) > 32 * 1024:
            die("manifest has invalid release notes")
    assets = manifest.get("assets")
    if not isinstance(assets, dict) or not assets:
        die("manifest has no assets")
    for name, digest in assets.items():
        if not isinstance(name, str) or not name or "/" in name or "\\" in name or name in (".", ".."):
            die(f"manifest has an unsafe asset name: {name!r}")
        if not isinstance(digest, str) or not HASH_RE.fullmatch(digest):
            die(f"manifest has an invalid hash for {name}: {digest!r}")
    if "sizes" in manifest:
        sizes = manifest["sizes"]
        if not isinstance(sizes, dict):
            die("manifest has invalid asset sizes")
        for name, size in sizes.items():
            if name not in assets:
                die(f"manifest lists a size for unknown asset {name!r}")
            if not isinstance(size, int) or isinstance(size, bool) or size <= 0:
                die(f"manifest has an invalid size for {name}: {size!r}")
    return manifest


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def check_feed(path: Path, manifest: dict) -> None:
    expected = manifest["assets"].get("releases.win.json")
    if expected is None:
        die("manifest doesn't list releases.win.json")
    actual = sha256_file(path)
    if actual.lower() != expected.lower():
        die("releases.win.json doesn't match the signed manifest hash")
    try:
        feed = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as exc:
        die(f"releases.win.json isn't valid JSON: {exc}")
    assets = feed.get("Assets") if isinstance(feed, dict) else None
    if not isinstance(assets, list) or not assets:
        die("releases.win.json has no Assets")
    has_full = False
    for asset in assets:
        if not isinstance(asset, dict):
            die("releases.win.json has a malformed asset")
        if asset.get("Version") != manifest["version"]:
            die(f"releases.win.json lists version {asset.get('Version')!r}, expected {manifest['version']}")
        filename = asset.get("FileName")
        expected_sha = manifest["assets"].get(filename) if isinstance(filename, str) else None
        if expected_sha is None:
            die(f"releases.win.json references {filename!r}, which isn't in the signed manifest")
        sha = asset.get("SHA256")
        if not isinstance(sha, str) or sha.lower() != expected_sha.lower():
            die(f"releases.win.json hash for {filename} doesn't match the signed manifest")
        if str(asset.get("Type", "")).lower() == "full":
            has_full = True
    if not has_full:
        die("releases.win.json has no Full package")


def verify_local(directory: Path, manifest: dict, platforms: list[str]) -> None:
    for name, expected in manifest["assets"].items():
        path = directory / name
        if not path.is_file():
            die(f"release asset {name} is missing from {directory}")
        actual = sha256_file(path)
        if actual.lower() != expected.lower():
            die(f"release asset {name} has hash {actual}, expected {expected}")
        if "sizes" in manifest and manifest["sizes"].get(name) != path.stat().st_size:
            die(f"release asset {name} has size {path.stat().st_size}, signed size is {manifest['sizes'].get(name)}")
    version = manifest["version"]
    required = []
    if "windows" in platforms:
        required += [
            "NitroClip-win-Setup.exe",
            "NitroClip-win-Portable.zip",
            "releases.win.json",
            f"NitroClip-{version}-full.nupkg",
        ]
    if "linux" in platforms:
        required += [
            "NitroClip-linux-x64.tar.gz",
            "NitroClip-linux-x64.AppImage",
            "NitroClip-linux-x64.flatpak",
        ]
    if "macos" in platforms:
        required += ["NitroClip-mac-arm64.zip", "NitroClip-mac-arm64.dmg"]
    required.append(f"NitroClip-source-{version}.zip")
    for name in required:
        if name not in manifest["assets"]:
            die(f"manifest is missing required asset {name}")
    if "releases.win.json" in manifest["assets"]:
        check_feed(directory / "releases.win.json", manifest)
    print(f"verified local release v{version} ({manifest['channel']}, {', '.join(platforms)}): {len(manifest['assets'])} assets, feed and signature")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--signature", required=True, type=Path)
    parser.add_argument("--expect-version")
    parser.add_argument("--expect-channel", choices=("stable", "beta"))
    parser.add_argument("--pointer-channel", choices=("stable", "beta"), help="verify this manifest as the named channel's pointer")
    parser.add_argument("--assets-dir", type=Path, help="verify every listed asset and the Windows feed in this directory")
    parser.add_argument("--feed", type=Path, help="verify this releases.win.json against the manifest")
    parser.add_argument("--require-platforms", default="windows", help="comma-separated platforms whose artifacts must be present (windows,linux,macos)")
    args = parser.parse_args()
    platforms = [p.strip() for p in args.require_platforms.split(",") if p.strip()]
    if any(p not in ("windows", "linux", "macos") for p in platforms):
        die(f"unknown --require-platforms value: {args.require_platforms!r}")

    manifest = load_manifest(args.manifest, args.signature)
    if args.expect_version and manifest["version"] != args.expect_version:
        die(f"manifest version is {manifest['version']}, expected {args.expect_version}")
    if args.expect_channel and manifest["channel"] != args.expect_channel:
        die(f"manifest channel is {manifest['channel']}, expected {args.expect_channel}")
    if args.pointer_channel:
        seq = manifest.get("seq")
        if not isinstance(seq, int) or isinstance(seq, bool) or seq < 1:
            die(f"pointer has no sequence number (seq={seq!r})")
        expires_at = manifest.get("expires_at")
        if not isinstance(expires_at, str):
            die("pointer has no expires_at")
        try:
            expires_dt = datetime.fromisoformat(expires_at.replace("Z", "+00:00"))
        except ValueError:
            die(f"pointer has an invalid expires_at: {expires_at!r}")
        now = datetime.now(timezone.utc)
        if expires_dt <= now:
            die(f"pointer expired at {expires_at}")
        if "revoked" not in manifest or not isinstance(manifest["revoked"], list):
            die("pointer has no revoked list")
    if args.pointer_channel == "stable" and manifest["channel"] != "stable":
        die(f"stable pointer points at a {manifest['channel']} manifest")
    if args.pointer_channel == "beta" and manifest["channel"] not in ("stable", "beta"):
        die(f"beta pointer points at a {manifest['channel']} manifest")
    if args.pointer_channel and args.expect_version and manifest["version"] != args.expect_version:
        die(f"pointer points at {manifest['version']}, expected {args.expect_version}")
    if args.assets_dir:
        verify_local(args.assets_dir, manifest, platforms)
    elif args.feed:
        check_feed(args.feed, manifest)
    if args.pointer_channel:
        print(f"verified {args.pointer_channel} pointer -> v{manifest['version']} ({manifest['channel']}, seq {manifest['seq']}, expires {manifest['expires_at']})")
    elif not args.assets_dir:
        print(f"verified manifest signature: v{manifest['version']} ({manifest['channel']})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
