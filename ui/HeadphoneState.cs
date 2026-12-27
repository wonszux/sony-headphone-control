// Observable single-source-of-truth state and typed command facade over xm6_core.dll.
// Kept free of Microsoft.UI.Xaml.* types so state logic stays clean and unit-testable.

using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Runtime.CompilerServices;

namespace HeadphoneControl;

public enum ConnectionStatusKind
{
    Offline,
    Busy,
    Connected
}

public abstract class ObservableBase : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    protected bool SetProperty<T>(ref T field, T value, [CallerMemberName] string? propertyName = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
            return false;

        field = value;
        OnPropertyChanged(propertyName);
        return true;
    }

    protected void OnPropertyChanged([CallerMemberName] string? propertyName = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));
}

public sealed class HeadsetItem : ObservableBase
{
    public ulong Address { get; init; }
    public string Name { get; init; } = "WH-1000XM6";

    public string Description { get; internal set => SetProperty(ref field, value); } = "";
    public bool CanConnect { get; internal set => SetProperty(ref field, value); }
}

public sealed class MultipointDeviceItem : ObservableBase
{
    public string Address { get; init; } = "";

    public string Name { get; internal set => SetProperty(ref field, value); } = "";
    public string Description { get; internal set => SetProperty(ref field, value); } = "";
    public string Glyph { get; internal set => SetProperty(ref field, value); } = "\uE702";
    public bool ShowSwitchAudio { get; internal set => SetProperty(ref field, value); }
    public bool CanSwitchAudio { get; internal set => SetProperty(ref field, value); }
    public bool ShowLinkAction { get; internal set => SetProperty(ref field, value); }
    public string LinkActionLabel { get; internal set => SetProperty(ref field, value); } = "";
    public bool CanLinkAction { get; internal set => SetProperty(ref field, value); }
    public string LinkOperation { get; internal set => SetProperty(ref field, value); } = "";
}

public sealed class HeadphoneState : ObservableBase, IDisposable
{
    private readonly Func<object, Task> invokeCore;
    private readonly Func<Snapshot> fetchSnapshot;
    private readonly Action scheduleAmbientCommit;
    private readonly Action cancelAmbientCommit;
    private readonly Action<Exception>? onUnexpectedError;

    private Snapshot snapshot;
    private Task preferenceGate = Task.CompletedTask;
    private string? localError;
    private int? pendingAmbientLevel;
    private bool isPaused = true;
    private int currentVolume;
    private int autoPowerFallback;
    private bool disposed;

    public ObservableCollection<HeadsetItem> PairedHeadsets { get; } = [];
    public ObservableCollection<MultipointDeviceItem> MultipointDevices { get; } = [];

    internal event Action<Snapshot>? SnapshotApplied;

    internal HeadphoneState(
        Func<Snapshot> fetchSnapshot,
        Func<object, Task> invokeCore,
        Action scheduleAmbientCommit,
        Action cancelAmbientCommit,
        Action<Exception>? onUnexpectedError = null)
    {
        this.fetchSnapshot = fetchSnapshot;
        this.invokeCore = invokeCore;
        this.scheduleAmbientCommit = scheduleAmbientCommit;
        this.cancelAmbientCommit = cancelAmbientCommit;
        this.onUnexpectedError = onUnexpectedError;
        snapshot = fetchSnapshot();
        Apply(snapshot);
    }

    internal Snapshot CurrentSnapshot => snapshot;
    internal PreferencesDto Preferences => snapshot.Preferences;

    public string ConnectionLabel { get; private set => SetProperty(ref field, value); } = "Disconnected";
    public ConnectionStatusKind StatusKind { get; private set => SetProperty(ref field, value); } = ConnectionStatusKind.Offline;
    public bool IsConnected { get; private set => SetProperty(ref field, value); }
    public bool IsOffline { get; private set => SetProperty(ref field, value); } = true;
    public bool ActiveControls { get; private set => SetProperty(ref field, value); }
    public bool HasFirmware { get; private set => SetProperty(ref field, value); }
    public string FirmwareLabel { get; private set => SetProperty(ref field, value); } = "";
    public bool HasBattery { get; private set => SetProperty(ref field, value); }
    public string BatteryGlyph { get; private set => SetProperty(ref field, value); } = "\uE83F";
    public string BatteryPercentText { get; private set => SetProperty(ref field, value); } = "";
    public bool IsCharging { get; private set => SetProperty(ref field, value); }
    public bool CanDisconnect { get; private set => SetProperty(ref field, value); }
    public string DisconnectLabel { get; private set => SetProperty(ref field, value); } = "Disconnect";
    public string TrayConnectionLabel { get; private set => SetProperty(ref field, value); } = "Connect";
    public string TrayConnectionGlyph { get; private set => SetProperty(ref field, value); } = "\uE702";
    public bool TrayConnectionEnabled { get; private set => SetProperty(ref field, value); }
    public string ErrorMessage { get; private set => SetProperty(ref field, value); } = "";
    public bool HasError { get; private set => SetProperty(ref field, value); }
    public string Theme { get; private set => SetProperty(ref field, value); } = "system";

