using System.Text.Json;
using Xunit;

namespace HeadphoneControl.Tests;

public sealed class ModelsTests
{
    [Fact]
    public void DeserializesRustCoreSnapshotContract()
    {
        const string json = """
        {
          "connection": "connected",
          "syncing": false,
          "busy": false,
          "error": null,
          "firmware": "3.1.5",
          "headsets": [
            { "address": 123456789, "address_text": "00:11:22:33:44:55", "connected": true }
          ],
          "battery": { "level": 84, "charging": 1 },
          "noise": {
            "mode": "ambient",
            "level": 14,
            "voice": true,
            "auto_supported": true,
            "auto_enabled": false,
            "auto_sensitivity": 1
          },
          "eq": {
            "preset": 160,
            "bands": [-2, -1, 0, 1, 2, 2, 1, 0, -1, -2],
            "presets": [{ "id": 0, "label": "Off" }, { "id": 160, "label": "Custom" }]
          },
          "multipoint": {
            "devices": [
              { "address": "AA:BB:CC:DD:EE:FF", "slot": 1, "name": "Desktop", "playing": true, "major_class": 1, "is_local": true }
            ],
            "connected_count": 1,
            "source_switch": true
          },
          "switches": { "speak_to_chat": true, "dsee": false },
          "settings": { "volume": [18, 0], "playback": [0, 1] },
          "general_settings": { "multipoint": true },
          "listening_available": { "4": true, "9": false },
          "power_off": true,
          "preferences": {
            "close_to_tray": true,
            "minimize_to_tray": false,
            "startup": false,
            "preferred_headset": 123456789,
            "shortcuts": ["Ctrl+Alt+1", "", ""],
            "low_battery": [20, 10, 5],
            "notification_sound": false,
            "full_charge": true,
            "theme": "dark"
          }
        }
        """;

        var snapshot = JsonSerializer.Deserialize<Snapshot>(json, CoreJson.Options);

        Assert.NotNull(snapshot);
        Assert.Equal(ConnectionState.Connected, snapshot.Connection);
        Assert.True(snapshot.IsConnected);
        Assert.True(snapshot.ActiveControls);
        Assert.Equal(NoiseMode.Ambient, snapshot.Noise!.Mode);
        Assert.True(snapshot.TryGetSetting("volume", out int vol, out int sec));
        Assert.Equal(18, vol);
        Assert.Equal(0, sec);
        Assert.True(snapshot.IsListeningAvailable(4));
        Assert.False(snapshot.IsListeningAvailable(9));
    }

    [Fact]
    public void SerializesNoiseModeAsSnakeCaseForRustBridge()
    {
        var json = JsonSerializer.Serialize(new { action = "set_noise_mode", mode = NoiseMode.Cancel }, CoreJson.Options);
        Assert.Equal("""{"action":"set_noise_mode","mode":"cancel"}""", json);
    }

    [Fact]
    public void CoreReplyReturnsValueOrThrowsOnError()
    {
        var ok = new CoreReply(JsonSerializer.SerializeToElement(true, CoreJson.Options), null);
        Assert.True(ok.Read<bool>());

        var err = new CoreReply(JsonSerializer.SerializeToElement<object?>(null, CoreJson.Options), "Bluetooth offline");
        var ex = Assert.Throws<InvalidOperationException>(() => err.Read<bool>());
        Assert.Equal("Bluetooth offline", ex.Message);
    }
}
