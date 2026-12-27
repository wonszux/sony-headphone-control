using System.Text.Json;
using Xunit;

namespace HeadphoneControl.Tests;

public sealed class HeadphoneStateTests
{
    private static PreferencesDto DefaultPrefs(string theme = "system") => new(
        CloseToTray: true,
        MinimizeToTray: false,
        Startup: false,
        PreferredHeadset: null,
        Shortcuts: ["", "", ""],
        LowBattery: [20, 10, 5],
        NotificationSound: false,
        FullCharge: false,
        Theme: theme);

    private static Snapshot MakeSnapshot(
        ConnectionState connection = ConnectionState.Connected,
        NoiseDto? noise = null,
        HeadsetDto[]? headsets = null,
        MultipointDto? multipoint = null,
        PreferencesDto? preferences = null,
        bool busy = false) => new(
            Connection: connection,
            Syncing: false,
            Busy: busy,
            Error: null,
            Firmware: "3.1.5",
            Headsets: headsets ?? [],
            Battery: new BatteryDto(75, 0),
            Noise: noise,
            Eq: null,
            Multipoint: multipoint,
            Switches: new Dictionary<string, bool> { ["speak_to_chat"] = false, ["dsee"] = true },
            Settings: new Dictionary<string, int[]> { ["volume"] = [15, 0], ["playback"] = [0, 1] },
            GeneralSettings: new Dictionary<string, bool> { ["multipoint"] = true },
            ListeningAvailable: new Dictionary<string, bool>(),
            PowerOff: true,
            Preferences: preferences ?? DefaultPrefs());

    [Fact]
    public void AmbientLevelPreviewDebouncesClampsAndSkipsRedundantCommits()
    {
        var sent = new List<string>();
        int scheduled = 0;
        int cancelled = 0;
        var current = MakeSnapshot(noise: new NoiseDto(NoiseMode.Ambient, 10, false, true, false, 0));

        using var state = new HeadphoneState(
            fetchSnapshot: () => current,
            invokeCore: cmd =>
            {
                sent.Add(JsonSerializer.Serialize(cmd, CoreJson.Options));
                return Task.CompletedTask;
            },
            scheduleAmbientCommit: () => scheduled++,
            cancelAmbientCommit: () => cancelled++);

        state.PreviewAmbientLevel(25);
        Assert.Equal(20, state.AmbientSliderValue);
        Assert.Equal("20 / 20", state.AmbientLevelText);
        Assert.Equal(1, scheduled);
        Assert.Empty(sent);

        state.CommitPendingAmbientLevel();
        Assert.Single(sent);
        Assert.Equal("""{"action":"set_ambient_level","level":20}""", sent[0]);
        Assert.True(cancelled >= 1);

        // Second commit with nothing pending is a no-op.
        state.CommitPendingAmbientLevel();
        Assert.Single(sent);
    }

    [Fact]
    public void SyncsPairedHeadsetsAndMultipointDevicesInPlace()
    {
        var current = MakeSnapshot(
            connection: ConnectionState.Offline,
            headsets:
            [
                new HeadsetDto(1, "00:00:00:00:00:01", false),
                new HeadsetDto(2, "00:00:00:00:00:02", true)
            ]);

        using var state = new HeadphoneState(() => current, _ => Task.CompletedTask, () => { }, () => { });

        var firstRef = state.PairedHeadsets[0];
        var secondRef = state.PairedHeadsets[1];

        // Reorder and drop first item; existing second item instance must be preserved.
        current = MakeSnapshot(
            connection: ConnectionState.Offline,
            headsets:
            [
                new HeadsetDto(2, "00:00:00:00:00:02", true),
                new HeadsetDto(3, "00:00:00:00:00:03", false)
            ]);
        state.Apply(current);

        Assert.Equal(2, state.PairedHeadsets.Count);
        Assert.Same(secondRef, state.PairedHeadsets[0]);
        Assert.NotSame(firstRef, state.PairedHeadsets[1]);
        Assert.Equal(3UL, state.PairedHeadsets[1].Address);

        // Multipoint device sync preserves item identity across updates.
        var devA = new PairedDeviceDto("AA:AA:AA:AA:AA:AA", 1, "PC", true, 1, true);
        var devB = new PairedDeviceDto("BB:BB:BB:BB:BB:BB", 2, "Phone", false, 2, false);
        current = MakeSnapshot(multipoint: new MultipointDto([devA, devB], 2, true));
        state.Apply(current);

        var phoneItem = state.MultipointDevices[1];
        Assert.True(phoneItem.ShowSwitchAudio);
        Assert.Equal("Disconnect", phoneItem.LinkActionLabel);

        current = MakeSnapshot(multipoint: new MultipointDto([devB with { Playing = true }, devA with { Playing = false }], 2, true));
        state.Apply(current);

        Assert.Same(phoneItem, state.MultipointDevices[0]);
        Assert.False(phoneItem.ShowSwitchAudio);
        Assert.Equal("Audio source", phoneItem.Description);
    }

