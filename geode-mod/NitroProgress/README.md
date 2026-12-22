# NitroProgress (Geode mod, local build)

Small Geometry Dash Geode mod that reports the current level name and percent
to NitroClip's local game-event server (`POST http://127.0.0.1:52130/gd`), so
clips can be auto-named like:

- `Geometry Dash - 91% on Bloodlust`
- `Geometry Dash - 1m 05s` (when no attempt progress was reported)

It is optional and only needed for Geometry Dash event names. It is intended
for local use with NitroClip; do not submit it to the Geode Mod Index without
rewriting/reviewing the code yourself (see Geode's AI-mod policy).

## Build (cross-compiling Windows from Linux)

With a Geode SDK v6.1.0 checkout at `$GEODE_SDK` and a clang-19 MSVC toolchain:

```bash
cmake -S geode-mod/NitroProgress -B build/nitro-progress -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_TOOLCHAIN_FILE=/path/to/clang-cl-msvc.cmake \
  -DSPLAT_DIR=/path/to/xwin/splat \
  -DHOST_ARCH=x86_64 -DCLANG_VER=19 -DLLVM_VER=19 \
  -DGEODE_TARGET_PLATFORM=Win64 \
  -DGEODE_GD_VERSION=2.2091 -DGEODE_COMP_GD_VERSION=22091 \
  -DCMAKE_CXX_SCAN_FOR_MODULES=OFF
cmake --build build/nitro-progress
```

Copy the resulting `nitro.progress.geode` into Geometry Dash's
`geode/mods` folder and restart Geometry Dash. NitroClip's Settings → Clips →
Customize lets you turn Geometry Dash naming on/off.
