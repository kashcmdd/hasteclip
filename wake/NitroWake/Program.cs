using System.Diagnostics;
using System.Text;

namespace NitroWake;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        try
        {
            // Run from our own folder, never NitroClip's install folder: a
            // long-lived process whose working directory is inside the
            // Velopack `current` folder locks that folder against the updater.
            var baseDir = AppContext.BaseDirectory;
            if (!string.IsNullOrEmpty(baseDir) && Directory.Exists(baseDir))
            {
                Environment.CurrentDirectory = baseDir;
            }
        }
        catch
        {
            // Best effort; listeners and paths are all absolute anyway.
        }
        if (HasArg(args, "--self-test"))
        {
            var reportPath = ArgValue(args, "--report") ?? Path.Combine(WakeConfig.DefaultDir, "selftest.txt");
            var (ok, report) = SelfTest.Run();
            WriteReport(reportPath, report);
            return ok ? 0 : 1;
        }
        if (HasArg(args, "--simulate"))
        {
            var phrase = ArgValue(args, "--simulate") ?? "";
            var portText = ArgValue(args, "--port");
            var port = int.TryParse(portText, out var p) ? p : ControlClient.DefaultPort;
            var reportPath = ArgValue(args, "--report");
            var command = PhraseMatcher.TryCommand(phrase);
            var sb = new StringBuilder();
            sb.AppendLine($"phrase={phrase}");
            sb.AppendLine($"matched={(command != null ? "true" : "false")}");
            if (command == null)
            {
                if (reportPath != null) WriteReport(reportPath, sb.ToString());
                return 2;
            }
            sb.AppendLine($"command={command.Label()}");
            var reply = ControlClient.RequestAsync(command.RequestJson(), port).GetAwaiter().GetResult();
            sb.AppendLine($"ok={(reply.Ok ? "true" : "false")}");
            sb.AppendLine($"why={reply.Why ?? ""}");
            if (reportPath != null) WriteReport(reportPath, sb.ToString());
            return reply.Ok ? 0 : 1;
        }

        using var mutex = new Mutex(true, @"Local\NitroWake", out var created);
        if (!created)
        {
            return 0;
        }
        try
        {
            Process.GetCurrentProcess().PriorityClass = ProcessPriorityClass.BelowNormal;
        }
        catch
        {
            // Not fatal.
        }
        var headless = HasArg(args, "--no-tray") || HasArg(args, "--headless");
        WakeLog.Write(headless ? "NitroWake starting (hidden)" : "NitroWake starting");
        Application.SetHighDpiMode(HighDpiMode.SystemAware);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new TrayApplicationContext(headless));
        WakeLog.Write("NitroWake exited");
        return 0;
    }

    private static bool HasArg(string[] args, string name) => args.Any(a => a.Equals(name, StringComparison.OrdinalIgnoreCase));

    private static string? ArgValue(string[] args, string name)
    {
        for (var i = 0; i < args.Length; i++)
        {
            if (!args[i].Equals(name, StringComparison.OrdinalIgnoreCase)) continue;
            if (i + 1 < args.Length && !args[i + 1].StartsWith("--", StringComparison.Ordinal)) return args[i + 1];
            return "";
        }
        return null;
    }

    private static void WriteReport(string path, string report)
    {
        try
        {
            var dir = Path.GetDirectoryName(Path.GetFullPath(path));
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            File.WriteAllText(path, report);
        }
        catch
        {
            // Nothing else to do from a WinExe.
        }
    }
}