    // Offline section
    public string OfflineHint { get; private set => SetProperty(ref field, value); } = "";
    public string MainOfflineDescription { get; private set => SetProperty(ref field, value); } = "";
    public bool HasHeadsets { get; private set => SetProperty(ref field, value); }
    public bool ConnectButtonEnabled { get; private set => SetProperty(ref field, value); }
    public bool ScanButtonEnabled { get; private set => SetProperty(ref field, value); } = true;

    // Noise control
    public bool HasNoise { get; private set => SetProperty(ref field, value); }
    public bool ShowNoiseUnavailable { get; private set => SetProperty(ref field, value); }
    public string NoiseUnavailableText { get; private set => SetProperty(ref field, value); } = "";
    public int NoiseModeIndex { get; private set => SetProperty(ref field, value); } = -1;
    public bool CanChangeNoise { get; private set => SetProperty(ref field, value); }
    public bool IsAncSelected { get; private set => SetProperty(ref field, value); }
    public bool IsAmbientSelected { get; private set => SetProperty(ref field, value); }
    public bool IsOffSelected { get; private set => SetProperty(ref field, value); }
    public bool IsAmbientMode { get; private set => SetProperty(ref field, value); }
    public bool ShowAmbientSlider { get; private set => SetProperty(ref field, value); }
    public double AmbientSliderValue { get; private set => SetProperty(ref field, value); } = 1;
    public string AmbientLevelText { get; private set => SetProperty(ref field, value); } = "1 / 20";
    public bool FocusVoice { get; private set => SetProperty(ref field, value); }
    public bool ShowAutoAmbient { get; private set => SetProperty(ref field, value); }
    public bool AutoAmbient { get; private set => SetProperty(ref field, value); }
    public bool ShowAutoSensitivity { get; private set => SetProperty(ref field, value); }
    public int AutoSensitivityIndex { get; private set => SetProperty(ref field, value); }

    // Quick settings & playback
    public bool HasSpeakToChat { get; private set => SetProperty(ref field, value); }
    public bool SpeakToChat { get; private set => SetProperty(ref field, value); }
    public bool HasDsee { get; private set => SetProperty(ref field, value); }
    public bool Dsee { get; private set => SetProperty(ref field, value); }
    public bool HasQuickSettings { get; private set => SetProperty(ref field, value); }
    public bool HasFlyoutQuickToggles { get; private set => SetProperty(ref field, value); }
    public bool HasPlaybackSection { get; private set => SetProperty(ref field, value); }
    public bool HasTransportControls { get; private set => SetProperty(ref field, value); }
    public bool CanTransport { get; private set => SetProperty(ref field, value); }
    public string PlayPauseGlyph { get; private set => SetProperty(ref field, value); } = "\uE768";
    public string PlayPauseTooltip { get; private set => SetProperty(ref field, value); } = "Play";
    public bool HasVolumeControls { get; private set => SetProperty(ref field, value); }
    public string VolumeText { get; private set => SetProperty(ref field, value); } = "0 / 30";
    public bool CanVolumeDown { get; private set => SetProperty(ref field, value); }
    public bool CanVolumeUp { get; private set => SetProperty(ref field, value); }

