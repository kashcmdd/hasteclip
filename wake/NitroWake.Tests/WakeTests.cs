using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using NitroWake;
using Xunit;

namespace NitroWake.Tests;

public class PhraseMatcherTests
{
    [Theory]
    [InlineData("nitro clip that", VoiceCommandKind.SaveClip)]
    [InlineData("Hey nitro, save that please", VoiceCommandKind.SaveClip)]
    [InlineData("nitro screenshot that", VoiceCommandKind.Screenshot)]
    [InlineData("nitro mark that", VoiceCommandKind.Mark)]
    [InlineData("nitro start clipping", VoiceCommandKind.ClippingOn)]
    [InlineData("nitro stop clipping", VoiceCommandKind.ClippingOff)]
    [InlineData("nitro mute my mic", VoiceCommandKind.MuteMic)]
    [InlineData("nitro unmute my microphone", VoiceCommandKind.UnmuteMic)]
    [InlineData("nitroclip that", VoiceCommandKind.SaveClip)]
    [InlineData("nitro clip that", VoiceCommandKind.SaveClip)]
    [InlineData("nitro clipped that", VoiceCommandKind.SaveClip)]
    public void ParsesCommands(string text, VoiceCommandKind kind)
    {
        var cmd = PhraseMatcher.TryCommand(text);
        Assert.NotNull(cmd);
        Assert.Equal(kind, cmd!.Kind);
    }

    [Theory]
    [InlineData("nitro save the last 30 seconds", 30)]
    [InlineData("nitro save the last thirty seconds", 30)]
    [InlineData("nitro save the last one minute", 60)]
    [InlineData("nitro clip 5 seconds", 5)]
    [InlineData("nitro clip 30 seconds", 30)]
    [InlineData("nitro clip thirty seconds", 30)]
    [InlineData("nitro clip for 45 seconds", 45)]
    [InlineData("nitro clip 2 minutes", 120)]
    [InlineData("nitro clip 7 seconds", 7)]
    [InlineData("nitro clip 99 seconds", 99)]
    [InlineData("nitro clip ninety nine seconds", 99)]
    [InlineData("nitro clip twenty five seconds", 25)]
    public void ParsesTimedSaves(string text, int secs)
    {
        var cmd = PhraseMatcher.TryCommand(text);
        Assert.NotNull(cmd);
        Assert.Equal(VoiceCommandKind.SaveClip, cmd!.Kind);
        Assert.Equal(secs, cmd.Secs);
    }

    [Theory]
    [InlineData(VoiceCommandKind.ClippingOff, true)]
    [InlineData(VoiceCommandKind.RecordingOff, true)]
    [InlineData(VoiceCommandKind.MuteMic, true)]
    [InlineData(VoiceCommandKind.SaveClip, false)]
    [InlineData(VoiceCommandKind.ClippingOn, false)]
    [InlineData(VoiceCommandKind.UnmuteMic, false)]
    public void DestructiveCommandsAreOptIn(VoiceCommandKind kind, bool destructive)
    {
        Assert.Equal(destructive, PhraseMatcher.IsDestructive(kind));
    }

    [Theory]
    [InlineData("jarvis give me a blumbkin")]
    [InlineData("hasteclip that")]
    [InlineData("hey nitro what time is it")]
    [InlineData("nitro make me a sandwich")]
    [InlineData("blumbkin")]
    [InlineData("")]
    public void RejectsNonCommands(string text)
    {
        Assert.Null(PhraseMatcher.TryCommand(text));
    }
}

public class GrammarAndConfigTests
{
    [Fact]
    public void GrammarBuildsOnWindows()
    {
        var grammar = SpeechListener.BuildGrammar();
        Assert.NotNull(grammar);
        Assert.True(grammar.Enabled);
    }

