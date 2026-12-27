// Typed DTOs and shared JSON serialization options for the core/UI contract.
// Kept free of WinRT/WinUI references so the persistent tray process never loads WinUI.

using System.Globalization;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace HeadphoneControl;

internal static class CoreJson
{
    internal static readonly JsonSerializerOptions Options = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        PropertyNameCaseInsensitive = true
    };
}

internal sealed class SnakeCaseEnumConverter<T>() : JsonStringEnumConverter<T>(JsonNamingPolicy.SnakeCaseLower)
    where T : struct, Enum;

[JsonConverter(typeof(SnakeCaseEnumConverter<ConnectionState>))]
public enum ConnectionState
{
    Searching,
    Offline,
    Connecting,
    Connected,
    Reconnecting,
    Closing
}

[JsonConverter(typeof(SnakeCaseEnumConverter<NoiseMode>))]
public enum NoiseMode
{
    Cancel,
    Ambient,
    Off
}

[JsonConverter(typeof(SnakeCaseEnumConverter<TaskbarEdge>))]
internal enum TaskbarEdge
{
    Left,
    Top,
    Right,
    Bottom
}

internal sealed record CoreReply(JsonElement Value, string? Error)
{
    internal T Read<T>() => Error is null
        ? Value.Deserialize<T>(CoreJson.Options)!
        : throw new InvalidOperationException(Error);
}

internal sealed record DrainResult(string[] Actions, bool StateChanged);
internal sealed record HeadsetDto(ulong Address, string AddressText, bool Connected);
internal sealed record BatteryDto(int Level, int Charging);

internal sealed record NoiseDto(
    NoiseMode Mode,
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
    ConnectionState Connection,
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
    internal bool IsConnected => Connection == ConnectionState.Connected;
    internal bool ActiveControls => IsConnected && !Busy;

    internal string ConnectionLabel => Connection switch
    {
        ConnectionState.Searching => "Finding headphones…",
        ConnectionState.Connecting => "Connecting…",
        ConnectionState.Connected => "Connected",
        ConnectionState.Reconnecting => "Reconnecting…",
        ConnectionState.Closing => "Disconnecting…",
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
        ListeningAvailable.TryGetValue(kind.ToString(CultureInfo.InvariantCulture), out var available) && available;
}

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