    // Sound / EQ / Effects
    public bool HasEq { get; private set => SetProperty(ref field, value); }
    public bool ShowEqUnavailable { get; private set => SetProperty(ref field, value); }
    public string EqUnavailableText { get; private set => SetProperty(ref field, value); } = "";
    public bool HasEffectsSection { get; private set => SetProperty(ref field, value); }
    public bool HasSpeakDetails { get; private set => SetProperty(ref field, value); }
    public int SpeakSensitivityIndex { get; private set => SetProperty(ref field, value); }
    public int SpeakResumeIndex { get; private set => SetProperty(ref field, value); }
    public bool HasSpatialUpmix { get; private set => SetProperty(ref field, value); }
    public int SpatialUpmixIndex { get; private set => SetProperty(ref field, value); }
    public bool HasCinema { get; private set => SetProperty(ref field, value); }
    public bool CinemaOn { get; private set => SetProperty(ref field, value); }
    public bool CinemaEnabled { get; private set => SetProperty(ref field, value); }
    public string CinemaDescription { get; private set => SetProperty(ref field, value); } = "Spatial sound for movies";
    public bool HasBackgroundMusic { get; private set => SetProperty(ref field, value); }
    public bool BackgroundMusicOn { get; private set => SetProperty(ref field, value); }
    public bool BackgroundMusicEnabled { get; private set => SetProperty(ref field, value); }
    public string BackgroundMusicDescription { get; private set => SetProperty(ref field, value); } = "Make audio sound like it’s playing around you";
    public bool ShowBackgroundRoom { get; private set => SetProperty(ref field, value); }
    public int BackgroundRoomIndex { get; private set => SetProperty(ref field, value); }

    // Devices & Headphone settings
    public string MultipointSummary { get; private set => SetProperty(ref field, value); } = "";
    public bool ShowMultipointUnavailable { get; private set => SetProperty(ref field, value); }
    public string MultipointUnavailableText { get; private set => SetProperty(ref field, value); } = "";
    public bool HasHeadphoneSettings { get; private set => SetProperty(ref field, value); }
    public bool HasMultipointToggle { get; private set => SetProperty(ref field, value); }
    public bool MultipointEnabled { get; private set => SetProperty(ref field, value); }
    public bool HasTouchPanel { get; private set => SetProperty(ref field, value); }
    public bool TouchPanelEnabled { get; private set => SetProperty(ref field, value); }
    public bool HasSidetone { get; private set => SetProperty(ref field, value); }
    public bool SidetoneEnabled { get; private set => SetProperty(ref field, value); }
    public bool HasWearPause { get; private set => SetProperty(ref field, value); }
    public bool WearPauseEnabled { get; private set => SetProperty(ref field, value); }
    public bool HasHeadGestures { get; private set => SetProperty(ref field, value); }
    public bool HeadGesturesEnabled { get; private set => SetProperty(ref field, value); }
    public bool HasAutoPower { get; private set => SetProperty(ref field, value); }
    public int AutoPowerValue { get; private set => SetProperty(ref field, value); }
    public bool HasNoiseButton { get; private set => SetProperty(ref field, value); }
    public int NoiseButtonValue { get; private set => SetProperty(ref field, value); }
    public bool HasGuidanceVolume { get; private set => SetProperty(ref field, value); }
    public int GuidanceVolumeValue { get; private set => SetProperty(ref field, value); }
    public bool HasCodec { get; private set => SetProperty(ref field, value); }
    public string CodecLabel { get; private set => SetProperty(ref field, value); } = "";
    public bool HasPowerOff { get; private set => SetProperty(ref field, value); }

    public void Dispose()
    {
        if (disposed)
            return;

        disposed = true;
        CancelPendingAmbient();
    }

    internal void Refresh()
    {
        if (!disposed)
            Apply(fetchSnapshot());
    }

    internal void Apply(Snapshot state)
    {
        if (disposed)
            return;

        snapshot = state;
        bool connected = state.IsConnected;
        bool active = state.ActiveControls;

        ConnectionLabel = state.ConnectionLabel;
        StatusKind = connected
            ? ConnectionStatusKind.Connected
            : state.Connection is ConnectionState.Connecting or ConnectionState.Reconnecting or ConnectionState.Searching
                ? ConnectionStatusKind.Busy
                : ConnectionStatusKind.Offline;
        IsConnected = connected;
        IsOffline = !connected;
        ActiveControls = active;

        bool firmwareVisible = connected && !string.IsNullOrWhiteSpace(state.Firmware);
        HasFirmware = firmwareVisible;
        FirmwareLabel = firmwareVisible ? $"Firmware {state.Firmware}" : "";

        if (state.Battery is { } battery)
        {
            HasBattery = true;
            BatteryGlyph = FormatBatteryGlyph(battery);
            BatteryPercentText = $"{battery.Level}%";
            IsCharging = battery.Charging == 1;
        }
        else
        {
            HasBattery = false;
            BatteryPercentText = "";
            IsCharging = false;
        }

        bool disconnectable = state.Connection is ConnectionState.Connected or ConnectionState.Connecting or ConnectionState.Reconnecting;
        CanDisconnect = disconnectable;
        DisconnectLabel = connected ? "Disconnect" : "Cancel";
        if (disconnectable)
        {
            TrayConnectionLabel = connected ? "Disconnect" : "Cancel connection";
            TrayConnectionGlyph = "\uE711";
            TrayConnectionEnabled = true;
        }
        else
        {
            TrayConnectionLabel = "Connect";
            TrayConnectionGlyph = "\uE702";
            TrayConnectionEnabled = state.Headsets.Length > 0 && state.Connection == ConnectionState.Offline;
        }

        string effectiveError = state.Error ?? localError ?? "";
        ErrorMessage = effectiveError;
        HasError = effectiveError.Length > 0;
        Theme = string.IsNullOrEmpty(state.Preferences.Theme) ? "system" : state.Preferences.Theme;

        UpdateOffline(state);
        UpdateNoise(state, connected, active);
        UpdateQuickSettingsAndPlayback(state, connected, active);
        UpdateSound(state, connected, active);
        UpdateDevicesAndSettings(state, connected, active);

        SnapshotApplied?.Invoke(state);
    }

