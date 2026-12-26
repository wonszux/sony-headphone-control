using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HeadphoneControl.Pages;

public sealed partial class SettingsPage : UserControl
{
    private readonly HeadphoneState state;
    private readonly Action onPreviewFlyout;
    private readonly Action onQuitRequested;
    private bool syncing;

    internal SettingsPage(HeadphoneState state, Action onPreviewFlyout, Action onQuitRequested)
    {
        this.state = state;
        this.onPreviewFlyout = onPreviewFlyout;
        this.onQuitRequested = onQuitRequested;
        syncing = true;
        InitializeComponent();

        PopulateAlertCombo(AlertFirstCombo);
        PopulateAlertCombo(AlertSecondCombo);
        PopulateAlertCombo(AlertThirdCombo);
        syncing = false;

        SyncPreferences(state.Preferences);
        state.SnapshotApplied += OnSnapshotApplied;
        Unloaded += OnUnloaded;
    }

    private void OnUnloaded(object sender, RoutedEventArgs args)
    {
        state.SnapshotApplied -= OnSnapshotApplied;
        Unloaded -= OnUnloaded;
    }

    private static void PopulateAlertCombo(ComboBox combo)
    {
        combo.Items.Add(new ComboBoxItem { Content = "Disabled", Tag = "0" });
        for (int level = 5; level <= 50; level += 5)
            combo.Items.Add(new ComboBoxItem { Content = $"{level}%", Tag = level.ToString() });
    }

    private void OnSnapshotApplied(Snapshot snapshot) => SyncPreferences(snapshot.Preferences);

    private void SyncPreferences(PreferencesDto prefs)
    {
        syncing = true;
        try
        {
            CloseToTraySwitch.IsOn = prefs.CloseToTray;
            MinimizeToTraySwitch.IsOn = prefs.MinimizeToTray;
            StartupSwitch.IsOn = prefs.Startup;
            SoundSwitch.IsOn = prefs.NotificationSound;
            FullChargeSwitch.IsOn = prefs.FullCharge;

            string theme = string.IsNullOrEmpty(prefs.Theme) ? "system" : prefs.Theme;
            ThemeHelper.SelectComboByTag(ThemeCombo, theme, fallbackIndex: 0);

            if (!ShortcutAncBox.FocusState.HasFlag(FocusState.Keyboard))
                ShortcutAncBox.Text = prefs.Shortcuts.Length > 0 ? prefs.Shortcuts[0] : "";
            if (!ShortcutAmbientBox.FocusState.HasFlag(FocusState.Keyboard))
                ShortcutAmbientBox.Text = prefs.Shortcuts.Length > 1 ? prefs.Shortcuts[1] : "";
            if (!ShortcutOffBox.FocusState.HasFlag(FocusState.Keyboard))
                ShortcutOffBox.Text = prefs.Shortcuts.Length > 2 ? prefs.Shortcuts[2] : "";

            ThemeHelper.SelectComboByTag(AlertFirstCombo, (prefs.LowBattery.Length > 0 ? prefs.LowBattery[0] : 20).ToString(), fallbackIndex: 0);
            ThemeHelper.SelectComboByTag(AlertSecondCombo, (prefs.LowBattery.Length > 1 ? prefs.LowBattery[1] : 10).ToString(), fallbackIndex: 0);
            ThemeHelper.SelectComboByTag(AlertThirdCombo, (prefs.LowBattery.Length > 2 ? prefs.LowBattery[2] : 5).ToString(), fallbackIndex: 0);
        }
        finally
        {
            syncing = false;
        }
    }

    private static int ReadAlertLevel(ComboBox combo, int fallback) =>
        ThemeHelper.TryGetSelectedIntTag(combo, out int val) ? val : fallback;

    private void CommitPreferences(PreferencesDto next)
    {
        SaveErrorBar.IsOpen = false;
        if (!state.TryUpdatePreferences(next, out string? error) && error is not null)
        {
            SaveErrorBar.Message = error;
            SaveErrorBar.IsOpen = true;
        }
    }

    private void OnPreferenceToggled(object sender, RoutedEventArgs args)
    {
        if (syncing)
            return;

        CommitPreferences(state.Preferences with
        {
            CloseToTray = CloseToTraySwitch.IsOn,
            MinimizeToTray = MinimizeToTraySwitch.IsOn,
            Startup = StartupSwitch.IsOn,
            NotificationSound = SoundSwitch.IsOn,
            FullCharge = FullChargeSwitch.IsOn
        });
    }

    private void OnThemeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (syncing || ThemeCombo.SelectedItem is not ComboBoxItem { Tag: string theme })
            return;

        CommitPreferences(state.Preferences with { Theme = theme });
    }

    private void OnApplyShortcutsClicked(object sender, RoutedEventArgs args)
    {
        CommitPreferences(state.Preferences with
        {
            Shortcuts =
            [
                ShortcutAncBox.Text.Trim(),
                ShortcutAmbientBox.Text.Trim(),
                ShortcutOffBox.Text.Trim()
            ]
        });
    }

    private void OnAlertThresholdChanged(object sender, SelectionChangedEventArgs args)
    {
        if (syncing)
            return;

        CommitPreferences(state.Preferences with
        {
            LowBattery =
            [
                ReadAlertLevel(AlertFirstCombo, 20),
                ReadAlertLevel(AlertSecondCombo, 10),
                ReadAlertLevel(AlertThirdCombo, 5)
            ]
        });
    }

    private void OnPreviewFlyoutClicked(object sender, RoutedEventArgs args) => onPreviewFlyout();
    private void OnQuitClicked(object sender, RoutedEventArgs args) => onQuitRequested();
}
