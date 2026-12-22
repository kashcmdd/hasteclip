using System.Runtime.InteropServices;
using System.Text.Json;

namespace NitroWake;

/// <summary>
/// Captures 16 kHz mono 16-bit PCM from the microphone NitroClip is configured
/// to use (read from NitroClip's settings.json) or the Windows default input,
/// using winmm's waveIn API, and exposes it as a blocking Stream for
/// SpeechRecognitionEngine.SetInputToAudioStream. This makes the wake listener
/// follow the same mic as NitroClip instead of whatever Windows happens to
/// have as its default recording device.
/// </summary>
public sealed class WaveInStream : Stream
{
    public const int SampleRate = 16000;
    private const int BufferCount = 4;
    private const int BufferBytes = 3200; // 100 ms at 16 kHz, 16-bit mono
    private const int WAVE_MAPPER = -1;
    private const int CALLBACK_FUNCTION = 0x00030000;
    private const uint WIM_DATA = 0x3C0;

    [StructLayout(LayoutKind.Sequential)]
    private struct WAVEFORMATEX
    {
        public ushort wFormatTag;
        public ushort nChannels;
        public uint nSamplesPerSec;
        public uint nAvgBytesPerSec;
        public ushort nBlockAlign;
        public ushort wBitsPerSample;
        public ushort cbSize;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WAVEHDR
    {
        public IntPtr lpData;
        public uint dwBufferLength;
        public uint dwBytesRecorded;
        public IntPtr dwUser;
        public uint dwFlags;
        public uint dwLoops;
        public IntPtr lpNext;
        public IntPtr reserved;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct WAVEINCAPS
    {
        public ushort wMid;
        public ushort wPid;
        public uint vDriverVersion;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
        public string szPname;
        public uint dwFormats;
        public ushort wChannels;
        public ushort wReserved1;
    }

    private delegate void WaveInProc(IntPtr hwi, uint uMsg, IntPtr dwInstance, IntPtr dwParam1, IntPtr dwParam2);

    [DllImport("winmm.dll")]
    private static extern uint waveInGetNumDevs();
    [DllImport("winmm.dll", CharSet = CharSet.Unicode)]
    private static extern int waveInGetDevCaps(int uDeviceID, ref WAVEINCAPS pwic, int cbwic);
    [DllImport("winmm.dll")]
    private static extern int waveInOpen(out IntPtr phwi, int uDeviceID, ref WAVEFORMATEX pwfx, WaveInProc dwCallback, IntPtr dwInstance, int fdwOpen);
    [DllImport("winmm.dll")]
    private static extern int waveInPrepareHeader(IntPtr hwi, IntPtr pwh, uint cbwh);
    [DllImport("winmm.dll")]
    private static extern int waveInUnprepareHeader(IntPtr hwi, IntPtr pwh, uint cbwh);
    [DllImport("winmm.dll")]
    private static extern int waveInAddBuffer(IntPtr hwi, IntPtr pwh, uint cbwh);
    [DllImport("winmm.dll")]
    private static extern int waveInStart(IntPtr hwi);
    [DllImport("winmm.dll")]
    private static extern int waveInStop(IntPtr hwi);
    [DllImport("winmm.dll")]
    private static extern int waveInReset(IntPtr hwi);
    [DllImport("winmm.dll")]
    private static extern int waveInClose(IntPtr hwi);

    private IntPtr _hwi = IntPtr.Zero;
    private readonly IntPtr[] _headers = new IntPtr[BufferCount];
    private readonly IntPtr[] _buffers = new IntPtr[BufferCount];
    private readonly WaveInProc _callback;
    private readonly object _gate = new();
    private readonly Queue<byte[]> _queue = new();
    private byte[]? _current;
    private int _currentOffset;
    private long _position;
    private volatile bool _disposed;
    private bool _closed;

    public string DeviceName { get; }

    public WaveInStream()
    {
        _callback = OnWaveIn;
        var wanted = SelectedDeviceName();
        var (device, label) = PickDevice(wanted);
        var fmt = new WAVEFORMATEX
        {
            wFormatTag = 1,
            nChannels = 1,
            nSamplesPerSec = SampleRate,
            nAvgBytesPerSec = SampleRate * 2,
            nBlockAlign = 2,
            wBitsPerSample = 16,
            cbSize = 0,
        };
        var r = waveInOpen(out _hwi, device, ref fmt, _callback, IntPtr.Zero, CALLBACK_FUNCTION);
        if (r != 0 && device != WAVE_MAPPER)
        {
            DeviceName = "Windows default input (selected device failed)";
            r = waveInOpen(out _hwi, WAVE_MAPPER, ref fmt, _callback, IntPtr.Zero, CALLBACK_FUNCTION);
        }
        else
        {
            DeviceName = label;
        }
        if (r != 0)
        {
            throw new InvalidOperationException($"couldn't open microphone ''{DeviceName}'' (waveInOpen error {r})");
        }
        var hdrSize = (uint)Marshal.SizeOf<WAVEHDR>();
        for (var i = 0; i < BufferCount; i++)
        {
            _buffers[i] = Marshal.AllocHGlobal(BufferBytes);
            var hdr = new WAVEHDR { lpData = _buffers[i], dwBufferLength = BufferBytes };
            _headers[i] = Marshal.AllocHGlobal((int)hdrSize);
            Marshal.StructureToPtr(hdr, _headers[i], false);
            if (waveInPrepareHeader(_hwi, _headers[i], hdrSize) != 0 || waveInAddBuffer(_hwi, _headers[i], hdrSize) != 0)
            {
                CloseNative();
                throw new InvalidOperationException("couldn't queue microphone buffers");
            }
        }
        if (waveInStart(_hwi) != 0)
        {
            CloseNative();
            throw new InvalidOperationException("couldn't start microphone capture");
        }
        WakeLog.Write($"wavein started: {DeviceName}");
    }

    private static string? SelectedDeviceName()
    {
        try
        {
            var path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "nitroclip", "settings.json");
            if (!File.Exists(path))
                path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "hasteclip", "settings.json");
            if (!File.Exists(path)) return null;
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            if (!doc.RootElement.TryGetProperty("audio_sources", out var arr) || arr.ValueKind != JsonValueKind.Array) return null;
            foreach (var s in arr.EnumerateArray())
            {
                if (s.TryGetProperty("enabled", out var en) && en.ValueKind == JsonValueKind.False) continue;
                if (!s.TryGetProperty("kind", out var kind) || kind.ValueKind != JsonValueKind.Object) continue;
                if (!kind.TryGetProperty("type", out var type) || !string.Equals(type.GetString(), "microphone", StringComparison.OrdinalIgnoreCase)) continue;
                if (kind.TryGetProperty("device", out var dev))
                {
                    var name = dev.GetString();
                    if (!string.IsNullOrWhiteSpace(name) && !string.Equals(name, "default", StringComparison.OrdinalIgnoreCase)) return name.Trim();
                }
            }
        }
        catch
        {
            // No readable settings: fall back to the Windows default input.
        }
        return null;
    }

