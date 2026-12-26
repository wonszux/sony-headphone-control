// Observable single-source-of-truth state and typed command facade over xm6_core.dll.
// Kept free of Microsoft.UI.Xaml.* types so state logic stays clean and testable.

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
    private string description = "";
    private bool canConnect;

    public ulong Address { get; init; }
    public string Name => "WH-1000XM6";

    public string Description
    {
        get => description;
        internal set => SetProperty(ref description, value);
    }

    public bool CanConnect
    {
        get => canConnect;
        internal set => SetProperty(ref canConnect, value);
    }
}

public sealed class MultipointDeviceItem : ObservableBase
{
    private string name = "";
    private string description = "";
    private string glyph = "\uE702";
    private bool showSwitchAudio;
    private bool canSwitchAudio;
    private bool showLinkAction;
    private string linkActionLabel = "";
    private bool canLinkAction;
    private string linkOperation = "";

    public string Address { get; init; } = "";

    public string Name
    {
        get => name;
        internal set => SetProperty(ref name, value);
    }

    public string Description
    {
        get => description;
        internal set => SetProperty(ref description, value);
    }

    public string Glyph
    {
        get => glyph;
        internal set => SetProperty(ref glyph, value);
    }

    public bool ShowSwitchAudio
    {
        get => showSwitchAudio;
        internal set => SetProperty(ref showSwitchAudio, value);
    }

    public bool CanSwitchAudio
    {
        get => canSwitchAudio;
        internal set => SetProperty(ref canSwitchAudio, value);
    }

    public bool ShowLinkAction
    {
        get => showLinkAction;
        internal set => SetProperty(ref showLinkAction, value);
    }

    public string LinkActionLabel
    {
        get => linkActionLabel;
        internal set => SetProperty(ref linkActionLabel, value);
    }

    public bool CanLinkAction
    {
        get => canLinkAction;
        internal set => SetProperty(ref canLinkAction, value);
    }

    public string LinkOperation
    {
        get => linkOperation;
        internal set => SetProperty(ref linkOperation, value);
    }
}

public sealed class HeadphoneState : ObservableBase
{
    private readonly Action<object> invokeCore;
    private readonly Func<Snapshot> fetchSnapshot;
    private readonly Action scheduleAmbientCommit;
    private readonly Action cancelAmbientCommit;

    private Snapshot snapshot;
    private string? localError;
    private int? pendingAmbientLevel;

    // Backing fields for observable properties (notify only when changed).
    private string connection = "offline";
    private string connectionLabel = "Disconnected";
    private ConnectionStatusKind statusKind = ConnectionStatusKind.Offline;
    private bool isConnected;
    private bool isOffline = true;
    private bool activeControls;
    private bool hasFirmware;
    private string firmwareLabel = "";
    private bool hasBattery;
    private string batteryGlyph = "\uE83F";
    private string batteryPercentText = "";
    private bool isCharging;
    private bool canDisconnect;
    private string disconnectLabel = "Disconnect";
    private string trayConnectionLabel = "Connect";
    private string trayConnectionGlyph = "\uE702";
    private bool trayConnectionEnabled;
    private string errorMessage = "";
    private bool hasError;
    private string theme = "system";

    // Offline section
    private string offlineHint = "";
    private string mainOfflineDescription = "";
    private bool hasHeadsets;
    private bool connectButtonEnabled;
    private bool scanButtonEnabled = true;

    // Noise control
    private bool hasNoise;
    private bool showNoiseUnavailable;
    private string noiseUnavailableText = "";
    private int noiseModeIndex = -1;
    private bool canChangeNoise;
    private bool isAncSelected;
    private bool isAmbientSelected;
    private bool isOffSelected;
    private bool isAmbientMode;
    private bool showAmbientSlider;
    private double ambientSliderValue = 1;
    private string ambientLevelText = "1 / 20";
    private bool focusVoice;
    private bool showAutoAmbient;
    private bool autoAmbient;
    private bool showAutoSensitivity;
    private int autoSensitivityIndex;

