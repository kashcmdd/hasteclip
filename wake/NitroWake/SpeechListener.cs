using System.Globalization;
using System.Speech.AudioFormat;
using System.Speech.Recognition;

namespace NitroWake;

/// <summary>
/// Offline wake-phrase listener using the Windows desktop speech recognizer
/// (System.Speech, SAPI) with a small custom grammar. No cloud, no audio
/// leaves the process, no model training, no GPU: SAPI runs a lightweight
/// grammar pass on the default microphone in shared mode.
/// </summary>
public sealed class SpeechListener : IDisposable
{
    private readonly WakeConfig _config;
    private readonly Action<VoiceCommand, string, float> _onPhrase;
    private readonly Action<string> _onError;
    private SpeechRecognitionEngine? _engine;
    private WaveInStream? _input;
    private int _speechDetected;
    private long? _lastTriggerMs;
    private VoiceCommandKind? _lastKind;
    private int? _lastSecs;
    private DateTime _lastSignalError = DateTime.MinValue;

    public SpeechListener(WakeConfig config, Action<VoiceCommand, string, float> onPhrase, Action<string> onError)
    {
        _config = config;
        _onPhrase = onPhrase;
        _onError = onError;
    }

    public bool Running => _engine != null;

    public static Grammar BuildGrammar(CultureInfo? recognizerCulture = null)
    {
        // Use the installed recognizer's culture so non-en-US Windows still loads it.
        var culture = recognizerCulture ?? CultureInfo.GetCultureInfo("en-US");
        var wake = new Choices("nitro", "nitro clip", "nitroclip");
        var prefix = new Choices("hey", "ok", "okay", "yo", "um", "uh", "so", "and", "please", "just");
        var suffix = new Choices("please", "now", "right now", "thanks", "thank you");
        var timed = new List<string>();
        for (var i = 1; i <= 120; i++)
        {
            var n = i.ToString();
            timed.Add($"clip {n} seconds");
            timed.Add($"clip {n} secs");
            timed.Add($"clip {n}");
            timed.Add($"clip the last {n} seconds");
            timed.Add($"save the last {n} seconds");
        }
        for (var i = 1; i <= 60; i++)
        {
            var w = NumberWords(i);
            timed.Add($"clip {w} seconds");
            timed.Add($"clip the last {w} seconds");
            timed.Add($"save the last {w} seconds");
        }
        timed.Add("clip one hundred seconds");
        timed.Add("clip ninety nine seconds");
        timed.Add("clip one minute");
        timed.Add("clip two minutes");
        timed.Add("clip a minute");
        timed.Add("save one minute");
        timed.Add("save two minutes");
        timed.Add("save the last one minute");
        timed.Add("save the last two minutes");
        var baseCommands = new List<string>
        {
            "clip that", "save that", "save a clip", "save clip", "clip it", "save the clip", "that", "clip this",
            "screenshot that", "screenshot", "screen shot that", "take a screenshot", "take a screen shot", "screen capture",
            "mark that", "mark it", "mark the moment",
            "start clipping", "stop clipping", "start the buffer", "stop the buffer", "start buffer", "stop buffer",
            "turn clipping on", "turn clipping off",
            "start recording", "stop recording", "start a recording", "stop the recording",
            "mute my mic", "unmute my mic", "mute the microphone", "unmute the microphone",
            "mute my microphone", "unmute my microphone", "mute mic", "unmute mic",
        };
        baseCommands.AddRange(timed);
        var commands = new Choices(baseCommands.ToArray());
        var builder = new GrammarBuilder { Culture = culture };
        builder.Append(new GrammarBuilder(prefix), 0, 2);
        builder.Append(wake);
        builder.Append(commands);
        builder.Append(new GrammarBuilder(suffix), 0, 2);
        return new Grammar(builder) { Name = "Nitro voice commands", Enabled = true };
    }

