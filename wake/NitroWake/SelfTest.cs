using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;

namespace NitroWake;

/// <summary>Built-in check for --self-test: phrase matching, grammar, config and the control socket path.</summary>
public static class SelfTest
{
    public static (bool Ok, string Report) Run()
    {
        var lines = new List<string>();
        var failed = 0;
        void Check(string name, bool ok, string? detail = null)
        {
            if (!ok) failed++;
            lines.Add($"{(ok ? "PASS" : "FAIL")} {name}{(detail != null ? ": " + detail : "")}");
        }

        var positives = new[]
        {
            "nitro clip that",
            "hey nitro save that please",
            "nitro screenshot that",
            "nitro take a screenshot",
            "nitro mark that",
            "nitro start clipping",
            "nitro stop clipping",
            "nitro mute my mic",
            "nitro unmute my microphone",
            "nitro save the last 30 seconds",
            "nitro save the last thirty seconds",
            "nitro save the last one minute",
            "nitro clip 5 seconds",
            "nitro clip 30 seconds",
            "nitro clip thirty seconds",
        };
        foreach (var p in positives) Check($"command [{p}]", PhraseMatcher.TryCommand(p) != null);

        var negatives = new[]
        {
            "jarvis give me a blumbkin",
            "hasteclip that",
            "hey nitro what time is it",
            "nitro make me a sandwich",
            "blumbkin",
        };
        foreach (var n in negatives) Check($"non-command [{n}]", PhraseMatcher.TryCommand(n) == null);

        try
        {
            var grammar = SpeechListener.BuildGrammar();
            Check("grammar builds", grammar != null && grammar.Enabled);
        }
        catch (Exception e)
        {
            Check("grammar builds", false, e.Message);
        }

        // Ask the Windows speech recognizer to emulate the phrase against the
        // real NitroWake grammar (no microphone or audio is used).
        try
        {
            var recognizers = System.Speech.Recognition.SpeechRecognitionEngine.InstalledRecognizers();
            var info = recognizers.FirstOrDefault(r => r.Culture.TwoLetterISOLanguageName.Equals("en", StringComparison.OrdinalIgnoreCase)) ?? recognizers.FirstOrDefault();
            if (info == null)
            {
                Check("Windows recognizer emulates phrase", false, "no speech recognizer installed");
            }
            else
            {
                using var engine = new System.Speech.Recognition.SpeechRecognitionEngine(info);
                engine.LoadGrammar(SpeechListener.BuildGrammar());
                var result = engine.EmulateRecognize("nitro clip that");
                Check("Windows recognizer emulates command", result != null && PhraseMatcher.TryCommand(result.Text) is { Kind: VoiceCommandKind.SaveClip }, result?.Text ?? "no result");
            }
        }
        catch (Exception e)
        {
            Check("Windows recognizer emulates phrase", false, e.Message);
        }

        var configPath = Path.Combine(Path.GetTempPath(), $"nitrowake-selftest-{Guid.NewGuid():N}", "config.json");
        try
        {
            var cfg = new WakeConfig { Enabled = false, Notifications = false, MinConfidence = 0.7 };
            cfg.Save(configPath);
            var loaded = WakeConfig.Load(configPath);
            Check("config round-trips", !loaded.Enabled && !loaded.Notifications && Math.Abs(loaded.MinConfidence - 0.7) < 0.001);
        }
        catch (Exception e)
        {
            Check("config round-trips", false, e.Message);
        }
        finally
        {
            try { Directory.Delete(Path.GetDirectoryName(configPath)!, true); } catch { }
        }

        // Mock NitroClip control server on an ephemeral loopback port.
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var port = ((IPEndPoint)listener.LocalEndpoint).Port;
        var serverTask = Task.Run(async () =>
        {
            using var client = await listener.AcceptTcpClientAsync();
            using var stream = client.GetStream();
            var buf = new byte[4];
            await ReadExactAsync(stream, buf);
            if (Encoding.ASCII.GetString(buf) != "ctrl") return "bad prefix";
            using var reader = new StreamReader(stream, new UTF8Encoding(false), leaveOpen: true);
            var hello = await reader.ReadLineAsync();
            var request = await reader.ReadLineAsync();
            if (hello == null || request == null) return "missing lines";
            using var hdoc = JsonDocument.Parse(hello);
            using var rdoc = JsonDocument.Parse(request);
            if (hdoc.RootElement.GetProperty("hello").GetInt32() != 2) return "bad hello";
            if (rdoc.RootElement.GetProperty("do").GetString() != "save_clip") return "bad request";
            var reply = "{\"hello\":2,\"app\":\"NitroClip\",\"version\":\"test\"}\n" +
                        "{\"state\":{\"clipping\":true}}\n" +
                        "{\"reply\":1,\"ok\":true}\n";
            await stream.WriteAsync(Encoding.UTF8.GetBytes(reply));
            await stream.FlushAsync();
            return null;
        });
        var save = ControlClient.SaveClipAsync(port).GetAwaiter().GetResult();
        var serverError = serverTask.GetAwaiter().GetResult();
        Check("control save_clip socket", save.Ok && serverError == null, serverError ?? save.Why);

        // A port with nothing listening reports offline rather than throwing.
        using var unused = new TcpListener(IPAddress.Loopback, 0);
        unused.Start();
        var closedPort = ((IPEndPoint)unused.LocalEndpoint).Port;
        unused.Stop();
        var offline = ControlClient.SaveClipAsync(closedPort).GetAwaiter().GetResult();
        Check("control offline reply", !offline.Ok && offline.Why != null, offline.Why);

        lines.Add($"RESULT {(failed == 0 ? "OK" : $"FAILED ({failed})")}");
        return (failed == 0, string.Join(Environment.NewLine, lines) + Environment.NewLine);
    }

    private static async Task ReadExactAsync(NetworkStream stream, byte[] buf)
    {
        var got = 0;
        while (got < buf.Length)
        {
            var n = await stream.ReadAsync(buf.AsMemory(got, buf.Length - got));
            if (n == 0) throw new IOException("connection closed");
            got += n;
        }
    }
}