    // Quick settings & playback
    private bool hasSpeakToChat;
    private bool speakToChat;
    private bool hasDsee;
    private bool dsee;
    private bool hasQuickSettings;
    private bool hasFlyoutQuickToggles;
    private bool hasPlaybackSection;
    private bool hasTransportControls;
    private bool canTransport;
    private bool isPaused = true;
    private string playPauseGlyph = "\uE768";
    private string playPauseTooltip = "Play";
    private bool hasVolumeControls;
    private int currentVolume;
    private string volumeText = "0 / 30";
    private bool canVolumeDown;
    private bool canVolumeUp;

    // Sound / EQ / Effects
    private bool hasEq;
    private bool showEqUnavailable;
    private string eqUnavailableText = "";
    private bool hasEffectsSection;
    private bool hasSpeakDetails;
    private int speakSensitivityIndex;
    private int speakResumeIndex;
    private bool hasSpatialUpmix;
    private int spatialUpmixIndex;
    private bool hasCinema;
    private bool cinemaOn;
    private bool cinemaEnabled;
    private string cinemaDescription = "Spatial sound for movies";
    private bool hasBackgroundMusic;
    private bool backgroundMusicOn;
    private bool backgroundMusicEnabled;
    private string backgroundMusicDescription = "Make audio sound like it’s playing around you";
    private bool showBackgroundRoom;
    private int backgroundRoomIndex;

    // Devices & Headphone settings
    private bool hasMultipoint;
    private string multipointSummary = "";
    private bool showMultipointUnavailable;
    private string multipointUnavailableText = "";
    private bool hasHeadphoneSettings;
    private bool hasMultipointToggle;
    private bool multipointEnabled;
    private bool hasTouchPanel;
    private bool touchPanelEnabled;
    private bool hasSidetone;
    private bool sidetoneEnabled;
    private bool hasWearPause;
    private bool wearPauseEnabled;
    private bool hasHeadGestures;
    private bool headGesturesEnabled;
    private bool hasAutoPower;
    private int autoPowerValue;
    private int autoPowerFallback;
    private bool hasNoiseButton;
    private int noiseButtonValue;
    private bool hasGuidanceVolume;
    private int guidanceVolumeValue;
    private bool hasCodec;
    private string codecLabel = "";
    private bool hasPowerOff;

    public ObservableCollection<HeadsetItem> PairedHeadsets { get; } = [];
    public ObservableCollection<MultipointDeviceItem> MultipointDevices { get; } = [];

    internal event Action<Snapshot>? SnapshotApplied;

    internal HeadphoneState(
        Func<Snapshot> fetchSnapshot,
        Action<object> invokeCore,
        Action scheduleAmbientCommit,
        Action cancelAmbientCommit)
    {
        this.fetchSnapshot = fetchSnapshot;
        this.invokeCore = invokeCore;
        this.scheduleAmbientCommit = scheduleAmbientCommit;
        this.cancelAmbientCommit = cancelAmbientCommit;
        snapshot = fetchSnapshot();
        Apply(snapshot);
    }

    internal Snapshot CurrentSnapshot => snapshot;
    internal PreferencesDto Preferences => snapshot.Preferences;

    public string Connection { get => connection; private set => SetProperty(ref connection, value); }
    public string ConnectionLabel { get => connectionLabel; private set => SetProperty(ref connectionLabel, value); }
    public ConnectionStatusKind StatusKind { get => statusKind; private set => SetProperty(ref statusKind, value); }
    public bool IsConnected { get => isConnected; private set => SetProperty(ref isConnected, value); }
    public bool IsOffline { get => isOffline; private set => SetProperty(ref isOffline, value); }
    public bool ActiveControls { get => activeControls; private set => SetProperty(ref activeControls, value); }
    public bool HasFirmware { get => hasFirmware; private set => SetProperty(ref hasFirmware, value); }
    public string FirmwareLabel { get => firmwareLabel; private set => SetProperty(ref firmwareLabel, value); }
    public bool HasBattery { get => hasBattery; private set => SetProperty(ref hasBattery, value); }
    public string BatteryGlyph { get => batteryGlyph; private set => SetProperty(ref batteryGlyph, value); }
    public string BatteryPercentText { get => batteryPercentText; private set => SetProperty(ref batteryPercentText, value); }
    public bool IsCharging { get => isCharging; private set => SetProperty(ref isCharging, value); }
    public bool CanDisconnect { get => canDisconnect; private set => SetProperty(ref canDisconnect, value); }
    public string DisconnectLabel { get => disconnectLabel; private set => SetProperty(ref disconnectLabel, value); }
    public string TrayConnectionLabel { get => trayConnectionLabel; private set => SetProperty(ref trayConnectionLabel, value); }
    public string TrayConnectionGlyph { get => trayConnectionGlyph; private set => SetProperty(ref trayConnectionGlyph, value); }
    public bool TrayConnectionEnabled { get => trayConnectionEnabled; private set => SetProperty(ref trayConnectionEnabled, value); }
    public string ErrorMessage { get => errorMessage; private set => SetProperty(ref errorMessage, value); }
    public bool HasError { get => hasError; private set => SetProperty(ref hasError, value); }
    public string Theme { get => theme; private set => SetProperty(ref theme, value); }

