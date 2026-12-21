using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing;
using System.Windows.Forms;

namespace NitroWake;

/// <summary>
/// Tray application for Nitro Wake: listens for "nitro clip that", "nitro screenshot that" and friends
/// and sends save_clip to NitroClip over its local control API. The tray menu
/// turns listening off/on, toggles notifications and auto-start, and exits.
/// </summary>
internal sealed class TrayApplicationContext : ApplicationContext
{
    private readonly WakeConfig _config;
    private readonly bool _headless;
    private bool _headlessDisabled;
    private long _lastControlPollMs;
    private long _lastHeartbeatMs;
    private readonly SpeechListener _listener;
    private readonly NotifyIcon _notify;
    private readonly ContextMenuStrip _menu;
    private readonly ToolStripMenuItem _statusItem;
    private readonly ToolStripMenuItem _listenItem;
    private readonly ToolStripMenuItem _saveItem;
    private readonly ToolStripMenuItem _autostartItem;
    private readonly ToolStripMenuItem _notifyItem;
    private readonly ConcurrentQueue<Action> _uiQueue = new();
    private readonly System.Windows.Forms.Timer _timer;
    private readonly object _triggerGate = new();
    private readonly Icon _icon;
    private long? _lastTriggerMs;
    private VoiceCommandKind? _lastKind;
    private int? _lastSecs;
    private string? _lastError;
    private bool _cleaned;

    public TrayApplicationContext(bool headless = false)
    {
        _headless = headless;
        _config = WakeConfig.Load();
        _headlessDisabled = headless && File.Exists(ControlFile);
        _icon = LoadIcon();
        _menu = new ContextMenuStrip();
        _statusItem = new ToolStripMenuItem("Starting…") { Enabled = false };
        _listenItem = new ToolStripMenuItem("Listening", null, (_, _) => ToggleListening()) { CheckOnClick = false };
        _saveItem = new ToolStripMenuItem("Save clip now", null, (_, _) => _ = TriggerAsync(new VoiceCommand(VoiceCommandKind.SaveClip), "manual", true));
        _autostartItem = new ToolStripMenuItem("Start with Windows", null, (_, _) => SetAutoStart(!AutoStart.IsEnabled())) { CheckOnClick = false };
        _notifyItem = new ToolStripMenuItem("Notifications", null, (_, _) => ToggleNotifications()) { CheckOnClick = false };
        var logItem = new ToolStripMenuItem("Open log folder", null, (_, _) => OpenLogFolder());
        var exitItem = new ToolStripMenuItem("Quit Nitro Wake", null, (_, _) => ExitThread());
        _menu.Items.AddRange(new ToolStripItem[]
        {
            _statusItem,
            new ToolStripSeparator(),
            _listenItem,
            _saveItem,
            new ToolStripSeparator(),
            _autostartItem,
            _notifyItem,
            logItem,
            new ToolStripSeparator(),
            exitItem,
        });

        _notify = new NotifyIcon
        {
            Icon = _icon,
            Visible = !headless,
            ContextMenuStrip = _menu,
        };
        _notify.MouseClick += (_, e) =>
        {
            if (e.Button == MouseButtons.Left)
            {
                var text = _listener.Running
                    ? "Listening for \u201cnitro ...\u201d commands"
                    : (_lastError != null ? "Listening off: " + _lastError : "Listening is off. Right-click the tray icon to turn it on.");
                ShowBalloon(text, ToolTipIcon.Info, force: true);
            }
        };

        _listener = new SpeechListener(_config, OnCommand, OnListenerError);
        _timer = new System.Windows.Forms.Timer { Interval = 150 };
        _timer.Tick += (_, _) =>
        {
            DrainUiQueue();
            WriteHeartbeat();
            if (_headless) PollHeadlessControl();
        };
        WriteHeartbeat();
        _timer.Start();

        if (_config.Enabled && !_headlessDisabled)
        {
            StartListening();
        }
        else
        {
            UpdateMenu();
        }
    }

    private static string ControlFile => Path.Combine(WakeConfig.DefaultDir, "disabled");
    private static string HeartbeatFile => Path.Combine(WakeConfig.DefaultDir, "heartbeat");

    private void WriteHeartbeat()
    {
        var now = Environment.TickCount64;
        if (now - _lastHeartbeatMs < 2000) return;
        _lastHeartbeatMs = now;
        try
        {
            Directory.CreateDirectory(WakeConfig.DefaultDir);
            File.WriteAllText(HeartbeatFile, DateTimeOffset.UtcNow.ToUnixTimeSeconds().ToString());
        }
        catch { /* best effort */ }
    }

    private void PollHeadlessControl()
    {
        var now = Environment.TickCount64;
        if (now - _lastControlPollMs < 800) return;
        _lastControlPollMs = now;
        var disabled = File.Exists(ControlFile);
        if (disabled == _headlessDisabled) return;
        _headlessDisabled = disabled;
        if (disabled)
        {
            _listener.Stop();
            WakeLog.Write("listening paused (disabled in NitroClip settings)");
        }
        else if (_config.Enabled)
        {
            StartListening();
            WakeLog.Write("listening resumed (enabled in NitroClip settings)");
        }
        UpdateMenu();
    }

    private static Icon LoadIcon()
    {
        try
        {
            var icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            if (icon != null) return icon;
        }
        catch
        {
            // Fall through to the system icon.
        }
        return SystemIcons.Application;
    }

    private void StartListening()
    {
        try
        {
            _listener.Start();
            _lastError = null;
            _config.Enabled = true;
        }
        catch (Exception e)
        {
            _lastError = e.Message;
            _config.Enabled = false;
            WakeLog.Write("listener failed to start: " + e.Message);
            ShowBalloon("Nitro Wake couldn't listen: " + e.Message, ToolTipIcon.Warning, force: true);
        }
        UpdateMenu();
    }