    private static string Core(string s)
    {
        var lower = s.ToLowerInvariant();
        var open = lower.IndexOf('(');
        var close = lower.LastIndexOf(')');
        if (open >= 0 && close > open) lower = (lower[..open] + " " + lower[(close + 1)..]).Trim();
        foreach (var word in new[] { "microphone", "headset", "usb", "audio", "device", "(2-", "high definition" })
            lower = lower.Replace(word, " ", StringComparison.Ordinal);
        return string.Join(' ', lower.Split(' ', StringSplitOptions.RemoveEmptyEntries));
    }

    private static (int Id, string Label) PickDevice(string? wanted)
    {
        var count = (int)Math.Min(waveInGetNumDevs(), 64u);
        var names = new List<(int Id, string Name)>();
        for (var i = 0; i < count; i++)
        {
            var caps = new WAVEINCAPS { szPname = "" };
            if (waveInGetDevCaps(i, ref caps, Marshal.SizeOf<WAVEINCAPS>()) == 0 && !string.IsNullOrWhiteSpace(caps.szPname))
            {
                names.Add((i, caps.szPname.Trim()));
            }
        }
        if (!string.IsNullOrWhiteSpace(wanted))
        {
            var exact = names.FirstOrDefault(x => string.Equals(x.Name, wanted, StringComparison.OrdinalIgnoreCase));
            if (exact.Name != null) return (exact.Id, exact.Name);
            var partial = names.FirstOrDefault(x =>
                x.Name.Contains(wanted, StringComparison.OrdinalIgnoreCase)
                || wanted.Contains(x.Name, StringComparison.OrdinalIgnoreCase));
            if (partial.Name != null) return (partial.Id, partial.Name);
            var wc = Core(wanted);
            if (wc.Length > 0)
            {
                var fuzzy = names.FirstOrDefault(x =>
                {
                    var c = Core(x.Name);
                    return c.Length > 0 && (c.Contains(wc, StringComparison.OrdinalIgnoreCase) || wc.Contains(c, StringComparison.OrdinalIgnoreCase));
                });
                if (fuzzy.Name != null) return (fuzzy.Id, fuzzy.Name);
            }
        }
        return (WAVE_MAPPER, "Windows default input");
    }