    public string OfflineHint { get => offlineHint; private set => SetProperty(ref offlineHint, value); }
    public string MainOfflineDescription { get => mainOfflineDescription; private set => SetProperty(ref mainOfflineDescription, value); }
    public bool HasHeadsets { get => hasHeadsets; private set => SetProperty(ref hasHeadsets, value); }
    public bool ConnectButtonEnabled { get => connectButtonEnabled; private set => SetProperty(ref connectButtonEnabled, value); }
    public bool ScanButtonEnabled { get => scanButtonEnabled; private set => SetProperty(ref scanButtonEnabled, value); }

    public bool HasNoise { get => hasNoise; private set => SetProperty(ref hasNoise, value); }
    public bool ShowNoiseUnavailable { get => showNoiseUnavailable; private set => SetProperty(ref showNoiseUnavailable, value); }
    public string NoiseUnavailableText { get => noiseUnavailableText; private set => SetProperty(ref noiseUnavailableText, value); }
    public int NoiseModeIndex { get => noiseModeIndex; private set => SetProperty(ref noiseModeIndex, value); }
    public bool CanChangeNoise { get => canChangeNoise; private set => SetProperty(ref canChangeNoise, value); }
    public bool IsAncSelected { get => isAncSelected; private set => SetProperty(ref isAncSelected, value); }
    public bool IsAmbientSelected { get => isAmbientSelected; private set => SetProperty(ref isAmbientSelected, value); }
    public bool IsOffSelected { get => isOffSelected; private set => SetProperty(ref isOffSelected, value); }
    public bool IsAmbientMode { get => isAmbientMode; private set => SetProperty(ref isAmbientMode, value); }
    public bool ShowAmbientSlider { get => showAmbientSlider; private set => SetProperty(ref showAmbientSlider, value); }
    public double AmbientSliderValue { get => ambientSliderValue; private set => SetProperty(ref ambientSliderValue, value); }
    public string AmbientLevelText { get => ambientLevelText; private set => SetProperty(ref ambientLevelText, value); }
    public bool FocusVoice { get => focusVoice; private set => SetProperty(ref focusVoice, value); }
    public bool ShowAutoAmbient { get => showAutoAmbient; private set => SetProperty(ref showAutoAmbient, value); }
    public bool AutoAmbient { get => autoAmbient; private set => SetProperty(ref autoAmbient, value); }
    public bool ShowAutoSensitivity { get => showAutoSensitivity; private set => SetProperty(ref showAutoSensitivity, value); }
    public int AutoSensitivityIndex { get => autoSensitivityIndex; private set => SetProperty(ref autoSensitivityIndex, value); }

