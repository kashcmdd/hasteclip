#!/usr/bin/env bash
# Packages the Linux tarball from Releases/ as an AppImage and (when
# flatpak-builder is installed, or NITRO_REQUIRE_FLATPAK=1) a Flatpak bundle.
# Run by scripts/release-linux.sh and the release workflow so all three Linux
# artifacts go through the same signed release manifest.
#
# Usage: scripts/package-linux.sh <version> [output-dir]
set -euo pipefail

version="${1:?usage: package-linux.sh <version> [output-dir]}"
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
out="${2:-Releases}"
out="$(cd "$out" 2>/dev/null && pwd || { echo "package-linux: missing output dir $out" >&2; exit 1; })"
name="NitroClip-linux-x64"
tarball="$out/$name.tar.gz"
[ -f "$tarball" ] || { echo "package-linux: missing $tarball (run release-linux.sh first)" >&2; exit 1; }

work="$root/target/release-package/linux-packages"
rm -rf "$work"
mkdir -p "$work" "$root/target/release-package/tools"
tar -C "$work" -xzf "$tarball"
app="$work/$name"
[ -x "$app/nitroclip" ] || { echo "package-linux: tarball has no nitroclip binary" >&2; exit 1; }

# --- AppImage -------------------------------------------------------------
# Pinned to the current AppImage appimagetool build by SHA-256; if upstream
# replaces the continuous asset, update these two lines deliberately.
appimagetool_url="${APPIMAGETOOL_URL:-https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage}"
appimagetool_sha256="${APPIMAGETOOL_SHA256:-e8c1169c4af66c3184d7ee110713d4be04befe671fa358e2c1591ee840553b03}"
tool="$root/target/release-package/tools/appimagetool-x86_64.AppImage"
if [ ! -f "$tool" ] || ! echo "$appimagetool_sha256  $tool" | sha256sum -c --status 2>/dev/null; then
  curl -fsSL "$appimagetool_url" -o "$tool.part"
  echo "$appimagetool_sha256  $tool.part" | sha256sum -c --status || { rm -f "$tool.part"; echo "package-linux: appimagetool checksum mismatch" >&2; exit 1; }
  mv "$tool.part" "$tool"
fi
chmod +x "$tool"
appdir="$work/AppDir"
mkdir -p "$appdir"
cp -a "$app"/. "$appdir"/
ln -sf nitroclip "$appdir/AppRun"
ln -sf io.github.nitroclip.NitroClip.png "$appdir/.DirIcon"
appimage="$out/$name.AppImage"
rm -f "$appimage"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream "$appdir" "$appimage" >/dev/null
[ -s "$appimage" ] || { echo "package-linux: AppImage wasn't created" >&2; exit 1; }
chmod +x "$appimage"
echo "built $appimage"

# --- Flatpak --------------------------------------------------------------
if ! command -v flatpak-builder >/dev/null 2>&1; then
  if [ "${NITRO_REQUIRE_FLATPAK:-0}" = "1" ]; then
    echo "package-linux: flatpak-builder is required for the Flatpak bundle" >&2
    exit 1
  fi
  echo "package-linux: flatpak-builder not installed; skipping Flatpak bundle" >&2
  exit 0
fi
command -v flatpak >/dev/null || { echo "package-linux: flatpak is required to bundle" >&2; exit 1; }
fp="$work/flatpak"
mkdir -p "$fp/app"
cp -a "$app"/. "$fp/app"/
cat > "$fp/io.github.nitroclip.NitroClip.yml" <<'YAML'
app-id: io.github.nitroclip.NitroClip
runtime: org.freedesktop.Platform
runtime-version: '24.08'
sdk: org.freedesktop.Sdk
command: nitroclip
finish-args:
  - --share=ipc
  - --share=network
  - --socket=fallback-x11
  - --socket=wayland
  - --socket=pulseaudio
  - --device=dri
  - --filesystem=xdg-videos
  - --filesystem=xdg-config/nitroclip:create
  - --filesystem=xdg-data/nitroclip:create
  - --filesystem=xdg-cache/nitroclip:create
  - --talk-name=org.freedesktop.portal.Desktop
  - --talk-name=org.freedesktop.Notifications
  - --talk-name=org.kde.StatusNotifierWatcher
modules:
  - name: nitroclip
    buildsystem: simple
    build-commands:
      - install -Dm755 app/nitroclip /app/bin/nitroclip
      - install -Dm755 app/ffmpeg /app/bin/ffmpeg
      - install -Dm755 app/ffprobe /app/bin/ffprobe
      - cp -a app/lib /app/bin/lib
      - install -Dm644 app/io.github.nitroclip.NitroClip.desktop /app/share/applications/io.github.nitroclip.NitroClip.desktop
      - install -Dm644 app/io.github.nitroclip.NitroClip.png /app/share/icons/hicolor/256x256/apps/io.github.nitroclip.NitroClip.png
      - install -Dm644 app/README.txt /app/share/doc/nitroclip/README.txt
      - install -Dm644 app/ffmpeg-LICENSE.txt /app/share/doc/nitroclip/ffmpeg-LICENSE.txt
    sources:
      - type: dir
        path: app
YAML
flatpak-builder --force-clean --disable-rofiles-fuse --arch=x86_64 \
  --repo="$fp/repo" "$fp/build" "$fp/io.github.nitroclip.NitroClip.yml" >/dev/null
bundle="$out/$name.flatpak"
rm -f "$bundle"
flatpak build-bundle --arch=x86_64 "$fp/repo" "$bundle" io.github.nitroclip.NitroClip \
  --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo >/dev/null
[ -s "$bundle" ] || { echo "package-linux: Flatpak bundle wasn't created" >&2; exit 1; }
echo "built $bundle"