    [Fact]
    public async Task SerializesConcurrentPreferenceUpdatesWithoutLostWrites()
    {
        var current = MakeSnapshot(preferences: DefaultPrefs());
        var firstEntered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var allowFirstToFinish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int callCount = 0;

        using var state = new HeadphoneState(
            fetchSnapshot: () => current,
            invokeCore: async cmd =>
            {
                int call = Interlocked.Increment(ref callCount);
                var json = JsonSerializer.SerializeToElement(cmd, CoreJson.Options);
                var updated = json.GetProperty("preferences").Deserialize<PreferencesDto>(CoreJson.Options)!;
                if (call == 1)
                {
                    firstEntered.TrySetResult();
                    await allowFirstToFinish.Task;
                }
                current = current with { Preferences = updated };
            },
            scheduleAmbientCommit: () => { },
            cancelAmbientCommit: () => { });

        var first = state.UpdatePreferencesAsync(p => p with { Theme = "dark" });
        await firstEntered.Task.WaitAsync(TimeSpan.FromSeconds(5));

        var second = state.UpdatePreferencesAsync(p => p with { Startup = true });
        allowFirstToFinish.TrySetResult();

        Assert.Null(await first.WaitAsync(TimeSpan.FromSeconds(5)));
        Assert.Null(await second.WaitAsync(TimeSpan.FromSeconds(5)));

        Assert.Equal("dark", current.Preferences.Theme);
        Assert.True(current.Preferences.Startup);
        Assert.Equal("dark", state.Theme);
    }

    [Fact]
    public async Task DisposedStateIgnoresLateCommandCompletion()
    {
        var current = MakeSnapshot(noise: new NoiseDto(NoiseMode.Cancel, 10, false, false, false, 0));
        var gate = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int refreshes = 0;

        var state = new HeadphoneState(
            fetchSnapshot: () =>
            {
                refreshes++;
                return current;
            },
            invokeCore: _ => gate.Task,
            scheduleAmbientCommit: () => { },
            cancelAmbientCommit: () => { });

        Assert.Equal(1, refreshes);
        state.SetNoiseMode(NoiseMode.Ambient);
        state.Dispose();
        gate.TrySetResult();
        await Task.Delay(25);

        Assert.Equal(1, refreshes);
    }

    [Fact]
    public void SkipsNoOpNoiseModeCommand()
    {
        var sent = new List<string>();
        var current = MakeSnapshot(noise: new NoiseDto(NoiseMode.Cancel, 10, false, false, false, 0));

        using var state = new HeadphoneState(
            () => current,
            cmd =>
            {
                sent.Add(JsonSerializer.Serialize(cmd, CoreJson.Options));
                return Task.CompletedTask;
            },
            () => { },
            () => { });

        state.SetNoiseMode(NoiseMode.Cancel);
        Assert.Empty(sent);

        state.SetNoiseMode(NoiseMode.Off);
        Assert.Single(sent);
        Assert.Equal("""{"action":"set_noise_mode","mode":"off"}""", sent[0]);
    }
}
