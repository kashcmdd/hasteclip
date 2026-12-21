# Nitro Wake — "jarvis give me a blumbkin" wake phrase

`NitroWake.exe` is a small Windows tray app that listens offline for the wake
phrase **“jarvis give me a blumbkin”** (pronounced *blum-kin*) and asks
NitroClip to save a clip through NitroClip's local control API
(`127.0.0.1:52131`, `{"do":"save_clip"}`). It uses the Windows desktop speech
recognizer via .NET's `System.Speech` with a small custom grammar plus dictation fallback and a forgiving confidence threshold: no cloud,
no audio leaves the PC, no model training, no Python runtime, no GPU work.
The process runs at BelowNormal priority to stay out of a game's way.

## Features

- Accepts fuzzy/phonetic variants (`jervis`, `gimme`, `blumkin`, `blumpkin`,
  `blunkin`, `blum kin`, …) and common prefix/suffix speech (`hey`, `please`,
  `now`, …); non-matching speech is ignored.
- Tray menu: **Listening** toggle (turn the wake phrase off/on and persist it),
  **Save clip now** for a quick test, **Start with Windows** toggle,
  **Notifications** toggle, **Open log folder**, **Quit**.
- Subtle balloon feedback when the phrase triggers: "Saving clip — 'jarvis
  give me a blumbkin'"; if NitroClip isn't clipping or isn't running, a
  warning balloon says why.
- Shares the default microphone in Windows shared mode, so it does not block
  NitroClip's own microphone capture or its built-in “HasteClip that” voice
  detector. Leave the official “Save by voice” setting as you like; both can
  be enabled at once.

## Install

NitroClip's Windows installer and portable zip now bundle `NitroWake.exe` and
install/start it hidden (`--no-tray`) automatically on first launch (and remove
its startup entry on uninstall), so there is no separate setup step and no
second tray icon; toggle it in NitroClip **Settings → Clipping → Voice → Nitro
wake phrase**. To install it standalone with its own tray icon:

1. Download `NitroWake-win-x64.zip` from the NitroClip GitHub release (the same
   release as the NitroClip installer) and extract it to a folder.
2. Run `powershell -ExecutionPolicy Bypass -File .\install-nitro-wake.ps1`
   (add `-NoStart` to skip starting it immediately). It copies `NitroWake.exe`
   to `%LOCALAPPDATA%\NitroWake`, adds `NitroWake` to the current user's
   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` key, creates a Start
   menu shortcut, and starts the tray app. No admin prompt.
3. Right-click the Nitro Wake tray icon to confirm **Listening** is checked;
   the status line reads `Listening for "jarvis give me a blumbkin"`.

`NitroWake.exe` is self-contained (bundles .NET), built unsigned for Windows
x64 on GitHub Actions `windows-latest`. Windows SmartScreen may warn the first
time; choose **More info → Run anyway** if you trust the release source.

To remove it: run `powershell -ExecutionPolicy Bypass -File .\uninstall-nitro-wake.ps1`.

## Testing

- `NitroWake.exe --self-test --report C:\path\selftest.txt` runs phrase
  matching, grammar creation, config save/load, and a loopback mock control
  server exchange; exit code 0 means all passed, and the report is written to
  the given file (or `%LOCALAPPDATA%\NitroWake\selftest.txt`).
- `NitroWake.exe --simulate "jarvis give me a blumbkin" --port 52139 --report C:\path\out.txt`
  matches the phrase and sends `save_clip` to the given local port. Point it at
  a mock server to verify the socket path without touching real clips.
- Unit tests live in `wake/NitroWake.Tests` and run in CI
  (`dotnet test wake/NitroWake.Tests/NitroWake.Tests.csproj`).

## Configuration

`%LOCALAPPDATA%\NitroWake\config.json` is written when tray settings change:
`enabled` (listen on launch), `notifications` (balloon feedback),
`min_confidence` (recognizer confidence threshold, default 0.55). Logs rotate
at 512 KB in `%LOCALAPPDATA%\NitroWake\wake.log`; no audio is written.

If the tray says it couldn't listen, check Windows Settings → Time & Language →
Speech → Manage voices that an English speech recognizer is installed, and
that a default recording device is enabled. The listener uses the Windows
default microphone; NitroClip can keep using whatever microphone is selected on
its Sources page.
