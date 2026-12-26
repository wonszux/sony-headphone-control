using CommunityToolkit.WinUI.Controls;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HeadphoneControl.Pages;

public sealed partial class DevicesPage : UserControl
{
    private readonly Action onCommandInvoked;
    private Snapshot? snapshot;
    private int currentAutoPowerFallback;
    private bool updatingUi;
    private bool confirmingDialog;

    internal DevicesPage(Action onCommandInvoked)
    {
        this.onCommandInvoked = onCommandInvoked;
        updatingUi = true;
        InitializeComponent();
        updatingUi = false;
    }

    internal void ApplySnapshot(Snapshot state)
    {
        snapshot = state;
        updatingUi = true;
        try
        {
            bool connected = state.IsConnected;
            OfflineNotice.Visibility = connected ? Visibility.Collapsed : Visibility.Visible;
            ConnectedPanel.Visibility = connected ? Visibility.Visible : Visibility.Collapsed;
            if (!connected)
                return;

            RenderMultipoint(state);
            RenderHeadphoneSettings(state);
        }
        finally
        {
            updatingUi = false;
        }
    }

    private void RenderMultipoint(Snapshot state)
    {
        bool active = state.ActiveControls;
        RefreshMultipointButton.IsEnabled = active;

        if (state.Multipoint is not { } mp)
        {
            MultipointSummary.Text = "";
            MultipointDevicesList.Children.Clear();
            MultipointUnavailableText.Visibility = Visibility.Visible;
            MultipointUnavailableText.Text = state.Syncing
                ? "Reading from the headphones…"
                : "The headphones didn’t report paired Multipoint devices.";
            return;
        }

        MultipointSummary.Text = $"{mp.ConnectedCount} connected · {mp.Devices.Length} paired";
        MultipointDevicesList.Children.Clear();
        if (mp.Devices.Length == 0)
        {
            MultipointUnavailableText.Visibility = Visibility.Visible;
            MultipointUnavailableText.Text = "The headphones report no paired audio devices.";
            return;
        }

        MultipointUnavailableText.Visibility = Visibility.Collapsed;
        foreach (var device in mp.Devices)
        {
            string status = device.Playing
                ? "Audio source"
                : device.Slot != 0 ? "Connected" : "Paired";
            string description = device.IsLocal ? $"{status} · This PC" : status;
            string glyph = device.MajorClass switch
            {
                1 => "\uE7F8", // Laptop
                2 => "\uE8EA", // Phone
                4 => "\uE7F5", // Speaker / Audio
                _ => "\uE702"  // Bluetooth
            };

            var card = new SettingsCard
            {
                Header = device.Name,
                Description = description,
                HeaderIcon = new FontIcon { Glyph = glyph }
            };

            var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            bool isDisconnected = device.Slot == 0;

            if (mp.SourceSwitch && !isDisconnected && !device.Playing)
            {
                var useBtn = new Button { Content = "Use for audio", IsEnabled = active };
                string addr = device.Address;
                useBtn.Click += (_, _) =>
                {
                    Native.Run(new { action = "device_action", address = addr, operation = "switch_audio" });
                    onCommandInvoked();
                };
                actions.Children.Add(useBtn);
            }

            if (!device.IsLocal)
            {
                var linkBtn = new Button
                {
                    Content = isDisconnected ? "Connect" : "Disconnect",
                    IsEnabled = active && (!isDisconnected || mp.ConnectedCount < 2)
                };
                string addr = device.Address;
                string op = isDisconnected ? "connect" : "disconnect";
                linkBtn.Click += (_, _) =>
                {
                    Native.Run(new { action = "device_action", address = addr, operation = op });
                    onCommandInvoked();
                };
                actions.Children.Add(linkBtn);
            }

            card.Content = actions;
            MultipointDevicesList.Children.Add(card);
        }
    }

