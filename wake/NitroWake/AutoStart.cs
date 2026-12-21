using Microsoft.Win32;

namespace NitroWake;

/// <summary>Start Nitro Wake with Windows via the per-user Run key (no admin needed).</summary>
public static class AutoStart
{
    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string Name = "NitroWake";

    public static bool IsEnabled()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey, false);
            return key?.GetValue(Name) is string s && s.Length > 0;
        }
        catch
        {
            return false;
        }
    }

    public static bool SetEnabled(bool on, string? exePath = null)
    {
        try
        {
            using var key = Registry.CurrentUser.CreateSubKey(RunKey, true);
            if (key == null) return false;
            if (on)
            {
                exePath ??= Environment.ProcessPath ?? Path.Combine(AppContext.BaseDirectory, "NitroWake.exe");
                key.SetValue(Name, "\"" + exePath + "\"", RegistryValueKind.String);
            }
            else
            {
                key.DeleteValue(Name, false);
            }
            return true;
        }
        catch (Exception e)
        {
            WakeLog.Write($"autostart change failed: {e.Message}");
            return false;
        }
    }
}