    public bool HasSpeakToChat { get => hasSpeakToChat; private set => SetProperty(ref hasSpeakToChat, value); }
    public bool SpeakToChat { get => speakToChat; private set => SetProperty(ref speakToChat, value); }
    public bool HasDsee { get => hasDsee; private set => SetProperty(ref hasDsee, value); }
    public bool Dsee { get => dsee; private set => SetProperty(ref dsee, value); }
    public bool HasQuickSettings { get => hasQuickSettings; private set => SetProperty(ref hasQuickSettings, value); }
    public bool HasFlyoutQuickToggles { get => hasFlyoutQuickToggles; private set => SetProperty(ref hasFlyoutQuickToggles, value); }
    public bool HasPlaybackSection { get => hasPlaybackSection; private set => SetProperty(ref hasPlaybackSection, value); }
    public bool HasTransportControls { get => hasTransportControls; private set => SetProperty(ref hasTransportControls, value); }
    public bool CanTransport { get => canTransport; private set => SetProperty(ref canTransport, value); }
    public string PlayPauseGlyph { get => playPauseGlyph; private set => SetProperty(ref playPauseGlyph, value); }
    public string PlayPauseTooltip { get => playPauseTooltip; private set => SetProperty(ref playPauseTooltip, value); }
    public bool HasVolumeControls { get => hasVolumeControls; private set => SetProperty(ref hasVolumeControls, value); }
    public string VolumeText { get => volumeText; private set => SetProperty(ref volumeText, value); }
    public bool CanVolumeDown { get => canVolumeDown; private set => SetProperty(ref canVolumeDown, value); }
    public bool CanVolumeUp { get => canVolumeUp; private set => SetProperty(ref canVolumeUp, value); }

    public bool HasEq { get => hasEq; private set => SetProperty(ref hasEq, value); }
    public bool ShowEqUnavailable { get => showEqUnavailable; private set => SetProperty(ref showEqUnavailable, value); }
    public string EqUnavailableText { get => eqUnavailableText; private set => SetProperty(ref eqUnavailableText, value); }
    public bool HasEffectsSection { get => hasEffectsSection; private set => SetProperty(ref hasEffectsSection, value); }
    public bool HasSpeakDetails { get => hasSpeakDetails; private set => SetProperty(ref hasSpeakDetails, value); }
    public int SpeakSensitivityIndex { get => speakSensitivityIndex; private set => SetProperty(ref speakSensitivityIndex, value); }
    public int SpeakResumeIndex { get => speakResumeIndex; private set => SetProperty(ref speakResumeIndex, value); }
    public bool HasSpatialUpmix { get => hasSpatialUpmix; private set => SetProperty(ref hasSpatialUpmix, value); }
    public int SpatialUpmixIndex { get => spatialUpmixIndex; private set => SetProperty(ref spatialUpmixIndex, value); }
    public bool HasCinema { get => hasCinema; private set => SetProperty(ref hasCinema, value); }
    public bool CinemaOn { get => cinemaOn; private set => SetProperty(ref cinemaOn, value); }
    public bool CinemaEnabled { get => cinemaEnabled; private set => SetProperty(ref cinemaEnabled, value); }
    public string CinemaDescription { get => cinemaDescription; private set => SetProperty(ref cinemaDescription, value); }
    public bool HasBackgroundMusic { get => hasBackgroundMusic; private set => SetProperty(ref hasBackgroundMusic, value); }
    public bool BackgroundMusicOn { get => backgroundMusicOn; private set => SetProperty(ref backgroundMusicOn, value); }
    public bool BackgroundMusicEnabled { get => backgroundMusicEnabled; private set => SetProperty(ref backgroundMusicEnabled, value); }
    public string BackgroundMusicDescription { get => backgroundMusicDescription; private set => SetProperty(ref backgroundMusicDescription, value); }
    public bool ShowBackgroundRoom { get => showBackgroundRoom; private set => SetProperty(ref showBackgroundRoom, value); }
    public int BackgroundRoomIndex { get => backgroundRoomIndex; private set => SetProperty(ref backgroundRoomIndex, value); }