    private void RenderHeadphoneSettings(Snapshot state)
    {
        bool active = state.ActiveControls;
        bool hasAny = false;

        if (state.GeneralSettings.TryGetValue("multipoint", out bool mpEnabled))
        {
            hasAny = true;
            MultipointToggleCard.Visibility = Visibility.Visible;
            MultipointSwitch.IsOn = mpEnabled;
            MultipointSwitch.IsEnabled = active;
        }
        else
        {
            MultipointToggleCard.Visibility = Visibility.Collapsed;
        }

        if (state.GeneralSettings.TryGetValue("touch_panel", out bool touchEnabled))
        {
            hasAny = true;
            TouchPanelCard.Visibility = Visibility.Visible;
            TouchPanelSwitch.IsOn = touchEnabled;
            TouchPanelSwitch.IsEnabled = active;
        }
        else
        {
            TouchPanelCard.Visibility = Visibility.Collapsed;
        }

        if (state.GeneralSettings.TryGetValue("sidetone", out bool sidetoneEnabled))
        {
            hasAny = true;
            SidetoneCard.Visibility = Visibility.Visible;
            SidetoneSwitch.IsOn = sidetoneEnabled;
            SidetoneSwitch.IsEnabled = active;
        }
        else
        {
            SidetoneCard.Visibility = Visibility.Collapsed;
        }

        if (state.Switches.TryGetValue("pause_on_removal", out bool wearPause))
        {
            hasAny = true;
            WearPauseCard.Visibility = Visibility.Visible;
            WearPauseSwitch.IsOn = wearPause;
            WearPauseSwitch.IsEnabled = active;
        }
        else
        {
            WearPauseCard.Visibility = Visibility.Collapsed;
        }

        if (state.Switches.TryGetValue("head_gestures", out bool gestures))
        {
            hasAny = true;
            HeadGesturesCard.Visibility = Visibility.Visible;
            HeadGesturesSwitch.IsOn = gestures;
            HeadGesturesSwitch.IsEnabled = active;
        }
        else
        {
            HeadGesturesCard.Visibility = Visibility.Collapsed;
        }

        if (state.TryGetSetting("auto_power", out int autoPowerVal, out int autoPowerFallback))
        {
            hasAny = true;
            currentAutoPowerFallback = autoPowerFallback;
            AutoPowerCard.Visibility = Visibility.Visible;
            AutoPowerCombo.IsEnabled = active;
            SelectComboByTag(AutoPowerCombo, autoPowerVal);
        }
        else
        {
            AutoPowerCard.Visibility = Visibility.Collapsed;
        }

        if (state.TryGetSetting("noise_button", out int noiseBtnVal, out _))
        {
            hasAny = true;
            NoiseButtonCard.Visibility = Visibility.Visible;
            NoiseButtonCombo.IsEnabled = active;
            SelectComboByTag(NoiseButtonCombo, noiseBtnVal);
        }
        else
        {
            NoiseButtonCard.Visibility = Visibility.Collapsed;
        }

        if (state.TryGetSetting("guidance_volume", out int guidanceVal, out _))
        {
            hasAny = true;
            GuidanceVolumeCard.Visibility = Visibility.Visible;
            GuidanceVolumeCombo.IsEnabled = active;
            SelectComboByTag(GuidanceVolumeCombo, guidanceVal);
        }
        else
        {
            GuidanceVolumeCard.Visibility = Visibility.Collapsed;
        }

        if (state.TryGetSetting("codec", out int codecVal, out _))
        {
            hasAny = true;
            CodecCard.Visibility = Visibility.Visible;
            CodecText.Text = ThemeHelper.CodecLabel(codecVal);
        }
        else
        {
            CodecCard.Visibility = Visibility.Collapsed;
        }

        if (state.PowerOff)
        {
            hasAny = true;
            PowerOffCard.Visibility = Visibility.Visible;
            PowerOffButton.IsEnabled = active;
        }
        else
        {
            PowerOffCard.Visibility = Visibility.Collapsed;
        }

        HeadphoneSettingsSection.Visibility = hasAny ? Visibility.Visible : Visibility.Collapsed;
    }

    private static void SelectComboByTag(ComboBox combo, int value)
    {
        string target = value.ToString();
        for (int i = 0; i < combo.Items.Count; i++)
        {
            if (combo.Items[i] is ComboBoxItem item && Equals(item.Tag?.ToString(), target))
            {
                if (combo.SelectedIndex != i)
                    combo.SelectedIndex = i;
                return;
            }
        }
        combo.SelectedIndex = -1;
    }

    private static bool TrySelectedTag(ComboBox combo, out int value)
    {
        if (combo.SelectedItem is ComboBoxItem item && int.TryParse(item.Tag?.ToString(), out value))
            return true;
        value = 0;
        return false;
    }

    private void OnRefreshDevicesClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "refresh_devices" });
        onCommandInvoked();
    }

    private async void OnMultipointToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi || confirmingDialog || snapshot is null)
            return;

        bool next = MultipointSwitch.IsOn;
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
            var result = await dialog.ShowAsync();
            if (result == ContentDialogResult.Primary)
            {
                Native.Run(new { action = "set_general", setting = "multipoint", enabled = next });
                onCommandInvoked();
            }
            else
            {
                updatingUi = true;
                MultipointSwitch.IsOn = !next;
                updatingUi = false;
            }
        }
        finally
        {
            confirmingDialog = false;
        }
    }

    private void OnTouchPanelToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_general", setting = "touch_panel", enabled = TouchPanelSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnSidetoneToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_general", setting = "sidetone", enabled = SidetoneSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnWearPauseToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_switch", setting = "pause_on_removal", enabled = WearPauseSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnHeadGesturesToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_switch", setting = "head_gestures", enabled = HeadGesturesSwitch.IsOn });
        onCommandInvoked();
    }

    private void OnAutoPowerChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || !TrySelectedTag(AutoPowerCombo, out int value))
            return;
        Native.Run(new { action = "set_setting", setting = "auto_power", value, secondary = currentAutoPowerFallback });
        onCommandInvoked();
    }

    private void OnNoiseButtonChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || !TrySelectedTag(NoiseButtonCombo, out int value))
            return;
        Native.Run(new { action = "set_setting", setting = "noise_button", value, secondary = 0 });
        onCommandInvoked();
    }

    private void OnGuidanceVolumeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || !TrySelectedTag(GuidanceVolumeCombo, out int value))
            return;
        Native.Run(new { action = "set_setting", setting = "guidance_volume", value, secondary = 0 });
        onCommandInvoked();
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
            {
                Native.Run(new { action = "power_off" });
                onCommandInvoked();
            }
        }
        finally
        {
            confirmingDialog = false;
        }
    }
}
