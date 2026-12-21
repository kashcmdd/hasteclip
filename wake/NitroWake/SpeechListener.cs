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
    private readonly Action<string, float> _onPhrase;
    private readonly Action<string> _onError;
    private SpeechRecognitionEngine? _engine;
    private WaveInStream? _input;
    private int _speechDetected;
    private long? _lastTriggerMs;
    private DateTime _lastSignalError = DateTime.MinValue;

    public SpeechListener(WakeConfig config, Action<string, float> onPhrase, Action<string> onError)
    {
        _config = config;
        _onPhrase = onPhrase;
        _onError = onError;
    }

    public bool Running => _engine != null;

    public static Grammar BuildGrammar()
    {
        var culture = CultureInfo.GetCultureInfo("en-US");
        var wake = new Choices("jarvis", "jervis", "jarvus", "jarves", "javis");
        var command = new Choices(
            "give me a", "give me the", "give me my", "give me",
            "gimme a", "gimme the", "gimme",
            "give a", "give the",
            "bring me a", "bring me the", "bring me",
            "get me a", "get me the", "get me",
            "gave me a", "gave me the", "gave me",
            "send me a", "send me", "grab me a", "grab me");
        var obj = new Choices("blumbkin", "blumkin", "blumpkin", "blunkin", "blum kin", "blumb kin", "blump kin",
            "pumpkin", "bumpkin", "pump kin", "bump kin", "plumpkin", "plumkin");
        var prefix = new Choices("hey", "ok", "okay", "yo", "um", "uh", "so", "and", "please", "just");
        var suffix = new Choices("please", "now", "right now", "thanks", "thank you");

        var builder = new GrammarBuilder { Culture = culture };
        // Optional short prefix/suffix speech; repeats allow "um hey" / "right now".
        builder.Append(new GrammarBuilder(prefix), 0, 2);
        builder.Append(wake);
        builder.Append(command);
        builder.Append(obj);
        builder.Append(new GrammarBuilder(suffix), 0, 2);
        var grammar = new Grammar(builder) { Name = "Nitro Wake phrase", Enabled = true };
        return grammar;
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
            engine.LoadGrammar(BuildGrammar());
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
        var norm = PhraseMatcher.Normalize(text);
        if (norm.Contains("jarvis") || norm.Contains("jervis") || norm.Contains("blum") || norm.Contains("blump") || norm.Contains("blunk") || norm.Contains("plum") || norm.Contains("pump"))
        {
            WakeLog.Write($"candidate ({kind}, {confidence:0.00}): {text}");
        }
        if (!PhraseMatcher.IsWakePhrase(text)) return;
        if (confidence < _config.MinConfidence) return;
        var now = Environment.TickCount64;
        lock (this)
        {
            if (_lastTriggerMs is long last && now - last < 2500) return;
            _lastTriggerMs = now;
        }
        WakeLog.Write($"wake phrase heard ({kind}, confidence {confidence:0.00}): {text}");
        _onPhrase(text, confidence);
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