    public bool HasMultipoint { get => hasMultipoint; private set => SetProperty(ref hasMultipoint, value); }
    public string MultipointSummary { get => multipointSummary; private set => SetProperty(ref multipointSummary, value); }
    public bool ShowMultipointUnavailable { get => showMultipointUnavailable; private set => SetProperty(ref showMultipointUnavailable, value); }
    public string MultipointUnavailableText { get => multipointUnavailableText; private set => SetProperty(ref multipointUnavailableText, value); }
    public bool HasHeadphoneSettings { get => hasHeadphoneSettings; private set => SetProperty(ref hasHeadphoneSettings, value); }
    public bool HasMultipointToggle { get => hasMultipointToggle; private set => SetProperty(ref hasMultipointToggle, value); }
    public bool MultipointEnabled { get => multipointEnabled; private set => SetProperty(ref multipointEnabled, value); }
    public bool HasTouchPanel { get => hasTouchPanel; private set => SetProperty(ref hasTouchPanel, value); }
    public bool TouchPanelEnabled { get => touchPanelEnabled; private set => SetProperty(ref touchPanelEnabled, value); }
    public bool HasSidetone { get => hasSidetone; private set => SetProperty(ref hasSidetone, value); }
    public bool SidetoneEnabled { get => sidetoneEnabled; private set => SetProperty(ref sidetoneEnabled, value); }
    public bool HasWearPause { get => hasWearPause; private set => SetProperty(ref hasWearPause, value); }
    public bool WearPauseEnabled { get => wearPauseEnabled; private set => SetProperty(ref wearPauseEnabled, value); }
    public bool HasHeadGestures { get => hasHeadGestures; private set => SetProperty(ref hasHeadGestures, value); }
    public bool HeadGesturesEnabled { get => headGesturesEnabled; private set => SetProperty(ref headGesturesEnabled, value); }
    public bool HasAutoPower { get => hasAutoPower; private set => SetProperty(ref hasAutoPower, value); }
    public int AutoPowerValue { get => autoPowerValue; private set => SetProperty(ref autoPowerValue, value); }
    public bool HasNoiseButton { get => hasNoiseButton; private set => SetProperty(ref hasNoiseButton, value); }
    public int NoiseButtonValue { get => noiseButtonValue; private set => SetProperty(ref noiseButtonValue, value); }
    public bool HasGuidanceVolume { get => hasGuidanceVolume; private set => SetProperty(ref hasGuidanceVolume, value); }
    public int GuidanceVolumeValue { get => guidanceVolumeValue; private set => SetProperty(ref guidanceVolumeValue, value); }
    public bool HasCodec { get => hasCodec; private set => SetProperty(ref hasCodec, value); }
    public string CodecLabel { get => codecLabel; private set => SetProperty(ref codecLabel, value); }
    public bool HasPowerOff { get => hasPowerOff; private set => SetProperty(ref hasPowerOff, value); }

    internal void Refresh() => Apply(fetchSnapshot());

    internal void Apply(Snapshot state)
    {
        snapshot = state;
        bool connected = state.IsConnected;
        bool active = state.ActiveControls;

        Connection = state.Connection;
        ConnectionLabel = state.ConnectionLabel;
        StatusKind = connected
            ? ConnectionStatusKind.Connected
            : state.Connection is "connecting" or "reconnecting" or "searching"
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

        bool disconnectable = state.Connection is "connected" or "connecting" or "reconnecting";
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
            TrayConnectionEnabled = state.Headsets.Length > 0 && state.Connection == "offline";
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
        bool working = state.Connection is "searching" or "connecting" or "closing";
        HasHeadsets = state.Headsets.Length > 0;
        ConnectButtonEnabled = !working && state.Connection is "offline" or "reconnecting";
        ScanButtonEnabled = !working;
        OfflineHint = state.Headsets.Length == 0
            ? "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
            : state.Connection == "reconnecting"
                ? "Waiting for WH-1000XM6 to reconnect automatically…"
                : "Turn on your headphones and connect to adjust controls.";
        MainOfflineDescription = state.Headsets.Length == 0
            ? "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
            : "Turn on your headphones, then open a control connection.";

        bool canConnectEach = state.Connection is "offline" or "reconnecting";
        bool showAddress = state.Headsets.Length > 1;
        SyncPairedHeadsets(state.Headsets, showAddress, canConnectEach);
    }