    private void UpdateOffline(Snapshot state)
    {
        bool working = state.Connection is ConnectionState.Searching or ConnectionState.Connecting or ConnectionState.Closing;
        HasHeadsets = state.Headsets.Length > 0;
        ConnectButtonEnabled = !working && state.Connection is ConnectionState.Offline or ConnectionState.Reconnecting;
        ScanButtonEnabled = !working;
        OfflineHint = state.Headsets.Length == 0
            ? "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
            : state.Connection == ConnectionState.Reconnecting
                ? "Waiting for WH-1000XM6 to reconnect automatically…"
                : "Turn on your headphones and connect to adjust controls.";
        MainOfflineDescription = state.Headsets.Length == 0
            ? "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
            : "Turn on your headphones, then open a control connection.";

        bool canConnectEach = state.Connection is ConnectionState.Offline or ConnectionState.Reconnecting;
        bool showAddress = state.Headsets.Length > 1;
        SyncCollection(
            PairedHeadsets,
            state.Headsets,
            item => item.Address,
            dto => dto.Address,
            dto => new HeadsetItem { Address = dto.Address },
            (item, dto) =>
            {
                item.Description = showAddress
                    ? dto.AddressText
                    : dto.Connected ? "Connected in Windows" : "Paired in Windows";
                item.CanConnect = canConnectEach;
            });
    }

    private void UpdateNoise(Snapshot state, bool connected, bool active)
    {
        if (!connected || state.Noise is not { } noise)
        {
            CancelPendingAmbient();
            HasNoise = false;
            ShowNoiseUnavailable = connected;
            NoiseUnavailableText = state.Syncing
                ? "Reading from the headphones…"
                : "The headphones didn’t report noise controls.";
            CanChangeNoise = false;
            NoiseModeIndex = -1;
            IsAncSelected = false;
            IsAmbientSelected = false;
            IsOffSelected = false;
            IsAmbientMode = false;
            ShowAmbientSlider = false;
            ShowAutoAmbient = false;
            ShowAutoSensitivity = false;
            return;
        }

        HasNoise = true;
        ShowNoiseUnavailable = false;
        CanChangeNoise = active;
        NoiseModeIndex = noise.Mode switch
        {
            NoiseMode.Cancel => 0,
            NoiseMode.Ambient => 1,
            NoiseMode.Off => 2,
            _ => -1
        };
        IsAncSelected = noise.Mode == NoiseMode.Cancel;
        IsAmbientSelected = noise.Mode == NoiseMode.Ambient;
        IsOffSelected = noise.Mode == NoiseMode.Off;

        bool ambient = noise.Mode == NoiseMode.Ambient;
        IsAmbientMode = ambient;

        bool manualLevel = ambient && !noise.AutoEnabled;
        ShowAmbientSlider = manualLevel;
        if (manualLevel)
        {
            if (pendingAmbientLevel == noise.Level)
                pendingAmbientLevel = null;

            int display = pendingAmbientLevel ?? Math.Clamp(noise.Level, 1, 20);
            AmbientSliderValue = display;
            AmbientLevelText = $"{display} / 20";
        }
        else
        {
            CancelPendingAmbient();
            int level = Math.Clamp(noise.Level, 1, 20);
            AmbientSliderValue = level;
            AmbientLevelText = $"{level} / 20";
        }

        FocusVoice = noise.Voice;
        ShowAutoAmbient = ambient && noise.AutoSupported;
        AutoAmbient = noise.AutoEnabled;
        ShowAutoSensitivity = ambient && noise.AutoSupported && noise.AutoEnabled;
        AutoSensitivityIndex = Math.Clamp(noise.AutoSensitivity, 0, 2);
    }

