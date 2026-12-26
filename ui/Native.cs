// Native C ABI bridge to xm6_core.dll and minimal Win32 windowing helpers.
// Keep this file free of WinRT/WinUI references so headless --background startup never loads WinUI.
// Bridge and panel framing helpers adapted from Sonago (MIT License). See NOTICE.

using System.Runtime.InteropServices;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace HeadphoneControl;

internal static class Native
{
    private const string Library = "xm6_core.dll";

    internal static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        PropertyNameCaseInsensitive = true
    };

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    internal delegate void Wake();

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl, EntryPoint = "xm6_start")]
    private static extern nint StartCore(Wake wake);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl, EntryPoint = "xm6_set_wake")]
    private static extern nint SetWakeCore(Wake? wake);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl, EntryPoint = "xm6_invoke")]
    private static extern nint InvokeCore([MarshalAs(UnmanagedType.LPUTF8Str)] string command);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl, EntryPoint = "xm6_free")]
    private static extern void Free(nint reply);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl, EntryPoint = "xm6_stop")]
    internal static extern void Stop();

    [DllImport("kernel32.dll", ExactSpelling = true)]
    internal static extern uint GetCurrentThreadId();

    [DllImport("kernel32.dll", ExactSpelling = true)]
    private static extern nint GetCurrentProcess();

    [DllImport("kernel32.dll", ExactSpelling = true)]
    private static extern bool SetProcessWorkingSetSize(nint process, nint minSize, nint maxSize);

    internal static void TrimWorkingSet() => SetProcessWorkingSetSize(GetCurrentProcess(), -1, -1);

    [StructLayout(LayoutKind.Sequential)]
    internal struct Msg
    {
        public nint Hwnd;
        public uint Message;
        public nuint WParam;
        public nint LParam;
        public uint Time;
        public int PtX;
        public int PtY;
    }

    [DllImport("user32.dll", ExactSpelling = true)]
    internal static extern bool PostThreadMessageW(uint threadId, uint msg, nuint wParam, nint lParam);

    [DllImport("user32.dll", ExactSpelling = true)]
    internal static extern int GetMessageW(out Msg msg, nint hwnd, uint filterMin, uint filterMax);

    [DllImport("user32.dll", ExactSpelling = true)]
    internal static extern bool TranslateMessage(in Msg msg);

    [DllImport("user32.dll", ExactSpelling = true)]
    internal static extern nint DispatchMessageW(in Msg msg);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int MessageBoxW(nint owner, string message, string caption, uint style);

    [DllImport("user32.dll", ExactSpelling = true)]
    internal static extern uint GetDpiForWindow(nint window);

    [DllImport("gdi32.dll", ExactSpelling = true)]
    private static extern nint CreateRectRgn(int left, int top, int right, int bottom);

    [DllImport("gdi32.dll", ExactSpelling = true)]
    private static extern bool DeleteObject(nint handle);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern int SetWindowRgn(nint window, nint region, bool redraw);

    internal static void ClipPanel(nint window, int left, int top, int right, int bottom)
    {
        var region = CreateRectRgn(left, top, right, bottom);
        if (region == 0)
            return;
        if (SetWindowRgn(window, region, true) == 0)
            DeleteObject(region);
    }

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern nint GetForegroundWindow();

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern nint GetAncestor(nint window, uint flags);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern bool SetForegroundWindow(nint window);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern bool IsIconic(nint window);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern bool ShowWindow(nint window, int command);

    internal static bool OwnsForegroundWindow(nint window)
    {
        const uint rootOwner = 3;
        return GetAncestor(GetForegroundWindow(), rootOwner) == window;
    }

    internal static void BringToFront(nint window)
    {
        const int swRestore = 9;
        if (IsIconic(window))
            ShowWindow(window, swRestore);
        SetForegroundWindow(window);
    }

    [DllImport("dwmapi.dll", ExactSpelling = true)]
    private static extern int DwmSetWindowAttribute(nint window, uint attribute, in int value, uint size);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern int GetWindowLongW(nint window, int index);

    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern int SetWindowLongW(nint window, int index, int value);

    internal static void ConfigurePanelFrame(nint window)
    {
        const int windowStyle = -16;
        const int popup = unchecked((int)0x80000000);
        SetWindowLongW(window, windowStyle, GetWindowLongW(window, windowStyle) | popup);
        const uint cornerPreference = 33;
        const int doNotRound = 1; // WinUI/CompactBackdrop draws the rounded surface.
        _ = DwmSetWindowAttribute(window, cornerPreference, doNotRound, sizeof(int));
        const uint borderColor = 34;
        const int noBorder = -2; // DWMWA_COLOR_NONE
        _ = DwmSetWindowAttribute(window, borderColor, noBorder, sizeof(int));
    }

    internal static void DisableWindowTransitions(nint window)
    {
        const uint transitionsForceDisabled = 3;
        const int disabled = 1;
        _ = DwmSetWindowAttribute(window, transitionsForceDisabled, disabled, sizeof(int));
    }

    internal static void ShowStartupError(string message)
    {
        const uint errorIcon = 0x10;
        MessageBoxW(0, message, "Headphone Control", errorIcon);
    }

    internal static bool Start(Wake wake) => Decode<bool>(StartCore(wake));
    internal static void SetWake(Wake? wake) => Decode<JsonElement>(SetWakeCore(wake));
    internal static T Call<T>(object command) => Decode<T>(InvokeCore(JsonSerializer.Serialize(command, Json)));
    internal static void Run(object command) => Call<JsonElement>(command);

    private static T Decode<T>(nint pointer)
    {
        try
        {
            var text = Marshal.PtrToStringUTF8(pointer)
                ?? throw new InvalidOperationException("Headphone Control core returned no response.");
            var reply = JsonSerializer.Deserialize<Reply>(text, Json)!;
            if (reply.Error is not null)
                throw new InvalidOperationException(reply.Error);
            return reply.Value.Deserialize<T>(Json)!;
        }
        finally
        {
            Free(pointer);
        }
    }

    private sealed record Reply(JsonElement Value, string? Error);
}

