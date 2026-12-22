using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;

namespace NitroWake;

public sealed record SaveReply(bool Ok, string? Why);

/// <summary>
/// Minimal client for NitroClip's local control API (docs/control.md): connect
/// to 127.0.0.1:52132, write "ctrl", say hello, ask for save_clip, and wait for
/// the reply line. The socket is loopback-only and carries no audio.
/// </summary>
public static class ControlClient
{
    public const int DefaultPort = 52132;

    public static Task<SaveReply> SaveClipAsync(int port = DefaultPort, CancellationToken ct = default)
        => RequestAsync("{\"id\":1,\"do\":\"save_clip\"}", port, ct);

    public static async Task<SaveReply> RequestAsync(string request, int port = DefaultPort, CancellationToken ct = default)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
        timeout.CancelAfter(TimeSpan.FromSeconds(5));
        using var client = new TcpClient { NoDelay = true };
        try
        {
            await client.ConnectAsync(IPAddress.Loopback, port, timeout.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            return new SaveReply(false, "NitroClip didn't answer");
        }
        catch (SocketException)
        {
            return new SaveReply(false, "NitroClip isn't running");
        }
        catch (Exception e)
        {
            return new SaveReply(false, $"Couldn't reach NitroClip: {e.Message}");
        }

        try
        {
            using var stream = client.GetStream();
            var utf8 = new UTF8Encoding(false);
            var hello = "{\"hello\":2,\"client\":\"NitroWake\"}\n";
            var requestLine = request + "\n";
            var first = Encoding.ASCII.GetBytes("ctrl");
            var rest = utf8.GetBytes(hello + requestLine);
            await stream.WriteAsync(first, timeout.Token).ConfigureAwait(false);
            await stream.WriteAsync(rest, timeout.Token).ConfigureAwait(false);
            await stream.FlushAsync(timeout.Token).ConfigureAwait(false);

            using var reader = new StreamReader(stream, utf8, leaveOpen: true);
            while (true)
            {
                var line = await reader.ReadLineAsync(timeout.Token).ConfigureAwait(false);
                if (line == null)
                {
                    return new SaveReply(false, "NitroClip closed the connection (is this an older version?)");
                }
                line = line.Trim();
                if (line.Length == 0) continue;
                try
                {
                    using var doc = JsonDocument.Parse(line);
                    var root = doc.RootElement;
                    if (root.ValueKind != JsonValueKind.Object) continue;
                    if (root.TryGetProperty("reply", out var reply) && reply.TryGetInt64(out var id) && id == 1)
                    {
                        var ok = root.TryGetProperty("ok", out var okEl) && okEl.ValueKind == JsonValueKind.True;
                        string? why = null;
                        if (root.TryGetProperty("why", out var whyEl) && whyEl.ValueKind == JsonValueKind.String)
                        {
                            why = whyEl.GetString();
                        }
                        return new SaveReply(ok, why);
                    }
                }
                catch (JsonException)
                {
                    return new SaveReply(false, "NitroClip sent an unexpected answer");
                }
            }
        }
        catch (OperationCanceledException)
        {
            return new SaveReply(false, "NitroClip didn't answer");
        }
        catch (IOException e)
        {
            return new SaveReply(false, $"NitroClip connection failed: {e.Message}");
        }
    }
}