    private void UpdateQuickSettingsAndPlayback(Snapshot state, bool connected, bool active)
    {
        bool speakOn = false;
        bool dseeOn = false;
        bool speakPresent = connected && state.Switches.TryGetValue("speak_to_chat", out speakOn);
        bool dseePresent = connected && state.Switches.TryGetValue("dsee", out dseeOn);
        HasSpeakToChat = speakPresent;
        if (speakPresent)
            SpeakToChat = speakOn;
        HasDsee = dseePresent;
        if (dseePresent)
            Dsee = dseeOn;
        HasQuickSettings = speakPresent || dseePresent;
        HasFlyoutQuickToggles = speakPresent || IsAmbientMode;

        int status = 0;
        int playing = 0;
        int vol = 0;
        bool playbackPresent = connected && state.TryGetSetting("playback", out status, out playing);
        bool volumePresent = connected && state.TryGetSetting("volume", out vol, out _);
        HasPlaybackSection = playbackPresent || volumePresent;
        HasTransportControls = playbackPresent;
        if (playbackPresent)
        {
            isPaused = playing != 1;
            CanTransport = active && status == 0;
            PlayPauseGlyph = isPaused ? "\uE768" : "\uE769";
            PlayPauseTooltip = isPaused ? "Play" : "Pause";
        }
        else
        {
            CanTransport = false;
        }

        HasVolumeControls = volumePresent;
        if (volumePresent)
        {
            currentVolume = vol;
            VolumeText = $"{vol} / 30";
            CanVolumeDown = active && vol > 0;
            CanVolumeUp = active && vol < 30;
        }
        else
        {
            CanVolumeDown = false;
            CanVolumeUp = false;
        }
    }

    private void UpdateSound(Snapshot state, bool connected, bool active)
    {
        HasEq = connected && state.Eq is not null;
        ShowEqUnavailable = connected && state.Eq is null;
        EqUnavailableText = state.Syncing
            ? "Reading from the headphones…"
            : "The headphones didn’t report equalizer controls.";

        if (!connected)
        {
            HasEffectsSection = false;
            HasSpeakDetails = false;
            HasSpatialUpmix = false;
            HasCinema = false;
            HasBackgroundMusic = false;
            ShowBackgroundRoom = false;
            return;
        }

        bool anyEffect = false;
        bool speakOn = state.TryGetSetting("speak", out int speakVal, out _) && speakVal == 0;
        if (speakOn && state.TryGetSetting("speak_details", out int sens, out int delay))
        {
            anyEffect = true;
            HasSpeakDetails = true;
            SpeakSensitivityIndex = Math.Clamp(sens, 0, 2);
            SpeakResumeIndex = Math.Clamp(delay, 0, 3);
        }
        else
        {
            HasSpeakDetails = false;
        }

        if (state.TryGetSetting("upmix", out int upmix, out _))
        {
            anyEffect = true;
            HasSpatialUpmix = true;
            HasCinema = false;
            SpatialUpmixIndex = Math.Clamp(upmix, 0, 3);
        }
        else if (state.TryGetSetting("cinema", out int cinemaVal, out _))
        {
            anyEffect = true;
            HasSpatialUpmix = false;
            HasCinema = true;
            bool on = cinemaVal == 0;
            bool avail = state.IsListeningAvailable(4);
            CinemaOn = on;
            CinemaEnabled = active && (on || avail);
            CinemaDescription = !on && !avail
                ? "Unavailable in the current listening mode"
                : "Spatial sound for movies";
        }
        else
        {
            HasSpatialUpmix = false;
            HasCinema = false;
        }

        if (state.TryGetSetting("background_music", out int bgVal, out int bgRoom))
        {
            anyEffect = true;
            HasBackgroundMusic = true;
            bool on = bgVal == 0;
            bool avail = state.IsListeningAvailable(9);
            BackgroundMusicOn = on;
            BackgroundMusicEnabled = active && (on || avail);
            BackgroundMusicDescription = !on && !avail
                ? "Unavailable in the current listening mode"
                : "Make audio sound like it’s playing around you";
            ShowBackgroundRoom = on;
            BackgroundRoomIndex = Math.Clamp(bgRoom, 0, 2);
        }
        else
        {
            HasBackgroundMusic = false;
            ShowBackgroundRoom = false;
        }

        HasEffectsSection = anyEffect;
    }

