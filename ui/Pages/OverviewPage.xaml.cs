using CommunityToolkit.WinUI.Controls;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;

namespace HeadphoneControl.Pages;

public sealed partial class OverviewPage : UserControl
{
    private readonly Action onCommandInvoked;
    private readonly DispatcherQueueTimer ambientCommitTimer;
    private Snapshot? snapshot;
    private bool updatingUi;
    private int? pendingAmbientLevel;
    private bool isPaused = true;
    private int currentVolume;

    internal OverviewPage(Action onCommandInvoked)
    {
        this.onCommandInvoked = onCommandInvoked;
        updatingUi = true;
        InitializeComponent();

        ambientCommitTimer = DispatcherQueue.CreateTimer();
        ambientCommitTimer.Interval = TimeSpan.FromMilliseconds(220);
        ambientCommitTimer.IsRepeating = false;
        ambientCommitTimer.Tick += (_, _) => CommitAmbientLevel();
        updatingUi = false;
    }

    internal void ApplySnapshot(Snapshot state)
    {
        snapshot = state;
        updatingUi = true;
        try
        {
            bool connected = state.IsConnected;
            OfflinePanel.Visibility = connected ? Visibility.Collapsed : Visibility.Visible;
            ConnectedPanel.Visibility = connected ? Visibility.Visible : Visibility.Collapsed;

            if (!connected)
            {
                pendingAmbientLevel = null;
                ambientCommitTimer.Stop();
                RenderOffline(state);
                return;
            }

            RenderNoise(state);
            RenderQuickSettings(state);
            RenderPlayback(state);
        }
        finally
        {
            updatingUi = false;
        }
    }

    private void RenderOffline(Snapshot state)
    {
        bool working = state.Connection is not ("offline" or "reconnecting");
        OfflineDescription.Text = state.Headsets.Length == 0
            ? "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
            : "Turn on your headphones, then open a control connection.";
        RefreshDevicesButton.IsEnabled = !working;

        PairedHeadsetsList.Children.Clear();
        bool showAddress = state.Headsets.Length > 1;
        foreach (var headset in state.Headsets)
        {
            var card = new SettingsCard
            {
                Header = "WH-1000XM6",
                Description = showAddress
                    ? headset.AddressText
                    : headset.Connected ? "Connected in Windows" : "Paired in Windows",
                HeaderIcon = new FontIcon { Glyph = "\uE702" }
            };
            var button = new Button
            {
                Content = "Connect",
                Style = (Style)Application.Current.Resources["AccentButtonStyle"],
                IsEnabled = !working
            };
            ulong address = headset.Address;
            button.Click += (_, _) =>
            {
                Native.Run(new { action = "connect", address });
                onCommandInvoked();
            };
            card.Content = button;
            PairedHeadsetsList.Children.Add(card);
        }
    }

    private void RenderNoise(Snapshot state)
    {
        bool active = state.ActiveControls;
        if (state.Noise is not { } noise)
        {
            NoiseControlsStack.Visibility = Visibility.Collapsed;
            NoiseUnavailableText.Visibility = Visibility.Visible;
            NoiseUnavailableText.Text = state.Syncing
                ? "Reading from the headphones…"
                : "The headphones didn’t report noise controls.";
            return;
        }

        NoiseControlsStack.Visibility = Visibility.Visible;
        NoiseUnavailableText.Visibility = Visibility.Collapsed;
        NoiseSegmented.IsEnabled = active;

        int modeIndex = noise.Mode switch
        {
            "cancel" => 0,
            "ambient" => 1,
            "off" => 2,
            _ => -1
        };
        if (NoiseSegmented.SelectedIndex != modeIndex)
            NoiseSegmented.SelectedIndex = modeIndex;

        bool ambient = noise.Mode == "ambient";
        bool showManualLevel = ambient && !noise.AutoEnabled;
        AmbientLevelCard.Visibility = showManualLevel ? Visibility.Visible : Visibility.Collapsed;
        if (showManualLevel)
        {
            if (pendingAmbientLevel == noise.Level)
                pendingAmbientLevel = null;

            AmbientSlider.IsEnabled = active;
            int display = pendingAmbientLevel ?? Math.Clamp(noise.Level, 1, 20);
            if ((int)AmbientSlider.Value != display)
                AmbientSlider.Value = display;
            AmbientLevelText.Text = $"{display} / 20";
        }
        else
        {
            pendingAmbientLevel = null;
        }

        FocusVoiceCard.Visibility = ambient ? Visibility.Visible : Visibility.Collapsed;
        if (ambient)
        {
            FocusVoiceSwitch.IsEnabled = active;
            FocusVoiceSwitch.IsOn = noise.Voice;
        }

        AutoAmbientCard.Visibility = ambient && noise.AutoSupported ? Visibility.Visible : Visibility.Collapsed;
        if (ambient && noise.AutoSupported)
        {
            AutoAmbientSwitch.IsEnabled = active;
            AutoAmbientSwitch.IsOn = noise.AutoEnabled;
        }

        SensitivityCard.Visibility = ambient && noise.AutoSupported && noise.AutoEnabled
            ? Visibility.Visible
            : Visibility.Collapsed;
        if (SensitivityCard.Visibility == Visibility.Visible)
        {
            SensitivityCombo.IsEnabled = active;
            SensitivityCombo.SelectedIndex = Math.Clamp(noise.AutoSensitivity, 0, 2);
        }
    }

