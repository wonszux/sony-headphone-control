using CommunityToolkit.WinUI.Controls;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;

namespace HeadphoneControl.Pages;

public sealed partial class OverviewPage : UserControl
{
    public HeadphoneState State { get; }

    internal OverviewPage(HeadphoneState state)
    {
        State = state;
        InitializeComponent();
    }

    private void OnConnectHeadsetClicked(object sender, RoutedEventArgs args)
    {
        if (sender is FrameworkElement { Tag: ulong address })
            State.Connect(address);
    }

    private void OnScanClicked(object sender, RoutedEventArgs args) => State.Scan();

    private async void OnOpenBluetoothSettingsClicked(object sender, RoutedEventArgs args)
    {
        try
        {
            await Windows.System.Launcher.LaunchUriAsync(new Uri("ms-settings:bluetooth"));
        }
        catch (Exception ex)
        {
            Program.LogCrash("OpenBluetoothSettings", ex);
        }
    }

    private void OnNoiseModeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && NoiseSegmented.SelectedItem is SegmentedItem { Tag: string raw } &&
            Enum.TryParse<NoiseMode>(raw, ignoreCase: true, out var mode))
            State.SetNoiseMode(mode);
    }

    private void OnAmbientSliderChanged(object sender, RangeBaseValueChangedEventArgs args)
    {
        if (IsLoaded)
            State.PreviewAmbientLevel((int)Math.Round(args.NewValue));
    }

    private void OnAmbientSliderReleased(object sender, PointerRoutedEventArgs args) =>
        State.CommitPendingAmbientLevel();

    private void OnFocusVoiceToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetFocusVoice(FocusVoiceSwitch.IsOn);
    }

    private void OnAutoAmbientToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetAutoAmbient(AutoAmbientSwitch.IsOn);
    }

    private void OnSensitivityChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && SensitivityCombo.SelectedIndex >= 0)
            State.SetAmbientSensitivity(SensitivityCombo.SelectedIndex);
    }

    private void OnSpeakToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetSwitch("speak_to_chat", SpeakSwitch.IsOn);
    }

    private void OnDseeToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetSwitch("dsee", DseeSwitch.IsOn);
    }

    private void OnPreviousClicked(object sender, RoutedEventArgs args) => State.Playback("previous");
    private void OnPlayPauseClicked(object sender, RoutedEventArgs args) => State.TogglePlayPause();
    private void OnNextClicked(object sender, RoutedEventArgs args) => State.Playback("next");
    private void OnVolumeDownClicked(object sender, RoutedEventArgs args) => State.StepVolume(-1);
    private void OnVolumeUpClicked(object sender, RoutedEventArgs args) => State.StepVolume(1);
}