    private void UpdateDevicesAndSettings(Snapshot state, bool connected, bool active)
    {
        if (!connected || state.Multipoint is not { } mp)
        {
            MultipointSummary = "";
            MultipointDevices.Clear();
            ShowMultipointUnavailable = connected;
            MultipointUnavailableText = state.Syncing
                ? "Reading from the headphones…"
                : "The headphones didn’t report paired Multipoint devices.";
        }
        else
        {
            MultipointSummary = $"{mp.ConnectedCount} connected · {mp.Devices.Length} paired";
            if (mp.Devices.Length == 0)
            {
                MultipointDevices.Clear();
                ShowMultipointUnavailable = true;
                MultipointUnavailableText = "The headphones report no paired audio devices.";
            }
            else
            {
                ShowMultipointUnavailable = false;
                SyncMultipointDevices(mp, active);
            }
        }

        if (!connected)
        {
            HasHeadphoneSettings = false;
            return;
        }

        bool anySetting = false;
        HasMultipointToggle = state.GeneralSettings.TryGetValue("multipoint", out bool mpOn);
        if (HasMultipointToggle) { anySetting = true; MultipointEnabled = mpOn; }

        HasTouchPanel = state.GeneralSettings.TryGetValue("touch_panel", out bool touchOn);
        if (HasTouchPanel) { anySetting = true; TouchPanelEnabled = touchOn; }

        HasSidetone = state.GeneralSettings.TryGetValue("sidetone", out bool sidetoneOn);
        if (HasSidetone) { anySetting = true; SidetoneEnabled = sidetoneOn; }

        HasWearPause = state.Switches.TryGetValue("pause_on_removal", out bool wearOn);
        if (HasWearPause) { anySetting = true; WearPauseEnabled = wearOn; }

        HasHeadGestures = state.Switches.TryGetValue("head_gestures", out bool gestureOn);
        if (HasHeadGestures) { anySetting = true; HeadGesturesEnabled = gestureOn; }

        HasAutoPower = state.TryGetSetting("auto_power", out int autoVal, out int autoFallback);
        if (HasAutoPower)
        {
            anySetting = true;
            autoPowerFallback = autoFallback;
            AutoPowerValue = autoVal;
        }

        HasNoiseButton = state.TryGetSetting("noise_button", out int btnVal, out _);
        if (HasNoiseButton) { anySetting = true; NoiseButtonValue = btnVal; }

        HasGuidanceVolume = state.TryGetSetting("guidance_volume", out int guideVal, out _);
        if (HasGuidanceVolume) { anySetting = true; GuidanceVolumeValue = guideVal; }

        HasCodec = state.TryGetSetting("codec", out int codecVal, out _);
        if (HasCodec) { anySetting = true; CodecLabel = FormatCodecLabel(codecVal); }

        HasPowerOff = state.PowerOff;
        if (HasPowerOff) anySetting = true;

        HasHeadphoneSettings = anySetting;
    }

    private void SyncMultipointDevices(MultipointDto mp, bool active)
    {
        SyncCollection(
            MultipointDevices,
            mp.Devices,
            item => item.Address,
            dto => dto.Address,
            dto => new MultipointDeviceItem { Address = dto.Address },
            (item, device) =>
            {
                string status = device.Playing
                    ? "Audio source"
                    : device.Slot != 0 ? "Connected" : "Paired";
                bool isDisconnected = device.Slot == 0;

                item.Name = device.Name;
                item.Description = device.IsLocal ? $"{status} · This PC" : status;
                item.Glyph = device.MajorClass switch
                {
                    1 => "\uE7F8",
                    2 => "\uE8EA",
                    4 => "\uE7F5",
                    _ => "\uE702"
                };
                item.ShowSwitchAudio = mp.SourceSwitch && !isDisconnected && !device.Playing;
                item.CanSwitchAudio = active;
                item.ShowLinkAction = !device.IsLocal;
                item.LinkActionLabel = isDisconnected ? "Connect" : "Disconnect";
                item.CanLinkAction = active && (!isDisconnected || mp.ConnectedCount < 2);
                item.LinkOperation = isDisconnected ? "connect" : "disconnect";
            });
    }