    private int _callbackSeen;
    private int _addErrSeen;
    private int _readSeen;
    private void OnWaveIn(IntPtr hwi, uint msg, IntPtr instance, IntPtr param1, IntPtr param2)
    {
        if (msg != WIM_DATA || param1 == IntPtr.Zero) return;
        try
        {
            var hdr = Marshal.PtrToStructure<WAVEHDR>(param1);
            if (hdr.dwBytesRecorded > 0 && hdr.lpData != IntPtr.Zero)
            {
                var bytes = new byte[hdr.dwBytesRecorded];
                Marshal.Copy(hdr.lpData, bytes, 0, bytes.Length);
                // Raw waveIn capture bypasses Windows' AGC; apply a gentle 3x
                // soft-limited gain so quiet speech isn't reported TooSoft.
                var peak = 0;
                for (var i = 0; i + 1 < bytes.Length; i += 2)
                {
                    short sample = (short)(bytes[i] | (bytes[i + 1] << 8));
                    if (Math.Abs((int)sample) > peak) peak = Math.Abs((int)sample);
                    var y = Math.Tanh(sample / 32768.0 * 3.0);
                    var outSample = (short)Math.Round(y * 32767.0);
                    bytes[i] = (byte)(outSample & 0xff);
                    bytes[i + 1] = (byte)((outSample >> 8) & 0xff);
                }
                if (Interlocked.Increment(ref _callbackSeen) <= 3)
                    WakeLog.Write($"wavein buffer {_callbackSeen}: {hdr.dwBytesRecorded} bytes, peak {peak}");
                lock (_gate)
                {
                    if (!_disposed)
                    {
                        _queue.Enqueue(bytes);
                        Monitor.PulseAll(_gate);
                    }
                }
            }
            if (!_disposed)
            {
                var rc = waveInAddBuffer(hwi, param1, (uint)Marshal.SizeOf<WAVEHDR>());
                if (rc != 0 && Interlocked.Increment(ref _addErrSeen) <= 3)
                    WakeLog.Write($"wavein add buffer failed: {rc}");
            }
        }
        catch
        {
            // Keep the capture callback quiet; dispose/stop will tear it down.
        }
    }

    public override int Read(byte[] buffer, int offset, int count)
    {
        if (count <= 0) return 0;
        if (Interlocked.Increment(ref _readSeen) <= 5)
            WakeLog.Write($"wavein read {_readSeen}: asked {count} bytes");
        var total = 0;
        lock (_gate)
        {
            while (total < count && !_disposed)
            {
                while (_current == null || _currentOffset >= _current.Length)
                {
                    if (_queue.Count > 0)
                    {
                        _current = _queue.Dequeue();
                        _currentOffset = 0;
                        break;
                    }
                    Monitor.Wait(_gate, 500);
                    if (_disposed) break;
                }
                if (_disposed) break;
                if (_current == null || _currentOffset >= _current.Length) continue;
                var n = Math.Min(count - total, _current.Length - _currentOffset);
                Buffer.BlockCopy(_current, _currentOffset, buffer, offset + total, n);
                if (Interlocked.Read(ref _position) == 0)
                    WakeLog.Write($"wavein first read returned {n} bytes");
                _currentOffset += n;
                _position += n;
                total += n;
            }
        }
        return total;
    }

    public override bool CanRead => true;
    // System.Speech's SpStreamWrapper ctor reads stream.Length and every Read
    // reads/sets stream.Position; a live stream has no end, so report an
    // effectively unbounded length and a growing position instead of throwing.
    public override bool CanSeek => true;
    public override bool CanWrite => false;
    public override long Length => long.MaxValue;
    public override long Position
    {
        get => Interlocked.Read(ref _position);
        set
        {
            if (value != Interlocked.Read(ref _position)) throw new NotSupportedException();
        }
    }
    public override void Flush() { }
    public override long Seek(long offset, SeekOrigin origin)
    {
        var target = origin switch
        {
            SeekOrigin.Begin => offset,
            SeekOrigin.Current => Position + offset,
            SeekOrigin.End => Length + offset,
            _ => throw new ArgumentException("bad SeekOrigin", nameof(origin)),
        };
        if (target != Position) throw new NotSupportedException();
        return target;
    }
    public override void SetLength(long value) => throw new NotSupportedException();
    public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();

    private void CloseNative()
    {
        if (_closed) return;
        _closed = true;
        var hwi = _hwi;
        _hwi = IntPtr.Zero;
        if (hwi != IntPtr.Zero)
        {
            try { waveInStop(hwi); } catch { }
            try { waveInReset(hwi); } catch { }
            var hdrSize = (uint)Marshal.SizeOf<WAVEHDR>();
            for (var i = 0; i < BufferCount; i++)
            {
                if (_headers[i] != IntPtr.Zero)
                {
                    try { waveInUnprepareHeader(hwi, _headers[i], hdrSize); } catch { }
                    Marshal.FreeHGlobal(_headers[i]);
                    _headers[i] = IntPtr.Zero;
                }
                if (_buffers[i] != IntPtr.Zero)
                {
                    Marshal.FreeHGlobal(_buffers[i]);
                    _buffers[i] = IntPtr.Zero;
                }
            }
            try { waveInClose(hwi); } catch { }
        }
    }

    protected override void Dispose(bool disposing)
    {
        if (!_disposed)
        {
            _disposed = true;
            lock (_gate) Monitor.PulseAll(_gate);
            CloseNative();
        }
        base.Dispose(disposing);
    }
}
