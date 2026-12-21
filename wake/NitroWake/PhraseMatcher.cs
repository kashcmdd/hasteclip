using System.Text;

namespace NitroWake;

/// <summary>
/// Fuzzy matcher for the wake phrase "jarvis give me a blumbkin" (pronounced
/// blum-kin). The Windows grammar carries the common variants; this matcher
/// validates results and lets --simulate/self-test accept extra prefix/suffix
/// speech and reasonable phonetic spellings ("jervis", "gimme", "blumpkin",
/// "blum kin", "blunkin").
/// </summary>
public static class PhraseMatcher
{
    private static readonly string[] CommandWords = { "give", "gimme", "get", "gave", "bring", "send", "grab" };

    public static string Normalize(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return "";
        var sb = new StringBuilder(text.Length);
        var space = false;
        foreach (var ch in text.ToLowerInvariant())
        {
            if (char.IsLetterOrDigit(ch))
            {
                sb.Append(ch);
                space = false;
            }
            else if (!space)
            {
                sb.Append(' ');
                space = true;
            }
        }
        return sb.ToString().Trim();
    }

    public static string[] Tokens(string? text)
    {
        var norm = Normalize(text);
        return norm.Length == 0 ? Array.Empty<string>() : norm.Split(' ', StringSplitOptions.RemoveEmptyEntries);
    }

    private static int Distance(string a, string b, int max = 3)
    {
        if (a.Length == 0) return b.Length;
        if (b.Length == 0) return a.Length;
        if (Math.Abs(a.Length - b.Length) > max) return max + 1;
        var prev = new int[b.Length + 1];
        var cur = new int[b.Length + 1];
        for (var j = 0; j <= b.Length; j++) prev[j] = j;
        for (var i = 1; i <= a.Length; i++)
        {
            cur[0] = i;
            var rowMin = cur[0];
            for (var j = 1; j <= b.Length; j++)
            {
                var cost = a[i - 1] == b[j - 1] ? 0 : 1;
                cur[j] = Math.Min(Math.Min(cur[j - 1] + 1, prev[j] + 1), prev[j - 1] + cost);
                if (cur[j] < rowMin) rowMin = cur[j];
            }
            if (rowMin > max) return max + 1;
            (prev, cur) = (cur, prev);
        }
        return prev[b.Length];
    }

    private static bool IsWakeName(string token)
    {
        if (token.Length < 4) return false;
        if (token[0] is not ('j' or 'y' or 'g')) return false;
        return Distance(token, "jarvis", 2) <= 2;
    }

    private static bool IsCommand(string token)
    {
        if (token.Length < 2) return false;
        if (CommandWords.Contains(token)) return true;
        return token[0] == 'g' && Distance(token, "give", 1) <= 1 && token.Length >= 4;
    }

    private static bool IsBlumbkin(string candidate)
    {
        if (candidate.Length < 5) return false;
        if (candidate[0] is not ('b' or 'p')) return false;
        // Windows Speech often hears the nonsense word as "pumpkin"/"bumpkin"
        // or "plumpkin"; only reachable here after "jarvis ... me a".
        if (candidate is "pumpkin" or "bumpkin" or "plumpkin" or "plumkin") return true;
        return Distance(candidate, "blumbkin", 3) <= 3;
    }

    /// <summary>Whether <paramref name="text"/> contains a reasonable variant of the wake phrase.</summary>
    public static bool IsWakePhrase(string? text)
    {
        var t = Tokens(text);
        if (t.Length < 3) return false;
        for (var i = 0; i < t.Length; i++)
        {
            if (!IsWakeName(t[i])) continue;
            // Look within a short window after "jarvis" for "give me"/"gimme"
            // and the object; prefix/suffix speech is ignored.
            var end = Math.Min(t.Length, i + 9);
            var commandIdx = -1;
            for (var j = i + 1; j < end; j++)
            {
                if (commandIdx < 0 && IsCommand(t[j]))
                {
                    commandIdx = j;
                    break;
                }
            }
            if (commandIdx < 0) continue;
            for (var j = commandIdx + 1; j < end; j++)
            {
                if (IsBlumbkin(t[j])) return true;
                if (j + 1 < end && IsBlumbkin(t[j] + t[j + 1])) return true;
            }
        }
        return false;
    }
}