    private static void SyncCollection<TItem, TDto, TKey>(
        ObservableCollection<TItem> target,
        TDto[] source,
        Func<TItem, TKey> itemKey,
        Func<TDto, TKey> dtoKey,
        Func<TDto, TItem> createItem,
        Action<TItem, TDto> updateItem)
        where TKey : notnull
    {
        var comparer = EqualityComparer<TKey>.Default;

        for (int i = target.Count - 1; i >= 0; i--)
        {
            TKey key = itemKey(target[i]);
            if (!Array.Exists(source, dto => comparer.Equals(dtoKey(dto), key)))
                target.RemoveAt(i);
        }

        for (int i = 0; i < source.Length; i++)
        {
            TDto dto = source[i];
            TKey key = dtoKey(dto);
            int existing = -1;
            for (int j = 0; j < target.Count; j++)
            {
                if (comparer.Equals(itemKey(target[j]), key))
                {
                    existing = j;
                    break;
                }
            }

            TItem item;
            if (existing >= 0)
            {
                if (existing != i)
                    target.Move(existing, i);
                item = target[i];
            }
            else
            {
                item = createItem(dto);
                target.Insert(i, item);
            }

            updateItem(item, dto);
        }
    }

    // --- Shared ambient level debounce ---

    internal void PreviewAmbientLevel(int level)
    {
        if (!ShowAmbientSlider)
            return;

        int clamped = Math.Clamp(level, 1, 20);
        if ((pendingAmbientLevel ?? snapshot.Noise?.Level) == clamped && (int)AmbientSliderValue == clamped)
            return;

        pendingAmbientLevel = clamped;
        AmbientSliderValue = clamped;
        AmbientLevelText = $"{clamped} / 20";
        scheduleAmbientCommit();
    }

    internal void CommitPendingAmbientLevel()
    {
        if (pendingAmbientLevel is not int level)
            return;

        cancelAmbientCommit();
        pendingAmbientLevel = null;
        if (!ShowAmbientSlider || snapshot.Noise?.Level == level)
            return;

        SendCommand(new { action = "set_ambient_level", level });
    }

    internal void CancelPendingAmbient()
    {
        cancelAmbientCommit();
        pendingAmbientLevel = null;
    }

    // --- Typed core commands with centralized error handling ---

    private void SendCommand(object command) => _ = SendCommandAsync(command);

    private async Task SendCommandAsync(object command)
    {
        if (disposed)
            return;

        try
        {
            await invokeCore(command);
            localError = null;
        }
        catch (InvalidOperationException error)
        {
            localError = error.Message;
        }
        catch (Exception error)
        {
            localError = error.Message;
            onUnexpectedError?.Invoke(error);
        }

        if (!disposed)
            Refresh();
    }

    internal void Scan() => SendCommand(new { action = "scan" });

    internal void Connect(ulong? address = null) =>
        SendCommand(address is ulong addr
            ? new { action = "connect", address = addr }
            : (object)new { action = "connect" });

    internal void Disconnect() => SendCommand(new { action = "disconnect" });

    internal void ToggleConnection()
    {
        if (CanDisconnect)
            Disconnect();
        else if (HasHeadsets)
            Connect();
    }

    internal void SetNoiseMode(NoiseMode mode)
    {
        if (!HasNoise || snapshot.Noise?.Mode == mode)
            return;
        SendCommand(new { action = "set_noise_mode", mode });
    }

    internal void SetFocusVoice(bool enabled)
    {
        if (!IsAmbientMode || FocusVoice == enabled)
            return;
        SendCommand(new { action = "set_focus_voice", enabled });
    }

    internal void SetAutoAmbient(bool enabled)
    {
        if (!ShowAutoAmbient || AutoAmbient == enabled)
            return;
        SendCommand(new { action = "set_auto_ambient", enabled });
    }

    internal void SetAmbientSensitivity(int sensitivity)
    {
        if (!ShowAutoSensitivity || AutoSensitivityIndex == sensitivity)
            return;
        SendCommand(new { action = "set_ambient_sensitivity", sensitivity });
    }

    internal void SetEqualizer(int preset, int[]? bands)
    {
        if (!HasEq)
            return;
        SendCommand(new { action = "set_equalizer", preset, bands });
    }

    internal void SetSwitch(string setting, bool enabled)
    {
        if (!IsConnected || !snapshot.Switches.TryGetValue(setting, out bool current) || current == enabled)
            return;
        SendCommand(new { action = "set_switch", setting, enabled });
    }

    internal void SetGeneral(string setting, bool enabled)
    {
        if (!IsConnected || !snapshot.GeneralSettings.TryGetValue(setting, out bool current) || current == enabled)
            return;
        SendCommand(new { action = "set_general", setting, enabled });
    }

    internal void SetSpeakSensitivity(int sensitivity)
    {
        if (!HasSpeakDetails || SpeakSensitivityIndex == sensitivity)
            return;
        SendCommand(new { action = "set_setting", setting = "speak_details", value = sensitivity, secondary = SpeakResumeIndex });
    }