    private void RenderQuickSettings(Snapshot state)
    {
        bool active = state.ActiveControls;
        bool hasSpeak = state.Switches.TryGetValue("speak_to_chat", out bool speakOn);
        bool hasDsee = state.Switches.TryGetValue("dsee", out bool dseeOn);

        SpeakCard.Visibility = hasSpeak ? Visibility.Visible : Visibility.Collapsed;
        if (hasSpeak)
        {
            SpeakSwitch.IsEnabled = active;
            SpeakSwitch.IsOn = speakOn;
        }

        DseeCard.Visibility = hasDsee ? Visibility.Visible : Visibility.Collapsed;
        if (hasDsee)
        {
            DseeSwitch.IsEnabled = active;
            DseeSwitch.IsOn = dseeOn;
        }

        QuickSettingsSection.Visibility = (hasSpeak || hasDsee) ? Visibility.Visible : Visibility.Collapsed;
    }

    private void RenderPlayback(Snapshot state)
    {
        bool active = state.ActiveControls;
        bool hasPlayback = state.TryGetSetting("playback", out int status, out int playing);
        bool hasVolume = state.TryGetSetting("volume", out int level, out _);

        PlaybackSection.Visibility = (hasPlayback || hasVolume) ? Visibility.Visible : Visibility.Collapsed;
        if (!hasPlayback && !hasVolume)
            return;

        TransportControls.Visibility = hasPlayback ? Visibility.Visible : Visibility.Collapsed;
        if (hasPlayback)
        {
            isPaused = playing != 1;
            bool canTransport = active && status == 0;
            PrevButton.IsEnabled = canTransport;
            PlayPauseButton.IsEnabled = canTransport;
            NextButton.IsEnabled = canTransport;
            PlayPauseIcon.Glyph = isPaused ? "\uE768" : "\uE769";
            ToolTipService.SetToolTip(PlayPauseButton, isPaused ? "Play" : "Pause");
        }

        VolumeControls.Visibility = hasVolume ? Visibility.Visible : Visibility.Collapsed;
        if (hasVolume)
        {
            currentVolume = level;
            VolumeText.Text = $"{level} / 30";
            VolumeDownButton.IsEnabled = active && level > 0;
            VolumeUpButton.IsEnabled = active && level < 30;
        }
    }

    private void OnScanClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "scan" });
        onCommandInvoked();
    }

    private async void OnOpenBluetoothSettingsClicked(object sender, RoutedEventArgs args)
    {
        await Windows.System.Launcher.LaunchUriAsync(new Uri("ms-settings:bluetooth"));
    }

    private void OnNoiseModeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || NoiseSegmented.SelectedItem is not SegmentedItem { Tag: string mode })
            return;
        Native.Run(new { action = "set_noise_mode", mode });
        onCommandInvoked();
    }

    private void OnAmbientSliderChanged(object sender, RangeBaseValueChangedEventArgs args)
    {
        if (updatingUi)
            return;
        int level = Math.Clamp((int)Math.Round(args.NewValue), 1, 20);
        pendingAmbientLevel = level;
        AmbientLevelText.Text = $"{level} / 20";
        ambientCommitTimer.Stop();
        ambientCommitTimer.Start();
    }

    private void OnAmbientSliderReleased(object sender, PointerRoutedEventArgs args)
    {
        if (pendingAmbientLevel.HasValue)
        {
            ambientCommitTimer.Stop();
            CommitAmbientLevel();
        }
    }

    private void CommitAmbientLevel()
    {
        if (pendingAmbientLevel is not int level)
            return;
        pendingAmbientLevel = null;
        Native.Run(new { action = "set_ambient_level", level });
        onCommandInvoked();
    }

    private void OnFocusVoiceToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_focus_voice", enabled = FocusVoiceSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnAutoAmbientToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_auto_ambient", enabled = AutoAmbientSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnSensitivityChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || SensitivityCombo.SelectedIndex < 0)
            return;
        Native.Run(new { action = "set_ambient_sensitivity", sensitivity = SensitivityCombo.SelectedIndex });
        onCommandInvoked();
    }

    private void OnSpeakToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_switch", setting = "speak_to_chat", enabled = SpeakSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnDseeToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_switch", setting = "dsee", enabled = DseeSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnPreviousClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "playback", control = "previous" });
        onCommandInvoked();
    }

    private void OnPlayPauseClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "playback", control = isPaused ? "play" : "pause" });
        onCommandInvoked();
    }

    private void OnNextClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "playback", control = "next" });
        onCommandInvoked();
    }

    private void OnVolumeDownClicked(object sender, RoutedEventArgs args)
    {
        if (currentVolume <= 0)
            return;
        Native.Run(new { action = "set_setting", setting = "volume", value = currentVolume - 1, secondary = 0 });
        onCommandInvoked();
    }

    private void OnVolumeUpClicked(object sender, RoutedEventArgs args)
    {
        if (currentVolume >= 30)
            return;
        Native.Run(new { action = "set_setting", setting = "volume", value = currentVolume + 1, secondary = 0 });
        onCommandInvoked();
    }
}
