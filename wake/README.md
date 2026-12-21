# Nitro Wake — offline `nitro …` voice commands

`NitroWake.exe` is a small Windows tray/hidden app that listens offline for
**“nitro clip that”**, **“nitro screenshot that”**, **“nitro mark that”**,
`nitro start/stop clipping`, `nitro start/stop recording`,
`nitro mute/unmute my mic`, and timed saves for any 1–120 seconds or minutes
(`nitro clip 30 seconds`, `nitro save the last 45 seconds`,
`nitro clip ninety nine seconds`). It sends the matching request to NitroClip's
local control API on `127.0.0.1:52131`. It uses .NET's `System.Speech`
(Windows SAPI) with a custom grammar plus dictation fallback: no cloud, no audio
leaves the PC, no model training, no Python runtime, no GPU work.

## Safety

- Timed saves/clips, screenshots, marks, start clipping/recording and unmute
  are available normally.
- **Destructive commands** (`stop clipping`, `stop recording`, `mute mic`) are
  **opt-in, off by default** (`AllowDestructive: false` in
  `%LOCALAPPDATA%\NitroWake\config.json`, or Settings → Clipping → Voice →
  *Allow stop and mute voice commands*). When enabled they require recognizer
  confidence ≥ 0.55 even if wake sensitivity is looser, and play a confirmation
  chime. This prevents a friend's voice through speakers or stream audio from
  silently stopping a recording or muting the mic.
- The recognizer's normal confidence threshold is user-selectable (Low 0.35,
  Medium 0.15 default, High 0.08) through NitroClip's Wake sensitivity setting.

## Install and lifecycle

NitroClip's Windows installer/portable zip bundles `NitroWake.exe` and starts
it hidden (`--no-tray`) while NitroClip runs; the listener stops on quit and no
Run key is registered by NitroClip. Toggle it in **Settings → Clipping →
Voice → Nitro voice commands**; Diagnostics shows status, last heard command
and result. A standalone `NitroWake-win-x64.zip` is also attached to releases.

## Testing

- `NitroWake.exe --self-test --report C:\path\selftest.txt`
- `NitroWake.exe --simulate "nitro clip that" --port 52139 --report C:\path\out.txt`
- Unit tests: `dotnet test wake/NitroWake.Tests/NitroWake.Tests.csproj -c Release`

## Configuration

`%LOCALAPPDATA%\NitroWake\config.json`: `Enabled`, `Notifications`,
`MinConfidence`, `AllowDestructive`. Logs rotate at 512 KB in
`%LOCALAPPDATA%\NitroWake\wake.log`; no audio is written. If the tray says it
couldn't listen, ensure an English speech recognizer is installed in Windows
Settings → Time & Language → Speech.
