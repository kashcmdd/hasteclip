using System.Text.Json;

namespace NitroWake;

/// <summary>User settings for Nitro Wake, saved in %LOCALAPPDATA%\NitroWake\config.json.</summary>
public sealed class WakeConfig
{
    public bool Enabled { get; set; } = true;
    public bool Notifications { get; set; } = true;
    public double MinConfidence { get; set; } = 0.15;
    /// <summary>Stop clipping/recording and mute-mic voice commands are opt-in.</summary>
    public bool AllowDestructive { get; set; } = false;

    public static string DefaultDir =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "NitroWake");

    public static string DefaultPath => Path.Combine(DefaultDir, "config.json");

    public static WakeConfig Load(string? path = null)
    {
        path ??= DefaultPath;
        try
        {
            if (File.Exists(path))
            {
                var cfg = JsonSerializer.Deserialize<WakeConfig>(File.ReadAllText(path));
                if (cfg != null)
                {
                    // 0.55 and 0.10 were earlier defaults; migrate them to the more forgiving default.
                    if (Math.Abs(cfg.MinConfidence - 0.55) < 0.001 || Math.Abs(cfg.MinConfidence - 0.10) < 0.001)
                    {
                        cfg.MinConfidence = 0.15;
                    }
                    cfg.MinConfidence = Math.Clamp(cfg.MinConfidence, 0.05, 0.95);
                    return cfg;
                }
            }
        }
        catch (Exception e)
        {
            WakeLog.Write($"config load failed, using defaults: {e.Message}");
        }
        return new WakeConfig();
    }

    public void Save(string? path = null)
    {
        path ??= DefaultPath;
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(path)!);
            var tmp = path + ".tmp";
            File.WriteAllText(tmp, JsonSerializer.Serialize(this, new JsonSerializerOptions { WriteIndented = true }));
            File.Move(tmp, path, true);
        }
        catch (Exception e)
        {
            WakeLog.Write($"config save failed: {e.Message}");
        }
    }
}

/// <summary>Small rotating text log in %LOCALAPPDATA%\NitroWake\wake.log (no audio is kept or written).</summary>
public static class WakeLog
{
    private static readonly object Gate = new();

    public static string DefaultPath => Path.Combine(WakeConfig.DefaultDir, "wake.log");

    public static void Write(string message)
    {
        try
        {
            var path = DefaultPath;
            Directory.CreateDirectory(Path.GetDirectoryName(path)!);
            lock (Gate)
            {
                var info = new FileInfo(path);
                if (info.Exists && info.Length > 512 * 1024)
                {
                    File.Move(path, path + ".1", true);
                }
                File.AppendAllText(path, $"{DateTime.Now:yyyy-MM-dd HH:mm:ss} {message}{Environment.NewLine}");
            }
        }
        catch
        {
            // Logging must never take the listener down.
        }
    }
}