    private void SyncPairedHeadsets(HeadsetDto[] headsets, bool showAddress, bool canConnect)
    {
        for (int i = PairedHeadsets.Count - 1; i >= 0; i--)
        {
            if (!headsets.Any(h => h.Address == PairedHeadsets[i].Address))
                PairedHeadsets.RemoveAt(i);
        }

        for (int i = 0; i < headsets.Length; i++)
        {
            var dto = headsets[i];
            string desc = showAddress
                ? dto.AddressText
                : dto.Connected ? "Connected in Windows" : "Paired in Windows";

            int existing = -1;
            for (int j = 0; j < PairedHeadsets.Count; j++)
            {
                if (PairedHeadsets[j].Address == dto.Address)
                {
                    existing = j;
                    break;
                }
            }

            if (existing >= 0)
            {
                if (existing != i)
                    PairedHeadsets.Move(existing, i);
                PairedHeadsets[i].Description = desc;
                PairedHeadsets[i].CanConnect = canConnect;
            }
            else
            {
                PairedHeadsets.Insert(i, new HeadsetItem
                {
                    Address = dto.Address,
                    Description = desc,
                    CanConnect = canConnect
                });
            }
        }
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
            "cancel" => 0,
            "ambient" => 1,
            "off" => 2,
            _ => -1
        };
        IsAncSelected = noise.Mode == "cancel";
        IsAmbientSelected = noise.Mode == "ambient";
        IsOffSelected = noise.Mode == "off";

        bool ambient = noise.Mode == "ambient";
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
        int sens = 0;
        int delay = 0;
        bool speakOn = state.TryGetSetting("speak", out int speakVal, out _) && speakVal == 0;
        if (speakOn && state.TryGetSetting("speak_details", out sens, out delay))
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
            HasMultipoint = false;
            MultipointSummary = "";
            MultipointDevices.Clear();
            ShowMultipointUnavailable = connected;
            MultipointUnavailableText = state.Syncing
                ? "Reading from the headphones…"
                : "The headphones didn’t report paired Multipoint devices.";
        }
        else
        {
            HasMultipoint = true;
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
        for (int i = MultipointDevices.Count - 1; i >= 0; i--)
        {
            if (!mp.Devices.Any(d => d.Address == MultipointDevices[i].Address))
                MultipointDevices.RemoveAt(i);
        }

        for (int i = 0; i < mp.Devices.Length; i++)
        {
            var device = mp.Devices[i];
            string status = device.Playing
                ? "Audio source"
                : device.Slot != 0 ? "Connected" : "Paired";
            string description = device.IsLocal ? $"{status} · This PC" : status;
            string glyph = device.MajorClass switch
            {
                1 => "\uE7F8",
                2 => "\uE8EA",
                4 => "\uE7F5",
                _ => "\uE702"
            };
            bool isDisconnected = device.Slot == 0;
            bool showSwitch = mp.SourceSwitch && !isDisconnected && !device.Playing;
            bool showLink = !device.IsLocal;
            string linkLabel = isDisconnected ? "Connect" : "Disconnect";
            bool canLink = active && (!isDisconnected || mp.ConnectedCount < 2);
            string linkOp = isDisconnected ? "connect" : "disconnect";

            int existing = -1;
            for (int j = 0; j < MultipointDevices.Count; j++)
            {
                if (MultipointDevices[j].Address == device.Address)
                {
                    existing = j;
                    break;
                }
            }

            MultipointDeviceItem item;
            if (existing >= 0)
            {
                if (existing != i)
                    MultipointDevices.Move(existing, i);
                item = MultipointDevices[i];
            }
            else
            {
                item = new MultipointDeviceItem { Address = device.Address };
                MultipointDevices.Insert(i, item);
            }

            item.Name = device.Name;
            item.Description = description;
            item.Glyph = glyph;
            item.ShowSwitchAudio = showSwitch;
            item.CanSwitchAudio = active;
            item.ShowLinkAction = showLink;
            item.LinkActionLabel = linkLabel;
            item.CanLinkAction = canLink;
            item.LinkOperation = linkOp;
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

    private bool SendCommand(object command)
    {
        localError = null;
        try
        {
            invokeCore(command);
            Refresh();
            return true;
        }
        catch (InvalidOperationException error)
        {
            localError = error.Message;
            Refresh();
            return false;
        }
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

    internal void SetNoiseMode(string mode)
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

    internal bool TryUpdatePreferences(PreferencesDto next, out string? error)
    {
        try
        {
            invokeCore(new { action = "update_preferences", preferences = next });
            localError = null;
            Refresh();
            error = null;
            return true;
        }
        catch (InvalidOperationException ex)
        {
            error = ex.Message;
            Refresh();
            return false;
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