    internal void SetSpeakResume(int delay)
    {
        if (!HasSpeakDetails || SpeakResumeIndex == delay)
            return;
        SendCommand(new { action = "set_setting", setting = "speak_details", value = SpeakSensitivityIndex, secondary = delay });
    }

    internal void SetSpatialUpmix(int mode)
    {
        if (!HasSpatialUpmix || SpatialUpmixIndex == mode)
            return;
        SendCommand(new { action = "set_setting", setting = "upmix", value = mode, secondary = 0 });
    }

    internal void SetCinema(bool enabled)
    {
        if (!HasCinema || CinemaOn == enabled)
            return;
        SendCommand(new { action = "set_setting", setting = "cinema", value = enabled ? 0 : 1, secondary = 0 });
    }

    internal void SetBackgroundMusic(bool enabled)
    {
        if (!HasBackgroundMusic || BackgroundMusicOn == enabled)
            return;
        SendCommand(new { action = "set_setting", setting = "background_music", value = enabled ? 0 : 1, secondary = BackgroundRoomIndex });
    }

    internal void SetBackgroundRoom(int room)
    {
        if (!ShowBackgroundRoom || BackgroundRoomIndex == room)
            return;
        SendCommand(new { action = "set_setting", setting = "background_music", value = 0, secondary = room });
    }

    internal void SetAutoPower(int value)
    {
        if (!HasAutoPower || AutoPowerValue == value)
            return;
        SendCommand(new { action = "set_setting", setting = "auto_power", value, secondary = autoPowerFallback });
    }

    internal void SetNoiseButton(int value)
    {
        if (!HasNoiseButton || NoiseButtonValue == value)
            return;
        SendCommand(new { action = "set_setting", setting = "noise_button", value, secondary = 0 });
    }

    internal void SetGuidanceVolume(int value)
    {
        if (!HasGuidanceVolume || GuidanceVolumeValue == value)
            return;
        SendCommand(new { action = "set_setting", setting = "guidance_volume", value, secondary = 0 });
    }

    internal void Playback(string control) => SendCommand(new { action = "playback", control });
    internal void TogglePlayPause() => Playback(isPaused ? "play" : "pause");

    internal void StepVolume(int delta)
    {
        int next = Math.Clamp(currentVolume + delta, 0, 30);
        if (next == currentVolume)
            return;
        SendCommand(new { action = "set_setting", setting = "volume", value = next, secondary = 0 });
    }

    internal void DeviceAction(string address, string operation) =>
        SendCommand(new { action = "device_action", address, operation });

    internal void RefreshDevices() => SendCommand(new { action = "refresh_devices" });
    internal void PowerOff() => SendCommand(new { action = "power_off" });

    internal async Task<string?> UpdatePreferencesAsync(Func<PreferencesDto, PreferencesDto> update)
    {
        var previous = preferenceGate;
        var gate = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        preferenceGate = gate.Task;
        try
        {
            await previous;
            if (disposed)
                return null;

            await invokeCore(new { action = "update_preferences", preferences = update(fetchSnapshot().Preferences) });
            localError = null;
            return null;
        }
        catch (InvalidOperationException ex)
        {
            return ex.Message;
        }
        finally
        {
            if (!disposed)
                Refresh();
            gate.TrySetResult();
        }
    }

    internal static string FormatBatteryGlyph(BatteryDto battery)
    {
        if (battery.Charging == 1)
        {
            return battery.Level switch
            {
                >= 95 => "\uEBAB",
                >= 85 => "\uEBAA",
                >= 75 => "\uEBA9",
                >= 65 => "\uEBA8",
                >= 55 => "\uEBA7",
                >= 45 => "\uEBA6",
                >= 35 => "\uEBA5",
                >= 25 => "\uEBA4",
                >= 15 => "\uEBA3",
                >= 5 => "\uEBA2",
                _ => "\uEBA1"
            };
        }

        return battery.Level switch
        {
            >= 95 => "\uE83F",
            >= 85 => "\uE859",
            >= 75 => "\uE858",
            >= 65 => "\uE857",
            >= 55 => "\uE856",
            >= 45 => "\uE855",
            >= 35 => "\uE854",
            >= 25 => "\uE853",
            >= 15 => "\uE852",
            >= 5 => "\uE851",
            _ => "\uE850"
        };
    }

    internal static string FormatCodecLabel(int codec) => codec switch
    {
        0 => "Negotiating",
        1 => "SBC",
        2 => "AAC",
        0x10 => "LDAC",
        0x20 => "aptX",
        0x21 => "aptX HD",
        0x30 => "LC3",
        _ => "Unknown"
    };
}
