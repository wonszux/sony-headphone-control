using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HeadphoneControl.Pages;

public sealed partial class DevicesPage : UserControl
{
    public HeadphoneState State { get; }

    private bool confirmingDialog;

    internal DevicesPage(HeadphoneState state)
    {
        State = state;
        InitializeComponent();
        SyncCombos();

        State.SnapshotApplied += OnSnapshotApplied;
        Unloaded += OnUnloaded;
    }

    private void OnUnloaded(object sender, RoutedEventArgs args)
    {
        State.SnapshotApplied -= OnSnapshotApplied;
        Unloaded -= OnUnloaded;
    }

    private void OnSnapshotApplied(Snapshot snapshot) => SyncCombos();

    private void SyncCombos()
    {
        if (State.HasAutoPower)
            ThemeHelper.SelectComboByTag(AutoPowerCombo, State.AutoPowerValue.ToString());
        if (State.HasNoiseButton)
            ThemeHelper.SelectComboByTag(NoiseButtonCombo, State.NoiseButtonValue.ToString());
        if (State.HasGuidanceVolume)
            ThemeHelper.SelectComboByTag(GuidanceVolumeCombo, State.GuidanceVolumeValue.ToString());
    }

    private void OnRefreshDevicesClicked(object sender, RoutedEventArgs args) => State.RefreshDevices();

    private void OnSwitchAudioClicked(object sender, RoutedEventArgs args)
    {
        if (sender is FrameworkElement { Tag: MultipointDeviceItem item })
            State.DeviceAction(item.Address, "switch_audio");
    }

    private void OnDeviceLinkClicked(object sender, RoutedEventArgs args)
    {
        if (sender is FrameworkElement { Tag: MultipointDeviceItem item })
            State.DeviceAction(item.Address, item.LinkOperation);
    }

    private async void OnMultipointToggled(object sender, RoutedEventArgs args)
    {
        bool next = MultipointSwitch.IsOn;
        if (!IsLoaded || confirmingDialog || next == State.MultipointEnabled)
            return;

        confirmingDialog = true;
        try
        {
            var dialog = new ContentDialog
            {
                Title = next ? "Enable Multipoint?" : "Disable Multipoint?",
                Content = "The headphones may reconnect briefly to apply this change.",
                PrimaryButtonText = next ? "Enable" : "Disable",
                CloseButtonText = "Cancel",
                DefaultButton = ContentDialogButton.Primary,
                XamlRoot = XamlRoot
            };
            if (await dialog.ShowAsync() == ContentDialogResult.Primary)
                State.SetGeneral("multipoint", next);
            else
                MultipointSwitch.IsOn = State.MultipointEnabled;
        }
        catch (Exception ex)
        {
            Program.LogCrash("MultipointDialog", ex);
            MultipointSwitch.IsOn = State.MultipointEnabled;
        }
        finally
        {
            confirmingDialog = false;
        }
    }

    private void OnTouchPanelToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetGeneral("touch_panel", TouchPanelSwitch.IsOn);
    }

    private void OnSidetoneToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetGeneral("sidetone", SidetoneSwitch.IsOn);
    }

    private void OnWearPauseToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetSwitch("pause_on_removal", WearPauseSwitch.IsOn);
    }

    private void OnHeadGesturesToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetSwitch("head_gestures", HeadGesturesSwitch.IsOn);
    }

    private void OnAutoPowerChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && ThemeHelper.TryGetSelectedIntTag(AutoPowerCombo, out int value))
            State.SetAutoPower(value);
    }

    private void OnNoiseButtonChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && ThemeHelper.TryGetSelectedIntTag(NoiseButtonCombo, out int value))
            State.SetNoiseButton(value);
    }

    private void OnGuidanceVolumeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && ThemeHelper.TryGetSelectedIntTag(GuidanceVolumeCombo, out int value))
            State.SetGuidanceVolume(value);
    }

    private async void OnPowerOffClicked(object sender, RoutedEventArgs args)
    {
        if (confirmingDialog)
            return;

        confirmingDialog = true;
        try
        {
            var dialog = new ContentDialog
            {
                Title = "Power off headphones?",
                Content = "This ends playback and disconnects the headphones from all audio devices.",
                PrimaryButtonText = "Power off",
                CloseButtonText = "Cancel",
                DefaultButton = ContentDialogButton.Close,
                XamlRoot = XamlRoot
            };
            if (await dialog.ShowAsync() == ContentDialogResult.Primary)
                State.PowerOff();
        }
        catch (Exception ex)
        {
            Program.LogCrash("PowerOffDialog", ex);
        }
        finally
        {
            confirmingDialog = false;
        }
    }
}