    private void ToggleListening()
    {
        if (_listener.Running)
        {
            _listener.Stop();
            _config.Enabled = false;
            _lastError = null;
            WakeLog.Write("listening disabled from tray");
            ShowBalloon("Listening is off", ToolTipIcon.Info);
        }
        else
        {
            _config.Enabled = true;
            StartListening();
            if (_listener.Running)
            {
                WakeLog.Write("listening enabled from tray");
                ShowBalloon("Listening for \u201cnitro clip that\u201d, \u201cnitro screenshot that\u201d and more", ToolTipIcon.Info);
            }
            else
            {
                _config.Enabled = false;
            }
        }
        _config.Save();
    }

    private void SetAutoStart(bool on)
    {
        if (!AutoStart.SetEnabled(on))
        {
            ShowBalloon("Couldn't change the Windows startup entry", ToolTipIcon.Warning, force: true);
        }
        else
        {
            WakeLog.Write(on ? "start with Windows enabled" : "start with Windows disabled");
        }
        UpdateMenu();
    }

    private void ToggleNotifications()
    {
        _config.Notifications = !_config.Notifications;
        _config.Save();
        UpdateMenu();
    }

    private void OpenLogFolder()
    {
        try
        {
            Directory.CreateDirectory(WakeConfig.DefaultDir);
            Process.Start(new ProcessStartInfo("explorer.exe", WakeConfig.DefaultDir) { UseShellExecute = true });
        }
        catch (Exception e)
        {
            WakeLog.Write("couldn't open log folder: " + e.Message);
        }
    }

    private void UpdateMenu()
    {
        _listenItem.Checked = _listener.Running && !_headlessDisabled;
        _autostartItem.Checked = AutoStart.IsEnabled();
        _notifyItem.Checked = _config.Notifications;
        _statusItem.Text = _listener.Running
            ? "Listening for \u201cnitro ...\u201d commands"
            : (_lastError != null ? "Listening off: " + _lastError : "Listening is off");
        var tip = _listener.Running ? "Nitro Wake — listening" : "Nitro Wake — listening off";
        _notify.Text = tip.Length > 63 ? tip[..63] : tip;
    }

    private void OnCommand(VoiceCommand command, string text, float confidence)
    {
        // Comes from a SAPI worker thread; the control API call runs on a
        // background task so the recognizer keeps listening.
        _ = TriggerAsync(command, "voice", false);
    }

    private void OnListenerError(string message)
    {
        _uiQueue.Enqueue(() =>
        {
            _lastError = message;
            UpdateMenu();
        });
    }

    private async Task TriggerAsync(VoiceCommand command, string source, bool manual)
    {
        if (!manual)
        {
            var now = Environment.TickCount64;
            lock (_triggerGate)
            {
                if (_lastTriggerMs is long last && now - last < 1500 && _lastKind == command.Kind && _lastSecs == command.Secs) return;
                _lastTriggerMs = now;
                _lastKind = command.Kind;
                _lastSecs = command.Secs;
            }
        }
        var label = command.Label();
        WakeLog.Write($"trigger ({source}: {label}) -> {label}");
        var reply = await ControlClient.RequestAsync(command.RequestJson()).ConfigureAwait(false);
        if (reply.Ok)
        {
            WakeLog.Write($"{label} ok");
            var text = command.Kind switch
            {
                VoiceCommandKind.SaveClip => "Saving clip",
                VoiceCommandKind.Mark => "Marked",
                VoiceCommandKind.ClippingOn => "Clipping started",
                VoiceCommandKind.ClippingOff => "Clipping stopped",
                VoiceCommandKind.RecordingOn => "Recording started",
                VoiceCommandKind.RecordingOff => "Recording stopped",
                VoiceCommandKind.MuteMic => "Microphone muted",
                VoiceCommandKind.UnmuteMic => "Microphone unmuted",
                VoiceCommandKind.Screenshot => "Screenshot taken",
                _ => "Done",
            };
            _uiQueue.Enqueue(() => ShowBalloon(text, ToolTipIcon.Info));
        }
        else
        {
            WakeLog.Write($"{label} failed: {reply.Why ?? "no reason"}");
            _uiQueue.Enqueue(() => ShowBalloon($"Couldn't {label}: " + (reply.Why ?? "NitroClip didn't answer"), ToolTipIcon.Warning));
        }
    }

    private void ShowBalloon(string text, ToolTipIcon icon, bool force = false)
    {
        if (_headless) return;
        if (!_config.Notifications && !force) return;
        try
        {
            if (text.Length > 250) text = text[..250];
            _notify.ShowBalloonTip(2500, "NitroClip", text, icon);
        }
        catch
        {
            // Balloons are best-effort feedback only.
        }
    }

    private void DrainUiQueue()
    {
        while (_uiQueue.TryDequeue(out var action))
        {
            try
            {
                action();
            }
            catch (Exception e)
            {
                WakeLog.Write("ui action failed: " + e.Message);
            }
        }
    }

    protected override void ExitThreadCore()
    {
        Cleanup();
        base.ExitThreadCore();
    }

    private void Cleanup()
    {
        if (_cleaned) return;
        _cleaned = true;
        try
        {
            _timer.Stop();
            _timer.Dispose();
            _listener.Dispose();
            try { File.Delete(HeartbeatFile); } catch { }
            _notify.Visible = false;
            _notify.Dispose();
            _menu.Dispose();
            _icon.Dispose();
        }
        catch (Exception e)
        {
            WakeLog.Write("cleanup error: " + e.Message);
        }
    }
}
