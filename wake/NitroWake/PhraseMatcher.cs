using System.Text;

namespace NitroWake;

public enum VoiceCommandKind
{
    SaveClip,
    Mark,
    ClippingOn,
    ClippingOff,
    RecordingOn,
    RecordingOff,
    MuteMic,
    UnmuteMic,
    Screenshot,
}

public sealed record VoiceCommand(VoiceCommandKind Kind, int? Secs = null)
{
    public string RequestJson()
    {
        return Kind switch
        {
            VoiceCommandKind.SaveClip when Secs is > 0 => $"{{\"id\":1,\"do\":\"save_clip\",\"secs\":{Secs}}}",
            VoiceCommandKind.SaveClip => "{\"id\":1,\"do\":\"save_clip\"}",
            VoiceCommandKind.Mark => "{\"id\":1,\"do\":\"mark\"}",
            VoiceCommandKind.ClippingOn => "{\"id\":1,\"do\":\"clipping\",\"on\":true}",
            VoiceCommandKind.ClippingOff => "{\"id\":1,\"do\":\"clipping\",\"on\":false}",
            VoiceCommandKind.RecordingOn => "{\"id\":1,\"do\":\"recording\",\"on\":true}",
            VoiceCommandKind.RecordingOff => "{\"id\":1,\"do\":\"recording\",\"on\":false}",
            VoiceCommandKind.MuteMic => "{\"id\":1,\"do\":\"mute\",\"sound\":\"microphone\",\"muted\":true}",
            VoiceCommandKind.UnmuteMic => "{\"id\":1,\"do\":\"mute\",\"sound\":\"microphone\",\"muted\":false}",
            VoiceCommandKind.Screenshot => "{\"id\":1,\"do\":\"screenshot\"}",
            _ => "{\"id\":1,\"do\":\"save_clip\"}",
        };
    }

    public string Label() => Kind switch
    {
        VoiceCommandKind.SaveClip when Secs is > 0 => $"save last {Secs}s",
        VoiceCommandKind.SaveClip => "clip that",
        VoiceCommandKind.Mark => "mark that",
        VoiceCommandKind.ClippingOn => "start clipping",
        VoiceCommandKind.ClippingOff => "stop clipping",
        VoiceCommandKind.RecordingOn => "start recording",
        VoiceCommandKind.RecordingOff => "stop recording",
        VoiceCommandKind.MuteMic => "mute mic",
        VoiceCommandKind.UnmuteMic => "unmute mic",
        VoiceCommandKind.Screenshot => "screenshot that",
        _ => "command",
    };
}

/// <summary>
/// Parser for the "nitro ..." voice commands: "nitro clip that", "nitro
/// screenshot that", "nitro mark that", start/stop clipping/recording,
/// mute/unmute mic, and "nitro save the last 30 seconds".
/// </summary>
public static class PhraseMatcher
{
    public static string Normalize(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return "";
        var sb = new StringBuilder(text.Length);
        var space = false;
        foreach (var ch in text.ToLowerInvariant())
        {
            if (char.IsLetterOrDigit(ch)) { sb.Append(ch); space = false; }
            else if (!space) { sb.Append(' '); space = true; }
        }
        return sb.ToString().Trim();
    }

    public static string[] Tokens(string? text)
    {
        var norm = Normalize(text).Replace("nitroclip", "nitro clip").Replace("nitro clip", "nitro clip");
        return norm.Length == 0 ? Array.Empty<string>() : norm.Split(' ', StringSplitOptions.RemoveEmptyEntries);
    }

    public static VoiceCommand? TryCommand(string? text)
    {
        var t = Tokens(text);
        if (t.Length < 2) return null;
        var wake = Array.FindIndex(t, w => w == "nitro");
        if (wake < 0) return null;
        var rest = t.Skip(wake + 1).Where(w =>
            w is not ("please" or "now" or "thanks" or "thank" or "you" or "ok" or "okay" or "the" or "a" or "my" or "for")).ToArray();
        if (rest.Length == 0) return null;
        var s = string.Join(" ", rest);

        if (rest[0] is "screenshot" || s.Contains("screenshot") || s.Contains("screen shot") || s.Contains("screen capture") || ((s.Contains("take") || s.Contains("grab")) && (s.Contains("picture") || s.Contains("shot") || s.Contains("screen"))))
            return new VoiceCommand(VoiceCommandKind.Screenshot);
        if (rest[0] is "mark" or "bookmark" && (s == "mark" || s == "bookmark" || s.Contains("that") || s.Contains("it") || s.Contains("moment")))
            return new VoiceCommand(VoiceCommandKind.Mark);
        if ((s.Contains("start") || s.Contains("begin") || s.Contains("turn on")) && (s.Contains("clipping") || s.Contains("buffer")))
            return new VoiceCommand(VoiceCommandKind.ClippingOn);
        if ((s.Contains("stop") || s.Contains("turn off")) && (s.Contains("clipping") || s.Contains("buffer")))
            return new VoiceCommand(VoiceCommandKind.ClippingOff);
        if ((s.Contains("start") || s.Contains("begin")) && s.Contains("recording"))
            return new VoiceCommand(VoiceCommandKind.RecordingOn);
        if (s.Contains("stop") && s.Contains("recording"))
            return new VoiceCommand(VoiceCommandKind.RecordingOff);
        if (s.Contains("mic") || s.Contains("microphone"))
        {
            if (s.Contains("unmute") || s.Contains("un mute") || s.Contains("turn on")) return new VoiceCommand(VoiceCommandKind.UnmuteMic);
            if (s.Contains("mute")) return new VoiceCommand(VoiceCommandKind.MuteMic);
        }
        if (s.Contains("save") || s.Contains("clip") || s.Contains("last") || rest[0] is "clip" or "clipped" or "click" or "capture")
        {
            var secs = ParseSeconds(rest);
            if (secs is > 0) return new VoiceCommand(VoiceCommandKind.SaveClip, secs);
        }
        if (rest[0] is "clip" or "clipped" or "click" or "save" or "capture" or "grab"
            && rest.Any(w => w is "that" or "it" or "this" or "clip"))
            return new VoiceCommand(VoiceCommandKind.SaveClip);
        if (s is "clip that" or "save that" or "save clip" or "clip it" or "save the clip" or "save it" or "clip" or "save")
            return new VoiceCommand(VoiceCommandKind.SaveClip);
        return null;
    }

    private static int? ParseSeconds(string[] t)
    {
        int? value = null;
        int Num(string w) => w switch
        {
            "five" => 5, "ten" => 10, "fifteen" => 15, "twenty" => 20, "thirty" => 30,
            "forty" => 40, "fortyfive" => 45, "sixty" => 60,
            "one" => 1, "two" => 2, "three" => 3, "four" => 4,
            _ => int.TryParse(w, out var n) ? n : -1,
        };
        for (var i = 0; i < t.Length; i++)
        {
            var n = Num(t[i]);
            if (n <= 0) continue;
            var next = i + 1 < t.Length ? t[i + 1] : "";
            if (next.StartsWith("minute")) value = n * 60;
            else if (next.StartsWith("second") || i > 0 && t[i - 1].StartsWith("last")) value = n;
            else if (i + 1 < t.Length && t[i + 1] == "second" || (i + 2 < t.Length && t[i + 1] == "seconds")) value = n;
            else value = n;
            // "forty five" -> 45
            if (t[i] == "forty" && i + 1 < t.Length && t[i + 1] == "five") value = 45;
        }
        return value is > 0 and <= 3600 ? value : null;
    }
}