    private static string NumberWords(int n)
    {
        var ones = new[] { "", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen" };
        var tens = new[] { "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety" };
        if (n < 20) return ones[n];
        if (n < 100)
        {
            var t = n / 10; var o = n % 10;
            return o == 0 ? tens[t] : tens[t] + " " + ones[o];
        }
        var rest = n - 100;
        return rest == 0 ? "one hundred" : "one hundred " + NumberWords(rest);
    }

    public void Start()
    {
        if (_engine != null) return;
        var recognizers = SpeechRecognitionEngine.InstalledRecognizers();
        var info = recognizers.FirstOrDefault(r => r.Culture.TwoLetterISOLanguageName.Equals("en", StringComparison.OrdinalIgnoreCase))
                   ?? recognizers.FirstOrDefault();
        if (info == null)
        {
            throw new InvalidOperationException("No Windows speech recognizer is installed (add English speech in Windows Settings)");
        }
        var engine = new SpeechRecognitionEngine(info);
        try
        {
            engine.LoadGrammar(BuildGrammar(info.Culture));
            try { engine.UpdateRecognizerSetting("CFGConfidenceRejectionThreshold", 0); } catch { }
            // Also let dictation hear the phrase (phonetic spellings, extra
            // words); our fuzzy matcher only accepts the wake phrase.
            try { engine.LoadGrammar(new DictationGrammar()); } catch { }
            engine.SpeechRecognized += OnSpeechRecognized;
            engine.SpeechRecognitionRejected += OnSpeechRejected;
            engine.SpeechDetected += OnSpeechDetected;
            engine.AudioSignalProblemOccurred += OnSignalProblem;
            try
            {
                _input = new WaveInStream();
                engine.SetInputToAudioStream(_input, new SpeechAudioFormatInfo(WaveInStream.SampleRate, AudioBitsPerSample.Sixteen, AudioChannel.Mono));
                WakeLog.Write($"microphone capture: {_input.DeviceName}");
            }
            catch (Exception micError)
            {
                WakeLog.Write($"custom microphone capture failed ({micError.Message}); using Windows default");
                try { _input?.Dispose(); } catch { }
                _input = null;
                engine.SetInputToDefaultAudioDevice();
            }
            engine.RecognizeAsync(RecognizeMode.Multiple);
            _engine = engine;
            _speechDetected = 0;
            WakeLog.Write($"listening with recognizer {info.Name} ({info.Culture.Name}), min confidence {_config.MinConfidence:0.00}");
        }
        catch
        {
            try { _input?.Dispose(); } catch { }
            _input = null;
            engine.Dispose();
            throw;
        }
    }

    public void Stop()
    {
        var engine = _engine;
        _engine = null;
        if (engine == null) return;
        try
        {
            engine.SpeechRecognized -= OnSpeechRecognized;
            engine.SpeechRecognitionRejected -= OnSpeechRejected;
            engine.SpeechDetected -= OnSpeechDetected;
            engine.AudioSignalProblemOccurred -= OnSignalProblem;
            engine.RecognizeAsyncCancel();
            engine.SetInputToNull();
        }
        catch
        {
            // Already stopping or device gone; disposing below still releases it.
        }
        finally
        {
            engine.Dispose();
            try { _input?.Dispose(); } catch { }
            _input = null;
        }
        WakeLog.Write("listening stopped");
    }

    private void OnSpeechDetected(object? sender, SpeechDetectedEventArgs e)
    {
        if (Interlocked.Exchange(ref _speechDetected, 1) == 0)
        {
            WakeLog.Write("speech detected on microphone");
        }
    }

    private void OnSpeechRecognized(object? sender, SpeechRecognizedEventArgs e) => Consider(e.Result, "recognized");

    private void OnSpeechRejected(object? sender, SpeechRecognitionRejectedEventArgs e) => Consider(e.Result, "rejected");

    private void Consider(RecognitionResult? result, string kind)
    {
        if (_engine == null || result == null) return;
        var text = result.Text ?? "";
        var confidence = result.Confidence;
        var command = PhraseMatcher.TryCommand(text);
        if (command == null) return;
        if (confidence < _config.MinConfidence) return;
        if (PhraseMatcher.IsDestructive(command.Kind))
        {
            if (!_config.AllowDestructive)
            {
                WakeLog.Write($"ignored destructive command (opt-in off): {command.Label()}");
                return;
            }
            // Destructive actions need much higher confidence than saving a clip,
            // and a chime so anyone nearby knows it's about to happen.
            if (confidence < Math.Max(_config.MinConfidence, 0.55)) return;
            try { System.Media.SystemSounds.Asterisk.Play(); } catch { }
        }
        var now = Environment.TickCount64;
        lock (this)
        {
            // Ignore a duplicate recognition of the same command, but let a
            // different command follow immediately.
            if (_lastTriggerMs is long last && now - last < 1500 && _lastKind == command.Kind && _lastSecs == command.Secs) return;
            _lastTriggerMs = now;
            _lastKind = command.Kind;
            _lastSecs = command.Secs;
        }
        WakeLog.Write($"command heard ({kind}, confidence {confidence:0.00}): {text}");
        _onPhrase(command, text, confidence);
    }

    private void OnSignalProblem(object? sender, AudioSignalProblemOccurredEventArgs e)
    {
        // Not fatal (mic unplugged, noise): log at most once a minute.
        if ((DateTime.UtcNow - _lastSignalError).TotalSeconds < 60) return;
        _lastSignalError = DateTime.UtcNow;
        var message = $"microphone signal problem: {e.AudioSignalProblem}";
        WakeLog.Write(message);
        _onError(message);
    }

    public void Dispose() => Stop();
}
