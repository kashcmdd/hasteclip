# Shortcuts and desktop automation

NitroClip exposes two actions to the operating system's automation tools while
it is running:

| Action | What it does |
|---|---|
| **Save clip** | Saves a clip while clipping is on; while recording is on instead, it marks the moment (the same thing the Save clip shortcut does). |
| **Mark moment** | Marks the moment in the current recording. |

Both use the local control connection (port `52132`, see
[`control.md`](control.md)): the CLI/URL front-end asks the running NitroClip,
which answers with a short reason if the action can't be done (for example
"Clipping isn't on" or "Not recording").

The commands and URLs are also shown, with copy buttons, in
**Settings → Shortcuts → Shortcuts & desktop actions**.

## Command line (all platforms)

```sh
nitroclip --action save-clip
nitroclip --action mark-moment
nitroclip -a mark
nitroclip action save-clip
nitroclip nitroclip://save-clip
```

The command needs the running NitroClip — a second launch with `--action`
hands the request over and exits, so it never opens a second instance or
touches the log rotation. If NitroClip isn't running the command exits with
status 1 and logs why.

## Web links (`nitroclip://`)

`nitroclip://save-clip` and `nitroclip://mark-moment` are treated as untrusted
because a browser page can open them. They are **off by default**; turn on
**Settings → Shortcuts → Allow web links to trigger actions** to use them.
When enabled they are rate-limited (at most one every 3 seconds and five per
minute), and every attempt shows a toast. `nitroclip --action` (all
platforms) and the Linux `.desktop` actions are trusted CLI invocations and
do not need that setting.

## macOS Shortcuts

NitroClip.app declares the `nitroclip` URL scheme (`CFBundleURLTypes` in
`Info.plist`) and handles `kAEGetURL` Apple events while running.

In the Shortcuts app, either:

1. Add **Run Shell Script** with
   `"/Applications/NitroClip.app/Contents/MacOS/nitroclip" --action save-clip`
   (or `mark-moment`). This is the trusted CLI path and works without enabling
   web links; or
2. Turn on **Allow web links to trigger actions** in NitroClip's Settings, add
   **Open URLs**, and use `nitroclip://save-clip` or
   `nitroclip://mark-moment`.

Add a **Run Shortcut** / **Open App** step for NitroClip first if the shortcut
may run while NitroClip is closed. Assign it to a keyboard shortcut, menu bar
item, Dock stack, or use it from another Shortcut.

(A native App Intents extension would need a Swift/Xcode app-extension target;
the CLI and URL scheme work without an extension.) Not tested on macOS
hardware in this change; the plist wiring and Apple-event handler compile as
part of the macOS target.

## Linux desktop actions

The installed `.desktop` entry (`io.github.nitroclip.NitroClip.desktop`) has:

```ini
Actions=SaveClip;MarkMoment;
MimeType=x-scheme-handler/nitroclip;

[Desktop Action SaveClip]
Name=Save clip
Exec=nitroclip --action save-clip

[Desktop Action MarkMoment]
Name=Mark moment
Exec=nitroclip --action mark-moment
```

KDE Plasma, GNOME (with its launcher), XFCE and other launchers show these as
right-click actions on NitroClip's icon, and desktop automation tools (KDE
custom shortcuts, GNOME custom keybindings, Stream Deck, scripts, `xdg-open
nitroclip://save-clip`) can invoke them. The app writes its user copy under
`~/.local/share/applications` on first launch (or packaged copies install the
same file system-wide); log out and back in if a launcher has cached the old
entry.

## Windows

The CLI command works from shortcuts, Task Scheduler, AutoHotkey and scripts.
On launch NitroClip registers the `nitroclip://` URL protocol under
`HKCU\Software\Classes\nitroclip`, so `nitroclip://save-clip` and
`nitroclip://mark-moment` can also be opened from URL-capable tools when
**Allow web links to trigger actions** is enabled in Settings → Shortcuts.