internal sealed record DrainResult(string[] Actions, bool StateChanged);
internal sealed record HeadsetDto(ulong Address, string AddressText, bool Connected);
internal sealed record BatteryDto(int Level, int Charging);

internal sealed record NoiseDto(
    string Mode,
    int Level,
    bool Voice,
    bool AutoSupported,
    bool AutoEnabled,
    int AutoSensitivity);

internal sealed record PresetChoiceDto(int Id, string Label);
internal sealed record EqualizerDto(int Preset, int[]? Bands, PresetChoiceDto[] Presets);

internal sealed record PairedDeviceDto(
    string Address,
    int Slot,
    string Name,
    bool Playing,
    int MajorClass,
    bool IsLocal);

internal sealed record MultipointDto(PairedDeviceDto[] Devices, int ConnectedCount, bool SourceSwitch);

internal sealed record PreferencesDto(
    bool CloseToTray,
    bool MinimizeToTray,
    bool Startup,
    ulong? PreferredHeadset,
    string[] Shortcuts,
    int[] LowBattery,
    bool NotificationSound,
    bool FullCharge,
    string Theme);

internal sealed record Snapshot(
    string Connection,
    bool Syncing,
    bool Busy,
    string? Error,
    string Firmware,
    HeadsetDto[] Headsets,
    BatteryDto? Battery,
    NoiseDto? Noise,
    EqualizerDto? Eq,
    MultipointDto? Multipoint,
    Dictionary<string, bool> Switches,
    Dictionary<string, int[]> Settings,
    Dictionary<string, bool> GeneralSettings,
    Dictionary<string, bool> ListeningAvailable,
    bool PowerOff,
    PreferencesDto Preferences)
{
    internal bool IsConnected => Connection == "connected";
    internal bool ActiveControls => IsConnected && !Busy;

    internal string ConnectionLabel => Connection switch
    {
        "searching" => "Finding headphones…",
        "connecting" => "Connecting…",
        "connected" => "Connected",
        "reconnecting" => "Reconnecting…",
        "closing" => "Disconnecting…",
        _ => "Disconnected"
    };

    internal bool TryGetSetting(string key, out int value, out int secondary)
    {
        if (Settings.TryGetValue(key, out var pair) && pair.Length >= 2)
        {
            value = pair[0];
            secondary = pair[1];
            return true;
        }
        value = 0;
        secondary = 0;
        return false;
    }

    internal bool IsListeningAvailable(int kind) =>
        ListeningAvailable.TryGetValue(kind.ToString(), out var available) && available;
}

[JsonConverter(typeof(JsonStringEnumConverter<TaskbarEdge>))]
internal enum TaskbarEdge { Left, Top, Right, Bottom }

internal sealed record WorkArea(int Left, int Top, int Right, int Bottom);

internal sealed record Placement(int X, int Y, int Width, int Height, int Dpi, TaskbarEdge Edge, WorkArea WorkArea)
{
    internal (int X, int Y) Outward => Edge switch
    {
        TaskbarEdge.Left => (-1, 0),
        TaskbarEdge.Top => (0, -1),
        TaskbarEdge.Right => (1, 0),
        _ => (0, 1)
    };
}