    [Fact]
    public void WindowsRecognizerEmulatesTheGrammar()
    {
        var recognizers = System.Speech.Recognition.SpeechRecognitionEngine.InstalledRecognizers();
        var info = recognizers.FirstOrDefault(r => r.Culture.TwoLetterISOLanguageName.Equals("en", StringComparison.OrdinalIgnoreCase)) ?? recognizers.FirstOrDefault();
        Assert.NotNull(info);
        using var engine = new System.Speech.Recognition.SpeechRecognitionEngine(info);
        engine.LoadGrammar(SpeechListener.BuildGrammar());
        var result = engine.EmulateRecognize("nitro clip that");
        Assert.NotNull(result);
        Assert.Equal(VoiceCommandKind.SaveClip, PhraseMatcher.TryCommand(result.Text)!.Kind);
    }

    [Fact]
    public void ConfigRoundTrips()
    {
        var dir = Path.Combine(Path.GetTempPath(), "nitrowake-tests-" + Guid.NewGuid().ToString("N"));
        var path = Path.Combine(dir, "config.json");
        try
        {
            var cfg = new WakeConfig { Enabled = false, Notifications = false, MinConfidence = 0.7, AllowDestructive = true };
            cfg.Save(path);
            var loaded = WakeConfig.Load(path);
            Assert.False(loaded.Enabled);
            Assert.False(loaded.Notifications);
            Assert.Equal(0.7, loaded.MinConfidence, 3);
            Assert.True(loaded.AllowDestructive);
            Assert.False(new WakeConfig().AllowDestructive);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void SelfTestPasses()
    {
        var (ok, report) = SelfTest.Run();
        Assert.True(ok, report);
    }
}

public class ControlClientTests
{
    private static async Task<(SaveReply Reply, string? Error)> MockServer(string replyLine)
    {
        var l = new TcpListener(IPAddress.Loopback, 0);
        l.Start();
        try
        {
            var port = ((IPEndPoint)l.LocalEndpoint).Port;
            var server = Task.Run(async () =>
            {
                using var client = await l.AcceptTcpClientAsync();
                using var stream = client.GetStream();
                var buf = new byte[4];
                var got = 0;
                while (got < 4)
                {
                    var n = await stream.ReadAsync(buf.AsMemory(got, 4 - got));
                    if (n == 0) return "closed";
                    got += n;
                }
                if (Encoding.ASCII.GetString(buf) != "ctrl") return "bad prefix";
                using var reader = new StreamReader(stream, new UTF8Encoding(false), leaveOpen: true);
                var hello = await reader.ReadLineAsync();
                var request = await reader.ReadLineAsync();
                if (hello == null || request == null) return "missing lines";
                using var hdoc = JsonDocument.Parse(hello);
                using var rdoc = JsonDocument.Parse(request);
                if (hdoc.RootElement.GetProperty("hello").GetInt32() != 2) return "bad hello";
                if (hdoc.RootElement.GetProperty("client").GetString() != "NitroWake") return "bad client";
                if (rdoc.RootElement.GetProperty("do").GetString() != "save_clip") return "bad request";
                var text = "{\"hello\":2,\"app\":\"NitroClip\",\"version\":\"test\"}\n{\"state\":{\"clipping\":true}}\n" + replyLine + "\n";
                await stream.WriteAsync(Encoding.UTF8.GetBytes(text));
                await stream.FlushAsync();
                return null;
            });
            var reply = await ControlClient.SaveClipAsync(port);
            var error = await server;
            return (reply, error);
        }
        finally
        {
            l.Stop();
        }
    }

    [Fact]
    public async Task SaveClipSuccess()
    {
        var (reply, error) = await MockServer("{\"reply\":1,\"ok\":true}");
        Assert.Null(error);
        Assert.True(reply.Ok);
    }

    [Fact]
    public async Task SaveClipRefusedWithReason()
    {
        var (reply, error) = await MockServer("{\"reply\":1,\"ok\":false,\"why\":\"Clipping isn't on\"}");
        Assert.Null(error);
        Assert.False(reply.Ok);
        Assert.Equal("Clipping isn't on", reply.Why);
    }

    [Fact]
    public async Task OfflinePortDoesNotThrow()
    {
        var l = new TcpListener(IPAddress.Loopback, 0);
        l.Start();
        var port = ((IPEndPoint)l.LocalEndpoint).Port;
        l.Stop();
        var reply = await ControlClient.SaveClipAsync(port);
        Assert.False(reply.Ok);
        Assert.NotNull(reply.Why);
    }
}
