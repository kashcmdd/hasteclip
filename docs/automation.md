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

## macOS Shortcuts

NitroClip.app declares the `nitroclip` URL scheme (`CFBundleURLTypes` in
`Info.plist`) and handles `kAEGetURL` Apple events while running.

In the Shortcuts app:

1. Create a shortcut and add **Open URLs**.
2. Enter `nitroclip://save-clip` or `nitroclip://mark-moment`.
3. Optional: add a **Run Shortcut** / **Open App** step for NitroClip first if
   the shortcut may run while NitroClip is closed.
4. Assign the shortcut to a keyboard shortcut, menu bar item, Dock stack, or
   use it from another Shortcut.

The same URLs work with `open nitroclip://save-clip` in Terminal or any other
automation that can open a URL. (A native App Intents extension would need a
Swift/Xcode app-extension target; the URL scheme is the zero-extension route
and works in Shortcuts' Open URLs action and macOS automations.)
Not tested on macOS hardware in this change; the plist wiring and Apple-event
handler compile as part of the macOS target.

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
`nitroclip://mark-moment` can also be opened from any URL-capable tool.
